// Pure helpers behind the browser input layer in index.html. No DOM access:
// what the page knows (canvas size, modifier state, the Alt/Meta swap) comes
// in as arguments, so input.test.mjs can run them in any ES module runtime
// (node, deno). The values mirror what the wasm RdpController expects:
// scancodes with TS_KEYBOARD_EVENT flags, RDP button numbers and
// WM_MOUSEWHEEL rotation units.

// Browser KeyboardEvent.code -> RDP scancode. Values >= 0xE000 are the
// extended (0xE0-prefixed) keys.
export const KEYMAP = {
  "Escape": 0x0001, "Digit1": 0x0002, "Digit2": 0x0003, "Digit3": 0x0004,
  "Digit4": 0x0005, "Digit5": 0x0006, "Digit6": 0x0007, "Digit7": 0x0008,
  "Digit8": 0x0009, "Digit9": 0x000A, "Digit0": 0x000B, "Minus": 0x000C,
  "Equal": 0x000D, "Backspace": 0x000E, "Tab": 0x000F,
  "KeyQ": 0x0010, "KeyW": 0x0011, "KeyE": 0x0012, "KeyR": 0x0013,
  "KeyT": 0x0014, "KeyY": 0x0015, "KeyU": 0x0016, "KeyI": 0x0017,
  "KeyO": 0x0018, "KeyP": 0x0019, "BracketLeft": 0x001A, "BracketRight": 0x001B,
  "Enter": 0x001C, "ControlLeft": 0x001D,
  "KeyA": 0x001E, "KeyS": 0x001F, "KeyD": 0x0020, "KeyF": 0x0021,
  "KeyG": 0x0022, "KeyH": 0x0023, "KeyJ": 0x0024, "KeyK": 0x0025,
  "KeyL": 0x0026, "Semicolon": 0x0027, "Quote": 0x0028, "Backquote": 0x0029,
  "ShiftLeft": 0x002A, "Backslash": 0x002B,
  "KeyZ": 0x002C, "KeyX": 0x002D, "KeyC": 0x002E, "KeyV": 0x002F,
  "KeyB": 0x0030, "KeyN": 0x0031, "KeyM": 0x0032,
  "Comma": 0x0033, "Period": 0x0034, "Slash": 0x0035, "ShiftRight": 0x0036,
  "NumpadMultiply": 0x0037, "AltLeft": 0x0038, "Space": 0x0039,
  "CapsLock": 0x003A,
  "F1": 0x003B, "F2": 0x003C, "F3": 0x003D, "F4": 0x003E, "F5": 0x003F,
  "F6": 0x0040, "F7": 0x0041, "F8": 0x0042, "F9": 0x0043, "F10": 0x0044,
  "ScrollLock": 0x0046,
  "Numpad7": 0x0047, "Numpad8": 0x0048, "Numpad9": 0x0049,
  "NumpadSubtract": 0x004A, "Numpad4": 0x004B, "Numpad5": 0x004C,
  "Numpad6": 0x004D, "NumpadAdd": 0x004E, "Numpad1": 0x004F,
  "Numpad2": 0x0050, "Numpad3": 0x0051, "Numpad0": 0x0052,
  "NumpadDecimal": 0x0053, "F11": 0x0057, "F12": 0x0058,
  "NumpadEqual": 0x0059,
  "IntlBackslash": 0x0056, // the <>| key left of Z on ISO (e.g. Swedish) keyboards
  "F13": 0x0064, "F14": 0x0065, "F15": 0x0066, "F16": 0x0067,
  "F17": 0x0068, "F18": 0x0069, "F19": 0x006A,
  // F20-F24, completing the range through F19: set 1 continues 0x6B-0x6E,
  // and F24 is 0x76 (Microsoft's Keyboard Scan Code Specification, Appendix
  // C; FreeRDP's RDP_SCANCODE_F24).
  "F20": 0x006B, "F21": 0x006C, "F22": 0x006D, "F23": 0x006E, "F24": 0x0076,
  "NumpadComma": 0x007E,
  // Extended keys (0xE0xx)
  "NumpadEnter": 0xE01C, "ControlRight": 0xE01D, "NumpadDivide": 0xE035,
  // NumLock's E0 form is deliberate (Windows flags VK_NUMLOCK KBDEXT), and
  // LOCK_KEYS keeps it off the wire;
  // Pause's NUMLOCK halves are the plain 0x45 (keyEvents).
  "PrintScreen": 0xE037, "AltRight": 0xE038, "NumLock": 0xE045,
  // Pause is deliberately absent: MS-RDPBCGR 2.2.8.1.1.3.1.1.1 gives it no
  // scancode, only the sequence `keyEvents` emits below. The 0xE046 that used
  // to sit here is a different key -- in scancode set 1 E0 46 is Ctrl+Pause
  // (Break, VK_CANCEL), which the spec section does not mention.
  "Home": 0xE047, "ArrowUp": 0xE048, "PageUp": 0xE049,
  "ArrowLeft": 0xE04B, "ArrowRight": 0xE04D, "End": 0xE04F,
  "ArrowDown": 0xE050, "PageDown": 0xE051, "Insert": 0xE052,
  "Delete": 0xE053, "MetaLeft": 0xE05B, "MetaRight": 0xE05C,
  "ContextMenu": 0xE05D,
  // Media keys (volume, play/pause) are deliberately absent: the OS captures
  // them before the browser (measured on macOS 2026-11-01 -- a Mac's
  // own volume OSD showed, the remote saw nothing), so a web client cannot
  // send them whatever scancode it has.
  // Japanese keyboard
  "IntlRo": 0x0073, "KanaMode": 0x0070, "IntlYen": 0x007D,
  "Convert": 0x0079, "NonConvert": 0x007B,
};

// TS_KEYBOARD_EVENT keyboardFlags bit for the 0xE0 scancode prefix
// (MS-RDPBCGR 2.2.8.1.1.3.1.1.1). remo-core is where this lives for the
// Rust side; JavaScript cannot import a Rust constant, so this copy stays,
// held to the spec's value by input.test.mjs.
export const KBDFLAGS_EXTENDED = 0x0100;
// The same field's bit for the 0xE1 prefix, which only the Ctrl half of the
// Pause sequence uses.
export const KBDFLAGS_EXTENDED1 = 0x0200;
// The same field's "key was down prior to this event" bit: an auto-repeat
// press, which the platform reports as KeyboardEvent.repeat. Unlike the two
// above it is not part of the key's identity, so it is added where the press
// is sent (`pressFlags`) and never stored in the held-key map, whose entries
// are replayed verbatim as releases.
//
// It reaches the wire only on a slow-path session. The fast-path keyboard
// event's eventFlags is five bits carrying RELEASE, EXTENDED and EXTENDED1
// and nothing else (2.2.8.1.2.2.1), so there is no fast-path spelling of
// this and core drops it in translation.
export const KBDFLAGS_DOWN = 0x4000;

const SWAP_ALT_META = {
  "AltLeft": "MetaLeft", "AltRight": "MetaRight",
  "MetaLeft": "AltLeft", "MetaRight": "AltRight",
};

// The key_down/key_up arguments for a KeyboardEvent.code, or null when the
// code has no scancode. The flags carry KBDFLAGS_EXTENDED for extended keys
// and go with both the press and the release: a release without them
// arrives as a different key (Right Ctrl as Left Ctrl, an arrow as a keypad
// digit) and the pressed key stays down on the server.
export function codeToRdp(code, swapAltMeta = false) {
  if (swapAltMeta && SWAP_ALT_META[code]) code = SWAP_ALT_META[code];
  const v = KEYMAP[code];
  if (!v) return null;
  if (v >= 0xE000) return { flags: KBDFLAGS_EXTENDED, scancode: v & 0xFF };
  return { flags: 0, scancode: v };
}

// Codes that are a key sequence rather than one scancode, so an empty
// `keyEvents` for them is not a key the page failed to map.
export const SEQUENCE_KEYS = new Set(['Pause']);

// The wire events for one browser key press or release, in order: `down`
// plus the `key_down`/`key_up` arguments. Almost every key is one event, and
// an unmapped code is none; Pause is the exception, because MS-RDPBCGR
// 2.2.8.1.1.3.1.1.1 defines it as a sequence rather than a scancode: CTRL
// (0x1D) DOWN, NUMLOCK (0x45) DOWN, CTRL UP, NUMLOCK UP, with
// KBDFLAGS_EXTENDED1 on the CTRL events. The NUMLOCK halves take that plain
// 0x45, not the E0 form the NumLock key itself sends, because the same
// section's KBDFLAGS_EXTENDED entry lists the extended keys and NumLock is
// not among them. The whole sequence goes out on the press, so the release
// has nothing left to send.
// `repeat` is the platform's auto-repeat flag and marks the press, never a
// release: KBDFLAGS_DOWN names the state before a press. A sequence key is
// never marked either -- Pause sends its own release inside the press, so by
// the time a repeat arrives the key is not down on the server and the flag
// would claim something untrue.
export function keyEvents(code, down, swapAltMeta = false, repeat = false) {
  if (code === 'Pause') {
    if (!down) return [];
    const ctrl = (d) => ({ down: d, flags: KBDFLAGS_EXTENDED1, scancode: 0x1D });
    const numLock = (d) => ({ down: d, flags: 0, scancode: 0x45 });
    return [ctrl(true), numLock(true), ctrl(false), numLock(false)];
  }
  const k = codeToRdp(code, swapAltMeta);
  if (!k) return [];
  const ev = { down, flags: k.flags, scancode: k.scancode };
  // Only when it is true, so a first press keeps the shape it always had.
  if (down && repeat) ev.repeat = true;
  return [ev];
}

// The flags to press a key with: its identity plus the repeat mark. Kept
// apart from the identity because `heldKeys` stores that and replays it as
// the release, which must name the same key.
export function pressFlags(ev) {
  return ev.repeat ? ev.flags | KBDFLAGS_DOWN : ev.flags;
}

// ── § and < on a Mac (docs/design/2026-11-05-mac-iso-keys.md) ─────────────
// On a keyboard with a key left of Z, macOS names that key and the key left
// of 1 the other way round, and Chrome 156 and Safari pass the names on:
// `Backquote` for the key left of Z and `IntlBackslash` for the key left of
// 1, where the UI Events code spec has them the other way round. The page
// sends keys by those names, so the remote desktop typed § for <. Nothing
// reports the keyboard's kind, so the characters the keys type here say it.

const ISO_SWAP = Object.freeze({ Backquote: 'IntlBackslash', IntlBackslash: 'Backquote' });
// What the key left of Z types on the layouts of keyboards that have one,
// and what only the key left of 1 does. A character either key may type, as
// a UK layout's `, says nothing.
const LEFT_OF_Z = new Set(['<', '>']);
const LEFT_OF_ONE = new Set(['§', '°', '±']);

/// What a key the browser names `code` typing `key` says of the two keys:
/// true if they are named the other way round, false if named where they
/// are, null if it says nothing (another key, or a character either could
/// type).
export function isoKeysSwapped(code, key) {
  if (code === 'Backquote') return LEFT_OF_Z.has(key) ? true : LEFT_OF_ONE.has(key) ? false : null;
  if (code === 'IntlBackslash') return LEFT_OF_ONE.has(key) ? true : LEFT_OF_Z.has(key) ? false : null;
  return null;
}

/// The same of a layout map, `navigator.keyboard.getLayoutMap()`'s answer
/// (Keyboard Map), which names the keys as the events do, read by its
/// `Backquote` alone. The map describes the layout, not the keyboard:
/// Chrome on macOS asks the layout what each key code types, and the U.S.,
/// ABC and British layouts type § on the code it calls `IntlBackslash`
/// whether the keyboard has that key or not, so that entry took a keyboard
/// with no key left of Z, whose ` is named right, for swapped (R1-09,
/// docs/audit/2026-11-06-release-review/). A press of that key still
/// teaches, through `isoKeys`, since only a keyboard that has it makes one.
export function isoLayoutSwapped(map) {
  if (!map || typeof map.get !== 'function') return null;
  return isoKeysSwapped('Backquote', map.get('Backquote'));
}

/// The one rule for the two keys' names, kept for the page's life. `code`
/// takes a key event as `{ code, key, down, repeat, plain }`, `plain` when
/// no Ctrl, Alt or Cmd is held (Shift only moves to the key's other
/// character), and whether the switch is on, and answers the name to send
/// it by. A plain press of either key teaches what it types; `learn` takes
/// what a layout map said. `learnt(swapped, from)` hears each change, `from`
/// being 'key' or 'layout'. A press, and its repeats and release, go by the
/// name the press went by, whatever was learnt or switched since: a release
/// naming the other key would leave the pressed one down on the server.
export function isoKeys(learnt = () => {}) {
  let swapped = null;
  const sentAs = new Map();
  function learn(said, from) {
    if (said === null || said === swapped) return;
    swapped = said;
    learnt(swapped, from);
  }
  return {
    get swapped() { return swapped; },
    learn,
    code({ code, key, down, repeat, plain }, on) {
      if (!(code in ISO_SWAP)) return code;
      if (!down || repeat) {
        const sent = sentAs.get(code);
        if (sent !== undefined) {
          if (!down) sentAs.delete(code);
          return sent;
        }
      }
      if (down && plain) learn(isoKeysSwapped(code, key), 'key');
      const sent = on && swapped ? ISO_SWAP[code] : code;
      if (down) sentAs.set(code, sent);
      return sent;
    },
  };
}

// One number per distinct key for the held-key map: Enter and keypad Enter
// share scancode 0x1C and differ only in the flags.
export const keyId = (k) => (k.flags << 8) | k.scancode;

export const MODIFIER_KEYS = new Set(
  ['ShiftLeft', 'ShiftRight', 'ControlLeft', 'ControlRight',
   'AltLeft', 'AltRight', 'MetaLeft', 'MetaRight'].map(c => keyId(codeToRdp(c))));

// ── A modifier the browser never let go ────────────────────────────────────
// docs/design/2026-12-18-a-modifier-the-browser-never-let-go.md: on a Mac,
// Cmd+Shift+4 hands the keyboard to macOS's screenshot, and Chrome hears
// Command and Shift go down and is not told they came up, so the remote
// desktop held Shift until it was next pressed. Every keyboard, mouse,
// pointer and wheel event says which modifiers are active as it fires
// (UI Events, the MouseEvent and KeyboardEvent interfaces), so the page
// lets go of a modifier it pressed once an event says it is up.

/// Each modifier key by the browser's code, and the flag of an event's that
/// says it is active (UI Events: shiftKey, ctrlKey, altKey, metaKey).
export const MODIFIER_FLAGS = new Map([
  ['ShiftLeft', 'shiftKey'], ['ShiftRight', 'shiftKey'],
  ['ControlLeft', 'ctrlKey'], ['ControlRight', 'ctrlKey'],
  ['AltLeft', 'altKey'], ['AltRight', 'altKey'],
  ['MetaLeft', 'metaKey'], ['MetaRight', 'metaKey'],
]);

/// The modifier keys each view heard pressed and not yet released, by the
/// browser's code: `key(view, code, down)` at each key event, and
/// `owed(view, e, own)` before an event of that view is handled, which
/// hands back, the last pressed first, the keys event `e` says are up and
/// forgets them, so that the page sends their releases as the keyups the
/// browser owed. `own` is the code of `e` when it is a key event: its own
/// key is the event's to settle, its keyup being the release itself.
/// Only a flag that is `false` says a key is up, so an event without the
/// flags says nothing. An Alt or Control key stays while the event says
/// AltGraph is active: Windows' AltGr sets Control and Alt with it and
/// Linux's AltGraph alone, and the key AltGr types must not let it go.
/// `drop(view)` forgets a view's keys, as its blur lets them go;
/// `clear()` forgets every view's.
export function modifierRecord() {
  const down = new Map();
  return {
    key(view, code, isDown) {
      if (!MODIFIER_FLAGS.has(code)) return;
      let codes = down.get(view);
      if (isDown) {
        if (!codes) down.set(view, codes = new Set());
        codes.delete(code);
        codes.add(code);
      } else if (codes) {
        codes.delete(code);
        if (!codes.size) down.delete(view);
      }
    },
    owed(view, e, own) {
      const codes = down.get(view);
      if (!codes || !e) return [];
      const altGraph = typeof e.getModifierState === 'function' && e.getModifierState('AltGraph') === true;
      const out = [];
      for (const code of codes) {
        if (code === own || e[MODIFIER_FLAGS.get(code)] !== false) continue;
        if (altGraph && (code.startsWith('Alt') || code.startsWith('Control'))) continue;
        out.push(code);
      }
      for (const code of out) codes.delete(code);
      if (!codes.size) down.delete(view);
      return out.reverse();
    },
    drop(view) { down.delete(view); },
    clear() { down.clear(); },
  };
}

/// The line Logs gets when the page lets go of the keys `codes` (owed's
/// answer) for the browser.
export function owedReleaseLine(codes) {
  const names = codes.length > 1 ? codes.slice(0, -1).join(', ') + ' and ' + codes[codes.length - 1] : String(codes[0]);
  return `let go of ${names}: the browser sent no release, and the next event said ${codes.length > 1 ? 'they were' : 'it was'} up`;
}

// Not forwarded as scancodes; their state travels in a TS_SYNC_EVENT.
export const LOCK_KEYS = new Set(['CapsLock', 'NumLock', 'ScrollLock']);

// TS_SYNC_EVENT toggle flags: bit 0 Scroll Lock, bit 1 Num Lock, bit 2 Caps
// Lock. `getModifierState` is the event's method; `forceNumLock` reports Num
// Lock on for keyboards without one (Mac) so the keypad types digits.
export function toggleFlags(getModifierState, forceNumLock = false) {
  const numLock = forceNumLock || getModifierState('NumLock');
  return (getModifierState('ScrollLock') ? 0x01 : 0)
       | (numLock ? 0x02 : 0)
       | (getModifierState('CapsLock') ? 0x04 : 0);
}

// Release every key in `heldKeys` (a Map keyed by keyId) through
// `keyUp(flags, scancode)`, except those `keep(id)` accepts.
export function releaseHeldKeys(heldKeys, keyUp, keep) {
  for (const [id, k] of heldKeys) {
    if (keep && keep(id)) continue;
    heldKeys.delete(id);
    keyUp(k.flags, k.scancode);
  }
}

// MouseEvent.button -> RDP button: 1 left, 2 right, 3 middle, 4/5 the side buttons.
export const BUTTON_MAP = [1, 3, 2, 4, 5];

// `buttons`' bit for each `button` value: left, middle, right, back,
// forward (Pointer Events 3, 4.1.1.2 "The button property" and 4.1.1.3 "The
// buttons property").
const BUTTON_BITS = [1, 4, 2, 8, 16];

// A pointermove that is a chord: a button pressed or let go while another
// is held fires no pointerdown and no pointerup of its own, only a move
// whose `button` names the button that changed (Pointer Events 3, 4.1.1.1
// "Chorded button interactions" and 4.2.4 "The pointermove event"). Taken
// as a move, the first button would stay down on the server. Returns
// `{ button, down }`, BUTTON_MAP's button and whether `buttons` now holds
// it, or undefined for a move that is only a move: one whose `button` is -1
// (no button changed), whatever its `buttons` says, since Chromium fills
// that from the live state at a mouseenter; one naming a button RDP has no
// number for; and any move not under the capture (`captured`) that the
// target's own pointerdown set, so a move elsewhere presses nothing. The one
// rule for one window's canvas and C's views alike (R8 of
// docs/design/2026-10-02-page-geometry-onto-core.md).
export function pointerChord(e, captured) {
  if (!captured || !(e.button >= 0)) return undefined;
  const button = BUTTON_MAP[e.button];
  if (!button) return undefined;
  return { button, down: (e.buttons & BUTTON_BITS[e.button]) !== 0 };
}

// The back and forward buttons (`button` 3 and 4), whose release Chromium
// takes for its own history unless the page cancels the event reporting it:
// a pointerup, or a chord's pointermove (docs/design/2026-10-20-history-buttons.md).
// Going back leaves the session, which the back/forward cache does not keep.
/// The events that can be a page's first user activation (HTML 6.4.1,
/// activation triggering input events): a key, a mouse's press, a finger's
/// or pen's release.
const GESTURE_EVENTS = Object.freeze(['keydown', 'mousedown', 'pointerdown', 'pointerup', 'touchend']);

/// Say on `doc`'s root, as `data-gestured`, that the page has had its first
/// press or key, once. Until then Chrome shows what its password manager
/// filled as a suggested value, drawn in the browser's own font, which no
/// page can style (its html.css: `::-internal-input-suggested`,
/// `font: -webkit-small-control !important`, so that a page's fonts cannot
/// read the text), and the card's style keeps the faint :3389 off such a
/// field: placed by the page's font, it stood apart from the smaller text
/// (the maintainer's screenshots of 2026-11-17). `activation` is
/// navigator.userActivation where the browser has one: an event it took as
/// no activation, Escape say, is none, since the fill is still held then.
export function watchFirstGesture(doc, activation) {
  const seen = () => {
    if (activation && activation.hasBeenActive === false) return;
    doc.documentElement.dataset.gestured = '';
    for (const type of GESTURE_EVENTS) doc.removeEventListener(type, seen, true);
  };
  for (const type of GESTURE_EVENTS) doc.addEventListener(type, seen, true);
}

export function historyButton(e) {
  return e.button === 3 || e.button === 4;
}

// The canvas's box, `css` ({ width, height } in CSS px, core's answer with
// its fraction), held to `stage`, the stage's own size with its fraction,
// on each axis where it overflows by less than one CSS px plus one of the
// display's device pixels at `dpr` (R6's fallback, "Wave 3's scrollbar
// check" in docs/design/2026-10-02-page-geometry-onto-core.md). The stage
// handed to core was innerWidth's, rounded to whole CSS px, and core rounds
// to the nearest device pixel, so the two add at most half of each, and a
// Fit box at 110% came out 0.91 CSS px past its stage, enough for macOS
// Chrome to make the stage scrollable. Holding it is a squeeze of under that
// bound, which the pointer maps by share like any stretch; a larger
// overflow is a desktop larger than the window, left to scroll.
//
// An axis it cannot compare is left as core gave it: a stage of no size,
// which is what a hidden one measures and holding to which would hide the
// canvas, a number that is none, or a ratio that is not a positive finite
// one, whose bound would be none or infinite. `room > 0` is the whole of
// the stage's test: it is false for a stage that is no number, and no box
// is over an infinite one.
export function heldToStage(css, stage, dpr) {
  const bound = 1 + 1 / dpr;
  const held = (v, room) => (Number.isFinite(dpr) && dpr > 0 && room > 0
    && v > room && v < room + bound ? room : v);
  return { width: held(css.width, stage.width), height: held(css.height, stage.height) };
}

// ── Sharper shrinking (docs/design/2026-12-14-more-space-on-a-computer.md, 8) ──
// The person's to try, off by default: the video worker shrinks a desktop
// shown whole into its box with Lanczos-3 in WebGL 2, in place of the
// browser's own scaling of a canvas larger than its box, which keeps less
// of the fine contrast (the design, 7).

/// Whether the page shrinks the desktop itself, and into what: the box's
/// size in the display's pixels, which the canvas on the page then has, or
/// null for the browser's own scaling. The switch on (only `true`), a
/// computer (a touch screen's zoom enlarges the canvas with a transform, and
/// would enlarge a picture shrunk to the box first), the picture drawn by
/// the video worker, the desktop shown whole (`fitted`), and the box smaller
/// than the store on a side; a desktop shown pixel for pixel or enlarged is
/// left to the browser, which resamples nothing there.
export function sharpShrink({ on, touch, worker, fitted, store, box, ratio }) {
  if (on !== true || touch || !worker || !fitted || !store || !box) return null;
  if (!(Number.isFinite(ratio) && ratio > 0)) return null;
  if (!(store.width > 0 && store.height > 0 && box.width > 0 && box.height > 0)) return null;
  const width = Math.max(1, Math.round(box.width * ratio));
  const height = Math.max(1, Math.round(box.height * ratio));
  if (width >= store.width && height >= store.height) return null;
  return { width, height };
}

/// Lanczos-3, as Pillow's `lanczos_filter` (Resample.c): a sinc windowed by
/// a sinc three times as wide, nothing at or past three.
const LANCZOS_LOBES = 3;
function sinc(x) {
  if (x === 0) return 1;
  const px = x * Math.PI;
  return Math.sin(px) / px;
}
function lanczos3(x) {
  return -LANCZOS_LOBES <= x && x < LANCZOS_LOBES ? sinc(x) * sinc(x / LANCZOS_LOBES) : 0;
}

/// The weights a line of `inSize` samples resampled to `outSize` gives each
/// output sample, as Pillow's `precompute_coeffs` makes them (Resample.c,
/// read in Pillow 12.3.0): the window stretched by the shrink, each sample's
/// first input (`starts`) and how many it reads (`counts`), its weights
/// normalised to sum to one, `taps` a sample with zeros past its count. The
/// tests hold them to Pillow's own resize. Null for a size that is not a
/// positive whole number.
export function lanczosWeights(inSize, outSize) {
  if (!(Number.isInteger(inSize) && inSize > 0 && Number.isInteger(outSize) && outSize > 0)) return null;
  const scale = inSize / outSize;
  const filterscale = Math.max(1, scale);
  const support = LANCZOS_LOBES * filterscale;
  const taps = Math.ceil(support) * 2 + 1;
  const starts = new Int32Array(outSize);
  const counts = new Int32Array(outSize);
  const weights = new Float64Array(outSize * taps);
  const ss = 1 / filterscale;
  for (let i = 0; i < outSize; i++) {
    const center = (i + 0.5) * scale;
    // C's (int), which truncates toward zero, as Pillow rounds it.
    const first = Math.max(0, Math.trunc(center - support + 0.5));
    const count = Math.min(inSize, Math.trunc(center + support + 0.5)) - first;
    let sum = 0;
    for (let k = 0; k < count; k++) {
      const w = lanczos3((k + first - center + 0.5) * ss);
      weights[i * taps + k] = w;
      sum += w;
    }
    if (sum !== 0) for (let k = 0; k < count; k++) weights[i * taps + k] /= sum;
    starts[i] = first;
    counts[i] = count;
  }
  return { taps, starts, counts, weights };
}

/// lanczosWeights as the shrink's shaders read them, a row of a float
/// texture a sample: where it starts, then its `taps` weights.
export function lanczosRows(w) {
  const stride = w.taps + 1;
  const rows = new Float32Array(w.starts.length * stride);
  for (let i = 0; i < w.starts.length; i++) {
    rows[i * stride] = w.starts[i];
    for (let k = 0; k < w.taps; k++) rows[i * stride + 1 + k] = w.weights[i * w.taps + k];
  }
  return rows;
}

// The tab's title while a session runs: the connection's name, so several
// sessions in browser tabs are told apart once the bar has tucked away (the
// Island's "Later"). The plain title when no connection is named.
export function sessionTabTitle(name) {
  return name ? `${name} — remo` : 'remo — web client';
}

// A tab favicon as a PNG data URL: a filled circle in the connection's
// colour, the dot (`.tag`) the page draws everywhere else, drawn on an
// injected canvas (the page passes a real one, the tests a fake) so the
// colour that marks the session bar marks the tab too. A PNG and not an SVG
// data URL, since Safari does not show SVG favicons.
export function faviconDataUrl(canvas, colour) {
  const size = 32;
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext('2d');
  ctx.clearRect(0, 0, size, size);
  ctx.fillStyle = colour;
  ctx.beginPath();
  // Two thirds of the 14 px radius it first had, which filled the tab's
  // icon nearly to its edges (the maintainer's ask of 2026-11-02).
  ctx.arc(size / 2, size / 2, ((size / 2 - 2) * 2) / 3, 0, 2 * Math.PI);
  ctx.fill();
  return canvas.toDataURL('image/png');
}

// Wheel deltas arrive in pixels, lines or pages and, from a trackpad, as
// many small steps. A notch is 120 units per WHEEL_STEP_PX, and each step is
// sent as the units it is worth rather than held back until a whole notch
// has built up: grd passes a rotation on as rotation / 120 of a notch
// (rdp_input_mouse_event), so a fraction scrolls a fraction, and a trackpad
// scroll starts with the first step instead of after 50 px. `acc` ({x, y}) keeps,
// per axis, the pixels worth less than a unit, for the next event.
export const WHEEL_STEP_PX = 50;
// At most this many notches a wheel event, a million pixels' worth, so a
// finite but absurd delta cannot make a list of commands without end, nor
// leave a carry too large to subtract from exactly (BR-18).
export const MAX_WHEEL_NOTCHES = 20000;
export function wheelUnits(acc, axis, delta, deltaMode, pageSize) {
  if (!delta) return 0;
  const px = deltaMode === 1 ? delta * (WHEEL_STEP_PX / 3)  // lines: 3 per notch
           : deltaMode === 2 ? delta * pageSize               // pages
           : delta;
  // One NaN or infinity in the carry would stay there for good, and make
  // wheelRotations loop for ever (BR-18): such an event scrolls nothing.
  if (!Number.isFinite(px)) return 0;
  const most = MAX_WHEEL_NOTCHES * WHEEL_STEP_PX;
  acc[axis] += Math.max(-most, Math.min(most, px));
  // A billionth of a unit of slack: the carry is a sum of float
  // subtractions, and a total that should be exactly 3.0 units arrives as
  // 2.9999..., which truncating would turn into 2 and lose a unit.
  const exact = acc[axis] * 120 / WHEEL_STEP_PX;
  const units = Math.trunc(exact + Math.sign(exact) * 1e-9);
  acc[axis] -= units * WHEEL_STEP_PX / 120;
  return units;
}

// The WM_MOUSEWHEEL rotations to send for one wheel event on `axis`, none
// larger than a notch (the wire field is nine bits). A positive deltaY
// scrolls down, which is a negative rotation; a positive deltaX scrolls
// right, which is a positive one.
export function wheelRotations(acc, axis, delta, deltaMode, pageSize) {
  let left = wheelUnits(acc, axis, delta, deltaMode, pageSize) * (axis === 'y' ? -1 : 1);
  const rotations = [];
  while (left !== 0) {
    const r = Math.max(-120, Math.min(120, left));
    rotations.push(r);
    left -= r;
  }
  return rotations;
}

// Split an AVCC/length-delimited frame into its NAL units: each is preceded
// by its own 4-byte big-endian length (ISO 14496-15). This is the form the
// wasm side hands over, the form a decoder configured with an avcC
// description takes, and the only form macOS VideoToolbox decodes; the Annex
// B scan and rewrite that used to run here are in the wasm crate now
// (WASM-07). A length the buffer cannot hold ends the walk: the rest is not
// a NAL and is not guessed at.
export function avccNals(bytes) {
  const nals = [];
  let p = 0;
  while (p + 4 <= bytes.length) {
    const len = ((bytes[p] << 24) | (bytes[p + 1] << 16) | (bytes[p + 2] << 8) | bytes[p + 3]) >>> 0;
    p += 4;
    if (len === 0 || p + len > bytes.length) break;
    nals.push(bytes.subarray(p, p + len));
    p += len;
  }
  return nals;
}

// The H.264 chunks handed to the page's VideoDecoder and not yet finished
// with, by the timestamp each was decoded under: where to draw its picture,
// when it went in, and the RDPGFX frame it belongs to. `report(frameId)` is
// called exactly once per chunk, whatever became of it -- output, pushed out
// of a full ledger, lost to a decoder error or reset, or never answered
// within `maxAgeMs` -- because the session acknowledges a frame only when all
// its chunks are reported, and a frame never acknowledged stops the server
// (docs/design/2026-09-23-frame-acks.md). A chunk the page never submits it
// reports itself, straight away. `report` is also handed the entry, for a
// caller whose report depends on what the chunk was (surfaceDecoders' picture
// asked back).
/// How long a chunk may wait for its picture before it is reported without.
export const DECODE_MAX_AGE_MS = 1000;
export function decodeLedger({ report, limit = 64, maxAgeMs = DECODE_MAX_AGE_MS }) {
  const pending = new Map();
  const finish = (ts) => {
    const entry = pending.get(ts);
    if (entry === undefined) return undefined;
    pending.delete(ts);
    report(entry.frameId, entry);
    return entry;
  };
  return {
    add(ts, entry) {
      // A chunk already under `ts` is reported before it is replaced, or it
      // would never be (unreachable while timestamps step per chunk).
      finish(ts);
      pending.set(ts, entry);
      if (pending.size > limit) finish(pending.keys().next().value);
    },
    // The decoder output the chunk decoded under `ts`: its entry, reported.
    take: finish,
    // The same, taken out and not reported: the caller reports it, once.
    claim(ts) {
      const entry = pending.get(ts);
      pending.delete(ts);
      return entry;
    },
    dropAll() {
      for (const ts of [...pending.keys()]) finish(ts);
    },
    sweep(now) {
      for (const [ts, entry] of [...pending]) {
        if (now - entry.t > maxAgeMs) finish(ts);
      }
    },
    // `change(entry)` for each chunk still being decoded.
    each(change) {
      for (const entry of pending.values()) change(entry);
    },
    get size() { return pending.size; },
  };
}

// Present decoded frames at most once per display refresh.
//
// A VideoDecoder emits frames as fast as it decodes them, which under a
// burst (a keyframe after a resize, a catch-up after a slow tab) is faster
// than the display refreshes, and every draw the compositor never shows is
// work done on the main thread for nothing. Holding the newest frame and
// drawing it from requestAnimationFrame bounds that at one draw per refresh
// and shows the freshest picture rather than the oldest (WASM-17).
//
// A VideoFrame owns a decoded buffer until it is closed, and a decoder whose
// frames are not closed stops producing, so every frame this holds is closed
// exactly once: the overtaken ones as they are replaced, the drawn one right
// after it is drawn, and whatever is still held when the session drops it.
//
// `draw`, `close` and `schedule` are the page's (drawImage, VideoFrame.close
// and requestAnimationFrame); nothing here touches the DOM, so it is tested
// without one. `schedule(present, frame)` is also told the frame that asked
// for the refresh: with one window the page ignores it, and Use all screens
// runs the refresh on the animation frames of the window that shows that
// frame (`windowSchedule`), since a hidden tab's stop. If `schedule`
// returns a function, each later frame offered before that refresh runs is
// handed to it, so windowSchedule can move the refresh to that frame's
// window; requestAnimationFrame returns a number, so the one-window page
// is scheduled once per refresh as before.
//
// `inherit(overtaken, frame)`, where given, is called as a frame overtakes
// one never drawn, for what the overtaken one alone was to paint.
//
// `draw(frame)` answers true when it painted the frame, and only such a
// frame counts as drawn. Use all screens paints a picture only in the view
// whose part holds its origin, and one it closed unpainted showed in the
// debug overlay as a monitor's frame that no view had shown (item 7's desk
// check). Anything but true is nothing painted, so a draw that does not
// answer claims nothing.
/// Narrow `ctx`'s clip to the rectangles a decoded picture's stream named
/// as the server's (`rects`, desktop pixels, the wasm's from core's
/// PictureClip::painted, MS-RDPEGFX 2.2.4.4's regionRects), each moved by
/// (`-dx`, `-dy`) for a view that starts there; with no list nothing is
/// narrowed and the whole of the picture's clip is painted. False when the
/// list is empty: nothing of the picture is to be painted. A Windows server
/// codes a video's rectangle alone, and the rest of each decoded picture is
/// the decoder's green, while it draws the desktop around it in other
/// codecs (SC-19 of docs/audit/2026-11-16-server-compatibility.md).
export function clipToRects(ctx, rects, dx, dy) {
  if (!Array.isArray(rects)) return true;
  if (!rects.length) return false;
  ctx.beginPath();
  for (const r of rects) ctx.rect(r.x - dx, r.y - dy, r.width, r.height);
  ctx.clip();
  return true;
}

/// The pixels of `rect` ({ x, y, width, height }, the picture's own pixels
/// from its top-left corner) of a decoded picture, red first, four bytes
/// each: what core asks back of a picture on a surface it composes
/// (docs/design/2026-11-17-a-video-among-the-desktop.md). By
/// VideoFrame.copyTo with `format: 'RGBA'` (WebCodecs 9.4.5 and 9.6), which
/// converts by the frame's own colour space; where the browser's copyTo
/// gives another format, or refuses, by `readDrawn(frame, x, y, width,
/// height)`, the page's drawing of the rectangle read back off a canvas,
/// and where there is none the promise rejects.
///
/// The corner must be even: a 4:2:0 picture is copied from its chroma grid
/// alone (WebCodecs' Verify Rect Offset Alignment), and Chrome 158 asked
/// for an odd corner copies from the even one before it without a word
/// (measured 2026-11-17), a picture one pixel out of place. Core asks for
/// even corners only; one that is odd here is refused, never shifted.
export async function framePixels(frame, rect, readDrawn) {
  const visible = frame.visibleRect || {};
  const x = (visible.x || 0) + rect.x, y = (visible.y || 0) + rect.y;
  const { width, height } = rect;
  if (!(width > 0 && height > 0) || x % 2 !== 0 || y % 2 !== 0) {
    throw new RangeError('a rectangle that cannot be copied from a 4:2:0 picture');
  }
  const bytes = new Uint8Array(width * height * 4);
  let copied = false;
  try {
    const layout = await frame.copyTo(bytes, { rect: { x, y, width, height }, format: 'RGBA' });
    // One plane of four bytes a pixel is RGBA; anything else is the frame's
    // own format, from a copyTo that does not know `format`.
    copied = Array.isArray(layout) && layout.length === 1 && layout[0].stride === width * 4 && layout[0].offset === 0;
  } catch (e) {
    if (!readDrawn) throw e;
  }
  if (copied) return bytes;
  if (!readDrawn) throw new TypeError('copyTo gave no RGBA');
  const drawn = readDrawn(frame, x, y, width, height);
  if (!drawn || drawn.length !== bytes.length) throw new TypeError('the picture could not be read back');
  return drawn;
}

/// The most rectangles two pictures' lists make together before they are
/// taken as the one that bounds them.
const MAX_PICTURE_RECTS = 256;

/// The rectangles of a picture that overtook one never painted: both
/// lists, since the newer decoded picture holds what the older coded too;
/// undefined, the whole picture, when either had no list; past
/// MAX_PICTURE_RECTS, the one rectangle that bounds them.
export function mergedRects(overtaken, next) {
  if (!Array.isArray(overtaken) || !Array.isArray(next)) return undefined;
  const all = overtaken.concat(next);
  if (all.length <= MAX_PICTURE_RECTS) return all;
  const x = Math.min(...all.map((r) => r.x)), y = Math.min(...all.map((r) => r.y));
  return [{ x, y, width: Math.max(...all.map((r) => r.x + r.width)) - x, height: Math.max(...all.map((r) => r.y + r.height)) - y }];
}

/// `rects`, a picture's rectangles, less `cut`, a rectangle a bitmap was
/// painted on after the picture was sent: a bitmap is painted as it comes
/// and an H.264 picture a decode and an animation frame later, so without
/// this a video's last picture painted over what the server drew in its
/// place (SC-19). Each rectangle the cut meets leaves the bands above and
/// below it and the pieces beside it. A list that would pass
/// MAX_PICTURE_RECTS loses the rectangles the cut meets whole, so it never
/// grows without bound and never paints over the bitmap. No list, the whole
/// picture, stays none.
export function rectsLess(rects, cut) {
  if (!Array.isArray(rects)) return rects;
  const right = cut.x + cut.width, bottom = cut.y + cut.height;
  if (!(cut.width > 0 && cut.height > 0)) return rects;
  const meets = (r) => r.x < right && cut.x < r.x + r.width && r.y < bottom && cut.y < r.y + r.height;
  if (!rects.some(meets)) return rects;
  const out = [];
  for (const r of rects) {
    if (!meets(r)) { out.push(r); continue; }
    const top = Math.max(r.y, cut.y), low = Math.min(r.y + r.height, bottom);
    if (r.y < top) out.push({ x: r.x, y: r.y, width: r.width, height: top - r.y });
    if (low < r.y + r.height) out.push({ x: r.x, y: low, width: r.width, height: r.y + r.height - low });
    if (r.x < cut.x) out.push({ x: r.x, y: top, width: cut.x - r.x, height: low - top });
    if (right < r.x + r.width) out.push({ x: right, y: top, width: r.x + r.width - right, height: low - top });
  }
  return out.length <= MAX_PICTURE_RECTS ? out : rects.filter((r) => !meets(r));
}

export function framePresenter({ draw, close, schedule, inherit }) {
  let pending = null;
  let scheduled = false;
  let moveTo = null;
  // What Statistics reads. A picture that lags behind the server
  // looks exactly like one that is keeping up, and the drop count is the
  // difference; this is the only place that knows, because it is the only
  // place a frame is overtaken. A frame painted nowhere is neither: it was
  // not overtaken, and nobody saw it.
  let frames = 0;
  let dropped = 0;
  const present = () => {
    scheduled = false;
    moveTo = null;
    const frame = pending;
    pending = null;
    if (!frame) return;
    // Closed even when `draw` throws: an unclosed frame holds the decoder's
    // buffer (WebCodecs 9.4).
    let painted = false;
    try {
      painted = draw(frame) === true;
    } finally {
      close(frame);
    }
    if (painted) frames++;
  };
  return {
    offer(frame) {
      if (pending) {
        // What the overtaken picture alone was to paint goes to the one
        // that overtakes it (`inherit`, the rectangles its stream named),
        // before it is closed.
        if (inherit) inherit(pending, frame);
        close(pending);
        dropped++;
      }
      pending = frame;
      if (!scheduled) {
        scheduled = true;
        const again = schedule(present, frame);
        moveTo = typeof again === 'function' ? again : null;
      } else if (moveTo) {
        moveTo(frame);
      }
    },
    // `change(picture)` for the picture waiting for its refresh, if any:
    // surfaceDecoders' way to what a later bitmap takes from it.
    revise(change) {
      if (pending) change(pending);
    },
    discard() {
      // Not a drop: the session threw the picture away (a resize, a
      // redirect), which is not the page failing to keep up.
      if (pending) close(pending);
      pending = null;
    },
    counts() {
      return { frames, dropped };
    },
  };
}

// Use all screens' `schedule` for framePresenter: each refresh on the
// animation frames of the window whose view shows the picture.
//
// With the tab hidden its animation frames stop, for as long as it stays
// hidden, while the companion's kept their rate and drew every picture
// (spike 2, 383 s). So a picture goes on the frames of the window that
// shows it, and nothing else goes on the companion's.
//
// A callback queued on a window that goes away never runs, and a presenter
// that is still waiting for it never schedules that surface again. So this
// keeps each window's pending callbacks, and `gone(view)`, called at that
// window's pagehide, hands them to the tab's frames, where the presenter
// runs, the page's draw finds no view to draw in, and the picture is
// closed. Later pictures of that view go to the tab too. Each callback runs
// once, whichever window gets to it.
//
// A presenter asks for one refresh and waits for it, however many pictures
// come meanwhile. So a refresh queued for a picture shown nowhere, or by
// the tab, would hold that surface to the tab's frames even once its
// pictures are the companion's. A padded monitor's first picture used to
// be such a picture, at its unmapped surface's origin until core saw the
// copy that places it, which can be in no part or in the tab's. Core holds
// that frame until its copy places it now (CLAUDE.md, H.264 / AVC), so a
// picture in no part is a server's or a layout's oddity, such as a frame
// core handed on before any copy placed it, which the page says at debug
// (drawInView); this keeps one from freezing its monitor all the same.
// `schedule` returns where framePresenter hands each later picture of that
// refresh, and a picture of a live window the refresh is not on yet queues
// it there too. A later picture of no window moves nothing: the refresh is
// on a window already, or on the tab once its window goes.
//
// `tab(fn)` is the tab's requestAnimationFrame, `frames[view](fn)` that
// view's window's (wrapped, like every browser function handed in here, so
// it is called as a method), and `viewOf(picture)` the view that shows the
// picture (its `part`, the wasm's, which names the view that draws it) or
// anything else for none. A view with no window here, or a lookup or a
// window that throws, goes to the tab.
export function windowSchedule({ tab, frames, viewOf }) {
  const pending = frames.map(() => new Set());
  const gone = frames.map(() => false);
  const isView = (v) => Number.isInteger(v) && v >= 0 && v < frames.length;
  return {
    schedule(fn, picture) {
      let ran = false;
      let onTab = false;
      const on = new Set();
      const once = (t) => {
        if (ran) return;
        ran = true;
        for (const view of on) pending[view].delete(once);
        fn(t);
      };
      const toTab = () => {
        if (onTab) return;
        onTab = true;
        tab(once);
      };
      const place = (p, first) => {
        if (ran) return;
        let view;
        try { view = viewOf(p); } catch (_) { view = undefined; }
        if (!isView(view) || gone[view]) { if (first) toTab(); return; }
        if (on.has(view)) return;
        on.add(view);
        pending[view].add(once);
        try {
          frames[view](once);
        } catch (_) {
          toTab();
        }
      };
      place(picture, true);
      return (p) => place(p, false);
    },
    gone(view) {
      if (!isView(view)) return;
      gone[view] = true;
      const handed = [...pending[view]];
      pending[view].clear();
      for (const once of handed) tab(once);
    },
  };
}

// Build the WebCodecs config for AVCC/"avc" mode from a keyframe's SPS and PPS:
// { codec, description } where description is an avcC box (ISO 14496-15). macOS
// VideoToolbox decodes reliably only in this mode; fed Annex B with no
// description it accepts frames and outputs nothing. Returns null when the
// keyframe lacks an SPS or PPS, because an avcC box carries both; the caller
// waits for a keyframe that carries both rather than configuring without a
// description, which would put the decoder in Annex B mode, and the frames
// that reach it are length-prefixed (WASM-07).
//
// The codec string comes from the stream's own SPS rather than a guess:
// gnome-remote-desktop sends High profile (profile_idc 100) and a hardware
// decoder such as VideoToolbox honours the string configure() was given,
// emitting black where the picture uses coding tools its (wrongly Baseline)
// session does not expect.
//
// A stated departure from ISO/IEC 14496-15 5.3.3.1.2: for profile_idc 100,
// 110, 122 and 144 (grd's is 100) the record should end with chroma_format,
// bit_depth_luma_minus8, bit_depth_chroma_minus8 and
// numOfSequenceParameterSetExt, which this one leaves out, since writing
// them means reading the SPS's Exp-Golomb fields. Chrome and VideoToolbox
// take the record without them (BR-19); a decoder that does not is the
// moment to add the tail.
export function h264AvcConfig(bytes) {
  let sps = null, pps = null;
  for (const nal of avccNals(bytes)) {
    const type = nal[0] & 0x1f;
    if (type === 7 && !sps) sps = nal;
    else if (type === 8 && !pps) pps = nal;
  }
  if (!sps || !pps || sps.length < 4) return null;
  const hex = (v) => v.toString(16).toUpperCase().padStart(2, '0');
  const codec = 'avc1.' + hex(sps[1]) + hex(sps[2]) + hex(sps[3]);
  const desc = new Uint8Array(11 + sps.length + pps.length);
  let p = 0;
  desc[p++] = 1;             // configurationVersion
  desc[p++] = sps[1];        // AVCProfileIndication
  desc[p++] = sps[2];        // profile_compatibility
  desc[p++] = sps[3];        // AVCLevelIndication
  desc[p++] = 0xff;          // 6 bits reserved + lengthSizeMinusOne = 3 (4-byte)
  desc[p++] = 0xe1;          // 3 bits reserved + numOfSequenceParameterSets = 1
  desc[p++] = (sps.length >> 8) & 0xff;
  desc[p++] = sps.length & 0xff;
  desc.set(sps, p); p += sps.length;
  desc[p++] = 1;             // numOfPictureParameterSets = 1
  desc[p++] = (pps.length >> 8) & 0xff;
  desc[p++] = pps.length & 0xff;
  desc.set(pps, p);
  return { codec, description: desc };
}

/// The most surfaces the page decodes at once: remo-core's MAX_SURFACES
/// (protocol/rdpgfx), the most a server may hold, which
/// remo-wasm/tests/page_spellings.rs holds this to.
export const MAX_SURFACE_DECODERS = 256;

/// Keep `chunk`, a keyframe as onH264 has it, as its surface's last in
/// `kept`, a Map by surface id, with a copy of its bytes (the chunk's own
/// buffer goes to the worker): the newest last, and the surface whose last
/// keyframe is oldest forgotten past MAX_SURFACE_DECODERS, as the decoders
/// forget a surface core no longer holds (Q2-02 in
/// docs/audit/2026-11-06-release-review/).
export function keepLastKeyframe(kept, chunk) {
  kept.delete(chunk.surfaceId);
  kept.set(chunk.surfaceId, { ...chunk, data: chunk.data.slice() });
  for (const id of kept.keys()) {
    if (kept.size <= MAX_SURFACE_DECODERS) break;
    kept.delete(id);
  }
}

// The page's H.264 decoding, one stream per RDPGFX surface.
//
// gnome-remote-desktop encodes one H.264 stream per surface and makes one
// surface per monitor, and every wire-to-surface command names its surface
// (MS-RDPEGFX 2.2.2.1 surfaceId, which reaches here as `surfaceId`). Fed to
// one decoder, two streams break each other's reference frames; held by one
// presenter, the busier monitor's pictures overtake the idler one's, which
// is then never drawn. So each surface gets, the first time a chunk of it
// arrives, a VideoDecoder of its own, configured from that surface's first
// keyframe carrying an SPS and PPS, with its own timestamps, its own
// decodeLedger and its own framePresenter.
//
// A ledger belongs to one decoder instance, not to the surface: a decoder
// that fails or is dropped has every chunk in its ledger reported as it
// goes, and the next chunk of that surface starts a fresh decoder and
// ledger. Its callbacks keep working on what they were made with and check
// that it is still the surface's current one, so a picture or an error that
// arrives from it afterwards takes nothing of its successor's; such a
// picture is closed and not drawn. That is the whole of the exactly-once
// rule for reports (docs/design/2026-09-23-frame-acks.md): every path out of
// `accept` either reports the chunk at once or puts it in the current
// ledger, and a ledger is emptied, reporting, whenever its decoder goes.
//
// Everything the browser provides is injected, so this is tested without
// one: `createDecoder(init)` is `new VideoDecoder(init)` (null when the
// browser has none), `encodedChunk(init)` is `new EncodedVideoChunk(init)`,
// `config` holds the configure() keys besides codec and description,
// `report(frameId)` is the session's frame_decoded, `draw(picture)` paints
// `{ frame, surfaceId, x, y, width, height, visibleWidth, visibleHeight }`
// and answers true if it painted any of it (framePresenter's `draw`),
// `closeFrame` is VideoFrame.close, `squareFrame(frame, width, height)` is
// `new VideoFrame(frame, { displayWidth: width, displayHeight: height })`,
// `schedule` is requestAnimationFrame
// (handed each surface's presenter, so it is told the picture too, as
// framePresenter says) and
// `now` is performance.now, the clock of a chunk's age, a decode's time and
// how long ago each surface's last picture was drawn. `on` hears about what
// the page logs or counts: `configured(surfaceId, codec)`,
// `decoded(surfaceId, ms)`, `gone(surfaceId)`, a surface's decoder gone
// (by its error, dropAll or close) once what it held is reported, so the
// page's wait for its first picture ends with it, `warn(message, error)`,
// and `failed(surfaceId, error, { unsupported, codec })`, a decoder error,
// said after its `gone`. After most, the page
// asks the server for a keyframe. `unsupported` says the browser closed the
// decoder with NotSupportedError, refusing the configuration asked for: it
// is not asked for again this session, and every chunk that would need it is
// reported at once, so the page asks for no keyframe and says so instead.
// Each keyframe that would need it is `failed` again, with the refusal it
// got, so the page says so again after a redirect's 'connected' has cleared
// its status line.
//
// A chunk with `kept` (a ticket) is a picture the page keeps for core
// (docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md): it is
// decoded and reported like any other, never offered to the presenter, and
// kept. One paint queue holds what core painted (`bitmap(rect, draw)`) and
// what it says of kept pictures (`show(ticket)`, `release(ticket)`) in the
// order they came: a show draws its picture by `draw`, as the presenter
// would, and waits for its decode, everything after it waiting with it,
// never longer than a chunk may wait for its decode, after which the
// picture is taken as lost and shows nothing; a release closes it. A read
// (`read({ ticket, x, y, width, height })`) is answered outside the queue,
// as soon as the picture has decoded: `pixels(ticket, bytes)`, once, with
// the rectangle's pixels as `copyPixels(frame, rect)` resolves them
// (framePixels), or with none where no picture came (dropped, refused,
// lost with its decoder, swept) or the copy failed or took longer than a
// chunk may wait. Core draws nothing more of the remote desktop until that
// answer, so it is never left out. `queued()` says whether anything waits,
// so a caller whose bitmap is a view of memory that changes copies it
// first.
//
// It holds at most MAX_SURFACE_DECODERS surfaces, core's own bound: core
// tells the page of no deleted surface, so a surface past it is one core
// has deleted, and the surface fed longest ago is dropped, its ledger
// reported and its `gone` said, and its Statistics row with it, before a
// new one opens (Q2-02 in docs/audit/2026-11-06-release-review/).
export function surfaceDecoders({
  createDecoder, encodedChunk, config = {}, report, pixels, copyPixels, draw, closeFrame, squareFrame, schedule, now,
  limit, maxAgeMs, on = {},
}) {
  const surfaces = new Map();
  let closed = false;
  // The pictures kept for core, by ticket: { state, picture }, the state
  // 'pending' until its decoder answers, 'decoded' with the picture as
  // `draw` takes it, 'failed' when none came, or 'released' while a picture
  // core has let go is still being decoded.
  const keptPictures = new Map();
  // What core painted and said of kept pictures, in the order it came:
  // { bitmap: draw } or { show: ticket } or { release: ticket }.
  const queue = [];
  // The reads of pictures not yet decoded, by ticket.
  const reads = new Map();
  // A chunk the page is done with: its frame reported, and a picture kept
  // for core that came to nothing known as one.
  const done = (frameId, kept) => {
    report(frameId);
    if (kept !== undefined && kept !== null) settleKept(kept, null);
  };
  // A kept picture's decode has ended: with `picture`, the picture as
  // `draw` takes it, or with none.
  function settleKept(ticket, picture) {
    const k = keptPictures.get(ticket);
    if (!k || k.state === 'released') {
      if (picture) closeFrame(picture.frame);
      keptPictures.delete(ticket);
      answerReads(ticket);
      return;
    }
    if (k.state !== 'pending') {
      if (picture) closeFrame(picture.frame);
      return;
    }
    k.state = picture ? 'decoded' : 'failed';
    k.picture = picture;
    answerReads(ticket);
    pump();
  }
  // Everything at the queue's head that can be done now, in order: a show
  // stops it until its picture's decode has ended.
  function pump() {
    while (queue.length) {
      const item = queue[0];
      if (item.show !== undefined) {
        const k = keptPictures.get(item.show);
        if (k && k.state === 'pending') return;
        if (k && k.state === 'decoded' && draw(k.picture) === true) keptFor(k.picture.surfaceId).drawnAt = now();
      } else if (item.release !== undefined) {
        const k = keptPictures.get(item.release);
        if (k && k.state === 'pending') k.state = 'released';
        else {
          if (k && k.picture) closeFrame(k.picture.frame);
          keptPictures.delete(item.release);
        }
      } else {
        item.bitmap();
      }
      queue.shift();
    }
  }
  // The reads of `ticket` that waited for its decode, answered now.
  function answerReads(ticket) {
    const waiting = reads.get(ticket);
    if (!waiting) return;
    reads.delete(ticket);
    for (const asked of waiting) readKept(asked);
  }
  // A read of a kept picture: answered from its frame once it has decoded,
  // with none where it never will, held until then.
  function readKept(asked) {
    const k = keptPictures.get(asked.ticket);
    if (k && k.state === 'pending') {
      if (!reads.has(asked.ticket)) reads.set(asked.ticket, []);
      reads.get(asked.ticket).push(asked);
      return;
    }
    if (!k || k.state !== 'decoded') {
      if (pixels) pixels(asked.ticket, undefined);
      return;
    }
    copyOut(asked, k.picture.frame);
  }
  // Every kept picture and everything the queue holds let go: a resize, a
  // redirect, a session's end, a video given up. A read still owed is
  // answered with none.
  function forgetKept() {
    queue.length = 0;
    for (const [ticket, k] of keptPictures) {
      if (k.picture) closeFrame(k.picture.frame);
      keptPictures.delete(ticket);
    }
    for (const ticket of [...reads.keys()]) answerReads(ticket);
  }
  // The copies being made of kept pictures, each answered once: by its
  // copy, or by the sweep when the copy takes longer than a chunk may.
  const copies = new Set();
  const copyMaxMs = maxAgeMs === undefined ? DECODE_MAX_AGE_MS : maxAgeMs;
  let copyFailedSaid = false;
  function copyOut(asked, frame) {
    const copy = { t: now(), giveUp: null };
    const answer = (bytes) => {
      if (!copies.delete(copy)) return;
      if (pixels) pixels(asked.ticket, bytes);
    };
    copy.giveUp = () => answer(undefined);
    copies.add(copy);
    const failed = (e) => {
      if (!copyFailedSaid) {
        copyFailedSaid = true;
        hook('warn', 'H.264 picture could not be read back, so its place stays as it was (said once)', e);
      }
      answer(undefined);
    };
    let copying;
    try {
      copying = copyPixels(frame, { x: asked.x, y: asked.y, width: asked.width, height: asked.height });
    } catch (e) {
      failed(e);
      return;
    }
    // The frame stays open: it is the kept picture's, closed at its release.
    Promise.resolve(copying).then(answer, failed);
  }
  // Whether a frame that could not be given square pixels was said, once a
  // session: it is drawn as it came, sharp everywhere but Chrome on Windows.
  let unsquareSaid = false;
  // The configurations the browser refused, by configKey. WebCodecs'
  // configure() returns before it knows, and the control message it queues
  // closes the decoder with NotSupportedError when Check Configuration
  // Support says no (WebCodecs 4.5 configure(), 4.6 Close VideoDecoder),
  // which is what reaches error(). Not asked for again this session, by
  // choice rather than because it must fail: 7.1 notes that support for a
  // configuration can change with load and resources. But tried at every
  // keyframe, one the page asked for after each refusal, it cost a full
  // refresh from the server each time for as long as the browser refused.
  // Keyed by what configure() is given, so a keyframe whose SPS differs,
  // such as the one after a resize, is tried again; each holds the error
  // it was refused with.
  const unsupported = new Map();
  const configKey = (avc) => avc.codec + ' ' + Array.from(avc.description).join(',');
  // The counts of presenters already dropped, so Statistics' totals do
  // not fall back every time a surface's decoder is rebuilt.
  let retired = { frames: 0, dropped: 0 };
  // Per surface of the current desktop: the counts of its decoders that
  // failed, and when its last picture was painted. A decoder error replaces
  // the decoder, not the monitor, whose last picture is no more recent for
  // it. A surface's row ends with dropAll, the desktop going, or with the
  // bound (makeRoom): the surface it drops takes its row, and rows of
  // surfaces with no decoder now are pruned past it.
  const kept = new Map();
  const keptFor = (surfaceId) => {
    if (!kept.has(surfaceId)) kept.set(surfaceId, { frames: 0, dropped: 0, drawnAt: null });
    return kept.get(surfaceId);
  };
  const hook = (name, ...args) => { if (on[name]) on[name](...args); };
  // Each surface's turn of its latest chunk, for the bound.
  let fed = 0;

  // Room for one more surface: the one fed longest ago dropped, with its
  // row, and the rows of surfaces with no decoder now, oldest first, while
  // there are more than the bound.
  function makeRoom() {
    if (surfaces.size >= MAX_SURFACE_DECODERS) {
      let oldest = null;
      for (const s of surfaces.values()) if (oldest === null || s.fed < oldest.fed) oldest = s;
      drop(oldest);
      kept.delete(oldest.surfaceId);
    }
    for (const id of [...kept.keys()]) {
      if (kept.size < MAX_SURFACE_DECODERS) break;
      if (!surfaces.has(id)) kept.delete(id);
    }
  }

  function open(surfaceId) {
    makeRoom();
    const s = {
      fed: 0,
      surfaceId, decoder: null, timestamp: 0, codec: null, configKey: null,
      ledger: decodeLedger({ report: (frameId, entry) => done(frameId, entry && entry.kept), limit, maxAgeMs }),
      presenter: framePresenter({
        draw(picture) {
          const painted = draw(picture) === true;
          if (painted) keptFor(surfaceId).drawnAt = now();
          return painted;
        },
        close: (p) => closeFrame(p.frame),
        schedule,
        // A picture overtaken leaves the rectangles it was to paint to the
        // one that overtook it (SC-19).
        inherit(overtaken, next) { next.rects = mergedRects(overtaken.rects, next.rects); },
      }),
      // Where the surface's latest chunk said it is, and its part and clip,
      // for a picture whose own chunk was already reported (swept, or pushed
      // out) when it came.
      at: { x: 0, y: 0, visibleWidth: 0, visibleHeight: 0, part: null, clip: null, rects: undefined },
    };
    const current = () => surfaces.get(surfaceId) === s;
    let decoder = null;
    try {
      decoder = createDecoder({
        output(frame) {
          if (!current()) { closeFrame(frame); return; }
          const entry = s.ledger.claim(frame.timestamp);
          if (entry) report(entry.frameId);
          if (entry) hook('decoded', surfaceId, now() - entry.t);
          const where = entry || s.at;
          // Drawn at the decoded picture's own size, not its display size:
          // the server's SPS carries a non-1:1 sample aspect ratio, and the
          // visible rectangle is the pixel grid the mouse is on.
          const vr = frame.visibleRect;
          if (vr) frame = squared(frame, vr.width, vr.height);
          const picture = {
            frame, surfaceId, x: where.x, y: where.y,
            width: vr ? vr.width : (frame.codedWidth || frame.displayWidth),
            height: vr ? vr.height : (frame.codedHeight || frame.displayHeight),
            visibleWidth: where.visibleWidth, visibleHeight: where.visibleHeight,
            part: where.part, clip: where.clip, rects: where.rects,
          };
          // A picture kept for core is drawn at its show, in its place among
          // what core painted, and never by the presenter; one whose chunk
          // was given up, of a surface core composes, is drawn nowhere.
          if (entry && entry.kept !== undefined && entry.kept !== null) { settleKept(entry.kept, picture); return; }
          if (!entry && where.kept !== undefined && where.kept !== null) { closeFrame(picture.frame); return; }
          s.presenter.offer(picture);
        },
        error(e) {
          if (!current()) return;
          const refused = Boolean(e) && e.name === 'NotSupportedError' && s.configKey !== null;
          if (refused) unsupported.set(s.configKey, e);
          drop(s);
          hook('failed', surfaceId, e, { unsupported: refused, codec: s.codec });
        },
      });
    } catch (e) {
      hook('warn', 'H.264 decoder could not be made', e);
    }
    if (!decoder) return null;
    s.decoder = decoder;
    surfaces.set(surfaceId, s);
    return s;
  }

  // `frame` with square pixels, its display size its visible `width` x
  // `height`. Drawing at the visible size is not enough: Chrome on Windows
  // drew a frame by way of its display size, which grd's sample aspect ratio
  // makes wider (1.0031 at 2486x1398), stretching each picture and shrinking
  // it back, so every vertical edge smeared over two pixels
  // (docs/testing/test-server.md). The frame made is a new reference to the same
  // picture (WebCodecs 9.4.2, Initialize Frame From Other Frame), and the
  // decoder's is closed. A frame with no display size, or the right one,
  // goes as it came, and so does one that cannot be made, said once.
  function squared(frame, width, height) {
    const { displayWidth, displayHeight } = frame;
    if (typeof displayWidth !== 'number' || (displayWidth === width && displayHeight === height)) return frame;
    let made;
    try {
      made = squareFrame(frame, width, height);
    } catch (e) {
      if (!unsquareSaid) {
        unsquareSaid = true;
        hook('warn', 'H.264 picture drawn with the display size the server gave it', e);
      }
      return frame;
    }
    closeFrame(frame);
    return made;
  }

  function drop(s) {
    if (surfaces.get(s.surfaceId) === s) surfaces.delete(s.surfaceId);
    try { s.decoder.close(); } catch (_) { /* already closed */ }
    s.presenter.discard();
    s.ledger.dropAll();
    const c = s.presenter.counts();
    retired = { frames: retired.frames + c.frames, dropped: retired.dropped + c.dropped };
    const p = keptFor(s.surfaceId);
    p.frames += c.frames;
    p.dropped += c.dropped;
    hook('gone', s.surfaceId);
  }

  function dropAll() {
    // The queue first: a picture the decoders' drop settles must not let a
    // bitmap of the desktop that is going be drawn on the next.
    forgetKept();
    for (const s of [...surfaces.values()]) drop(s);
    kept.clear();
  }

  // A bitmap was painted on `rect` (desktop pixels): no picture sent before
  // it paints there (rectsLess), whether it is still being decoded or waits
  // for its refresh. A picture kept for core is not cut: the paint queue
  // draws it and the bitmaps in core's order.
  function cutPictures(rect) {
    const cut = (p) => {
      if (Array.isArray(p.rects) && (p.kept === undefined || p.kept === null)) p.rects = rectsLess(p.rects, rect);
    };
    for (const s of surfaces.values()) {
      s.ledger.each(cut);
      s.presenter.revise(cut);
      cut(s.at);
    }
  }

  return {
    // One chunk as `onH264` gets it: { x, y, isKey, data, frameId,
    // surfaceId, visibleWidth, visibleHeight, part, clip, rects }. `part` and
    // `clip` are where its picture is painted, made by the wasm with core's
    // picture_clip when the chunk arrived (R11 of
    // docs/design/2026-10-02-page-geometry-onto-core.md), carried to the
    // picture as its origin is.
    // A bitmap core painted on `rect` (desktop pixels), drawn by `draw`:
    // no picture sent before it paints there (cutPictures), and it is
    // drawn now unless a show waits before it, after which it is drawn in
    // its turn. True when drawn now.
    bitmap(rect, draw) {
      cutPictures(rect);
      if (!queue.length) { draw(); return true; }
      queue.push({ bitmap: draw });
      return false;
    },
    // Whether anything waits in the paint queue.
    queued() { return queue.length > 0; },
    // Core's step for a kept picture: draw it now, in its place.
    show(ticket) {
      if (closed) return;
      queue.push({ show: ticket });
      pump();
    },
    // Core's step for a kept picture: it needs it no more.
    release(ticket) {
      if (closed) return;
      queue.push({ release: ticket });
      pump();
    },
    // Core's read of a kept picture's pixels.
    read(asked) {
      if (closed) { if (pixels) pixels(asked.ticket, undefined); return; }
      readKept(asked);
    },
    accept(chunk) {
      const { surfaceId, isKey, data, frameId } = chunk;
      const ticket = typeof chunk.kept === 'number' ? chunk.kept : null;
      // Known from its chunk on, so that its show waits for its decode.
      if (ticket !== null && !closed && !keptPictures.has(ticket)) keptPictures.set(ticket, { state: 'pending', picture: null });
      const s = closed ? null : (surfaces.get(surfaceId) || open(surfaceId));
      if (!s) { done(frameId, ticket); return; }
      s.fed = ++fed;
      s.at = {
        x: chunk.x, y: chunk.y, visibleWidth: chunk.visibleWidth, visibleHeight: chunk.visibleHeight,
        part: chunk.part === undefined ? null : chunk.part, clip: chunk.clip || null,
        // The rectangles the stream names as the picture's, or none given.
        rects: Array.isArray(chunk.rects) ? chunk.rects : undefined,
        kept: ticket,
      };
      const decoder = s.decoder;
      if (decoder.state === 'unconfigured') {
        // Cannot start on a delta. AVCC mode needs the SPS and PPS for its
        // avcC description, and there is no Annex B fallback: the frames
        // that cross from wasm are length-prefixed (WASM-07), so a keyframe
        // without both is reported and the next one waited for.
        if (!isKey) { done(frameId, ticket); return; }
        const avc = h264AvcConfig(data);
        if (!avc) {
          hook('warn', 'H.264 keyframe without an SPS and PPS; waiting for one that has both');
          done(frameId, ticket);
          return;
        }
        const key = configKey(avc);
        if (unsupported.has(key)) {
          done(frameId, ticket);
          hook('failed', surfaceId, unsupported.get(key), { unsupported: true, codec: avc.codec });
          return;
        }
        try {
          decoder.configure({ ...config, codec: avc.codec, description: avc.description });
        } catch (e) {
          hook('warn', 'H.264 decoder refused its configuration', e);
          done(frameId, ticket);
          return;
        }
        s.codec = avc.codec;
        s.configKey = key;
        hook('configured', surfaceId, avc.codec);
      }
      s.timestamp += 1000;
      const timestamp = s.timestamp;
      // A chunk the decoder drops never reaches output(); the ledger stays
      // bounded and reports it when it is pushed out or grows too old.
      s.ledger.add(timestamp, { ...s.at, t: now(), frameId, kept: ticket });
      try {
        decoder.decode(encodedChunk({ type: isKey ? 'key' : 'delta', timestamp, data }));
      } catch (e) {
        // A chunk refused, or a decoder closed under it. WebCodecs never
        // leaves the second for a chunk to find (Close VideoDecoder sets the
        // state and calls error() in one run, and error() drops the
        // surface), so it is only a safeguard; either way it is reported.
        hook('warn', 'H.264 decode() refused a chunk', e);
        s.ledger.take(timestamp);
      }
    },
    // Every surface's decoder, reported and closed: a resize, a redirect, a
    // new session. Each surface starts again from its next keyframe. One
    // surface is dropped by its own decoder's error, from inside the error
    // callback, its row kept, or by the bound, inside accept() when a
    // surface past MAX_SURFACE_DECODERS opens, with its row (makeRoom), so
    // there is no operation for it.
    dropAll,
    // Run from a timer, never only from the chunk path: a surface that
    // stopped because its frames went unacknowledged sends no more chunks
    // to run it, however busy another surface is.
    sweep(t) {
      for (const s of surfaces.values()) s.ledger.sweep(t);
      for (const copy of [...copies]) if (t - copy.t > copyMaxMs) copy.giveUp();
    },
    // The end of the session: everything dropped, and every chunk after
    // reported at once rather than opening a decoder.
    close() {
      closed = true;
      dropAll();
    },
    // The codec each live surface's decoder was configured as, for
    // Statistics; a surface waiting for its first keyframe has none.
    codecs() {
      return [...surfaces.values()].filter((s) => s.codec).map((s) => s.codec);
    },
    // Pictures painted and overtaken: `frames` and `dropped` summed over
    // every surface this has had, and `surfaces` one row per surface of the
    // current desktop, by id, `{ surfaceId, frames, dropped,
    // lastPictureAgoMs }`, the last in `now`'s milliseconds since its last
    // picture was painted and null before its first. A picture `draw`
    // painted nowhere is in none of them. A surface is listed from
    // its first chunk until dropAll, close or the bound drops it (makeRoom);
    // a decoder error keeps its row, which the next decoder of that surface
    // adds to. So the rows add up to what the sums gained since every
    // surface was last dropped, while the bound has dropped no row since:
    // the sums keep what a row the bound took had counted.
    counts() {
      let { frames, dropped } = retired;
      for (const s of surfaces.values()) {
        const c = s.presenter.counts();
        frames += c.frames;
        dropped += c.dropped;
      }
      const t = now();
      const ids = [...new Set([...surfaces.keys(), ...kept.keys()])].sort((a, b) => a - b);
      const rows = ids.map((surfaceId) => {
        const p = kept.get(surfaceId) || { frames: 0, dropped: 0, drawnAt: null };
        const live = surfaces.get(surfaceId);
        const c = live ? live.presenter.counts() : { frames: 0, dropped: 0 };
        return {
          surfaceId, frames: p.frames + c.frames, dropped: p.dropped + c.dropped,
          lastPictureAgoMs: p.drawnAt === null ? null : t - p.drawnAt,
        };
      });
      return { frames, dropped, surfaces: rows };
    },
  };
}

// ── The video worker, as the page holds it ─────────────────────────────────
// docs/design/2026-10-29-video-worker.md: the one-window session's pictures
// are decoded and drawn in a dedicated worker that owns #rdp-canvas's
// surface, running surfaceDecoders above unchanged. What the page keeps in
// its place is below: the message a chunk crosses as, and an object of
// surfaceDecoders' six operations whose every call is a message to the
// worker or the answer it last gave. Pure, so node tests it.

/// How long a configured decoder may go without a picture before it is
/// taken as showing nothing: a decoder is configured at a keyframe, which
/// is fed to it at once, so a first picture is owed within a frame or two.
export const DECODER_SILENT_MS = 1000;

/// The watch over decoders that show nothing
/// (docs/design/2026-10-30-decoder-setting.md, the fallback): macOS
/// VideoToolbox takes this stream and outputs nothing, without an error,
/// so a page that asked for the hardware decoder would show black for
/// ever. `configured(surfaceId, t)` starts a surface's wait, `decoded(id)`
/// ends it, `gone(id)` forgets it, and `due(t)` answers the surfaces
/// configured `silentMs` or more ago with no picture since, each once, so
/// the page can fall back to the software decoder and say so. A surface
/// configured again starts a fresh wait.
export function decoderWatch(silentMs = DECODER_SILENT_MS) {
  const waits = new Map();
  return {
    configured(surfaceId, t) { waits.set(surfaceId, t); },
    decoded(surfaceId) { waits.delete(surfaceId); },
    gone(surfaceId) { waits.delete(surfaceId); },
    reset() { waits.clear(); },
    waiting() { return waits.size; },
    due(t) {
      const silent = [];
      for (const [surfaceId, since] of waits) {
        if (t - since >= silentMs) {
          silent.push(surfaceId);
          waits.delete(surfaceId);
        }
      }
      return silent;
    },
  };
}

// A chunk as `onH264` gives it, as the message the worker takes, with what
// goes along transferred rather than copied: its `data`'s buffer, which the
// wasm made fresh for this chunk and the page reads no more (a view over
// part of a buffer, which the wasm never makes, is copied instead, since
// transferring the buffer would take the rest with it).
export function videoChunkMessage(chunk, generation) {
  const data = chunk.data;
  const whole = data && data.buffer && typeof data.byteOffset === 'number'
    && data.byteOffset === 0 && data.byteLength === data.buffer.byteLength;
  return { message: { type: 'chunk', chunk, generation }, transfer: whole ? [data.buffer] : [] };
}

// What the page holds in place of surfaceDecoders while the worker decodes:
// accept, show, release, read, queued, dropAll, sweep, close, codecs and
// counts, as surfaceDecoders offers them; bitmap is the page's own message
// to the worker, which queues it as its surfaceDecoders does, so `queued`
// says nothing waits here. `post(message, transfer)` is the worker's postMessage;
// `config` is what surfaceDecoders is made with there (its configure()
// keys as `decoder`, `limit`, `maxAgeMs`); `generation` names this video,
// so that the reports the worker still sends for a session that has ended
// never reach the next one; `events` are the page's hooks, `report(frameId)`
// (the session's frame_decoded), `pixels(ticket, bytes)` (its
// picture_pixels, for a read of a kept picture), `configured`, `decoded`,
// `failed`, `gone` and `warn`, each reached by the worker's message of that
// name through `receive`. `gone` is said once for each surface the worker said was
// configured, by the worker's word in order after it, or at close for every
// one still configured, at once, since the page stops hearing a closed
// session's generation (R1-41, docs/audit/2026-11-06-release-review/). The
// counts and codecs are what the worker last answered: a
// call asks for fresh ones, and the next call reads them, which is how
// Statistics, drawn twice a second, stays a tick behind at most. The worker
// sweeps its own ledgers, so `sweep` does nothing here.
export function workerVideo({ post, config = {}, generation, events }) {
  let counts = { frames: 0, dropped: 0, surfaces: [] };
  let codecs = [];
  let closed = false;
  // The surfaces whose decoder the worker said was configured and has not
  // said is gone.
  const configured = new Set();
  const gone = (surfaceId) => { if (configured.delete(surfaceId) && events.gone) events.gone(surfaceId); };
  post({ type: 'start', generation, config }, []);
  return {
    accept(chunk) {
      // After close every chunk is reported at once, as surfaceDecoders
      // reports it, rather than opening a decoder nobody will close.
      if (closed) {
        events.report(chunk.frameId);
        return;
      }
      const { message, transfer } = videoChunkMessage(chunk, generation);
      post(message, transfer);
    },
    // A kept picture's steps and reads go after the chunks and bitmaps
    // before them, in the order the page posts them.
    show(ticket) { if (!closed) post({ type: 'show', ticket, generation }, []); },
    release(ticket) { if (!closed) post({ type: 'release', ticket, generation }, []); },
    read(read) {
      if (closed) { if (events.pixels) events.pixels(read.ticket, undefined); return; }
      post({ type: 'read', read, generation }, []);
    },
    queued() { return false; },
    dropAll() { if (!closed) post({ type: 'dropAll', generation }, []); },
    sweep() {},
    close() {
      if (closed) return;
      closed = true;
      post({ type: 'close', generation }, []);
      for (const surfaceId of [...configured]) gone(surfaceId);
    },
    codecs() { return codecs; },
    counts() {
      if (!closed) post({ type: 'counts', generation }, []);
      return counts;
    },
    // One message of the worker's. True when it was this video's and was
    // taken; another generation's, or a kind not known, is not.
    receive(m) {
      if (!m || m.generation !== generation) return false;
      switch (m.type) {
        case 'decoded': events.report(m.frameId); return true;
        // A kept picture read: its pixels as the worker copied them, their
        // buffer transferred, or none.
        case 'pixels': if (events.pixels) events.pixels(m.ticket, m.bytes ? new Uint8Array(m.bytes) : undefined); return true;
        case 'decodeTime': if (events.decoded) events.decoded(m.surfaceId, m.ms); return true;
        case 'configured':
          configured.add(m.surfaceId);
          if (events.configured) events.configured(m.surfaceId, m.codec);
          return true;
        case 'gone': gone(m.surfaceId); return true;
        case 'failed': if (events.failed) events.failed(m.surfaceId, m.error, { unsupported: Boolean(m.unsupported), codec: m.codec }); return true;
        case 'warn': if (events.warn) events.warn(m.message, m.error); return true;
        case 'counts': counts = m.counts; codecs = m.codecs; return true;
        default: return false;
      }
    },
  };
}

// ── Inbound queue backlog ──────────────────────────────────────────────────
// The wasm task reads the proxy's bytes out of an unbounded queue: a
// WebSocket message is an arbitrary slice of the TPKT stream, so dropping one
// would desync the session for good. A page that decodes slower than the
// server sends therefore falls behind with nothing on screen saying so — the
// picture is simply late, and the input the user gives it is answered late.
// `RdpController.queued_bytes()` is that depth in bytes; this turns it into
// the toolbar's text (WASM-06). Below one notch a backlog is a frame or two
// in flight, which is normal, so the page stays quiet; anything that is not
// a number at or above it (a freed controller throws, and the poll hands on
// what it caught) is quiet too.
export const BACKLOG_QUIET_BYTES = 1024 * 1024;
export function backlogText(bytes) {
  if (!(bytes >= BACKLOG_QUIET_BYTES)) return '';
  return formatBytes(bytes) + ' behind';
}

/// Call `fn` once `waitMs` has passed with no further call, with whatever
/// the last call carried.
///
/// `timers` is `{set, clear}` -- the window's `setTimeout`/`clearTimeout` in
/// a browser, and a clock the tests drive by hand everywhere else, which is
/// what keeps this testable without a window. Same shape as
/// `framePresenter`'s injected `schedule`, and for the same reason.
///
/// A window-resize drag is dozens of events and one intended size; without
/// this, each one would be a layout PDU to the server.
export function debounce(fn, waitMs, timers) {
  let handle = 0;
  return function bump(...args) {
    timers.clear(handle);
    handle = timers.set(() => {
      handle = 0;
      fn(...args);
    }, waitMs);
  };
}

/// `options` for one connect() attempt with every function in it guarded:
/// each runs only while `isCurrent()` says the attempt is still the page's,
/// and otherwise does nothing and returns undefined. Every other value is
/// passed as it is.
///
/// A wasm task outlives the attempt that started it. A second Connect while
/// the first is still logging in, or a Disconnect, moves the page on, but
/// the task goes on delivering until its socket closes -- and a login's
/// first resize and H.264 frame come out of the same poll that answers
/// connect(), before the page can free that attempt's controller. Let
/// through, the resize would size the live session's canvas and drop its
/// decoders without asking for a keyframe, and the frame would feed a live
/// decoder and report its frame id to the live controller, which core
/// counts against a frame of its own. Nothing is reported for what is
/// dropped here: that attempt's controller is freed.
///
/// Every function rather than a list of names, so a callback connect()
/// grows later is guarded without anyone having to remember it.
export function guardCallbacks(isCurrent, options) {
  const guarded = {};
  for (const [key, value] of Object.entries(options)) {
    guarded[key] = typeof value === 'function'
      ? (...args) => (isCurrent() ? value(...args) : undefined)
      : value;
  }
  return guarded;
}

/// One connect() attempt, from the call to what it came to. `connect` is
/// the wasm's, handed `options` with every callback guarded by `isCurrent`
/// (guardCallbacks). Only the attempt the page is still on when connect()
/// settles reaches it: `live(controller)` when it logged in, `failed(error)`
/// when it did not. One the page has moved on from changes nothing: its
/// controller, if it got one, is freed, which ends its task and closes its
/// socket, and its failure is dropped. That failure used to reach the page,
/// which then cleared its controller -- by then the live session's, whose
/// frames went unacknowledged from there on, so grd stopped sending.
/// Resolves once the attempt is settled.
async function connectAttempt(connect, isCurrent, options, { live, failed }) {
  let controller;
  try {
    controller = await connect(guardCallbacks(isCurrent, options));
  } catch (e) {
    if (isCurrent()) failed(e);
    return;
  }
  if (!isCurrent()) {
    try { controller.free(); } catch (_) { /* freed already */ }
    return;
  }
  live(controller);
}

/// The page's connect attempts, and which one is current: the one started
/// last, unless cancel() has moved the page on since. `attempt(connect,
/// options, { live, failed })` starts one (connectAttempt) and supersedes
/// every attempt before it; `cancel()`, which Disconnect calls, supersedes
/// them all. The count lives here with the attempts rather than in the
/// page, which used to hand in its own test of whether an attempt was
/// current: `() => true`, or a counter the page forgot to bump, then let a
/// superseded attempt back onto the live session, and nothing that runs
/// without a browser could tell.
///
/// Each attempt's connect() is handed an AbortSignal as `signal`, aborted
/// the moment the attempt is superseded: the wasm ends the attempt by it
/// wherever it is, the socket's open or the first login, and closes the
/// socket (DOM Standard 3.2; the wasm's `cancel`). Until 2026-10-30 a
/// superseded attempt went on logging in with the typed credential, holding
/// the proxy's session slot, until its connect() settled by itself, up to a
/// minute (COR-002, docs/audit/2026-10-30-full-review/). Its rejection
/// reaches nobody, as any superseded attempt's end.
export function connectAttempts() {
  let latest = 0;
  let aborter = null;
  const supersede = () => {
    if (aborter) aborter.abort();
    aborter = null;
  };
  return {
    attempt(connect, options, handlers) {
      const mine = ++latest;
      supersede();
      aborter = new AbortController();
      return connectAttempt(connect, () => mine === latest, { ...options, signal: aborter.signal }, handlers);
    },
    cancel() {
      latest++;
      supersede();
    },
  };
}

// ── Reconnect by itself ─────────────────────────────────────────────────────
// docs/design/2026-10-19-reconnect.md. A session's end reaches the page as
// text, written in one place in the wasm (`describe_close`, socket.rs), and
// a test there holds this reading to that writing.

/// The delays before each automatic reconnect, in order: the first soon,
/// for a blip, the later ones spaced for a network coming back, a laptop
/// waking. Past the last the page gives up and shows the card, about two
/// minutes after the loss.
export const RECONNECT_DELAYS_MS = [1000, 2000, 5000, 10000, 15000, 30000, 30000, 30000];

/// The kind of end the wasm handed `onStatus('closed', text, status)`
/// beside the text, as `{ kind, code, reason }` (D-7,
/// docs/audit/2026-10-30-full-review/; `EndStatus` in
/// remo-wasm/src/events.rs): `user`, `server`, `lost`, `proxy` or
/// `failed`; `code` the Close frame's code, the server's errorInfo, or null.
/// Null for no status, or one without a kind: a wasm from before the object,
/// or a `connect()` rejection, whose text the rules below still read.
function endKind(status) {
  return status && typeof status === 'object' && typeof status.kind === 'string' ? status.kind : null;
}

/// The WebSocket close code in a session's or an attempt's end `text`, as
/// the wasm writes it (`websocket closed with code N ...`), or null.
export function closeCodeIn(text) {
  const m = /websocket closed with code (\d+)/.exec(typeof text === 'string' ? text : '');
  return m ? Number(m[1]) : null;
}

/// Whether an end, by its `text`, is a connection lost on the way, which
/// connecting again may mend: 1006, the browser's code for a socket that
/// died with no Close frame; 1001, going away, which a proxy or an edge
/// restarting sends; 1011 with the proxy's reason `server side failed`, the
/// target's leg broken; or the proxy not opening the connection in time, a
/// reconnect made before the network is back; or, the wasm's words for a
/// socket that errored or closed before it opened, a reconnect made while
/// the proxy, or the network, is not back yet (a live session ends so only
/// when a redirect's new socket never opens, `reconnect after server
/// redirection failed: ...`, which is taken as lost too: the reconnect
/// rejoins with the redirect's token). Not a deliberate end (1000:
/// the server ended the session, the proxy's idle or cap), a refusal
/// (1008), a login refused, nor the page's own disconnect (no text).
export function connectionLost(text, status) {
  const kind = endKind(status);
  if (kind !== null) return kind === 'lost';
  const t = typeof text === 'string' ? text : '';
  const code = closeCodeIn(t);
  if (code === 1006 || code === 1001) return true;
  if (code === 1011) return t.includes('server side failed');
  if (neverOpened(t)) return true;
  return t.includes('waiting for the proxy to open the connection');
}

/// Whether `text` is the wasm's words for a socket that closed or errored
/// before it opened (`CLOSED_BEFORE_OPEN`, `ERROR_BEFORE_OPEN` in
/// remo-wasm's socket.rs), which the browser gives no reason for: the
/// proxy down or out of reach, or it or something in front of it refusing
/// the upgrade, a sign-in among them (RFC 6455 4.1;
/// docs/design/2026-12-17-a-sign-in-that-runs-out.md). Not the wasm's own
/// timeout waiting for the open, which is no refusal.
export function neverOpened(text) {
  const t = typeof text === 'string' ? text : '';
  return t.includes('websocket error before open') || t.includes('websocket closed before open');
}

/// The proxy's close when its dial to the server failed, refused or timed
/// out (`target unavailable`, 1011, before the relay; remo-proxy's lib.rs).
const TARGET_UNAVAILABLE = 'target unavailable';
/// Whether an end is that close: by the Close frame's code and reason where
/// the wasm gave its kind, by the text otherwise. During a reconnect it is
/// the server not back yet, at an address that was live a moment ago, as a
/// socket that never opens is the proxy or the network not back (R1-49,
/// docs/audit/2026-11-06-release-review/).
function targetUnavailable(text, status) {
  if (endKind(status) !== null) return status.code === 1011 && status.reason === TARGET_UNAVAILABLE;
  const t = typeof text === 'string' ? text : '';
  return closeCodeIn(t) === 1011 && t.includes(TARGET_UNAVAILABLE);
}

// ── Details: what went wrong ───────────────────────────────────────────────
// docs/design/2026-10-19-connect-details.md, "Saying what is wrong". Each row
// reads the end by a spelling a layer writes: the proxy's close reasons
// (SessionEnd in remo-proxy), the wasm's close and timeout texts
// (socket.rs, timer.rs, policy.rs), remo-tls's refusals (verify.rs),
// core's CredSSP refusal (cssp.rs), its lost ZGFX stream (zgfx.rs's
// STREAM_LOST) and its changed protocol echo (login.rs's
// check_requested_protocols); a guard in each crate holds the page to its
// spelling. The first row that matches wins, so a reason comes before the
// close code it rides on.
const FAILURE_WORDS = [
  // The wasm's panic hook (remo-wasm's panic_hook.rs, its page_spellings
  // guard): the instance is gone, and only a reload brings it back (Q1-07).
  [(t) => t.includes(WASM_PANICKED), 'This page stopped working', 'Reload the page to connect again.'],
  [(t) => t.includes('target not allowed'), "The proxy doesn't allow this host",
    'Ask whoever runs the proxy to add it to the allowlist.'],
  [(t) => t.includes(TARGET_UNAVAILABLE), "The server can't be reached",
    'Check the host and port. The server may be down, or a firewall may be in the way.'],
  [(t) => t.includes('malformed target') || t.includes('missing target'), "The host can't be read",
    'Write it as user@host:port.'],
  [(t) => t.includes('target is not RDP'), "That port doesn't answer as a remote desktop",
    'Check the port. A remote desktop usually answers on 3389.'],
  [(t) => t.includes('page from an older build') || t.includes('page from another build')
    || t.includes('the proxy sent no policy frame first'), 'This page is out of date',
    'Reload the page.'],
  [(t) => t.includes('no root certificates'), 'The proxy has no certificates to check servers against',
    'Whoever runs the proxy can name one with --server-ca.'],
  [(t) => t.includes('policy cannot be sent'), "The proxy couldn't say how to check the server",
    "The proxy's log says why."],
  // The server's end of the connection went inside the TLS handshake (the
  // wasm's tls_io.rs names the step): what a server with no cipher suite in
  // common with this page does (SC-9,
  // docs/audit/2026-11-16-server-compatibility.md). Before the row below,
  // which the same close reason would otherwise read.
  [(t) => t.includes('TLS handshake failed') && t.includes('server side failed'),
    'The remote desktop ended the connection while agreeing on encryption',
    'It may be too old for this page, as Windows Server 2012 R2 and earlier are. '
    + 'The network between it and the proxy may also have dropped it.'],
  [(t) => t.includes('server side failed'), 'The connection to the server broke',
    'The server or the network between it and the proxy dropped it.'],
  [(t) => t.includes('unexpected message'), 'The proxy refused what this page sent',
    'Reload the page.'],
  [(t) => t.includes('waiting for the proxy to open the connection'), "The proxy didn't answer",
    'Check that it is running and that this browser can reach it.'],
  // A socket that never opened, and the proxy's address then asked for a
  // sign-in (askGateway's `sign-in`, signInEnded): the gateway in front of
  // the proxy wants the person signed in again, which a reload does
  // (docs/design/2026-12-17-a-sign-in-that-runs-out.md, 3).
  [(t) => t.includes(SIGN_IN_ASKED), 'You seem to be signed out of your sign-in provider', 'Reload the page to sign in again, then connect.'],
  // The socket to the proxy failed or closed before it opened: the proxy
  // down or out of reach, or it or its gateway refused the upgrade (an
  // Origin it does not allow, a session ceiling). The browser gives the page
  // no reason by design (socket.rs, WsOpenEvent::Error).
  [(t) => t.includes('websocket error before open') || t.includes('websocket closed before open'),
    "The proxy couldn't be reached",
    "It may be down or out of reach from here, or it turned the connection away. The browser doesn't say which. "
    + 'If the proxy turned it away, its log says why.'],
  [(t) => t.includes('login timed out'),
    'The server took too long to sign you in', 'It may be busy, or the network may be slow.'],
  // CredSSP below version 5 (core's cssp.rs; its page_spellings guard): a
  // Windows that never took the May 2018 updates, refused before anything of
  // the password is sent (SC-8, docs/audit/2026-11-16-server-compatibility.md).
  [(t) => t.includes('lack the CVE-2018-0886 binding hash'),
    'The remote desktop is missing a security update from 2018',
    "Your password wasn't sent. Install Windows updates on the remote desktop, then connect again."],
  // The pin is offered only where the text carries it: remo-tls's two
  // refusals that name the flag (verify.rs; its page_spellings guard). The
  // raw text, the pin with it, is in Details (Logs), which the box's button
  // opens, never under the box (R1-15).
  [(t) => t.includes('TLS handshake failed') && t.includes('--server-pin'),
    "The server's certificate isn't trusted",
    "Your password wasn't sent. Whoever runs the proxy can trust the server by the pin under Details."],
  // A server that presented a certificate without holding its key fails the
  // handshake's signature (RFC 8446 4.4.3), rustls's own words under every
  // policy: what a pin is there to catch, so nothing is offered to trust it
  // by (R1-72, docs/audit/2026-11-06-release-review/). The same words refuse
  // a server whose RSA key is under 2048 or over 8192 bits, which neither
  // provider checks a signature with (webpki on the certificate's own
  // signature, or the handshake's under a pin; Q1-08, remo-tls's
  // refusals.rs), and nothing in the text tells the two apart, so the words
  // are true of both; remo-tls's page_spellings holds the spelling.
  [(t) => t.includes('TLS handshake failed') && t.includes('BadSignature'),
    "The server's signature couldn't be checked",
    "Your password wasn't sent. It may not be your server, or its key may be of a size that can't be checked."],
  [(t) => t.includes('TLS handshake failed') && t.includes('certificate'),
    "The server's certificate isn't trusted", "Your password wasn't sent. Details says why."],
  [(t) => t.includes('TLS handshake failed'), 'The secure connection to the server failed',
    'Details says why.'],
  [(t) => t.includes('before any user name or password was sent'), 'The server refused the sign-in',
    'It refused before your user name or password was sent. Its own log says why.'],
  [(t) => t.includes('the server refused the login'), "The server didn't accept the user name or password",
    'Check them and connect again.'],
  // A Remote Desktop Session Host that gives this browser no licence and
  // lets it in without none (MS-RDPELE 3.2.5.5, cases 2 and 3; core's
  // licensing, held to its words by core's page_spellings): it reached no
  // licence server, or the one it reached had none to give.
  [(t) => t.includes('licensing failed: dwErrorCode=0x00000006'), "The remote desktop couldn't get a licence for this browser",
    "It asks for a Remote Desktop licence, and its licence server couldn't be reached. Whoever runs the server can fix that."],
  [(t) => t.includes('licensing failed: dwErrorCode=0x00000008'), 'The remote desktop has no licence for this browser',
    'It asks for a Remote Desktop licence, and its licence server gave none. Whoever runs the server can add licences or take back unused ones.'],
  [(t) => /\blicensing(?: failed)?: /.test(t), "The remote desktop's licence check went wrong",
    'It asks for a Remote Desktop licence, and the exchange broke off. Details says where.'],
  // One program in place of the desktop
  // (docs/design/2026-12-28-one-program-in-the-tab.md): a server that opens
  // none (core's words, held to them by core's page_spellings), and one that
  // did not open this one (programRefused).
  [(t) => t.includes(PROGRAMS_UNSUPPORTED), "The remote desktop can't open a single program",
    'It takes a Windows computer set up for it. Choose Whole desktop in Settings, under Connection.'],
  [(t) => t.startsWith(PROGRAM_REFUSED), "The remote desktop didn't open the program", programRefusedReason],
  // DEC-REQ-004: after one picture the page cannot read, every later one
  // would be wrong, so core ends the session; connectionLost leaves it to
  // the person, since what went wrong once would go wrong again.
  [(t) => t.includes('ZGFX: the graphics stream cannot be decoded'),
    "The picture from the remote desktop couldn't be read",
    'Every picture after it would have been wrong, so the session ended. Connect again to start over.'],
  // DEC-REQ-003: the X.224 Connection Request crosses before TLS, and core
  // refuses a login whose Server Core Data echoes other protocols than it
  // asked for. connectionLost leaves it to the person, since what changed
  // it once would change it again.
  [(t) => t.includes('Server Core Data echoes requested protocols'), 'The connection was changed on its way',
    'Something between this computer and the remote desktop changed the start of the connection before it was encrypted. '
    + 'Connect again, or try from another network. If it keeps happening, tell whoever runs the network.'],
  [(t) => closeCodeIn(t) === 1006, 'The connection was cut',
    'The network between this browser and the proxy dropped it.'],
];
// Ends nobody did wrong: the session was over, so Details stays plain.
const ENDED_WORDS = [
  [(t) => t.startsWith(PROGRAM_ENDED), 'The program is closed',
    (t) => `${t.slice(PROGRAM_ENDED.length)} has no window left, so the session is over.`],
  [(t) => t.includes('server side ended'), 'The remote desktop closed the connection',
    'It ended the session, or signed you out.'],
  [(t) => closeCodeIn(t) === 1000 && /: idle\b/.test(t), 'The proxy closed the session after a long time with nothing sent', ''],
  [(t) => t.includes('max duration'), "The session reached the proxy's time limit", ''],
  [(t) => t.includes('session deactivated by server'), 'The remote desktop ended the session', ''],
  // R1-48 (docs/audit/2026-11-06-release-review/): the stream ended in order
  // in the session's loop, an MCS Disconnect Provider Ultimatum or a TLS
  // close_notify (core's RdpError::Closed, the wasm's `RDP event error: `
  // before it), grd's way of ending a session it stops, with no Set Error
  // Info. The same words bare, or after a redirected login's, are a login
  // it closed under, a failure.
  [(t) => t.includes('RDP event error: Connection closed'), 'The remote desktop closed the connection',
    'It ended the session, or signed you out.'],
  // COR-006 (D-11): the server said why in a Set Error Info PDU before it
  // hung up (MS-RDPBCGR 2.2.5.1.1), and core writes the specification's
  // meaning after its own words, which is the hint; a guard in core holds
  // the page to the spelling.
  [(t) => t.includes(SERVER_ENDED), 'The remote desktop ended the session', serverEndedReason],
];

/// The start of the line the wasm's panic hook writes (`panic_line` in
/// remo-wasm's panic_hook.rs), at `error` under its own source.
const WASM_PANICKED = 'the browser client panicked';

/// Whether a line the wasm hands the page's step sink, `level`, `source`
/// and `text` as the sink is called, is its panic hook's: all the page
/// hears of a panic, after which the instance traps on every call and the
/// task that would end the session is gone (Q1-07 in
/// docs/audit/2026-11-06-release-review/).
export function wasmPanicked(level, source, text) {
  return level === 'error' && source === 'wasm' && typeof text === 'string' && text.startsWith(WASM_PANICKED);
}

/// Core's words for a server that opens no single programs.
const PROGRAMS_UNSUPPORTED = 'the server does not open single programs';
/// The page's own end of a session whose program closed, and of one whose
/// program the server did not open: each followed by what explainFailure's
/// rows say it with.
const PROGRAM_ENDED = 'the program closed: ';
const PROGRAM_REFUSED = 'the program was not opened: ';
export const programEnded = (title) => PROGRAM_ENDED + title;
export const programRefused = (title, why) => `${PROGRAM_REFUSED}${why}: ${title}`;

/// Why the server did not open it, core's names for MS-RDPERP 2.2.2.3.2's
/// codes, as a person can use it. Windows says `not-allowed` of a program it
/// does not have as well.
function programRefusedReason(text) {
  const [, why, title] = /^([a-z-]+): (.*)$/s.exec(text.slice(PROGRAM_REFUSED.length)) || [null, '', 'the program'];
  return {
    'not-allowed': `It has no program called ${title} that it lets people open. Check the name in Settings, under Connection, or ask whoever runs the server to allow it.`,
    'not-found': `It found no program called ${title}. Check the name in Settings, under Connection.`,
    'session-locked': `The session there is locked. Choose Whole desktop in Settings, under Connection, to unlock it, and then open ${title} again.`,
    'not-ready': 'It was not ready to open one. Connect again in a moment.',
  }[why] || `It could not start ${title}, and did not say why.`;
}

/// How long the stage stays covered while a program starts: past it what the
/// remote desktop shows is shown, which may be a question that waits for an
/// answer before the program's window comes.
export const PROGRAM_START_MS = 15000;
/// How long no window has to be there before the program is said to be
/// closed: a program's splash window may go before its own window comes.
export const PROGRAM_GONE_MS = 1000;

/// What the stage says of the one program a session opened, over a picture
/// that shows an empty desktop without it
/// (docs/design/2026-12-28-one-program-in-the-tab.md). `said` takes the
/// wasm's onStatus('program', word), `again` the person's Start again and
/// `live` the session's going live, each with the time; `view` answers
/// `{ words, closed, until }`: the lines to cover the stage with, or null to
/// show the picture, whether Start again is offered, and when the answer
/// changes by itself, or null.
export function programWatch(title, now) {
  let phase = 'starting';
  let since = now;
  let running = false;
  const to = (next, at) => { phase = next; since = at; };
  return {
    title,
    live(at) { if (phase === 'starting') since = at; },
    again(at) { running = false; to('starting', at); },
    said(word, at) {
      if (word === 'running') running = true;
      if (word === 'shown') to('open', at);
      if (word === 'closed') to('closed', at);
    },
    view(at) {
      if (phase === 'open') return { words: null, closed: false, until: null };
      if (phase === 'closed') {
        const due = since + PROGRAM_GONE_MS;
        if (at < due) return { words: null, closed: false, until: due };
        return { words: [`${title} is closed`, 'The remote desktop disconnects you by itself in a moment'], closed: true, until: null };
      }
      const due = since + PROGRAM_START_MS;
      if (at >= due) return { words: null, closed: false, until: null };
      return { words: [running ? `Bringing ${title} back` : `Starting ${title}`], closed: false, until: due };
    },
  };
}

/// Core's words in front of the server's reason (`RdpError::Disconnected`).
const SERVER_ENDED = 'the server ended the session: ';

/// The server's reason out of a `SERVER_ENDED` text, as a sentence: the
/// specification's meaning, without the code and name core puts after it.
function serverEndedReason(text) {
  const after = text.slice(text.indexOf(SERVER_ENDED) + SERVER_ENDED.length);
  const named = after.indexOf(' (ERRINFO_');
  return sentences(named >= 0 ? after.slice(0, named) : after);
}

/// What the end of an attempt or a session, `text` as the wasm or the page
/// wrote it, means for the person at the card: `{ title, hint, failed }`,
/// `failed` false for an end nobody did wrong, or null for no text (the
/// page's own disconnect). Text no row reads is still a failure, said as
/// itself.
export function explainFailure(text) {
  const t = typeof text === 'string' ? text : '';
  if (!t) return null;
  // A hint is a string, or a function of the text for a reason the text
  // carries (the server's own, SERVER_ENDED).
  const said = (hint) => (typeof hint === 'function' ? hint(t) : hint);
  for (const [match, title, hint] of ENDED_WORDS) if (match(t)) return { title, hint: said(hint), failed: false };
  for (const [match, title, hint] of FAILURE_WORDS) if (match(t)) return { title, hint: said(hint), failed: true };
  return { title: "Couldn't connect", hint: t, failed: true };
}

/// What the status line says that the card draws nothing for: what the
/// person did themselves, and what Connect's spinner and a session going
/// live already show.
const CARD_QUIET = ['', 'Connecting…', 'Connected', 'Disconnected', 'Cancelled'];
const GAVE_UP = /; gave up reconnecting after (\d+) attempts$/;

/// The box under the card for what the status line says, `text` as the
/// page wrote it (docs/design/2026-10-26-island.md, Messages under the
/// card): `{ kind, title, hint, details }`, `kind` 'failed' (red) or 'said'
/// (plain) and `details` whether Details shows, there being an attempt's
/// lines to open; or null for nothing. `kind` is Use all screens' flow's
/// (`card`), which alone tells its steps from its refusals.
export function cardBox(text, kind) {
  const t = typeof text === 'string' ? text : '';
  if (CARD_QUIET.includes(t)) return null;
  for (const prefix of ['Disconnected: ', 'Connection failed: ']) {
    if (!t.startsWith(prefix)) continue;
    const rest = t.slice(prefix.length);
    const gaveUp = rest.match(GAVE_UP);
    const end = gaveUp ? rest.slice(0, gaveUp.index) : rest;
    const why = explainFailure(end);
    if (!why) return null;
    const more = gaveUp ? `Gave up reconnecting after ${gaveUp[1]} attempts.` : '';
    // A login the server refused with its reason (Set Error Info, then
    // its ultimatum): no session ended, a Connect failed, the reason its
    // hint (Q1-06 in docs/audit/2026-11-06-release-review/).
    const refused = prefix === 'Connection failed: ' && end.includes(SERVER_ENDED);
    const title = refused ? 'The remote desktop turned the connection away' : why.title;
    return { kind: why.failed || refused ? 'failed' : 'said', title, hint: [why.hint, more].filter(Boolean).join(' '), details: true };
  }
  if (t.startsWith('Not connecting: ')) {
    return { kind: 'failed', title: "Couldn't connect", hint: sentences(t.slice('Not connecting: '.length)), details: true };
  }
  if (t.startsWith(ALL_SCREENS_PREFIX)) {
    const said = kind === 'said';
    return {
      kind: said ? 'said' : 'failed', title: said ? 'Use all screens' : "Couldn't use all screens",
      hint: sentences(t.slice(ALL_SCREENS_PREFIX.length)), details: !said,
    };
  }
  if (t.startsWith('clipboard: ')) return { kind: 'said', title: 'Clipboard', hint: sentences(t.slice('clipboard: '.length)), details: false };
  if (t === SIGNED_IN_SAID) {
    return { kind: 'said', title: "You're signed in again", hint: 'The remo tab you came from reconnects by itself. This window can be closed.', details: false };
  }
  // An address the page cannot read (parseTarget, proxyTarget): their
  // words are already the page's, and no attempt was made.
  return { kind: 'failed', title: t, hint: '', details: false };
}

/// What the bar's status line and the session's activity say for `text`,
/// a line the page or a layer wrote in the program's style
/// (docs/design/2026-10-19-wording.md, rules 2 and 3; R4-09 in
/// docs/audit/2026-11-06-release-review/): the clipboard's `clipboard: `
/// prefix left out, one phrase with a capital and no full stop, clauses a
/// semicolon chained each a sentence. A line already in the page's words
/// is left as it is, so saying it twice says it once.
export function barWords(text) {
  const t = typeof text === 'string' ? text : '';
  const rest = t.startsWith('clipboard: ') ? t.slice('clipboard: '.length) : t;
  if (rest.includes(';')) return sentences(rest);
  return rest.charAt(0).toUpperCase() + rest.slice(1);
}

/// The program's text as the page's sentences (docs/design/2026-10-19-wording.md):
/// each clause a semicolon ended a sentence of its own, with a capital and
/// a full stop.
function sentences(text) {
  return text.split(/;\s*/).map((part) => part.trim()).filter(Boolean)
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1) + (/[.!?]$/.test(part) ? '' : '.'))
    .join(' ');
}

// ── The floating bar ───────────────────────────────────────────────────────
// docs/design/2026-10-19-floating-bar.md: out at go-live and tucked
// `startMs` later; held out while anything holds it (the pointer on the bar
// or on its handle, the focus inside it, a popover or the session window,
// a reconnect) and tucked `leaveMs` after the last hold goes; brought out
// for `sayMs` by a status line.

/// The edges the session bar sits on (docs/design/2026-10-20-bar-at-any-edge.md),
/// its margin from the window's sides (the style's --s-2), how deep the strip
/// along its edge is that brings it back, how long the pointer rests there,
/// and for how many sessions a browser shows the hint.
export const BAR_EDGES = ['top', 'bottom', 'left', 'right'];
export const BAR_MARGIN_PX = 8;
export const BAR_REST_PX = 8;
export const BAR_REST_MS = 400;
export const BAR_HINT_SESSIONS = 3;

/// A stored edge, or the top for anything this build does not know.
export function normaliseBarEdge(value) {
  return BAR_EDGES.includes(value) ? value : 'top';
}

/// The session bar's controls a person can put in any order, and its two
/// dividers, which stay where they are as a control is carried past them,
/// in the order the page's markup has them
/// (docs/design/2026-11-14-bar-order-and-a-window-that-floats.md, The bar's
/// order): the connection, the pin, the speaker, Keys, the clipboard, the
/// devices' mark, Settings, Full screen, the phone's keyboard and
/// Disconnect. The grips stay at the ends. (`devices` was for a day a
/// button that shared them, which went into Settings, and is since the
/// mark there only while something is shared, in that button's place:
/// docs/design/2026-12-03-camera-microphone-and-usb.md, 10 and 11.)
export const BAR_ORDER = ['conn', 'sep1', 'pin', 'audio', 'keys', 'clipboard', 'devices', 'settings', 'sep2', 'full', 'kbd', 'disconnect'];
/// How far a press on a bar control moves before it carries the control,
/// for a mouse or a pen and for a finger, in CSS pixels.
export const BAR_CARRY_SLOP_PX = 6;
export const BAR_CARRY_TOUCH_SLOP_PX = 10;

/// A stored order of the bar: every name of `BAR_ORDER` once, the known
/// names in the order stored, a name the stored list lacks (a new build's
/// new control) after the one before it in the default order; or `null`,
/// the default, for anything that is no list, names nothing known, or
/// comes out as the default order, so only a change is stored.
export function normaliseBarOrder(value) {
  if (!Array.isArray(value)) return null;
  const order = [];
  for (const name of value) if (BAR_ORDER.includes(name) && !order.includes(name)) order.push(name);
  if (!order.length) return null;
  BAR_ORDER.forEach((name, i) => {
    if (order.includes(name)) return;
    order.splice(i > 0 ? order.indexOf(BAR_ORDER[i - 1]) + 1 : 0, 0, name);
  });
  return order.every((name, i) => name === BAR_ORDER[i]) ? null : order;
}

/// `order` with `name` put just before `other`, or just after it with
/// `after`: a carried control's new place among all the names, the hidden
/// ones keeping theirs.
export function barOrderMoved(order, name, other, after) {
  const rest = order.filter((n) => n !== name);
  const at = rest.indexOf(other);
  if (at < 0 || name === other || !order.includes(name)) return order.slice();
  rest.splice(at + (after ? 1 : 0), 0, name);
  return rest;
}

/// A bar control carried along the bar: where it would land and how the
/// others give way. `items` are what shows between the grips, in order,
/// each `{ start, size }` along the bar in CSS pixels; `from` is the
/// carried one's index, `delta` how far the pointer has carried it, and
/// `gap` the bar's gap between two controls. The carried one is held
/// between the first and the last of them. It takes the place of a
/// neighbour once its leading edge is past that neighbour's middle, so a
/// small button passes a wide one and the last place is reached at the
/// end of its reach. Answers `{ to, delta, shifts, rest }`: the index it
/// would land at, the delta as held, how far each item is drawn from where
/// it lies (the carried one by `delta`, those it passed by its size and
/// the gap, the other way), and `rest`, the delta at which it lies in its
/// new place.
export function barItemDrag(items, from, delta, gap = 0) {
  const it = items[from];
  const last = items[items.length - 1];
  const held = Math.min(last.start + last.size - it.size - it.start, Math.max(items[0].start - it.start, Number.isFinite(delta) ? delta : 0));
  const middle = (i) => items[i].start + items[i].size / 2;
  let to = from;
  if (held > 0) while (to < items.length - 1 && it.start + it.size + held >= middle(to + 1)) to += 1;
  if (held < 0) while (to > 0 && it.start + held <= middle(to - 1)) to -= 1;
  const pitch = it.size + gap;
  const shifts = items.map((_, i) => {
    if (i === from) return held;
    if (i > from && i <= to) return -pitch;
    if (i >= to && i < from) return pitch;
    return 0;
  });
  const rest = to > from ? items[to].start + items[to].size - it.size - it.start : to < from ? items[to].start - it.start : 0;
  return { to, delta: held, shifts, rest };
}

const share = (at, room) => (room > 0 ? Math.round(Math.min(1, Math.max(0, at / room)) * 1000) / 1000 : 0.5);

/// How far from its edge the finger must take a bar on a touch screen
/// before the drop can go to another edge (docs/design/2026-10-20-bar-at-any-edge.md,
/// "A sticky edge"): on a small screen the finger is near another edge the
/// moment it grabs the bar.
export const BAR_STICK_PX = 80;

/// The window the bar is placed in: the visual viewport where the browser
/// has one, since a page zoomed or scrolled by the browser (a phone with
/// its address bar showing, a pinch) keeps `position: fixed` on the layout
/// viewport, which is then wider than, or offset from, what is on screen.
/// `width` and `height` are the room; `shift` is where its corner lies in
/// the layout viewport; `inner` the layout viewport's size. Without a
/// visual viewport the two are one.
export function visualView(win) {
  const inner = { width: Number(win.innerWidth) || 0, height: Number(win.innerHeight) || 0 };
  const vv = win.visualViewport;
  const ok = vv && Number.isFinite(vv.width) && Number.isFinite(vv.height) && vv.width > 0 && vv.height > 0;
  if (!ok) return { width: inner.width, height: inner.height, shift: { x: 0, y: 0 }, inner };
  const shift = { x: Number(vv.offsetLeft) || 0, y: Number(vv.offsetTop) || 0 };
  return { width: vv.width, height: vv.height, shift, inner };
}

/// `css` offsets measured in `view` (visualView's), moved into the layout
/// viewport, where a fixed element's offsets are read: left and top by the
/// view's shift, right and bottom by what lies beyond the view on that side.
export function shiftCss(css, view) {
  const out = {};
  const beyond = { x: view.inner.width - view.shift.x - view.width, y: view.inner.height - view.shift.y - view.height };
  for (const [side, value] of Object.entries(css)) {
    const add = { left: view.shift.x, top: view.shift.y, right: beyond.x, bottom: beyond.y }[side] || 0;
    out[side] = value + add;
  }
  return out;
}

/// Where the window the bar is placed in ends on a touch screen while a
/// phone's keyboard is about, as a fixed element's top, or null for the
/// visual viewport's own bottom (decided 2026-12-08, the maintainer's
/// screenshot from the phone: the row of keys stands at the visual
/// viewport's bottom, where a bar on the bottom edge is placed too, and the
/// bar lay behind it). While the row shows, its top as placed (`rowTop`,
/// null while it is hidden): the bar, its tab and its menus keep over the
/// row. Else, while the room is held for a keyboard (`heldHeight`,
/// heldRoom's, 0 for nothing held) and none is staying up, the held room's
/// bottom in the stage (`stageTop`, `stageHeight`): where the window ends
/// once the keyboard and the browser's own part of the window are back, so
/// that the bar goes there in one move at the tap that takes the keyboard
/// down, as the picture does, and not to the place over a keyboard on its
/// way out and then on. A keyboard stays up while a field that takes text
/// has the focus (`editing`) and the visual viewport is cut (`keyboardUp`):
/// a field of the page's own has no row, and the bar keeps over its
/// keyboard by the visual viewport alone.
export function barFloor({ rowTop, heldHeight, stageTop, stageHeight, editing, keyboardUp } = {}) {
  if (typeof rowTop === 'number' && Number.isFinite(rowTop)) return rowTop;
  if (!Number.isFinite(heldHeight) || heldHeight <= 0 || !Number.isFinite(stageHeight)) return null;
  if (editing === true && keyboardUp === true) return null;
  return (Number.isFinite(stageTop) ? stageTop : 0) + shownRoomHeight(stageHeight, heldHeight);
}

/// `view` (visualView's) ending at `floor` (barFloor's, a fixed element's
/// top), whatever the visual viewport's own height: everything placed in
/// the bar's window, the bar, its tab, its line and its menus, is then held
/// over the floor, and shiftCss turns a bottom offset in it into one from
/// the layout viewport's bottom. No floor is the view as it is.
export function barViewTo(view, floor) {
  if (typeof floor !== 'number' || !Number.isFinite(floor)) return view;
  return { ...view, height: Math.max(0, floor - view.shift.y) };
}

/// One line for Copy details and the session window saying what the page
/// sees of its window, so a screenshot from a phone can be read: the layout
/// viewport, the visual one with its offset and scale, the pixel ratio, and
/// where the bar is (`bar`, barPlacement's answer, or null).
export function windowLine(win, bar) {
  const r = (n) => Math.round(Number(n) || 0);
  const inner = `window ${r(win.innerWidth)} × ${r(win.innerHeight)} at ${Number(win.devicePixelRatio) || 1}x`;
  const vv = visualParts(win);
  const visual = vv ? `, visual ${vv.width} × ${vv.height} at ${vv.x},${vv.y} scale ${vv.scale}` : '';
  const spot = bar && bar.rect ? `, bar ${bar.edge} at ${r(bar.rect.x)},${r(bar.rect.y)} ${r(bar.rect.width)} × ${r(bar.rect.height)}` : '';
  return inner + visual + spot;
}

/// The visual viewport's size, place and pinch scale, in whole CSS px, or
/// null for a browser without one: windowLine's part of it, and Details'
/// Visible area row (visibleArea).
function visualParts(win) {
  const vv = win && win.visualViewport;
  if (!vv) return null;
  const r = (n) => Math.round(Number(n) || 0);
  return { width: r(vv.width), height: r(vv.height), x: r(vv.offsetLeft), y: r(vv.offsetTop), scale: Number(vv.scale) || 1 };
}

/// Details' Visible area (the maintainer's ask of 2026-10-28): the visual
/// viewport alone, the rest of windowLine being Logs'.
export function visibleArea(win) {
  const vv = visualParts(win);
  return vv ? `${vv.width} × ${vv.height} at ${vv.x},${vv.y}, scale ${vv.scale}` : '—';
}

/// Where a dragged bar of `size` sits for a pointer that would put its
/// corner at `want`: held inside `view`.
export function dragSpot(want, size, view) {
  return {
    x: Math.min(Math.max(0, want.x), Math.max(0, view.width - size.width)),
    y: Math.min(Math.max(0, want.y), Math.max(0, view.height - size.height)),
  };
}

/// The pointer's nearest edge (top, bottom, left, right on a tie), the edge
/// the bar came `from` keeping it while the pointer is within `stick` of
/// that edge (a touch screen's BAR_STICK_PX, 0 for none;
/// docs/design/2026-10-20-bar-at-any-edge.md, "The drop as one model").
/// The pointer's gaps and not the bar's: a bar wider than half the window
/// touches a side as soon as it moves, and a grip at each end lets the
/// finger lead the bar to any edge ("A grip at each end").
export function snapEdge(view, point, from = null, stick = 0) {
  const gaps = {
    top: point.y,
    bottom: view.height - point.y,
    left: point.x,
    right: view.width - point.x,
  };
  const sticks = BAR_EDGES.includes(from) && gaps[from] < stick;
  return sticks ? from : BAR_EDGES.reduce((best, e) => (gaps[e] < gaps[best] ? e : best));
}

/// The dragged bar's own place along `edge`: a share, 0 to 1, of the room
/// it can move in (the middle with no room).
export function barShare(edge, rect, view) {
  return barStands(edge)
    ? share(rect.y, view.height - rect.height)
    : share(rect.x, view.width - rect.width);
}

/// Whether a bar of `size`, in the shape `edge` takes, fits the window along
/// that edge with the bar's margins: the page's style holds the bar to the
/// window less them, its controls giving way, so this fails only below the
/// controls' floor. Within a CSS pixel fits: the style holds a column to
/// `100dvh` and the page measures the visual viewport, which a phone's
/// ratio can set a fraction of a pixel apart (2.55x, 2026-10-28: every drop
/// to a side refused with both at 398).
export function barFits(edge, size, view, margin = BAR_MARGIN_PX) {
  const need = (barStands(edge) ? size.height : size.width) + 2 * margin;
  return need - (barStands(edge) ? view.height : view.width) < 1;
}

/// What decided where a dropped bar landed, for Logs (the
/// maintainer, 2026-10-28: the phone's own numbers for each drop): the edge
/// the pointer `asked` for and the one it `landed` on, and the window a
/// `column` and a `row` need, each with the bar's margins, against the
/// `view`'s height and width.
export function dropLine({ asked, landed, column, row, view }, margin = BAR_MARGIN_PX) {
  // To a tenth, so a near miss shows as one.
  const tenth = (n) => Math.round(n * 10) / 10;
  const need = (n) => tenth(n + 2 * margin);
  return `bar dropped on ${landed}, asked ${asked}: a column needs ${need(column.height)} px of the window's ${tenth(view.height)}, `
    + `a row ${need(row.width)} of ${tenth(view.width)}`;
}

/// What shows where the tucked bar hides, from what is `stored` (`barMark`:
/// 'line', 'none' or null): the tab, the line or nothing, the tab by
/// default, on every screen (the maintainer's asks of 2026-10-28, then
/// docs/design/2026-10-29-hide-the-bar.md).
export function barMarkShown(stored) {
  return stored === 'line' || stored === 'none' ? stored : 'tab';
}

/// Which of the bar's controls show, by `names` in their order, and whether
/// the page took this for a touch screen: Logs' line beside each drop
/// (docs/design/2026-10-28-debug-lines-to-the-proxy.md), since a column's
/// need is made of the controls that show.
export function barShowsLine(names, touch) {
  return `bar shows ${names.join(', ')}${touch ? ', on a touch screen' : ''}`;
}

/// Where a bar asked for `edge` goes: `edge` when it takes the bar (`fits`,
/// `{ row, column }`; none given, every edge does); else the nearer, by
/// `share` (the pointer's place across the window, or the stored place), of
/// the two edges of the other kind when that shape fits; else `edge` still,
/// the bar overflowing it.
export function landingEdge(edge, fits, share) {
  const e = normaliseBarEdge(edge);
  if (!fits) return e;
  const stands = barStands(e);
  if (stands ? fits.column : fits.row) return e;
  if (stands ? !fits.row : !fits.column) return e;
  const pair = stands ? ['top', 'bottom'] : ['left', 'right'];
  return share < 0.5 ? pair[0] : pair[1];
}

/// The place along an edge: the middle when the room left to slide is under
/// half the bar's own `length` (the maintainer's rule of 2026-10-24: a bar
/// near the length of its edge is centred rather than put at an end), else
/// `along`.
export function barAlong(along, length, room) {
  return room < length / 2 ? 0.5 : along;
}

/// Whether the bar stands, one column, on `edge`: on a side edge alone.
export function barStands(edge) {
  return edge === 'left' || edge === 'right';
}

/// Where a bar of `size` sits on `edge` at `along`: its CSS offsets, which
/// hold it to that edge as it grows, and its rectangle, a margin from every
/// side. `size` is the bar's in the shape the edge takes (the page measures
/// the column for a side), and the place is `barAlong`'s: `along` in the
/// answer is the place used. It never refuses an edge: `landingEdge` chooses
/// one that fits, and a bar longer than its edge less the margins (nothing
/// fitting) is centred over it, both ends alike.
export function barPlacement(edge, along, size, view, margin = BAR_MARGIN_PX) {
  const e = normaliseBarEdge(edge);
  const stands = barStands(e);
  const length = stands ? size.height : size.width;
  const room = (stands ? view.height : view.width) - length - 2 * margin;
  const a = barAlong(Math.min(1, Math.max(0, Number.isFinite(along) ? along : 0.5)), length, room);
  const at = Math.round(margin + a * room);
  if (!stands) {
    const y = e === 'top' ? margin : Math.round(view.height - size.height - margin);
    const css = e === 'top' ? { top: margin, left: at } : { bottom: margin, left: at };
    return { edge: e, along: a, css, rect: { x: at, y, width: size.width, height: size.height } };
  }
  const x = e === 'left' ? margin : Math.round(view.width - size.width - margin);
  const css = e === 'left' ? { left: margin, top: at } : { right: margin, top: at };
  return { edge: e, along: a, css, rect: { x, y: at, width: size.width, height: size.height } };
}

/// The strip along `edge`, BAR_REST_PX deep, across the stretch the bar's
/// `rect` covers: the pointer resting in it brings the tucked bar back.
export function restStretch(edge, rect, view, depth = BAR_REST_PX) {
  if (edge === 'top') return { x: rect.x, y: 0, width: rect.width, height: depth };
  if (edge === 'bottom') return { x: rect.x, y: view.height - depth, width: rect.width, height: depth };
  if (edge === 'left') return { x: 0, y: rect.y, width: depth, height: rect.height };
  return { x: view.width - depth, y: rect.y, width: depth, height: rect.height };
}

/// Whether `point` is inside `rect`, its far sides excluded.
export function inRect(point, rect) {
  return point.x >= rect.x && point.x < rect.x + rect.width && point.y >= rect.y && point.y < rect.y + rect.height;
}

/// The wait in the strip: `point(inside)` at every move, `press()` at a
/// button. Resting BAR_REST_MS calls `onReveal`; `onFill(on)` starts and
/// stops the line that fills meanwhile. Leaving, a press or `cancel()` ends
/// the wait, and the remote desktop has had the pointer all along.
export function edgeRest({ set, clear, onFill = () => {}, onReveal = () => {}, ms = BAR_REST_MS }) {
  let timer = null;
  const end = () => {
    if (timer === null) return;
    clear(timer);
    timer = null;
    onFill(false);
  };
  return {
    point(inside) {
      if (!inside) { end(); return; }
      if (timer !== null) return;
      onFill(true);
      timer = set(() => { timer = null; onFill(false); onReveal(); }, ms);
    },
    press: end,
    cancel: end,
    waiting: () => timer !== null,
  };
}

/// Whether the bar's popovers open upwards: on the bottom edge. A
/// standing bar opens them sideways (besideMenuTop).
export function barMenuUp(edge) {
  return edge === 'bottom';
}

/// Where a menu opened sideways from a standing bar puts its top, as an
/// offset from the top of the button that opened it (`anchorTop`, in the
/// window): level with it, moved up only as far as a menu `height` tall
/// needs to end `margin` above the window's bottom, and never above `margin`
/// from its top, where a taller menu's own max-height takes the rest.
export function besideMenuTop(anchorTop, height, viewHeight, margin = BAR_MARGIN_PX) {
  return Math.max(margin - anchorTop, Math.min(0, viewHeight - margin - height - anchorTop));
}

/// Whether a log line matches the Logs filter box: a case-insensitive
/// substring, a blank query matching every line. The one rule the filter box
/// and each line arriving while it is set are both held to. Kept pure so the
/// node tests cover it; the page feeds it the line as logLineText reads it,
/// so "warn", "rdpsnd" or "opus" all narrow the log.
export function logMatches(text, query) {
  const q = (query || '').trim().toLowerCase();
  if (q === '') return true;
  return String(text).toLowerCase().includes(q);
}

/// A Logs line as the filter reads it: its `level`, then its `cells` (time,
/// source, text) as they read on screen, a space between each and none for
/// an empty one, so a query matches the way the line reads and never across
/// two parts (R1-10 in docs/audit/2026-11-06-release-review/).
export function logLineText(level, cells) {
  return [level, ...cells].filter((part) => typeof part === 'string' && part !== '').join(' ');
}

// ── Logs on a phone (docs/design/2026-11-13-logs-on-a-phone.md) ───────────

/// The letter a Logs line says its level in, between its source and its
/// text, so a level is never its colour alone (WCAG 2.2, 1.4.1): `E`, `W`,
/// `I` or `D`. A level the log does not know is its plainest kind, as
/// connectLog keeps it.
export function levelMark(level) {
  return { error: 'E', warn: 'W', info: 'I' }[level] || 'D';
}

/// The levels of a Logs line, the most pressing first, which the level
/// chips over the log are in the order of, and each one's words as a chip
/// is named.
export const LOG_LEVELS = ['error', 'warn', 'info', 'debug'];

/// Whether a Logs line shows: its level among those the chips have on
/// (`levels`, a Set or an array) and its text, as logLineText reads it,
/// matching the filter box (logMatches). The one rule the filter box, the
/// chips and each line arriving are held to.
export function logLineShows(level, text, query, levels) {
  const on = levels instanceof Set ? levels.has(level) : Array.isArray(levels) && levels.includes(level);
  return on && logMatches(text, query);
}

/// Which edges of the log's scroller more lies past, sideways: `left`,
/// `right`, both as `left right`, or nothing, from its `scrollLeft`,
/// `clientWidth` and `scrollWidth`. More than a CSS pixel counts, since a
/// fractional pixel ratio leaves a fraction of one at either end.
export function logEdges(scrollLeft, clientWidth, scrollWidth) {
  const [at, shown, all] = [scrollLeft, clientWidth, scrollWidth].map((n) => (Number.isFinite(n) ? n : 0));
  const edges = [];
  if (at > 1) edges.push('left');
  if (all - shown - at > 1) edges.push('right');
  return edges.join(' ');
}

/// The signal's tooltip card: the state and the signal a line each, who
/// you are connected as first only while the bar does not show the name
/// (`whoShown`; docs/design/2026-11-12-bar-name-and-marks.md).
export function connTipLines(who, state, signal, whoShown) {
  const lines = [state, 'Signal: ' + signal];
  return whoShown || !who ? lines : [who, ...lines];
}

/// The lines a standing bar's tooltip shows for a control: its `name` (its
/// accessible name, with the current value) and under it `why`, the longer
/// explanation the lying bar gives as its title, unless `why` starts with
/// the name already and so says it.
export function barTipLines(name, why) {
  const n = typeof name === 'string' ? name.trim() : '';
  const w = typeof why === 'string' ? why.trim() : '';
  if (!w) return n ? [n] : [];
  if (!n || w.startsWith(n)) return [w];
  return [n, w];
}

// ── On a touch screen (docs/design/2026-10-20-phone-step-1.md) ───────────

/// A window whose primary pointer is coarse and cannot hover (Media Queries
/// 4, 7.1 and 7.2): a phone or a tablet. A laptop with a touchscreen has a
/// mouse or trackpad as its primary pointer and is not one.
export const TOUCH_QUERY = '(hover: none) and (pointer: coarse)';

/// Whether `win` is a touch screen by TOUCH_QUERY; a window that cannot say
/// is not one.
export function touchScreen(win) {
  try {
    return typeof win.matchMedia === 'function' && win.matchMedia(TOUCH_QUERY).matches === true;
  } catch (_) {
    return false;
  }
}

/// The tab a tucked bar leaves where Show where it hides is Tab, at each of
/// Tab size's two sizes: how long it is along its edge, how far it reaches
/// in, and its arrow, the middle of its length, where a click brings the bar
/// out, the rest of the tab a handle. Normal, the default, is the tab before
/// it shrank (the maintainer's asks of 2026-10-29,
/// docs/design/2026-10-29-hide-the-bar.md, "The tab's two sizes").
export const BAR_TAB_SIZES = {
  normal: { long: 64, deep: 28, arrow: 24 },
  small: { long: 45, deep: 15, arrow: 16 },
};
/// The size stored as `barTabSize`: Small, or Normal for anything else.
export function barTabSize(stored) {
  return stored === 'small' ? BAR_TAB_SIZES.small : BAR_TAB_SIZES.normal;
}
/// How far a press on the tab moves before it drags the bar.
export const BAR_TAB_DRAG_PX = 4;

/// Whether `point` is over the arrow of the tab of size `tab` at `rect`
/// (barTabPlace's) on `edge`: the middle `arrow` of its length. A press is
/// on the tab already, so its depth is not asked.
export function onTabArrow(edge, rect, point, tab = BAR_TAB_SIZES.normal) {
  if (!rect || !point) return false;
  const side = edge === 'left' || edge === 'right';
  const along = side ? point.y - rect.y : point.x - rect.x;
  const from = ((side ? rect.height : rect.width) - tab.arrow) / 2;
  return along >= from && along <= from + tab.arrow;
}

/// What a press on the tab does: `drag` once it has `moved`
/// BAR_TAB_DRAG_PX, else at its release `open` on the arrow (`onArrow`) or
/// for a finger (`touch`), the arrow being narrower than a fingertip,
/// else `nothing`.
export function barTabPress({ moved = 0, onArrow = false, touch = false } = {}) {
  if (moved >= BAR_TAB_DRAG_PX) return 'drag';
  return onArrow || touch ? 'open' : 'nothing';
}

/// Where that tab, of size `tab`, sits: against `edge`, at the middle of
/// the stretch the bar's `rect` covers, whole inside the window `view`.
export function barTabPlace(edge, rect, view, at = null, tab = BAR_TAB_SIZES.normal) {
  const { long, deep } = tab;
  const along = (centre, room) => Math.round(Math.min(Math.max(0, centre - long / 2), Math.max(0, room - long)));
  // Its own place, once moved (barTabAt), a share of the room it slides in;
  // else the middle of the bar's stretch.
  const own = typeof at === 'number' && Number.isFinite(at);
  const placed = (room, from, length) => (own ? Math.round(Math.min(1, Math.max(0, at)) * Math.max(0, room - long)) : along(from + length / 2, room));
  if (edge === 'left' || edge === 'right') {
    const y = placed(view.height, own ? 0 : rect.y, own ? 0 : rect.height);
    return { x: edge === 'left' ? 0 : view.width - deep, y, width: deep, height: long };
  }
  const x = placed(view.width, own ? 0 : rect.x, own ? 0 : rect.width);
  return { x, y: edge === 'top' ? 0 : view.height - deep, width: long, height: deep };
}

/// Where a dragged tab goes for `pointer`: the edge a dragged bar would
/// land on there (`snapEdge` from the edge it came `from`, with a finger's
/// `stick`, then `landingEdge` by `fits`), so the bar fits where the tab
/// is, and its place along that edge centred on the pointer and held inside
/// the window, as a share of the room a tab of size `tab` slides in (`at`,
/// barTabPlace's). `wanted` is the edge the pointer asked for, for Logs'
/// line.
export function tabDragPlace(view, pointer, from, fits, stick = 0, tab = BAR_TAB_SIZES.normal) {
  const wanted = snapEdge(view, pointer, from, stick);
  const across = barStands(wanted) ? pointer.y / view.height : pointer.x / view.width;
  const edge = landingEdge(wanted, fits, across);
  const stands = barStands(edge);
  const at = share((stands ? pointer.y : pointer.x) - tab.long / 2, (stands ? view.height : view.width) - tab.long);
  return { edge, at, wanted };
}

/// The bar's place along `edge` (barPlacement's `along`) that centres a bar
/// of `size` on the tab of size `tab` at `at`, held inside the window less
/// its margins: with the tab in a corner, the bar comes out at that end.
export function barAlongForTab(edge, at, size, view, tab = BAR_TAB_SIZES.normal, margin = BAR_MARGIN_PX) {
  const stands = barStands(edge);
  const length = stands ? size.height : size.width;
  const edgeLength = stands ? view.height : view.width;
  const centre = at * Math.max(0, edgeLength - tab.long) + tab.long / 2;
  return share(centre - length / 2 - margin, edgeLength - length - 2 * margin);
}

/// The first sessions' hint: how to bring the bar back, by mouse or by
/// touch, by what shows where it hides (`mark`, barMarkShown's), and how
/// to move it.
export function barHintText(touch, mark = 'tab') {
  const tap = { tab: 'Tap the tab on this edge', line: 'Tap the line on this edge', none: 'Tap this edge' }[mark] || 'Tap the tab on this edge';
  // A mouse clicks the tab, and rests on the edge where the line or nothing
  // is (docs/design/2026-10-29-hide-the-bar.md).
  const rest = mark === 'line' || mark === 'none' ? 'Rest the pointer on this edge' : 'Click the arrow on this edge';
  const back = touch ? tap : rest;
  // The tab is a handle too (docs/design/2026-10-29-hide-the-bar.md).
  const drag = mark === 'line' || mark === 'none' ? 'the grip' : 'the tab or the grip';
  const hint = `The bar hides in a moment. ${back} to bring it back, or drag ${drag} to move it to another edge.`;
  return touch ? hint + ' Tap to click, hold for the right button, drag two fingers to scroll, pinch to zoom.' : hint;
}

// ── Full screen gives the remote desktop every key ──────────────────────────
// docs/design/2026-10-22-full-screen-keys.md.

/// The bar's Full screen button and the keyboard, from whether the document
/// is full screen, whether Use all screens runs, and the Keyboard Lock this
/// browser's full screen takes, `lock`: the button's words, its explanation
/// (what full screen gives, then how to leave), and whether the page wants
/// the keys. 'system' is Chromium's navigator.keyboard.lock() of every key:
/// Chromium runs its own shortcuts, Ctrl+W among them, before an ordinary
/// tab's page sees the key and hands them over in full screen, and the lock
/// adds the OS's (Alt+Tab, the Windows key) and makes Esc a key for the
/// remote, held to leave. 'browser' is Firefox's, asked with the request
/// (fullScreenAsk): the browser's own shortcuts and Esc held to leave, as
/// its bubble says, never the system's keys (its FullscreenKeyboardLock
/// takes no 'system'). Anything else is no lock known, Safari's, Firefox's
/// with it turned off, or a browser not asked yet: no key is promised, and
/// a tapped Esc leaves (R2-21, docs/audit/2026-11-06-release-review/). Use
/// all screens locks Escape alone in its own windows and wants nothing from
/// here.
export function fullScreenKeys(full, allScreens, lock) {
  const held = lock === 'system' || lock === 'browser';
  let gives = 'The remote desktop fills the screen';
  if (lock === 'system') gives = 'Keys the browser keeps, Ctrl+W and Alt+Tab among them, reach the remote desktop in full screen';
  else if (lock === 'browser') gives = 'Keys the browser keeps, Ctrl+W among them, reach the remote desktop in full screen';
  return {
    label: full ? 'Leave full screen' : 'Full screen',
    why: full ? (held ? 'Hold Esc to leave' : 'Press Esc to leave') : gives,
    lock: Boolean(full) && !allScreens,
  };
}

/// FullscreenOptions asking for Firefox's keyboard lock, `keyboardLock:
/// 'browser'` (Fullscreen API's FullscreenKeyboardLock as Firefox 159 has
/// it, 'none' or 'browser'), and `read()`, whether the browser read the
/// member. A browser reads the members it knows while it converts the
/// dictionary, before requestFullscreen returns (WebIDL, converting a value
/// to a dictionary), and Firefox knows this one only while its lock is on
/// (dom.fullscreen.keyboard_lock.enabled, measured headless in 159), so a
/// read is the lock taken; Chromium and Safari know no such member and
/// ignore it (R2-21).
export function fullScreenAsk() {
  let read = false;
  return {
    options: { get keyboardLock() { read = true; return 'browser'; } },
    read: () => read,
  };
}

// ── Leaving a live session asks first ──────────────────────────────────────
// docs/design/2026-11-03-leaving-a-session.md.

/// Whether the page holds its `beforeunload` listener: while a session's view
/// is up (`session`, from showSession to showLogin), outside Use all screens.
/// The browser then asks before a reload, the back button, the address bar or
/// closing the tab, in its own words: "the message shown to the user is not
/// customizable" (HTML 7.4.2.4), and a reload from the browser's UI fires no
/// `navigate` event the page could cancel instead (HTML 7.4.3). Use all
/// screens never: the confirmation takes every window of the opener chain out
/// of fullscreen. Only `true` is yes, so anything unreadable errs to no, the
/// side on which nothing can drop C's fullscreen.
export function asksBeforeLeaving(state) {
  return Boolean(state) && state.session === true && state.allScreens === false;
}

// ── The quiet bar: its news behind the dot ─────────────────────────────────
// docs/design/2026-10-21-quiet-bar.md.

/// How many lines the session window's activity keeps.
export const ACTIVITY_MAX = 30;

/// The browser in a few words, for the log's first lines
/// (docs/design/2026-10-29-one-log.md, "From the page's load"): its brands
/// as `navigator.userAgentData` gives them, but the made-up one each
/// Chromium adds ("Not-A.Brand" and its like, User-Agent Client Hints'
/// GREASE), and its platform; else its user agent string as it is.
export function browserLine(nav) {
  const n = nav && typeof nav === 'object' ? nav : {};
  const data = n.userAgentData && typeof n.userAgentData === 'object' ? n.userAgentData : null;
  const brands = data && Array.isArray(data.brands)
    ? data.brands.filter((b) => b && typeof b.brand === 'string' && !/not.?a.?brand/i.test(b.brand)).map((b) => `${b.brand} ${b.version}`)
    : [];
  if (brands.length) return brands.join(', ') + (typeof data.platform === 'string' && data.platform ? ` on ${data.platform}` : '');
  return typeof n.userAgent === 'string' && n.userAgent ? n.userAgent : 'not known';
}

/// What the page found it can do here, a line each, for the log from its
/// load: whether it is on a secure origin (`secure`, wsUrlFor's answer), so
/// can connect; whether it has WebCodecs' VideoDecoder (`h264`); what Pop out
/// opens (`popOut`: `pip`, `window`, or anything else for none); whether it
/// is a touch screen; whether there is a second screen (`secondScreen`,
/// `screen.isExtended`, null where the browser does not say); and the
/// console's level (`consoleLevel`, the wasm's reading of ?log=), with
/// what turns it on while it is off, said so a person at the card can do it.
export function pageAbilityLines({ secure, h264, popOut, touch, secondScreen, consoleLevel } = {}) {
  return [
    secure ? 'on a secure origin, so it can connect' : 'not on a secure origin, so it cannot connect',
    h264 ? 'H.264 decoding: WebCodecs VideoDecoder present' : 'H.264 decoding unavailable: no WebCodecs VideoDecoder',
    `pop out: ${{ pip: 'Picture-in-Picture', window: 'an ordinary window' }[popOut] || 'none on a touch screen'}`,
    `touch screen: ${touch ? 'yes' : 'no'}`,
    `second screen: ${secondScreen === true ? 'yes' : secondScreen === false ? 'no' : 'not known'}`,
    `browser console: ${!consoleLevel || consoleLevel === 'off' ? 'off, ?log=debug in the address turns it on' : consoleLevel}`,
  ];
}


/// The panel's activity with `text` said at `at` (ms since the epoch):
/// newest first, at most ACTIVITY_MAX lines. `kind` is `'news'` or
/// `'notice'`. An empty text, which clears the live region, adds nothing.
export function activityAdd(list, at, text, kind = 'news') {
  if (!text) return list;
  return [{ at, text, kind }, ...list].slice(0, ACTIVITY_MAX);
}

/// The dot's state and the panel's first line: busy while a reconnect
/// (`{ attempt, of }`), a redirect's login or a resize (its line) is under
/// way, a reconnect said first, and while the connection is quiet (heard
/// nothing for LINK_QUIET_MS, linkWatch's), said after a reconnect alone
/// (docs/design/2026-11-11-quiet-connection-and-rating.md).
export function connState({ reconnecting = null, redirecting = false, resizing = null, quiet = false } = {}) {
  if (reconnecting) return { busy: true, line: `Reconnecting, attempt ${reconnecting.attempt} of ${reconnecting.of}`, word: 'Reconnecting' };
  if (quiet) return { busy: true, line: QUIET_LINE, word: 'Not answering' };
  if (redirecting) return { busy: true, line: "Signing in again after the server's handover", word: 'Signing in' };
  if (resizing) return { busy: true, line: resizing, word: 'Resizing' };
  return { busy: false, line: 'Connected', word: 'Connected' };
}

const twoDigits = (n) => String(n).padStart(2, '0');

/// The local time of day of `at` (ms since the epoch), to the second.
export function activityTime(at) {
  const d = new Date(at);
  return `${twoDigits(d.getHours())}:${twoDigits(d.getMinutes())}:${twoDigits(d.getSeconds())}`;
}

/// Since when the session has been up, in local time, and for how long at
/// `now`, as Details' Connected since row says it; empty when it is not
/// (`connectedAt` 0).
export function connSince(connectedAt, now) {
  if (!connectedAt) return '';
  const d = new Date(connectedAt);
  const minutes = Math.floor(Math.max(0, now - connectedAt) / 60000);
  const lasted = minutes < 1 ? 'less than a minute'
    : minutes < 60 ? `${minutes} min`
    : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
  return `${twoDigits(d.getHours())}:${twoDigits(d.getMinutes())}, for ${lasted}`;
}

// ── The page's note to the proxy ─────────────────────────────────────────────
// docs/design/2026-10-21-end-reports.md.

/// A span of `ms` as a note says it: seconds under a minute (with a tenth
/// when `tenths`, for the way back, which takes about one), tenths of a
/// minute under an hour, tenths of an hour past it.
function noteSpan(ms, tenths = false) {
  const s = Math.max(0, ms) / 1000;
  if (s < 60) return `${tenths ? s.toFixed(1) : Math.round(s)} s`;
  if (s < 3600) return `${(s / 60).toFixed(1)} min`;
  return `${(s / 3600).toFixed(1)} h`;
}

/// The bytes a note may have: the proxy's NOTE_MAX_BYTES, past which it
/// cuts the note, held to it by the proxy's grammar test.
export const NOTE_BYTES = 300;

const utf8Bytes = (text) => new TextEncoder().encode(text).length;

/// `text` within `room` UTF-8 bytes: whole if it fits, else cut at a
/// character and ended with an ellipsis.
function fitBytes(text, room) {
  if (utf8Bytes(text) <= room) return text;
  const ellipsis = '…';
  let out = '';
  for (const ch of text) {
    if (utf8Bytes(out + ch + ellipsis) > room) break;
    out += ch;
  }
  return out + ellipsis;
}

/// The video part of a note, for a session that showed a picture:
/// pictures shown, a second over the `upMs` it was up, skipped, decode ms
/// a picture and the decoder hint asked for, each as far as it is known.
/// Counts and times only: nothing of what the pictures showed.
function videoPart(video, upMs) {
  if (!video || !Number.isFinite(video.frames) || video.frames <= 0) return '';
  const parts = [`${video.frames} shown`, `${(video.frames / Math.max(1, upMs / 1000)).toFixed(1)} a second`];
  if (Number.isFinite(video.dropped) && video.dropped > 0) parts.push(`${video.dropped} skipped`);
  if (Number.isFinite(video.decodeMs)) parts.push(`decode ${video.decodeMs.toFixed(1)} ms a picture`);
  if (typeof video.hint === 'string' && video.hint) parts.push(video.hint);
  return '; video ' + parts.join(', ');
}

/// The note the page sends the proxy at a go-live after the first: how the
/// connection before ended, from known parts only (`upMs` how long it was
/// up, `text` the end as the wasm wrote it, `hidden` and `online` at the
/// end, `attempts` the automatic attempts back or 0 for a new Connect,
/// `backMs` how long the way back took, `video` the session's video
/// numbers: `{ frames, dropped, decodeMs, hint }`, M1's second step of
/// docs/design/2026-10-30-test-automation.md), `signIn` whether the way
/// back waited for a sign-in in front of the proxy
/// (docs/design/2026-12-17-a-sign-in-that-runs-out.md). Never a password, a
/// clipboard's content or the user name: none is a part. Within
/// NOTE_BYTES, the end's text, the one part of no fixed length, giving way.
export function endNote({ upMs, text, hidden, online, attempts, backMs, video = null, signIn = false }) {
  const after = signIn === true ? ' and a sign-in' : '';
  const back = attempts > 0 ? `back after ${attempts} attempt${attempts === 1 ? '' : 's'}${after}` : 'back by a new Connect';
  const head = `the connection before ended after ${noteSpan(upMs)}: `;
  const tail = `; page ${hidden ? 'hidden' : 'visible'}, ${online === false ? 'offline' : 'online'}; ${back}, ${noteSpan(backMs, true)} later`
    + videoPart(video, upMs);
  return head + fitBytes(text || 'no reason given', NOTE_BYTES - utf8Bytes(head) - utf8Bytes(tail)) + tail;
}

// ── On a phone, step 2: touch gestures and zoom ─────────────────────────────
// docs/design/2026-10-20-phone-step-2.md. Distances are CSS px, times ms.

/// A finger held still this long is a right click.
const LONG_PRESS_MS = 500;
/// A finger that moves less than this is still a tap or a long press.
const TAP_SLOP_PX = 10;
/// A tap this soon after the last one's lift, and this near it, clicks at
/// its place, so the server sees a double click.
const DOUBLE_TAP_MS = 400;
const DOUBLE_TAP_PX = 24;
/// Two fingers decide by what changes first: their distance by PINCH_PX is
/// a pinch, their midpoint by PAN_PX a two-finger drag.
export const PINCH_PX = 16;
export const PAN_PX = 10;
/// Two fingers lifted this soon after the second came down, undecided, are
/// a right click.
const TWO_TAP_MS = 300;

const span = (a, b) => Math.hypot(b[0] - a[0], b[1] - a[1]);
const middle = (a, b) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];

/// The touch gestures of one desktop, one rule fed every finger's pointer
/// events (`down`, `move`, `up` with the pointer's id, client position and
/// timeStamp; `cancel` for a pointer the browser took; `reset` to forget
/// all), its timers injected (`set(fn, ms)` returns a handle `clear` takes).
/// It asks for what to do through `act`, one object each:
/// `{ kind: 'point', x, y }` the remote pointer to a client position;
/// `{ kind: 'button', button: 'left' | 'right', down, x, y }`;
/// `{ kind: 'held' }` just before a long press's right click;
/// `{ kind: 'pinch', from, to }` the two fingers' positions where the pinch
/// started and now, `[[x, y], [x, y]]`, first finger first;
/// `{ kind: 'pan', dx, dy }` the two fingers' midpoint moved since the last;
/// and `{ kind: 'viewEnd' }` when a pinch or a two-finger drag ends.
/// `named`, when given, hears each gesture's name as it is decided, for
/// Statistics' Last gesture (docs/design/2026-11-10-sound-and-pointer-numbers.md,
/// 4), the acts unchanged.
export function touchGestures({ set, clear, act, named = () => {} }) {
  let state = 'idle';
  // Every finger down, by id, its position now; the gesture's own two.
  const fingers = new Map();
  let first = null;
  let second = null;
  let timer = null;
  let lastTap = null;
  let twoAt = 0;
  let mid = null;
  let pinchFrom = null;
  let last = null;
  const stopTimer = () => { if (timer !== null) clear(timer); timer = null; };
  const point = (x, y) => { last = [x, y]; act({ kind: 'point', x, y }); };
  const button = (name, down, at) => act({ kind: 'button', button: name, down, x: at[0], y: at[1] });
  const click = (name, at) => { button(name, true, at); button(name, false, at); };
  // A finger lifted or taken: once none is down the next starts over.
  const lift = (id) => {
    fingers.delete(id);
    if (fingers.size === 0) { state = 'idle'; first = null; second = null; }
  };
  return {
    down(id, x, y, t) {
      fingers.set(id, [x, y]);
      if (state === 'idle' && fingers.size === 1) {
        state = 'one';
        first = { id, at: [x, y], t };
        point(x, y);
        timer = set(() => {
          timer = null;
          if (state !== 'one') return;
          state = 'held';
          named('Hold, a right click');
          act({ kind: 'held' });
          click('right', first.at);
        }, LONG_PRESS_MS);
        return;
      }
      if (state === 'one' && fingers.size === 2) {
        stopTimer();
        state = 'two';
        second = { id, at: [x, y] };
        twoAt = t;
        return;
      }
      // A finger added to a drag or a gesture already decided, or a third.
      if (state === 'drag' || state === 'held' || state === 'two' || state === 'pinch' || state === 'pan') return;
    },
    move(id, x, y) {
      if (!fingers.has(id)) return;
      fingers.set(id, [x, y]);
      if (state === 'one' && id === first.id) {
        if (span(first.at, [x, y]) < TAP_SLOP_PX) return;
        stopTimer();
        state = 'drag';
        named('Drag');
        button('left', true, first.at);
        point(x, y);
        return;
      }
      if (state === 'drag' && id === first.id) { point(x, y); return; }
      if (state !== 'two' && state !== 'pinch' && state !== 'pan') return;
      if (id !== first.id && id !== second.id) return;
      const a = fingers.get(first.id);
      const b = fingers.get(second.id);
      if (state === 'two') {
        const m0 = middle(first.at, second.at);
        if (Math.abs(span(a, b) - span(first.at, second.at)) >= PINCH_PX) {
          state = 'pinch';
          named('Pinch');
          pinchFrom = [first.at, second.at];
        } else if (span(m0, middle(a, b)) >= PAN_PX) {
          state = 'pan';
          named('Two-finger drag');
          point(m0[0], m0[1]);
          mid = m0;
        } else return;
      }
      if (state === 'pinch') { act({ kind: 'pinch', from: pinchFrom, to: [a, b] }); return; }
      const m = middle(a, b);
      act({ kind: 'pan', dx: m[0] - mid[0], dy: m[1] - mid[1] });
      mid = m;
    },
    up(id, x, y, t) {
      if (!fingers.has(id)) return;
      if (state === 'one' && id === first.id) {
        stopTimer();
        const near = lastTap && first.t - lastTap.t <= DOUBLE_TAP_MS && span(lastTap.at, first.at) <= DOUBLE_TAP_PX;
        named(near ? 'Double tap' : 'Tap');
        if (near) point(lastTap.at[0], lastTap.at[1]);
        const at = near ? lastTap.at : first.at;
        click('left', at);
        lastTap = near ? null : { at, t };
      } else if (state === 'drag' && id === first.id) {
        if (!last || last[0] !== x || last[1] !== y) point(x, y);
        button('left', false, [x, y]);
        lastTap = null;
      } else if (state === 'held' && id === first.id) {
        lastTap = null;
      } else if (state === 'two' && (id === first.id || id === second.id)) {
        if (t - twoAt <= TWO_TAP_MS) { named('Two-finger tap, a right click'); click('right', first.at); }
        lastTap = null;
        state = 'done';
      } else if ((state === 'pinch' || state === 'pan') && (id === first.id || id === second.id)) {
        act({ kind: 'viewEnd' });
        state = 'done';
      }
      lift(id);
    },
    cancel(id) {
      if (!fingers.has(id)) return;
      // A finger the gesture ignores, added to a drag or past the second,
      // is only lifted, as up() lifts it: ending the gesture there kept a
      // drag's left button down until the next tap (R1-47 in
      // docs/audit/2026-11-06-release-review/).
      const own = (first !== null && id === first.id)
        || (second !== null && id === second.id && (state === 'two' || state === 'pinch' || state === 'pan'));
      if (!own) { lift(id); return; }
      stopTimer();
      if (state === 'drag' && id === first.id) button('left', false, last || first.at);
      if ((state === 'pinch' || state === 'pan') && (id === first.id || id === second.id)) act({ kind: 'viewEnd' });
      if (state !== 'idle') state = 'done';
      lastTap = null;
      lift(id);
    },
    reset() {
      stopTimer();
      fingers.clear();
      state = 'idle';
      first = null;
      second = null;
      lastTap = null;
    },
  };
}

// ── On a phone, step 3: the on-screen keyboard ─────────────────────────────
// docs/design/2026-10-20-phone-step-3.md.

/// What the keyboard's text area holds between words, so that Backspace
/// always has something to delete and its deletion an input event to read.
export const SOFT_FILLER = '________';

/// What changed at the end of the text area's text from `before` to `after`:
/// `erase` characters removed (code points, as Backspace removes them) and
/// `text` added. A keyboard edits at the end, a word's correction included.
export function softKeyDiff(before, after) {
  const a = Array.from(before);
  const b = Array.from(after);
  let same = 0;
  while (same < a.length && same < b.length && a[same] === b[same]) same++;
  return { erase: a.length - same, text: b.slice(same).join('') };
}

/// The keys and characters to send for `erase` Backspaces then `text`: a
/// line break as Enter (CR LF as one), a tab as Tab, and `<` and `>` as the
/// key left of Z, without and with Shift, which grd's Unicode path types as
/// z and x (the spike); anything else as a character. `{ key, shift? }` is
/// a key by its KeyboardEvent code, `{ char }` one character.
export function softKeyItems(erase, text) {
  const items = [];
  for (let i = 0; i < erase; i++) items.push({ key: 'Backspace' });
  const chars = Array.from(text.replace(/\r\n/g, '\n'));
  for (const c of chars) {
    if (c === '\n' || c === '\r') items.push({ key: 'Enter' });
    else if (c === '\t') items.push({ key: 'Tab' });
    else if (c === '<') items.push({ key: 'IntlBackslash' });
    else if (c === '>') items.push({ key: 'IntlBackslash', shift: true });
    else items.push({ char: c });
  }
  return items;
}

/// The key a shortcut means by a letter or digit typed with a latched key:
/// its place on a US layout, as shortcuts are by position, and whether it
/// needs Shift; null for any other character.
function shortcutKey(c) {
  if (/^[a-z]$/.test(c)) return { key: 'Key' + c.toUpperCase() };
  if (/^[A-Z]$/.test(c)) return { key: 'Key' + c, shift: true };
  if (/^[0-9]$/.test(c)) return { key: 'Digit' + c };
  return null;
}

/// The wire for `items` (softKeyItems'), with the `latched` keys (codes, in
/// the order latched) held around the first item alone: `['key', code,
/// down]` for a key the page maps as the desktop page does, `['unicode',
/// unit]` for a UTF-16 unit, typed: its press and its release as one event,
/// which the page sends as one Input PDU, since a character is never held
/// and a press whose release was lost with the connection stayed down on
/// the remote desktop, which repeated it
/// (docs/design/2026-11-04-typing-modes.md, the revision of 2026-12-07). A
/// letter or digit under a latched key goes as its key, any other character
/// as itself between them.
export function softKeyEvents(items, latched = []) {
  const out = [];
  const tap = (item) => {
    if (item.char !== undefined) {
      for (let i = 0; i < item.char.length; i++) out.push(['unicode', item.char.charCodeAt(i)]);
      return;
    }
    if (item.shift) out.push(['key', 'ShiftLeft', true]);
    out.push(['key', item.key, true], ['key', item.key, false]);
    if (item.shift) out.push(['key', 'ShiftLeft', false]);
  };
  items.forEach((item, i) => {
    if (i > 0 || latched.length === 0) { tap(item); return; }
    for (const code of latched) out.push(['key', code, true]);
    tap((item.char !== undefined && shortcutKey(item.char)) || item);
    for (const code of [...latched].reverse()) out.push(['key', code, false]);
  });
  return out;
}

// ── Keys (docs/design/2026-10-26-island.md, In a session) ──────────────────
// What the keyboard in front of you cannot give the remote desktop. Its
// characters go as the phone keyboard's do (softKeyItems, softKeyEvents);
// its combinations as their keys, each pressed in order and let go in
// reverse (comboEvents).

/// The characters Keys types where the remote desktop's cursor is.
export const KEY_CHARS = Object.freeze(['|', '\\', '@', '~', '`', '^', '{', '}', '[', ']', '<', '>', '#', '$', '€', '&']);

/// The keys this computer keeps for itself, by their KeyboardEvent codes.
export const KEY_COMBOS = Object.freeze([
  { name: 'Ctrl+Alt+Del', codes: ['ControlLeft', 'AltLeft', 'Delete'] },
  { name: 'Windows key', codes: ['MetaLeft'] },
  { name: 'Alt+Tab', codes: ['AltLeft', 'Tab'] },
  { name: 'Alt+F4', codes: ['AltLeft', 'F4'] },
  { name: 'Print Screen', codes: ['PrintScreen'] },
  { name: 'Esc', codes: ['Escape'] },
]);

/// `codes` pressed in order and let go in reverse, in softKeyEvents' shape.
export function comboEvents(codes) {
  return [...codes.map((code) => ['key', code, true]), ...[...codes].reverse().map((code) => ['key', code, false])];
}

/// What Type text says once it has sent `count` characters: a count, never
/// the words, which are the person's (CLAUDE.md, Keys). Nothing for none.
export function typedWords(count) {
  if (!Number.isInteger(count) || count <= 0) return '';
  return count === 1 ? 'Sent 1 character' : `Sent ${count} characters`;
}

/// What Keys says when it has no session to send to, while a reconnect
/// waits (R1-35 of docs/audit/2026-11-06-release-review/): Type text keeps
/// its words rather than say they went.
export const KEYS_NOT_SENT = 'Not sent: not connected to the remote desktop';
/// What Keys says while a redirect's login runs (T1-22 of the same audit):
/// the wasm drops every key event queued meanwhile (input::after_login),
/// so nothing is sent and Type text keeps its words.
export const KEYS_SIGNING_IN = 'Not sent: the remote desktop is still signing in';

const SOFT_NAMED = new Set(['Enter', 'Backspace', 'Tab', 'Escape', 'ArrowLeft', 'ArrowRight', 'ArrowUp',
  'ArrowDown', 'Delete', 'Home', 'End', 'PageUp', 'PageDown']);

/// The key, by its code, that a keydown in the keyboard's text area names
/// with its own `key` (a Bluetooth keyboard's, or Gboard's Enter), whose
/// code is the same word; null for a character or a key read otherwise.
export function softKeyNamed(key) {
  return SOFT_NAMED.has(key) ? key : null;
}

/// Whether a phone's keyboard is open, by the visual viewport's height
/// against the window's: a keyboard takes far more than a browser's bar.
export function softKeyboardShown(viewHeight, windowHeight) {
  return Number.isFinite(viewHeight) && Number.isFinite(windowHeight) && viewHeight < windowHeight * 0.85;
}

/// Whether `el` is one a phone raises its keyboard for: a text area, a
/// text-like input or an editable element.
const NO_TEXT_INPUTS = new Set(['checkbox', 'radio', 'range', 'button', 'submit', 'reset', 'file', 'color', 'image', 'hidden']);
export function takesText(el) {
  if (!el || typeof el !== 'object') return false;
  if (el.isContentEditable === true) return true;
  const tag = typeof el.tagName === 'string' ? el.tagName.toUpperCase() : '';
  if (tag === 'TEXTAREA') return true;
  return tag === 'INPUT' && !NO_TEXT_INPUTS.has(typeof el.type === 'string' ? el.type.toLowerCase() : '');
}

/// On a touch screen, whether Fit to browser window leaves the window's
/// change alone because a keyboard made it. Chrome on Android with its
/// address bar at the bottom shrinks the bar to a strip naming the site
/// while a keyboard is up, so the window is taller for as long (28 CSS px
/// in the maintainer's recording of 2026-12-07), and a browser
/// whose keyboard resizes the page makes it far shorter. Followed, each is
/// a new desktop asked of the server as the keyboard comes and another as
/// it goes: the remote desktop's windows laid out twice, and the picture
/// with them (measured with the page as a phone on the lab's GNOME guest:
/// 640 x 856 to 884 and back, a keyboard). So while a keyboard is or may be
/// up, `editing` (a text field has the focus: `takesText`) or the visual
/// viewport saying one is (`viewHeight` against `windowHeight`,
/// `softKeyboardShown`), a window as wide as the one a desktop was last
/// asked for, `width` against `widthAsked`, is not followed. Nor while the
/// room is still `held` as a keyboard found it (`heldRoom`): the keyboard
/// just gone, the browser's own part of the window not back yet. A keyboard
/// never changes a window's width; a phone turned does, and that is
/// followed, keyboard or not. The page follows the window again when the
/// keyboard has gone.
///
/// The widths are the window's, never the desktop's
/// (docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md, 8): a
/// touch screen's Fit keeps the window's shape, so the desktop of a window
/// lower than the smallest desktop is as wide as its height asks, and a
/// keyboard's 28 px on a phone on its side, 857 x 380, would be a desktop
/// of 1008 x 480 for one of 1082: another width, and no phone turned.
export function fitWaitsForKeyboard({ touch, editing, held, viewHeight, windowHeight, width, widthAsked } = {}) {
  if (touch !== true) return false;
  if (editing !== true && held !== true && !softKeyboardShown(viewHeight, windowHeight)) return false;
  return Number.isFinite(width) && width === widthAsked;
}

/// The most a view zooms the whole desktop, the zoom within which a view
/// let go of goes back to whole, and the least a view ever zooms.
export const ZOOM_MAX = 8;
export const ZOOM_SNAP = 1.1;
export const ZOOM_LEAST = 0.25;

/// The least a view zooms: the zoom at which the picture, its `box` as laid
/// out whole, is whole in the `room` it shows in. 1 wherever the room holds
/// the box, which is everywhere but under a phone's keyboard: the box is
/// fitted into the room as the keyboard found it, and the room over the keys
/// is shorter (448 x 856 in 448 x 432 on the lab's phone: about a half). There a
/// pinch goes on past whole until all of the desktop shows over the keys
/// (docs/design/2026-10-20-phone-step-3.md, A pinch past whole; the
/// maintainer's ask of 2026-12-08). Never under ZOOM_LEAST, whatever the
/// room, and 1 where nothing is laid out.
export function wholeZoom(box, room) {
  if (!box || !room || !(box.width > 0) || !(box.height > 0) || !(room.width > 0) || !(room.height > 0)) return 1;
  return Math.max(ZOOM_LEAST, Math.min(1, room.width / box.width, room.height / box.height));
}

/// How small a view may be made where the person lets a pinch make the
/// desktop smaller (the page's Pinch to make the desktop smaller, this
/// browser's, which a room then says as its `least`): half of whole.
export const ZOOM_SMALL = 0.5;

/// The least a view zooms in `room`: the picture whole there (wholeZoom),
/// or what the room lets a view be made, `room.least`, where that is
/// smaller. Never under ZOOM_LEAST.
export function leastZoom(box, room) {
  const allowed = room && Number.isFinite(room.least) && room.least > 0 ? room.least : 1;
  return Math.max(ZOOM_LEAST, Math.min(wholeZoom(box, room), allowed));
}

/// How far under the least a view goes while two fingers ask for less: a
/// quarter of what they ask.
export const ZOOM_GIVE = 0.25;

/// The zoom shown for one `asked` under the `least`, while the fingers are
/// down: the least less ZOOM_GIVE of the share of it they ask away, so a
/// quarter under it at the most. A pinch that stopped dead at the least
/// read as one the page had not heard (the maintainer, 2026-12-08); so the
/// picture gives a little, and goes back when the fingers lift
/// (settleView), as a picture in a viewer does.
export function bandZoom(asked, least) {
  if (!(least > 0) || !Number.isFinite(asked) || asked >= least) return least;
  return least * (1 - ZOOM_GIVE * (1 - Math.max(0, asked) / least));
}

/// `zoom` times the box put in the room: on each axis a picture larger than
/// the room covers it, from (x, y) held to that, and one no larger is
/// centred.
function placedView(zoom, x, y, box, room) {
  const axis = (pos, size, roomSize) => {
    const spare = roomSize - size;
    // A picture that fills the room to within a thousandth of a pixel
    // fills it: the zoom that makes it whole there is a quotient, and its
    // product with the box is the room only to the last bit.
    if (Math.abs(spare) < 1e-3) return 0;
    if (spare > 0) return spare / 2;
    const p = Number.isFinite(pos) ? pos : 0;
    return Math.min(Math.max(p, spare), 0);
  };
  return { zoom, x: axis(x, box.width * zoom, room.width), y: axis(y, box.height * zoom, room.height) };
}

/// A view of the fitted desktop: `{ zoom, x, y }`, its picture `zoom` times
/// the laid-out `box` (`{ width, height }`) with its top left at (x, y) in
/// the `room` the desktop shows in, CSS px. Held to leastZoom..ZOOM_MAX; on
/// each axis a picture larger than the room covers it, one no larger is
/// centred.
export function clampView(view, box, room) {
  const z = Number.isFinite(view.zoom) ? Math.min(Math.max(view.zoom, leastZoom(box, room)), ZOOM_MAX) : 1;
  return placedView(z, view.x, view.y, box, room);
}

/// The view a pinch makes of `start`: zoomed by how far the two fingers
/// spread `from` their first places `to` their places now, the point under
/// their first midpoint kept under their midpoint now. Asked under the
/// least a view zooms in the room, it gives a little (bandZoom) for as long
/// as the fingers are down: settleView is what a view let go is held to.
export function pinchView(start, from, to, box, room) {
  const d0 = span(from[0], from[1]);
  const asked = start.zoom * (d0 > 0 ? span(to[0], to[1]) / d0 : 1);
  const least = leastZoom(box, room);
  const zoom = asked < least ? bandZoom(asked, least) : Math.min(asked, ZOOM_MAX);
  const m0 = middle(from[0], from[1]);
  const m1 = middle(to[0], to[1]);
  const px = (m0[0] - start.x) / start.zoom;
  const py = (m0[1] - start.y) / start.zoom;
  return placedView(zoom, m1[0] - px * zoom, m1[1] - py * zoom, box, room);
}

/// `view` panned by (dx, dy), and the `rest` of the move the view could not
/// take, at its edge, for the remote desktop to scroll by.
export function panView(view, dx, dy, box, room) {
  const moved = clampView({ zoom: view.zoom, x: view.x + dx, y: view.y + dy }, box, room);
  return { view: moved, rest: { dx: dx - (moved.x - view.x), dy: dy - (moved.y - view.y) } };
}

/// A view let go of: near whole, whole. Where it was let go, held to the
/// room: a picture taller than its room, as a phone's keyboard leaves it,
/// stays where two fingers moved it. Until 2026-12-08 a view under the
/// snap was put at its top as well, so what the keyboard covered showed
/// only for as long as the fingers were down (the maintainer, from the
/// phone: no way to see what is behind the keyboard).
///
/// Near is within ZOOM_SNAP, as a ratio, either way: a tenth. And where
/// the picture whole is not all of it in the room (wholeZoom under 1, a
/// phone's keyboard up), all of it is a second place a view let go near
/// goes to, the nearer of the two winning. A view let go under the least
/// it zooms, where a pinch gave under the fingers (bandZoom), goes back to
/// the least.
export function settleView(view, box, room) {
  const all = wholeZoom(box, room);
  const off = (stop) => Math.max(view.zoom / stop, stop / view.zoom);
  const stop = all < 1 && off(all) < off(1) ? all : 1;
  const near = Number.isFinite(view.zoom) && view.zoom > 0 && off(stop) < ZOOM_SNAP;
  return clampView(near ? { zoom: stop, x: view.x, y: view.y } : view, box, room);
}

/// `view` as its room changes from `before` to `after`, held to the room it
/// now has (clampView), and one that showed the picture whole in the room
/// before, smaller than whole, shows it whole in this one: a keyboard grown
/// a row leaves all of the desktop over it, as the person put it, and a
/// keyboard gone leaves it whole. Any other view keeps its size.
export function roomView(view, box, before, after) {
  const was = before ? wholeZoom(box, before) : 1;
  const all = was < 1 && Number.isFinite(view.zoom) && Math.abs(view.zoom - was) < 1e-6;
  return clampView(all ? { zoom: wholeZoom(box, after), x: view.x, y: view.y } : view, box, after);
}
/// The view as a phone's keyboard finds it: held to the `room` over the
/// keys, and where `point`, the place last pressed on the desktop (CSS px
/// of the picture whole, its `box`), would then stand lower than the room's
/// middle, moved up until it stands there, or as far as the picture goes.
/// What is typed goes where the person last pressed, more often than not,
/// and the picture's top is not where that is. Nothing sideways: a keyboard
/// takes no width. Without a place, the room alone (clampView).
/// Whether `point` of the picture (CSS px of it whole) shows in `room` as
/// `view` has it: what a keyboard on its way may bring over its keys
/// (viewOverKeys). A place the person has since zoomed or moved away from
/// is not gone back to as they start to type.
export function placeShows(view, room, point) {
  if (!view || !room || !point || !Number.isFinite(point.x) || !Number.isFinite(point.y)) return false;
  const x = view.x + point.x * view.zoom;
  const y = view.y + point.y * view.zoom;
  return x >= 0 && x <= room.width && y >= 0 && y <= room.height;
}
export function viewOverKeys(view, box, room, point) {
  const held = clampView(view, box, room);
  if (!point || !Number.isFinite(point.y)) return held;
  const middle = room.height / 2;
  const stands = held.y + point.y * held.zoom;
  if (stands <= middle) return held;
  return clampView({ zoom: held.zoom, x: held.x, y: middle - point.y * held.zoom }, box, room);
}

/// The canvas's CSS transform for `view`, the box laid out with its top left
/// at `laid` (`{ x, y }`) in the room: `none` for the box where it lies.
export function viewTransform(view, laid) {
  const tx = view.x - laid.x;
  const ty = view.y - laid.y;
  if (view.zoom === 1 && tx === 0 && ty === 0) return 'none';
  return `translate(${tx}px, ${ty}px) scale(${view.zoom})`;
}

/// How long a touch screen's room stays as a keyboard found it once the
/// keyboard has gone and the stage is still taller, ms: the browser gave
/// its part of the window back within a quarter second of the keyboard's
/// going in the recording `heldRoom` is written from.
export const ROOM_HELD_MS = 1000;

/// The room a touch screen's desktop is shown in, held as a keyboard found
/// it: what was held before (`null` for nothing), and whether a keyboard is
/// `up` or on its way (a field that takes text has the focus, or the visual
/// viewport is cut), the stage's height now and the time, give what is held
/// now, `{ height, goneAt }` or `null`.
///
/// Chrome on Android takes 28 CSS px of its own away at the window's bottom
/// 67 ms after the tap that brings a keyboard, 13 ms before the keyboard,
/// and gives them back once the keyboard has gone (the maintainer's
/// recording of 2026-12-07, read frame by frame: its address bar, at the
/// bottom on that phone, shrunk to a strip naming the site for as long as
/// the keyboard is up). The stage is as tall as
/// the page, so it was 28 px taller for as long, all of it where the
/// keyboard is, and a picture in the stage's middle moved 14 px down as the
/// keyboard came and 14 px up after it had gone. So the room is the stage
/// as the keyboard found it, from the moment a text field takes the focus,
/// which is before the browser takes anything, until the stage is that
/// height again, or `ROOM_HELD_MS` after the keyboard went for a browser
/// that keeps its part away: then the taller stage is the room. Nothing
/// here asks which part of the browser left or how CSS's small viewport
/// (`100svh`) counts it, which was not measured on the phone. A stage not
/// laid out says nothing.
export function heldRoom(held, { up, stageHeight, now } = {}) {
  if (!Number.isFinite(stageHeight) || stageHeight <= 0) return held || null;
  if (!held) return up === true ? { height: stageHeight, goneAt: null } : null;
  if (up === true) return held.goneAt === null ? held : { height: held.height, goneAt: null };
  if (stageHeight <= held.height) return null;
  if (held.goneAt === null) return { height: held.height, goneAt: now };
  return now - held.goneAt >= ROOM_HELD_MS ? null : held;
}

/// How tall the room is that a touch screen's desktop shows in: the stage,
/// `stageHeight`, no taller than what is held for a keyboard, `heldHeight`
/// (`heldRoom`'s; nothing held is 0), both CSS px.
export function shownRoomHeight(stageHeight, heldHeight) {
  return Number.isFinite(heldHeight) && heldHeight > 0 ? Math.min(stageHeight, heldHeight) : stageHeight;
}

/// How long a phone's keyboard is waited for after the tap that asks for
/// it, ms: it came 80 ms after the tap in the maintainer's recording of
/// 2026-12-07, and this is about twice that.
export const KEYBOARD_COMES_MS = 150;

/// How long a glide waits before it sets off, ms: while the phone's
/// keyboard is `coming` (asked for, the visual viewport not cut yet), until
/// `KEYBOARD_COMES_MS` after the row of keys was shown, `sinceMs` ago. At
/// the tap the row stands at the window's bottom and the room over it is
/// shorter; then the browser takes its 28 px and the row is lower; then the
/// keyboard is there: a picture and a row that set off at each were sent
/// three ways in 80 ms. Waiting, they set off once, with the keyboard, and
/// with no keyboard coming (one of keys attached) they go where the row
/// leaves them when the wait is over.
export function glideWait({ coming, sinceMs } = {}) {
  if (coming !== true || !Number.isFinite(sinceMs)) return 0;
  return Math.max(0, KEYBOARD_COMES_MS - Math.max(0, sinceMs));
}

/// What a layout of the fitted desktop is to its view, `before` the layout
/// the view was last shown in and `after` this one, each `{ width, height,
/// roomWidth, roomHeight }`: the desktop's size in its own pixels and the
/// stage's in CSS px. `'new'` for a first layout, another desktop or a room
/// of another width (the phone turned): the view starts whole. `'room'` for
/// a room only taller or shorter, which is what a keyboard does to a window:
/// Chrome on Android shrinks an address bar at the bottom as the keyboard
/// comes, 28 CSS px in the maintainer's recording of 2026-12-07, and a
/// browser whose keyboard
/// resizes the page takes the keyboard's height. The view is kept there, held
/// to the room it now has: until then every change of the stage took a
/// zoomed view back to whole as the person went to type into it. `null`
/// when nothing changed.
export function layoutChange(before, after) {
  if (!before) return 'new';
  if (before.width !== after.width || before.height !== after.height || before.roomWidth !== after.roomWidth) return 'new';
  return before.roomHeight !== after.roomHeight ? 'room' : null;
}

/// Where the picture is drawn in its room, `{ zoom, x, y }`, by `transform`,
/// the canvas's computed transform (CSS Transforms 1, 13: `none` or
/// `matrix(a, b, c, d, tx, ty)`), over the box laid out with its top left at
/// `laid`: read while a glide runs, so that the next one starts where the
/// picture is. Null for anything else, from which nothing glides.
export function drawnView(transform, laid) {
  if (transform === 'none' || transform === '') return { zoom: 1, x: laid.x, y: laid.y };
  const m = /^matrix\(([^)]*)\)$/.exec(typeof transform === 'string' ? transform : '');
  if (!m) return null;
  const n = m[1].split(',').map((s) => Number(s));
  if (n.length !== 6 || !n.every(Number.isFinite) || !(n[0] > 0)) return null;
  return { zoom: n[0], x: laid.x + n[4], y: laid.y + n[5] };
}

/// The two transforms a glide of the picture runs between, `from` the view
/// it is drawn at and `to` the view it goes to, over the box laid out at
/// `laid`: each spelled out, `viewTransform`'s `none` included, so that the
/// browser interpolates like with like. Null where there is no place to
/// come from or the picture is there already, to within half a CSS px.
export function glideFrames(from, to, laid) {
  if (!from || !to) return null;
  if (Math.abs(from.x - to.x) < 0.5 && Math.abs(from.y - to.y) < 0.5 && Math.abs(from.zoom - to.zoom) < 0.001) return null;
  const at = (v) => `translate(${v.x - laid.x}px, ${v.y - laid.y}px) scale(${v.zoom})`;
  return [at(from), at(to)];
}

/// How long a glide takes and how it eases, by whether it goes up, as a
/// phone's keyboard comes, or down, as it goes: the keyboard's own pace, so
/// that the picture and the row of keys move with it. Fitted to the
/// keyboard in the maintainer's recording of 2026-12-07 (Gboard on Android,
/// its top edge found in each frame, about 100 frames a second while it
/// moves). Coming, it has gone 21 % of its way 29 ms after the visual
/// viewport is cut, 55 % at 62 ms, 80 % at 112 ms and all of it at 247 ms:
/// fast first, which this curve over 260 ms is to within a hundredth at
/// every frame. Going, it is off the screen about 100 ms after the tap,
/// slow at neither end for long. Another keyboard's pace is its own, and no
/// API says it.
const GLIDE_UP = Object.freeze({ duration: 260, easing: 'cubic-bezier(0.1, 0.4, 0.2, 1)' });
const GLIDE_DOWN = Object.freeze({ duration: 120, easing: 'cubic-bezier(0.4, 0, 0.3, 1)' });
export function glideTiming(fromY, toY) {
  return toY < fromY ? GLIDE_UP : GLIDE_DOWN;
}

/// Whether the session bar, with its tab and its line, glides to a new
/// place or is put there: `before` how it was last laid and `after` how it
/// is now, each `{ edge, width, height, viewWidth, viewHeight }`, the bar's
/// edge and size and the window it is placed in (barViewTo's). It glides
/// when that window grew taller or shorter and nothing else changed, which
/// is what a phone's keyboard, its row of keys and the browser's own part
/// of the window do to it. Put, never glided: a first place, another edge
/// (another shape), a bar of another size (grown by its hint, it keeps its
/// edge and not its corner), a window of another width (the phone turned),
/// and a place changed in the same window (a drop, a place chosen), which
/// the person made.
export function barGlides(before, after) {
  if (!before || !after) return false;
  return before.edge === after.edge && before.width === after.width && before.height === after.height
    && before.viewWidth === after.viewWidth && before.viewHeight !== after.viewHeight;
}

/// How far a glide by the `translate` property has an element from its own
/// place now, `{ x, y }` in CSS px, by its computed `translate` (CSS
/// Transforms 2, 5: `none`, or one to three lengths, the second 0 where it
/// is left out): read while a glide runs, so that the next one starts where
/// the thing is drawn. Anything but lengths in px says it is at its place.
export function translateOffset(translate) {
  const parts = typeof translate === 'string' ? translate.trim().split(/\s+/) : [];
  const px = parts.map((p) => (/^-?\d*\.?\d+(e-?\d+)?px$/.test(p) ? parseFloat(p) : NaN));
  if (!px.length || px.length > 3 || !px.every(Number.isFinite)) return { x: 0, y: 0 };
  return { x: px[0], y: px.length > 1 ? px[1] : 0 };
}

/// The edge an arrow key on the bar's grip moves it to, or null.
export function edgeForArrow(key) {
  return { ArrowUp: 'top', ArrowDown: 'bottom', ArrowLeft: 'left', ArrowRight: 'right' }[key] || null;
}

/// The bar's rule, with the page's timers injected (`set(fn, ms)` returns
/// a handle `clear` takes, as `debounce`'s do) and `onChange(shown)` called
/// whenever it comes out or tucks away. `start()` keeps the holds already
/// on: a reconnect's go-live starts it again while the pointer may still be
/// on the bar or a popover open. `tuck()` tucks it at once, as its timer
/// would, unless a hold is on: a press on the remote desktop
/// (docs/design/2026-10-29-hide-the-bar.md). `stop()` forgets everything
/// without a word, the session having ended.
export function tuckingBar({ set, clear, onChange = () => {}, startMs = 3000, leaveMs = 1500, sayMs = 4000 } = {}) {
  const holds = new Set();
  let shown = false;
  let timer = null;
  const cancel = () => { if (timer !== null) { clear(timer); timer = null; } };
  const out = () => { if (!shown) { shown = true; onChange(true); } };
  const tuckIn = (ms) => {
    cancel();
    if (holds.size) return;
    timer = set(() => {
      timer = null;
      if (!holds.size && shown) { shown = false; onChange(false); }
    }, ms);
  };
  return {
    start() { out(); tuckIn(startMs); },
    reveal(ms = sayMs) { out(); tuckIn(ms); },
    tuck() {
      cancel();
      if (!holds.size && shown) { shown = false; onChange(false); }
    },
    hold(reason, on) {
      if (on) {
        holds.add(reason);
        cancel();
        out();
      } else if (holds.delete(reason)) {
        tuckIn(leaveMs);
      }
    },
    stop() { cancel(); holds.clear(); shown = false; },
    shown: () => shown,
  };
}

/// `+1.234 s`: the time of a Details line since Connect was pressed.
export function formatStepTime(ms) {
  const n = Number.isFinite(ms) && ms > 0 ? Math.round(ms) : 0;
  return '+' + (n / 1000).toFixed(3) + ' s';
}

/// The moment `at` (milliseconds since the epoch, Date.now()'s) as this
/// computer's clock read it, `offset` minutes behind UTC (Date's
/// getTimezoneOffset of that moment, so a line from before a change of
/// summer time keeps its own): a Date whose UTC fields are the local ones,
/// or null for no moment. A non-finite offset is UTC's.
function localMoment(at, offset) {
  if (typeof at !== 'number' || !Number.isFinite(at)) return null;
  return new Date(Math.round(at) - (Number.isFinite(offset) ? offset : 0) * 60000);
}

/// `16:08:06.123`: the time of day a Logs line came, local, 24 hours, to
/// the millisecond, or nothing for a line with no time of day
/// (docs/design/2026-12-18-logs-time-of-day.md). One fixed form, not the
/// browser's locale as Monitor's clock is: a line is read beside the
/// proxy's journal, and needs its milliseconds.
export function formatClockTime(at, offset) {
  const t = localMoment(at, offset);
  if (!t) return '';
  return `${twoDigits(t.getUTCHours())}:${twoDigits(t.getUTCMinutes())}:${twoDigits(t.getUTCSeconds())}.`
    + String(t.getUTCMilliseconds()).padStart(3, '0');
}

/// A Logs time's title: the line's date and time of day and its time since
/// the log began, `2026-12-18 16:08:06.123 (+12.345 s)`, since the column
/// shows one of the two and no date; the elapsed time alone for a line with
/// no time of day.
export function logTimeTitle(ms, at, offset) {
  const elapsed = formatStepTime(ms);
  const t = localMoment(at, offset);
  if (!t) return elapsed;
  const day = `${t.getUTCFullYear()}-${twoDigits(t.getUTCMonth() + 1)}-${twoDigits(t.getUTCDate())}`;
  return `${day} ${formatClockTime(at, offset)} (${elapsed})`;
}

const STEP_LEVELS = LOG_LEVELS;
const STEP_SOURCES = ['page', 'proxy', 'tls', 'core', 'wasm'];

/// The lines of one attempt for Details, newest last, at most `limit`:
/// past it the oldest after the first `head` go and are counted, so a flood
/// keeps both how it began and its latest lines (audit 2026-10-22, BUG-006).
/// `start(t)` begins an attempt at time `t` (performance.now()'s),
/// `add(level, source, text, t, at)` keeps a line with its time of day `at`
/// (Date.now()'s, never the start plus the elapsed time, which a computer
/// that slept moves apart; docs/design/2026-12-18-logs-time-of-day.md),
/// `last()` is the newest, and
/// `latest()` is the last line a person reads as a step (not a debug one),
/// for the summary while connecting. `headLines()` is how many of the first
/// lines are kept whatever comes, where the page marks what went.
/// `asText(timeWords)` is the lines as Copy writes them, each with the time
/// `timeWords(line)` gives, its time since Connect unless told. Pure: the
/// page passes the times.
export function connectLog({ limit = 2000, head = Math.floor(limit / 4) } = {}) {
  let origin = 0;
  let kept = [];
  let dropped = 0;
  const notKept = (n) => `(${n} line${n === 1 ? '' : 's'} not kept)`;
  return {
    start(t) { origin = Number.isFinite(t) ? t : 0; kept = []; dropped = 0; },
    add(level, source, text, t, at) {
      kept.push({
        ms: Math.max(0, Math.round((Number.isFinite(t) ? t : origin) - origin)),
        at: typeof at === 'number' && Number.isFinite(at) ? at : null,
        level: STEP_LEVELS.includes(level) ? level : 'debug',
        source: STEP_SOURCES.includes(source) ? source : 'page',
        text: String(text),
      });
      if (kept.length > limit) { kept.splice(head, 1); dropped += 1; }
    },
    lines() { return kept.map((l) => Object.assign({}, l)); },
    last() { return kept.length ? Object.assign({}, kept[kept.length - 1]) : null; },
    dropped() { return dropped; },
    headLines() { return Math.min(head, kept.length); },
    notKept,
    latest() {
      for (let i = kept.length - 1; i >= 0; i--) if (kept[i].level !== 'debug') return kept[i].text;
      return '';
    },
    asText(timeWords = (l) => formatStepTime(l.ms)) {
      const out = kept.map((l) => `${timeWords(l)}  ${l.source.padEnd(5)}  ${l.level.padEnd(5)}  ${l.text}`);
      if (dropped) out.splice(head, 0, notKept(dropped));
      return out.join('\n');
    },
  };
}

/// How long a finger rests on an icon button before the page names it, the
/// touch gestures' long press, and how long the name stays once the finger
/// lifts (docs/design/2026-11-13-logs-on-a-phone.md).
export const TOOL_HOLD_MS = LONG_PRESS_MS;
export const TOOL_TIP_MS = 1500;

/// What the tooltip card says of an icon button a finger holds: its
/// `label`, with `: on` or `: off` for one with a pressed state (`pressed`,
/// its aria-pressed), and under it its `title` where that says more than
/// the label (barTipLines' rule).
export function toolTipLines(label, pressed, title) {
  const name = String(label || '');
  if (!name) return [];
  const state = pressed === 'true' ? ': on' : pressed === 'false' ? ': off' : '';
  const lines = barTipLines(name, title);
  const why = lines.length === 2 ? lines[1] : lines[0] !== name ? lines[0] : '';
  if (!why) return [name + state];
  // A title that begins with the name says both, unless a state is said too.
  return lines.length === 1 && !state ? [why] : [name + state, why];
}

/// A finger's press and hold names an icon button without pressing it: a
/// browser title never shows for a finger, and a card at every tap only
/// flashed (the bar's, withdrawn for a finger on 2026-10-28). `down(el)` as
/// the finger lands on `el`; after `holdMs` there `show(el)`; `end()` as it
/// lifts, is taken by the browser or moves away, which before the time
/// names nothing and after it leaves the name for `tipMs`, then `hide()`.
/// `swallows(el)` is whether a click on `el` is the one that lift made,
/// true once: the page drops it, so the hold presses nothing. A hold whose
/// click never came swallows nothing later, since every `down` starts over.
/// `set` and `clear` are the timers, injected and wrapped as debounce's.
export function holdToName({ set, clear, show, hide, holdMs = TOOL_HOLD_MS, tipMs = TOOL_TIP_MS }) {
  let waiting = null;
  let leaving = null;
  let held = false;
  let named = false;
  let swallow = null;
  const stop = (timer) => { if (timer !== null) clear(timer); return null; };
  return {
    down(el) {
      waiting = stop(waiting);
      leaving = stop(leaving);
      if (named) { named = false; hide(); }
      held = false;
      swallow = null;
      waiting = set(() => {
        waiting = null;
        held = true;
        named = true;
        swallow = el;
        show(el);
      }, holdMs);
    },
    end() {
      waiting = stop(waiting);
      if (!held) return;
      held = false;
      leaving = set(() => {
        leaving = null;
        named = false;
        hide();
      }, tipMs);
    },
    swallows(el) {
      if (swallow === null || swallow !== el) return false;
      swallow = null;
      return true;
    },
  };
}

/// What the page does after a live session, or an attempt to bring one
/// back, ends with `text`, `attempt` reconnects having been made since the
/// loss: `{ again: true, delayMs, attempt, of }` for the next, or
/// `{ again: false }`, with `gaveUp: true` when the last has been made.
/// Only with the switch on (`enabled`, the prefs' `reconnect`), never in
/// Use all screens (`allScreens`), whose windows open only on a gesture,
/// and only for a lost connection, which during a reconnect includes the
/// proxy's `target unavailable`, the server not back yet (targetUnavailable).
///
/// An attempt made unseen, begun while the page was hidden (`unseen`),
/// that is lost again does not count (the maintainer's ask of 2026-11-25,
/// docs/design/2026-10-19-reconnect.md, A page in the background, on a
/// computer): the same attempt is made again, and no such attempt is the
/// last. While the page is still hidden (`hidden`) it waits as a shown
/// page's attempts do at first, by how many unseen tries this loss has had
/// (`tries`), so that a short cut is mended as soon, and
/// `RECONNECT_HIDDEN_MS` from then on; if the page shows meanwhile it goes
/// at once. The eight are attempts a person could have watched: spent
/// unseen on a network that was gone, they left a failure card to come
/// back to.
export function reconnectPlan({ enabled, allScreens, text, status, attempt, unseen, hidden, tries } = {}) {
  const made = Number.isInteger(attempt) && attempt > 0 ? attempt : 0;
  const lost = connectionLost(text, status) || (made > 0 && targetUnavailable(text, status));
  if (enabled !== true || allScreens === true || !lost) return { again: false };
  if (unseen === true && made > 0) {
    const pace = RECONNECT_DELAYS_MS[Number.isInteger(tries) && tries > 0 ? tries : 0];
    const delayMs = hidden === true ? Math.min(pace === undefined ? RECONNECT_HIDDEN_MS : pace, RECONNECT_HIDDEN_MS) : 0;
    return { again: true, delayMs, attempt: made, of: RECONNECT_DELAYS_MS.length, unseen: true };
  }
  const next = made + 1;
  if (next > RECONNECT_DELAYS_MS.length) return { again: false, gaveUp: true };
  return { again: true, delayMs: RECONNECT_DELAYS_MS[next - 1], attempt: next, of: RECONNECT_DELAYS_MS.length };
}

/// The longest a hidden page waits between its attempts to reconnect, each
/// uncounted (reconnectPlan): its first few come at a shown page's pace.
/// Chrome runs a hidden page's timers once a second, and once a minute
/// from five minutes hidden, so for a tab long hidden this is a minute.
export const RECONNECT_HIDDEN_MS = 20000;

/// How many attempts a hidden page makes for one loss before the next is
/// held until it shows: about nineteen minutes of them, so a
/// server switched off for the night is not asked every twenty seconds
/// until morning.
export const RECONNECT_HIDDEN_TRIES = 60;

/// Whether a waiting reconnect connects now, at `cause`: `'timer'`, its
/// delay run out; `'online'`, the browser saying the network is back; or
/// `'visible'`, the document shown again. `hidden` is whether the document
/// is hidden. A page shown again always tries at once, and a shown page
/// tries at its timer. A hidden page tries too, on a computer (the
/// maintainer's ask of 2026-11-25: coming back to the tab meant watching
/// the reconnect begin), but not on a touch screen (`touch`: Android cuts a
/// background tab's connections, so a try there is spent for nothing),
/// not while the browser says it is offline (`online` false), not past
/// `RECONNECT_HIDDEN_TRIES` unseen tries for this loss (`tries`), and not for
/// a session that went live while the page was hidden and was lost before the
/// page was shown (`unseenSession`): a hidden page reconnects once an absence
/// (the maintainer's choice of 2026-12-20, docs/design/2026-12-20-a-wake-check.md;
/// a lid-closed Mac's brief wakes made nine sessions an afternoon). Held, the
/// attempt waits until the page shows.
export function reconnectGoes(cause, hidden, { touch = false, online = true, tries = 0, unseenSession = false } = {}) {
  if (cause === 'visible') return true;
  if (cause !== 'timer' && cause !== 'online') return false;
  if (hidden !== true) return true;
  return touch !== true && online !== false && !(tries >= RECONNECT_HIDDEN_TRIES) && unseenSession !== true;
}

/// What Logs says of a reconnect held for once an absence (reconnectGoes'
/// `unseenSession`).
export const UNSEEN_HELD_LINE = 'page hidden: the session made in the background was lost too, so the reconnect waits until the page is shown';

// ── A sign-in that runs out ─────────────────────────────────────────────────
// docs/design/2026-12-17-a-sign-in-that-runs-out.md. A gateway in front of
// the proxy (Cloudflare Access on the maintainer's, whose sign-in lasts a
// day) answers a socket whose sign-in has run out with a redirect to its
// sign-in page, which fails the handshake (RFC 6455 4.1) as a network that
// is down fails it: 1006 and no reason, by the WebSockets standard's design.
// So the page asks the proxy's address for its own small file without
// following a redirect (Fetch 4.4, redirect mode "manual"), and a redirect
// there, which no network that is down gives, is a sign-in asked for.

/// How often a reconnect that waits for a sign-in asks again while the page
/// shows, and how long it gives one ask before taking it for no answer.
export const SIGN_IN_PROBE_MS = 3000;
export const SIGN_IN_PROBE_TIMEOUT_MS = 5000;

/// The proxy's own proxy.json, `{ debugLines }`, out of `text`, or null for
/// anything else: the one reading of it, which store.mjs's parseProxyInfo
/// is built on.
export function readProxyInfo(text) {
  let raw;
  try { raw = JSON.parse(typeof text === 'string' ? text : ''); } catch (_) { return null; }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw) || typeof raw.debugLines !== 'boolean') return null;
  return { debugLines: raw.debugLines };
}

/// What answered the page's ask for proxy.json (askGateway): `result` the
/// response's `{ type, status, body }`, or `{ rejected: true }` for a fetch
/// that failed or timed out. `sign-in` for an opaque redirect, a fetch with
/// redirect mode "manual" meeting a redirect (measured against Cloudflare
/// Access on 2026-12-17), or a 401, authentication asked for (RFC 9110
/// 15.5.2: a gateway's basic auth); `proxy` for the proxy's own file;
/// `unreachable` for no answer; `other` for anything else, a 403 among
/// them, a refusal of someone signed in asking for nothing a sign-in gives.
export function gatewayAnswer(result) {
  if (!result || typeof result !== 'object' || result.rejected === true) return 'unreachable';
  if (result.type === 'opaqueredirect' || result.status === 401) return 'sign-in';
  if (result.status === 200 && readProxyInfo(result.body) !== null) return 'proxy';
  return 'other';
}

/// When a reconnect that waits for a sign-in asks again: every
/// SIGN_IN_PROBE_MS while the page shows, every RECONNECT_HIDDEN_MS while it
/// is hidden on a computer, and not until the page shows on a touch screen
/// (whose browser cuts a hidden tab's connections) or the browser is online
/// again (null). An ask reaches the gateway alone, never the server.
export function signInProbeDelay({ hidden, touch, online } = {}) {
  if (online === false) return null;
  if (hidden !== true) return SIGN_IN_PROBE_MS;
  return touch === true ? null : RECONNECT_HIDDEN_MS;
}

/// What a reconnect that waits for a sign-in says, as two phrases, what
/// happened and what to do: the loading view's two lines, over its button.
/// They name no gateway (Cloudflare Access, a gateway's basic auth, any
/// sign-in in front of the proxy is the person's sign-in provider), and say
/// `seem`, since the page reads a redirect and not the gateway's reason;
/// each fits one of the stage line's two at a phone's width
/// (docs/design/2026-12-17-a-sign-in-that-runs-out.md, 6).
export function signInLines() {
  return ['You seem to be signed out of your sign-in provider', 'Sign in again, and this page reconnects by itself'];
}
/// The bar's line for it: the two as sentences.
export function signInLine() {
  return signInLines().join('. ');
}

/// The name of the window Sign in again opens, so a second press reuses it.
export const SIGN_IN_WINDOW = 'remoSignIn';
/// The popup's size, in CSS px: room for a sign-in provider's pages.
const SIGN_IN_SIZE = { width: 480, height: 640 };
/// The features Sign in again opens its window with (HTML 7.2.2.1, the
/// `popup` feature and its size and place): a popup of SIGN_IN_SIZE centred
/// on the page's window `win` (its screenX, screenY, outerWidth and
/// outerHeight), held inside the screen `screen` it is on (availLeft,
/// availTop, availWidth, availHeight, its corner where it is smaller); the
/// size alone, placed by the browser, where either is unknown.
export function signInFeatures(win, screen) {
  const { width, height } = SIGN_IN_SIZE;
  const size = `popup,width=${width},height=${height}`;
  const w = win || {};
  if (![w.screenX, w.screenY, w.outerWidth, w.outerHeight].every(Number.isFinite) || !(w.outerWidth > 0 && w.outerHeight > 0)) return size;
  let left = Math.round(w.screenX + (w.outerWidth - width) / 2);
  let top = Math.round(w.screenY + (w.outerHeight - height) / 2);
  const sc = screen || {};
  if ([sc.availLeft, sc.availTop, sc.availWidth, sc.availHeight].every(Number.isFinite)) {
    left = Math.max(sc.availLeft, Math.min(left, sc.availLeft + sc.availWidth - width));
    top = Math.max(sc.availTop, Math.min(top, sc.availTop + sc.availHeight - height));
  }
  return `${size},left=${left},top=${top}`;
}

/// What the page adds to a Connect's failure when the proxy's address then
/// asked for a sign-in, which the card's box reads (explainFailure).
const SIGN_IN_ASKED = 'the address of the proxy asked for a sign-in';
/// `text`, a failure whose socket never opened, with the answer after it.
export function signInEnded(text) {
  return `${typeof text === 'string' ? text : ''}; ${SIGN_IN_ASKED}`;
}

/// The BroadcastChannel (HTML 9.5) a page opened by Sign in again posts
/// `{ kind: 'signed-in' }` on, which a page waiting for the sign-in hears as
/// its cue to ask again at once.
export const SIGN_IN_CHANNEL = 'remo-sign-in';
/// The query word the loading view's link opens the page with, and the
/// address it opens (relative to the page's; the markup's href says the same,
/// held by the sign-in guard).
const SIGNED_IN = 'signed-in';
export const SIGNED_IN_QUERY = '?' + SIGNED_IN;
/// Whether `search`, the page's `location.search`, says it was opened by
/// Sign in again.
export function signedInHere(search) {
  if (typeof search !== 'string' || !search) return false;
  return new URLSearchParams(search).has(SIGNED_IN);
}
/// `search` without the word, for the address the page then shows, '' when
/// nothing is left.
export function withoutSignedIn(search) {
  if (typeof search !== 'string' || !search) return '';
  const params = new URLSearchParams(search);
  params.delete(SIGNED_IN);
  const rest = params.toString();
  return rest ? '?' + rest : '';
}
/// The status line of a page opened by Sign in again, which its card says
/// plainly (cardBox).
export const SIGNED_IN_SAID = 'signed in again: the remo tab you came from reconnects by itself';

// ── A connection gone silent (R2-19, docs/audit/2026-11-06-release-review/) ─
// A connection that dies with no FIN or RST reaching the browser (a laptop
// woken on another network, an address that roamed) fires no close event
// until the operating system's TCP gives up, minutes later, and the session
// sat frozen and Connected meanwhile. grd asks the client for a round trip
// (MS-RDPBCGR 2.2.14.1.1, the RTT Measure Request) every 70 to 700 ms on a
// still desktop as on a busy one, with no gap over 0.7 s in 2.5 minutes
// (docs/design/2026-10-19-reconnect.md), so a connection whose server kept
// asking and that then hears nothing for many times that is gone, and is
// ended as lost, which the reconnect mends.

/// The page's tick the watch reads on, and how late a reading may come
/// after the last before it is a gap (a blocked thread, a sleep), after
/// which the silence is counted afresh: timers stop while a laptop sleeps.
export const LINK_TICK_MS = 500;
export const LINK_LATE_MS = 1000;
/// How long a connection whose server kept asking may hear nothing before
/// it is taken for lost: about 28 times the longest gap measured between
/// grd's requests, so a stall the network recovers from is let be, and a
/// wrong call costs a rejoin, which lands back in the session.
export const LINK_SILENT_MS = 20000;
/// How long the same silence lasts before the watch says the connection is
/// quiet, which greys the picture and ends nothing: about four times the
/// longest gap measured between grd's requests
/// (docs/design/2026-11-11-quiet-connection-and-rating.md).
export const LINK_QUIET_MS = 3000;
/// What the bar says as the connection goes quiet, and as it is heard again.
export const QUIET_LINE = 'The remote desktop is not answering';
export const ANSWERING_LINE = 'The remote desktop is answering again';
/// How long the popup at the top says the connection is back before it goes
/// (docs/design/2026-11-30-an-unstable-connection-at-the-top.md, 1).
export const QUIET_BACK_MS = 2000;

/// A silence as the popup at the top says it: whole seconds, then minutes
/// and their seconds, then hours and their minutes.
function quietFor(ms) {
  const s = Math.floor(ms / 1000);
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return s % 60 ? `${m} min ${s % 60} s` : `${m} min`;
  const h = Math.floor(m / 60);
  return m % 60 ? `${h} h ${m % 60} min` : `${h} h`;
}

/// What the popup at the top of the window says
/// (docs/design/2026-11-30-an-unstable-connection-at-the-top.md, 1), as `{
/// tone, title, line }`, or null for nothing to say: while the connection
/// is quiet (`quiet`, linkWatch's), Connection is unstable, with how long
/// nothing has been heard (`silentMs`, a count it shows only from a whole
/// second) or, while the browser says it is offline (`offline`), that this
/// computer is; heard again within QUIET_BACK_MS (`back`), Connection is
/// back, in the bar's own words for it.
export function quietToastWords(state) {
  const { quiet, back, silentMs, offline } = state && typeof state === 'object' ? state : {};
  if (quiet === true) {
    const counted = typeof silentMs === 'number' && Number.isFinite(silentMs) && silentMs >= 1000;
    const line = offline === true ? 'This computer is offline'
      : counted ? `No answer from the remote desktop for ${quietFor(silentMs)}` : 'No answer from the remote desktop';
    return { tone: 'warn', title: 'Connection is unstable', line };
  }
  if (back === true) return { tone: 'ok', title: 'Connection is back', line: ANSWERING_LINE };
  return null;
}

/// Where the popup at the top of the window stands, as a fixed element's
/// offsets `{ left, top }` and the width it may take, `room`
/// (docs/design/2026-11-30-an-unstable-connection-at-the-top.md, 3): centred
/// across what shows, `margin` from its top; below anything lying along the
/// top that it would meet, the session bar or a tucked bar's tab, `margin`
/// under it; and beside a standing column it would meet, centred in the room
/// the column leaves. `view` is visualView's ({ width, height, shift }),
/// `bar` and `tab` rectangles in a fixed element's offsets ({ x, y, width,
/// height }) or null, `width` and `height` the popup's own.
export function quietToastPlace({ view, bar, tab, width, height, margin = 8 }) {
  const shift = view && view.shift ? view.shift : { x: 0, y: 0 };
  let x0 = shift.x + margin;
  let x1 = shift.x + view.width - margin;
  const w0 = Number.isFinite(width) && width > 0 ? width : 0;
  const h = Number.isFinite(height) && height > 0 ? height : 0;
  let w = Math.min(w0, x1 - x0);
  let left = Math.max(x0, Math.min(x1 - w, shift.x + view.width / 2 - w / 2));
  let top = shift.y + margin;
  const rects = [bar, tab].filter((r) => r && [r.x, r.y, r.width, r.height].every(Number.isFinite));
  const meets = (r) => r.x < left + w && r.x + r.width > left && r.y < top + h && r.y + r.height > top;
  // Twice, so that moving clear of one is checked against the other.
  for (let pass = 0; pass < 2; pass++) {
    for (const r of rects) {
      if (!meets(r)) continue;
      if (r.height > r.width) {
        // A standing column: the room beside it, on its far side from it.
        if (r.x + r.width / 2 < shift.x + view.width / 2) x0 = Math.max(x0, r.x + r.width + margin);
        else x1 = Math.min(x1, r.x - margin);
        w = Math.min(w0, Math.max(0, x1 - x0));
        left = x0 + (x1 - x0 - w) / 2;
      } else {
        top = r.y + r.height + margin;
      }
    }
  }
  return { left, top, room: Math.max(0, x1 - x0) };
}
/// The readings that must each see a new request the server sent unprompted
/// this login before the watch counts a silence at all: a server that asked
/// only while connecting (2.2.14 leaves the session's measuring to the
/// server) never arms it, nor one that asks only as it paints, as a Windows
/// server does, so their still desktops are never taken for a dead
/// connection.
export const LINK_ASKED_TICKS = 3;
/// How near its last byte the server's last request must be: one that had
/// stopped asking well before it went quiet was not keeping a cadence.
export const LINK_ASKING_MS = 2000;
/// What the end says, in Logs and in the next session's note to the proxy.
/// `ms` is how long the silence was: the page's own wait, or a heartbeat's
/// where that is longer.
export function linkSilentLine(ms = LINK_SILENT_MS) {
  return `the connection went silent: nothing heard from the server for ${Math.round(ms / 1000)} s`;
}
export const LINK_SILENT_LINE = linkSilentLine();

/// How long a connection the page wakes to has to answer: from a wake, a
/// connection that hears nothing, no byte and no answer to the ping the page
/// sends at once, for this long is lost (docs/design/2026-12-20-a-wake-check.md).
/// A healthy one answers far sooner: gnome-remote-desktop asks for a round
/// trip every 70 to 700 ms, a Windows server sends a heartbeat every 1 to 2
/// s, and the proxy answers a ping within a round trip. One that lived through
/// a sleep is in TCP retransmission backoff on the server's side, its
/// downlink back only at the server's next retransmission, up to two minutes
/// on, and a new connection has none.
export const WAKE_WAIT_MS = 3000;
/// How late a shown page's reading has to come, by the monotonic clock or the
/// wall clock, for the page or the computer to have been suspended: macOS
/// stops the monotonic clock (`performance.now()`) while it sleeps, so a
/// sleep with the page on screen shows on the wall clock alone.
export const WAKE_GAP_MS = 5000;
/// What the end says when the wake check took the connection for lost.
export const WAKE_LOST_LINE = `the connection did not answer when the page woke: nothing heard for ${WAKE_WAIT_MS / 1000} s`;

/// The silence watch over one reading of the page's tick: `reading` is `{
/// at, bytesIn, requests, unprompted, watching }`, `at` the tick's time in
/// ms, `bytesIn` the session's inbound byte total (a bigint, as the wasm
/// counts it, or a number), `requests` the round-trip requests its login
/// has counted, `unprompted` how many of them the server sent on a clock of
/// its own, one straight after another (core's count,
/// round_trip_requests_unprompted()), and `watching` whether a silence
/// counts now (a visible page, a live session the reconnect would mend, no
/// redirect under way). Answers `{ state, lost }`, `state` the next
/// reading's: lost once LINK_SILENT_MS of on-time watched readings in a
/// row have heard nothing, a new request or a new byte, from a server that
/// asked unprompted on LINK_ASKED_TICKS readings this login and whose last
/// request of any kind was within LINK_ASKING_MS of the last thing heard,
/// and `quiet` once LINK_QUIET_MS of them have, until anything is heard.
/// A server that asks only as it paints never asks unprompted, and a
/// silence of its still desktop is none (SC-18 of
/// docs/audit/2026-11-16-server-compatibility.md: a Windows server's is
/// silent for up to a minute), unless it sends heartbeats: `heartbeats` is
/// how many Heartbeat PDUs the login has counted (MS-RDPBCGR 2.2.16.1,
/// heartbeats()), and a server that sent one on LINK_ASKED_TICKS readings
/// keeps a cadence too, whose silence is quiet after `warnMs` and lost
/// after `lostMs`, the heartbeat's own counts (heartbeat_warn_ms(),
/// heartbeat_reconnect_ms()), where those are longer than the page's. And
/// whatever the server, the connection has a cadence of its own: `answers`
/// is how many of the page's pings the proxy has answered
/// (path_round_trips(), docs/design/2026-11-17-a-round-trip-of-our-own.md),
/// and `pinged` whether the page has pinged this connection at all (a ping
/// waiting, path_waiting_ms(), or one answered): from its first ping a
/// connection that hears no answer and no byte is quiet after
/// LINK_QUIET_MS and lost after LINK_SILENT_MS, judged apart from the
/// server's cadences, since the proxy answers while the server behind it
/// is gone. The path's cadence is armed by the ping and not by answers on
/// LINK_ASKED_TICKS readings, as the server's are: the proxy that served
/// the page answers every ping, so there is no burst to tell a cadence
/// from, and a login made while the page was hidden has had its readings
/// a minute apart or none (Chrome's intensive throttling), so that a watch
/// armed by readings never armed for it, and a connection half dead when
/// the lid was opened went unjudged until TCP gave it up (the lid-open
/// black screen of 2026-12-19, docs/design/2026-10-19-reconnect.md, A page
/// in the background). `state.wokeAt` is when anything was last heard, an
/// answer included, which is what ends a quiet. A login's count below the
/// last read is a new login's, watched afresh.
///
/// And a connection the page wakes to has WAKE_WAIT_MS to answer
/// (docs/design/2026-12-20-a-wake-check.md): a wake is a watched reading
/// after one that was not (the page shown again), or one that comes
/// WAKE_GAP_MS or more after the reading before it by `at` or by `wall`, the
/// reading's `Date.now()` (a sleep that stopped the monotonic clock, a page
/// suspended). From a wake, a pinged connection that hears nothing, no byte,
/// answer, request or heartbeat, on the readings after the wake's own, whose
/// counts span the time away, is lost WAKE_WAIT_MS on, said by `wake: true`.
/// While `online` is false (the browser's word, HTML 8.10.1) the wait starts
/// again at each reading; a reading not watched ends it.
export function linkWatch(state, reading) {
  const r = reading && typeof reading === 'object' ? reading : {};
  const bytes = typeof r.bytesIn === 'bigint' || typeof r.bytesIn === 'number' ? Number(r.bytesIn) : NaN;
  if (!Number.isFinite(r.at) || !Number.isFinite(bytes) || !Number.isInteger(r.requests) || !Number.isInteger(r.unprompted)) return { state, lost: false, quiet: false };
  // A server that sends no heartbeat counts none, and a proxy that answers
  // no ping none.
  const heartbeats = Number.isInteger(r.heartbeats) ? r.heartbeats : 0;
  const answers = Number.isInteger(r.answers) ? r.answers : 0;
  // A connection the page has pinged: an answer counted, or a ping waiting.
  const pinged = r.pinged === true || answers > 0;
  const wall = Number.isFinite(r.wall) ? r.wall : null;
  const watched = r.watching === true;
  if (!state || r.requests < state.requests || heartbeats < state.heartbeats) {
    return { state: { at: r.at, bytesIn: bytes, requests: r.requests, unprompted: r.unprompted, heartbeats, answers,
      asked: 0, beats: 0, askedAt: null, heardAt: r.at, wokeAt: r.at, silent: 0, pathSilent: 0,
      watched, wall, wakeAt: null }, lost: false, quiet: false };
  }
  const asked = r.requests > state.requests;
  const beat = heartbeats > state.heartbeats;
  const more = bytes > state.bytesIn;
  // What the server sent, and what the connection carried at all: the
  // proxy answers a ping while the server behind it is gone, so its answer
  // is the path's word and none of the server's.
  const heard = asked || beat || more;
  const answered = answers > state.answers;
  const pathHeard = answered || more;
  // A new connection's answers count from 0: its silence is counted afresh.
  const reconnected = answers < state.answers;
  const counts = r.watching === true && r.at - state.at <= LINK_LATE_MS;
  // A wake: the page shown again, or a shown page's reading late enough by
  // either clock that the page or the computer was suspended.
  const gap = Math.max(r.at - state.at, wall !== null && Number.isFinite(state.wall) ? wall - state.wall : 0);
  const woke = watched && (state.watched !== true || gap >= WAKE_GAP_MS);
  // The wait from it: the wake's own reading counts the time away and so
  // hears nothing; anything heard after it ends the wait, offline restarts
  // it, and a reading not watched ends it.
  let wakeAt = Number.isFinite(state.wakeAt) ? state.wakeAt : null;
  if (!watched) wakeAt = null;
  else if (woke) wakeAt = r.at;
  else if (wakeAt !== null && (heard || answered)) wakeAt = null;
  if (wakeAt !== null && r.online === false) wakeAt = r.at;
  const next = {
    at: r.at, bytesIn: bytes, requests: r.requests, unprompted: r.unprompted, heartbeats, answers,
    asked: state.asked + (r.unprompted > state.unprompted ? 1 : 0),
    beats: state.beats + (beat ? 1 : 0),
    askedAt: asked ? r.at : state.askedAt,
    heardAt: heard ? r.at : state.heardAt,
    wokeAt: heard || answered ? r.at : state.wokeAt,
    silent: heard || !counts ? 0 : state.silent + 1,
    // The path's silence is counted from the first ping, not before it.
    pathSilent: pathHeard || reconnected || !counts || !pinged ? 0 : state.pathSilent + 1,
    watched,
    wall,
    wakeAt,
  };
  // A server that has sent heartbeats sends one whenever it sends nothing
  // else (MS-RDPBCGR 1.3.10), so its silence counts whenever the last one
  // was, and for as long as it says itself (2.2.16.1), never less than the
  // page's own waits.
  const beating = next.beats >= LINK_ASKED_TICKS;
  const kept = beating || (next.asked >= LINK_ASKED_TICKS && next.heardAt - next.askedAt <= LINK_ASKING_MS);
  const wait = (own, servers) => (beating && Number.isFinite(servers) ? Math.max(own, servers) : own);
  const silentMs = next.silent * LINK_TICK_MS;
  // The path's own cadence is the page's: a ping every reading while none
  // waits, and the proxy's answer within a round trip, so from the first
  // ping no answer and no byte is a connection that carries nothing.
  const pathMs = pinged ? next.pathSilent * LINK_TICK_MS : 0;
  // From a wake the ping sent at it is the probe.
  const wake = wakeAt !== null && pinged && r.at - wakeAt >= WAKE_WAIT_MS;
  return {
    state: next,
    lost: wake || (kept && silentMs >= wait(LINK_SILENT_MS, r.lostMs)) || pathMs >= LINK_SILENT_MS,
    quiet: (kept && silentMs >= wait(LINK_QUIET_MS, r.warnMs)) || pathMs >= LINK_QUIET_MS,
    wake,
  };
}

/// The bar's line while a reconnect waits, for `plan` (reconnectPlan's)
/// and the lost connection's `code`: reconnectLines' two, as sentences.
export function reconnectLine(plan, code) {
  return reconnectLines(plan, code).join('. ');
}

/// What a reconnect's wait says, as two phrases, what happened and what
/// happens next: the loading view's two lines
/// (docs/design/2026-11-11-remo-flying-while-connecting.md).
///
/// A wait between unseen tries (reconnectPlan's `unseen`, the page still
/// hidden) names no attempt: the count did not move.
export function reconnectLines(plan, code) {
  const what = Number.isInteger(code) ? `Connection lost (code ${code})` : 'Connection lost';
  const when = plan.delayMs > 0 ? `in ${Math.round(plan.delayMs / 1000)} s` : 'now';
  if (plan.unseen === true && plan.delayMs > 0) return [what, `Reconnecting in the background, next try ${when}`];
  return [what, `Reconnecting ${when}, attempt ${plan.attempt} of ${plan.of}`];
}

/// Whether a reconnect's attempt that rejoined (carried the lost session's
/// routing token) and failed with `text` drops the token, the next attempt
/// connecting afresh at once (docs/design/2026-10-21-rejoin-after-a-drop.md,
/// D5): a failure after the socket opened, since grd closes a connection
/// whose token it no longer knows, which the proxy reports as 1011 `server
/// side failed`, and refuses a sign-in it cannot take. A rejoin lost on the
/// way keeps it, as D5 says: a socket that never opened (the proxy or the
/// network not back), the browser's leg cut again after open, 1006 or 1001,
/// which says nothing of grd, and the proxy's `target unavailable`, its dial
/// to the server failed, so grd never saw the token (R1-49); dropping the
/// token there sent the person through the greeter after a second drop
/// (audit 2026-10-22).
export function rejoinDropped(text, status) {
  // The proxy could not reach the server: grd never saw the token.
  if (targetUnavailable(text, status)) return false;
  const kind = endKind(status);
  if (kind !== null) return !(kind === 'lost' && status.code !== 1011);
  const t = typeof text === 'string' ? text : '';
  const code = closeCodeIn(t);
  if (code === 1006 || code === 1001) return false;
  return !(neverOpened(t) || t.includes('waiting for the proxy to open the connection'));
}

/// What the session bar says about audio, from three facts: whether the
/// session asked for audio at Connect (`asked`), whether you silenced it
/// here (`muted`), and whether the server agreed a format with this login
/// (`agreed`, the wasm's `onStatus('audio', 'agreed')`). A session that
/// named no audio channel, one whose server has set up no sound, and one
/// whose playback you silenced are different facts, and the bar must not
/// report one as another: sound is what the server agreed, not what Connect
/// asked for (RD-14 in docs/audit/2026-11-06-release-review/). Mute is
/// local -- the server sends either way.
export function audioMarkerText(asked, muted, agreed) {
  if (!asked) return 'Audio off';
  if (!agreed) return 'Audio not set up';
  return muted ? 'Audio muted' : 'Audio on';
}

/// The audio marker's icon (docs/design/2026-10-22-bar-tidy.md, 8), from
/// the facts `audioMarkerText` reads: `on` draws the waves, `muted` crosses
/// them out (silenced here), `off` strikes the whole icon through (no
/// channel at login), the slash meaning on both icons: not set up at
/// connect; `waiting`, the speaker alone, no waves and no slash, in the
/// theme's muted colour, while the server has agreed no format (RD-14).
export function audioMarkerIcon(asked, muted, agreed) {
  if (!asked) return 'off';
  if (!agreed) return 'waiting';
  return muted ? 'muted' : 'on';
}

/// The audio marker's explanation (docs/design/2026-10-22-one-grammar-markers.md,
/// 3): the state now, what a click does, and only then what cannot change
/// here, since audio is a channel named at sign-in. Play remote audio is in
/// the connection's settings, which the clipboard button's words name for
/// Share clipboard the same way (`CLIPBOARD_MARKER_TITLE`; R1-06 in
/// docs/audit/2026-11-06-release-review/: it said Options). A session that
/// did not ask has no speaker on the bar since 2026-11-07, so its words are
/// those of a hidden marker, and the session window's Sound says it
/// (`sessionSoundLine`).
export function audioMarkerTitle(asked, muted, agreed) {
  if (!asked) return 'No audio on this connection. Turn on Play remote audio in its settings and reconnect.';
  if (!agreed) return 'The remote desktop has not set up sound for this session. Click for the volume and mute.';
  return muted
    ? 'Sound from the remote desktop is muted here. Click for the volume and mute.'
    : 'Sound from the remote desktop plays here. Click for the volume and mute.';
}

/// The session window's Sound topic on this session's sound, from the facts
/// `audioMarkerText` reads: a title and a subtitle. A session that did not
/// ask has no speaker on the bar (CLAUDE.md, the session bar, decided
/// 2026-11-07), so this is where it is said why there is no sound, which
/// only a new sign-in changes, since the audio channels are named in the
/// login, and where to turn it on for the next: a switch here read as one
/// acting on this session (the maintainer's ask of 2026-11-08); otherwise
/// the state, and that the speaker sets the volume.
export function sessionSoundLine(asked, muted, agreed, quiet = false) {
  if (!asked) return { title: 'Sound is off for this session', subtitle: 'Turn on Play remote audio, in Settings under Sound, before you connect' };
  if (!agreed) return { title: 'The remote desktop has not set up sound', subtitle: "Its volume will be the speaker's on the session bar" };
  // Nothing comes through: a tab muted there, or nothing playing
  // (docs/design/2026-11-10-sound-and-pointer-numbers.md, 6).
  if (quiet && !muted) return { title: 'Nothing is playing on the remote desktop', subtitle: 'Its sound plays here as soon as it starts' };
  return {
    title: muted ? 'Sound from the remote desktop is muted here' : 'Sound from the remote desktop plays here',
    subtitle: "Its volume is the speaker's on the session bar",
  };
}

/// What the bar's volume slider and its percentage show: 0 while muted, the
/// volume otherwise (the maintainer's ask of 2026-11-01). The level itself is
/// kept while muted -- it is what the connection stores and what unmuting
/// restores -- so this is only the *displayed* value.
export function volumeShown(muted, volume) {
  return muted ? 0 : volume;
}

/// The volume 0..100 under a pointer at `clientX`, over a slider whose track
/// box starts at `left` and is `width` wide, with the thumb inset `inset` from
/// each end (its radius), so the value under the finger is exactly where the
/// thumb is drawn -- grabbing the handle does not move it and it follows the
/// finger 1:1, as a dashboard's custom slider does. Clamped
/// to the ends; a zero or unreadable width answers 0 rather than a guess.
export function sliderValueFromX(clientX, left, width, inset) {
  const num = (n) => typeof n === 'number' && Number.isFinite(n);
  if (!num(clientX) || !num(left) || !num(width) || width <= 0 || !num(inset)) return 0;
  const travel = Math.max(1, width - inset * 2);
  return Math.max(0, Math.min(100, ((clientX - left - inset) / travel) * 100));
}

/// Where to draw the slider for `value` (0..100) over a `width`-wide track with
/// the thumb `inset` from each end: `centre`, the thumb centre in pixels from
/// the left, and `scaleX`, the fill's scale (its right edge meets the thumb
/// centre). Pure, so the one draw path is tested without a DOM.
export function sliderGeometry(value, width, inset) {
  const num = (n) => typeof n === 'number' && Number.isFinite(n);
  const v = num(value) ? Math.max(0, Math.min(100, value)) : 0;
  const w = num(width) && width > 0 ? width : 0;
  const i = num(inset) ? inset : 0;
  const travel = Math.max(0, w - i * 2);
  const centre = i + (v / 100) * travel;
  return { centre, scaleX: w > 0 ? centre / w : 0 };
}

/// The volume a key moves the slider to from `current` (0..100), or null for a
/// key the slider does not handle, so the keyboard drives it as the native
/// range input did (arrows by one, Page by ten, Home and End to the ends).
export function sliderKeyStep(current, key) {
  const v = Math.max(0, Math.min(100, Math.round(Number(current) || 0)));
  switch (key) {
    case 'ArrowLeft': case 'ArrowDown': return Math.max(0, v - 1);
    case 'ArrowRight': case 'ArrowUp': return Math.min(100, v + 1);
    case 'PageDown': return Math.max(0, v - 10);
    case 'PageUp': return Math.min(100, v + 10);
    case 'Home': return 0;
    case 'End': return 100;
    default: return null;
  }
}

/// Where the settings window lands when its title row is dragged
/// (docs/design/2026-10-26-island.md, The window moves): the offset
/// `wanted`, `{ x, y }` from the place the page lays it out, held so the
/// whole window stays inside the view, `margin` from each side, the bar's.
/// `home` is that laid-out place, `{ left, top, width, height }`, and
/// `view` the browser window's `{ width, height }`, in CSS pixels. Whole
/// pixels, since a window moved by a fraction draws its text soft. An axis
/// with no room for the window and its margins keeps it where the page put
/// it, and anything unreadable answers no offset.
export function windowOffset(wanted, home, view, margin = BAR_MARGIN_PX) {
  const num = (n) => typeof n === 'number' && Number.isFinite(n);
  const w = wanted && typeof wanted === 'object' ? wanted : null;
  const h = home && typeof home === 'object' ? home : null;
  const v = view && typeof view === 'object' ? view : null;
  if (!w || !h || !v || ![h.left, h.top, h.width, h.height, v.width, v.height].every(num)) return { x: 0, y: 0 };
  const axis = (want, start, size, room) => {
    const lo = margin - start;
    const hi = room - margin - size - start;
    if (!num(want) || hi < lo) return 0;
    return Math.round(Math.min(hi, Math.max(lo, want)));
  };
  return { x: axis(w.x, h.left, h.width, v.width), y: axis(w.y, h.top, h.height, v.height) };
}

/// The room a scrollbar takes beside its area's content, in CSS pixels,
/// from an area that always shows one: its box's width `offsetWidth` less
/// its scrollport's `clientWidth`, with no border (CSSOM View 4). 0 where
/// the scrollbar draws over the content (a Mac's, a phone's), and for
/// anything unreadable, so the page never takes a guess out of an inset.
/// The window's pane and the popovers keep that room and take it out of
/// their right inset (docs/design/2026-10-26-island.md, A scroll area).
export function scrollbarRoom(offsetWidth, clientWidth) {
  if (typeof offsetWidth !== 'number' || typeof clientWidth !== 'number') return 0;
  const room = offsetWidth - clientWidth;
  return Number.isFinite(room) && room > 0 ? room : 0;
}

/// Where a lying bar's popover opens: centred under its button, held inside
/// the window's margins (docs/design/2026-10-22-bar-popovers.md, 3). Answers
/// the menu's left edge relative to its button's, for a menu `menuWidth`
/// wide under a button at `buttonLeft` of `buttonWidth`, in a window
/// `viewWidth` wide, keeping `margin` from either side; a menu too wide for
/// the room sits at the left margin. Anything unreadable places it at 0.
export function menuAcross(buttonLeft, buttonWidth, menuWidth, viewWidth, margin = 8) {
  const nums = [buttonLeft, buttonWidth, menuWidth, viewWidth, margin];
  if (!nums.every((n) => typeof n === 'number' && Number.isFinite(n))) return 0;
  let left = buttonLeft + buttonWidth / 2 - menuWidth / 2;
  left = Math.min(left, viewWidth - margin - menuWidth);
  left = Math.max(left, margin);
  return left - buttonLeft;
}

/// Where a touch screen's popover sits so it matches the bar it hangs from
/// (the maintainer's ask of 2026-11-02: the sound menu, settings and the rest
/// the same width as the bar, which the phone's full-window popover was not):
/// as wide as the bar, never under `min` (so the settings never cramp) nor
/// past the window, centred on the bar and then held inside the window's
/// margins. `bar` is the bar's rectangle in a fixed element's coordinates
/// (`inLayout`: its `x` and `width`), `view` the visual viewport (`width` and
/// `shift.x`). Returns `{ left, width }` in CSS pixels for `position: fixed`.
/// Only a row (lying) bar uses it; a column bar opens its popovers sideways,
/// and the window stays the one place this geometry lives. Desktop is untouched.
export function barMenuBox(bar, view, min, margin = 8) {
  const num = (n) => typeof n === 'number' && Number.isFinite(n);
  const m = num(margin) ? margin : 8;
  const vw = num(view && view.width) ? view.width : 0;
  const sx = num(view && view.shift && view.shift.x) ? view.shift.x : 0;
  const maxW = Math.max(0, vw - 2 * m);
  const bw = num(bar && bar.width) ? bar.width : maxW;
  const bx = num(bar && bar.x) ? bar.x : sx + m;
  const mn = num(min) ? min : 0;
  // The bar's width, at least `min` and at most the window, in that order.
  const width = Math.min(maxW, Math.max(Math.min(mn, maxW), Math.min(bw, maxW)));
  let left = bx + (bw - width) / 2; // centred on the bar
  left = Math.max(sx + m, Math.min(left, sx + vw - m - width)); // then inside the window
  return { left, width };
}

/// Whether a visualizer is at rest, so that its whole picture fades out
/// and is then not drawn, the box's own ground showing
/// (docs/design/2026-11-11-about-links-and-a-fuller-visualizer.md, 1): not
/// while sound plays (`playing`, soundVisualState's), and not while a band
/// or a meter is above a hundredth of the height (falling still, or a sound
/// under the quiet line). A smear or a cap fades with the picture: waiting
/// for them kept Glow dark and empty for seconds after a mute.
export function restingFrame(frame, playing) {
  if (playing) return false;
  const f = frame && typeof frame === 'object' ? frame : {};
  return ['bands', 'meters'].every((key) => !Array.isArray(f[key]) || f[key].every((v) => !(v > 0.01)));
}

/// The picture's opacity `current` stepped toward `target` (0 or 1) by
/// `dtMs`, evenly over `inMs` rising and `outMs` falling, held to 0..1, so
/// a fade ends where an easing only nears its end; set at once with no
/// finite step (reduced motion), and left where it was with none to take.
export function fadeToward(current, target, dtMs, { inMs = 250, outMs = 300 } = {}) {
  if (!Number.isFinite(dtMs)) return target;
  const from = Number.isFinite(current) ? current : 0;
  if (!(dtMs > 0)) return from;
  const step = dtMs / (target > from ? inMs : outMs);
  return target > from ? Math.min(target, from + step) : Math.max(target, from - step);
}

/// Whether a segmented choice's long labels overflow it, so that it shows
/// its short ones (docs/design/2026-11-10-sound-page-volume-password-
/// notices.md, 3): `sizes` the measured boxes, each its content's width
/// (`scroll`) and its own (`client`), taken with the long labels shown,
/// with half a pixel for rounding; the page measures the choice itself,
/// whose buttons grow to their words. Nothing measured is no overflow.
export function labelsTight(sizes) {
  if (!Array.isArray(sizes)) return false;
  return sizes.some((b) => b && Number.isFinite(b.scroll) && Number.isFinite(b.client) && b.client > 0 && b.scroll > b.client + 0.5);
}

/// Where a sliding row goes to show its chosen item whole
/// (docs/design/2026-11-10-narrow-windows.md, 1 and 2): `scrollLeft` as
/// it is, the row's shown width, the item's left from the row's shown left
/// edge and its width, and the margin to keep before it. An item wholly
/// shown moves nothing, so a row the person slid stays; one cut at either
/// end comes to the row's start, a margin before it, which is where a row
/// that snaps its items to their start keeps it (a position between two
/// snaps is moved again by the browser, measured: a look slid to show its
/// end was snapped back cut); never before the row's start. Nothing
/// measured moves nothing.
export function carouselLeft(scrollLeft, viewWidth, itemLeft, itemWidth, margin = 8) {
  if (![scrollLeft, viewWidth, itemLeft, itemWidth].every(Number.isFinite) || viewWidth <= 0) return scrollLeft;
  if (itemLeft >= 0 && itemLeft + itemWidth <= viewWidth) return scrollLeft;
  return Math.max(0, scrollLeft + itemLeft - margin);
}

/// Where the Disconnect question opens: in the middle of what shows, over
/// the dimmed desktop, whichever edge the bar is on (the maintainer's ask of
/// 2026-11-03, docs/design/2026-11-03-leaving-a-session.md). `view` is the
/// visual viewport (visualView's `width`, `height` and `shift`), `width` and
/// `height` the box's own. Returns `{ left, top }` for `position: fixed`, in
/// the layout viewport where a fixed element's offsets are read, rounded once
/// at the end so its words stay sharp; on an axis where the box does not fit
/// inside `margin` of each side it sits at the start's margin, as menuAcross
/// holds a menu too wide for the room. Unreadable numbers never throw: no
/// window is no room, an unreadable size or shift none.
export function centredBox(view, width, height, margin = 8) {
  const num = (n) => typeof n === 'number' && Number.isFinite(n);
  const m = num(margin) ? margin : 8;
  const along = (room, shift, size) => {
    const r = num(room) ? room : 0;
    const s = num(size) && size > 0 ? size : 0;
    const start = num(shift) ? shift : 0;
    return Math.round(start + (s > r - 2 * m ? m : (r - s) / 2));
  };
  const shift = (view && view.shift) || {};
  return { left: along(view && view.width, shift.x, width), top: along(view && view.height, shift.y, height) };
}

/// What the session bar says about the clipboard, beside the audio marker
/// (docs/design/2026-09-28-clipboard.md, "What the page shows"), given the
/// session's `channel` (whether its login named cliprdr and got it, as the
/// wasm's report says, `clipboardChannelReport`, and never whether it
/// asked), `direction`, `auto` (Chrome's automatic mode) and `controls`:
/// `No clipboard`, or `Clipboard` and an arrow for the direction, and
/// nothing more (docs/design/2026-10-22-one-look-bar.md, 4): auto mode is
/// how Chrome syncs, not a state, and kept control characters are said by
/// the marker's colour and its explanation for the whole session.
export function clipboardMarkerText({ channel, direction, resume, started } = {}) {
  if (channel !== true) return 'No clipboard';
  // The channel, and no clipboard behind it yet: as `Audio not set up`
  // (docs/design/2026-11-16-what-a-server-has-started.md, 3).
  if (started === false) return 'Clipboard not started';
  const way = direction === CLIPBOARD_PAUSED ? resume : direction;
  if (way === CLIPBOARD_TO_REMOTE) return 'Clipboard →';
  if (way === CLIPBOARD_TO_LOCAL) return 'Clipboard ←';
  return 'Clipboard ⇄';
}

/// Whether the bar's clipboard button is on the bar, by Show the clipboard
/// button (`show`, barClipboard; docs/design/2026-10-29-clipboard-button.md):
/// `always`; else while it has something to say, the remote's files on their
/// way here or held here, this computer's on their way there, or control
/// characters kept with text coming here; with `copies`, also while a copy
/// on the remote desktop has not been seen (`unseen`); and while its box is
/// open, so it never leaves from under its own box.
export function clipboardButtonShown({ show, files, sending, kept, unseen, open } = {}) {
  return Boolean(show === 'always' || files || sending || kept || (show === 'copies' && unseen) || open);
}

/// The clipboard marker's icon (docs/design/2026-10-22-bar-tidy.md, 7),
/// from the facts `clipboardMarkerText` reads: `arrows` is `both`, `out`
/// (to the remote), `in` (to this computer) or `none` (struck through, no
/// channel), `warn` whether the icon takes the warning colour, for the
/// one mode that hands control characters on while text comes here, and
/// `live` whether it is filled, the clipboard flowing now. Auto has no
/// picture: nothing on the bar changes it, and the name says it. Paused
/// (docs/design/2026-10-22-clipboard-paused.md, 4): outlined, the arrows
/// of the direction it will resume, never the warning.
export function clipboardMarkerIcon({ channel, direction, controls, resume, started } = {}) {
  if (channel !== true) return { arrows: 'none', warn: false, live: false };
  const paused = direction === CLIPBOARD_PAUSED;
  const way = paused ? resume : direction;
  let arrows = 'both';
  if (way === CLIPBOARD_TO_REMOTE) arrows = 'out';
  else if (way === CLIPBOARD_TO_LOCAL) arrows = 'in';
  // Not started by the server (`started` false, from the login's channel
  // report until the wasm's `started`): the arrows it will have, nothing
  // flowing and nothing coming here to keep, as the speaker waits before a
  // format is agreed (docs/design/2026-11-16-what-a-server-has-started.md, 3).
  const flows = !paused && started !== false;
  return { arrows, warn: flows && controls === CONTROLS_KEEP && clipboardToLocal(direction), live: flows };
}

/// The marker's explanation for a connection that did not ask for the
/// clipboard: the switch is a reconnect, as audio's is. Also the Direction
/// choices' title while they are disabled for that reason.
export const CLIPBOARD_MARKER_TITLE = 'No clipboard on this connection. Turn on Share clipboard in its settings and reconnect.';

/// The marker's title, and the session window's Direction's, for a
/// session that asked for the clipboard and whose login got no channel:
/// the server gave `cliprdr` no id (MS-RDPBCGR 2.2.1.4.4), or one core's
/// login takes as none, another channel's or the fast-path marker's. A
/// reconnect is not what it needs, so this is no `CLIPBOARD_MARKER_TITLE`.
export const CLIPBOARD_REFUSED_TITLE = 'The server offers no clipboard for this session.';

/// The marker's title, and the Direction's, while a login that asked for
/// the clipboard has not reported whether it got the channel: between a
/// redirect and its login's report, grd's whole system-to-user handover.
/// The last login's channel is not this one's, and a reconnect is not what
/// it needs either.
export const CLIPBOARD_PENDING_TITLE = 'Waiting for sign-in to finish.';

/// The marker's title for a login that got the channel and whose server
/// has not started its clipboard: no Monitor Ready yet (MS-RDPECLIP
/// 2.2.2.2), which at xrdp's own sign-in window is for as long as it shows
/// (SC-10 of docs/audit/2026-11-16-server-compatibility.md). It names
/// whose clipboard is missing, as the line for a paste refused meanwhile
/// does (`clipboardEventText`'s `not-ready`).
export const CLIPBOARD_WAITING_TITLE = 'The remote desktop has not started its clipboard yet. Nothing is shared until it does.';

/// Whether an `onClipboard` event is the wasm's `{ kind: 'started' }`: the
/// server's clipboard has started, its first Monitor Ready of this login
/// (core's `ClipboardEvent::Started`), after the login's channel report.
export function clipboardStarted(event) {
  return Boolean(event) && typeof event === 'object' && event.kind === 'started';
}

/// The clipboard's state in one line, for the clipboard box's Clipboard
/// heading and the marker's explanation
/// (docs/design/2026-10-22-one-grammar-markers.md, 3 and 4), from the
/// session's `state`: `asked` (whether its login asked for the channel),
/// `channel` (whether it got it, `undefined` until the login's report),
/// `direction` and `controls`. Shared: the direction, then `control
/// characters kept` under `keep` with text coming here (auto mode is not
/// named: docs/design/2026-10-22-one-look-bar.md, 4). Not asked: `Not on this connection`; asked and
/// reported none: `Not offered by the server`; asked and not reported, a
/// redirect's login: `Waiting for sign-in`. With the channel and `started`
/// false, the server having sent no Monitor Ready: `Not started by the
/// remote desktop yet`, whatever the direction.
export function clipboardStateLine(state) {
  const s = state && typeof state === 'object' ? state : {};
  if (s.channel === true) {
    // Before paused: turning sharing back on would share nothing yet.
    if (s.started === false) return 'Not started by the remote desktop yet';
    if (s.direction === CLIPBOARD_PAUSED) return 'Off for now';
    let line = 'Shared both ways';
    if (s.direction === CLIPBOARD_TO_REMOTE) line = 'Shared to the remote desktop only';
    else if (s.direction === CLIPBOARD_TO_LOCAL) line = 'Shared from the remote desktop only';
    if (s.controls === CONTROLS_KEEP && clipboardToLocal(s.direction)) line += ', control characters kept';
    return line;
  }
  if (s.asked !== true) return 'Not on this connection';
  if (s.channel === false) return 'Not offered by the server';
  return s.channel === undefined ? 'Waiting for sign-in' : 'Not on this connection';
}

/// The last sentence of the marker's explanation while files copied on the
/// remote desktop wait to be downloaded (`filesWaiting`;
/// docs/design/2026-10-23-files-made-clear.md, 2).
const FILES_WAITING_TITLE = 'Files copied on the remote desktop are waiting here to be saved.';

/// The marker's explanation, and the session menu's Direction's while
/// disabled: the state (`clipboardStateLine`), then what a click does
/// while shared, or what cannot change here: `CLIPBOARD_MARKER_TITLE` for a
/// login that did not ask, `CLIPBOARD_REFUSED_TITLE` for one that asked and
/// was reported none, `CLIPBOARD_PENDING_TITLE` for one that asked and has
/// not reported. With `files: 'waiting'`, `FILES_WAITING_TITLE` after it.
export function clipboardMarkerTitle(state) {
  const s = state && typeof state === 'object' ? state : {};
  const title = clipboardMarkerState(s);
  const files = s.files === 'waiting' ? ` ${FILES_WAITING_TITLE}` : '';
  // A copy on the remote desktop not yet seen, where the button shows for
  // every copy (docs/design/2026-10-29-clipboard-button.md).
  const copy = s.copy === 'unseen' && !files ? ' Something new was copied on the remote desktop.' : '';
  return title + files + copy;
}

function clipboardMarkerState(s) {
  if (s.channel === true) {
    if (s.started === false) return CLIPBOARD_WAITING_TITLE;
    // Its box shows what is on the remote clipboard; how it is shared is
    // the session window's (docs/design/2026-10-29-clipboard-button.md).
    if (s.direction === CLIPBOARD_PAUSED) return 'Clipboard sharing is off for this session. Turn it back on in Settings, under Clipboard.';
    const line = clipboardStateLine(s);
    return 'Clipboard ' + line.charAt(0).toLowerCase() + line.slice(1)
      + '. Click to see what is on the remote clipboard. Change how it is shared in Settings, under Clipboard.';
  }
  if (s.asked !== true) return CLIPBOARD_MARKER_TITLE;
  if (s.channel === false) return CLIPBOARD_REFUSED_TITLE;
  return s.channel === undefined ? CLIPBOARD_PENDING_TITLE : CLIPBOARD_MARKER_TITLE;
}

/// What an `onClipboard` event says of the login's clipboard channel: for
/// the wasm's `{ kind: 'channel', open }`, which it sends after every login
/// that asked for the clipboard, the first and each redirected one, before
/// any other clipboard event of that login, whether the login got it (only
/// `open: true` is a yes); `undefined` for every other event, which says
/// nothing of the channel.
export function clipboardChannelReport(event) {
  if (!event || typeof event !== 'object' || event.kind !== 'channel') return undefined;
  return event.open === true;
}

/// A byte count in the unit it needs, binary throughout. Statistics, Monitor
/// and the clipboard box all print byte counts, and two spellings of the same
/// quantity on one screen is worse than either -- so this is the only place
/// that turns a number of bytes into text. Anything that is not a count the
/// page could measure reads as an em dash rather than NaN.
export function formatBytes(bytes) {
  // A number or a bigint and nothing else: `queued_bytes` gives the first
  // and `bytes_in` the second, while `Number(null)` is 0, which would print
  // a count the page never measured as "0 B".
  if (typeof bytes !== 'number' && typeof bytes !== 'bigint') return '—';
  const n = Number(bytes);
  if (!Number.isFinite(n) || n < 0) return '—';
  if (n < 1024) return Math.floor(n) + ' B';
  const units = ['KiB', 'MiB', 'GiB', 'TiB'];
  let value = n / 1024;
  let unit = 0;
  // Compared as printed, so 1048575 reads 1.0 MiB rather than 1024.0 KiB.
  while (Number(value.toFixed(1)) >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return value.toFixed(1) + ' ' + units[unit];
}

// ── Audio ──────────────────────────────────────────────────────────────────
/// The planes a Web Audio buffer takes (one Float32Array a channel, samples
/// in [-1, 1)) from the interleaved PCM the wasm hands `onAudio`: rdpsnd's
/// WAVE_FORMAT_PCM, 16-bit signed little-endian or 8-bit unsigned. Read
/// through a DataView, since the bytes need not sit at an even offset (an
/// Int16Array over an odd one throws). A trailing partial frame is dropped;
/// no whole frame, no channel or another depth is null, nothing to play.
export function pcmToPlanar(channels, bitsPerSample, bytes) {
  if (!(channels > 0) || (bitsPerSample !== 8 && bitsPerSample !== 16)) return null;
  const width = bitsPerSample >> 3;
  const frames = Math.floor(bytes.byteLength / (channels * width));
  if (frames === 0) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const planes = [];
  for (let ch = 0; ch < channels; ch++) {
    const out = new Float32Array(frames);
    for (let i = 0; i < frames; i++) {
      const at = (i * channels + ch) * width;
      out[i] = width === 2 ? view.getInt16(at, true) / 32768 : (view.getUint8(at) - 128) / 128;
    }
    planes.push(out);
  }
  return planes;
}

/// The session's Opus sound (docs/design/2026-11-01-sound-settings.md, B):
/// one WebCodecs AudioDecoder, made at the first block and configured from
/// its rate and channels, fed each block as one key chunk (an rdpsnd Wave2
/// block is one Opus packet, FreeRDP's framing), what it decodes handed to
/// `play` (an AudioData, which `play` closes). A decoder that fails, or
/// cannot be made or configured, gives up on sound for the session, once,
/// through `gaveUp(error)`, and nothing is decoded after it: grd cannot be
/// asked for PCM mid-stream. An empty block is no packet, and is skipped:
/// core hands one up for a 12-byte Wave2, and AudioDecoder fails it with
/// EncodingError (Chrome 158, Firefox 159), which cost the session its
/// sound (R1-07 in docs/audit/2026-11-06-release-review/). `close()` is
/// the session's end; the next block starts afresh, and what the closed
/// decoder still hands back is not the new one's. Everything the browser
/// provides is injected, so this is tested without one, as surfaceDecoders
/// is: `createDecoder(init)` is `new AudioDecoder(init)`,
/// `encodedChunk(init)` is `new EncodedAudioChunk(init)`.
export function opusPlayer({ createDecoder, encodedChunk, play, gaveUp }) {
  let decoder = null;
  let timestamp = 0;
  let given = false;
  function giveUp(e) {
    given = true;
    if (decoder) { try { decoder.close(); } catch (_) { /* closed already */ } decoder = null; }
    gaveUp(e);
  }
  function open(sampleRate, channels) {
    const made = createDecoder({
      output: (data) => {
        if (made === decoder) play(data);
        else data.close();
      },
      error: (e) => { if (made === decoder) giveUp(e); },
    });
    decoder = made;
    decoder.configure({ codec: 'opus', sampleRate, numberOfChannels: channels });
  }
  return {
    /// One block of sound at `sampleRate` with `channels`, its packet `bytes`.
    feed(sampleRate, channels, bytes) {
      if (given || !(bytes && bytes.byteLength > 0)) return;
      if (!decoder) {
        try { open(sampleRate, channels); } catch (e) { giveUp(e); return; }
      }
      try {
        decoder.decode(encodedChunk({ type: 'key', timestamp, data: bytes }));
        // A nominal 20 ms a packet: playback keeps its own clock, so the
        // stamp only has to rise.
        timestamp += 20000;
      } catch (_) {
        /* a decode on a decoder that has since failed is dropped */
      }
    },
    close() {
      if (decoder) { try { decoder.close(); } catch (_) { /* closed already */ } }
      decoder = null;
      timestamp = 0;
      given = false;
    },
  };
}

/// The lead a stream of sound starts with, and starts again with once its
/// queue has run dry: how far ahead of the AudioContext's clock the next
/// block is scheduled.
export const AUDIO_LOOKAHEAD_MS = 150;
/// Under this lead the queue has run dry. A block scheduled nearer the
/// clock could start late, since the browser renders ahead of it a device
/// buffer at a time (21 ms at 48 kHz under Chrome 158's 'playback' hint,
/// 11 ms in Firefox 159, measured headless 2026-11-06), and a late start
/// plays over the block after it.
export const AUDIO_DRY_MS = 50;
/// A lead past this is shed: a burst after a stall, which TCP delivers at
/// once, or a server's clock running ahead of this one's, would otherwise
/// keep the sound that late for good. Above the lookahead by the jitter a
/// queue rides out.
export const AUDIO_SHED_MS = 300;

// Keep sound whole on a shaky connection
// (docs/design/2026-12-03-sound-whole-on-a-shaky-connection.md): the lead
// becomes a target, as late as sound has come over the last 20 s, late
// sound is kept, and a lead over the target is caught up where nobody
// hears it. Measured on testhost's deployment that day: through Cloudflare's
// tunnel a moving picture made the one stream arrive in clumps, blocks up
// to 380 ms late among blocks on time, and the fixed lead turned each clump
// into a gap and then threw away the late blocks that ended it.

/// The most the target rises to: what is queued is never over it and
/// AUDIO_SHED_MS less the lookahead more, 1150 ms.
export const AUDIO_TARGET_MAX_MS = 1000;
/// How far back the target looks at how late blocks came.
export const AUDIO_LATE_WINDOW_MS = 20000;
/// What the target keeps over the latest block of the window: the dry
/// margin's AUDIO_DRY_MS and this more, or the block's own length where
/// that is longer. How late a block came is read once a block, so a stall
/// can be up to a block longer than what was read: Windows sends its sound
/// in blocks of 186 ms (measured on the lab's Windows 11, 2026-12-03),
/// where a margin of 20 ms left a second gap in a quarter of the ways three
/// stalls of 400 ms can fall among them.
export const AUDIO_TARGET_MARGIN_MS = 20;
/// How fast a target the window no longer holds up falls, in ms a second.
export const AUDIO_TARGET_FALL_MS = 10;
/// A silence between two blocks longer than this starts the stream over:
/// the remote desktop playing nothing (a Windows server sends no sound
/// while none plays), not a block that came late. No gap is counted for it.
export const AUDIO_PAUSE_MS = 2000;
/// A lead over the target by more than this is caught up, down to the
/// target.
export const AUDIO_CATCH_UP_MS = 30;
/// How long the lead may stay over the target with no quiet block to drop
/// before blocks play faster.
export const AUDIO_QUIET_WAIT_MS = 3000;
/// How much faster a block plays while the lead is caught up: 2 %, a third
/// of a semitone, 0.4 ms of a 20 ms block.
export const AUDIO_FASTER = 1.02;
/// The fade-in of the first block after a gap or a cut, so it does not
/// click.
export const AUDIO_FADE_MS = 5;
/// The fade-out at the end of each block played kept whole, which the block
/// after it cancels when it follows straight on, so that the sound before
/// a gap ends softly and not with a click and a hard stop (the maintainer's
/// ask of 2026-12-11, after a paste's picture made the sound cut out hard:
/// docs/design/2026-12-11-a-paste-that-cuts-the-sound.md). A block follows
/// the queue only with AUDIO_DRY_MS of it left, so the fade it cancels
/// begins at least AUDIO_DRY_MS less this ahead of the clock: past the
/// device buffer the browser renders ahead (21 ms under Chrome 158's
/// 'playback' hint), so none of it is ever heard.
export const AUDIO_FADE_OUT_MS = 10;

/// A session's sound before its first block: nothing queued, not
/// shedding, nothing heard, the target at the lookahead.
export function soundPlanFresh() {
  return { nextAt: 0, shedding: false, overSince: null, cut: false, streamAt: null, heardAt: null, late: [], fromPause: true,
    held: AUDIO_LOOKAHEAD_MS / 1000, heldAt: null };
}

/// The lead the queue aims for at `now`, in seconds: the lookahead with
/// the setting off; on, as late as blocks came over the last
/// AUDIO_LATE_WINDOW_MS and AUDIO_DRY_MS and AUDIO_TARGET_MARGIN_MS (or a
/// block) more,
/// as the last block left it (`held`), falling AUDIO_TARGET_FALL_MS a
/// second since, never under the lookahead nor over AUDIO_TARGET_MAX_MS.
export function soundTarget(state, now, whole) {
  const floor = AUDIO_LOOKAHEAD_MS / 1000;
  if (!whole || !state) return floor;
  const since = Number.isFinite(state.heldAt) ? Math.max(0, now - state.heldAt) : 0;
  const target = state.held - since * AUDIO_TARGET_FALL_MS / 1000;
  return Math.min(AUDIO_TARGET_MAX_MS / 1000, Math.max(floor, Number.isFinite(target) ? target : floor));
}

/// How late sound has come over the last AUDIO_LATE_WINDOW_MS, in ms: the
/// latest block's delay over the least late one's, whatever the setting,
/// for Statistics; 0 before two blocks.
export function soundLateMs(state) {
  const late = state && Array.isArray(state.late) ? state.late : [];
  if (!late.length) return 0;
  const lo = Math.min(...late.map((b) => b[1]));
  const hi = Math.max(...late.map((b) => b[2]));
  return Math.max(0, (hi - lo) * 1000);
}

/// What becomes of one decoded block of sound, `block` its `duration` in
/// seconds and whether it is `quiet` (under SOUND_QUIET_PEAK), at the
/// AudioContext's clock `now`, from the session's `state`
/// (soundPlanFresh's, then each answer's) and whether the connection keeps
/// its sound whole (`whole`). Answers `at`, where it starts, or null to
/// drop it; `rate`, its playback rate; `drop`, why it is dropped (`shed`,
/// `quiet`) or null; `dry`, whether the queue had run dry, and `gapMs`, the
/// silence heard for it (null for none, or for a pause past
/// AUDIO_PAUSE_MS); `fade`, whether it fades in; `fadeOut`, whether it
/// carries a fade-out at its end (AUDIO_FADE_OUT_MS), kept whole; `joins`,
/// whether it follows the block played before it straight on, so that
/// block's fade-out does not happen; `lateMs`, how late it came, over the
/// least late of the window, and `leadMs`, what was queued when it came
/// (under 0 for a queue already run out, null for none), for the line a
/// gap writes; and `state`, the next.
///
/// Straight after the queue while anything is in it, so a late block puts
/// in no silence; a lookahead ahead once it has run dry, or kept whole
/// where the target puts this block; a queue past the target and
/// AUDIO_SHED_MS less the lookahead more is shed, each block dropped until
/// it is back at the target, one splice rather than seconds of delay for
/// the rest of the session. Kept whole, the queue is judged as a block on
/// time finds it, filled 2 % slower while under a target late sound
/// raised, and caught up while over it. Nothing is ever scheduled over what is
/// queued (R2-13 in docs/audit/2026-11-06-release-review/: a stall's burst
/// kept the sound that late, and a 2 s lead started a second stream on
/// top). Decoded sound is dropped, never a packet before its decoder, which
/// carries state from one to the next. Off, the target is the lookahead and
/// nothing else of the whole rule applies: the fixed lead exactly, as it
/// was before.
export function soundPlan(state, now, block, whole) {
  const s = { ...soundPlanFresh(), ...(state && typeof state === 'object' ? state : {}) };
  const duration = block && Number.isFinite(block.duration) && block.duration > 0 ? block.duration : 0;
  const lookahead = AUDIO_LOOKAHEAD_MS / 1000;
  // How late this block came: its delay against the stream's own time (the
  // blocks before it, played or not, end to end), over the least late of
  // the window, kept a second at a time. A pause starts the stream over,
  // and so does the first block; until a block comes after its time, one
  // that comes before it is the stream's time, so that what a stall past
  // AUDIO_PAUSE_MS held back, handed over at once, is not taken for blocks
  // that came early and the first of it for one that came late: a stall
  // that long is past what the target could hold, and is shed as before.
  let late = Array.isArray(s.late) ? s.late : [];
  if (s.streamAt === null || !Number.isFinite(s.streamAt) || (s.heardAt !== null && now - s.heardAt > AUDIO_PAUSE_MS / 1000)) {
    Object.assign(s, { streamAt: now, fromPause: true });
    late = [];
  }
  let delay = now - s.streamAt;
  if (s.fromPause && delay < 0) {
    s.streamAt = now;
    delay = 0;
  } else if (delay > 0.001) {
    s.fromPause = false;
  }
  const second = Math.floor(now);
  late = late.filter((b) => b[0] > second - AUDIO_LATE_WINDOW_MS / 1000);
  const last = late.at(-1);
  late = last && last[0] === second
    ? [...late.slice(0, -1), [second, Math.min(last[1], delay), Math.max(last[2], delay)]]
    : [...late, [second, delay, delay]];
  const least = Math.min(...late.map((b) => b[1]));
  const most = Math.max(...late.map((b) => b[2]));
  Object.assign(s, { late, streamAt: s.streamAt + duration, heardAt: now });
  // The target rises at once to what the window holds up, and falls slowly
  // once it holds up less.
  const wanted = most - least + AUDIO_DRY_MS / 1000 + Math.max(AUDIO_TARGET_MARGIN_MS / 1000, duration);
  // Whether sound has come late at all, over the lookahead, whatever the
  // block's length: only then is a queue under the target filled.
  const cameLate = most - least + (AUDIO_DRY_MS + AUDIO_TARGET_MARGIN_MS) / 1000 > lookahead;
  s.held = Math.min(AUDIO_TARGET_MAX_MS / 1000, Math.max(wanted, soundTarget(s, now, true)));
  s.heldAt = now;
  const target = soundTarget(s, now, whole);
  const queued = Number.isFinite(s.nextAt) && s.nextAt > 0;
  const lead = s.nextAt - now;
  const lateMs = (delay - least) * 1000;
  const leadMs = queued ? lead * 1000 : null;
  // A block played: after it the queue ends where it does at its rate. The
  // first after nothing queued, a gap or a cut fades in, with the setting on,
  // and so the block before it fades out; any other follows that block
  // straight on, which keeps it whole. Kept whole, each carries the
  // fade-out the next one cancels if it follows straight on.
  const play = (at, rate, { dry = false, gapMs = null, restart = false } = {}) => ({
    at, rate, drop: null, dry, gapMs, fade: Boolean(whole) && (restart || s.cut),
    fadeOut: Boolean(whole), joins: !restart && !(Boolean(whole) && s.cut), lateMs, leadMs,
    state: { ...s, nextAt: at + duration / rate, shedding: false, cut: false },
  });
  const drop = (why, change) => ({ at: null, rate: 1, drop: why, dry: false, gapMs: null, fade: false, fadeOut: false, joins: false,
    lateMs, leadMs, state: { ...s, ...change, cut: true } });
  if (!queued || !(lead >= AUDIO_DRY_MS / 1000)) {
    // Kept whole, where the target puts this block: as far ahead as it
    // came less late than the latest of the window, so the blocks after it
    // find the queue they need.
    const at = now + (whole ? Math.max(lookahead, target - (delay - least)) : lookahead);
    s.overSince = null;
    if (!queued) return play(at, 1, { restart: true });
    // The silence heard: from the end of what was queued to this block.
    const gap = (at - s.nextAt) * 1000;
    return play(at, 1, { dry: true, gapMs: gap > AUDIO_PAUSE_MS ? null : Math.max(0, gap), restart: true });
  }
  // Kept whole, the queue is judged as a block on time would find it: this
  // block's lead and how late it came itself. A block that came late finds
  // less queued, and those behind it that come at once find more, so the
  // queue as each finds it swings by as much as the sound comes late, and
  // judged by that, a queue right for the clumps would be filled while they
  // come and then shed when they end. Off, it is judged as it was.
  const level = whole ? lead + (delay - least) : lead;
  // But nothing is shed or caught up while what is queued is itself under
  // the target (docs/design/2026-12-03-sound-whole-on-a-shaky-connection.md,
  // 6): sound the server never sent, a hole it does not make up, leaves
  // every block after it as late as the hole was long for the window's 20 s,
  // and a queue of 170 ms after a hole of 1.1 s, taken for 1.27 s, was shed
  // block after block until it ran dry, six blocks in seven, for as long.
  // Behind a stall the clump fills what is queued first, and what is over
  // the target is shed then. Off, the target is the lookahead and the level
  // the lead, so this changes nothing there.
  const over = lead > target;
  if (over && level > (s.shedding ? target : target + (AUDIO_SHED_MS - AUDIO_LOOKAHEAD_MS) / 1000)) return drop('shed', { shedding: true });
  s.shedding = false;
  // Caught up from AUDIO_CATCH_UP_MS over the target until back at it.
  const catching = Boolean(whole) && over && (level > target + AUDIO_CATCH_UP_MS / 1000 || (s.overSince !== null && level > target));
  // Filled whenever under a target late sound raised, a block 2 % slower
  // at a time, the target being the least the queue keeps: a target that
  // rose with no dry queue (a stall the queue rode out, but later than any
  // before) leaves the queue where it was, short for the next one.
  const filling = Boolean(whole) && cameLate && level < target;
  if (filling) {
    s.overSince = null;
    return play(s.nextAt, 1 / AUDIO_FASTER);
  }
  if (!catching) {
    s.overSince = null;
    return play(s.nextAt, 1);
  }
  if (s.overSince === null) s.overSince = now;
  if (block && block.quiet) return drop('quiet', { overSince: now });
  return play(s.nextAt, now - s.overSince >= AUDIO_QUIET_WAIT_MS / 1000 ? AUDIO_FASTER : 1);
}

/// Fades in the start of a block's channels (`planes`, Float32Arrays, in
/// place) over AUDIO_FADE_MS at `sampleRate`: the first block after a gap
/// or a cut, which otherwise starts with a click.
export function fadeIn(planes, sampleRate) {
  const n = Math.max(1, Math.round(sampleRate * AUDIO_FADE_MS / 1000));
  for (const plane of Array.isArray(planes) ? planes : []) {
    if (!ArrayBuffer.isView(plane)) continue;
    const end = Math.min(n, plane.length);
    for (let i = 0; i < end; i++) plane[i] *= i / n;
  }
}

/// Schedules the fade-out of a block that ends at `end` on the
/// AudioContext's clock, on the block's own gain (`param`, its AudioParam):
/// whole until AUDIO_FADE_OUT_MS before its end, then down to silence at
/// it. The block after it cancels it (fadeOutCancelled) when soundPlan says
/// it follows straight on; otherwise it is heard, before a gap or a splice.
/// On a gain of its own, since whether a gap follows is known only when the
/// next block comes, after this one has been handed to the browser.
export function fadeOutAt(param, end) {
  param.setValueAtTime(1, Math.max(0, end - AUDIO_FADE_OUT_MS / 1000));
  param.linearRampToValueAtTime(0, end);
}

/// Cancels the fade-out fadeOutAt scheduled on `param` at the clock's `now`,
/// the block after it following straight on: the gain stays whole. Called
/// only before the fade begins (AUDIO_FADE_OUT_MS's reason), so nothing of
/// it was heard.
export function fadeOutCancelled(param, now) {
  param.cancelScheduledValues(now);
}

/// The page's line in Logs for a gap in the sound (soundPlan's answer
/// `gap` for a block that found the queue dry, and the target after it, in
/// ms), so that each cut can be read afterwards, as the 5 s stream's totals
/// could not tell them apart
/// (docs/design/2026-12-11-a-paste-that-cuts-the-sound.md): the silence,
/// how late the block came and what was still queued, and the target the
/// next blocks find. Counts alone; what is not known is left out.
export function soundGapLine(gap, targetMs) {
  const g = gap && typeof gap === 'object' ? gap : {};
  const ms = (v) => `${Math.round(v)} ms`;
  let line = `sound gap of ${ms(Number.isFinite(g.gapMs) ? g.gapMs : 0)}`;
  const parts = [];
  if (Number.isFinite(g.lateMs)) parts.push(g.lateMs < 1 ? 'the block came on time' : `the block came ${ms(g.lateMs)} late`);
  if (Number.isFinite(g.leadMs)) {
    const queue = g.leadMs >= 1 ? `${ms(g.leadMs)} still queued` : g.leadMs <= -1 ? `the queue empty for ${ms(-g.leadMs)}` : 'the queue empty';
    if (parts.length) parts[0] += ` with ${queue}`; else parts.push(queue);
  }
  if (Number.isFinite(targetMs)) parts.push(`target now ${ms(targetMs)}`);
  if (parts.length) line += ': ' + parts.join(', ');
  return line;
}

// ── The sound drawn ─────────────────────────────────────────────────────────
// docs/design/2026-11-10-sound-and-pointer-numbers.md, 1: the session window's
// Sound draws the remote desktop's sound off an AnalyserNode before the
// volume gain, in musializer's look (github.com/tsoding/musializer, MIT: its
// bands, smoothing, smear, colours and glow, drawn again here on a canvas).
// These are its rules; the page only draws.

/// The visualizer's bands by default, and where they reach: evenly spaced
/// in log frequency from 30 Hz to 16 kHz.
export const SPECTRUM_BANDS = 96;
const SPECTRUM_LOW_HZ = 30;
const SPECTRUM_HIGH_HZ = 16000;

/// `count` bands of an analyser's frequency data `db` (its
/// getFloatFrequencyData, one value a bin over 0 to half `sampleRate`), each
/// the loudest bin whose centre it holds, in dB, a band that holds none (the
/// lowest, narrower than a bin) the bin nearest its middle, so no band stays
/// dark between two lit ones. Silence (-Infinity) for what is not an
/// analyser's data or not a level.
export function spectrumBands(db, sampleRate, count = SPECTRUM_BANDS, { lowHz = SPECTRUM_LOW_HZ, highHz = SPECTRUM_HIGH_HZ } = {}) {
  const n = Number.isInteger(count) && count > 0 ? count : SPECTRUM_BANDS;
  const out = new Array(n).fill(-Infinity);
  const bins = db && typeof db.length === 'number' && typeof db !== 'string' ? db.length : 0;
  if (!bins || !(sampleRate > 0) || !(lowHz > 0) || !(highHz > lowHz)) return out;
  const binHz = sampleRate / 2 / bins;
  const ratio = highHz / lowHz;
  for (let k = 0; k < n; k++) {
    const f0 = lowHz * ratio ** (k / n);
    const f1 = lowHz * ratio ** ((k + 1) / n);
    let lo = Math.ceil(f0 / binHz);
    let hi = Math.floor(f1 / binHz);
    if (lo > hi) lo = hi = Math.round(Math.sqrt(f0 * f1) / binHz);
    let most = -Infinity;
    for (let i = Math.max(0, lo); i <= Math.min(bins - 1, hi); i++) if (db[i] > most) most = db[i];
    out[k] = most;
  }
  return out;
}

/// The floor a band's level is drawn from, and the least the loudest band
/// is scaled against.
const BAND_FLOOR_DB = -100;
// Speech through an 8192-sample transform peaks near -67 dB a bin (measured
// against grd, 2026-11-10), so -40 left it at half height.
const BAND_QUIET_TOP_DB = -70;

/// Each band's height, 0..1: its level above BAND_FLOOR_DB against the
/// loudest band's, as musializer scales each frame by its loudest, but
/// never against less than BAND_QUIET_TOP_DB, so a near-silent hiss stays
/// low rather than filling the box. Silence, and what is not a level, is 0.
export function bandShares(bandsDb, { floorDb = BAND_FLOOR_DB, quietTopDb = BAND_QUIET_TOP_DB } = {}) {
  const bands = Array.isArray(bandsDb) ? bandsDb : [];
  let top = Math.max(quietTopDb, floorDb + 1);
  for (const v of bands) if (Number.isFinite(v) && v > top) top = v;
  return bands.map((v) => (Number.isFinite(v) ? Math.min(1, Math.max(0, (v - floorDb) / (top - floorDb))) : 0));
}

/// `shown` moved toward `target` over `dtMs`: a rise with a time constant
/// of `riseMs`, a fall of `fallMs` (musializer's smoothing is 125 ms both
/// ways, its smear 333). An unreadable time sets the target (reduced motion
/// sets, not eases); the target decides the count, and a band not shown yet
/// starts from silence.
export function easeLevels(shown, target, dtMs, { riseMs = 30, fallMs = 300 } = {}) {
  const t = Array.isArray(target) ? target : [];
  if (!Number.isFinite(dtMs)) return t.slice();
  const s = Array.isArray(shown) ? shown : [];
  return t.map((to, k) => {
    const from = Number.isFinite(s[k]) ? s[k] : 0;
    if (!(dtMs > 0)) return from;
    return from + (to - from) * (1 - Math.exp(-dtMs / (to > from ? riseMs : fallMs)));
  });
}

/// How many bands a box `width` CSS px wide draws: one about every `px`
/// px (6 unless said), at least 24 and at most 128.
export function bandCount(width, px = 6) {
  if (!(width > 0) || !(px > 0)) return 24;
  return Math.min(128, Math.max(24, Math.round(width / px)));
}

/// Band `i` of `n`'s colour, `[r, g, b]`: musializer's, its hue the band's
/// place through `hueSpan` degrees of the colour circle from `hueStart`,
/// saturation 0.75 and full value unless said.
export function bandColour(i, n, { saturation = 0.75, value = 1, hueStart = 0, hueSpan = 360 } = {}) {
  const degrees = hueStart + (n > 0 ? (i / n) * hueSpan : 0);
  const h = ((degrees / 360) % 1 + 1) % 1 * 6;
  const s = saturation;
  const f = h - Math.floor(h);
  const p = 1 - s, q = 1 - s * f, t = 1 - s * (1 - f);
  const rgb = [[1, t, p], [q, 1, p], [p, 1, t], [p, q, 1], [t, p, 1], [1, p, q]][Math.floor(h) % 6];
  return rgb.map((c) => Math.round(c * value * 255));
}

/// Musializer's circle shader at a point `d` from a sprite's middle, as a
/// share of its width: inside the core `radius` the colour one and a half
/// times as bright and opaque, then fading to nothing at the edge, 0.5, by
/// `power`. `alpha` 0..1 and `bright` the colour's factor.
/// `gain`, 1.5 unless said, is how much brighter than the colour the core
/// is.
export function glowAlpha(d, radius, power, gain = 1.5) {
  if (!(d <= radius)) {
    if (!(d < 0.5)) return { alpha: 0, bright: 1 };
    const p = (1 - (d - radius) / (0.5 - radius)) ** power;
    return { alpha: Math.min(1, gain * p), bright: 1 + (gain - 1) * p };
  }
  return { alpha: 1, bright: gain };
}

/// The visualizers to choose (docs/design/2026-11-10-sound-and-pointer-numbers.md,
/// 8 and 9), this browser's, Glow unless another is chosen: each its key,
/// name and the line it says of itself.
export const VISUALS = [
  { key: 'glow', name: 'Glow', sub: 'Glowing stems, after musializer' },
  { key: 'bars', name: 'Bars', sub: 'Bars by pitch, with each channel\'s level' },
  { key: 'mountains', name: 'Mountains', sub: 'The pitches as a smooth, filled curve' },
  { key: 'none', name: 'None', sub: 'No picture, only what the sound is doing' },
];

/// A stored visualizer: one of VISUALS, Glow for anything else (Wave, gone
/// since 2026-11-10, included).
export function normaliseVisual(value) {
  return VISUALS.some((v) => v.key === value) ? value : VISUALS[0].key;
}

/// Every value each visualizer draws with, which its looks set (VIS_PRESETS)
/// and the maintainer's tuning window moves until they are settled: each
/// value's key, words, kind and default, a range's bounds and step, a
/// choice's options. Glow's defaults are musializer's (the rules above).
const CAPS = (hold, fall) => [
  { key: 'caps', label: 'Peak caps', kind: 'switch', value: false },
  { key: 'capHoldMs', label: 'Cap hold (ms)', min: 0, max: 3000, step: 50, value: hold },
  { key: 'capFall', label: 'Cap fall (a second)', min: 0.05, max: 3, step: 0.05, value: fall },
];
const RANGE_DB = (floor, top) => [
  { key: 'floorDb', label: 'Floor (dB)', min: -160, max: -60, step: 1, value: floor },
  { key: 'quietTopDb', label: 'Quietest top (dB)', min: -120, max: -10, step: 1, value: top },
];
const RANGE_HZ = (low) => [
  { key: 'lowHz', label: 'Lowest pitch (Hz)', min: 10, max: 500, step: 5, value: low },
  { key: 'highHz', label: 'Highest pitch (Hz)', min: 2000, max: 24000, step: 500, value: 16000 },
];
export const VIS_TUNING = {
  glow: [
    { key: 'background', label: 'Background', kind: 'colour', value: '#151515' },
    { key: 'colours', label: 'Colours', kind: 'choice', options: ['rainbow', 'theme'], value: 'rainbow' },
    { key: 'heightPx', label: 'Height (px)', min: 100, max: 400, step: 10, value: 270 },
    { key: 'headRoom', label: 'Room over the tallest (px)', min: 0, max: 80, step: 1, value: 18 },
    { key: 'bandPx', label: 'Band spacing (px)', min: 3, max: 20, step: 1, value: 6 },
    { key: 'stemWidth', label: 'Stem width (× band)', min: 0, max: 1.5, step: 0.01, value: 0.33 },
    { key: 'bulbSize', label: 'Ball size (× band)', min: 0, max: 16, step: 0.5, value: 6 },
    { key: 'bulbCore', label: 'Ball core', min: 0, max: 0.45, step: 0.01, value: 0.07 },
    { key: 'bulbPower', label: 'Ball blur (lower is softer)', min: 0.5, max: 12, step: 0.5, value: 5 },
    { key: 'smearWidth', label: 'Smear width (× band)', min: 0, max: 10, step: 0.5, value: 3 },
    { key: 'smearCore', label: 'Smear core', min: 0, max: 0.45, step: 0.01, value: 0.3 },
    { key: 'smearPower', label: 'Smear blur (lower is softer)', min: 0.5, max: 12, step: 0.5, value: 3 },
    { key: 'glowGain', label: 'Glow brightness', min: 0.5, max: 3, step: 0.1, value: 1.5 },
    { key: 'additive', label: 'Glows add up (lighter)', kind: 'switch', value: false },
    { key: 'smoothRate', label: 'Band speed (a second)', min: 1, max: 40, step: 0.5, value: 8 },
    { key: 'smearRate', label: 'Smear speed (a second)', min: 0.2, max: 20, step: 0.1, value: 3 },
    { key: 'saturation', label: 'Saturation', min: 0, max: 1, step: 0.01, value: 0.75 },
    { key: 'value', label: 'Colour brightness', min: 0.2, max: 1, step: 0.01, value: 1 },
    { key: 'hueStart', label: 'First hue (degrees)', min: 0, max: 360, step: 1, value: 0 },
    { key: 'hueSpan', label: 'Hues spanned (degrees)', min: 0, max: 360, step: 1, value: 360 },
    ...CAPS(700, 0.4),
    ...RANGE_DB(-100, -70),
    ...RANGE_HZ(30),
  ],
  bars: [
    { key: 'colours', label: 'Colours', kind: 'choice', options: ['theme', 'rainbow', 'zones', 'mono'], value: 'theme' },
    { key: 'heightPx', label: 'Height (px)', min: 100, max: 400, step: 10, value: 270 },
    { key: 'bandPx', label: 'Band spacing (px)', min: 4, max: 40, step: 1, value: 12 },
    { key: 'gap', label: 'Gap between bars (px)', min: 0, max: 12, step: 0.5, value: 3 },
    { key: 'mirror', label: 'Mirrored about the middle', kind: 'switch', value: true },
    { key: 'segment', label: 'LED segment (px, 0 is solid)', min: 0, max: 16, step: 1, value: 0 },
    { key: 'glow', label: 'Glow (px)', min: 0, max: 30, step: 1, value: 0 },
    { key: 'riseMs', label: 'Rise (ms)', min: 0, max: 300, step: 5, value: 30 },
    { key: 'fallMs', label: 'Fall (ms)', min: 20, max: 1500, step: 10, value: 300 },
    ...CAPS(700, 0.6).map((t) => (t.key === 'caps' ? { ...t, value: true } : t)),
    { key: 'meters', label: "Each channel's level", kind: 'switch', value: true },
    ...RANGE_DB(-100, -60),
    ...RANGE_HZ(40),
  ],
  mountains: [
    { key: 'colours', label: 'Colours', kind: 'choice', options: ['theme', 'rainbow'], value: 'theme' },
    { key: 'heightPx', label: 'Height (px)', min: 100, max: 400, step: 10, value: 270 },
    { key: 'bandPx', label: 'Band spacing (px)', min: 3, max: 20, step: 1, value: 6 },
    { key: 'curve', label: 'Smooth curve', kind: 'switch', value: true },
    { key: 'smoothRate', label: 'Curve speed (a second)', min: 1, max: 40, step: 0.5, value: 8 },
    { key: 'smearRate', label: 'Second line speed (a second)', min: 0.2, max: 20, step: 0.1, value: 2 },
    { key: 'fill', label: 'Fill strength', min: 0, max: 1, step: 0.05, value: 0.35 },
    { key: 'lineWidth', label: 'Line width (px)', min: 0, max: 6, step: 0.5, value: 2 },
    { key: 'smear', label: 'Second line, slower', kind: 'switch', value: true },
    { key: 'glow', label: 'Glow (px)', min: 0, max: 30, step: 1, value: 0 },
    ...CAPS(800, 0.3),
    ...RANGE_DB(-100, -70),
    ...RANGE_HZ(30),
  ],
};

/// The looks the person chooses among (the same design, 8 and 9), ten a
/// visualizer that draws, after the common visualizers, its first the
/// visualizer's defaults: each its key, name, the line it says of itself,
/// and the values it lays over the defaults.
export const VIS_PRESETS = {
  glow: [
    { key: 'musializer', name: 'Musializer', sub: 'As musializer draws it', values: {} },
    { key: 'theme', name: 'Theme', sub: "In the theme's two colours", values: { colours: 'theme', saturation: 0.6 } },
    { key: 'neon', name: 'Neon', sub: 'Brighter, the glows adding up', values: { additive: true, glowGain: 1.8, bulbSize: 7, bulbPower: 4, smearWidth: 3.5 } },
    { key: 'fine', name: 'Fine', sub: 'Thin stems and small balls, close together', values: { bandPx: 4, stemWidth: 0.2, bulbSize: 3.5, smearWidth: 2 } },
    { key: 'soft', name: 'Soft', sub: 'Pale colours and wide blur', values: { saturation: 0.45, bulbPower: 2, smearPower: 1.5, bulbSize: 7, smoothRate: 5 } },
    { key: 'fire', name: 'Fire', sub: 'Reds to yellows', values: { hueStart: 0, hueSpan: 60, saturation: 0.85 } },
    { key: 'ocean', name: 'Ocean', sub: 'Cyans to violets', values: { hueStart: 170, hueSpan: 110 } },
    { key: 'aurora', name: 'Aurora', sub: 'Greens to purples', values: { hueStart: 100, hueSpan: 180, saturation: 0.7 } },
    { key: 'mono', name: 'Mono', sub: 'White alone', values: { saturation: 0, glowGain: 1.3 } },
    { key: 'peaks', name: 'Peaks', sub: 'A cap over each ball that slowly falls', values: { caps: true, smearWidth: 2 } },
  ],
  bars: [
    { key: 'classic', name: 'Classic', sub: 'Mirrored, with caps and the levels', values: {} },
    { key: 'winamp', name: 'Winamp', sub: 'Green to red from the floor, caps falling', values: { mirror: false, colours: 'zones', bandPx: 10, gap: 2, capHoldMs: 400, capFall: 0.5, meters: false } },
    { key: 'led', name: 'LED', sub: 'Lit segments, green to red, the peak held', values: { mirror: false, colours: 'zones', segment: 4, bandPx: 14, gap: 3, meters: false } },
    { key: 'slim', name: 'Slim', sub: 'Thin bars, close together', values: { mirror: false, bandPx: 7, gap: 2, meters: false } },
    { key: 'blocks', name: 'Blocks', sub: 'Wide bars standing on the floor', values: { mirror: false, bandPx: 18, gap: 4 } },
    { key: 'rainbow', name: 'Rainbow', sub: 'Each bar its own colour', values: { mirror: false, colours: 'rainbow', meters: false } },
    { key: 'neon', name: 'Neon', sub: "Mirrored in the theme's colours, glowing", values: { glow: 10, meters: false } },
    { key: 'mono', name: 'Mono', sub: "The theme's colour alone", values: { mirror: false, colours: 'mono', caps: false } },
    { key: 'calm', name: 'Calm', sub: 'A slow fall, no caps or levels', values: { mirror: false, fallMs: 700, caps: false, meters: false } },
    { key: 'lines', name: 'Lines', sub: 'Thin lines about the middle', values: { bandPx: 6, gap: 4, caps: false, meters: false } },
  ],
  mountains: [
    { key: 'smooth', name: 'Smooth', sub: 'A filled curve and a slower line over it', values: {} },
    { key: 'layered', name: 'Layered', sub: 'A stronger fill, the slower line further behind', values: { fill: 0.5, smearRate: 1 } },
    { key: 'outline', name: 'Outline', sub: 'The lines alone', values: { fill: 0, lineWidth: 2.5 } },
    { key: 'solid', name: 'Solid', sub: 'A strong fill and no second line', values: { fill: 0.8, smear: false } },
    { key: 'lively', name: 'Lively', sub: 'Finer and quicker', values: { bandPx: 3, smoothRate: 14 } },
    { key: 'peaks', name: 'Peaks', sub: 'A line of the peaks that slowly falls', values: { caps: true, smear: false } },
    { key: 'rainbow', name: 'Rainbow', sub: 'Every colour from low to high', values: { colours: 'rainbow', fill: 0.5, smear: false } },
    { key: 'neon', name: 'Neon', sub: 'Glowing lines over a light fill', values: { glow: 12, fill: 0.15, lineWidth: 2.5 } },
    { key: 'ridge', name: 'Ridge', sub: 'Straight lines between the pitches', values: { curve: false, bandPx: 10 } },
    { key: 'calm', name: 'Calm', sub: 'Slow and soft', values: { smoothRate: 3, smearRate: 1, fill: 0.25 } },
  ],
};

/// A visualizer's values at their defaults, by key; none for None.
export function visTuneDefaults(visual) {
  return Object.fromEntries((VIS_TUNING[visual] || []).map((t) => [t.key, t.value]));
}

/// A stored look of `visual`: one of its looks, its first for anything
/// else; null for a visualizer with none.
export function normalisePreset(visual, preset) {
  const presets = VIS_PRESETS[visual];
  if (!presets) return null;
  return presets.some((p) => p.key === preset) ? preset : presets[0].key;
}

/// The values `visual` draws with under `preset`: its defaults, the look's
/// own laid over them.
export function presetValues(visual, preset) {
  const presets = VIS_PRESETS[visual] || [];
  const chosen = presets.find((p) => p.key === preset) || presets[0];
  return { ...visTuneDefaults(visual), ...(chosen ? chosen.values : {}) };
}

/// What Copy settings hands over: the visualizer, its look and the values,
/// as JSON, one key a line.
export function visTuneText(visual, preset, values) {
  return JSON.stringify({ visual, preset, values }, null, 2);
}

/// The colours a group or the corner can take in the sidebar's tuning
/// panel: one of the theme's, by its token's name, which follows the theme,
/// or `own`, the row's colour picker's.
export const SIDE_COLOURS = ['accent', 'ok', 'chart-out', 'warn', 'danger', 'text', 'own'];

/// Every value the window's corner and the sidebar's groups draw with, for
/// the sidebar's tuning panel, temporary and the maintainer's alone, behind
/// `?tune=1` (docs/design/2026-11-12-bar-name-and-marks.md, The tuning
/// panel again). A row each, in this order; each default is the page's own
/// style, which a test holds to it. A colour is a choice of SIDE_COLOURS
/// and, for `own`, the picker's colour in the row after it.
const sideColour = (key, name, own) => [
  { key: key + 'Colour', label: name + ' colour', kind: 'choice', options: SIDE_COLOURS, value: 'accent' },
  { key: key + 'Own', label: name + ' own colour', kind: 'colour', value: own },
];
export const SIDE_TUNING = [
  ...sideColour('saved', 'Saved', '#7c5cff'),
  { key: 'savedShare', label: 'Saved strength (%)', min: 0, max: 40, step: 1, value: 8 },
  ...sideColour('settings', 'Settings', '#7c5cff'),
  { key: 'settingsShare', label: 'Settings strength (%)', min: 0, max: 40, step: 1, value: 8 },
  ...sideColour('session', 'Session info', '#7c5cff'),
  { key: 'sessionShare', label: 'Session info strength (%)', min: 0, max: 40, step: 1, value: 8 },
  ...sideColour('about', 'About', '#7c5cff'),
  { key: 'aboutShare', label: 'About strength (%)', min: 0, max: 40, step: 1, value: 8 },
  { key: 'hoverShare', label: 'Hover strength (%)', min: 0, max: 25, step: 1, value: 8 },
  { key: 'groupRadius', label: 'Sections\' roundness (px)', min: 0, max: 24, step: 1, value: 12 },
  { key: 'groupPad', label: 'Sections\' padding (px)', min: 0, max: 16, step: 1, value: 4 },
  { key: 'groupGap', label: 'Gap between sections (px)', min: 0, max: 32, step: 1, value: 8 },
  { key: 'sideMargin', label: 'Sections\' side margin (px)', min: 0, max: 24, step: 1, value: 8 },
  { key: 'navHeight', label: 'Buttons\' height (px)', min: 24, max: 56, step: 1, value: 34 },
  { key: 'navPad', label: 'Buttons\' padding across (px)', min: 0, max: 24, step: 1, value: 8 },
  { key: 'navGap', label: 'Gap between buttons (px)', min: 0, max: 16, step: 1, value: 2 },
  ...sideColour('corner', 'Corner', '#7c5cff'),
  { key: 'cornerShare', label: 'Corner strength (%)', min: 0, max: 60, step: 1, value: 9 },
  { key: 'cornerHeight', label: 'Corner height (px)', min: 60, max: 200, step: 1, value: 113 },
  { key: 'curveWidth', label: 'Curve width (px)', min: 100, max: 220, step: 0.5, value: 206 },
  { key: 'remoWidth', label: 'remo width (px)', min: 60, max: 180, step: 0.5, value: 107 },
  { key: 'remoLeft', label: 'remo from the left (px)', min: -20, max: 120, step: 0.1, value: 27.9 },
  { key: 'remoTop', label: 'remo from the top (px)', min: -20, max: 120, step: 0.1, value: 30.1 },
  { key: 'remoAngle', label: 'remo angle (°)', min: -30, max: 30, step: 0.1, value: -5.6 },
];

/// The values of `moved` the panel can draw with, by key: a choice it
/// offers, a colour that is `#rrggbb`, in lower case, and a number held to
/// its row's range. Anything else is as if it was not moved, so nothing but
/// those reaches a stylesheet.
function sideTuneValues(moved) {
  const out = {};
  for (const spec of SIDE_TUNING) {
    if (!moved || !Object.hasOwn(moved, spec.key)) continue;
    const v = moved[spec.key];
    if (spec.kind === 'choice') {
      if (spec.options.includes(v)) out[spec.key] = v;
    } else if (spec.kind === 'colour') {
      if (typeof v === 'string' && /^#[0-9a-f]{6}$/i.test(v)) out[spec.key] = v.toLowerCase();
    } else if (typeof v === 'number' && Number.isFinite(v)) {
      out[spec.key] = Math.min(spec.max, Math.max(spec.min, v));
    }
  }
  return out;
}

/// The rules the tuning panel lays over the page's style for `moved`, the
/// values moved by key: a declaration for each and nothing for one that was
/// not, so '' is the page as it is. A rule a line, in the style's own
/// order.
export function sideTuneCss(moved) {
  const m = sideTuneValues(moved);
  const own = Object.fromEntries(SIDE_TUNING.map((t) => [t.key, t.value]));
  const has = (key) => Object.hasOwn(m, key);
  const now = (key) => (has(key) ? m[key] : own[key]);
  // A tint is one declaration of a colour and a strength, written when
  // either moved: the colour one of the theme's tokens, or the picker's
  // while the choice is `own`, which alone makes the picker's move count.
  const tint = (key, mixed = `var(--${now(key + 'Colour')})`) => {
    const picked = now(key + 'Colour') === 'own';
    if (!has(key + 'Colour') && !has(key + 'Share') && !(picked && has(key + 'Own'))) return [];
    return [`background: color-mix(in srgb, ${picked ? now(key + 'Own') : mixed} ${now(key + 'Share')}%, transparent)`];
  };
  const one = (key, prop, unit) => (has(key) ? [`${prop}: ${m[key]}${unit}`] : []);
  // The sections' margin at the sidebar's sides is the sidebar's own side
  // padding, which the corner bleeds back across to the sidebar's edges.
  const bleed = has('sideMargin') ? [`margin-left: -${m.sideMargin}px`, `margin-right: -${m.sideMargin}px`] : [];
  const rules = [
    ['#groupSaved', tint('saved')],
    ['#groupSettings', tint('settings')],
    ['#groupSession', tint('session')],
    ['#groupAbout', tint('about')],
    ['#winSide .nav:not([aria-current="true"]):hover', has('hoverShare') ? [`background: color-mix(in srgb, var(--text) ${m.hoverShare}%, transparent)`] : []],
    ['#winSide .navGroup', [...one('groupRadius', 'border-radius', 'px'), ...one('groupPad', 'padding', 'px'), ...one('groupGap', 'margin-top', 'px'), ...one('navGap', 'gap', 'px')]],
    // A topic's box keeps to its panel as either moves: its corner the
    // panel's less the padding, so the two share a centre, never under 0.
    ['#winSide .navGroup .nav', has('groupRadius') || has('groupPad') ? [`border-radius: ${Math.max(0, now('groupRadius') - now('groupPad'))}px`] : []],
    ['#winSide', has('sideMargin') ? [`padding-left: ${m.sideMargin}px`, `padding-right: ${m.sideMargin}px`] : []],
    ['#winSide .nav', [...one('navHeight', 'height', 'px'), ...(has('navPad') ? [`padding: 0 ${m.navPad}px`] : [])]],
    ['#winMark', [...one('cornerHeight', 'height', 'px'), ...bleed]],
    ['#winMark::before', [...tint('corner'), ...one('curveWidth', 'width', 'px')]],
    ['#winMark img', [...one('remoWidth', 'width', 'px'), ...one('remoLeft', 'left', 'px'), ...one('remoTop', 'top', 'px'), ...one('remoAngle', 'rotate', 'deg')]],
  ];
  return rules.filter(([, decls]) => decls.length).map(([sel, decls]) => `${sel} { ${decls.join('; ')}; }`).join('\n');
}

/// What Copy values hands over: every value of the panel as JSON, one key a
/// line, the moved laid over the page's own.
export function sideTuneText(moved) {
  const m = sideTuneValues(moved);
  return JSON.stringify(Object.fromEntries(SIDE_TUNING.map((t) => [t.key, Object.hasOwn(m, t.key) ? m[t.key] : t.value])), null, 2);
}

/// `a` and `b`, two `#rrggbb` colours, mixed `t` of the way from `a` to
/// `b` (held to 0..1), as `[r, g, b]`; what is not `#rrggbb` reads as grey.
export function mixColour(a, b, t) {
  const rgb = (hex) => {
    const m = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(String(hex).trim());
    return m ? [1, 2, 3].map((i) => parseInt(m[i], 16)) : [128, 128, 128];
  };
  const k = Math.min(1, Math.max(0, Number.isFinite(t) ? t : 0));
  const [x, y] = [rgb(a), rgb(b)];
  return x.map((v, i) => Math.round(v + (y[i] - v) * k));
}

/// A level meter's colour at height `v` (0..1): green to yellow by 0.6,
/// yellow to red at the top.
const ZONE_GREEN = [61, 220, 61];
const ZONE_YELLOW = [232, 211, 58];
const ZONE_RED = [229, 65, 58];
export function zoneColour(v) {
  const k = Math.min(1, Math.max(0, Number.isFinite(v) ? v : 0));
  const [from, to, t] = k <= 0.6 ? [ZONE_GREEN, ZONE_YELLOW, k / 0.6] : [ZONE_YELLOW, ZONE_RED, (k - 0.6) / 0.4];
  return from.map((c, i) => Math.round(c + (to[i] - c) * t));
}

/// The built-in sound the looks' thumbnails are drawn from
/// (docs/design/2026-11-10-sound-and-pointer-numbers.md, 10): `n` band
/// heights, the same every time, loud low pitches falling away with a
/// ripple like speech, and a peak high up like a bell, so each look shows
/// itself whether or not anything plays.
export function sampleBands(n) {
  const out = [];
  for (let i = 0; i < n; i++) {
    const x = n > 1 ? i / (n - 1) : 0;
    const low = 0.82 * Math.exp(-3.2 * x) * (0.86 + 0.14 * Math.sin(i * 1.7));
    const bell = 0.6 * Math.exp(-(((x - 0.86) * 14) ** 2));
    out.push(Math.min(1, Math.max(0.03, low + bell + 0.03)));
  }
  return out;
}

/// How many LED segments `segment` px tall, `gap` px apart, a bar `height`
/// px tall lights: none for a solid bar (0) or nothing to fill.
export function segmentsIn(height, segment, gap) {
  if (!(segment > 0) || !(height > 0)) return 0;
  return Math.floor((height + gap) / (segment + gap));
}

/// The caps over Bars' bands after `dtMs`: each `{ value, heldMs }`, lifted
/// to a band that reaches it and held `holdMs`, then falling
/// `fallPerSecond` a second, never under its band.
export function peakCaps(caps, levels, dtMs, { holdMs = 700, fallPerSecond = 0.6 } = {}) {
  const c = Array.isArray(caps) ? caps : [];
  const dt = dtMs > 0 ? dtMs : 0;
  return (Array.isArray(levels) ? levels : []).map((level, k) => {
    const was = c[k];
    if (!was || !(level < was.value)) return { value: level, heldMs: 0 };
    const heldMs = was.heldMs + dt;
    const falling = Math.max(0, heldMs - Math.max(holdMs, was.heldMs));
    return { value: Math.max(level, was.value - (fallPerSecond * falling) / 1000), heldMs };
  });
}

/// The loudest sample of a block's channel, 0 for none, a value that is no
/// sample passed over: Monitor's and Statistics' level.
export function channelPeak(samples) {
  if (!samples || typeof samples === 'string' || typeof samples.length !== 'number') return 0;
  let most = 0;
  for (let i = 0; i < samples.length; i++) {
    const v = Math.abs(samples[i]);
    if (v > most && Number.isFinite(v)) most = v;
  }
  return most;
}

/// How far up a meter from -60 dBFS to 0 a peak `peak` (full scale 1) is:
/// Bars' channel levels.
export function levelShare(peak) {
  if (!(peak > 0)) return 0;
  return Math.min(1, Math.max(0, (20 * Math.log10(peak) + 60) / 60));
}

/// How long nothing louder than SOUND_QUIET_PEAK (-60 dBFS) must have come
/// through for the page to say nothing is playing: a tab muted on the remote
/// desktop, or nothing playing there, sends silence or nothing
/// (docs/design/2026-11-10-sound-and-pointer-numbers.md, 6).
export const SOUND_QUIET_MS = 1500;
export const SOUND_QUIET_PEAK = 0.001;

export function soundVisualState(asked, muted, agreed, contextState, quietMs = 0) {
  if (!asked) return null;
  if (!agreed) return { live: false, playing: false, words: 'Waiting for the remote desktop to set up sound' };
  if (muted) return { live: false, playing: false, words: 'Muted here' };
  if (contextState === 'running') {
    // Quiet is still read (live), so sound coming back shows at once, but
    // it is not playing: at rest a visualizer draws nothing (restingFrame).
    const quiet = quietMs >= SOUND_QUIET_MS;
    return { live: true, playing: !quiet, words: quiet ? 'Nothing is playing on the remote desktop' : 'Playing' };
  }
  if (contextState === 'suspended' || contextState === 'interrupted') return { live: false, playing: false, words: 'Held by the browser until you click or press a key' };
  return { live: false, playing: false, words: 'Waiting for sound' };
}

// ── The clipboard ──────────────────────────────────────────────────────────
// docs/design/2026-09-28-clipboard.md, "The page". Text only, both ways,
// through the wasm's controller. Nothing here keeps, logs or shows the
// text: sizes, counts and outcomes only (CLAUDE.md, Working rules).

/// How long the paste chord's keys wait for the paste event. Spike B's
/// slowest came 33 ms after the keydown.
export const PASTE_WAIT_MS = 250;

/// The paste chord's letter, by physical key, as the gate's chords are.
const PASTE_KEY = 'KeyV';

/// Whether keydown `e` is the paste chord: Cmd+V on macOS (`mac` true),
/// Ctrl+V elsewhere, Shift allowed and nothing else. The browser's own
/// shortcut is the paste action, which fires `paste` for the page to read
/// (Clipboard API and events ED, 5.3.2 and 8.3), in a non-editable context
/// too (5.2.4), and fires it as the keydown's default action (UI Events
/// 3.5.6.1, "other event"), so only an uncancelled keydown fires it. Spike
/// B measured both, and that a cancelled Cmd+V fires none. On a Mac Ctrl+V
/// is AppKit's pageDown: and fires none, so it goes to the remote as it is.
export function pasteChord(e, mac) {
  if (!e || e.code !== PASTE_KEY || e.altKey === true) return false;
  return mac === true ? e.metaKey === true && e.ctrlKey !== true : e.ctrlKey === true && e.metaKey !== true;
}

/// From how many UTF-16 units on the wasm takes a text in pieces, a task
/// each, and answers `true` from `share_clipboard_text`: a slice on the
/// wire at the least, 64,000 bytes at two a unit (the wasm's
/// `paste::in_pieces`, which remo-wasm's `page_spellings` holds this to).
export const OFFER_PIECES_UNITS = 32000;

/// Whether `text` fits the clipboard's cap, `{ bytes, over }`. `measure` is
/// the wasm's `clipboard_text_bytes`, core's rule, and `max` its
/// `max_clipboard_text_bytes()`. Two bounds on core's size, neither a
/// second rule (the design's "The text"), answer for most texts without the
/// wasm, since wasm-bindgen copies a string argument into linear memory:
/// - A text whose `2 x (length + 1)` is past `max` is over, with that as
///   its bytes: the wasm's memory never shrinks, and a huge string could
///   fail the allocation and take the session with it. For a text with no
///   U+0000 core's size is at least that, UTF-16 and a closing NUL. The one
///   way core's size falls below it is a U+0000, where core cuts the text,
///   and such a text past the bound is refused as too large.
/// - A text whose `2 x (length + its LFs + 1)` is within `max` fits, with
///   that as its bytes, the most it can be: core sends each LF not already
///   after a CR as CR-LF, two bytes more, and nothing else adds to a text.
///   It is not measured, which copied it into the wasm a second time
///   beside the offer's own copy, a third of what a megabyte's paste held
///   the page for (docs/design/2026-11-23-a-paste-in-slices.md, 4).
/// Only a text between the two, within the cap but for its line breaks, is
/// measured, and its bytes are then core's own.
///
/// A text of `OFFER_PIECES_UNITS` or more that the first bound lets through
/// is neither counted for line breaks nor measured, `{ bytes, over: false,
/// pieces: true }` with the first bound as its bytes: the wasm takes it a
/// piece a task and core measures it as the pieces come
/// (docs/design/2026-11-23-a-paste-in-slices.md, 12), where counting its
/// line breaks here was 6 ms of the paste event's task at 8 MiB, the task
/// the browser's own hand-over of the text has held already. Past the cap
/// by its line breaks, it is core's refusal, which the page hears.
export function clipboardOfferSize(text, measure, max) {
  const bound = 2 * (text.length + 1);
  if (!(bound <= max)) return { bytes: bound, over: true };
  if (text.length >= OFFER_PIECES_UNITS) return { bytes: bound, over: false, pieces: true };
  let feeds = 0;
  for (let at = text.indexOf('\n'); at !== -1; at = text.indexOf('\n', at + 1)) feeds++;
  const most = bound + 2 * feeds;
  if (most <= max) return { bytes: most, over: false };
  const bytes = measure(text);
  return { bytes, over: !(bytes <= max) };
}

/// The status line when a paste is refused as too large.
export function pasteRefusedText(bytes, max) {
  return `clipboard: ${formatBytes(bytes)} is over the ${formatBytes(max)} limit; not pasted`;
}

/// How long the paste chord's keys wait for a pasted image to be decoded,
/// read and offered, in place of `PASTE_WAIT_MS` once its paste event has
/// come (D7 of docs/design/2026-10-17-clipboard-images.md): typing is held
/// up to 2 s behind a large image's decode, where the alternative, the
/// remote pasting its old clipboard, is worse.
export const PASTE_IMAGE_WAIT_MS = 2000;

/// How long the paste chord's keys wait, after the server has answered a
/// large text's Format List, for it to ask for the text
/// (docs/design/2026-11-23-a-paste-in-slices.md, 13). gnome-remote-desktop
/// asks as the list arrives, its request a few milliseconds behind its
/// answer; a Windows server asks only when an application pastes, which is
/// at these keys, so there they go after this wait.
export const PASTE_ASKED_MS = 150;

/// The longest the paste chord's keys wait for the server to answer the
/// Format List of an offer handed over whole. The server updates its
/// clipboard and then answers (MS-RDPECLIP 1.3.2.2.1, 3.1.5.2.2), so keys
/// let go before the answer can be run before the offer is on its
/// clipboard: Notepad on Windows then pasted nothing
/// (docs/design/2026-12-28-a-paste-that-waits-for-the-clipboard.md). A
/// server that never answers holds the typing behind the paste this long.
export const PASTE_ANSWER_MS = 2000;

/// The most of one clipboard message that crosses in one go, core's
/// `CLIPBOARD_SLICE_BYTES` (held to it by remo-wasm's `page_spellings`): a
/// pasted image whose PNG is longer leaves in slices, and its paste's keys
/// are held until it has left, as a text's taken in pieces are
/// (docs/design/2026-11-24-a-text-that-arrives-late.md, 10).
export const PASTE_SLICE_BYTES = 64000;

/// The longest the paste chord's keys wait for a large text: to be taken
/// into the wasm and offered, and then again, from the server's request, to
/// leave. Past it the keys go whatever has come, as they do past an
/// image's decode.
export const PASTE_LEFT_MS = 10000;

/// Whether an image fits the image clipboard's cap, `{ bytes, over }`:
/// `pngBytes` its PNG's length, `width` and `height` its sides (0 before it
/// is decoded), `max` the wasm's `max_clipboard_image_bytes()`. The larger
/// of the PNG and the pixels, `width × height × 4`, counts. A lower bound
/// on core's size, not a second rule, as `clipboardOfferSize` is for a
/// text: core holds the offer to the larger of the PNG and the CF_DIB it
/// would build, 40 bytes more than the pixels, and answers an offer in
/// that gap as too large itself. A length that is no size is over.
export function clipboardImageSize(pngBytes, width, height, max) {
  const png = typeof pngBytes === 'number' && pngBytes >= 0 ? pngBytes : Infinity;
  const bytes = Math.max(png, (width > 0 ? width : 0) * (height > 0 ? height : 0) * 4);
  return { bytes, over: !(bytes <= max) };
}

/// What a paste offers, from its `clipboardData.items` (HTML 6.11.3.2,
/// array-like) and `text`, its `text/plain`: `{ kind: 'text' }` for a text
/// that is not empty, which wins (A1 of
/// docs/design/2026-10-17-clipboard-images.md: an office suite puts a
/// picture of copied text beside the text); otherwise `{ kind: 'image',
/// index }` for the first item of kind `file` whose type is an image, for
/// `getAsFile()`; otherwise `{ kind: 'none' }`.
export function pasteItemKind(items, text, entries) {
  if (typeof text === 'string' && text !== '') return { kind: 'text' };
  const length = items && typeof items.length === 'number' ? items.length : 0;
  // Files copied in Explorer or Finder come as items with a file-system
  // entry (`webkitGetAsEntry`), a bitmap on the clipboard as a file item
  // without one (docs/design/2026-10-22-files-through-the-clipboard.md,
  // 9; measured on Windows, 2026-10-22).
  for (let index = 0; index < length; index++) {
    const item = items[index];
    if (item && item.kind === 'file' && entries && entries[index]) return { kind: 'files' };
  }
  for (let index = 0; index < length; index++) {
    const item = items[index];
    if (item && item.kind === 'file' && typeof item.type === 'string' && item.type.startsWith('image/')) {
      return { kind: 'image', index };
    }
  }
  return { kind: 'none' };
}

// ── Files (docs/design/2026-10-22-files-through-the-clipboard.md) ────────

/// The most bytes of a remote copy's files held in memory: a copy is
/// brought here whole before it can be dragged out or saved, since a file
/// dragged out of the browser must be whole in it when the drag starts
/// (docs/design/2026-10-24-one-clipboard-box.md) and the page may open no
/// picker, so a copy past this is not brought rather than swallowing the
/// tab's memory.
export const MAX_DOWNLOAD_HELD_BYTES = 256 * 1024 * 1024;

/// How long a blob URL handed to the browser, by Save's download or a row
/// dragged into a folder, outlives the copy it was made of: the download
/// reads it after the click, and Chromium fetches a drag's after the drop,
/// so it stays alive a minute before it is revoked
/// (docs/design/2026-10-24-file-transfer-settings.md, 4).
export const SAVED_URL_MS = 60_000;

/// The bar's news when the remote desktop's copy of files arrives, one
/// phrase as the bar's lines are, with no ring and no warning colour
/// (docs/design/2026-10-24-one-clipboard-box.md, 3).
export const FILES_COPIED_NOTICE = 'Files copied on the remote desktop are ready in the clipboard button';

/// The line once a copy is whole: where this browser `drags` a file out of
/// the page (`dragsFilesOut`), that its row drags into a folder, and in
/// every browser that Save puts it in the Downloads folder; "them" for
/// several rows, and no comma (the maintainer's ask of 2026-10-24).
function broughtLine(drags, count) {
  const it = count > 1 ? 'them' : 'it';
  return drags === true ? `Drag ${it} into a folder or save ${it} to your Downloads folder.` : `Save ${it} to your Downloads folder.`;
}

/// The line when a file of the copy could not be brought: the bringing
/// ends, and what came is let go (the same design, 3).
const BRING_FAILED_LINE = 'A file could not be brought here, so nothing was';
/// The line once the worker that served a streamed Save is gone
/// (docs/design/2026-10-24-large-files-stream-to-disk.md, "A worker that
/// is gone"): what is on disk, since Firefox finalizes the truncated file
/// with nothing to mark it and Chrome keeps a failed download's part.
const STREAM_LOST_LINE = 'The download stopped before the end. A file it left in your Downloads folder is incomplete.';

/// Whether the clipboard popover, `open` now, starts bringing a remote
/// copy's files here (docs/design/2026-10-24-one-clipboard-box.md, 3):
/// the person shows they want them by opening it, so not before, and once
/// a copy, whatever came of it (`offer.state` set). `{ act: 'bring', plan
/// }`, the copy's `downloadPlan` under `cap` (MAX_DOWNLOAD_HELD_BYTES) for
/// the whole copy, asking ranges of `rangeBytes`; for a copy whose known
/// sizes pass it, `{ act: 'stream', bytes }` where this page `streams` a
/// Save to disk (streamsSaves and a service worker in control;
/// docs/design/2026-10-24-large-files-stream-to-disk.md, 1) and every file
/// of it is sized, since a tar's header and the download's length say a
/// size before the data, else `{ act: 'too-large', bytes }`; `{ act:
/// 'none' }` otherwise.
export function bringOnOpen(offer, open, { rangeBytes, cap = MAX_DOWNLOAD_HELD_BYTES, streams = false } = {}) {
  if (open !== true || !offer || typeof offer !== 'object' || offer.state != null) return { act: 'none' };
  const plan = downloadPlan(offer.files, rangeBytes === undefined ? { cap } : { rangeBytes, cap });
  if (!plan.refused) return { act: 'bring', plan };
  const sized = (Array.isArray(offer.files) ? offer.files : [])
    .every((f) => f && (f.directory === true || (Number.isSafeInteger(f.size) && f.size >= 0)));
  return { act: streams === true && sized ? 'stream' : 'too-large', bytes: plan.refused.bytes };
}

/// What a remote copy comes here as (the same design, 3): one file as
/// itself, under its own name, `archive` null; several files, or any
/// folder, as one `archive`, a zip (`zipStored`) or, where `archive` asks
/// for one, a tar (`tarStored`; docs/design/2026-10-24-file-transfer-settings.md,
/// 6 and 7), named for the copy's one top folder, or "Remote desktop
/// files" when it has several top-level entries.
export function bringName(files, archive) {
  const list = Array.isArray(files) ? files : [];
  const path = (f) => (f && Array.isArray(f.path) ? f.path : []);
  if (list.length === 1 && list[0].directory !== true && path(list[0]).length === 1) {
    return { name: downloadFileName(path(list[0])), archive: null };
  }
  const kind = archive === 'tar' ? 'tar' : 'zip';
  const tops = new Set(list.map((f) => path(f)[0]));
  const top = tops.size === 1 ? [...tops][0] : undefined;
  return { name: `${typeof top === 'string' && top !== '' ? top : 'Remote desktop files'}.${kind}`, archive: kind };
}

/// The rows a remote copy of `files` comes here as, by this browser's
/// settings (docs/design/2026-10-24-file-transfer-settings.md, 6): with
/// `bundle` on, as bringName has it, one row, a file or an `archive`;
/// off, each file of the copy its own row, its path's folders joined into
/// its name (downloadFileName), so a copy of folders alone has none. Each
/// row `{ name, index, url }`, `index` the file's in the list (null for an
/// archive's), `url` null until it is whole.
export function bringRows(files, { bundle = true, archive } = {}) {
  const list = Array.isArray(files) ? files : [];
  const named = bringName(list, archive);
  if (!named.archive) return { archive: null, rows: [{ name: named.name, index: 0, url: null }] };
  if (bundle !== false) return { archive: named.archive, rows: [{ name: named.name, index: null, url: null }] };
  const rows = [];
  list.forEach((f, index) => {
    if (f && f.directory !== true) rows.push({ name: downloadFileName(f.path), index, url: null });
  });
  return { archive: null, rows };
}

/// The bytes `done` of `total` as the box's counters say them, each through
/// formatBytes (docs/design/2026-10-24-file-transfer-settings.md, 2).
function bytesOf(done, total) {
  return `(${formatBytes(done)} of ${formatBytes(total)})`;
}

/// What a line about a remote copy of `files` names it by (the same
/// design, 2): `{ name }`, the copy's one top-level entry, a file or a
/// folder, or the one file it holds beside its empty folders; else `{
/// count }`, its files. The name is the box's alone, never a line of the
/// bar's.
function copySubject(files) {
  const list = Array.isArray(files) ? files : [];
  const path = (f) => (f && Array.isArray(f.path) ? f.path : []);
  const tops = new Set(list.map((f) => path(f)[0]));
  const real = list.filter((f) => f && f.directory !== true);
  const one = tops.size === 1 ? [...tops][0] : real.length === 1 ? path(real[0])[path(real[0]).length - 1] : undefined;
  return typeof one === 'string' && one !== '' ? { name: one } : { count: real.length };
}

/// The line for a remote copy of `files` too large to bring here, `bytes`
/// its size, naming what it is (copySubject).
function tooLargeLine(files, bytes) {
  const why = `(${formatBytes(bytes)} is bigger than the ${formatBytes(MAX_DOWNLOAD_HELD_BYTES)} limit)`;
  const subject = copySubject(files);
  return subject.name !== undefined ? `${subject.name} is too large ${why}` : `These ${subject.count} files are too large ${why}`;
}

/// The line for a copy too large to hold that Save streams to disk
/// (docs/design/2026-10-24-large-files-stream-to-disk.md, 1), `bytes` its
/// size, named as tooLargeLine names it: why its row does not drag, and
/// where Save puts it, "them" for several rows or a copy named by its
/// count, and no comma (the maintainer's ask of 2026-10-24).
function streamLine(files, bytes, rows) {
  const subject = copySubject(files);
  const size = `(${formatBytes(bytes)})`;
  const lead = subject.name !== undefined ? `${subject.name} is too big to drag ${size}.` : `These ${subject.count} files are too big to drag ${size}.`;
  return `${lead} Save streams ${rows > 1 || subject.name === undefined ? 'them' : 'it'} to your Downloads folder.`;
}

/// The one box's files part for a remote copy, `offer`, the page's (the
/// same design, 3): `progress`, `{ value, max }`, the bytes brought of the
/// copy's total while they come; `line`, the words under it; and `rows`,
/// each `{ name, url, draggable }`, once the copy is whole, draggable where
/// this browser `drags` a file out: one, a file or an archive, or with
/// bundling off a row a file (bringRows). By `offer.state`: not yet
/// brought (null), `bringing` (its `plan`), `whole` (its `rows`, each its
/// `url`), `too-large`
/// (`tooLarge`, the bytes) or `failed`; `clearing`, let go of here while
/// the remote clipboard is cleared, and `stopped`, still on the remote
/// clipboard with nothing here, its row its name and no URL, which the
/// page shows with Bring here: a clear the remote refused or a bringing
/// its cancel cross stopped (docs/design/2026-10-24-file-transfer-settings.md,
/// 4 and 5). A copy too large to hold where Save streams it to disk
/// (docs/design/2026-10-24-large-files-stream-to-disk.md, 1):
/// `streamable`, its rows each `streams`, with Save and no drag, and the
/// line that says so; `streaming`, the counter of the stream's `plan` as
/// a bringing's; `lost`, the worker that served it gone, the line saying
/// what is on disk and nothing to save again. Null for no copy.
export function bringingView(offer, drags) {
  if (!offer || typeof offer !== 'object') return null;
  const none = { progress: null, line: '', rows: [] };
  const rows = Array.isArray(offer.rows) ? offer.rows : [];
  switch (offer.state) {
    case 'streamable':
      return {
        progress: null, line: streamLine(offer.files, offer.tooLarge, rows.length),
        rows: rows.map((r) => ({ name: r.name, url: null, draggable: false, streams: true })),
      };
    case 'streaming':
    case 'bringing': {
      const p = offer.plan.progress();
      const bytes = bytesOf(p.bytes, p.totalBytes);
      const line = p.total === 1 ? `Bringing it here ${p.percent}% ${bytes}`
        : `Bringing ${Math.min(p.total, p.done + 1)} of ${p.total} files here ${p.percent}% ${bytes}`;
      return { progress: { value: p.bytes, max: p.totalBytes }, line, rows: [] };
    }
    case 'whole':
      return {
        progress: null, line: rows.length ? broughtLine(drags, rows.length) : '',
        rows: rows.map((r) => ({ name: r.name, url: r.url, draggable: drags === true })),
      };
    case 'too-large':
      return { ...none, line: tooLargeLine(offer.files, offer.tooLarge) };
    case 'failed':
      return { ...none, line: BRING_FAILED_LINE };
    case 'lost':
      return { ...none, line: STREAM_LOST_LINE };
    case 'stopped':
      return { ...none, rows: rows.map((r) => ({ name: r.name, url: null, draggable: false })) };
    default:
      return none;
  }
}

/// Whether this browser takes a file dragged out of the page into a folder:
/// Chromium's `DownloadURL` drag data, which Firefox and Safari do not
/// take, told by `navigator.userAgentData` (User-Agent Client Hints), which
/// Chromium alone has (the same design, 4).
export function dragsFilesOut(nav) {
  return Boolean(nav && typeof nav === 'object' && nav.userAgentData);
}

/// Whether this browser saves a stream to disk through the page's service
/// worker (docs/design/2026-10-24-large-files-stream-to-disk.md, 2; spike
/// of 2026-10-24): Chromium, told by `navigator.userAgentData`, which it
/// alone has, and Firefox, told by its engine, which still parses
/// `-moz-appearance` (`css`, the CSS namespace, `supports`) where
/// `'MozAppearance' in style`, the design's check, reads false in Firefox
/// 158. Safari, untested and documented unsupported by StreamSaver.js,
/// keeps the in-memory path.
export function streamsSaves(nav, css) {
  if (dragsFilesOut(nav)) return true;
  try {
    return Boolean(css && typeof css.supports === 'function' && css.supports('-moz-appearance', 'none'));
  } catch (_) {
    return false;
  }
}

/// Characters that draw as blank space: Unicode's space separators (Zs, no-break
/// and the fixed widths among them), the Braille blank and the Hangul fillers.
/// Core refuses control and bidi characters in a remote file's name, not these.
const NAME_BLANKS = /[\p{Zs}⠀ㅤﾠ]+/gu;
/// How many of a name's last characters always show: at least this many, and
/// a final extension whole up to its cap.
const NAME_TAIL_MIN = 8;
const NAME_TAIL_MAX = 16;

/// A remote file's name as the clipboard box draws it (R4-08 of
/// docs/audit/2026-11-06-release-review/): `head`, which gives way with an
/// ellipsis, and `tail`, which never does, so the end of the name and its
/// extension always show; and a run of blanks as one space, so a run of
/// no-break spaces cannot push `.exe` out of sight behind `invoice.pdf`
/// (SEC-002 of docs/audit/2026-10-22-overnight/backlog.md, which core's
/// refusal of bidi overrides fixed for one disguise). For display alone: Save,
/// the archive's entries and a drag keep the name as core delivered it.
///
/// The extension is read with a final run of dots and blanks set aside, and
/// the run is drawn as one character at the tail's end (T1-23 of the same
/// audit): Windows drops such a run from a file's name (CreateFile) and the
/// browsers' download names do too (Firefox 159 saved `x.pdf.exe` and ten
/// dots as `x.pdf.exe`), so read from the last dot the tail was dots alone
/// and `.exe` gave way with the head while `.pdf` showed.
///
/// The name is parted between whole characters as a reader sees them
/// (UAX #29's grapheme clusters, by `Intl.Segmenter`, by code point where a
/// browser has none), and never inside right-to-left text (T1-24): the two
/// parts are two flex items, so two bidi paragraphs (UAX #9), and a Hebrew
/// or Arabic run cut in two was drawn with its halves swapped. Such a run,
/// with the neutrals and numbers it orders, goes whole to the head when an
/// extension follows it, and else whole to the tail. Each part then orders
/// as it would in the one paragraph: what stands at their meeting is
/// left-to-right text, or a neutral the paragraph's direction resolves.
export function fileNameShown(name) {
  const chars = graphemes(String(name).replace(NAME_BLANKS, ' '));
  let end = chars.length;
  while (end > 0 && (chars[end - 1] === '.' || chars[end - 1] === ' ')) end--;
  // A name of nothing but the run keeps it, having no other end to show.
  const core = end > 0 ? chars.slice(0, end) : chars;
  const run = core.length < chars.length ? [chars.slice(end).includes('.') ? '.' : ' '] : [];
  const dot = core.lastIndexOf('.');
  const ext = dot > 0 ? core.length - dot : 0;
  const keep = Math.min(core.length, ext <= NAME_TAIL_MAX ? Math.max(NAME_TAIL_MIN, ext) : NAME_TAIL_MIN);
  const cut = clearOfRtl(core, core.length - keep, dot);
  return { head: core.slice(0, cut).join(''), tail: core.slice(cut).concat(run).join('') };
}

/// `text`'s grapheme clusters (UAX #29), or its code points where the
/// browser has no `Intl.Segmenter` (Firefox before 125).
function graphemes(text) {
  if (typeof Intl === 'object' && typeof Intl.Segmenter === 'function') {
    return Array.from(new Intl.Segmenter(undefined, { granularity: 'grapheme' }).segment(text), (s) => s.segment);
  }
  return Array.from(text);
}

/// The scripts written right to left (UAX #9's strong R and AL), those of
/// Unicode 11 and before, which every browser's expressions know.
const NAME_RTL = /^[\p{Script=Hebrew}\p{Script=Arabic}\p{Script=Syriac}\p{Script=Thaana}\p{Script=Nko}\p{Script=Samaritan}\p{Script=Mandaic}\p{Script=Adlam}\p{Script=Hanifi_Rohingya}\p{Script=Mende_Kikakui}]/u;
const NAME_LTR = /^\p{L}/u;
const NAME_NUMBER = /^\p{Nd}/u;

/// Where to part `chars` (graphemes) for `cut`, moved out of any
/// right-to-left run: one that begins at a right-to-left character and
/// goes on through the neutrals and numbers after it, up to its last
/// right-to-left character or number before a left-to-right letter, which
/// the bidi algorithm orders as one (UAX #9, W2, N1 and I1). A part at a
/// run's start, or after its end, leaves it whole. Inside one, the part
/// moves to the extension's dot when that comes after the run, and else
/// back to the run's start.
function clearOfRtl(chars, cut, dot) {
  const runAt = (at) => {
    let start = -1;
    let last = -1;
    for (let i = 0; i < chars.length; i++) {
      const c = chars[i];
      if (NAME_RTL.test(c)) {
        if (start === -1) start = i;
        last = i;
      } else if (NAME_LTR.test(c)) {
        if (start !== -1 && start < at && at <= last) return { start, last };
        start = -1;
      } else if (start !== -1 && NAME_NUMBER.test(c)) {
        last = i;
      }
    }
    return start !== -1 && start < at && at <= last ? { start, last } : null;
  };
  const inside = runAt(cut);
  if (!inside) return cut;
  if (dot > inside.last && !runAt(dot)) return dot;
  return inside.start;
}

/// A brought file's `DownloadURL` drag data, `mime:name:url`
/// (docs/design/2026-10-23-files-made-clear.md, 4): its fields are
/// separated by colons, so every colon in `name`, the name it is saved
/// under, is made `_`; the URL's own come after the second and are its own.
export function downloadUrlData(name, url) {
  return `application/octet-stream:${String(name).replace(/:/g, '_')}:${url}`;
}

/// The link a Save hands the browser (docs/design/2026-10-24-file-transfer-settings.md,
/// 4, amended 2026-10-25): an `<a download>` of `doc`'s, hidden, saving
/// `url` under `name`, whose click goes no further than itself, since a
/// click that reached the document would close every popover, the
/// clipboard's included (measured in Chrome 157, 2026-10-25: Save closed
/// the popover, and with bundling off the rows left looked gone).
export function saveLink(doc, name, url) {
  const link = doc.createElement('a');
  link.href = url;
  link.download = name;
  link.hidden = true;
  link.addEventListener('click', (e) => e.stopPropagation());
  return link;
}

/// The link that opens a print (docs/design/2026-12-27-printing-to-this-computer.md,
/// 4): `url` in a tab of its own, which the browser shows and prints from
/// where it can, and which gets no hold on the page that opened it (HTML
/// 4.6.7.13, noopener). A link and never a script's window: Chrome counts a
/// press on it as the person's own.
export function printOpenLink(doc, url) {
  const link = doc.createElement('a');
  link.className = 'primary';
  link.href = url;
  link.target = '_blank';
  link.rel = 'noopener';
  link.textContent = 'Open';
  return link;
}

/// Whether files copied on the remote desktop wait, for the clipboard
/// marker's dot (docs/design/2026-10-24-one-clipboard-box.md, 3): an
/// `offer`, the page's, the popover not `opened` since it came. A newer
/// copy (`replacesRemoteFiles`), a redirect and the session's end take the
/// offer away.
export function filesWaiting(offer) {
  return Boolean(offer && typeof offer === 'object' && offer.opened !== true);
}

/// Whether an `onClipboard` event is a newer copy than the remote's files
/// on either side: a server Format List (`remote-copy`, whatever it holds,
/// which comes before its own fetch's `files`) or an offer of this
/// computer's that went (`offer`, outcome `sent`). Core drops the remote's
/// list at either, after which a fetch is `no-list`
/// (docs/design/2026-10-22-files-through-the-clipboard.md, 5), so the page
/// lets the files go too.
export function replacesRemoteFiles(event) {
  if (!event || typeof event !== 'object') return false;
  return event.kind === 'remote-copy' || (event.kind === 'offer' && event.outcome === 'sent');
}

/// The name a saved file is downloaded under: its path's parts joined by
/// `_`, since a download link can make no folders.
export function downloadFileName(path) {
  const parts = Array.isArray(path) ? path.filter((p) => typeof p === 'string' && p !== '') : [];
  return parts.length ? parts.join('_') : 'file';
}

/// A remote copy's files brought into this browser, one range at a time
/// (decision 5): what to ask for next and how far along the bringing is. The
/// page asks `fetch_file_range` or `fetch_file_size` for what `next()`
/// answers, feeds `size()` and `data()` what comes back, and keeps the
/// bytes itself. Directories are made, not fetched, and their sizes count
/// toward nothing; a file whose size the list did not give is asked its
/// size first; an empty file is answered `{ kind: 'empty' }`, for the page
/// to save as it is, and a size answer of 0 ends its file; `refused` is set
/// for an offer whose known sizes pass `cap`, at once or when a size learnt
/// on the way passes it, and nothing is asked from then on.
export function downloadPlan(files, { rangeBytes = 1024 * 1024, cap = MAX_DOWNLOAD_HELD_BYTES } = {}) {
  const list = (Array.isArray(files) ? files : []).map((f, index) => ({
    index, directory: f.directory === true, size: Number.isFinite(f.size) && f.size >= 0 ? f.size : null, got: 0, done: f.directory === true,
  }));
  const known = () => list.reduce((sum, f) => sum + (f.directory ? 0 : f.size || 0), 0);
  let refused = known() > cap ? { reason: 'too-large', bytes: known() } : null;
  let asked = null;
  const current = () => list.find((f) => !f.done) || null;
  return {
    get refused() { return refused; },
    next() {
      if (refused || asked) return null;
      const f = current();
      if (!f) return null;
      if (f.size === null) return (asked = { kind: 'size', index: f.index });
      // Empty: no fetch, but a file all the same, which the page saves.
      if (f.got >= f.size) { f.done = true; return { kind: 'empty', index: f.index }; }
      return (asked = { kind: 'range', index: f.index, offset: f.got, length: Math.min(rangeBytes, f.size - f.got) });
    },
    /// The answer to a size ask; `null` if nothing was asked.
    size(index, size) {
      if (!asked || asked.kind !== 'size' || asked.index !== index) return null;
      asked = null;
      const f = list[index];
      f.size = Number.isFinite(size) && size >= 0 ? size : 0;
      if (known() > cap) {
        refused = { reason: 'too-large', bytes: known() };
        return { refused };
      }
      if (f.size === 0) f.done = true;
      return { fileDone: f.done, allDone: current() === null };
    },
    /// The answer to a range ask: how many bytes came. Fewer than asked
    /// for ends the file (the remote's end of it); `null` for an answer
    /// nothing asked for.
    data(index, offset, bytes) {
      if (!asked || asked.kind !== 'range' || asked.index !== index || asked.offset !== offset) return null;
      const askedFor = asked.length;
      asked = null;
      const f = list[index];
      const got = Number.isFinite(bytes) && bytes > 0 ? Math.floor(bytes) : 0;
      f.got += got;
      // Fewer than asked for is the remote's end of the file (2.2.5.4), or
      // nothing at all, which ends it too.
      if (got < askedFor || f.got >= f.size) { f.done = true; f.size = f.got; }
      return { fileDone: f.done, allDone: current() === null };
    },
    /// The ask that got no answer: the file is given up and the next goes.
    failed(index) {
      if (!asked || asked.index !== index) return null;
      asked = null;
      const f = list[index];
      f.done = true;
      f.failed = true;
      return { allDone: current() === null };
    },
    progress() {
      const real = list.filter((f) => !f.directory);
      const done = real.filter((f) => f.done).length;
      const bytes = real.reduce((sum, f) => sum + f.got, 0);
      const totalBytes = known();
      return {
        done, total: real.length, bytes, totalBytes,
        percent: totalBytes > 0 ? Math.min(100, Math.floor((100 * bytes) / totalBytes)) : (done === real.length ? 100 : 0),
        failed: real.filter((f) => f.failed).map((f) => f.index),
      };
    },
  };
}

/// How often the page messages the service worker while a Save streams
/// through it (docs/design/2026-10-24-large-files-stream-to-disk.md, 2):
/// Chrome stops a worker with no event for 30 s, and a message to the
/// worker is an event (an ExtendableMessageEvent, Service Workers 4.5)
/// where one on the stream's own port is not.
export const STREAM_KEEPALIVE_MS = 10_000;

/// How long a streamed Save waits for the worker to say its fetch came,
/// and then gives up: an iframe the worker did not take loads from the
/// network instead. sw.js waits as long for the page's message.
export const STREAM_START_MS = 10_000;

/// How many keepalives in a row go unanswered before the worker that
/// served a streamed Save is given up for gone (the same design, "A worker
/// that is gone"): a worker starting again answers well within a tick, a
/// false verdict loses a Save and a late one costs a tick at the counter.
export const STREAM_SILENT_ASKS = 2;

/// Whether the worker that served a streamed Save is still there, read off
/// the page's keepalives (the same design, "A worker that is gone"), since
/// a page cannot see its download and an open Save As dialog stalls the
/// pulls with the worker alive. `state` is `{ asked }`, the keepalives sent
/// since the worker last answered (none for the first); `event` is 'ask'
/// as a keepalive is about to go, the worker's answer `{ kind: 'alive',
/// known }` (whether it holds the stream), or 'refused' where the browser
/// took no keepalive (a worker made redundant by a newer one refuses the
/// message, Service Workers 4.1.4). Answers `{ state, lost }`: `lost`
/// once the worker that served the download cannot be the one answering:
/// it does not know the stream (a stopped worker starts again for the
/// next message with nothing of what it held, the same section), the
/// browser refused the keepalive, or STREAM_SILENT_ASKS went unanswered,
/// on which the keepalive is not sent. The count is of keepalives, not of
/// time, so a tab whose timers are slowed counts no silence it did not
/// ask into. Anything else leaves the state as it is.
export function streamPulse(state, event) {
  const asked = state && typeof state === 'object' && Number.isSafeInteger(state.asked) && state.asked >= 0 ? state.asked : 0;
  if (event === 'ask') {
    return asked >= STREAM_SILENT_ASKS ? { state: { asked }, lost: true } : { state: { asked: asked + 1 }, lost: false };
  }
  if (event === 'refused') return { state: { asked }, lost: true };
  if (event && typeof event === 'object' && event.kind === 'alive' && typeof event.known === 'boolean') {
    return event.known ? { state: { asked: 0 }, lost: false } : { state: { asked }, lost: true };
  }
  return { state: { asked }, lost: false };
}

/// A Save that streams to disk (docs/design/2026-10-24-large-files-stream-to-disk.md,
/// 2): row `row` of a remote copy of `files` (bringRows'), its `index` a
/// file of its own, or null for the archive of every entry, a zip
/// (zipStream) or, where `archive` asks, a tar (tarStream). Answers `{
/// name, size, plan, chunks }`: the name and size the download is made
/// with (the size null for an archive, whose length is known only once it
/// is written); its downloadPlan, whose progress is the box's counter; and
/// `chunks`, an async generator of its bytes, each range asked of
/// `fetchRange(index, offset, length)`, the file's index in `files`, only
/// when the chunk before it is taken, so one range is held at a time. A
/// file that ends before its size, or a fetch that fails, throws: the
/// stream then fails the download, as nothing whole came.
export function streamSave(files, row, { archive = null, rangeBytes = 1024 * 1024, now = 0, fetchRange } = {}) {
  const list = Array.isArray(files) ? files : [];
  const own = row && Number.isInteger(row.index) && list[row.index];
  const indices = own ? [row.index] : list.map((_, i) => i);
  const picked = indices.map((i) => list[i]);
  const plan = downloadPlan(picked, { rangeBytes, cap: Infinity });
  // The bytes of the `at`th file picked, as the plan asks them in order.
  async function* data(at) {
    const size = picked[at].size;
    for (let ask = plan.next(); ask; ask = plan.next()) {
      if (ask.index !== at || ask.kind === 'size') throw new Error('streamSave: a file asked out of turn or with no size');
      if (ask.kind === 'empty') return;
      const got = await fetchRange(indices[at], ask.offset, ask.length);
      const bytes = got instanceof Uint8Array ? got : new Uint8Array(0);
      // Read before the chunk goes: the page transfers its buffer to the
      // service worker, which leaves it empty here.
      const length = bytes.length;
      const step = plan.data(at, ask.offset, length);
      if (length) yield bytes;
      if (step && step.fileDone) {
        if (ask.offset + length !== size) throw new Error('streamSave: a file that ended before its size');
        return;
      }
    }
  }
  const entries = picked.map((f, at) => ({
    path: f.path, directory: f.directory === true, modified: f.modified, size: f.size, data: f.directory === true ? null : data(at),
  }));
  const chunks = own ? data(0) : archive === 'tar' ? tarStream(entries, now) : zipStream(entries, now);
  return { name: row && typeof row.name === 'string' ? row.name : 'file', size: own ? own.size : null, plan, chunks };
}

/// How far the remote has pulled this computer's offer of files,
/// `upload`, the page's (`sizes`, each entry's, null for a folder, and
/// `served`, the bytes handed over of each): `count` the files, `done`
/// those sent whole, `bytes` sent of `total`, `percent`, and whether all
/// is `sent`. A range read again counts its file whole, never more.
export function uploadProgress(upload) {
  const sizes = upload && Array.isArray(upload.sizes) ? upload.sizes : [];
  const served = upload && Array.isArray(upload.served) ? upload.served : [];
  let count = 0, done = 0, bytes = 0, total = 0;
  sizes.forEach((size, index) => {
    if (!Number.isFinite(size)) return;
    const got = Math.min(size, Number.isFinite(served[index]) ? served[index] : 0);
    count++;
    total += size;
    bytes += got;
    if (got >= size) done++;
  });
  return { count, done, bytes, total, percent: total > 0 ? Math.floor((100 * bytes) / total) : 100, sent: bytes >= total };
}

/// The one box's files part while the remote pulls this computer's files
/// (docs/design/2026-10-24-one-clipboard-box.md, 4), as bringingView gives
/// a remote copy's: from the first range the remote asks for
/// (`upload.started`), the bytes sent of the total and "Sending it to the
/// remote desktop 40% (4 B of 10 B)" ("Sending 2 of 3 files to the remote
/// desktop 40% (...)" for several;
/// docs/design/2026-10-24-file-transfer-settings.md, 2), until the last is
/// sent, then "Sent"; "Stopped" once its cancel cross stopped it
/// (`upload.stopped`, the same design, 5), or a direction that sends
/// nothing to the remote desktop did before the last was sent (R2-10 in
/// docs/audit/2026-11-06-release-review/). Null
/// before the first range, since the remote pulls an offer only as it
/// pastes it, and for no offer.
export function sendingView(upload) {
  if (!upload || typeof upload !== 'object' || upload.started !== true) return null;
  // Stopped by its cross (docs/design/2026-10-24-file-transfer-settings.md, 5).
  if (upload.stopped === true) return { progress: null, line: 'Stopped', rows: [] };
  const p = uploadProgress(upload);
  if (p.sent) return { progress: null, line: 'Sent', rows: [] };
  const bytes = bytesOf(p.bytes, p.total);
  const line = p.count === 1 ? `Sending it to the remote desktop ${p.percent}% ${bytes}`
    : `Sending ${Math.min(p.count, p.done + 1)} of ${p.count} files to the remote desktop ${p.percent}% ${bytes}`;
  return { progress: { value: p.bytes, max: p.total }, line, rows: [] };
}

/// The cancel cross beside each progress bar, its tooltip card's line for
/// what it stops (docs/design/2026-10-24-file-transfer-settings.md, 5).
export const CANCEL_BRINGING_WHY = 'Stop bringing them here';
export const CANCEL_SENDING_WHY = 'Stop sending them to the remote desktop';

/// Whether an `onClipboard` event ends the remote's pull of this
/// computer's files, and the sending the box shows with it (the same
/// design, 4): a copy on the remote desktop (`remote-copy`) or a newer
/// offer of this computer's that went (`offer`, outcome `sent`), at either
/// of which core forgets the offer, so the remote asks no more of it. A
/// files offer's own outcome is none: a newer offer of files replaces the
/// upload with its own record once its outcome says sent, and leaves it
/// when refused, core then still holding it (R4-02 in
/// docs/audit/2026-11-06-release-review/).
export function replacesUpload(event) {
  if (!event || typeof event !== 'object') return false;
  return event.kind === 'remote-copy' || (event.kind === 'offer' && event.outcome === 'sent' && event.files !== true);
}

/// The bar's line once a send is complete.
export function filesDoneText(count, bytes) {
  return `clipboard: ${count} ${count === 1 ? 'file' : 'files'} sent (${formatBytes(bytes)})`;
}

/// The bar's line for files refused as more than one copy may hold, `max`
/// entries (MAX_CLIPBOARD_FILES): a paste's list is whole, so its `count`
/// is named; a drop's walk stops at `max` and one more (dropEntries), its
/// folders entries as its files are, so a `dropped` list names no count
/// (R1-46 in docs/audit/2026-11-06-release-review/).
export function filesOverCapText(count, max, dropped = false) {
  if (dropped) return `clipboard: more files and folders were dropped than the ${max} one copy may hold; not sent`;
  return `clipboard: ${count} files is more than the ${max} one copy may hold; not sent`;
}

/// Windows' FILETIME for a JS time: 100 ns units since 1601-01-01, what a
/// file descriptor's write time carries.
export function fileTimeOf(ms) {
  if (!Number.isFinite(ms)) return undefined;
  return (ms + 11_644_473_600_000) * 10_000;
}

/// A JS time for Windows' FILETIME, `fileTimeOf`'s inverse: what a remote
/// file's write time says, in ms since 1970; `undefined` for what is not a
/// time.
export function msOfFileTime(fileTime) {
  if (typeof fileTime !== 'number' || !Number.isFinite(fileTime)) return undefined;
  return fileTime / 10_000 - 11_644_473_600_000;
}

// ── A zip of the files brought here ───────────────────────────────────────
// docs/design/2026-10-24-one-clipboard-box.md, 5: several files, or any
// folder, copied on the remote desktop come here as one zip, PKWARE's
// APPNOTE.TXT 6.3.10.

/// CRC-32's tables (APPNOTE 4.4.7: ISO 3309's polynomial, reflected as
/// 0xEDB88320): the byte table first, then the seven of slicing by 8
/// (Kounavis and Berry, "Novel Table Lookup-Based Algorithms for
/// High-Performance CRC Generation", IEEE Transactions on Computers 57(11),
/// 2008), table k holding the CRC of a byte followed by k zero bytes, so
/// eight bytes go through eight lookups at once instead of eight in turn.
const CRC_TABLES = (() => {
  const tables = new Uint32Array(8 * 256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xEDB88320 ^ (c >>> 1) : c >>> 1;
    tables[n] = c >>> 0;
  }
  for (let k = 1; k < 8; k++) {
    for (let n = 0; n < 256; n++) {
      const before = tables[(k - 1) * 256 + n];
      tables[k * 256 + n] = (before >>> 8) ^ tables[before & 0xFF];
    }
  }
  return tables;
})();

/// Whether this host's typed arrays read a word's bytes low byte first:
/// element reads follow the host's byte order (ECMA-262, GetValueFromBuffer,
/// with the agent's [[LittleEndian]]), and crc32's word path assumes it.
const LITTLE_ENDIAN = new Uint8Array(new Uint32Array([1]).buffer)[0] === 1;

/// The CRC-32 of `bytes`, continuing `crc`, the CRC of what came before
/// them (0 for nothing), so a file's is reckoned a range at a time as its
/// ranges come rather than all at once when the last does. Eight bytes at a
/// time by slicing by 8, read as two aligned words on a little-endian host
/// (the bytes up to the first word boundary, and the tail, one at a time),
/// and byte by byte anywhere else: 1,419 MiB/s against the byte table's 391
/// in node 26 on testhost (tools/crc32_bench.mjs, 2026-10-25), so a zip of a
/// local copy is no longer bound by its checksum.
export function crc32(bytes, crc = 0) {
  const T = CRC_TABLES;
  let c = (crc ^ 0xFFFFFFFF) >>> 0;
  const n = bytes.length;
  let i = 0;
  if (LITTLE_ENDIAN && n >= 8) {
    for (; (bytes.byteOffset + i) % 4 !== 0; i++) c = T[(c ^ bytes[i]) & 0xFF] ^ (c >>> 8);
    const words = new Uint32Array(bytes.buffer, bytes.byteOffset + i, (n - i) >>> 2);
    let w = 0;
    for (; w + 2 <= words.length; w += 2) {
      const one = (c ^ words[w]) >>> 0;
      const two = words[w + 1];
      c = (T[1792 + (one & 0xFF)] ^ T[1536 + ((one >>> 8) & 0xFF)] ^ T[1280 + ((one >>> 16) & 0xFF)] ^ T[1024 + (one >>> 24)]
        ^ T[768 + (two & 0xFF)] ^ T[512 + ((two >>> 8) & 0xFF)] ^ T[256 + ((two >>> 16) & 0xFF)] ^ T[two >>> 24]) >>> 0;
    }
    i += w * 4;
  }
  for (; i < n; i++) c = T[(c ^ bytes[i]) & 0xFF] ^ (c >>> 8);
  return (c ^ 0xFFFFFFFF) >>> 0;
}

/// A time as MS-DOS's date and time (APPNOTE 4.4.6), local as DOS time is:
/// the seconds halved, and held to 1980..2107, the years it can say.
function dosDateTime(ms) {
  const d = new Date(ms);
  const year = d.getFullYear();
  if (!Number.isFinite(year) || year < 1980) return { date: (1 << 5) | 1, time: 0 };
  if (year > 2107) return { date: (127 << 9) | (12 << 5) | 31, time: (23 << 11) | (59 << 5) | 29 };
  return {
    date: ((year - 1980) << 9) | ((d.getMonth() + 1) << 5) | d.getDate(),
    time: (d.getHours() << 11) | (d.getMinutes() << 5) | Math.floor(d.getSeconds() / 2),
  };
}

/// Whether `part` is one part of a path as core validates them: a name,
/// never empty, a dot or two, or holding a separator, so the names joined
/// with '/' cannot leave the folder the zip is unpacked into.
function zipPart(part) {
  return typeof part === 'string' && part !== '' && part !== '.' && part !== '..' && !/[/\\]/.test(part);
}

/// An entry's name and time as every zip here writes them: its path's
/// parts joined with '/', a folder's ending '/' (4.3.8), in UTF-8; its
/// `modified`, a FILETIME, as DOS time (4.4.6), else `now` (ms), the time
/// it was brought. Null for a path whose parts are not names, or a name
/// past the 65,535 bytes its length field says.
function zipEntryName(entry, now) {
  const path = entry && Array.isArray(entry.path) ? entry.path : [];
  if (!path.length || !path.every(zipPart)) return null;
  const directory = entry.directory === true;
  const name = new TextEncoder().encode(path.join('/') + (directory ? '/' : ''));
  if (name.length > 0xFFFF) return null;
  const at = msOfFileTime(entry.modified);
  return { name, directory, ...dosDateTime(at === undefined ? now : at) };
}

/// The most a zip's 4-byte size and offset fields and its 2-byte entry
/// counts say, each value itself the sign that ZIP64 holds the real one
/// (APPNOTE 4.4.1.4, 4.5.3).
const ZIP32_MAX = 0xFFFFFFFF;
const ZIP16_MAX = 0xFFFF;

/// A Zip64 extended information extra field (4.5.3): header ID 0x0001 and
/// `values`, each 8 bytes, in the order the field fixes (original size,
/// compressed size, local header offset).
function zip64Extra(values) {
  const extra = new Uint8Array(4 + 8 * values.length);
  const v = new DataView(extra.buffer);
  v.setUint16(0, 0x0001, true);
  v.setUint16(2, 8 * values.length, true);
  values.forEach((n, i) => v.setBigUint64(4 + 8 * i, BigInt(n), true));
  return extra;
}

/// The local file header (4.3.7) of `e`, an entry as zipEntryName gives it
/// with its `needed`, `flags`, `crc` and `size`, followed by `extra`.
function zipLocalHeader(e, extra = new Uint8Array(0)) {
  const local = new Uint8Array(30 + e.name.length + extra.length);
  const v = new DataView(local.buffer);
  v.setUint32(0, 0x04034b50, true);
  zipFields(v, 4, e);
  v.setUint16(28, extra.length, true);
  local.set(e.name, 30);
  local.set(extra, 30 + e.name.length);
  return local;
}

/// The central directory header (4.3.12) of `e`, as zipLocalHeader takes
/// it, with its `offset`: made by 6.3 (this APPNOTE) on MS-DOS (4.4.2),
/// whose attributes the external field holds, 0x10 marking a folder
/// (4.4.15). A size or offset that its 4 bytes cannot say is written
/// 0xFFFFFFFF, with a Zip64 extended information extra field holding the
/// ones that are.
function zipCentralHeader(e) {
  const big = e.size >= ZIP32_MAX;
  const far = e.offset >= ZIP32_MAX;
  const extra = big || far ? zip64Extra([...(big ? [e.size, e.size] : []), ...(far ? [e.offset] : [])]) : new Uint8Array(0);
  const header = new Uint8Array(46 + e.name.length + extra.length);
  const v = new DataView(header.buffer);
  v.setUint32(0, 0x02014b50, true);
  v.setUint16(4, 63, true);
  zipFields(v, 6, big ? { ...e, size: ZIP32_MAX } : e);
  v.setUint16(30, extra.length, true);
  v.setUint32(38, e.directory ? 0x10 : 0, true);
  v.setUint32(42, far ? ZIP32_MAX : e.offset, true);
  header.set(e.name, 46);
  header.set(extra, 46 + e.name.length);
  return header;
}

/// The central directory of `records` (zipCentralHeader's), starting at
/// `offset`, and the end of central directory record after it (4.3.16),
/// as one array: with as many entries as its 2 bytes cannot count, or a
/// size or offset its 4 bytes cannot say, the ZIP64 end of central
/// directory record (4.3.14) and its locator (4.3.15) before it, and each
/// field that cannot hold its value written -1 (4.4.1.4).
function zipDirectory(records, offset) {
  const headers = records.map(zipCentralHeader);
  const size = headers.reduce((sum, h) => sum + h.length, 0);
  const count = records.length;
  const zip64 = count >= ZIP16_MAX || size >= ZIP32_MAX || offset >= ZIP32_MAX;
  const out = new Uint8Array(size + (zip64 ? 56 + 20 : 0) + 22);
  const v = new DataView(out.buffer);
  let at = 0;
  for (const h of headers) { out.set(h, at); at += h.length; }
  if (zip64) {
    v.setUint32(at, 0x06064b50, true);
    // The record's size after this field: its 56 bytes less the 12 before.
    v.setBigUint64(at + 4, 44n, true);
    v.setUint16(at + 12, 63, true);
    v.setUint16(at + 14, 45, true);
    v.setBigUint64(at + 24, BigInt(count), true);
    v.setBigUint64(at + 32, BigInt(count), true);
    v.setBigUint64(at + 40, BigInt(size), true);
    v.setBigUint64(at + 48, BigInt(offset), true);
    v.setUint32(at + 56, 0x07064b50, true);
    v.setBigUint64(at + 64, BigInt(offset + size), true);
    v.setUint32(at + 72, 1, true);
    at += 76;
  }
  v.setUint32(at, 0x06054b50, true);
  v.setUint16(at + 8, Math.min(count, ZIP16_MAX), true);
  v.setUint16(at + 10, Math.min(count, ZIP16_MAX), true);
  v.setUint32(at + 12, Math.min(size, ZIP32_MAX), true);
  v.setUint32(at + 16, Math.min(offset, ZIP32_MAX), true);
  return out;
}

/// A zip of `entries`, stored (APPNOTE 4.4.5, method 0: the bytes have
/// already crossed the network, so compressing them here would only cost
/// time), as the parts of a Blob: each entry's local file header (4.3.7)
/// followed by its data, then the central directory (4.3.12) and the end
/// of central directory record (4.3.16), the data the entries' own chunks,
/// so no second copy of it is made. An entry is `{ path, directory,
/// modified, chunks | bytes, crc }`, its name and time as zipEntryName
/// writes them; `crc` its CRC-32 where the caller reckoned it as the data
/// came (`crc32`), else reckoned here. No ZIP64: null for more than 65,535
/// entries or 4 GiB, which a copy of at most MAX_CLIPBOARD_FILES entries
/// and MAX_DOWNLOAD_HELD_BYTES never reaches, and for a path whose parts
/// are not names.
export function zipStored(entries, now) {
  const list = Array.isArray(entries) ? entries : [];
  if (list.length > 0xFFFF) return null;
  const parts = [];
  const records = [];
  let offset = 0;
  for (const entry of list) {
    const e = zipEntryName(entry, now);
    if (!e) return null;
    const chunks = e.directory ? [] : entry.bytes instanceof Uint8Array ? [entry.bytes] : Array.isArray(entry.chunks) ? entry.chunks : [];
    const size = chunks.reduce((sum, c) => sum + c.length, 0);
    if (offset + 30 + e.name.length + size > ZIP32_MAX) return null;
    let crc = 0;
    if (!e.directory && Number.isInteger(entry.crc)) crc = entry.crc >>> 0;
    else for (const c of chunks) crc = crc32(c, crc);
    // 4.4.3.2: 2.0 to extract a folder, 1.0 a stored file.
    const fields = { ...e, needed: e.directory ? 20 : 10, flags: 0x0800, crc, size };
    const local = zipLocalHeader(fields);
    parts.push(local, ...chunks);
    records.push({ ...fields, offset });
    offset += local.length + size;
  }
  const tail = zipDirectory(records, offset);
  if (offset + tail.length > ZIP32_MAX) return null;
  parts.push(tail);
  return parts;
}

/// The fields a local header and a central directory header share, from
/// version needed to extract on, at `at` of `v`: stored, its general
/// purpose `flags` (bit 11 for its UTF-8 name, 4.4.4), no extra field (and
/// in the central one no comment, disk 0, no internal attributes), which
/// a header with one sets after.
function zipFields(v, at, { needed, flags, time, date, crc, size, name }) {
  v.setUint16(at, needed, true);
  v.setUint16(at + 2, flags, true);
  v.setUint16(at + 4, 0, true);
  v.setUint16(at + 6, time, true);
  v.setUint16(at + 8, date, true);
  v.setUint32(at + 10, crc, true);
  v.setUint32(at + 14, size, true);
  v.setUint32(at + 18, size, true);
  v.setUint16(at + 22, name.length, true);
}

/// A data descriptor (4.3.9) for a file of `size` bytes and CRC `crc`,
/// with its signature (4.3.9.3, which readers expect), its sizes 8 bytes
/// where the local header said ZIP64 (`zip64`, 4.3.9.2).
function zipDescriptor(crc, size, zip64) {
  const d = new Uint8Array(zip64 ? 24 : 16);
  const v = new DataView(d.buffer);
  v.setUint32(0, 0x08074b50, true);
  v.setUint32(4, crc, true);
  if (zip64) {
    v.setBigUint64(8, BigInt(size), true);
    v.setBigUint64(16, BigInt(size), true);
  } else {
    v.setUint32(8, size, true);
    v.setUint32(12, size, true);
  }
  return d;
}

/// A zip of `entries` written as their data comes, for a streamed Save
/// (docs/design/2026-10-24-large-files-stream-to-disk.md, 2): an async
/// generator of its chunks, each entry's local header, its data's own
/// chunks as `data` (an iterable, async or not) yields them, and then the
/// central directory and the end records, all through zipStored's writers.
/// A file's CRC is known only after its data, so its local header sets
/// general purpose bit 3 and a data descriptor follows the data (4.3.9,
/// 4.4.4). ZIP64 (4.5.3) where a field cannot hold its value: a file
/// whose `size`, given before its data, passes 4 GiB less a byte has
/// sizes 0xFFFFFFFF and a ZIP64 extra field in its local header and an
/// 8-byte descriptor; an entry whose offset passes it, a ZIP64 field in
/// the directory; 65,535 entries, or a directory past it, the ZIP64 end
/// records (4.3.14, 4.3.15). An entry is `{ path, directory, modified,
/// size, data }`, its name and time as zipEntryName writes them. Throws
/// for a path whose parts are not names, and for a file that passes 4 GiB
/// less a byte whose size did not say so, as its header cannot then say it.
export async function* zipStream(entries, now) {
  const records = [];
  let offset = 0;
  for (const entry of Array.isArray(entries) ? entries : []) {
    const e = zipEntryName(entry, now);
    if (!e) throw new Error('zipStream: an entry whose path is not names');
    const far = offset >= ZIP32_MAX;
    if (e.directory) {
      const fields = { ...e, needed: far ? 45 : 20, flags: 0x0800, crc: 0, size: 0 };
      const local = zipLocalHeader(fields);
      records.push({ ...fields, offset });
      offset += local.length;
      yield local;
      continue;
    }
    const zip64 = Number.isSafeInteger(entry.size) && entry.size >= ZIP32_MAX;
    // 4.4.3.2: 1.0 a stored file, 4.5 one with ZIP64 fields.
    const fields = { ...e, needed: zip64 || far ? 45 : 10, flags: 0x0808, crc: 0, size: zip64 ? ZIP32_MAX : 0 };
    const local = zipLocalHeader(fields, zip64 ? zip64Extra([0, 0]) : undefined);
    const at = offset;
    offset += local.length;
    yield local;
    let crc = 0;
    let size = 0;
    for await (const chunk of entry.data || []) {
      // Reckoned before the chunk goes, since a page hands its buffer on.
      crc = crc32(chunk, crc);
      size += chunk.length;
      if (!zip64 && size >= ZIP32_MAX) throw new Error('zipStream: a file past 4 GiB whose size did not say so');
      offset += chunk.length;
      yield chunk;
    }
    const descriptor = zipDescriptor(crc, size, zip64);
    offset += descriptor.length;
    yield descriptor;
    records.push({ ...fields, crc, size, offset: at });
  }
  yield zipDirectory(records, offset);
}

// ── A tar of the files brought here ───────────────────────────────────────
// docs/design/2026-10-24-file-transfer-settings.md, 7: the archive for
// Linux and macOS tools, POSIX.1-2017's pax interchange format (XCU pax,
// "pax Interchange Format"), which is ustar with extended headers. Its
// permissions are made up, 0644 and 0755, since a file descriptor
// (MS-RDPECLIP 2.2.5.2.3.1) carries Windows attributes and no mode.

/// The most a ustar header's size says: eleven octal digits.
const TAR_MAX_SIZE = 8 ** 11 - 1;

/// `text`, all of it printable ASCII, into `block` at `at`, NUL-padded to
/// the field's `length` by the block's own zeros.
function tarText(block, at, text) {
  for (let i = 0; i < text.length; i++) block[at + i] = text.charCodeAt(i);
}

/// `n` in octal, `length - 1` digits and a NUL, as ustar's numbers are.
function tarOctal(block, at, length, n) {
  tarText(block, at, Math.max(0, Math.floor(n)).toString(8).padStart(length - 1, '0'));
}

/// A name of an entry's path as ustar's 100-byte field can hold it, in the
/// header a pax path stands beside: printable ASCII, anything else '_',
/// cut to 100 bytes, a folder's still ending '/'.
function tarStandIn(name, directory) {
  const ascii = name.replace(/[^\x20-\x7e]/g, '_');
  if (ascii.length <= 100) return ascii;
  return directory ? ascii.slice(0, 99) + '/' : ascii.slice(0, 100);
}

/// One ustar header (XCU pax, "ustar Interchange Format"): `name`, `mode`,
/// `size` and `mtime` (seconds), typeflag `type`, owned by uid and gid 0,
/// magic "ustar\0" and version "00", its checksum the header's bytes
/// summed with the checksum field taken as spaces, written as six octal
/// digits, a NUL and a space.
function tarHeader({ name, mode, size, mtime, type }) {
  const block = new Uint8Array(512);
  tarText(block, 0, name);
  tarOctal(block, 100, 8, mode);
  tarOctal(block, 108, 8, 0);
  tarOctal(block, 116, 8, 0);
  tarOctal(block, 124, 12, size);
  tarOctal(block, 136, 12, mtime);
  tarText(block, 148, '        ');
  tarText(block, 156, type);
  tarText(block, 257, 'ustar');
  tarText(block, 263, '00');
  tarOctal(block, 329, 8, 0);
  tarOctal(block, 337, 8, 0);
  const sum = block.reduce((s, b) => s + b, 0);
  tarText(block, 148, sum.toString(8).padStart(6, '0'));
  block[154] = 0;
  block[155] = 32;
  return block;
}

/// A pax extended header's record, "%d %s=%s\n" (XCU pax, "pax Extended
/// Header"), its length the whole record's in decimal, its own digits
/// included, `value` the bytes as they are.
function paxRecord(key, value) {
  const base = 1 + key.length + 1 + value.length + 1;
  let length = base + String(base).length;
  while (base + String(length).length !== length) length = base + String(length).length;
  const head = new TextEncoder().encode(`${length} ${key}=`);
  const record = new Uint8Array(length);
  record.set(head, 0);
  record.set(value, head.length);
  record[length - 1] = 10;
  return record;
}

/// The zeros that pad `size` bytes of data to a whole 512-byte block.
function tarPadding(size) {
  return new Uint8Array((512 - (size % 512)) % 512);
}

/// An entry's name and time as every tar here writes them: its path's
/// parts joined with '/', a folder's ending '/', and `mtime` its
/// `modified`, a FILETIME, in seconds, else `now` (ms), the time it was
/// brought, held to what ustar's field says. Null for a path whose parts
/// are not names, as zipEntryName's.
function tarEntryName(entry, now) {
  const path = entry && Array.isArray(entry.path) ? entry.path : [];
  if (!path.length || !path.every(zipPart)) return null;
  const directory = entry.directory === true;
  const at = msOfFileTime(entry.modified);
  const mtime = Math.min(TAR_MAX_SIZE, Math.max(0, Math.floor((at === undefined ? now : at) / 1000)));
  return { name: path.join('/') + (directory ? '/' : ''), directory, mtime };
}

/// The headers before one tar entry's data, `t` as tarEntryName gives it
/// and `size` its data's bytes: a folder typeflag 5, mode 0755, a file
/// typeflag 0, mode 0644. A name over ustar's 100 bytes, or not printable
/// ASCII, goes as a pax extended header before it (typeflag x) carrying
/// `path` in UTF-8, the header's own name an ASCII stand-in; a size past
/// the 8 GiB ustar's eleven octal digits say goes there too as `size`,
/// the ustar field 0, as a reader takes the record's over the field's
/// (XCU pax, "pax Extended Header").
function tarHeaders(t, size) {
  const encoder = new TextEncoder();
  const utf8 = encoder.encode(t.name);
  const standIn = tarStandIn(t.name, t.directory);
  const records = [];
  if (utf8.length > 100 || standIn !== t.name) records.push(paxRecord('path', utf8));
  if (size > TAR_MAX_SIZE) records.push(paxRecord('size', encoder.encode(String(size))));
  const parts = [];
  if (records.length) {
    const record = new Uint8Array(records.reduce((sum, r) => sum + r.length, 0));
    records.reduce((at, r) => { record.set(r, at); return at + r.length; }, 0);
    const paxName = tarStandIn('PaxHeaders/' + t.name.replace(/\/$/, ''), false);
    parts.push(tarHeader({ name: paxName, mode: 0o644, size: record.length, mtime: t.mtime, type: 'x' }), record, tarPadding(record.length));
  }
  parts.push(tarHeader({
    name: standIn, mode: t.directory ? 0o755 : 0o644, size: size > TAR_MAX_SIZE ? 0 : size, mtime: t.mtime, type: t.directory ? '5' : '0',
  }));
  return parts;
}

/// A tar of `entries`, as the parts of a Blob, in POSIX.1-2017's pax
/// interchange format: each entry its headers (tarHeaders) followed by its
/// data, its data's own chunks, so no second copy of it is made, padded to
/// 512 bytes, and the archive ended by two zero blocks. An entry is as
/// zipStored takes it, `{ path, directory, modified, chunks | bytes }`, its
/// name and time as tarEntryName writes them. Null for a path whose parts
/// are not names, as zipStored's, and for a file past the 8 GiB a ustar
/// size can say, which a copy of MAX_DOWNLOAD_HELD_BYTES never reaches.
export function tarStored(entries, now) {
  const list = Array.isArray(entries) ? entries : [];
  const parts = [];
  for (const entry of list) {
    const t = tarEntryName(entry, now);
    if (!t) return null;
    const chunks = t.directory ? [] : entry.bytes instanceof Uint8Array ? [entry.bytes] : Array.isArray(entry.chunks) ? entry.chunks : [];
    const size = chunks.reduce((sum, c) => sum + c.length, 0);
    if (size > TAR_MAX_SIZE) return null;
    parts.push(...tarHeaders(t, size), ...chunks);
    if (size % 512) parts.push(tarPadding(size));
  }
  parts.push(new Uint8Array(1024));
  return parts;
}

/// A tar of `entries` written as their data comes, for a streamed Save
/// (docs/design/2026-10-24-large-files-stream-to-disk.md, 2): an async
/// generator of its chunks, the same bytes tarStored writes, each entry's
/// headers (tarHeaders, one chunk) before its data's own chunks as `data`
/// (an iterable, async or not) yields them, its padding after, and two
/// zero blocks at the end. A ustar header says its entry's size before
/// the data, so an entry is `{ path, directory, modified, size, data }`
/// with its `size` known; past 8 GiB it is a pax size record. Throws for a
/// path whose parts are not names, and for a file whose data is not of its
/// size, which would put every header after it out of place.
export async function* tarStream(entries, now) {
  for (const entry of Array.isArray(entries) ? entries : []) {
    const t = tarEntryName(entry, now);
    if (!t) throw new Error('tarStream: an entry whose path is not names');
    const size = t.directory ? 0 : entry.size;
    if (!Number.isSafeInteger(size) || size < 0) throw new Error('tarStream: a file whose size is not known');
    const headers = tarHeaders(t, size);
    const head = new Uint8Array(headers.reduce((sum, h) => sum + h.length, 0));
    headers.reduce((at, h) => { head.set(h, at); return at + h.length; }, 0);
    yield head;
    let got = 0;
    if (!t.directory) {
      for await (const chunk of entry.data || []) {
        got += chunk.length;
        if (got > size) throw new Error('tarStream: a file longer than its size');
        yield chunk;
      }
    }
    if (got !== size) throw new Error('tarStream: a file shorter than its size');
    if (size % 512) yield tarPadding(size);
  }
  yield new Uint8Array(1024);
}

/// The files and folders of a drop, `DataTransfer.items`, each folder walked
/// (`webkitGetAsEntry`, File and Directory Entries API), at most `max` and
/// one more, which `offerFiles` refuses naming no count, since a walk cut
/// short counts only that far (filesOverCapText). Every item's entry
/// or File is taken before the first await, while the drop event still
/// dispatches: after it the drag data store is protected (HTML 6.11.3), and
/// Chromium's items then read null, so a walk that read them in turn took
/// the first item alone.
export async function dropEntries(items, max) {
  const roots = [];
  for (const item of Array.from(items || [])) {
    if (!item || item.kind !== 'file') continue;
    const entry = typeof item.webkitGetAsEntry === 'function' ? item.webkitGetAsEntry() : null;
    const file = !entry && typeof item.getAsFile === 'function' ? item.getAsFile() : null;
    if (entry || file) roots.push({ entry, file });
  }
  const out = [];
  const walk = async (entry, parts) => {
    if (out.length > max) return;
    if (entry.isFile) {
      const file = await new Promise((resolve, reject) => entry.file(resolve, reject));
      out.push({ path: parts, file, directory: false });
    } else if (entry.isDirectory) {
      out.push({ path: parts, file: null, directory: true });
      const reader = entry.createReader();
      for (;;) {
        const batch = await new Promise((resolve, reject) => reader.readEntries(resolve, reject));
        if (!batch.length) break;
        for (const child of batch) await walk(child, [...parts, child.name]);
      }
    }
  };
  for (const { entry, file } of roots) {
    if (entry) await walk(entry, [entry.name]);
    else if (out.length <= max) out.push({ path: [file.name], file, directory: false });
  }
  return out;
}

// ── A drop pastes ──────────────────────────────────────────────────────────
// docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 1.

/// Whether a drop on the stage is offered, which then pastes: in a login
/// that got the channel (`channel` exactly true, as clipboardChannelReport
/// says it), while the direction lets this computer's copies go out. Paused
/// lets nothing go, whatever it resumes.
export function dropSends(state) {
  const s = state && typeof state === 'object' ? state : {};
  return s.channel === true && clipboardToRemote(s.direction);
}

/// The drop overlay's words, from the session's clipboard (`asked`,
/// `channel`, `direction`, as `clipboardStateLine` reads them): `{ title,
/// line }`. Where `dropSends`, the title says where a drop pastes, the
/// remote window with the keyboard focus, since RDP names no window under
/// the pointer, and the line what Shift does (`dropClicks`;
/// docs/design/2026-10-23-files-made-clear.md, 1), by its effect rather
/// than the click it makes (docs/design/2026-10-24-one-clipboard-box.md,
/// 1). Otherwise the title says why a drop does nothing, in the popover's
/// terms, and the line is empty.
export function dropHintText(state) {
  const s = state && typeof state === 'object' ? state : {};
  const nothing = (title) => ({ title, line: '' });
  if (dropSends(s)) {
    return { title: 'Drop to paste into the window you last clicked', line: 'Or hold Shift as you drop to paste into the window under the pointer' };
  }
  if (s.channel === true) {
    return nothing(s.direction === CLIPBOARD_PAUSED
      ? 'A drop does nothing while clipboard sharing is off for this session'
      : 'A drop does nothing while the clipboard is shared from the remote desktop only');
  }
  if (s.asked === true && s.channel === undefined) return nothing('A drop does nothing until sign-in finishes');
  if (s.asked === true && s.channel === false) return nothing('A drop does nothing, since the remote desktop offers no clipboard for this session');
  return nothing('A drop does nothing, since this connection does not share the clipboard');
}

/// Whether a drop clicks where it lands before its files are offered
/// (docs/design/2026-10-23-files-made-clear.md, 1), so the remote window
/// there takes the keyboard focus and the paste that follows: only with
/// Shift held as it lands (`shiftKey`, the drop event's, UI Events 5.3.1,
/// which DragEvent inherits from MouseEvent), since a click does whatever a
/// click on that spot does and the person asks for it by holding Shift;
/// only for a drop the page `takes` (`dropSends`, outside Use all screens,
/// with files); and only `onPicture`, since a point off the picture maps to
/// its edge, where the person aimed at nothing.
export function dropClicks(shiftKey, takes, onPicture) {
  return shiftKey === true && takes === true && onPicture === true;
}

/// The stage's drag, counted: `type` is the event's (`dragenter`,
/// `dragover`, `dragleave`, `drop`, `dragend`), or the page's `blur` or
/// `end` (the session's), and `files` whether its `dataTransfer.types`
/// holds `Files`. Every dragenter and dragleave that reaches the stage is
/// counted, its children's included, since one fires for each element the
/// pointer crosses (HTML 6.11.5) and the child's dragenter comes before the
/// parent's dragleave; the drag is over the stage while the count is above
/// none. A drag with the operation `none` ends in a dragleave rather than a
/// drop, which the count takes too. `shown` is whether the overlay shows:
/// over the stage, with files. No state and no type is nothing dragged.
export function dragOverStage(state, type, files) {
  const s = state && typeof state === 'object' && Number.isInteger(state.count) ? state : { count: 0, files: false };
  let next;
  if (type === 'dragenter') next = { count: s.count + 1, files: files === true };
  else if (type === 'dragover') next = { count: Math.max(1, s.count), files: files === true };
  else if (type === 'dragleave') {
    const count = Math.max(0, s.count - 1);
    next = { count, files: count > 0 && s.files === true };
  } else next = { count: 0, files: false };
  return { ...next, shown: next.count > 0 && next.files };
}

/// The stage's drop operation while something is dragged over it (HTML
/// 6.11.5, `dropEffect`): `copy` only where a drop is `taken` (the page's
/// stageTakesDrop) and the drag carries `files`; `none` otherwise, so the
/// browser fires no drop and reports the drag's end as `none`, and a row
/// of the clipboard box dragged and dropped back on the page is not taken
/// for one that landed in a folder (docs/design/2026-10-24-file-transfer-settings.md,
/// amended 2026-10-25: Chrome reported `copy` for any drag the stage
/// accepted, and the copy was cleared).
export function stageDropEffect(taken, files) {
  return taken === true && files === true ? 'copy' : 'none';
}

/// How long a drop waits for the server's answer to its Format List before
/// it gives the paste up: core's `CLIPBOARD_REQUEST_TIMEOUT`, its patience
/// with the server's other clipboard answers.
export const DROP_ANSWER_MS = 5000;

/// The drop's paste: Left Ctrl and V pressed, then V and Ctrl let go, as
/// the key table has them (`key_down` and `key_up` take the same flags).
/// Ctrl and V on macOS too, since the remote desktop is GNOME's.
export const DROP_PASTE_KEYS = Object.freeze([
  ['ControlLeft', true], ['KeyV', true], ['KeyV', false], ['ControlLeft', false],
].map(([code, down]) => Object.freeze({ down, ...codeToRdp(code) })));

/// The drop's paste for this computer's keyboard layout (`layout`, the
/// `KeyboardLayoutMap` of `navigator.keyboard.getLayoutMap()`, Keyboard Map
/// 3, or nothing where the browser has none): Ctrl and the key that types v
/// here, since the page sends physical keys and the person's own Ctrl+V
/// reaches the remote desktop as that key. `DROP_PASTE_KEYS`, with KeyV,
/// where the layout says nothing usable.
export function dropPasteKeys(layout) {
  let code = null;
  if (layout && typeof layout.forEach === 'function') {
    layout.forEach((value, key) => { if (code === null && value === 'v') code = key; });
  }
  const v = code && codeToRdp(code);
  if (!v || code === 'KeyV') return DROP_PASTE_KEYS;
  const ctrl = codeToRdp('ControlLeft');
  return [{ down: true, ...ctrl }, { down: true, ...v }, { down: false, ...v }, { down: false, ...ctrl }];
}

/// The bar's notices for a drop that did not paste: the server refused its
/// list (CB_RESPONSE_FAIL), or did not answer within `DROP_ANSWER_MS`, or
/// core would not offer the list (a file of 4 GiB or more, a name it cannot
/// send), which comes back as an empty offer no other line explains.
export const DROP_REFUSED = 'The remote desktop refused the dropped files';
export const DROP_NO_ANSWER = 'The remote desktop did not answer, so nothing was pasted';
export const DROP_UNSENDABLE = 'The dropped files cannot be sent to the remote desktop';
/// The bar's line for a drop whose offer the remote desktop's clipboard
/// dropped by starting over (a second Monitor Ready, core's
/// `offer-dropped`; Q2-10 in docs/audit/2026-11-06-release-review/).
export const DROP_RESTARTED = 'The remote desktop restarted its clipboard, so nothing was pasted';

/// The status line for pasted files the wasm built no offer of
/// (`share_clipboard_files` answering false: a file of 4 GiB or more, or a
/// name the remote desktop cannot take, by core's one rule): neither the
/// offer nor V went (R2-09 in docs/audit/2026-11-06-release-review/).
export const PASTE_FILES_UNSENDABLE = 'clipboard: the pasted files cannot be sent to the remote desktop; not pasted';

/// Whether a drop's paste goes now (design, 1): given the drop waiting,
/// `pending` (`{ seq, since }`, the offer remoteClip numbered and when the
/// wait began, or null), `event` as remoteClip took it or the page's `{
/// kind: 'tick' }` (its timer), `settled`, what remoteClip says the event
/// settled (null for a tick), and `now` in ms. Answers `{ pending, act }`,
/// `act` one of:
/// - `wait`, with `dueIn`, the ms until the wait runs out, for the page's
///   timer. A drop's own offering (`drop: true`) starts it, and its offer
///   sent starts it over. Another offer's outcome or answer is not the
///   drop's.
/// - `paste`: the server took the drop's Format List (CB_RESPONSE_OK,
///   MS-RDPECLIP 2.2.3.2), and the page presses `DROP_PASTE_KEYS`.
/// - `cancel`, with `notice` for a refusal (`DROP_REFUSED`), no answer in
///   time (`DROP_NO_ANSWER`) or a list core would not offer, its outcome
///   `empty` (`DROP_UNSENDABLE`), or the remote clipboard started over,
///   dropping the offer (`offer-dropped`, `DROP_RESTARTED`), the four the
///   bar says. Its offer not
///   sent otherwise (its outcome's own line says why), a newer offer, a
///   remote copy, a redirect or the session's end cancel it with nothing
///   said.
/// - `none`: no drop waits.
export function dropPaste(pending, event, settled, now) {
  const kind = event && typeof event === 'object' ? event.kind : undefined;
  const s = settled && typeof settled === 'object' ? settled : null;
  const wait = (p) => ({ pending: p, act: 'wait', dueIn: Math.max(0, p.since + DROP_ANSWER_MS - now) });
  if (kind === 'offering' && event.drop === true && s && s.offered) return wait({ seq: s.seq, since: now });
  if (!pending) return { pending: null, act: 'none' };
  const cancel = (notice) => (notice ? { pending: null, act: 'cancel', notice } : { pending: null, act: 'cancel' });
  const own = s !== null && s.seq === pending.seq;
  switch (kind) {
    case 'offering':
      return own ? wait(pending) : cancel();
    case 'offer':
      if (!own) return wait(pending);
      if (s.sent) return wait({ ...pending, since: now });
      return cancel(event.outcome === 'empty' ? DROP_UNSENDABLE : undefined);
    case 'offer-answered':
      if (!own) return wait(pending);
      return s.ok ? { pending: null, act: 'paste' } : cancel(DROP_REFUSED);
    case 'offer-dropped':
      return cancel(DROP_RESTARTED);
    case 'remote-copy':
    case 'redirect':
    case 'end':
      return cancel();
    case 'tick':
      return now - pending.since >= DROP_ANSWER_MS ? cancel(DROP_NO_ANSWER) : wait(pending);
    default:
      return wait(pending);
  }
}

// ── What is on the remote clipboard ─────────────────────────────────────────
// docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 2.

/// A surrogate pair: a high half followed by a low one (ECMAScript 6.1.4).
const SURROGATE_PAIRS = /[\uD800-\uDBFF][\uDC00-\uDFFF]/g;

/// A text's length in characters (code points), the one thing of it the
/// record keeps: its UTF-16 units with each surrogate pair counted once,
/// which is what walking the text a character at a time counts. By the regular
/// expression engine and not a loop here: a loop of JavaScript over a
/// megabyte runs once a paste, so never fast, and the walk held the page
/// 15 ms for it (docs/design/2026-11-23-a-paste-in-slices.md, 4).
function characters(text) {
  return text.replace(SURROGATE_PAIRS, '_').length;
}

/// A file list as the record keeps it: each entry's path and whether it is
/// a folder, which is what the popover names.
function fileList(files) {
  return (Array.isArray(files) ? files : []).map((f) => ({
    path: f && Array.isArray(f.path) ? f.path.filter((p) => typeof p === 'string') : [],
    directory: Boolean(f && f.directory === true),
  }));
}

/// What an offer of this computer's holds: a text's length, an image's
/// size, files' names; a clear's, the empty text that leaves nothing to
/// paste (docs/design/2026-10-24-file-transfer-settings.md, 4), nothing.
/// A text the wasm takes in pieces (`large`) is not counted here, a pass
/// over megabytes in the paste event's own task: its size is the offer's
/// own report of its bytes, kept when it is sent (remoteClip's `offer`).
function offeredWhat(e) {
  if (e.clear === true) return { kind: 'empty' };
  if (e.large === true) return { kind: 'text' };
  if (typeof e.text === 'string') return { kind: 'text', chars: characters(e.text) };
  if (e.image && typeof e.image === 'object') {
    return e.image.width > 0 && e.image.height > 0
      ? { kind: 'image', width: e.image.width, height: e.image.height } : { kind: 'image' };
  }
  if (Array.isArray(e.files)) return { kind: 'files', files: fileList(e.files) };
  return { kind: 'other' };
}

/// The kind a server Format List holds, as the page names it: files win,
/// then an image (as core fetches an image before text), then text, then
/// what this client cannot read; a list of none is empty.
function listKind(e) {
  if (e.files === true) return 'files';
  if (e.image === true) return 'image';
  if (e.text === true) return 'text';
  return e.other === true ? 'other' : 'empty';
}

/// The page's record of what is on the remote clipboard, kept by one
/// reducer over the events that change it: `remoteClip()` is a fresh one,
/// and `remoteClip(record, event)` the record after `event`, which is
/// `onClipboard`'s or one of the page's:
/// - `{ kind: 'offering', text | image: { width, height } | files | clear:
///   true }`, the page handing the wasm an offer of this computer's, queued
///   until its outcome; a clear's (`clear_remote_clipboard`) leaves the
///   remote clipboard empty. A text is measured here and not kept.
/// - The wasm's `{ kind: 'offer', outcome }`, which settles the offers in
///   the order they went (one input queue): sent, its content is what the
///   remote clipboard holds, from this computer, and it is owed an answer;
///   still offered, the remote clipboard holds it already, from the offer
///   made before, which stays what is known and owed, nothing having been
///   sent (docs/design/2026-12-11-an-offer-sent-once.md).
/// - The wasm's `{ kind: 'offer-answered', ok }`, the server's Format List
///   Response (MS-RDPECLIP 2.2.3.2), which carries no id: core reports only
///   the answer that settles its latest offer, and forgets the answers owed
///   at a second Monitor Ready without a word, so it settles the latest
///   offer sent and every one owed before it. A refusal (CB_RESPONSE_FAIL,
///   or an OK for an offer core has forgotten) puts back what the remote
///   held before, unless something newer came.
/// - The wasm's `{ kind: 'remote-copy', text, image, files, other, intent }`,
///   every server Format List (2.2.3.1): copied on the remote desktop, its
///   kind, and whether it followed the person's own key or button (`intent`).
/// - A fetched `{ kind: 'text', text }` (its length), `{ kind: 'image',
///   width, height }` or `{ kind: 'files', files }` (their names).
/// - The wasm's `{ kind: 'offer-dropped' }`: the server's clipboard began
///   again (a second Monitor Ready, MS-RDPECLIP 2.2.2.2) and core dropped
///   the offer it held, whose answer never comes: nothing is owed, and
///   what the restarted clipboard holds is not known (Q2-10 in
///   docs/audit/2026-11-06-release-review/).
/// - `{ kind: 'redirect' }`: forgotten until the new login says, the old
///   login's answers never coming; offers queued go on in the new login.
/// - `{ kind: 'end' }`: the session's end, a fresh record.
/// `settled` is what the event did with an offer, for the drop's rule
/// (`dropPaste`): `{ seq, offered: true }`, `{ seq, sent }` or `{ seq, ok }`,
/// or null. `known` is null until something is known.
export function remoteClip(record, event) {
  const fresh = { known: null, queue: [], owed: [], next: 1, settled: null };
  const r = record && typeof record === 'object' && Array.isArray(record.queue) && Array.isArray(record.owed)
    && Number.isInteger(record.next) ? record : fresh;
  const e = event && typeof event === 'object' ? event : {};
  const same = { ...r, settled: null };
  switch (e.kind) {
    case 'offering': {
      const seq = r.next;
      return { ...r, queue: [...r.queue, { seq, what: offeredWhat(e) }], next: seq + 1, settled: { seq, offered: true } };
    }
    case 'offer': {
      if (!r.queue.length) return same;
      const [head, ...queue] = r.queue;
      if (e.outcome !== 'sent') return { ...r, queue, settled: { seq: head.seq, sent: false } };
      // A large text's size is what the wasm says it was on the wire.
      const sized = head.what.kind === 'text' && !Number.isInteger(head.what.chars) && Number.isInteger(e.bytes)
        ? { bytes: e.bytes } : {};
      return {
        ...r, queue, known: { ...head.what, ...sized, from: 'local', seq: head.seq },
        owed: [...r.owed, { seq: head.seq, before: r.known }], settled: { seq: head.seq, sent: true },
      };
    }
    case 'offer-answered': {
      if (!r.owed.length) return same;
      const last = r.owed[r.owed.length - 1];
      const ok = e.ok === true;
      const known = !ok && r.known && r.known.seq === last.seq ? last.before : r.known;
      return { ...r, owed: [], known, settled: { seq: last.seq, ok } };
    }
    case 'remote-copy':
      return { ...same, known: { from: 'remote', kind: listKind(e) } };
    case 'text':
      return typeof e.text === 'string' ? { ...same, known: { from: 'remote', kind: 'text', chars: characters(e.text) } } : same;
    case 'image':
      return {
        ...same,
        known: e.width > 0 && e.height > 0
          ? { from: 'remote', kind: 'image', width: e.width, height: e.height } : { from: 'remote', kind: 'image' },
      };
    case 'files':
      return { ...same, known: { from: 'remote', kind: 'files', files: fileList(e.files) } };
    case 'offer-dropped':
    case 'redirect':
      return { ...same, known: null, owed: [] };
    case 'end':
      return fresh;
    default:
      return same;
  }
}

/// Whether the remote desktop's clipboard holds a copy of the person's that
/// is newer than this computer's clipboard and never came here (R2-08 in
/// docs/audit/2026-11-06-release-review/): files, which no browser puts on
/// this computer's clipboard, a copy core did not bring here
/// (`not-copied`), or a text or an image that came but is not written here
/// yet, held for a gesture, which the paste chord is not (Q1-22). While it
/// does, a paste chord goes as plain keys and the remote desktop pastes its
/// own copy: offered, this computer's older clipboard replaced that copy and
/// was pasted instead. Core fetches a list only after the person's own key
/// or button (decision 8 of docs/design/2026-09-28-clipboard.md), so what it
/// fetched or could not copy is theirs, and grd's list at connect, which
/// nothing follows, is not; a list core says followed their key or button
/// (`intent`, whatever the direction, so a copy made with the mouse under
/// Only to the remote desktop, which core fetches nothing of, counts:
/// Q1-21) is theirs too, and so is a list within REMOTE_WRITE_TIMEOUT_MS of
/// the copy chord, its fetch in flight.
///
/// `remoteAhead()` is a fresh state and `remoteAhead(state, event)` the
/// state after `event`, which is onClipboard's (`remote-copy` with `at`,
/// the page's time of it, and `intent`; `files`, `not-copied`, `text`,
/// `image`, `offer`) or the page's: `copy-chord` with `at`; `written`, a
/// remote text or image written here, which ends a `text` or `image` not
/// followed by a newer copy; `local-copy`, a copy of the page's own or in
/// its fields, or one automatic mode heard of; `away`, the page losing the
/// focus, after which this computer's clipboard may be newer, but with
/// `automatic`, where Chrome reports such a copy by clipboardchange when
/// the page has the focus again, the chord alone is forgotten (Q2-01);
/// `redirect`; `end`. Its `ahead` says it.
export function remoteAhead(state, event) {
  const fresh = { ahead: false, chordAt: null, landing: false };
  const s = state && typeof state === 'object' && typeof state.ahead === 'boolean'
    && (state.chordAt === null || Number.isFinite(state.chordAt)) && typeof state.landing === 'boolean' ? state : fresh;
  const e = event && typeof event === 'object' ? event : {};
  const newer = { ahead: true, chordAt: null, landing: false };
  switch (e.kind) {
    case 'copy-chord':
      return Number.isFinite(e.at) ? { ...s, chordAt: e.at } : s;
    case 'remote-copy': {
      if (e.intent === true) return newer;
      const since = s.chordAt === null || !Number.isFinite(e.at) ? NaN : e.at - s.chordAt;
      return since >= 0 && since <= REMOTE_WRITE_TIMEOUT_MS ? newer : s;
    }
    case 'files':
    case 'not-copied':
      return newer;
    case 'text':
    case 'image':
      return { ...s, chordAt: null, landing: true };
    case 'written':
      return s.landing ? { ...s, ahead: false, landing: false } : s;
    case 'offer':
      return e.outcome === 'sent' ? { ...s, ahead: false } : s;
    case 'local-copy':
      return { ...s, ahead: false };
    case 'away':
      return e.automatic === true ? { ...s, chordAt: null } : fresh;
    case 'redirect':
    case 'end':
      return fresh;
    default:
      return s;
  }
}

/// What is on the remote clipboard (`remoteClip`'s record) in the one
/// sentence the clipboard popover says it in, what Ctrl+V on the remote
/// desktop would paste (docs/design/2026-10-24-one-clipboard-box.md, 2),
/// with no comma (docs/design/2026-10-24-file-transfer-settings.md, 1):
/// its kind, its size where the page knows it (characters of text, or a
/// large text of this computer's by its size on the wire, an
/// image's width × height, folders and files counted apart), then where it
/// came from, copied on the remote desktop or from this computer. "Nothing
/// yet" before anything is known, "Empty" for a list of no formats and
/// after a clear of ours. Never a text's characters and never a file's
/// name, which the box's row alone shows.
export function clipboardSummary(record) {
  const k = record && typeof record === 'object' ? record.known : null;
  if (!k || typeof k !== 'object') return 'Nothing yet';
  if (k.kind === 'empty') return 'Empty';
  const from = k.from === 'local' ? 'from this computer' : 'copied on the remote desktop';
  const count = (n, one, many) => `${n} ${n === 1 ? one : many}`;
  let what = 'Something this page cannot show';
  if (k.kind === 'text') {
    // A large text of this computer's by its size on the wire, which is
    // what Largest text is counted in.
    what = Number.isInteger(k.chars) ? count(k.chars, 'character', 'characters') + ' of text'
      : Number.isInteger(k.bytes) ? `${formatBytes(k.bytes)} of text` : 'Text';
  }
  else if (k.kind === 'image') what = k.width > 0 && k.height > 0 ? `A ${k.width} × ${k.height} image` : 'An image';
  else if (k.kind === 'files') {
    const list = Array.isArray(k.files) ? k.files : null;
    const folders = list ? list.filter((f) => f.directory).length : 0;
    const files = list ? list.length - folders : 0;
    if (!list) what = 'Files';
    else if (!folders) what = count(files, 'file', 'files');
    else if (!files) what = count(folders, 'folder', 'folders');
    else what = `${count(folders, 'folder', 'folders')} and ${count(files, 'file', 'files')}`;
  }
  return `${what} ${from}`;
}

/// A pasted image as the wasm's `share_clipboard_image` takes it: `{ ok:
/// true, png, width, height, rgba }`, `png` a `Uint8Array` and `rgba` the
/// pixels, four bytes each, the top row first; or `{ ok: false, reason:
/// 'too-large', bytes[, width, height] }` or `{ ok: false, reason:
/// 'unreadable' }`. `blob` is the paste's file, `max` the image cap, and
/// `env` the browser's `{ createImageBitmap, OffscreenCanvas }`, injected
/// so node tests it.
///
/// Held to the cap at each step before the next costs anything: the file's
/// size before it is decoded, its sides before a pixel is read, and a
/// re-encoding's size after it. Decoded with `premultiplyAlpha: 'none'` and
/// `colorSpaceConversion: 'none'` (HTML 8.11.2) so the pixels are the
/// file's, drawn into an `OffscreenCanvas` (4.12.5.3) and read with
/// `getImageData`. The PNG is the file's own bytes when its type is
/// `image/png`, which the Clipboard API makes the type of a native image in
/// a paste (ED 6.4.1), so its ancillary chunks go as the user pasted them;
/// any other type is re-encoded with `convertToBlob({ type: 'image/png' })`
/// (4.12.5.5). A JPEG or GIF is also kept as it was pasted, `original: {
/// type, bytes }`, for core to offer as itself ahead of the PNG
/// (docs/design/2026-10-25-clipboard-image-formats.md, 3).
export async function decodePastedImage(blob, max, env) {
  const unreadable = { ok: false, reason: 'unreadable' };
  const e = env || {};
  if (!blob || typeof e.createImageBitmap !== 'function' || typeof e.OffscreenCanvas !== 'function') return unreadable;
  const early = clipboardImageSize(blob.size, 0, 0, max);
  if (early.over) return { ok: false, reason: 'too-large', bytes: early.bytes };
  let bitmap;
  try {
    bitmap = await e.createImageBitmap(blob, { premultiplyAlpha: 'none', colorSpaceConversion: 'none' });
    const { width, height } = bitmap;
    const sized = clipboardImageSize(blob.size, width, height, max);
    if (sized.over) return { ok: false, reason: 'too-large', bytes: sized.bytes, width, height };
    const canvas = new e.OffscreenCanvas(width, height);
    const context = canvas.getContext('2d');
    context.drawImage(bitmap, 0, 0);
    const rgba = context.getImageData(0, 0, width, height).data;
    const png = blob.type === 'image/png' ? blob : await canvas.convertToBlob({ type: 'image/png' });
    const encoded = clipboardImageSize(png.size, width, height, max);
    if (encoded.over) return { ok: false, reason: 'too-large', bytes: encoded.bytes, width, height };
    const decoded = { ok: true, png: new Uint8Array(await png.arrayBuffer()), width, height, rgba };
    if (blob.type === 'image/jpeg' || blob.type === 'image/gif') {
      decoded.original = { type: blob.type, bytes: new Uint8Array(await blob.arrayBuffer()) };
    }
    return decoded;
  } catch (_) {
    return unreadable;
  } finally {
    if (bitmap && typeof bitmap.close === 'function') bitmap.close();
  }
}

/// The status line when a pasted image is not offered: `refusal` is
/// `decodePastedImage`'s, `max` the image cap. Dimensions and sizes only.
export function pasteImageRefusedText(refusal, max) {
  const r = refusal && typeof refusal === 'object' ? refusal : {};
  if (r.reason !== 'too-large') return 'clipboard: the pasted image could not be read; not pasted';
  const what = r.width > 0 && r.height > 0
    ? `image ${r.width}×${r.height} (${formatBytes(r.bytes)})` : `an image of ${formatBytes(r.bytes)}`;
  return `clipboard: ${what} is over the ${formatBytes(max)} limit; not pasted`;
}

/// How long a clipboard line has the session bar in Use all screens before
/// the bar's standing line, a hidden companion's way back or the scaled
/// monitor's, is put back over it. Nothing else clears a clipboard line, and
/// the way back is the one place that says how to reach a window Cmd+Tab
/// left behind, so it is gone only for as long as a line takes to read. The
/// length is the page's choice: a line of a dozen words, read at a glance.
export const CLIPBOARD_LINE_MS = 5000;

/// A login that asked for the clipboard and got none, in the wording
/// design's words for it ("The server offers no clipboard").
const NO_CLIPBOARD = 'clipboard: the remote desktop offers no clipboard for this session';

/// The status line for what `onClipboard` reports (the wasm's `{ kind:
/// 'offer', outcome, bytes, image }` and `{ kind: 'not-copied', reason,
/// bytes }`), given `max`, the text cap, and `imageMax`, the image cap: an
/// outcome and a size, never a character of the text or a byte of the
/// image. `null` for what went as it should (sent, already there, still
/// offered, a remote text), for an empty offer, for one the direction did
/// not let go, which the page does not make, for a remote image (`{ kind:
/// 'image' }`), which is written, held or dropped after it comes and is
/// said by what became of it (`remoteImageText`, R2-11 in
/// docs/audit/2026-11-06-release-review/),
/// and for anything it does not know. A copy too large carries no kind, so
/// one past the image cap is named against that cap, which it is over
/// whichever it was. Sizes are formatBytes's, the page's one spelling of a
/// byte count.
export function clipboardEventText(event, max, imageMax) {
  const e = event && typeof event === 'object' ? event : {};
  const limit = (bytes) => (imageMax > 0 && (e.image === true || bytes > imageMax) ? imageMax : max);
  if (e.kind === 'offer') {
    // The server has sent no Monitor Ready. On xrdp that lasts for the whole
    // of its own sign-in window, its clipboard starting with the session
    // (SC-10 of docs/audit/2026-11-16-server-compatibility.md), so the line
    // names whose clipboard is missing: "the clipboard is not ready yet"
    // read as this page's own fault.
    if (e.outcome === 'not-ready') return 'clipboard: the remote desktop has not started its clipboard yet';
    // A refused offer of this computer's is the person's own direction,
    // said nowhere; but a clear is Save's or the cross's, and refused in
    // silence the cross seemed to do nothing (docs/design/2026-10-24-file-transfer-settings.md,
    // amended 2026-10-25).
    if (e.outcome === 'not-shared' && e.clear === true) return 'clipboard: the remote clipboard was not cleared; this direction sends nothing to it';
    if (e.outcome === 'too-large') {
      return `clipboard: ${formatBytes(e.bytes)} is over the ${formatBytes(limit(e.bytes))} limit; not shared`;
    }
    if (e.outcome === 'no-channel') return NO_CLIPBOARD;
    return null;
  }
  if (e.kind === 'not-copied') {
    if (e.reason === 'too-large') {
      return `clipboard: the remote copied ${formatBytes(e.bytes)}, over the ${formatBytes(limit(e.bytes))} limit; not copied here`;
    }
    if (e.reason === 'too-many-files' && Number.isInteger(e.count)) {
      return `clipboard: the remote copied ${e.count} files, more than one copy may hold; not copied here`;
    }
    if (e.reason === 'unsupported') return 'clipboard: the remote copied an image this client cannot read; not copied here';
    if (e.reason === 'no-text') return 'clipboard: the remote copied no text; not copied here';
    if (e.reason === 'failed') return 'clipboard: the remote copy could not be read; not copied here';
  }
  // Files (docs/design/2026-10-22-files-through-the-clipboard.md): a list
  // is said by the popover's prompt, a range by its progress; only what
  // did not happen is a line here.
  if (e.kind === 'file-failed') {
    if (e.reason === 'too-large') return `clipboard: the remote sent ${formatBytes(e.bytes)} for one range, more than asked; the file was not saved`;
    return 'clipboard: a file from the remote desktop could not be read; not saved';
  }
  if (e.kind === 'fetch' && e.outcome !== 'sent') {
    if (e.outcome === 'no-list') return 'clipboard: the remote desktop no longer offers those files';
    if (e.outcome === 'no-channel') return NO_CLIPBOARD;
    // The refusal's name is core's, which the person cannot act on (R4-09
    // in docs/audit/2026-11-06-release-review/).
    return 'clipboard: a file from the remote desktop could not be brought here';
  }
  return null;
}

/// A remote image's line for the bar, `{ kind: 'image' }` as the wasm
/// reports it: its dimensions and size, never a byte. Named, since nothing
/// else says that what was copied is a picture, and only by what became of
/// it (remoteWrites): copied here once its write landed, or, `held`, waiting
/// for a key or a click in the session, the window having had no activation
/// when it came. Null for one without its dimensions.
export function remoteImageText(event, held = false) {
  const e = event && typeof event === 'object' ? event : {};
  if (!(e.width > 0 && e.height > 0)) return null;
  const what = `image ${e.width}×${e.height} (${formatBytes(e.bytes)})`;
  if (held) return `clipboard: ${what} waits for a key or a click in the session to be copied here`;
  return `clipboard: ${what} copied here`;
}

/// The paste chord's keys, held back from the server until the paste event
/// has offered the local text, so the order on the wire is the offer, then
/// the chord (the design's "From this computer to the remote"): grd fetches
/// an offer as its list arrives, and a paste that followed at once pasted
/// the new text in all 40 of spike A's tries.
///
/// Keys are the record's shape (`{ view, code, down, repeat }`), what the
/// gate hands on, and `send(k)` passes one on. `offer(text)` is the
/// controller's `share_clipboard_text`, `measure` and `max` are as for
/// `clipboardOfferSize`, `max` the number or a function that answers it now, `refused(bytes)` hears of a text over the cap, and
/// `timers` is `{ set, clear }`, as `debounce` takes it.
/// - `chord(keys)`, at the paste chord's keydown, holds what the gate
///   handed on for it and answers whether to leave the keydown to the
///   browser: true for a new hold, whose keydown must stay uncancelled to
///   fire `paste`; false for an auto-repeat, dropped (one paste per press),
///   and for a second press while one is held, which waits behind it.
/// - `key(keys)`: any other key. It waits behind a hold, and goes at once
///   otherwise. Pointer events do not wait.
/// - `paste(text)`, from the paste event: a text within the cap is offered,
///   then the held keys go, unless `offer` answers that the wasm takes the
///   text in pieces, below: `true`, or `{ seq }`, the offer's place in the
///   page's record of the remote clipboard (`remoteClip`). Over the
///   cap neither the offer nor V goes, and
///   V's keyup sends nothing: the user asked for this computer's text, and
///   the remote's would be a surprise. A second paste chord waiting behind
///   is refused with it, and the other keys behind it go. Only V is kept
///   back: the chord's releases, of what the gate let out under Command
///   before it, go, and so does the Control the gate pressed, which stands
///   for the Command still held, as a physical Control off a Mac went at
///   its own keydown. The gate's account of the server then stays true, so
///   a C, X or V after it under the same Command is still a chord. No
///   text, or one the wasm could not measure, lets the keys go with no
///   offer.
/// - `pasteImage(decoded)`, from a paste event with an image and no text
///   (`pasteItemKind`): `decoded` is `decodePastedImage`'s promise. The
///   keys wait for it up to `imageWaitMs` from the paste event, in place of
///   `waitMs`. Decoded in time, `offerImage(image)` offers it and the keys
///   go, but for an image whose PNG is past one slice (`PASTE_SLICE_BYTES`),
///   whose keys wait for what the wasm says of it as a text's taken in
///   pieces do (`clipboard`, below), `offerImage` answering its `{ seq }`
///   as `offer` does: gnome-remote-desktop asks for an
///   offered image's PNG as it is offered, and keys that reach the
///   application before the image has crossed paste nothing; refused (over the cap, unreadable, or a decode that threw),
///   `refusedImage(refusal)` hears why and V is kept back as for a text
///   over the cap, since "not pasted" is what the user is told. Past the
///   wait the keys have gone, and a decode that comes after is dropped
///   (D7 of docs/design/2026-10-17-clipboard-images.md).
/// - `pasteFiles(offerFiles)`, from a paste event with files
///   (`pasteItemKind`): `offerFiles()` offers them, and the keys go, as for
///   a text within the cap; it answers `false` for files it refused and
///   said why (a folder, more than a copy may hold, a list the wasm built no
///   offer of), and then V is kept back as for a text over the cap (R2-09 in
///   docs/audit/2026-11-06-release-review/).
/// - `clipboard(event, settled)`, every clipboard report of the wasm's,
///   with what it settled in the page's record (`remoteClip`'s `settled`),
///   for a text the wasm takes in pieces, a task each, whose offer is
///   therefore not on the queue when `paste` returns, and whose answer to
///   the server's request leaves in slices
///   (docs/design/2026-11-23-a-paste-in-slices.md, 12 and 13); and for an
///   image past one slice, whose answer leaves in slices too. The keys
///   wait for what became of it. An offer's outcome that `settled` gives
///   another place than this offer's is another offer's, automatic mode's
///   given up for this one or settled after the hold began, and is not
///   this one's; with no place known on either side every outcome is. This
///   offer given up for a newer one (`given-up`) hands the keys to the
///   newer offer, whose outcome comes next and is followed as this one's
///   would have been. Not sent, they go, as after any offer that was not,
///   but for one too large by core's measure, which keeps V back as the
///   page's own refusal does (the page says it where it says every
///   outcome), and one the remote
///   clipboard holds already (`still-offered`,
///   docs/design/2026-12-11-an-offer-sent-once.md), for which nothing was
///   sent and the keys go by where the answer to the offer made before
///   stands: still leaving (`leaving`), once the last slice has gone; the
///   server's answer to its list come (`answered`) and its data asked for
///   since (`asked`), at once; answered and not yet asked for, as after an
///   offer sent's answer, since gnome-remote-desktop asks within
///   milliseconds of its answer; else as after an offer sent. Sent, they wait for the server's answer to its list
///   (`offer-answered`) and then `askedMs` for the server to ask for the
///   text; a server that asks (`leaving`) gets the keys once the last
///   slice has gone (`left`), so that the paste follows the text whatever
///   the path's speed, the keys and the text crossing in one stream; one
///   that does not gets them at the wait's end. A text sent ahead of its
///   keys but still crossing when they arrived was pasted as nothing: the
///   application pasted into gives up after a second or two. A list
///   refused, or an offer the server's restart dropped, lets them go.
///   `leftMs` bounds each wait, the one for the offer and the one for the
///   text to leave.
///   An offer handed over whole (`offer`, `offerFiles` or `offerImage`
///   answering `{ seq, whole: true }`) is followed the same way, but its
///   keys go at the server's answer to its list, when the server has it on
///   its clipboard, or after `answerMs`.
/// - After `waitMs` with no paste event the keys go with no offer, and the
///   remote pastes its own clipboard.
/// - `drop(view)`, at that view's window's blur, before the blur's own
///   release: the hold and what waits behind it are dropped and nothing is
///   sent, and their keyups send nothing. Ctrl and V sent after the focus
///   left would paste into whatever has the remote focus, unseen. Nothing
///   means the releases it holds too, of what the gate let out under
///   Command before the chord: the record still holds those keys, and the
///   blur's own release, which the page runs next, after the gate's
///   `drop`, lets them go.
/// - `clear()` forgets it all, for a redirect or the session's end.
export function pasteHold({
  send, offer, measure, max, refused, timers, waitMs = PASTE_WAIT_MS,
  offerImage, refusedImage, imageWaitMs = PASTE_IMAGE_WAIT_MS,
  askedMs = PASTE_ASKED_MS, leftMs = PASTE_LEFT_MS, answerMs = PASTE_ANSWER_MS,
}) {
  let hold = null;
  // Codes whose press was dropped, so that their release sends nothing.
  const dropped = new Set();
  function pass(k) {
    if (k.down) dropped.delete(k.code);
    else if (dropped.delete(k.code)) return;
    send(k);
  }
  function forget(keys) {
    for (const k of keys) if (k.down) dropped.add(k.code);
  }
  // A refused chord's keys: V is kept back, and the rest goes.
  function refuse(keys) {
    for (const k of keys) {
      if (k.down && k.code === PASTE_KEY) dropped.add(k.code);
      else pass(k);
    }
  }
  function end() {
    const h = hold;
    hold = null;
    timers.clear(h.timer);
    return h;
  }
  // The hold's one timer, set anew: the keys go when it runs out.
  function wait(h, ms) {
    timers.clear(h.timer);
    h.timer = timers.set(() => { if (hold === h) letGo(); }, ms);
  }
  function letGo() {
    const h = end();
    for (const k of h.keys) pass(k);
    for (const q of h.queued) for (const k of q.keys) pass(k);
  }
  // The hold refused: its V kept back, a paste chord waiting behind it
  // refused with it, and the other keys behind it let go.
  function refuseHeld() {
    const h = end();
    refuse(h.keys);
    for (const q of h.queued) {
      if (q.chord) refuse(q.keys);
      else for (const k of q.keys) pass(k);
    }
  }
  // The keys wait for what the wasm says of the offer `taken` answered for:
  // its place in the page's record (`{ seq }`), by which its own outcome is
  // told from another offer's, or nothing known, every outcome then its own.
  function cross(h, taken) {
    const known = taken !== null && typeof taken === 'object';
    const seq = known && Number.isInteger(taken.seq) ? taken.seq : null;
    const whole = known && taken.whole === true;
    h.crossing = { sent: false, asked: false, seq, whole };
    wait(h, whole ? answerMs : leftMs);
  }
  const handedWhole = (taken) => taken !== null && typeof taken === 'object' && taken.whole === true;
  return {
    chord(keys) {
      const fresh = keys.filter((k) => !(k.down && k.repeat));
      if (hold) {
        hold.queued.push({ keys: fresh, chord: true });
        return false;
      }
      if (!fresh.some((k) => k.down)) {
        for (const k of fresh) pass(k);
        return false;
      }
      hold = { view: fresh[0].view, keys: fresh, queued: [], timer: 0 };
      hold.timer = timers.set(() => { if (hold) letGo(); }, waitMs);
      return true;
    },
    key(keys) {
      if (hold) hold.queued.push({ keys, chord: false });
      else for (const k of keys) pass(k);
    },
    pasteImage(decoded) {
      if (!hold) return;
      const h = hold;
      // The decode's wait replaces the paste event's, counted from the
      // paste event, and the keys go at its end whatever came of it.
      timers.clear(h.timer);
      h.timer = timers.set(() => { if (hold === h) letGo(); }, imageWaitMs);
      Promise.resolve(decoded).then((d) => d, () => null).then((d) => {
        // Late, or the hold dropped: the keys have gone or will not.
        if (hold !== h) return;
        if (d && d.ok === true && offerImage) {
          // Past one slice its answer leaves in slices, and the keys follow
          // it as they follow a text taken in pieces.
          let large = false;
          let taken;
          try {
            taken = offerImage(d);
            large = !!d.png && d.png.length > PASTE_SLICE_BYTES;
          } finally {
            if (!large && !handedWhole(taken)) letGo();
          }
          if (large) cross(h, { seq: taken && taken.seq });
          else if (handedWhole(taken)) cross(h, taken);
          return;
        }
        if (refusedImage) refusedImage(d && d.ok === false ? d : { ok: false, reason: 'unreadable' });
        refuseHeld();
      });
    },
    pasteFiles(offerFiles) {
      if (!hold) return;
      let taken;
      try {
        taken = offerFiles();
      } finally {
        if (taken === false) refuseHeld();
        else if (!handedWhole(taken)) letGo();
      }
      if (handedWhole(taken)) cross(hold, taken);
    },
    paste(text) {
      if (!hold) return;
      if (typeof text !== 'string' || text === '') { letGo(); return; }
      let size;
      try {
        // The cap as it is now: the session's own, which its window changes.
        size = clipboardOfferSize(text, measure, typeof max === 'function' ? max() : max);
      } catch (_) {
        letGo();
        return;
      }
      if (size.over) {
        if (refused) refused(size.bytes);
        refuseHeld();
        return;
      }
      let taken = false;
      let pieces = false;
      try {
        taken = offer(text);
        pieces = taken === true || (taken !== null && typeof taken === 'object');
      } finally {
        if (!pieces) letGo();
      }
      // Taken in pieces: the keys wait for what the wasm says of it.
      if (pieces) cross(hold, taken);
    },
    clipboard(event, settled) {
      const h = hold;
      if (!h || !h.crossing || !event) return;
      // The text or image whose crossing the keys wait for.
      const text = h.crossing;
      if (event.kind === 'offer') {
        // Another offer's outcome: automatic mode's, given up for this one
        // or settled after the hold began. Taken for this one's, a given-up
        // let the keys go before this text was even offered.
        if (text.seq !== null && settled && Number.isInteger(settled.seq) && settled.seq !== text.seq) return;
        if (event.outcome === 'sent') text.sent = true;
        else if (event.outcome === 'still-offered') {
          // Nothing was sent: the remote clipboard holds this already, from
          // the offer made before, and the keys go by where that offer's
          // answer stands (docs/design/2026-12-11-an-offer-sent-once.md):
          // still leaving, once it has left; the server's answer to its list
          // come and its data asked for, at once; answered and not yet asked
          // for, as after an offer sent's answer, `askedMs` for the server to
          // ask, since gnome-remote-desktop asks within milliseconds of its
          // answer and keys sent in between went ahead of the text; that
          // answer still to come, as after an offer sent.
          text.sent = true;
          if (event.leaving === true) {
            text.asked = true;
            wait(h, leftMs);
          } else if (event.answered === true && (event.asked === true || text.whole)) {
            // Handed over whole, it is there since that answer.
            letGo();
          } else if (event.answered === true) {
            wait(h, askedMs);
          }
        } else if (event.outcome === 'too-large') refuseHeld();
        else if (event.outcome === 'given-up') {
          // This offer given up for a newer one made while its text was
          // read in pieces: most often automatic mode's offer of the same
          // copy, whose read came in after the paste event. The keys follow
          // the newer offer, whose outcome comes next, as they would have
          // followed this one; let go here, they went ahead of any list of
          // the text, and the remote desktop pasted what it held before
          // (found by the review of 2026-12-11).
          text.seq = null;
          wait(h, leftMs);
        } else letGo();
        return;
      }
      // Before the offer went, what leaves is something older.
      if (!text.sent) return;
      if (event.kind === 'leaving') {
        text.asked = true;
        wait(h, leftMs);
      } else if (event.kind === 'left') {
        if (text.asked) letGo();
      } else if (event.kind === 'offer-answered') {
        // What was handed over whole is on the server's clipboard now.
        if (event.ok !== true || text.whole) letGo();
        else if (!text.asked) wait(h, askedMs);
      } else if (event.kind === 'offer-dropped') {
        letGo();
      }
    },
    drop(view) {
      if (!hold || (view !== undefined && hold.view !== view)) return;
      const h = end();
      forget(h.keys);
      for (const q of h.queued) forget(q.keys);
    },
    clear() {
      if (hold) end();
      dropped.clear();
    },
  };
}

/// Whether keydown `e` is the copy chord: Cmd+C or Cmd+X on macOS (`mac`
/// true), Ctrl+C, Ctrl+X or Ctrl+Shift+C elsewhere, the last a terminal's
/// copy. On a Mac a terminal's copy is Cmd+Shift+C, Ctrl+Shift+C on the
/// remote, and is not the chord: its text takes the activation route of
/// `remoteWrites`.
export function copyChord(e, mac) {
  if (!e || e.altKey === true) return false;
  if (mac === true) {
    return e.metaKey === true && e.ctrlKey !== true && e.shiftKey !== true
      && (e.code === 'KeyC' || e.code === 'KeyX');
  }
  if (e.ctrlKey !== true || e.metaKey === true) return false;
  return e.code === 'KeyC' || (e.code === 'KeyX' && e.shiftKey !== true);
}

/// The `key` values whose keydown activates no window: Esc, which HTML
/// leaves out of its activation triggering input events (6.4.2), and a
/// modifier on its own, which Chromium leaves out as well
/// (KeyboardEventManager::KeyEvent and KeycodeConverter::IsDomKeyForModifier,
/// crbug.com/709765, read at e1647b21 on 2026-09-29,
/// https://chromium.googlesource.com/chromium/src/+/e1647b21615b8cd25efc9528dfea040b1eef7de3).
/// The names are UI Events KeyboardEvent key Values, 3.2 and 3.3.
const NO_ACTIVATION_KEYS = new Set(['Escape', 'Accel', 'Alt', 'AltGraph', 'CapsLock', 'Control', 'Fn', 'FnLock',
  'Hyper', 'Meta', 'NumLock', 'ScrollLock', 'Shift', 'ShiftLevel5', 'Super', 'Symbol', 'SymbolLock']);

/// Whether a keydown whose `key` is `key` activates its window, and so is
/// a gesture for a remote text held for one (`remoteWrites`' `gesture`).
/// Spent on the window's activation left from a click, the Command keydown
/// that starts a Cmd+V would write the held remote text just before its
/// paste read the local clipboard, and the paste would offer the remote's
/// own text back.
export function keyActivates(key) {
  return !NO_ACTIVATION_KEYS.has(key);
}

/// How long a copy chord's promise waits for the remote text: inside the
/// 6 s after which Safari refused a late write (spike B).
export const REMOTE_WRITE_TIMEOUT_MS = 5000;

/// What the status line says when the browser did not take a remote text.
export const REMOTE_WRITE_FAILED = 'clipboard: the browser did not take the copied text'
  + ' (copy it again with a key or a click in the session)';

/// The same for a remote image (D7 of docs/design/2026-10-17-clipboard-images.md).
const REMOTE_IMAGE_WRITE_FAILED = 'clipboard: the browser did not take the copied image'
  + ' (copy it again with a key or a click in the session)';

/// What the status line says when a remote image cannot be written here: a
/// browser without `ClipboardItem` (Clipboard API and events ED 7.2) has no
/// way to put an image on its clipboard.
export const REMOTE_IMAGE_UNSUPPORTED = 'clipboard: this browser cannot put an image on its clipboard; not copied here';
/// The status line for a remote JPEG or GIF in a window with no
/// `createImageBitmap` to decode it with (the same design, 2).
export const REMOTE_IMAGE_UNDECODABLE = 'clipboard: this browser cannot decode the copied image; not copied here';

/// The mark of the page's own clipboard writes
/// (docs/design/2026-10-25-clipboard-image-formats.md, 4): a web custom
/// clipboard format (Chromium 104 and later: `web ` and a mime type),
/// written beside a ClipboardItem's data with a nonce made for the write,
/// so an automatic-mode read that finds a nonce the page made is the page's
/// own write and not a copy to offer. Chrome re-encodes a PNG it writes, so
/// no digest of the bytes could tell one.
export const WRITE_MARK_TYPE = 'web application/x-remo';

/// Whether a window's `ClipboardItem` takes the mark: its `supports()`
/// (Clipboard API and events, `ClipboardItem.supports`) says so for
/// WRITE_MARK_TYPE. A window without `ClipboardItem`, without `supports`
/// or whose `supports` says no marks nothing, and automatic mode there
/// reads text alone, as before the mark.
export function marksWrites(ClipboardItem) {
  try {
    return typeof ClipboardItem === 'function' && typeof ClipboardItem.supports === 'function'
      && ClipboardItem.supports(WRITE_MARK_TYPE) === true;
  } catch (_) {
    return false;
  }
}

/// What an automatic-mode read of the local clipboard holds, by its first
/// item's `types` (the same design, 4): `'mark'` where the page's mark is
/// among them, to be read before anything else; else `'image'` for an
/// `image/png`, `'text'` for a `text/plain`, and `'none'`.
export function autoReadKind(types) {
  const list = Array.isArray(types) ? types : [];
  if (list.includes(WRITE_MARK_TYPE)) return 'mark';
  if (list.includes('image/png')) return 'image';
  if (list.includes('text/plain')) return 'text';
  return 'none';
}

/// Whether a keydown is the browser's Cmd+W, which Use all screens' views
/// leave to it. On macOS only (`mac`): elsewhere `metaKey` is Super, Super+W
/// is the remote's, and which keys Chrome reserves there has not been read
/// (BR-14). Chrome matches it by the letter the layout gives, as the macOS
/// menu does, not by the key's place: on AZERTY W is in QWERTY's Z place.
/// Shift gives a capital, and Cmd+Shift+W closes the window too. A layout
/// whose letter is not Latin keeps the match by place, since which key
/// Chrome takes there has not been read.
export function closesWindow(e, mac) {
  if (!mac || !e.metaKey) return false;
  const latin = typeof e.key === 'string' && /^[a-z]$/i.test(e.key);
  return latin ? e.key.toLowerCase() === 'w' : e.code === 'KeyW';
}

/// Whether a pointer event of `type` is the one that gives its window
/// transient activation (HTML 6.4.2, activation-triggering input event): a
/// mouse's pointerdown, and any other pointer's pointerup, a finger's or a
/// pen's, or one the browser cannot name.
export function activatingPointer(type, pointerType) {
  if (type === 'pointerdown') return pointerType === 'mouse';
  return type === 'pointerup' && pointerType !== 'mouse';
}

/// Whether a clipboard write may be made in a window now: under its
/// transient activation (HTML 6.4.3, `navigator.userActivation`), or in
/// Chrome's automatic mode while its grant still reads `granted`, since a
/// write with neither is, in Chrome, a request for the permission, and a
/// prompt ends Use all screens' fullscreen. A browser without
/// `userActivation` (`activation` absent: Firefox before 120, Safari before
/// 16.4) cannot say, and the write is let through for the browser to answer;
/// Use all screens runs only where it exists. The one copy of the rule, for
/// the page's write, its gesture and its runtime guard (BR-13).
export function clipboardWriteAllowed({ activation, auto, granted }) {
  if (auto && granted) return true;
  return !activation || Boolean(activation.isActive);
}

/// When and where a remote text is written to this computer's clipboard
/// (the design's "From the remote to this computer: writes"). Only under a
/// gesture outside Chrome's automatic mode: `write()` and `writeText()`
/// check the write permission (Clipboard API and events ED, 7.3.3 and
/// 7.3.4), which without transient activation in the calling window asks
/// for the permission to write with no gesture (9.2.1). In Chrome that is
/// the read-write permission, a prompt (`permission_utils.cc` maps a
/// write without a gesture to CLIPBOARD_READ_WRITE, one with it to
/// CLIPBOARD_SANITIZED_WRITE, granted by default), and in Use all screens a
/// prompt ends fullscreen in both windows. This decides; the page makes
/// each call in the window of the view it names, since activation belongs
/// to one window (HTML 6.4.1) and an activation notification reaches only
/// that window's ancestors and same-origin descendants, never an opener or
/// a popup (6.4.2). The text it writes is what core delivered, cleaned
/// already under the connection's control-character mode; the page
/// filters nothing.
///
/// `now()` is the clock, in milliseconds; `auto` is Chrome's automatic mode
/// for the session (`clipboardConnect`), changed by `automatic(auto)`:
/// the mode is decided at Connect, and its grant can be reset to Ask, or
/// blocked, in the site's settings mid-session, after which a write with
/// no gesture is a permission request, so from then on a remote text is
/// held for a gesture as the keys hold one, where it would be refused;
/// `toLocal` whether the direction lets text come here, changed by
/// `direction(toLocal)`. Each method answers the actions to take, in
/// order:
/// - `{ type: 'promise', id, view, inMs }`: `write([new ClipboardItem({
///   'text/plain': promise })])` in the view's window, now, in the copy
///   chord's keydown, keeping the promise's resolve and reject by `id`,
///   and a timer that calls `expire()` in `inMs`;
/// - `{ type: 'resolve', id, text }`: resolve it with a `text/plain` Blob;
/// - `{ type: 'reject', id }`: reject it, which writes nothing;
/// - `{ type: 'write', id, view, text }`: `writeText(text)` in the view's
///   window, which the page makes only while that window has transient
///   activation or in automatic mode;
/// - `{ type: 'write', id, view, image }`: an `image/png` write of `image`,
///   `{ png }` or `{ width, height, rgba }` as the wasm delivered it, in the
///   view's window, under the same conditions (D7 of
///   docs/design/2026-10-17-clipboard-images.md);
/// - `{ type: 'say', line }`: the bar's line, news, for a remote image held
///   for a gesture (`remoteImageText`'s, held).
/// And the page reports how each write and promise came out,
/// `settled(id, ok)`, which answers the status line's text for a failure,
/// and for an image that landed the line saying it is copied here, news,
/// since nothing said so as it came (R2-11 in
/// docs/audit/2026-11-06-release-review/); or that it made no call for one,
/// `unmade(id)`: a browser without
/// `ClipboardItem` has no promise write to start, and a window that is
/// gone takes no write. A call not made is no refusal, so it is not
/// counted as failed and the status line says nothing of it: a promise not
/// started leaves the text that follows to the other route, and a write
/// not made is a text dropped.
///
/// The rules:
/// - `copy(view)`, the copy chord's keydown with text coming here, starts
///   a promise, in automatic mode too. The spec runs the permission check
///   in parallel (7.3.3), which leaves open when activation is read;
///   WebKit and Chromium read it when write() is called, not when its
///   promise settles (WebKit's `Clipboard::write`, through
///   `shouldProceedWithClipboardWrite`; Chromium's
///   `ClipboardPromise::ValidatePreconditions`, `clipboard_promise.cc`),
///   and spike B wrote one resolved 0.1 to 6 s later in both. A newer copy
///   chord rejects the older promise; a text held from before is dropped,
///   since the copy asks for a newer one (a decision: the design says only
///   that the copy chord does not write it).
/// - The next remote text resolves the promise. Nothing copied, or
///   `REMOTE_WRITE_TIMEOUT_MS` with nothing, rejects it, and the local
///   clipboard stays as it was: Ctrl+C in a remote terminal is an
///   interrupt, not a copy.
/// - A remote text with no promise waiting (`remote(event, { view, active
///   })`, `view` the session view whose window has the focus, or null for
///   none, and `active` that window's `userActivation.isActive`): written
///   there at once in automatic mode or under activation; with no
///   activation, held until `gesture(view)`, the next key or click in a
///   view other than the paste and copy chords, which writes it in that
///   view's window; dropped at once while no session window has the focus.
/// - A held text is dropped by a newer remote event, by the direction no
///   longer letting text come here, by `away()`, the page losing the focus
///   before a gesture came (the user is in another application, which may
///   have copied since), by `offered()`, an offer of ours that was sent,
///   and by `end()`, the session over. The direction and the end reject a
///   promise waiting as well. An offer that is sent moves the remote
///   clipboard on, as core's echo rule has it (grd takes the text at once
///   and lists nothing for it), so the held text is older than what the
///   remote holds, and written at the next gesture it would put an older
///   remote copy over the local text the user just pasted from. A promise
///   waiting is left: a remote text that resolves it after the offer is
///   newer than the offer.
/// - A remote image (`{ kind: 'image' }`) follows every rule of a text but
///   the first two: the copy chord's promise is `text/plain`, so an image
///   rejects it and is written under the activation the chord's keydown
///   gave, or held for the next gesture. An image event with no bytes is
///   written nowhere. Unlike a text, an image is named on the bar: when it
///   is held, that it waits for a key or a click, and once its write lands,
///   that it is copied here; one dropped is said nowhere, as a text is.
/// - `counts()` is `{ made, held, dropped, failed, images }` for
///   Statistics' Clipboard: the text writes that landed, the texts held
///   for a gesture, the ones dropped, and the writes the browser refused,
///   and `images` the same four for images.
export function remoteWrites({ now, auto = false, toLocal = true, timeoutMs = REMOTE_WRITE_TIMEOUT_MS }) {
  let next = 1;
  let automatic = auto === true;
  let text = toLocal !== false;
  let pending = null;
  // What is held for a gesture: `{ text }` or `{ image }`, or null, and for
  // an image the line its write says once it lands.
  let held = null;
  let heldSaid = null;
  // Ids by what became of them, until the page says how each came out; a
  // write's id names its kind, so its outcome counts under it.
  const writing = new Map();
  // An image write's line once it lands, by its id (remoteImageText).
  const landed = new Map();
  const rejected = new Set();
  const counts = { made: 0, held: 0, dropped: 0, failed: 0 };
  const images = { made: 0, held: 0, dropped: 0, failed: 0 };
  const tally = (kind) => (kind === 'image' ? images : counts);
  function reject() {
    const id = pending.id;
    pending = null;
    rejected.add(id);
    return [{ type: 'reject', id }];
  }
  function expired() {
    return pending && now() - pending.since >= timeoutMs ? reject() : [];
  }
  function dropHeld() {
    if (held === null) return;
    tally(held.image ? 'image' : 'text').dropped++;
    held = null;
    heldSaid = null;
  }
  function write(view, content, said) {
    const id = next++;
    writing.set(id, content.image ? 'image' : 'text');
    if (said) landed.set(id, said);
    return [{ type: 'write', id, view, ...content }];
  }
  return {
    copy(view) {
      const out = expired();
      if (!text) return out;
      dropHeld();
      if (pending) out.push(...reject());
      pending = { id: next++, view, since: now() };
      out.push({ type: 'promise', id: pending.id, view, inMs: timeoutMs });
      return out;
    },
    remote(event, focus) {
      const out = expired();
      const kind = event && event.kind;
      if (kind !== 'text' && kind !== 'not-copied' && kind !== 'image') return out;
      dropHeld();
      if (kind === 'not-copied') return pending ? [...out, ...reject()] : out;
      const content = kind === 'image' ? remoteImage(event) : { text: event.text };
      if (content === null) return out;
      const counted = tally(kind);
      if (!text) { counted.dropped++; return out; }
      // The copy chord's promise is `text/plain` (D7 of
      // docs/design/2026-10-17-clipboard-images.md): an image rejects it
      // and takes the activation or gesture route below.
      if (pending && kind === 'text') {
        const id = pending.id;
        pending = null;
        writing.set(id, 'text');
        return [...out, { type: 'resolve', id, text: event.text }];
      }
      if (pending) out.push(...reject());
      const view = focus ? focus.view : null;
      if (view === null || view === undefined) { counted.dropped++; return out; }
      // An image is said once its write lands, not as it comes (R2-11 in
      // docs/audit/2026-11-06-release-review/).
      const said = kind === 'image' ? remoteImageText(event) : null;
      if (automatic || focus.active === true) return [...out, ...write(view, content, said)];
      held = content;
      heldSaid = said;
      counted.held++;
      const waits = kind === 'image' ? remoteImageText(event, true) : null;
      return waits ? [...out, { type: 'say', line: waits }] : out;
    },
    gesture(view) {
      const out = expired();
      if (held === null) return out;
      const content = held;
      const said = heldSaid;
      held = null;
      heldSaid = null;
      return [...out, ...write(view, content, said)];
    },
    away() {
      dropHeld();
      return [];
    },
    offered() {
      const out = expired();
      dropHeld();
      return out;
    },
    automatic(on) {
      automatic = on === true;
      return expired();
    },
    direction(toLocalNow) {
      text = toLocalNow !== false;
      if (text) return [];
      dropHeld();
      return pending ? reject() : [];
    },
    end() {
      dropHeld();
      return pending ? reject() : [];
    },
    expire: expired,
    settled(id, ok) {
      if (rejected.delete(id)) return null;
      if (pending && pending.id === id && !ok) {
        // write() refused at the call: the text that follows takes the
        // other route rather than resolve a promise nobody will write.
        pending = null;
        counts.failed++;
        return REMOTE_WRITE_FAILED;
      }
      const kind = writing.get(id);
      if (!writing.delete(id)) return null;
      const said = landed.get(id);
      landed.delete(id);
      if (ok) { tally(kind).made++; return said || null; }
      tally(kind).failed++;
      return kind === 'image' ? REMOTE_IMAGE_WRITE_FAILED : REMOTE_WRITE_FAILED;
    },
    unmade(id) {
      if (pending && pending.id === id) pending = null;
      else if (writing.has(id)) { tally(writing.get(id)).dropped++; writing.delete(id); }
      landed.delete(id);
      return null;
    },
    counts() {
      return { ...counts, images: { ...images } };
    },
  };
}

/// The image a remote `{ kind: 'image' }` event carries, as remoteWrites'
/// write hands it on: `{ image: { png } }` for a PNG, `{ image: { width,
/// height, rgba } }` for pixels, `{ image: { encoded, type } }` for a JPEG
/// or GIF as the remote sent it, which the write decodes and encodes as the
/// PNG a clipboard takes (docs/design/2026-10-25-clipboard-image-formats.md,
/// 2), or null for an event with none of them, which is written nowhere.
/// The bytes are the wasm's fresh copies, handed on as they came.
function remoteImage(event) {
  if (event.format === 'png' && event.png && event.png.length > 0) return { image: { png: event.png } };
  if (event.format === 'rgba' && event.rgba && event.rgba.length > 0 && event.width > 0 && event.height > 0) {
    return { image: { width: event.width, height: event.height, rgba: event.rgba } };
  }
  if (event.format === 'jpeg' && event.jpeg && event.jpeg.length > 0) return { image: { encoded: event.jpeg, type: 'image/jpeg' } };
  if (event.format === 'gif' && event.gif && event.gif.length > 0) return { image: { encoded: event.gif, type: 'image/gif' } };
  return null;
}

/// What Connect does about Chrome's automatic mode, decided first, before
/// anything else Connect does, in every display mode (the design's
/// "Chrome's automatic mode"): `{ run, status }`, `run` being
/// - `'off'`: the connection does not share the clipboard;
/// - `'keys'`: the key-driven route (the paste event and the copy chord);
/// - `'auto'`: automatic mode, the permission granted;
/// - `'ask'`: call `navigator.clipboard.readText()` in Connect's own click,
///   through `askClipboardPermission` alone, which is what makes Chrome ask,
///   and note the connection as asked. The `wait` field says what Connect
///   does then:
///   - `wait: true` (the ordinary window): nothing the connection opens needs
///     a user gesture, so Connect waits for the prompt to settle and then
///     continues by itself -- automatic mode if the permission was allowed,
///     the keys if it was not. No second Connect.
///   - `wait: false` (`needsGesture`, Use all screens): opening the second
///     window needs a fresh gesture the prompt's Allow does not give (it is
///     an interaction with the browser's own UI, not the page), and a prompt
///     once any window is fullscreen ends fullscreen in every window of the
///     opener chain; so Connect settles the permission in this click and the
///     next Connect opens the session. With Use all screens' permission also
///     new, that one is asked on the next Connect, never in the same click.
/// and `status` the status line's text, or null.
///
/// Given what the page read at Connect: `clipboard`, the connection's
/// switch; `option`, its automatic mode; `unavailable`,
/// `clipboardAutoUnavailable`'s reason or `''`; `state`, the clipboard-read
/// permission's; `asked`, whether this page load asked for this connection
/// already, which the page keeps by the connection's targetKey (store.mjs),
/// the same before and after going live saves a typed target, and never
/// stores, so a dismissed prompt cannot stop every Connect and a reload
/// asks again, and which an automatic reconnect gives as true, since it
/// runs from a timer with no gesture to ask in (R1-42,
/// docs/audit/2026-11-06-release-review/);
/// `fullscreen`, whether a window is; `mac`, for the keys named;
/// `direction`, which of them share anything; and `needsGesture`, whether
/// this Connect will open a window (Use all screens), which cannot follow a
/// waited-for prompt.
///
/// **On a touch screen** (`touch` true; the maintainer's phone, 2026-12-07,
/// by its own Statistics: the session on the keys, the permission never
/// given, a copy heard and never read) the keys send nothing made here: a
/// copy goes to the remote desktop in the paste event, which a keyboard's
/// paste chord makes and a tap on the remote desktop's own Paste does not.
/// So where the connection shares toward the remote desktop and the keys
/// are what runs, the status says that, and what to do: for a connection
/// without Sync automatically, which on a computer needs no word, that the
/// switch is off and where it is (before connecting: it is settled at
/// Connect, and a session shows it as a fact), or, in a browser that has none, that this
/// browser cannot send a copy; for one with it, each reason it is not what
/// runs, as anywhere, with what that means here. Said `without a keyboard`,
/// since a tablet may have one.
export function clipboardConnect({ clipboard, option, unavailable, state, asked, fullscreen, mac, direction, needsGesture, touch } = {}) {
  if (clipboard !== true) return { run: 'off', status: null };
  // Whether the keys leave a copy made here unsent.
  const unsent = touch === true && clipboardToRemote(direction);
  if (option !== true) {
    if (!unsent) return { run: 'keys', status: null };
    if (unavailable === 'not in this browser') {
      return { run: 'keys', status: 'clipboard: without a keyboard, this browser cannot send a copy made here to the remote desktop' };
    }
    return {
      run: 'keys',
      status: 'clipboard: without a keyboard, a copy made here is sent only with Sync automatically, which is off for this connection;'
        + ' disconnect, turn it on in Settings under Clipboard, and connect again',
    };
  }
  const keys = unsent ? 'so without a keyboard a copy made here is not sent this session' : `so ${sharingKeys(mac, direction)} this session`;
  const off = (reason) => ({
    run: 'keys',
    status: `clipboard: automatic mode is off (${reason}), ${keys}` + (reason === SITE_BLOCKED ? '; ' + RESET_ADVICE : ''),
  });
  if (unavailable) return off(unavailable);
  if (state === 'granted') return { run: 'auto', status: null };
  if (state === 'denied') return off(SITE_BLOCKED);
  if (state !== 'prompt') return off('not in this browser');
  if (asked === true) {
    // Asked once a page load (the page's `clipboardAsked`), so a reload is
    // what asks again: said where the keys share nothing made here.
    return {
      run: 'keys',
      status: `clipboard: automatic mode was not allowed, ${keys}` + (unsent ? '; reload the page and connect again to be asked' : ''),
    };
  }
  if (fullscreen === true) {
    return {
      run: 'keys',
      status: `clipboard: automatic mode is asked for only outside full screen, ${keys};`
        + ' leave full screen and connect again to be asked',
    };
  }
  if (needsGesture === true) {
    return {
      run: 'ask',
      wait: false,
      status: "clipboard: allow clipboard access in the browser's prompt, then press Connect to open your screens",
    };
  }
  return { run: 'ask', wait: true, status: "clipboard: allow clipboard access in the browser's prompt to continue" };
}

/// The status line when automatic mode's grant stops reading `granted`
/// mid-session, reset to Ask or blocked in the site's settings: said once,
/// since the session runs the keys from then on, as a Connect whose grant
/// was not given does (`clipboardConnect`), with the keys that share the
/// clipboard now, for `mac` and the session's `direction`.
export function clipboardAutoEndedText(mac, direction) {
  return `clipboard: automatic mode is no longer allowed, so ${sharingKeys(mac, direction)} this session`;
}

/// The chords that share the clipboard in the key-driven route, with their
/// verb: the paste chord toward the remote, the copy chord toward here.
function sharingKeys(mac, direction) {
  const mod = mac === true ? 'Cmd' : 'Ctrl';
  if (direction === CLIPBOARD_TO_REMOTE) return `${mod}+V shares it`;
  if (direction === CLIPBOARD_TO_LOCAL) return `${mod}+C shares it`;
  return `${mod}+V and ${mod}+C share it`;
}

/// The three directions, spelled as core's `ClipboardDirection` spells
/// them (`FromStr` and `Display`), which is what the wasm's `clipboard` key
/// and the stored `clipboardDirection` take.
export const CLIPBOARD_BOTH = 'both';
export const CLIPBOARD_TO_REMOTE = 'to-remote';
export const CLIPBOARD_TO_LOCAL = 'to-local';
/// Neither way, the channel open: the clipboard off for a session
/// (docs/design/2026-10-22-clipboard-paused.md). Never stored.
export const CLIPBOARD_PAUSED = 'paused';

/// Whether `direction` lets text go from here to the remote: what the
/// paste chord's route and automatic mode's offers need. The spelling is
/// read as it is; only a stored field's repair makes anything else both
/// ways (`normaliseClipboardDirection`).
export function clipboardToRemote(direction) {
  return direction === CLIPBOARD_BOTH || direction === CLIPBOARD_TO_REMOTE;
}

/// Whether `direction` lets text come from the remote to here: what the
/// copy chord's promise, the writes and the control-character mode need.
export function clipboardToLocal(direction) {
  return direction === CLIPBOARD_BOTH || direction === CLIPBOARD_TO_LOCAL;
}

/// The three control-character modes (decision 9), spelled as core's
/// `ClipboardControls` spells them, which is what the wasm's
/// `clipboardControls` key and the stored field take. Which characters
/// each removes is core's rule alone (`clean_remote_text`); the page
/// filters nothing.
export const CONTROLS_STRIP = 'strip';
export const CONTROLS_STRIP_BIDI = 'strip-bidi';
export const CONTROLS_KEEP = 'keep';

// ── Use all screens ────────────────────────────────────────────────────────
// Item 5 of docs/design/2026-09-25-browser-multi-monitor.md ("C"): the tab
// fullscreen on its own screen, and a companion window, which the tab builds
// from about:blank, fullscreen on the other. Item 6
// (docs/design/2026-09-28-use-all-screens-window.md) makes the tab's screen
// an ordinary window instead, by default on macOS. What is here is pure; the
// page does the DOM.

/// Whether `navigator.platform` names Windows, where AltGr comes with a
/// made-up left Ctrl (altGrGate).
export function windowsPlatform(platform) {
  return typeof platform === 'string' && /^Win/.test(platform);
}

/// How close by `timeStamp` an AltRight press follows a left Ctrl press for
/// both to be Windows' AltGr, and how long a left Ctrl press waits to know
/// (docs/design/2026-10-20-windows-altgr.md: the pair measured 0.1 to 0.5 ms
/// apart in Chrome 155, a person's Ctrl then AltGr 342.8 ms).
export const ALTGR_PAIR_MS = 5;
export const ALTGR_HOLD_MS = 50;

/// Windows hands a browser AltGr as a made-up `ControlLeft` and then
/// `AltRight`, at the press, at every repeat and at the release; sent as they
/// came, the remote desktop gets Ctrl+AltGr and types a control character
/// where the layout has `|` or `@`. The gate holds a left Ctrl press back
/// until the next key or ALTGR_HOLD_MS, and drops it with its repeats and its
/// release when an AltRight press follows within ALTGR_PAIR_MS. `key(k)` is
/// what goes out now; a held press that times out goes out through `emit`,
/// on a timer from `set(fn, ms, view)`, the clock of the view's window.
export function altGrGate({ set, clear, emit }) {
  let held = null;
  let timer = null;
  // Windows' own Ctrl is down: its repeats and its release are dropped.
  let madeUp = false;
  function take() {
    if (timer !== null) { clear(timer); timer = null; }
    const out = held ? [held] : [];
    held = null;
    return out;
  }
  function key(k) {
    if (k.code === 'ControlLeft') {
      if (k.down) {
        if (madeUp) return [];
        if (k.repeat) return [...take(), k];
        const out = take();
        held = k;
        timer = set(() => { timer = null; emit(take()); }, ALTGR_HOLD_MS, k.view);
        return out;
      }
      if (madeUp) { madeUp = false; return []; }
      return [...take(), k];
    }
    if (k.code === 'AltRight' && k.down && held && !k.repeat && k.at - held.at >= 0 && k.at - held.at <= ALTGR_PAIR_MS) {
      take();
      madeUp = true;
      return [k];
    }
    if (k.code === 'AltRight' && !k.down) madeUp = false;
    return [...take(), k];
  }
  return {
    key,
    flush: take,
    /// What view `view` held is forgotten with nothing sent, at its blur.
    drop(view) {
      if (held && held.view === view) take();
      madeUp = false;
    },
    clear() { take(); madeUp = false; },
  };
}

/// How long Steady typing on a slow network holds a key's press back for
/// its release (docs/design/2026-10-28-steady-typing.md): longer than a key
/// is held to type it, shorter than the 500 ms GNOME waits before it
/// repeats a held key.
export const KEY_TAP_HOLD_MS = 300;

/// A key event the page handled this long or more after the browser
/// stamped it is counted in Statistics' Input: the page itself late.
export const KEY_LATE_MS = 100;

/// How keys are sent, nearest the wire (docs/design/2026-11-04-typing-modes.md):
/// `key_down` and `key_up` as the controller takes them, in the mode
/// `mode()` names at each key ('as-typed', 'whole' or 'steady', store.mjs's
/// typingMode); `set(fn, ms)` and `clear(t)` are the clock; `send` the
/// controller's three calls.
///
/// - As you type: each press and release as it came.
/// - Whole key presses: each press, and each of the browser's repeats of a
///   held key (KBDFLAGS_DOWN), goes at once as one `key_tap`, its press and
///   release in one Input PDU, which a network that stalls cannot part, the
///   repeat flag left off; its release sends nothing. A modifier
///   (MODIFIER_KEYS) goes as typed, and so does a key pressed while an
///   EXTENDED1 key is down, since Pause's sequence would come apart.
/// - When released (Steady typing, docs/design/2026-10-28-steady-typing.md):
///   below.
///
/// A key sent whole stays whole until its release, whatever the mode is by
/// then: its release sends nothing, so a repeat sent as a press after
/// Automatic went back to as you type would leave it down on the remote
/// desktop, which repeats a key it holds (R1-08 in
/// docs/audit/2026-11-06-release-review/).
///
/// `key_down`'s `whole`, true, says the press's release will not be heard
/// when it happens: a key pressed under Command on a Mac, whose keyup macOS
/// sends only with Command's. It goes whole whatever the mode, under the
/// same exceptions, since held until Command came up it was repeated by
/// the remote desktop: one Cmd+V pasted many times (R2-02, the same audit).
///
/// `unheard(flags, scancode)` lets go now of a key pressed before Command
/// came down on a Mac, whose release macOS will not send either (Q1-23 of
/// the same audit): its release goes as `key_up` would send it, a press
/// held back going as one tap, and from then on it is a key sent whole,
/// its repeats taps and its keyup, if one comes after all, nothing.
export function keyTapGate({ mode, set, clear, send }) {
  const id = (flags, scancode) => keyId({ flags: flags & ~KBDFLAGS_DOWN, scancode });
  const steady = keysWhenReleased({ on: () => mode() === 'steady', set, clear, send });
  /// The keys sent whole, whose release sends nothing; and the EXTENDED1
  /// keys down, while which a key goes as typed.
  const tapped = new Set();
  const extended1 = new Set();
  return {
    key_down(flags, scancode, whole = false) {
      const k = id(flags, scancode);
      if (flags & KBDFLAGS_EXTENDED1) extended1.add(k);
      if (tapped.has(k) || ((whole === true || mode() === 'whole') && !(flags & KBDFLAGS_EXTENDED1) && !MODIFIER_KEYS.has(k) && extended1.size === 0)) {
        steady.flush();
        tapped.add(k);
        send.key_tap(flags & ~KBDFLAGS_DOWN, scancode);
        return;
      }
      steady.key_down(flags, scancode);
    },
    key_up(flags, scancode) {
      const k = id(flags, scancode);
      extended1.delete(k);
      if (tapped.delete(k)) return;
      steady.key_up(flags, scancode);
    },
    unheard(flags, scancode) {
      const k = id(flags, scancode);
      if (tapped.has(k)) return;
      steady.key_up(flags, scancode);
      tapped.add(k);
    },
    flush() { steady.flush(); },
    /// Every press held back forgotten, nothing sent: the session it was
    /// for is over.
    clear() {
      tapped.clear();
      extended1.clear();
      steady.clear();
    },
  };
}

/// When released, keyTapGate's mode for Steady typing: a press held back
/// until its release or KEY_TAP_HOLD_MS, so a tap goes as one `key_tap`
/// (docs/design/2026-10-28-steady-typing.md). `on()` says whether keys go
/// so now, read at each press.
///
/// Never held back: a modifier (MODIFIER_KEYS), a repeat (KBDFLAGS_DOWN),
/// and Pause's EXTENDED1 Ctrl, whose sequence would come apart otherwise.
/// Anything sent that is not a held key's own release first sends every
/// press held back, in the order pressed; a held key's release first sends
/// the presses held back before it.
function keysWhenReleased({ on, set, clear, send }) {
  let held = [];
  const id = (flags, scancode) => keyId({ flags: flags & ~KBDFLAGS_DOWN, scancode });
  /// The first `n` presses held back, sent as presses.
  function sendFirst(n) {
    const out = held.slice(0, n);
    held = held.slice(n);
    for (const h of out) {
      if (h.timer !== null) clear(h.timer);
      send.key_down(h.flags, h.scancode);
    }
  }
  function flush() { sendFirst(held.length); }
  function key_down(flags, scancode) {
    const k = id(flags, scancode);
    if (!on() || flags & (KBDFLAGS_DOWN | KBDFLAGS_EXTENDED1) || MODIFIER_KEYS.has(k) || held.some((h) => h.id === k)) {
      flush();
      send.key_down(flags, scancode);
      return;
    }
    const entry = { id: k, flags, scancode, timer: null };
    entry.timer = set(() => {
      entry.timer = null;
      const at = held.indexOf(entry);
      if (at >= 0) sendFirst(at + 1);
    }, KEY_TAP_HOLD_MS);
    held.push(entry);
  }
  function key_up(flags, scancode) {
    const at = held.findIndex((h) => h.id === id(flags, scancode));
    if (at < 0) {
      flush();
      send.key_up(flags, scancode);
      return;
    }
    sendFirst(at);
    const [entry] = held.splice(0, 1);
    if (entry.timer !== null) clear(entry.timer);
    send.key_tap(entry.flags, entry.scancode);
  }
  return {
    key_down,
    key_up,
    flush,
    /// Every press held back forgotten, nothing sent: the session it was
    /// for is over.
    clear() {
      for (const h of held) if (h.timer !== null) clear(h.timer);
      held = [];
    },
  };
}

/// Whether `platform`, the page's `navigator.platform`, is macOS: the
/// page's one test of it, which picks the macOS texts and the macOS default
/// of `allScreensTab` together. HTML 8.10.1.1 lets a browser report another
/// platform "for privacy and compatibility", so this is what the browser
/// says it runs on, which is all a page can know.
export function macPlatform(platform) {
  return typeof platform === 'string' && /Mac/.test(platform);
}

/// The two ways Use all screens shows the tab's screen (item 6): an
/// ordinary window, or fullscreen as well, which is item 5. Stored as
/// `allScreensTab` in `remo.prefs` (store.mjs) and read by the flow from
/// its `connect` event's `tab`, both through `normaliseAllScreensTab`.
export const TAB_WINDOW = 'window';
export const TAB_FULLSCREEN = 'fullscreen';

/// `value` if it is one of the two, else the platform's default: the window
/// on macOS (`mac` true), where Cmd+Tab brings back only a fullscreen
/// window's own Space (spike 3), and fullscreen elsewhere until a desk pass
/// there. A closed set, read the way a theme is: `Boolean()` would read
/// `'false'` as on, and a value of the wrong shape must give the default
/// this platform was given for a reason.
export function normaliseAllScreensTab(value, mac) {
  if (value === TAB_WINDOW || value === TAB_FULLSCREEN) return value;
  return mac === true ? TAB_WINDOW : TAB_FULLSCREEN;
}

// The browser window's own numbers, for the tab in the window mode (item 6,
// "Measuring the tab's view"). Core never sees a window, only the views
// these give it, so none of this is a copy of core's geometry.

const GEOMETRY_KEYS = ['screenX', 'screenY', 'outerWidth', 'outerHeight', 'innerWidth', 'innerHeight'];
const finite = (v) => typeof v === 'number' && Number.isFinite(v);
const record = (v) => (v && typeof v === 'object' ? v : {});

/// A window's place and size, as CSSOM View 4 gives them: `screenX` and
/// `screenY`, the top left of the browser's frame (the client window, which
/// Window Management 3.2.7 places against the multi-screen origin),
/// `outerWidth` and `outerHeight`, the frame's size, and `innerWidth` and
/// `innerHeight`, the viewport's. A copy, since what a measure keeps must
/// not move with the window.
export function windowGeometry(win) {
  const w = record(win);
  return Object.fromEntries(GEOMETRY_KEYS.map((k) => [k, w[k]]));
}

/// Whether two `windowGeometry`s are the same window, all six numbers
/// equal. Nothing is no window. A number that could not be read equals
/// itself, so that a window which stays as it is is not measured again at
/// every event, whatever its last measure came to.
export function sameWindow(a, b) {
  if (!a || typeof a !== 'object' || !b || typeof b !== 'object') return false;
  return GEOMETRY_KEYS.every((k) => a[k] === b[k] || (Number.isNaN(a[k]) && Number.isNaN(b[k])));
}

/// What a trusted pointer event in the tab says of its viewport's corner on
/// the screens, `{ left, top, geometry }`: `screenX - clientX` and `screenY
/// - clientY`, rounded to whole CSS px, and a copy of the window's
/// `geometry` when it was taken, since it holds only for that. CSSOM View
/// 10 measures `clientX` from the viewport and `screenX` from the screen
/// area, and Chrome puts `MouseEvent.screenX` in `Window.screenX`'s space
/// (spike 2's companion read 1800, its `screenX`), which Window Management
/// does not say. `null` for a position that is not a number.
export function pointerSample(e, geometry) {
  const ev = record(e);
  if (![ev.clientX, ev.clientY, ev.screenX, ev.screenY].every(finite)) return null;
  return {
    left: Math.round(ev.screenX - ev.clientX),
    top: Math.round(ev.screenY - ev.clientY),
    geometry: windowGeometry(geometry),
  };
}

/// Where the tab's viewport starts on the screens, from its `geometry`
/// (`windowGeometry`) and the last `sample` (`pointerSample`), as `{ left,
/// top, from }`, by the first rule that applies:
/// 1. a sample taken at this same geometry: its corner, `from: 'pointer'`.
///    One taken at another is stale, the window moved or resized since;
/// 2. a window with nothing at its sides, `outerWidth` equal to
///    `innerWidth`, has all its chrome above the viewport: (`screenX`,
///    `screenY + outerHeight - innerHeight`), `from: 'chrome'`. That is
///    Chrome's layout on macOS as measured, no spec's, and it is wrong with
///    DevTools docked at the bottom, which a sample overrules. A fullscreen
///    window has no chrome, and gets item 5's (`screenX`, `screenY`);
/// 3. otherwise `{ error }`: chrome at the sides, a side panel for one,
///    leaves no rule, and a Connect clicked with the mouse gives case 1.
///
/// No spec says where the viewport sits inside the frame, and in an
/// ordinary window (`screenX`, `screenY`) is 87 CSS px too high, which the
/// Desk cannot tell, since both corners lie inside the screen. A number
/// that is not one, or a viewport larger than its window, which only a
/// zoom gives, is `{ error }` as a window not measured.
export function viewportCorner(geometry, sample) {
  const g = record(geometry);
  if (!GEOMETRY_KEYS.every((k) => finite(g[k])) || g.outerWidth < g.innerWidth || g.outerHeight < g.innerHeight) {
    return { error: UNMEASURED };
  }
  const s = record(sample);
  if (sameWindow(s.geometry, g) && finite(s.left) && finite(s.top)) return { left: s.left, top: s.top, from: 'pointer' };
  if (g.outerWidth === g.innerWidth) {
    return { left: g.screenX, top: g.screenY + g.outerHeight - g.innerHeight, from: 'chrome' };
  }
  return { error: UNPLACED + '; press Connect again with the mouse' };
}

/// `tabPlacement`'s answers, named once for the flow and the page, which
/// compare against them.
export const PLACEMENT_FILLS = 'fills';
export const PLACEMENT_INSIDE = 'inside';
export const PLACEMENT_OUTSIDE = 'outside';
const PLACEMENTS = [PLACEMENT_FILLS, PLACEMENT_INSIDE, PLACEMENT_OUTSIDE];

/// Where the tab's window is against `screen` (a ScreenDetailed, or a copy
/// of its numbers, read by name since a ScreenDetailed's are getters that a
/// spread does not copy), from the window's `screenX`, `screenY`,
/// `outerWidth` and `outerHeight`:
/// - `'fills'` (`PLACEMENT_FILLS`): exactly the screen's usable area
///   (`availLeft`, `availTop`, `availWidth`, `availHeight`), which is what
///   maximising gives;
/// - `'inside'` (`PLACEMENT_INSIDE`): within the screen's rectangle
///   (`left`, `top`, `width`, `height`), edges included;
/// - `'outside'` (`PLACEMENT_OUTSIDE`): across two screens, or hanging off
///   one, where the Desk's check that a view lies inside its screen, meant
///   for a fullscreen window measured wrong, would be what the user read;
/// - `null` when a number is missing or not finite: nothing to refuse or
///   advise on, and the Desk's check is the backstop.
/// A green-button full screen fills its screen too; nothing here tells it
/// from maximised.
export function tabPlacement(geometry, screen) {
  const g = record(geometry);
  const s = record(screen);
  const numbers = [
    g.screenX, g.screenY, g.outerWidth, g.outerHeight,
    s.availLeft, s.availTop, s.availWidth, s.availHeight, s.left, s.top, s.width, s.height,
  ];
  if (!numbers.every(finite)) return null;
  const { screenX: x, screenY: y, outerWidth: w, outerHeight: h } = g;
  if (x === s.availLeft && y === s.availTop && w === s.availWidth && h === s.availHeight) return PLACEMENT_FILLS;
  if (x >= s.left && y >= s.top && x + w <= s.left + s.width && y + h <= s.top + s.height) return PLACEMENT_INSIDE;
  return PLACEMENT_OUTSIDE;
}

/// What the page says when a window is not at 100% zoom, after
/// `Use all screens: ` at Connect. Cmd+0 resets to the default zoom, which
/// need not be 100% (Chromium, page_zoom.cc), hence the second way.
export const ZOOM_ADVICE = 'set the page zoom to 100% (Cmd+0 on macOS, Ctrl+0 elsewhere;'
  + ' if that does not give 100%, Settings → Appearance → Page zoom)';

/// What the page says, after `Use all screens: `, of a window in the
/// window mode that is not wholly on one screen (`PLACEMENT_OUTSIDE`): at
/// Connect, and again when the tab's view is measured, since the window
/// may have moved in between.
export const ONE_SCREEN_ADVICE = 'move this window fully onto one screen, then press Connect again';

/// What the page says, after `Use all screens: `, of a measure it cannot
/// use: numbers that cannot be a window, no ratios, or no Desk and no
/// refusal from one.
export const UNMEASURED = 'the windows could not be measured';

/// What the page says of a tab's window `viewportCorner` has no rule for:
/// the first half of its refusal at Connect, and the first line of the note
/// over the tab's view when it is measured again mid-session, each followed
/// by what to do there.
export const UNPLACED = "this window's page could not be placed on its screen";

/// When the window mode of Use all screens asks the server for the layout
/// its tab's window now needs (item 7,
/// docs/design/2026-09-29-use-all-screens-follow.md, "When" and "One
/// request at a time"). It is that mode's counterpart of `followWindow` and
/// `requestDesktopSize`'s wait, and takes their constants as `debounceMs`
/// and `waitMs`, with its clock injected as `debounce` takes one.
///
/// grd answers every layout it is sent, an unchanged one included, by
/// re-creating the surfaces of both monitors, so a drag of any length is
/// to be one request, and one request is in flight at a time:
/// - `changed()`: the tab's view was placed. A check runs `debounceMs`
///   after the last change.
/// - `flush()`: the window has been quiet for the settle. A check waiting
///   for its `debounceMs`, or for a retry, comes due now, since a second
///   300 ms on top of the settle's would leave this mode behind Fit.
/// - `answered()`: an `onResize` came. MS-RDPEDISP has no acknowledgement
///   (its one server-to-client PDU is the caps, 2.2.2.1): a layout (2.2.2.2)
///   is answered, when it is, by an RDPGFX ResetGraphics, which the page
///   sees as the next `onResize`, whatever it holds. It ends the request in
///   flight and releases a hold, and a check that came due meanwhile runs
///   now; one whose `debounceMs` has not passed yet runs when it has.
/// - `redirected()`: the request in flight is dropped with its wait,
///   without `kept`, since its answer would belong to a closed connection,
///   and checks are held until the next `answered()`.
/// - `stop()`: every timer cleared, nothing pending, and held again, as at
///   the start. It calls nothing, `idle` included, so nothing reaches the
///   next session's bar.
/// - `busy()`: a check waits, for its debounce, a retry or the release, or
///   a request is in flight.
///
/// It starts held, so a check that comes due before the login's first
/// `onResize` waits for it, and that resize is never taken for the answer
/// to a request made before it. `check()` is the page's. It answers
/// `'asked'` when a layout went out, and then `kept()` runs if `waitMs`
/// passes with no `answered()`; `'later'` while the window is settling or a
/// button is held, to be tried again after `debounceMs` or at `flush()`;
/// anything else when there is nothing to ask. A check that comes due while
/// held or while a request is in flight waits for `answered()`. `idle()`
/// runs each time `busy()` turns false, and at no other time, so the page
/// says its standing line there and nowhere in `check()`.
export function layoutFollower({ timers, debounceMs, waitMs, check, kept, idle }) {
  let held = true;
  let retry = null;
  let due = false;
  let wait = null;
  const busy = () => retry !== null || due || wait !== null;
  function clearRetry() {
    if (retry !== null) timers.clear(retry);
    retry = null;
  }
  function clearWait() {
    if (wait !== null) timers.clear(wait);
    wait = null;
  }
  // Every way in goes through here, so a turn to not busy is seen once,
  // after the whole of what caused it.
  function step(fn) {
    const before = busy();
    fn();
    if (before && !busy()) idle();
  }
  function run() {
    due = false;
    const answer = check();
    if (answer === 'asked') wait = timers.set(() => step(noAnswer), waitMs);
    else if (answer === 'later') retry = timers.set(() => step(comeDue), debounceMs);
  }
  function comeDue() {
    retry = null;
    if (held || wait !== null) due = true;
    else run();
  }
  function noAnswer() {
    wait = null;
    kept();
    if (due) run();
  }
  return {
    changed: () => step(() => {
      clearRetry();
      due = false;
      retry = timers.set(() => step(comeDue), debounceMs);
    }),
    flush: () => step(() => {
      if (retry === null) return;
      clearRetry();
      comeDue();
    }),
    answered: () => step(() => {
      clearWait();
      held = false;
      if (due) run();
    }),
    redirected: () => step(() => {
      clearWait();
      held = true;
    }),
    stop() {
      clearRetry();
      clearWait();
      due = false;
      held = true;
    },
    busy,
  };
}

/// `{ set, clear }` for `layoutFollower`'s `timers` that arms each timer on
/// every clock `clocks()` lists at that `set`, the tab's first, and runs it
/// on whichever fires first (item 7, "The follower's clocks"). With the tab
/// hidden its timers wake once a minute after the first (spike 2), and in
/// the window mode the tab is often hidden while the companion is in use,
/// whose timers kept their rate; on the tab's clock alone a check, and the
/// five seconds a request in flight holds every check behind, could run a
/// minute late. It is the ledger sweep's second clock (item 5) for one-shot
/// timers: the first to fire clears its twins and runs the function, and a
/// twin that fires anyway runs nothing, so the function runs once. The
/// handle holds each clock's own; `clear` clears every one. Nothing here
/// reads a time, so the two windows' time origins never meet.
export function eitherClock(clocks) {
  return {
    set(fn, ms) {
      const handle = { spent: false, armed: [] };
      for (const clock of clocks()) {
        const twin = { clock, id: null };
        twin.id = clock.set(() => {
          if (handle.spent) return;
          handle.spent = true;
          for (const other of handle.armed) if (other !== twin) other.clock.clear(other.id);
          fn();
        }, ms);
        handle.armed.push(twin);
      }
      return handle;
    },
    clear(handle) {
      if (!handle || handle.spent) return;
      handle.spent = true;
      for (const twin of handle.armed) twin.clock.clear(twin.id);
    },
  };
}

/// What the server holds pressed in a Use all screens session, and who
/// pressed it: one record shared by both views, so one set of rules
/// decides what goes on the wire (item 5, "Input"). Separate from the
/// one-window page's `heldKeys` and `pressedButtons`, so the tab's
/// window-level mouseup can never release a C button a second time.
///
/// `events(code, down, repeat)` is the page's mapping of a key to wire
/// events (`keyEvents` with its Swap Alt and Meta), and `send` carries
/// RdpController's own four methods, under their own names so the page's
/// adapter is a list of one-line forwards: `key_down(flags, scancode)`,
/// `key_up(flags, scancode)`, `mouse_button(button, down, x, y)` and
/// `mouse_move(x, y)`. A view is the Desk's index, the tab 0; a position is
/// `{ x, y }` in desktop pixels, which `desk.pointer` gives.
///
/// Keys (`key({ view, code, down, repeat, focused, meta })`, `code` the physical
/// KeyboardEvent.code):
/// - held by keyId, each with the view that pressed it; a release replays
///   the press's flags, since without them it names another key;
/// - a press that arrives in a document without the focus is dropped. Spike
///   2 had 4 of 1,076, all modifiers after a Cmd+Tab back, whose releases
///   never came;
/// - a release goes out for a key that is held, from whichever view, and
///   for nothing else: a key never pressed has nothing to let go of;
/// - when physical Command comes up, the view's other keys, less the
///   modifiers, are released first. macOS sends no keyup for a key pressed
///   while Command is held, and the one-window page has the same rule;
/// - when physical Command comes down, `commandDown(view)`, the view's other
///   keys, less the modifiers, go to `send.unheard(flags, scancode)`, since
///   macOS sends no keyup for a key let go under Command whenever it was
///   pressed (Q1-23 in docs/audit/2026-11-06-release-review/). The record
///   keeps them, and their keyup, if it comes, goes to `send.key_up` as
///   ever, which the page's gate makes nothing of;
/// - a press goes to `send.key_down(flags, scancode, meta)` with the key's
///   own `meta`, its event's metaKey, true when Command was down, so the
///   page can send it whole on a Mac (R2-02 in
///   docs/audit/2026-11-06-release-review/).
///
/// Buttons (`pointerDown`, `pointerUp`, `move`):
/// - a button belongs to the view whose press pressed it, and only that
///   view's release lets it go. With pointer capture a drag's moves and its
///   release go to the window it began in, past its edge (spike 2);
/// - a move from another view while a button is held is dropped: spike 2's
///   companion got one, 10 px behind the drag in the tab;
/// - nothing but `pointerDown` presses. A move carries no buttons here,
///   because Chromium fills `buttons` from the live state at a mouseenter;
/// - a `pointerUp` without a position, one the page could not map, lets
///   the button go where the pointer last went: it is still the release.
///
/// `beforeWheel(view, pos)` moves the pointer to the wheel's position when
/// it is not there already, under the same rule as a move: the wheel carries
/// no position, and a window that is not key gets no moves on macOS.
/// `release(view)` lets go of everything that view pressed, keys first,
/// buttons where the pointer last went: that view's window's blur, its
/// document hidden, its fullscreen exit, the companion's pagehide.
/// `releaseButtons(view)` lets go of that view's buttons alone, the same
/// way, for a pointer stream that ended without its pointerup: a
/// pointercancel, or pointer capture lost first.
/// `clear()` forgets it all without a word, for a redirect or a new
/// session, and `heldKeys(view)` counts for Statistics.
/// `heldButtons(view)` counts the buttons held in `view`, and
/// `heldButtons()` those held in either view: the window mode asks for no
/// layout while either holds one (item 7), since a reset under a drag would
/// move what the drag carries, and a view lets a Command held back go before
/// a pointer stream's end lets go of its own buttons, and only then.
export function inputRecord({ events, send }) {
  const keys = new Map();
  const buttons = new Map();
  let last = null;
  const otherHolds = (view) => [...buttons.values()].some((owner) => owner !== view);
  const goTo = (pos) => { last = { x: pos.x, y: pos.y }; };
  function releaseKeys(view, keep) {
    for (const [id, k] of [...keys]) {
      if (k.view !== view || (keep && keep(id))) continue;
      keys.delete(id);
      send.key_up(k.flags, k.scancode);
    }
  }
  function move(view, pos) {
    if (otherHolds(view)) return;
    goTo(pos);
    send.mouse_move(pos.x, pos.y);
  }
  function releaseButtons(view) {
    for (const [button, owner] of [...buttons]) {
      if (owner !== view) continue;
      buttons.delete(button);
      send.mouse_button(button, false, last.x, last.y);
    }
  }
  return {
    key({ view, code, down, repeat, focused, meta }) {
      if (down && !focused) return;
      if (!down && (code === 'MetaLeft' || code === 'MetaRight')) {
        releaseKeys(view, (id) => MODIFIER_KEYS.has(id));
      }
      for (const ev of events(code, down, Boolean(repeat))) {
        const k = { flags: ev.flags, scancode: ev.scancode };
        const id = keyId(k);
        if (ev.down) {
          keys.set(id, { view, ...k });
          send.key_down(pressFlags(ev), k.scancode, meta === true);
        } else if (keys.delete(id)) {
          send.key_up(k.flags, k.scancode);
        }
      }
    },
    commandDown(view) {
      for (const [id, k] of keys) {
        if (k.view === view && !MODIFIER_KEYS.has(id)) send.unheard(k.flags, k.scancode);
      }
    },
    pointerDown(view, button, pos) {
      buttons.set(button, view);
      goTo(pos);
      send.mouse_button(button, true, pos.x, pos.y);
    },
    pointerUp(view, button, pos) {
      if (buttons.get(button) !== view) return;
      buttons.delete(button);
      if (pos) goTo(pos);
      send.mouse_button(button, false, last.x, last.y);
    },
    move,
    beforeWheel(view, pos) {
      if (last && last.x === pos.x && last.y === pos.y) return;
      move(view, pos);
    },
    release(view) {
      releaseKeys(view);
      releaseButtons(view);
    },
    releaseButtons,
    heldButtons(view) {
      if (view === undefined) return buttons.size;
      return [...buttons.values()].filter((owner) => owner === view).length;
    },
    clear() {
      keys.clear();
      buttons.clear();
      last = null;
    },
    heldKeys(view) {
      let n = 0;
      for (const k of keys.values()) if (k.view === view) n++;
      return n;
    },
  };
}

/// A bare Command held back, on macOS in every session. In Use all screens
/// since item 5 ("A bare Command is held back"): every Cmd+Tab in spike 2
/// left a Command press whose release never came, 12 from step 6 on, and
/// forwarded as it came each would leave Super held on the server. In one
/// monitor and A since decision 12 of docs/design/2026-09-28-clipboard.md
/// was amended on 2026-10-02: there a Cmd+Tab away arrives as a whole tap
/// before the window's blur, and forwarded as it came it opened GNOME's
/// Activities.
///
/// It sits in front of `inputRecord`: `key(k)` takes the record's key
/// shape and returns what to hand the record, in order. It goes by the
/// physical `MetaLeft`/`MetaRight`, whatever Swap Alt and Meta sends for them.
/// - Command's press is held back, until another key's press comes with
///   it, or the page calls `flush()` before a press, a release (a
///   pointerup's, or a pointer stream's end that lets a button go), a
///   wheel or a lock key in either view (GNOME drags a window with Super
///   held, with the swap on Alt-click matters the same way, and mutter
///   forgets an overlay-key-only Super at a button event, so one held past
///   it would go out as a bare tap). Then the press goes out first, still
///   the view's that took it.
/// - Command's own release with nothing in between is a press and a
///   release: a Super tap, GNOME's Activities.
/// - A release of another key in between, which comes through at once,
///   makes it no tap: its release sends nothing. Mutter clears its
///   overlay-key-only state on any event of another key while the overlay
///   key is down, a release as much as a press
///   (`process_special_modifier_key`, src/core/keybindings.c, main at
///   888a7b7d, read 2026-09-27,
///   https://gitlab.gnome.org/GNOME/mutter/-/commit/888a7b7dac0c58612007c46bbad75de9f9437f48),
///   so a real keyboard would open nothing either. (A decision: the
///   design names only the case with nothing in between.)
/// - `drop(view)`, at that view's blur and the other releases the record
///   has, forgets a press held back there, so a Command dropped by a blur
///   sends nothing at all. `clear()` forgets every one.
/// - A Command press without the focus is not held: it goes straight on,
///   for the record to drop. After a Cmd+Tab back spike 2 had such presses
///   with no release, in a window that had blurred already, so nothing
///   would drop one held here, and it would swallow the next Command, the
///   real one: Cmd+A would reach the server as A.
///
/// `metaGate({ ctrlChords: true })` adds the clipboard's Mac keys (decision
/// 2 of docs/design/2026-09-28-clipboard.md): Cmd+C, Cmd+X and Cmd+V go out
/// as Control and the same letter, Shift kept. The page uses it on macOS in
/// a session that shares the clipboard, in one monitor and A as well as C
/// (decision 12); without it every rule above is as it was.
/// - Shift, Alt or Control pressed under a held-back Command goes through
///   and leaves Command held, so that Cmd+Shift+V is Shift, Ctrl, V.
/// - C, X or V pressed under Command goes out as ControlLeft, then the
///   letter. A Command that went out already (after Cmd+A, say) is let go
///   first, after the keys pressed under it, for which macOS sends no keyup.
/// - macOS sends no keyup for the letter either, so a second press of one of
///   the three under the same Command lets the one down go first. When
///   Command comes up the letters go, then ControlLeft, and Command sends
///   nothing: it stood for Control.
/// - Any other key's press under Command, and a `flush()`, let the chord go
///   (letters, then ControlLeft) and then send Command, since Command then
///   stands for itself.
/// - A key's `meta`, the event's own `metaKey` where the page passes it,
///   overrules what the gate heard. `false` on a key while the gate holds a
///   Command means its release was lost: what that Command sent is let go,
///   and the key is taken as it is, since a stale Command would turn every
///   later C into Ctrl+C, an interrupt in a terminal. `true` on C, X or V
///   with no Command heard makes it a chord still: after a Cmd+Tab back the
///   Command press came to a window without the focus and the record
///   dropped it (spike 2), and the Cmd+V that follows is a paste.
/// The ControlLeft is an ordinary held key downstream, the view's that
/// pressed the letter, so every rule that lets a view's keys go lets it
/// go; `drop(view)` forgets the gate's own part.
///
/// `metaGate({ holdTap: true })` holds a bare Command tap back too, since
/// a Cmd+Tab away reaches the page as exactly that: Command down and up,
/// the Tab kept by macOS for its switcher, and the window's blur 5 to 12 ms
/// after the release (the desk, 2026-10-01, in one window and in a window
/// that is not fullscreen). Sent at the release, it opened GNOME's
/// Activities on every Cmd+Tab away. The tap waits: `tapPending()` says
/// one does, the page takes it with `takeTap()` once its wait is over with
/// the window still focused, `drop(view)` or `clear()` forgets it, and any
/// key or `flush()` before then sends it first, so nothing overtakes it.
export function metaGate(options) {
  const ctrlChords = Boolean(options) && options.ctrlChords === true;
  const holdTap = Boolean(options) && options.holdTap === true;
  // A bare Command tap held back (holdTap): its press and its release.
  let tap = null;
  function takeTap() {
    const out = tap || [];
    tap = null;
    return out;
  }
  // Each Command down, by code: its press, whether that press is on the
  // server, and whether another key's event came since.
  const commands = new Map();
  // Keys pressed while a Command was on the server, by code, with their
  // view: macOS sends no keyup for them, and a chord lets them go before it
  // lets Command go.
  const under = new Map();
  // The chord on the server: its letters by code, with their view, and the
  // view whose ControlLeft it pressed.
  let chord = null;
  const isCommand = (code) => code === 'MetaLeft' || code === 'MetaRight';
  const release = (view, code) => ({ view, code, down: false, focused: true });
  const between = () => { for (const c of commands.values()) c.between = true; };
  function endChord() {
    if (!chord) return [];
    const out = [...chord.letters].map(([code, view]) => release(view, code));
    out.push(release(chord.view, 'ControlLeft'));
    chord = null;
    return out;
  }
  function sendCommands() {
    const out = [];
    for (const c of commands.values()) {
      if (!c.sent) { c.sent = true; out.push(c.press); }
    }
    return out;
  }
  function flush() {
    return [...takeTap(), ...endChord(), ...sendCommands()];
  }
  function releaseCommands() {
    const out = [...under].map(([code, view]) => release(view, code));
    under.clear();
    for (const [code, c] of commands) {
      if (c.sent) { c.sent = false; out.push(release(c.press.view, code)); }
    }
    return out;
  }
  function chordKey(k) {
    between();
    if (chord && chord.letters.has(k.code) && k.repeat) return [k];
    const out = releaseCommands();
    if (chord) {
      for (const [code, view] of chord.letters) out.push(release(view, code));
      chord.letters.clear();
    } else {
      chord = { view: k.view, letters: new Map() };
      out.push({ view: k.view, code: 'ControlLeft', down: true, repeat: false, focused: k.focused });
    }
    chord.letters.set(k.code, k.view);
    out.push(k);
    return out;
  }
  function key(k) {
    const held = takeTap();
    return held.length ? [...held, ...gateKey(k)] : gateKey(k);
  }
  function gateKey(k) {
    if (isCommand(k.code)) {
      if (k.down) {
        if (!k.focused) return [k];
        const c = commands.get(k.code);
        if (c) return c.sent ? [k] : [];
        if (k.repeat) return [k];
        const out = flush();
        commands.set(k.code, { press: k, sent: false, between: false });
        return out;
      }
      const c = commands.get(k.code);
      commands.delete(k.code);
      const out = [];
      if (!commands.size) {
        out.push(...endChord());
        under.clear();
      }
      if (!c || c.sent) return [...out, k];
      if (c.between) return out;
      if (holdTap) {
        tap = [c.press, k];
        return out;
      }
      return [...out, c.press, k];
    }
    if (ctrlChords && k.meta === false && (commands.size || chord)) {
      const lost = [...endChord(), ...releaseCommands()];
      commands.clear();
      return [...lost, ...gateKey(k)];
    }
    if (k.down) {
      const commandDown = commands.size > 0 || (ctrlChords && k.meta === true);
      if (ctrlChords && commandDown) {
        if (CHORD_MODIFIERS.has(k.code)) { between(); return [k]; }
        if (CTRL_CHORD_LETTERS.has(k.code) && k.focused) return chordKey(k);
      }
      const out = flush();
      if (ctrlChords && commands.size && k.focused) under.set(k.code, k.view);
      out.push(k);
      return out;
    }
    between();
    if (chord) chord.letters.delete(k.code);
    under.delete(k.code);
    return [k];
  }
  return {
    key,
    flush,
    tapPending: () => tap !== null,
    takeTap,
    drop(view) {
      for (const [code, c] of [...commands]) if (c.press.view === view) commands.delete(code);
      for (const [code, v] of [...under]) if (v === view) under.delete(code);
      if (chord && chord.view === view) chord = null;
      if (tap && tap[0].view === view) tap = null;
    },
    clear() {
      commands.clear();
      under.clear();
      chord = null;
      tap = null;
    },
  };
}

/// How long a bare Command tap the gate holds (`metaGate`'s `holdTap`)
/// waits for its window's blur before it goes out: a Cmd+Tab away blurs the
/// window 5 to 12 ms after Command's release (the desk, 2026-10-01), and a
/// tap that waits this long still opens Activities without a delay anyone
/// would notice.
export const TAP_GRACE_MS = 100;

/// The letters a Command chord sends with Control instead (decision 2):
/// copy, cut and paste.
const CTRL_CHORD_LETTERS = new Set(['KeyC', 'KeyX', 'KeyV']);

/// What may come between Command and one of those letters without sending
/// Command: Shift for a terminal's Ctrl+Shift+C and Ctrl+Shift+V, and Alt
/// and Control, which leave the letter a chord of its own.
const CHORD_MODIFIERS = new Set(['ShiftLeft', 'ShiftRight', 'AltLeft', 'AltRight', 'ControlLeft', 'ControlRight']);

/// Where a user who denied window management can take it back: the reset
/// is under the site-information icon (spike 2's permissionAdvice).
export const RESET_ADVICE = 'to allow it, reset the permission under the site information icon,'
  + ' left of the address bar';

/// `allScreensUnavailable`'s reason for a denied grant. It is here rather
/// than in store.mjs, which imports this file, so the flow can name it.
export const SITE_BLOCKED = "blocked in site settings";

/// A reason C cannot run, with the reset after it when the reason is the
/// denied grant, and only then: the one place that decides, for the card's
/// title and Connect's refusal alike. Another reason can come first with
/// the grant denied too (the screen count is checked before it), and then
/// "to allow it" would have nothing to refer to.
export function withResetAdvice(reason) {
  return reason === SITE_BLOCKED ? reason + '; ' + RESET_ADVICE : reason;
}

/// Whether any window in `ratios` (`[{ window, screen }]`: its
/// devicePixelRatio and its screen's ScreenDetailed.devicePixelRatio) is
/// zoomed. A window's ratio includes page zoom (CSSOM View) and a screen's
/// does not, and the layout mixes a window's CSS pixels with screen
/// coordinates, which page zoom does not scale, so C takes a window only at
/// 100%: its ratio equal to its screen's. A ratio that is not a positive
/// number was not measured, and counts as zoomed rather than as a pass.
/// The tolerance is for a ratio that reaches the page through a float; the
/// nearest zoom level to 100% is a tenth away. Anything but an array is
/// nothing to check.
export function zoomed(ratios) {
  if (!Array.isArray(ratios)) return false;
  const measured = (v) => typeof v === 'number' && Number.isFinite(v) && v > 0;
  return ratios.some((r) => {
    if (!r || !measured(r.window) || !measured(r.screen)) return true;
    return Math.abs(r.window - r.screen) > r.screen * 1e-6;
  });
}

/// The `window.open` features for the companion on `screen` (a
/// ScreenDetailed of the other screen): spike 2's rectangle, half the
/// screen's usable area and centred on it, so that both Chrome's
/// largest-intersection match and its clamp to the work area keep the
/// window on that screen. At least 200 each way, as spike 2 asked.
///
/// No value is ever 0: Chrome does not tell a 0 from a value left out, and
/// places such a window on the opener's display (web_contents_impl.cc,
/// `WebContentsImpl::ShowCreatedWindow`). In the fullscreen choice that
/// drops the tab's fullscreen; in the window mode nothing there is
/// fullscreen, and the flow ends at `companionPlaced` all the same, with the
/// companion on the wrong screen. A centre that falls on 0 is moved to 1.
/// And never `noopener`: the tab builds the companion's document and needs
/// the handle `window.open` returns.
///
/// `null` for a screen whose usable area is not four numbers, where a NaN in
/// the string would be as unspecified as a 0; the page opens nothing.
export function companionFeatures(screen) {
  const s = screen && typeof screen === 'object' ? screen : {};
  const area = [s.availLeft, s.availTop, s.availWidth, s.availHeight];
  if (!area.every((v) => typeof v === 'number' && Number.isFinite(v))) return null;
  const nonzero = (v) => (v === 0 ? 1 : v);
  const width = Math.max(200, Math.round(s.availWidth / 2));
  const height = Math.max(200, Math.round(s.availHeight / 2));
  const left = nonzero(Math.round(s.availLeft + (s.availWidth - width) / 2));
  const top = nonzero(Math.round(s.availTop + (s.availHeight - height) / 2));
  return `popup,left=${left},top=${top},width=${width},height=${height}`;
}

/// How every message C writes to #status starts, which
/// tools/browser_repro.py matches. It is `ALL_SCREENS` (store.mjs) and a
/// colon; store.test.mjs holds the two together.
export const ALL_SCREENS_PREFIX = 'Use all screens: ';

/// How Use all screens lets its windows settle: measure once neither window
/// has had a resize for 300 ms, or 2 s after the companion went fullscreen
/// at most.
/// fullscreenchange fires before the final size (spike 2: the tab read
/// 1200x1086 at the event and 1800x1130 3 ms later; the companion read
/// three sizes within 62 ms).
export const SETTLE_QUIET_MS = 300;
export const SETTLE_MAX_MS = 2000;

/// How long a settle that began at `since` and last saw a resize at `last`
/// has still to wait at `now`: the quiet wait, capped by the longest settle.
/// Done at zero or below. The flow's settle and the page's `settleWindow`
/// both read it, so the rule is written once.
export function settleLeft(since, last, now) {
  return Math.min(last + SETTLE_QUIET_MS, since + SETTLE_MAX_MS) - now;
}

/// A Use all screens view's note, from what holds for it, most pressing
/// first: being away (its own note, or the way back to fullscreen), the
/// hint, a screen the server gave no monitor. `at` is 'stage' for an away
/// note of its own (laid over what the stage shows, since the box keeps its
/// last placement), 'window' for the way back to fullscreen (laid over what
/// the view's window shows: its box keeps the size it was measured at in
/// fullscreen, which the window, back at its own size, shows a part of, and
/// the note centred in it lay outside that part; R1-45 of
/// docs/audit/2026-11-06-release-review/), 'top' for a hint line alone, else
/// undefined; `button` whether the note is one, which only an away note can
/// be.
export function viewNote(view) {
  const lines = [];
  if (view.away) lines.push(...(view.awayNote ? view.awayNote.lines : ['click to return to fullscreen']));
  lines.push(...view.hint);
  if (view.unserved) lines.push('the server gave this screen no monitor');
  let at;
  if (view.away) at = view.awayNote ? 'stage' : 'window';
  else if (view.hintLine && !view.unserved) at = 'top';
  return { lines, at, button: Boolean(view.away && (!view.awayNote || view.awayNote.button)) };
}

/// KeyboardEvent.key values that are modifier keys (UI Events KeyboardEvent
/// key Values, "Modifier Keys", with the legacy Hyper and Super). A keydown
/// of one of these never starts the companion's fullscreen: spike 2 saw
/// modifier keydowns reach the companion while no page had the focus.
const MODIFIER_KEY_VALUES = new Set([
  'Alt', 'AltGraph', 'CapsLock', 'Control', 'Fn', 'FnLock', 'Meta', 'NumLock',
  'ScrollLock', 'Shift', 'Symbol', 'SymbolLock', 'Hyper', 'Super',
]);

/// Use all screens' windows phase, from Connect to a live session (item 5,
/// "The flow" and "Failures before the session is live"), as a reducer:
/// `(state, event)` to `{ state, actions, status }`. The page performs the
/// actions, in order, and reports what the browser did as the next events;
/// nothing here touches a window. `state` starts as `null` and is whatever
/// the last call returned, kept across sessions so each attempt's
/// companion gets a new name. `status` is `null` to leave the text as it
/// is, or `{ on, text }` for #status on the card (`card`) or the session
/// bar's status line (`bar`).
///
/// Two modes (item 6), chosen by the `connect` event's `tab` and kept for
/// the attempt. `TAB_FULLSCREEN` is item 5, step for step. `TAB_WINDOW`
/// leaves the tab an ordinary window: the companion opens in Connect's own
/// click, on its transient activation (HTML, "the rules for choosing a
/// navigable"), and nothing asks for the tab's fullscreen; a window not
/// wholly on one screen is refused first; the texts are item 5's one-click
/// ones everywhere, since check 2 found the companion opening with the
/// focus with nothing attached to Chrome, with the maximise advice while
/// the tab does not fill its screen; and Esc is locked in the companion
/// alone, since Keyboard Lock needs fullscreen (WICG Keyboard Lock 3.2).
///
/// Events, `{ type, ... }`:
/// - `connect`: Connect pressed with `ALL_SCREENS` chosen, after the host
///   and the secure origin passed. `unavailable` is
///   `allScreensUnavailable` of what the page read, with the tab's ratios;
///   `fullscreen` whether the tab already is; `permission` the
///   window-management state; `other` the other screen's label; `mac`
///   whether this is macOS; `tab` the mode, read by
///   `normaliseAllScreensTab(tab, mac)` as the prefs read it; `placement`
///   the tab's `tabPlacement` against its screen, which only the window
///   mode reads; `who` the session's name; `nonce` unique to this page
///   load, part of the companion's name.
/// - `screensGiven` (`labels`, `unavailable` read again with the screens)
///   and `screensRefused` (`name`): how `getScreenDetails()` settled.
/// - `tabFullscreen`, `tabFullscreenRefused` (`name`): the tab's
///   requestFullscreen.
/// - `companionOpened`, `companionBlocked`: window.open's handle, or null.
/// - `companionPlaced` (`sameScreen`): its currentScreen, read after its
///   first resize or currentscreenchange, never at the open.
/// - `companionFocus`, `companionBlur` (its window's blur, which only the
///   window mode reads), `companionPointerdown`, and `key` (`view`, `key`
///   the KeyboardEvent.key, `focused` its document's hasFocus()).
/// - `companionFullscreen` (`now`), `companionFullscreenRefused` (`name`).
/// - `resized` (`now`, and `view`, 0 for the tab's window and 1 for the
///   companion's; the tab's, in the window mode, with its `placement` as
///   `connect` has it, which a key left out reads as not read) and `tick`
///   (`now`), after `wake`. Only the tab's says anything of the tab's
///   window, and one that names no window only settles.
/// - `measured`: `ratios` as `zoomed` takes them, and `monitors`, the
///   Desk's, or `error`, its refusal.
/// - `live`, `failed` (`error`): how the connect() attempt settled; `closed`
///   (`error`): its session ended before it settled, which stops the flow
///   and cancels the attempt, so that a late controller is freed.
/// - `fullscreenExit` (`view`), `companionClosed` (its pagehide),
///   `screensChanged`, `cancel` (the bar's Disconnect, reading Cancel).
/// - `ended`: a live session is over and the page has closed its windows.
///
/// Actions, `{ type, ... }`: `askScreens`; `tabFullscreen` (requestFullscreen
/// on the tab's current screen); `openCompanion` (`name`, with
/// companionFeatures; the page puts the companion's runtime guards on as it
/// opens it); `installGuards` (the tab's, once its one open is done);
/// `showSession`;
/// `lockEscape` (`view`: Keyboard Lock of Escape in that window, for both
/// once both are fullscreen, the condition check 1 locked them under with
/// no prompt; check 1 locked each from a click in that window, and these
/// follow the companion's fullscreen instead, a difference only the desk
/// check can read; in the window mode the companion's alone); `companion`
/// (`button`, `lines`: the companion's full-window button, or with `button`
/// false a note over its view); `disconnectLabel` (`text`);
/// `companionFullscreen` (requestFullscreen on the companion's own
/// documentElement and screen, from the handler of the event that asked);
/// `wake` (`inMs`, then a `tick`); `measure` (read each window's settled
/// geometry and ratios, build the Desk, report `measured`); `connect`
/// (`monitors`, through connectAttempts); and to undo, in this order,
/// `cancelConnect`, `closeCompanion`, `exitFullscreen`, `removeGuards`,
/// `freeDesk`, `showCard`.
///
/// Every failure before the session is live closes the companion if it is
/// open, takes the tab out of fullscreen if it is fullscreen, and brings the
/// card back with the reason, so none leaves a window behind. A second
/// Connect, Cancel, and Esc in either window give up; there is no timeout,
/// which would end fullscreen under someone still reading the instruction.
/// A companion requestFullscreen that is refused keeps its button. A
/// monitor left of the primary is not refused: the second of item 5's early
/// checks passed. Something the page made for a flow that has moved on (a
/// fullscreen granted late, a window, a Desk) is undone when it is
/// reported.
export function allScreensFlow(state, event) {
  const s = state && typeof state === 'object' && typeof state.phase === 'string'
    ? state : { phase: 'idle', attempts: 0 };
  const e = event && typeof event === 'object' ? event : {};
  const none = { state: s, actions: [], status: null };
  const windowsPhase = ['fullscreen', 'opening', 'waiting', 'settling', 'measuring', 'connecting'].includes(s.phase);

  // Reports of what the page made for a flow that is no longer asking.
  if (e.type === 'tabFullscreen' && s.phase !== 'fullscreen') {
    return s.tabFullscreen ? none : { ...none, actions: [{ type: 'exitFullscreen' }] };
  }
  if (e.type === 'companionOpened' && s.phase !== 'opening') {
    return { ...none, actions: [{ type: 'closeCompanion' }] };
  }
  if (e.type === 'measured' && s.phase !== 'measuring') {
    return Array.isArray(e.monitors) ? { ...none, actions: [{ type: 'freeDesk' }] } : none;
  }

  if (s.phase === 'idle') return e.type === 'connect' ? start(s, e) : none;
  if (s.phase === 'asking') {
    if (e.type === 'connect') return e.permission === 'granted' ? start(s, e) : asking(s);
    if (e.type === 'screensGiven') {
      const labels = Array.isArray(e.labels) ? e.labels : [];
      return {
        state: idle(s), actions: [],
        status: e.unavailable
          ? card(ALL_SCREENS_PREFIX + e.unavailable)
          : card(ALL_SCREENS_PREFIX + `found ${labels.join(' and ')}; press Connect again`, 'said'),
      };
    }
    if (e.type === 'screensRefused') {
      return {
        state: idle(s), actions: [],
        status: card(ALL_SCREENS_PREFIX + (e.name === 'NotAllowedError'
          ? 'window management was not allowed; ' + RESET_ADVICE
          : `the browser gave no screens: ${e.name}`)),
      };
    }
    return none;
  }
  if (s.phase === 'live') return e.type === 'ended' ? { state: idle(s), actions: [], status: null } : none;
  if (!windowsPhase) return none;

  // Anything in the windows phase can end it. A cancel the page sends
  // with `text` (the wasm's panic) is said in those words, which the card
  // reads as they were written, never as a Cancel the person pressed.
  const other = s.env.other;
  if (e.type === 'cancel' && typeof e.text === 'string') return stop(s, e.text);
  if (e.type === 'connect' || e.type === 'cancel'
      || (e.type === 'key' && e.key === 'Escape' && e.focused === true)) {
    return stop(s, ALL_SCREENS_PREFIX + 'cancelled');
  }
  if (e.type === 'screensChanged') {
    return stop(s, ALL_SCREENS_PREFIX + 'the screens changed before the session started');
  }
  if (e.type === 'companionClosed' && s.companion) {
    return stop({ ...s, companion: false },
      ALL_SCREENS_PREFIX + `the window on ${other} was closed before the session started`);
  }
  if (e.type === 'fullscreenExit' && e.view === 0 && s.tabFullscreen) {
    return stop({ ...s, tabFullscreen: false },
      ALL_SCREENS_PREFIX + 'this window left fullscreen before the session started');
  }
  if (e.type === 'fullscreenExit' && e.view === 1 && s.companionFullscreen) {
    return stop(s, ALL_SCREENS_PREFIX + `the window on ${other} left fullscreen before the session started`);
  }
  if (e.type === 'companionPlaced' && e.sameScreen === true && s.companion) {
    return stop(s, ALL_SCREENS_PREFIX
      + 'the browser put the second window on this screen, so windows cannot be placed here');
  }

  switch (s.phase) {
    case 'fullscreen':
      if (e.type === 'tabFullscreen') {
        return {
          state: { ...s, phase: 'opening', tabFullscreen: true },
          actions: [{ type: 'openCompanion', name: s.name }], status: null,
        };
      }
      if (e.type === 'tabFullscreenRefused') {
        return stop(s, ALL_SCREENS_PREFIX + `the browser refused fullscreen: ${e.name}`);
      }
      return none;
    case 'opening':
      if (e.type === 'companionOpened') {
        const lines = [`click to show ${s.env.who} on this screen`];
        if (twoClicks(s)) lines.push('the first click only brings this window forward');
        return {
          state: { ...s, phase: 'waiting', companion: true, guards: true, session: true },
          actions: [
            { type: 'installGuards' },
            { type: 'showSession' },
            { type: 'companion', button: true, lines },
            { type: 'disconnectLabel', text: 'Cancel' },
          ],
          status: bar(waitingText(s)),
        };
      }
      if (e.type === 'companionBlocked') {
        return stop(s, ALL_SCREENS_PREFIX + 'the browser blocked the second window');
      }
      return none;
    case 'waiting': {
      const clickAgain = { type: 'companion', button: true, lines: ['click again to make this window fullscreen'] };
      const windowMode = s.env.tab === TAB_WINDOW;
      if (e.type === 'companionFocus') {
        // On macOS a focus is a click the key-window rule swallowed (spike
        // 2). The window mode's companion opens with the focus (check 2),
        // so there only a focus after a blur is one: after a click on the
        // tab, which is what maximising it is.
        if (!s.env.mac || (windowMode && !s.companionBlurred)) return none;
        return { state: windowMode ? { ...s, companionBlurred: false } : s, actions: [clickAgain], status: null };
      }
      if (e.type === 'companionBlur') return windowMode ? { ...none, state: { ...s, companionBlurred: true } } : none;
      if (e.type === 'resized' && windowMode && e.view === 0) {
        // The advice goes once the window fills its screen, and comes back
        // if it is moved off it.
        const t = { ...s, placement: placementOf(e.placement) };
        const text = waitingText(t);
        return { state: t, actions: [], status: text === waitingText(s) ? null : bar(text) };
      }
      if (e.type === 'companionFullscreenRefused') return { ...none, actions: [clickAgain] };
      const activates = e.type === 'companionPointerdown'
        || (e.type === 'key' && e.view === 1 && e.focused === true && typeof e.key === 'string'
            && !MODIFIER_KEY_VALUES.has(e.key));
      if (activates) return { ...none, actions: [{ type: 'companionFullscreen' }] };
      if (e.type === 'companionFullscreen') {
        // Both windows are fullscreen from here, the condition check 1
        // locked them under, in its order. In the window mode the tab never
        // is, and Keyboard Lock works only in fullscreen (WICG Keyboard Lock
        // 3.2 and 4.2), so its Esc reaches the page as any other key.
        const locks = [{ type: 'lockEscape', view: 1 }];
        if (!windowMode) locks.push({ type: 'lockEscape', view: 0 });
        return {
          state: { ...s, phase: 'settling', companionFullscreen: true, settle: { since: e.now, last: e.now } },
          actions: [
            ...locks,
            { type: 'companion', button: false, lines: ['connecting…'] },
            { type: 'wake', inMs: SETTLE_QUIET_MS },
          ],
          status: bar('connecting…'),
        };
      }
      return none;
    }
    case 'settling': {
      if (e.type !== 'resized' && e.type !== 'tick') return none;
      const settle = e.type === 'resized' ? { ...s.settle, last: e.now } : s.settle;
      const left = settleLeft(settle.since, settle.last, e.now);
      if (!(left > 0)) return { state: { ...s, phase: 'measuring', settle }, actions: [{ type: 'measure' }], status: null };
      return { state: { ...s, settle }, actions: [{ type: 'wake', inMs: Math.ceil(left) }], status: null };
    }
    case 'measuring': {
      if (e.type !== 'measured') return none;
      const t = { ...s, desk: Array.isArray(e.monitors) };
      if (!Array.isArray(e.ratios)) return stop(t, ALL_SCREENS_PREFIX + UNMEASURED);
      if (zoomed(e.ratios)) return stop(t, ALL_SCREENS_PREFIX + ZOOM_ADVICE);
      if (e.error) return stop(t, ALL_SCREENS_PREFIX + e.error);
      if (!t.desk) return stop(t, ALL_SCREENS_PREFIX + UNMEASURED);
      return {
        state: { ...t, phase: 'connecting', connecting: true },
        actions: [{ type: 'connect', monitors: e.monitors }], status: null,
      };
    }
    case 'connecting':
      if (e.type === 'live') {
        return {
          state: { ...s, phase: 'live', connecting: false },
          actions: [{ type: 'disconnectLabel', text: 'Disconnect' }],
          status: bar(''),
        };
      }
      if (e.type === 'failed') return stop({ ...s, connecting: false }, `Connection failed: ${e.error}`);
      if (e.type === 'closed') return stop(s, `Connection failed: ${e.error}`);
      return none;
    default:
      return none;
  }
}

function idle(s) {
  return { phase: 'idle', attempts: s.attempts };
}

/// The card's status line, `kind` saying what its box under the card is
/// (`cardBox`): 'failed' for a refusal or a failure, 'said' for a step the
/// person takes before Connect goes on.
function card(text, kind = 'failed') {
  return { on: 'card', text, kind };
}

function bar(text) {
  return { on: 'bar', text };
}

function asking(s) {
  return {
    state: { ...idle(s), phase: 'asking' },
    actions: [{ type: 'askScreens' }],
    status: card(ALL_SCREENS_PREFIX + "allow window management in the browser's prompt", 'said'),
  };
}

/// The bar's instruction while the companion waits for its click: item 5's
/// two clicks on macOS in the fullscreen choice, else one; in the window
/// mode, after advice to maximise a window that does not fill its screen.
/// The page cannot maximise a window the user opened (CSSOM View 4,
/// `resizeTo`; Window Management 3.2.2, `maximize()`), so it asks, and names
/// the Option-click since the green button's default is macOS's own full
/// screen, a Space of its own, which would bring the Cmd+Tab problem back.
function waitingText(s) {
  const other = s.env.other;
  if (twoClicks(s)) return `click the window on ${other}: once to bring it forward, then again to make it fullscreen`;
  const click = `click the window on ${other} to make it fullscreen`;
  if (s.env.tab === TAB_WINDOW && (s.placement === PLACEMENT_INSIDE || s.placement === PLACEMENT_OUTSIDE)) {
    return `maximise this window first for the largest monitor here${s.env.mac ? ' (Option-click its green button)' : ''}`
      + `, then ${click}`;
  }
  return click;
}

/// Whether the companion takes two clicks: on macOS in the fullscreen
/// choice, where the companion opens without the focus and the first click
/// only brings it forward (spike 2). The window mode's opens with it
/// (check 2), with nothing attached to Chrome.
function twoClicks(s) {
  return s.env.mac && s.env.tab === TAB_FULLSCREEN;
}

/// `tabPlacement`'s answer, or null for anything else, which advises and
/// refuses nothing.
function placementOf(value) {
  return PLACEMENTS.includes(value) ? value : null;
}

/// Connect: refuse what cannot work before anything opens, ask for the
/// screens the first time, and otherwise, in the click: in the fullscreen
/// choice go fullscreen, since the popup allowance follows the tab's own
/// fullscreen (Window Management 3.2.8); in the window mode open the
/// companion, on the click's own transient activation, which window.open
/// consumes (HTML, "the rules for choosing a navigable").
function start(s, e) {
  if (e.unavailable) {
    return { state: idle(s), actions: [], status: card(ALL_SCREENS_PREFIX + withResetAdvice(e.unavailable)) };
  }
  // Blink never asks the browser for an element already fullscreen, so
  // there would be no companion allowance. In the window mode it is the
  // Cmd+Tab problem that mode is there to avoid, and the page never makes
  // the tab fullscreen outside C, so the text is the same.
  if (e.fullscreen) {
    return {
      state: idle(s), actions: [],
      status: card(ALL_SCREENS_PREFIX + 'this window is already fullscreen; leave fullscreen and press Connect again'),
    };
  }
  if (e.permission !== 'granted') return asking(s);
  const mac = e.mac === true;
  const tab = normaliseAllScreensTab(e.tab, mac);
  const placement = placementOf(e.placement);
  // An ordinary window can straddle two screens or hang off one, where the
  // Desk's check that a view lies inside its screen, meant for a
  // fullscreen window measured wrong, would be what the user read. The
  // Desk keeps it as the backstop.
  if (tab === TAB_WINDOW && placement === PLACEMENT_OUTSIDE) {
    return {
      state: idle(s), actions: [],
      status: card(ALL_SCREENS_PREFIX + ONE_SCREEN_ADVICE),
    };
  }
  const attempts = s.attempts + 1;
  const name = `remo-companion-${e.nonce}-${attempts}`;
  const env = { other: e.other, mac, who: e.who, tab };
  if (tab === TAB_WINDOW) {
    return { state: { phase: 'opening', attempts, name, env, placement }, actions: [{ type: 'openCompanion', name }], status: null };
  }
  return { state: { phase: 'fullscreen', attempts, name, env }, actions: [{ type: 'tabFullscreen' }], status: null };
}

/// The end of a windows phase that did not reach a session: undo what is
/// open, the companion before the tab's fullscreen (the tab leaving
/// fullscreen activates the companion, Chromium's PopunderPreventer), and
/// bring the card back with `text`.
function stop(s, text) {
  const actions = [];
  if (s.connecting) actions.push({ type: 'cancelConnect' });
  if (s.companion) actions.push({ type: 'closeCompanion' });
  if (s.tabFullscreen) actions.push({ type: 'exitFullscreen' });
  if (s.guards) actions.push({ type: 'removeGuards' });
  if (s.desk) actions.push({ type: 'freeDesk' });
  if (s.session) actions.push({ type: 'showCard' }, { type: 'disconnectLabel', text: 'Disconnect' });
  return { state: idle(s), actions, status: card(text) };
}

// ── Secure origin ──────────────────────────────────────────────────────────
// Whether a page served from `hostname` is on loopback, as Secure
// Contexts 3.1 counts it (wsUrlFor).
function isLoopbackHost(hostname) {
  const h = hostname.toLowerCase();
  return h === 'localhost' || h.endsWith('.localhost')
    || /^127\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(h)
    || h === '[::1]';
}
/// The proxy's `?target=` for the card's host and port, as `{ target }`, or
/// `{ error }` naming what is wrong before anything connects. The port is
/// one to five digits from 1 to 65535: the field is a `type=number`, whose
/// value is '' for anything it cannot read, and `3389.5` or `0` reached the
/// proxy before (BR-10). A host with a `:` is an IPv6 literal, bracketed as
/// the proxy's `split_host_port` reads one: unbracketed, `fe80::1:3389` is
/// a bare literal with no port, and another host (BR-9). A host typed in
/// Unicode goes as its A-label (RFC 5891 4), which the proxy's name check,
/// a certificate's dNSName (RFC 5280 7.2) and an `--allow` rule all take,
/// made by the URL Standard's host parser (3.5, domain to ASCII); an ASCII
/// host goes as typed, since that parser would also rewrite `127.1`, which
/// the proxy refuses on purpose (R4-07). The card and the stored entry keep
/// what was typed.
export function proxyTarget(host, port) {
  const p = String(port).trim();
  const n = /^\d{1,5}$/.test(p) ? Number(p) : NaN;
  if (!(n >= 1 && n <= 65535)) return { error: 'Enter a port from 1 to 65535' };
  let name = host;
  if (/[^\x00-\x7f]/.test(host)) {
    name = aLabel(host);
    if (name === null) return { error: "The host can't be read" };
  }
  const h = name.includes(':') && !name.startsWith('[') ? '[' + name + ']' : name;
  return { target: h + ':' + n };
}

// The URL parser's ASCII form of a Unicode host, or null when it has none
// or the text is read as more than a host (a path, a user, a port).
function aLabel(host) {
  let u;
  try { u = new URL('http://' + host); }
  catch { return null; }
  const hostOnly = u.username === '' && u.password === '' && u.port === ''
    && u.pathname === '/' && u.search === '' && u.hash === '';
  return hostOnly && u.hostname !== '' ? u.hostname : null;
}

// The WebSocket carries the browser's own TLS records to the RDP server
// (docs/design/2026-10-09-browser-tls.md): the Client Info PDU with the
// password (MS-RDPBCGR 2.2.1.11), the NLA tokens and every keystroke are
// inside them, where the proxy and anything on the way to it cannot read
// them. The page and its WASM, the code that does that checking, still cross
// the hop to the proxy, and so do the proxy's policy frame, which an active
// attacker on a plain hop could rewrite to insecure, and the Connection
// Request, sent before the TLS, whose cookie carries the user name or a
// redirect's routing token; `VideoDecoder` needs a secure origin as well. So
// the rule stands (WASM-03): `ws://` is allowed only where the browser itself
// calls the origin potentially trustworthy (Secure Contexts 3.1), loopback
// names and addresses, whose traffic never leaves the host. Everything else
// needs `https://`, which gives `wss://`. Returns the socket's URL, `ws`
// beside the page as every other request of the page is (proxy.json, the
// modules, the worker, sw.js), so a gateway that serves the page under a
// path and strips it reaches the proxy's `/ws` too (R1-76); without the
// page's query or fragment, since the socket's query is its own. Null when
// the page must refuse to connect.
export function wsUrlFor(location) {
  const scheme = location.protocol === 'https:' ? 'wss:'
    : location.protocol === 'http:' && isLoopbackHost(location.hostname) ? 'ws:'
    : null;
  if (!scheme) return null;
  const u = new URL('ws', location.href);
  // The URL Standard lets a special scheme become another (3.3, the
  // protocol setter): http to ws and https to wss keep host and path.
  u.protocol = scheme;
  u.search = '';
  u.hash = '';
  return u.href;
}

// ── Devices from this computer (docs/design/2026-12-03-camera-microphone-and-usb.md) ──
// The page's side of a camera, a microphone and USB devices shared with the
// remote desktop: what this browser can serve, what each group of Settings'
// Devices can do in a session and the words for each device. The engines
// that read the devices
// are devices.mjs's; nothing here touches one, and nothing here carries what
// a device carries (CLAUDE.md, Devices from this computer): the words name
// states, formats, counts and sizes.

/// The H.264 encoder the camera needs, asked of the browser once at load
/// (WebCodecs 6.5, isConfigSupported): constrained baseline at level 3.1,
/// 640 x 480, the question the wasm's contract names.
export const CAMERA_H264_CHECK = Object.freeze({ codec: 'avc1.42E01F', width: 640, height: 480 });

/// Whether `VideoEncoder` makes H.264 (CAMERA_H264_CHECK): a promise of true
/// or false that never rejects, false for a browser without one, and for
/// one whose check throws or rejects (a TypeError for a configuration it
/// cannot read).
export function cameraEncodes(VideoEncoder) {
  if (!VideoEncoder || typeof VideoEncoder.isConfigSupported !== 'function') return Promise.resolve(false);
  try {
    return Promise.resolve(VideoEncoder.isConfigSupported({ ...CAMERA_H264_CHECK }))
      .then((answer) => Boolean(answer && answer.supported === true), () => false);
  } catch (_) {
    return Promise.resolve(false);
  }
}

/// The devices this browser can serve the remote desktop, which Connect
/// asks the wasm for (the design, 2): the camera where getUserMedia exists
/// and its encoder makes H.264 (`h264`, cameraEncodes' answer, read once at
/// load), the microphone where getUserMedia and AudioWorkletNode exist, and
/// USB where WebUSB's navigator.usb does (Chromium's browsers alone).
/// getUserMedia exists in a secure context alone (Media Capture and
/// Streams 9.2), which the page needs for a session anyway.
export function deviceSupport(win, h264) {
  const nav = win && win.navigator;
  const media = nav && nav.mediaDevices;
  const capture = Boolean(media && typeof media.getUserMedia === 'function');
  return {
    camera: capture && Boolean(win) && typeof win.VideoEncoder === 'function' && h264 === true,
    microphone: capture && Boolean(win) && typeof win.AudioWorkletNode === 'function',
    usb: Boolean(nav && nav.usb && typeof nav.usb.requestDevice === 'function'),
    // What is printed becomes a file the browser opens or saves (File API
    // 8.3.1, createObjectURL).
    printer: Boolean(win && win.URL && typeof win.URL.createObjectURL === 'function'),
    // The browser's own folder picker (WICG File System Access 3.4,
    // showDirectoryPicker: Chrome's and Edge's).
    folder: Boolean(win && typeof win.showDirectoryPicker === 'function'),
  };
}

/// No device: what Use all screens asks for for now, since its companion
/// window would need permission prompts of its own, and a prompt there
/// ends the fullscreen of every window of the opener chain.
export const NO_DEVICES = Object.freeze({ camera: false, microphone: false, usb: false, printer: false, folder: false });

/// Why a device cannot be shared in this session, by what stops it (the
/// design, 10): each group of Settings' Devices shows for the whole session
/// and says so in its own line.
export const DEVICES_OFFLINE = 'Not connected to the remote desktop';
export const DEVICES_ALL_SCREENS = 'Devices cannot be shared in Use all screens';
const DEVICE_NO_BROWSER = Object.freeze({
  camera: 'This browser cannot share a camera', microphone: 'This browser cannot share a microphone', usb: 'This browser cannot share USB devices',
  printer: 'This browser cannot take what is printed',
  folder: 'This browser cannot share a folder. Chrome and Edge can',
});
const DEVICE_NOT_TAKEN = Object.freeze({ camera: 'The remote desktop takes no camera', usb: 'The remote desktop takes no USB devices' });

/// Whether `kind` ('camera', 'microphone', 'usb', 'printer' or 'folder') can be shared in this
/// session, and where it cannot, by what (`reason`) and in which words
/// (`why`), the first of: Use all screens, which asks for no device
/// ('all-screens'); no session to share with, as while a reconnect waits
/// (`live` false, 'offline'); a device Connect asked for none of, this
/// browser being unable to serve it (`asked`, 'browser'); and a channel the
/// remote desktop has not opened (`ready`, 'server'). The microphone waits
/// for no channel: gnome-remote-desktop opens its only while an application
/// records, so it is shared ahead of that, for a person to turn on before
/// a call; nor do the printer and a folder, which core holds until the server
/// asks for devices (docs/design/2026-12-27-printing-to-this-computer.md, 4;
/// docs/design/2026-12-28-a-folder-of-this-computers.md). The
/// camera and a USB device are announced on their channel, and wait for it. Before connecting (`card` true; the design, 11) the switch
/// is what the connection stores, with no session and no channel to wait
/// for: it can be set wherever this browser can share the device (`asked`,
/// what a Connect would ask for) and the connection is not one of Use all
/// screens (`allScreens`, its Desktop size on the card).
export function deviceGroup(kind, session) {
  const s = session && typeof session === 'object' ? session : {};
  const no = (reason, why) => ({ usable: false, reason, why });
  const card = s.card === true;
  if (s.allScreens === true) return no('all-screens', DEVICES_ALL_SCREENS);
  if (!card && s.live !== true) return no('offline', DEVICES_OFFLINE);
  if (!(s.asked && s.asked[kind] === true)) return no('browser', DEVICE_NO_BROWSER[kind] || '');
  if (!card && !['microphone', 'printer', 'folder'].includes(kind) && !(s.ready && s.ready[kind] === true)) return no('server', DEVICE_NOT_TAKEN[kind] || '');
  return { usable: true, reason: '', why: '' };
}

/// What Share camera, Share microphone and Print to this computer do as a
/// connection's stored switch, their line before connecting (the design, 11): the camera or
/// the microphone is shared from each session's sign-in on, where in a
/// session the line says its state (cameraLine, microphoneLine).
const SHARE_START = Object.freeze({
  camera: 'Each session starts with the camera shared', microphone: 'Each session starts with the microphone shared',
  printer: 'Each session starts with the printer there',
});
export function shareStartLine(kind) {
  return Object.prototype.hasOwnProperty.call(SHARE_START, kind) ? SHARE_START[kind] : '';
}

/// What is shared, in words: the camera, the microphone, the USB devices
/// by their count and a folder, never its name, or '' for nothing.
function sharedList(shared) {
  const s = shared && typeof shared === 'object' ? shared : {};
  const parts = [];
  if (s.camera === true) parts.push('the camera');
  if (s.microphone === true) parts.push('the microphone');
  if (Number.isInteger(s.usb) && s.usb > 0) parts.push(s.usb === 1 ? 'a USB device' : `${s.usb} USB devices`);
  if (s.folder === true) parts.push('a folder');
  if (parts.length < 2) return parts.join('');
  return parts.slice(0, -1).join(', ') + ' and ' + parts[parts.length - 1];
}

/// The bar's word once a reconnect has brought the session back and shared
/// its devices again (the design, 2), or '' where nothing was shared.
export function sharedAgainLine(shared) {
  const what = sharedList(shared);
  return what ? `Sharing ${what} again` : '';
}

/// The bar's word once a session's first sign-in has shared what its
/// connection shares, by itself (the design, 11), or '' for nothing.
export function sharedStartLine(shared) {
  const what = sharedList(shared);
  return what ? `Sharing ${what}` : '';
}

/// The bar's notice where the page could not share by itself what the
/// connection is set to share (the design, 11), or the folder a reconnect
/// brings back: the camera, the microphone, the printer or the folder
/// (`kind`), and `why` in deviceFailure's, printerLine's or folderLine's words.
export function notSharedLine(kind, why) {
  const w = typeof why === 'string' ? why.trim() : '';
  const not = kind === 'printer' ? 'Not printing to this computer' : `Not sharing the ${kind === 'microphone' || kind === 'folder' ? kind : 'camera'}`;
  return not + (w ? ': ' + w.charAt(0).toLowerCase() + w.slice(1) : '');
}

/// Whether getUserMedia's rejection says the camera or microphone named is
/// not there (Media Capture and Streams 9.2.1, getUserMedia: an
/// OverconstrainedError for an exact deviceId no device has, a
/// NotFoundError for no device of the kind): at a sign-in the browser's own
/// choice is then asked for in its place, since the one a connection
/// remembers may be at another desk (the design, 11).
export function deviceGone(error) {
  const name = error && typeof error === 'object' && typeof error.name === 'string' ? error.name : '';
  return name === 'OverconstrainedError' || name === 'NotFoundError';
}

/// A camera's media types, as devices.mjs reads them off it (each `{ format:
/// 'h264', width, height, fpsNumerator, fpsDenominator }`), as a connection
/// keeps them (the design, 11; store.mjs's normaliseCameraTypes): each
/// `[width, height, frames a second]`. Only a list wholly of what the page
/// offers, H.264 at whole frames a second, is kept: of anything else none,
/// so the camera is read again rather than offered as something it is not.
export function cameraTypesKept(mediaTypes) {
  const list = Array.isArray(mediaTypes) ? mediaTypes : [];
  const kept = list.filter((t) => t && typeof t === 'object' && t.format === 'h264' && t.fpsDenominator === 1
    && Number.isInteger(t.width) && Number.isInteger(t.height) && Number.isInteger(t.fpsNumerator))
    .map((t) => [t.width, t.height, t.fpsNumerator]);
  return kept.length === list.length ? kept : [];
}
/// The media types to offer of a camera from what a connection keeps of it
/// (cameraTypesKept's lists), in the contract's shape for `add_camera`.
export function cameraTypesOffered(kept) {
  const list = Array.isArray(kept) ? kept : [];
  const whole = list.every((t) => Array.isArray(t) && t.length === 3 && t.every(Number.isInteger));
  return whole ? list.map(([width, height, fps]) => ({ format: 'h264', width, height, fpsNumerator: fps, fpsDenominator: 1 })) : [];
}
/// Whether two of those lists say the same, so that only a change is stored.
export function sameCameraTypes(a, b) {
  const x = Array.isArray(a) ? a : [], y = Array.isArray(b) ? b : [];
  return x.length === y.length && x.every((t, i) => Array.isArray(t) && Array.isArray(y[i]) && t.length === y[i].length && t.every((n, k) => n === y[i][k]));
}

/// The bar's mark for the devices (the design, 11; the maintainer's yes of
/// 2026-12-04): on the bar only while something is shared (`shared`:
/// `camera`, `microphone`, `usb` the count of USB devices, and `folder`), or while
/// the window it opened is open (`open`), so it never leaves from under the
/// pointer. `icon` is the picture, of what the remote desktop uses now
/// (`used`: `camera` while it takes pictures, `microphone` while it
/// listens to one that is shared) before what is only shared, and the
/// camera before the microphone before a USB device before a folder, as a
/// browser's own indicator orders the first two; '' with nothing shared, the picture left as it
/// was. `lit` is its light, on while the remote desktop uses a camera or a
/// microphone; a USB device and a folder are the remote desktop's for as
/// long as they are shared, and light nothing. `live` is the bar's accent, on while
/// anything is shared. `name` is its accessible name and `why` its
/// explanation: the state, then what a click does.
export function devicesMarker(shared, used, open = false) {
  const s = shared && typeof shared === 'object' ? shared : {};
  const u = used && typeof used === 'object' ? used : {};
  const usb = Number.isInteger(s.usb) && s.usb > 0 ? s.usb : 0;
  const inUse = { camera: s.camera === true && u.camera === true, microphone: s.microphone === true && u.microphone === true };
  const folder = s.folder === true;
  const idle = { camera: s.camera === true && !inUse.camera, microphone: s.microphone === true && !inUse.microphone, usb, folder };
  const click = ' Click to change what is shared.';
  if (!(s.camera === true || s.microphone === true || usb > 0 || folder)) {
    return { hidden: open !== true, icon: '', lit: false, live: false, name: 'Devices', why: 'Nothing is shared with the remote desktop.' + click };
  }
  const lit = inUse.camera || inUse.microphone;
  let icon = usb > 0 ? 'usb' : 'folder';
  if (inUse.camera) icon = 'camera';
  else if (inUse.microphone) icon = 'microphone';
  else if (idle.camera) icon = 'camera';
  else if (idle.microphone) icon = 'microphone';
  // The name: what is in use, then what is only shared, without articles.
  const and = (parts) => (parts.length < 2 ? parts.join('') : parts.slice(0, -1).join(', ') + ' and ' + parts[parts.length - 1]);
  const capital = (text) => text.charAt(0).toUpperCase() + text.slice(1);
  const words = (which, usbWord) => [which.camera ? 'camera' : '', which.microphone ? 'microphone' : '', usbWord, which.folder ? 'folder' : ''].filter(Boolean);
  const usedWords = and(words(inUse, ''));
  const idleWords = and(words(idle, usb === 0 ? '' : (usb === 1 ? 'USB device' : `${usb} USB devices`)));
  const name = usedWords ? capital(usedWords) + ' in use' + (idleWords ? `, ${idleWords} shared` : '') : capital(idleWords) + ' shared';
  // The explanation: a sentence for what is in use and one for the rest.
  const usedList = sharedList(inUse);
  const idleList = sharedList(idle);
  const several = Number(idle.camera) + Number(idle.microphone) + usb + Number(folder) > 1;
  const state = usedList
    ? `The remote desktop is using ${usedList}.` + (idleList ? ` ${capital(idleList)} ${several ? 'are' : 'is'} shared too.` : '')
    : `${capital(idleList)} ${several ? 'are' : 'is'} shared with the remote desktop.`;
  return { hidden: false, icon, lit, live: true, name, why: state + click };
}

/// The bar's news when the remote desktop starts listening while the
/// microphone is not shared (the design, 4): said at an Open, and at most
/// once a minute, since gnome-remote-desktop opens the channel each time an
/// application starts recording.
export const MIC_LISTENING_NEWS = 'The remote desktop is listening for a microphone';
export const MIC_NEWS_EVERY_MS = 60_000;
/// Whether the news is to be said at `now`, `lastAt` the last time it was
/// (null for none this session), both on one clock in ms.
export function micNewsDue(lastAt, now) {
  return !Number.isFinite(lastAt) || now - lastAt >= MIC_NEWS_EVERY_MS;
}

/// The cameras or the microphones of this computer as a list of choices
/// (`kind` 'videoinput' or 'audioinput', from enumerateDevices, Media
/// Capture and Streams 9.2.1), each `{ value, label }`: its deviceId and its
/// label, which a browser gives only once the page has a permission for
/// that kind, or `word` while it has none, numbered where there are several.
/// Before a permission a browser lists one of each kind with an empty
/// deviceId, which asks for the default.
export function deviceChoices(devices, kind, word) {
  const list = (Array.isArray(devices) ? devices : []).filter((d) => d && d.kind === kind && typeof d.deviceId === 'string');
  return list.map((d, i) => {
    const label = typeof d.label === 'string' ? d.label.trim() : '';
    return { value: d.deviceId, label: label || (list.length > 1 ? `${word} ${i + 1}` : word) };
  });
}

/// Why a camera or a microphone (`noun`) could not be shared, in the page's
/// words: from getUserMedia's rejection (Media Capture and Streams 9.2.1,
/// getUserMedia: NotAllowedError for a permission refused or blocked,
/// NotFoundError for no such device, NotReadableError where it cannot be
/// read, as when another program holds it, OverconstrainedError for a
/// device that has gone; AbortError for any other failure), or `'refused'`
/// where the session could not take it (core's refusal of add_camera).
export function deviceFailure(noun, error) {
  if (error === 'refused') return `The remote desktop could not take the ${noun}`;
  const name = error && typeof error.name === 'string' ? error.name : '';
  if (name === 'NotAllowedError' || name === 'SecurityError') return `Access to the ${noun} was refused`;
  if (name === 'NotFoundError' || name === 'OverconstrainedError') return `No ${noun} found`;
  if (name === 'NotReadableError') return `Another program may be using the ${noun}`;
  return `The ${noun} could not be shared`;
}

/// The camera's line under Share camera (the design, 2 and 3), from
/// `camera.state`: 'opening' while the browser is asked for it, 'shared'
/// once the remote desktop has it, 'streaming' while it takes pictures at
/// `width` x `height`, 'failed' with `why` its words, 'lost' where the
/// session lost it (core's `deactivated` or `gone`), and anything else
/// (off) what the switch does.
export function cameraLine(camera) {
  const c = camera && typeof camera === 'object' ? camera : {};
  if (c.state === 'opening') return 'Asking the browser for the camera';
  if (c.state === 'shared') return 'Shared, not in use by the remote desktop';
  if (c.state === 'streaming') {
    return Number.isInteger(c.width) && Number.isInteger(c.height) && c.width > 0 && c.height > 0
      ? `In use by the remote desktop at ${c.width} × ${c.height}` : 'In use by the remote desktop';
  }
  if (c.state === 'failed') return typeof c.why === 'string' && c.why ? c.why : 'The camera could not be shared';
  if (c.state === 'lost') return 'The remote desktop lost the camera';
  return 'The remote desktop sees it while this is on';
}

/// The microphone's line under Share microphone (the design, 4 and 10), in
/// the camera's words: while the browser is asked for it, or why it could
/// not be shared (`state` 'opening' and 'failed' with `why`); shared, whether
/// the remote desktop uses it (`listening`, an Open come and not closed);
/// and not shared, what the switch does, or, while the remote desktop
/// listens, that it hears silence.
export function microphoneLine(mic) {
  const m = mic && typeof mic === 'object' ? mic : {};
  if (m.state === 'opening') return 'Asking the browser for the microphone';
  if (m.state === 'failed') return typeof m.why === 'string' && m.why ? m.why : 'The microphone could not be shared';
  if (m.state === 'shared') return m.listening === true ? 'In use by the remote desktop' : 'Shared, not in use by the remote desktop';
  if (m.listening !== true) return 'The remote desktop hears it while this is on';
  return 'The remote desktop is listening, but your microphone is not shared, so it hears silence';
}

// ── Printing to this computer ──────────────────────────────────────────────
// docs/design/2026-12-27-printing-to-this-computer.md: a printer on the
// remote desktop whose jobs come here as PDFs, each waiting on a card over
// the remote desktop until it is opened, saved or dismissed. What is printed
// is the person's, as the clipboard is: nothing here logs, stores or shows
// it but as times, counts and sizes, and nothing opens or saves it but a
// press.

/// What the printer is called in the remote desktop's print dialogs, where
/// Windows adds the session to it (`remo (redirected 2)`).
export const PRINTER_NAME = 'remo';

/// The line under Print to this computer in a session, from
/// `printer.state`: 'waiting' while the remote desktop has not said, which a
/// sign-in screen or one with no printers of this kind never does, 'shared'
/// once it has the printer, 'refused' where it takes none, and anything else
/// (off) what the switch does.
export function printerLine(printer) {
  const state = printer && typeof printer === 'object' ? printer.state : '';
  if (state === 'waiting') return 'The remote desktop has not taken the printer yet';
  if (state === 'shared') return `Print to the printer named ${PRINTER_NAME} on the remote desktop`;
  if (state === 'refused') return 'The remote desktop takes no printer';
  return 'What you print on the remote desktop comes here as a PDF';
}

/// The name a shared folder has on the remote desktop
/// (docs/design/2026-12-28-a-folder-of-this-computers.md, 2): at most seven
/// ASCII letters, digits, `-` and `_` (MS-RDPEFS 2.2.1.3's PreferredDosName,
/// the one name Windows reads whole), so the folder's own `name` with its
/// accents taken off and cut, or `folder` where nothing of it is left. Core
/// takes the same characters and no others.
export const FOLDER_NAME_MOST = 7;
export function folderShareName(name) {
  const text = typeof name === 'string' ? name.normalize('NFD').replace(/[^A-Za-z0-9_-]/g, '') : '';
  return text.slice(0, FOLDER_NAME_MOST) || 'folder';
}

/// The line of Settings' Folder, by `folder`: its `state` ('off', 'waiting'
/// until the remote desktop has taken it, 'shared', 'refused', 'lost' once
/// the browser no longer lets it be read, or 'failed' with `why`) and
/// `label`, its name there (folderShareName).
export function folderLine(folder) {
  const f = folder && typeof folder === 'object' ? folder : {};
  switch (f.state) {
    case 'waiting': return 'The remote desktop has not taken the folder yet';
    case 'shared': return `Read-only, named ${f.label} on the remote desktop`;
    case 'refused': return 'The remote desktop takes no folder';
    case 'lost': return 'The browser no longer lets this page read the folder';
    case 'failed': return f.why || 'The folder could not be opened';
    default: return 'The remote desktop can read the files in a folder you choose';
  }
}
/// The same for Statistics, which names nothing of what is shared.
export function folderState(folder) {
  return folder && folder.state === 'shared' ? 'Shared, read-only' : folderLine(folder);
}
/// Why the browser's picker gave no folder (WICG File System Access 3.4), in
/// the page's words, or '' where the person closed it.
export function folderFailure(e) {
  const name = e && e.name;
  if (name === 'AbortError') return '';
  if (name === 'SecurityError' || name === 'NotAllowedError') return 'The browser does not let this page open a folder';
  return 'The folder could not be opened';
}

/// Whether `parts`, a document's bytes in order as Uint8Arrays, begin as a
/// PDF and have its end marker (ISO 32000-1 7.5.2 and 7.5.5), the marker
/// within the last 1024 bytes, where readers look for it: anything else is
/// no finished print, whatever the server says of it.
export function pdfWhole(parts) {
  const list = (Array.isArray(parts) ? parts : []).filter((p) => p instanceof Uint8Array && p.length > 0);
  let head = '';
  for (const p of list) {
    head += String.fromCharCode(...p.subarray(0, 5 - head.length));
    if (head.length === 5) break;
  }
  let tail = '';
  for (let i = list.length - 1; i >= 0 && tail.length < 1024; i--) {
    tail = String.fromCharCode(...list[i].subarray(Math.max(0, list[i].length - (1024 - tail.length)))) + tail;
  }
  return head === '%PDF-' && tail.includes('%%EOF');
}

const two = (n) => String(n).padStart(2, '0');
/// The file a print printed at `at` (a Date) is saved as, by this computer's
/// clock, with no character a file system refuses, the `nth` of its minute
/// numbered as a browser numbers a second file of one name. The document's
/// own name is inside the PDF, which the page does not read.
export function printName(at, nth = 1) {
  return `Print ${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())} ${two(at.getHours())}.${two(at.getMinutes())}${nth > 1 ? ` (${nth})` : ''}.pdf`;
}

/// The card's title, by how many prints wait on it, and a print's line
/// there: when it came and its size.
export function printsTitle(count) {
  return count === 1 ? 'Your print is ready' : `${count} prints are ready`;
}
export function printLine({ at, bytes }) {
  return `Printed ${two(at.getHours())}:${two(at.getMinutes())}, ${formatBytes(bytes)}`;
}

/// The most the page holds of prints, on their way, waiting and opened
/// together, and the most that wait on the card: a program on the remote
/// desktop can print without end.
export const PRINTS_HELD_BYTES = MAX_DOWNLOAD_HELD_BYTES;
export const PRINTS_WAITING_MOST = 20;
/// Why a print came to nothing, as the bar says it.
export const PRINT_NO_ROOM = 'A print did not fit, so save or dismiss the ones waiting here and print it again';
export const PRINT_UNFINISHED = 'A print came unfinished and was dropped';
export const PRINT_TOO_LARGE = 'A print was too large and was dropped';
export const PRINT_CUT = 'A print was cut off on its way, so print it again';
export const PRINT_TOO_MANY = 'A print was refused, since too many came at once';

/// The size of the pieces a print is gathered in, whatever the pieces it
/// comes in: a server may send a byte at a time.
const PRINT_PIECE_BYTES = 1024 * 1024;

/// The prints of a session as the page holds them: those on their way, by
/// core's job number, those whole and waiting on the card, and those opened
/// and dismissed, which their tab still reads, since its own Save asks for
/// the URL again (measured in Chrome 158, 2026-12-28). `makeUrl(parts)` makes
/// a whole document's URL, `letGo(url)` lets one go at once and
/// `letGoLater(url)` once a download has read it.
///
/// `event(e, at)` takes the wasm's `onPrinter` events, `at` the time, and
/// answers `{ said, notice, log }`: what the bar says, or '', whether it is a
/// notice, and the event deviceLogLine makes Logs' line of, or null, which
/// holds a job's number, its size and why it was dropped, never its bytes. `list()` is what the card shows, `opened(id)` and `remove(id,
/// how)`, 'saved' or 'dismissed', its buttons. `cut()` drops what is on its
/// way as a sign-in ends, `end()` everything but what was opened as the
/// session does. `numbers()` counts what came whole.
export function printTray({ makeUrl, letGo, letGoLater, cap = PRINTS_HELD_BYTES }) {
  const quiet = (log = null) => ({ said: '', notice: false, log });
  const trouble = (said, log = null) => ({ said, notice: true, log });
  const coming = new Map();
  let ready = [];
  let kept = [];
  let ids = 0;
  // How many prints each minute's name has been given to, saved ones too: a
  // second file of one name takes the first one's place in some browsers.
  const named = new Map();
  let tally = { prints: 0, bytes: 0 };
  const held = () => [...coming.values(), ...ready, ...kept].reduce((sum, p) => sum + p.bytes, 0);
  /// Room for `bytes` more, the opened prints giving way first, the oldest
  /// before the rest.
  const room = (bytes) => {
    while (kept.length && held() + bytes > cap) letGo(kept.shift().url);
    return held() + bytes <= cap;
  };
  const gather = (print, bytes) => {
    for (let at = 0; at < bytes.length;) {
      if (!print.piece || print.used === print.piece.length) {
        print.piece = new Uint8Array(PRINT_PIECE_BYTES);
        print.used = 0;
        print.pieces.push(print.piece);
      }
      const part = bytes.subarray(at, at + print.piece.length - print.used);
      print.piece.set(part, print.used);
      print.used += part.length;
      at += part.length;
    }
    print.bytes += bytes.length;
  };
  return {
    event(e, at) {
      const kind = e && typeof e === 'object' ? e.kind : '';
      if (kind === 'too-many') return trouble(PRINT_TOO_MANY, { kind });
      if (kind === 'started') {
        coming.set(e.job, { pieces: [], piece: null, used: 0, bytes: 0 });
        return quiet({ kind, job: e.job });
      }
      const print = coming.get(e && e.job);
      if (!print) return quiet();
      if (kind === 'data' && e.bytes instanceof Uint8Array) {
        if (room(e.bytes.length)) { gather(print, e.bytes); return quiet(); }
        coming.delete(e.job);
        return trouble(PRINT_NO_ROOM, { kind: 'dropped', job: e.job, why: 'no-room' });
      }
      if (kind === 'failed') {
        coming.delete(e.job);
        return trouble(e.why === 'too-large' ? PRINT_TOO_LARGE : PRINT_CUT, { kind, job: e.job, why: e.why });
      }
      if (kind !== 'ended') return quiet();
      coming.delete(e.job);
      if (print.piece) print.pieces[print.pieces.length - 1] = print.piece.subarray(0, print.used);
      if (!pdfWhole(print.pieces)) return trouble(PRINT_UNFINISHED, { kind: 'dropped', job: e.job, why: 'unfinished' });
      if (ready.length >= PRINTS_WAITING_MOST) return trouble(PRINT_NO_ROOM, { kind: 'dropped', job: e.job, why: 'no-room' });
      ids += 1;
      const nth = (named.get(printName(at)) || 0) + 1;
      named.set(printName(at), nth);
      ready.push({ id: ids, name: printName(at, nth), at, bytes: print.bytes, url: makeUrl(print.pieces), opened: false });
      tally = { prints: tally.prints + 1, bytes: tally.bytes + print.bytes };
      return { said: printsTitle(1), notice: false, log: { kind, job: e.job, size: print.bytes } };
    },
    list: () => ready.map((p) => ({ ...p })),
    opened(id) {
      for (const p of ready) if (p.id === id) p.opened = true;
    },
    remove(id, how) {
      const print = ready.find((p) => p.id === id);
      if (!print) return;
      ready = ready.filter((p) => p !== print);
      if (print.opened) kept.push(print);
      else if (how === 'saved') letGoLater(print.url);
      else letGo(print.url);
    },
    cut() {
      const any = coming.size > 0;
      coming.clear();
      return any ? trouble(PRINT_CUT) : quiet();
    },
    end() {
      coming.clear();
      for (const p of ready) if (p.opened) kept.push(p); else letGo(p.url);
      ready = [];
      tally = { prints: 0, bytes: 0 };
    },
    numbers: () => ({ ...tally }),
  };
}

/// Where the prints' card stands, as a fixed element's offsets `{ left, top
/// }` and the most it may take, `room` across and `high` down: the bottom
/// right corner of what shows (`view`, visualView's), `margin` in from its
/// edges, above or under a bar lying there and beside one standing there.
/// `bar` is the bar's resting place as a rectangle in the same offsets,
/// whether or not it is tucked, so that the card stands still as the bar
/// comes and goes, or null; `width` and `height` the card's own.
export function printCardPlace({ view, bar, width, height, margin = 16 }) {
  let x0 = view.shift.x + margin;
  let x1 = view.shift.x + view.width - margin;
  let y0 = view.shift.y + margin;
  let y1 = view.shift.y + view.height - margin;
  const at = () => {
    const w = Math.min(width, Math.max(0, x1 - x0));
    const h = Math.min(height, Math.max(0, y1 - y0));
    return { left: x1 - w, top: y1 - h, w, h };
  };
  const c = at();
  if (bar && bar.x < c.left + c.w && bar.x + bar.width > c.left && bar.y < c.top + c.h && bar.y + bar.height > c.top) {
    if (bar.height > bar.width) {
      if (bar.x + bar.width / 2 < view.shift.x + view.width / 2) x0 = bar.x + bar.width + margin;
      else x1 = bar.x - margin;
    } else if (bar.y + bar.height / 2 < view.shift.y + view.height / 2) y0 = bar.y + bar.height + margin;
    else y1 = bar.y - margin;
  }
  const { left, top } = at();
  return { left, top, room: Math.max(0, x1 - x0), high: Math.max(0, y1 - y0) };
}

/// How many of `bars` small bars the microphone's level lights: its peak,
/// 0 to 1 of full scale, in dBFS over the 60 dB below it, so speech lights
/// most and a quiet room one or two, and silence none.
export const MIC_LEVEL_BARS = 10;
export function micLevelBars(peak, bars = MIC_LEVEL_BARS) {
  if (typeof peak !== 'number' || !(peak > 0)) return 0;
  const db = 20 * Math.log10(Math.min(1, peak));
  return Math.max(0, Math.min(bars, Math.ceil(((db + 60) / 60) * bars)));
}

/// A USB device's name as its row says it (WebUSB's USBDevice): its
/// product name, or its vendor and product ids, four hex digits each.
export function usbDeviceName(device) {
  const d = device && typeof device === 'object' ? device : {};
  const name = typeof d.productName === 'string' ? d.productName.trim() : '';
  if (name) return name;
  const hex = (n) => (Number.isInteger(n) && n >= 0 && n <= 0xffff ? n.toString(16).toUpperCase().padStart(4, '0') : '????');
  return `USB device ${hex(d.vendorId)}:${hex(d.productId)}`;
}

/// The note under Add a device (the design, 1 and 5): what a browser cannot
/// share as USB, and what Windows needs for the rest.
export const USB_NOTE = "Cameras, microphones, keyboards, mice and storage can't be shared as USB devices from a browser. "
  + 'On Windows this computer needs the WinUSB driver for the device.';
/// The note where the remote desktop takes no USB device (the design, 10):
/// who does. MS-RDPEUSB's server is Windows', behind its policy for Plug and
/// Play device redirection (measured in the lab, the design, 9);
/// gnome-remote-desktop and xrdp have none.
export const USB_NOT_TAKEN_NOTE = 'Windows takes them where its settings allow USB redirection';
/// The note under the USB group, by what the group can do (`group`,
/// deviceGroup's answer): what a browser cannot share where a device can be
/// added, who takes USB devices where this remote desktop does not, and
/// nothing where the group's own line says it all.
export function usbNote(group) {
  const g = group && typeof group === 'object' ? group : {};
  if (g.usable === true) return USB_NOTE;
  return g.reason === 'server' ? USB_NOT_TAKEN_NOTE : '';
}

/// Why a USB device could not be shared, or '' where the person closed the
/// browser's chooser without picking one (WebUSB, requestDevice: a
/// NotFoundError). Opening one fails with a SecurityError for a device
/// whose every interface is of a class WebUSB protects, and with a
/// NetworkError or another for one this computer's own driver holds.
export function usbFailure(error) {
  const name = error && typeof error.name === 'string' ? error.name : '';
  if (name === 'NotFoundError' || name === 'AbortError') return '';
  if (name === 'SecurityError') return "This browser can't share that device";
  return 'The device could not be opened';
}

/// A USB device's line in its row: `state` 'adding' while the remote
/// desktop is told of it, 'shared' once it is the remote desktop's,
/// 'retracted' when the remote desktop gave it back, 'gone' when it was
/// unplugged or the remote desktop stopped taking devices, 'refused' and
/// 'failed' with `why` their words, anything else (a device this browser
/// was allowed before) not shared.
export function usbLine(state, why) {
  if (state === 'adding') return 'Giving it to the remote desktop';
  if (state === 'shared') return 'Shared with the remote desktop';
  if (state === 'retracted') return 'The remote desktop gave it back';
  if (state === 'gone') return 'No longer shared';
  if (state === 'refused') return typeof why === 'string' && why ? why : 'The remote desktop could not take it';
  if (state === 'failed') return typeof why === 'string' && why ? why : 'The device could not be opened';
  return 'Not shared';
}

/// The USB requests a device has in flight (the design, 5): each answered
/// once, by its own completion or by a cancel the server sent first
/// (MS-RDPEUSB 2.2.6.1, CANCEL_REQUEST: the server cancels a request it
/// sent and the client completes it as cancelled), so a completion that
/// comes after its cancel goes nowhere, and a cancel after its completion
/// answers nothing.
export function usbInFlight() {
  const open = new Set();
  return {
    begin(request) { open.add(request); },
    /// Whether the completion of `request` is to be sent.
    done(request) { return open.delete(request); },
    /// Whether a cancel of `request` is to be answered as cancelled now.
    cancel(request) { return open.delete(request); },
    clear() { open.clear(); },
    get size() { return open.size; },
  };
}

/// A media type in words: H.264 and its size, and its frame rate.
const CAMERA_FORMATS = new Map([['h264', 'H.264'], ['mjpg', 'MJPEG'], ['yuy2', 'YUY2'], ['nv12', 'NV12'], ['i420', 'I420'],
  ['rgb24', 'RGB24'], ['rgb32', 'RGB32']]);
export function mediaTypeWords(mediaType) {
  const t = mediaType && typeof mediaType === 'object' ? mediaType : null;
  if (!t || !Number.isInteger(t.width) || !Number.isInteger(t.height)) return '—';
  const name = CAMERA_FORMATS.get(t.format) || 'an unknown format';
  const fps = Number.isFinite(t.fpsNumerator) && Number.isFinite(t.fpsDenominator) && t.fpsDenominator > 0
    ? Math.round((t.fpsNumerator / t.fpsDenominator) * 100) / 100 : NaN;
  return `${name} ${t.width} × ${t.height}` + (Number.isFinite(fps) ? ` at ${fps} fps` : '');
}

/// A microphone format in words: PCM's depth, the rate and the channels
/// (MS-RDPEAI 2.2.2.1.1, AUDIO_FORMAT; wFormatTag 1 is PCM, 6 A-law and 7
/// mu-law).
export function micFormatWords(format) {
  const f = format && typeof format === 'object' ? format : null;
  if (!f || !Number.isFinite(f.sampleRate) || !Number.isInteger(f.channels)) return '—';
  const tag = { 1: 'PCM', 6: 'A-law', 7: 'mu-law' }[f.tag] || 'an unknown format';
  const bits = Number.isInteger(f.bitsPerSample) && f.bitsPerSample > 0 && f.tag === 1 ? ` ${f.bitsPerSample}-bit` : '';
  return `${tag}${bits}, ${Number((f.sampleRate / 1000).toFixed(2))} kHz, ${f.channels} channel${f.channels === 1 ? '' : 's'}`;
}

/// A device's line for Logs (the design, 2): states, formats, counts and
/// sizes, never what a device carries. Made from `event`, the wasm's
/// (onCamera, onMicrophone, onUsb, onPrinter, onDrive) or the page's own (`shared`, `unshared`,
/// `failed`), by its kind and the fields that name a state, a format, an
/// id or a number alone, so a sample's, a packet's or a transfer's bytes,
/// a control transfer's setup and a device's descriptors never reach it,
/// whatever the event holds, nor a printed document's (docs/design/
/// 2026-12-27-printing-to-this-computer.md). `channel` is 'camera',
/// 'microphone', 'usb', 'printer' or 'folder', whose name and files' names
/// are the person's too and never in it;
/// an error is named by its name alone, never its message, which a browser
/// may fill with a device's label.
export function deviceLogLine(channel, event) {
  const e = event && typeof event === 'object' ? event : {};
  const kind = typeof e.kind === 'string' ? e.kind.replace(/[^a-z-]/g, '').slice(0, 24) : '';
  const id = (v) => (Number.isInteger(v) && v >= 0 ? String(v) : '?');
  const why = e.error && typeof e.error.name === 'string' ? ': ' + e.error.name.replace(/[^A-Za-z]/g, '').slice(0, 40) : '';
  if (channel === 'camera') {
    const cam = 'camera ' + id(e.camera);
    switch (kind) {
      case 'ready': return 'camera: the remote desktop takes cameras';
      case 'gone': return 'camera: the remote desktop no longer takes cameras';
      case 'shared': return `${cam} shared: ${Array.isArray(e.mediaTypes) ? e.mediaTypes.length : 0} media types offered, the largest ${mediaTypeWords(Array.isArray(e.mediaTypes) ? e.mediaTypes[0] : null)}`;
      case 'unshared': return `${cam} no longer shared`;
      case 'failed': return `camera not shared${why}`;
      // Core's words for why it could not add the camera, which name no
      // device and carry nothing of one.
      case 'refused': return `${cam} not added` + (typeof e.reason === 'string' && e.reason ? ': ' + e.reason.slice(0, 120) : '');
      case 'activated': return `${cam} activated by the remote desktop`;
      case 'started': return `${cam} stream ${id(e.stream)} started: ${mediaTypeWords(e.mediaType)}`;
      case 'stopped': return `${cam} stopped by the remote desktop`;
      case 'deactivated': return `${cam} deactivated by the remote desktop`;
      default: return `camera event ${kind || '?'}`;
    }
  }
  if (channel === 'microphone') {
    switch (kind) {
      case 'ready': return 'microphone: the remote desktop takes a microphone';
      case 'open': return `microphone: the remote desktop listens, ${micFormatWords(e.format)}, ${Number.isInteger(e.framesPerPacket) ? e.framesPerPacket : '?'} frames a packet`;
      case 'format': return `microphone: the remote desktop asks for ${micFormatWords(e.format)}`;
      case 'closed': return 'microphone: the remote desktop stopped listening';
      case 'shared': return 'microphone shared';
      case 'unshared': return 'microphone no longer shared';
      case 'failed': return `microphone not shared${why}`;
      default: return `microphone event ${kind || '?'}`;
    }
  }
  if (channel === 'printer') {
    const print = 'print ' + id(e.job);
    // The two words an event may bring: core's for a refusal, which name a
    // status, and why a job failed, one of three.
    const reason = typeof e.reason === 'string' && e.reason ? ': ' + e.reason.slice(0, 120) : '';
    const for_ = typeof e.why === 'string' ? ': ' + e.why.replace(/[^a-z-]/g, '').slice(0, 24) : '';
    switch (kind) {
      case 'shared': return 'printer put on the remote desktop';
      case 'unshared': return 'printer taken off the remote desktop';
      case 'accepted': return 'printer: the remote desktop took it';
      case 'refused': return 'printer: not taken' + reason;
      case 'started': return `${print} began`;
      case 'ended': return `${print} came whole, ${formatBytes(e.size)}`;
      case 'dropped': return `${print} dropped${for_}`;
      case 'failed': return `${print} failed${for_}`;
      case 'too-many': return 'print refused: too many at once';
      default: return `printer event ${kind || '?'}`;
    }
  }
  if (channel === 'folder') {
    switch (kind) {
      case 'shared': return 'folder put on the remote desktop';
      case 'unshared': return 'folder taken off the remote desktop';
      case 'accepted': return 'folder: the remote desktop took it';
      case 'refused': return 'folder: not taken' + (typeof e.reason === 'string' && e.reason ? ': ' + e.reason.slice(0, 120) : '');
      case 'failed': return `folder not shared${why}`;
      case 'lost': return 'folder: the browser no longer lets the page read it';
      default: return `folder event ${kind || '?'}`;
    }
  }
  const dev = 'USB device ' + id(e.device);
  switch (kind) {
    case 'ready': return 'usb: the remote desktop takes USB devices';
    case 'gone': return 'usb: the remote desktop no longer takes USB devices';
    case 'shared': return `${dev} shared: ${Number.isInteger(e.configurations) ? e.configurations : '?'} configurations`;
    case 'unshared': return `${dev} no longer shared`;
    case 'failed': return `usb device not shared${why}`;
    case 'added': return `${dev} added by the remote desktop`;
    case 'refused': return `${dev} not added` + (typeof e.reason === 'string' && e.reason ? ': ' + e.reason.slice(0, 120) : '');
    case 'retracted': return `${dev} given back by the remote desktop`;
    default: return `usb event ${kind || '?'}`;
  }
}

/// The name a shared camera goes to the remote desktop by (MS-RDPECAM
/// 2.2.2.3, the Device Added Notification's DeviceName): its label as the
/// browser gives it once it has the permission, less the vendor and product
/// ids Chrome adds in brackets, at most 64 characters; or for one it still
/// does not name, Camera and `number`, the id the page gave it.
export function cameraName(label, number) {
  const text = typeof label === 'string' ? label.replace(/\s*\([0-9a-f]{4}:[0-9a-f]{4}\)\s*$/i, '').trim() : '';
  if (text) return Array.from(text).slice(0, 64).join('');
  return Number.isInteger(number) && number > 0 ? `Camera ${number}` : 'Camera';
}

/// An engine's counters for Statistics (devices.mjs: the camera's samples,
/// bytes, keyframes and encode time, the microphone's packets, bytes and
/// silent packets), from its `stats()` as devices.mjs answers them, or from
/// a `counters` object or `counters()`; each a finite number, anything else
/// left out, so a counter the engine does not keep reads as a dash.
export function deviceCounts(engine) {
  let c = null;
  try {
    if (engine && typeof engine.stats === 'function') c = engine.stats();
    else c = engine && (typeof engine.counters === 'function' ? engine.counters() : engine.counters);
  } catch (_) {
    c = null;
  }
  const out = {};
  if (!c || typeof c !== 'object') return out;
  for (const [key, value] of Object.entries(c)) if (typeof value === 'number' && Number.isFinite(value)) out[key] = value;
  return out;
}
