#!/usr/bin/env python3
"""The test suite's live checks: the page as it ships, signed in to a real
server through a proxy of its own, and held to what the server's own side
says it got (docs/design/2026-11-17-the-test-suite.md, layer 2).

    RDP_HOST=... RDP_PORT=3389 RDP_USER=... RDP_PASSWORD=... RDP_SERVER_PIN=sha256//... \\
    python3 tools/suite/live.py input --stage-listen ADDRESS:PORT \\
        --start 'COMMAND that shows {url} full screen in the guest' [--stop 'COMMAND']
    python3 tools/suite/live.py sound --stage-listen ADDRESS:PORT --start ... [--stop ...]

`input` signs in with headless Chrome, has the guest's own browser show the
stage's `input` scene (tools/suite/stage/, served here on `--stage-listen`,
an address the guest reaches), and then presses, releases, turns the wheel
and types through the page, as a person's mouse and keyboard would. The
scene says each event it got, with where. So:

- **a press lands on the pixel it was made on**: the place the guest says,
  for each button, the desktop's corners among them;
- **the page shows it there**: the scene marks each press with a cross one
  pixel wide, its own pixel black, and the page's canvas is read at that
  pixel and beside it;
- **the wheel turns the way it was turned**, and **each key arrives as the
  key that was pressed**, by its code, pressed and released, with Shift
  where Shift was held.

With `--scale 2` the page is shown a display of two pixels to each of its
own: it asks for a desktop of twice the pixels at 200 %, a pointer's place
comes in halves of the page's pixel, and every pixel of the desktop, the odd
ones too, has to be reached. The scene counts in the screen's own pixels.

`--shift 1` makes every press one pixel to the right of where it is held to
be, and the check has to fail by it: a check is shown to see a fault before
its passing is believed.

`sound` signs in with sound asked for, has the guest's browser show the
stage's `sound` scene, and presses once on it, at which the scene plays a
tone of 440 Hz on the left and 880 Hz on the right for three seconds. What
the page then plays is taken where it hands each block to the browser to be
played (its `AudioBufferSourceNode`s' `start`, heard by a script the harness
puts in the page before it loads): the samples and the moment each block is
to sound. So **what plays is what was played**: each side its own tone and
not the other's, for as long as it sounded there, with no gap in it.
`--muted` leaves the page muted, as a connection never heard begins, and
the check has to fail by it.

A server that shows a window of its own before the desktop, as xrdp and
gnome-remote-desktop do, is signed in to there by `--sign-in`, a script
typed through the page once it has connected, in the recorder's own words
(remo-live's examples/support/sign_in.rs): `wait:MS`, `key:NAME`,
`type-env:NAME` (the value of an environment variable, never printed) and
`redirect`, where the server ends the connection with one: the page follows
it by itself, and the check waits there until the page's own count of
redirects says it has.

    >>> sign_in_steps('wait:2500 type-env:RDP_PASSWORD key:enter redirect')
    [('wait', 2.5), ('type-env', 'RDP_PASSWORD'), ('key', 'Enter'), ('redirect', None)]
    >>> sign_in_steps('key:down key:up key:tab')
    [('key', 'ArrowDown'), ('key', 'ArrowUp'), ('key', 'Tab')]
    >>> sign_in_steps('press:enter')
    Traceback (most recent call last):
    ...
    ValueError: press:enter: a step is wait:MS, key:NAME, type-env:NAME or redirect
    >>> sign_in_steps('')
    []

The sign-in is the `RDP_*` variables', as `make live_login` reads them; how a
browser is started in a guest is the caller's to know. What a run saw goes
under `recordings/runs/`, which git ignores: the page's console, the
canvas at the end, a report. Exit status 0 when every check holds.

The pure parts are doctested (`make test_tools`):

    >>> presses(1280, 800)[:3]
    [(0, 0, 'left'), (1279, 799, 'left'), (1279, 0, 'right')]
    >>> len({(x, y) for x, y, _ in presses(1280, 800)}) == len(presses(1280, 800))
    True

What the guest said of two presses, the second a pixel to the right of where
it was made:

    >>> got = [{'what': 'pointer', 'n': 2, 'type': 'pointerup', 'x': 5, 'y': 7, 'button': 0},
    ...        {'what': 'pointer', 'n': 1, 'type': 'pointerdown', 'x': 5, 'y': 7, 'button': 0},
    ...        {'what': 'pointer', 'n': 3, 'type': 'pointerdown', 'x': 11, 'y': 9, 'button': 2},
    ...        {'what': 'pointer', 'n': 4, 'type': 'pointerup', 'x': 11, 'y': 9, 'button': 2}]
    >>> press_faults([(5, 7, 'left'), (10, 9, 'right')], got)
    ['press 2 at (10, 9) right: the guest got pointerdown at (11, 9) button 2']
    >>> press_faults([(5, 7, 'left')], got[:1])
    ['press 1 at (5, 7) left: the guest got 1 of its 2 events']
    >>> press_faults([(5, 7, 'left')], got)
    ['the guest got 2 pointer events nothing sent']

A key is its code, pressed then released, with Shift as it was held:

    >>> keys = [{'what': 'key', 'n': 1, 'type': 'keydown', 'code': 'KeyA', 'shift': False},
    ...         {'what': 'key', 'n': 2, 'type': 'keyup', 'code': 'KeyA', 'shift': False}]
    >>> key_faults([('KeyA', False)], keys)
    []
    >>> key_faults([('KeyB', False)], keys)
    ['key 1 KeyB: the guest got keydown KeyA']
    >>> key_faults([('KeyA', True)], keys)
    ['key 1 KeyA with Shift: the guest got keydown KeyA without Shift']

Where the guest's browser reads a key's place off a server that numbers its
keys another way (Firefox on xrdp's X server, whose arrows are XFree86's 100,
102, 98 and 104, which Firefox reads as evdev's Convert, NonConvert, nothing
and NumpadEnter), a key is held by the name the guest gives it instead:

    >>> arrow = [{'what': 'key', 'n': 1, 'type': 'keydown', 'code': 'Convert', 'key': 'ArrowLeft', 'shift': False},
    ...          {'what': 'key', 'n': 2, 'type': 'keyup', 'code': 'Convert', 'key': 'ArrowLeft', 'shift': False}]
    >>> key_faults([('ArrowLeft', False)], arrow)
    ['key 1 ArrowLeft: the guest got keydown Convert']
    >>> key_faults([('ArrowLeft', False)], arrow, by_name=True)
    []
    >>> key_faults([('ArrowRight', False)], arrow, by_name=True)
    ['key 1 ArrowRight: the guest got keydown ArrowLeft']
    >>> [key_name(code, shift) for code, shift in (('KeyA', False), ('KeyA', True), ('Digit5', True), ('Space', False), ('Tab', False))]
    ['a', 'A', '%', ' ', 'Tab']

A server may keep the pointer off its desktop's last column and row
(xorgxrdp does, by one pixel: "without the minus 2, strange things happen
when dragging past the width or height", rdpMouse.c), and a press there
lands where the server lets it:

    >>> landing((1279, 799), 1280, 800, 1), landing((1278, 5), 1280, 800, 1), landing((1279, 799), 1280, 800, 0)
    ((1278, 798), (1278, 5), (1279, 799))

A mark is a cross in its button's colour through a black pixel, on white:

    >>> kind_of((0, 0, 0)), kind_of((224, 0, 0)), kind_of((0, 160, 0)), kind_of((0, 0, 224)), kind_of((255, 255, 255))
    ('black', 'left', 'middle', 'right', 'white')
    >>> kind_of((120, 120, 120)) is None
    True
    >>> mark_samples(0, 0, 1280, 800)
    [((0, 0), 'centre'), ((8, 0), 'arm'), ((0, 8), 'arm'), ((8, 8), 'white')]
    >>> len(mark_samples(640, 400, 1280, 800))
    9

A tone is heard by how much of a side's power lies at its frequency. One
second of 440 Hz at 8 kHz, and of 440 and 880 Hz in equal parts:

    >>> import math
    >>> pure = [0.5 * math.sin(2 * math.pi * 440 * n / 8000) for n in range(8000)]
    >>> round(share_at(pure, 8000, 440), 3), round(share_at(pure, 8000, 880), 3)
    (1.0, 0.0)
    >>> both = [a + 0.5 * math.sin(2 * math.pi * 880 * n / 8000) for n, a in enumerate(pure)]
    >>> round(share_at(both, 8000, 440), 2), round(share_at(both, 8000, 880), 2)
    (0.5, 0.5)
    >>> share_at([0.0] * 100, 8000, 440)
    0.0

What sounded is from the first loud sample to the last, and a gap is a block
that is to start later than the one before it ends:

    >>> loud_span([0.0] * 10 + pure[:4000] + [0.0] * 20)
    (11, 4010)
    >>> loud_span([0.0] * 50) is None
    True
    >>> gaps([(1.0, 441, 44100), (1.01, 441, 44100), (1.05, 441, 44100), (1.06, 441, 44100)])
    [30.0]
    >>> gaps([(1.0, 441, 44100), (1.01, 441, 44100)])
    []

Three seconds of the scene's two tones, each on its own side, and the same
with the sides the other way round, or with a gap, or silent:

    >>> rate = 8000
    >>> tone = lambda hz: [0.4 * math.sin(2 * math.pi * hz * n / rate) for n in range(3 * rate)]
    >>> blocks = [(1.0 + i * 0.1, 800, rate) for i in range(30)]
    >>> sound_faults(tone(440), tone(880), rate, blocks, 3.0, 440, 880)
    []
    >>> sound_faults(tone(880), tone(440), rate, blocks, 3.0, 440, 880)[0]
    "the left side: 0 % of what sounded is at 440 Hz, and 100 % at 880 Hz, the right side's"
    >>> late = [(when + (0.05 if i >= 10 else 0), n, r) for i, (when, n, r) in enumerate(blocks)]
    >>> sound_faults(tone(440), tone(880), rate, late, 3.0, 440, 880)
    ['1 gap in what was played, the longest 50.0 ms']
    >>> sound_faults([0.0] * 100, [0.0] * 100, rate, [], 3.0, 440, 880)
    ['nothing sounded: the page played 0 blocks']
    >>> sound_faults(tone(440)[:rate], tone(880)[:rate], rate, blocks[:10], 3.0, 440, 880)
    ['a tone of 3.0 s sounded for 1.0 s']
"""
import argparse
import array
import base64
import json
import math
import os
import queue
import shutil
import socket
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import browser_repro as br  # tools/browser_repro.py, found through the path above
import harness_log
import record  # beside this file: the stage's server

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..'))
# How long the guest is given to say an event it was sent.
SAID_WITHIN_S = 5
# The buttons as CDP names them, with the bit each has in `buttons` and the
# number a pointer event's `button` has.
BUTTONS = {'left': (1, 0), 'middle': (4, 1), 'right': (2, 2)}
# The keys pressed, by their code: letters, digits, the keys that edit and
# move, and one with Shift held.
KEYS = [('KeyA', False), ('KeyQ', False), ('KeyZ', False), ('Digit1', False), ('Digit9', False),
        ('Space', False), ('Enter', False), ('Tab', False), ('Backspace', False),
        ('ArrowLeft', False), ('ArrowRight', False), ('ArrowUp', False), ('ArrowDown', False),
        ('KeyA', True), ('Digit5', True)]


def note(text):
    harness_log.logging.info(text)


def presses(width, height):
    """Where the pointer is pressed on a desktop of `width` x `height`, and
    with which button: its four corners, its middle, and points between, no
    two near enough for their marks to meet."""
    w, h = width - 1, height - 1
    return [(0, 0, 'left'), (w, h, 'left'), (w, 0, 'right'), (0, h, 'middle'),
            (width // 2, height // 2, 'left'), (width // 2 - 41, height // 2 - 33, 'right'),
            (width // 4 + 1, height * 3 // 4, 'middle'), (width * 3 // 4, height // 4 + 1, 'left'),
            (77, 301, 'left'), (w - 100, h - 57, 'right')]


def in_order(said, what):
    """The events of kind `what` the stage said, in the order it said them."""
    return sorted((e for e in said if e.get('what') == what), key=lambda e: e.get('n', 0))


def landing(at, width, height, inside):
    """Where a press at `at` lands on a server that keeps the pointer
    `inside` pixels off its desktop's last column and row."""
    return (min(at[0], width - 1 - inside), min(at[1], height - 1 - inside))


def key_name(code, shift):
    """The name a US keyboard's key has for the guest (KeyboardEvent.key)."""
    if code.startswith('Key'):
        return code[3] if shift else code[3].lower()
    if code.startswith('Digit'):
        return ')!@#$%^&*('[int(code[5])] if shift else code[5]
    return ' ' if code == 'Space' else code


def press_faults(sent, said):
    """What is wrong with the pointer events the guest said for the presses
    `sent`, each (x, y, button): a press is a pointerdown and a pointerup at
    its own pixel with its own button, in order, and nothing else comes."""
    got = [e for e in in_order(said, 'pointer') if e.get('type') in ('pointerdown', 'pointerup')]
    faults = []
    for i, (x, y, button) in enumerate(sent):
        mine = got[i * 2:i * 2 + 2]
        name = f'press {i + 1} at ({x}, {y}) {button}'
        if len(mine) < 2:
            faults.append(f'{name}: the guest got {len(mine)} of its 2 events')
            continue
        for event, kind in zip(mine, ('pointerdown', 'pointerup')):
            if (event.get('type'), event.get('x'), event.get('y'), event.get('button')) != (kind, x, y, BUTTONS[button][1]):
                faults.append('{}: the guest got {} at ({}, {}) button {}'.format(
                    name, event.get('type'), event.get('x'), event.get('y'), event.get('button')))
                break
    if len(got) > len(sent) * 2:
        faults.append(f'the guest got {len(got) - len(sent) * 2} pointer events nothing sent')
    return faults


def key_faults(sent, said, by_name=False):
    """What is wrong with the key events the guest said for the keys `sent`,
    each (code, whether Shift was held): a keydown and a keyup of that code,
    with Shift as it was. Shift's own events are not counted. With `by_name`
    a key is the name the guest gives it, not its place."""
    got = [e for e in in_order(said, 'key') if not str(e.get('code', '')).startswith('Shift')]
    faults = []
    for i, (code, shift) in enumerate(sent):
        mine = got[i * 2:i * 2 + 2]
        name = f'key {i + 1} {code}' + (' with Shift' if shift else '')
        if len(mine) < 2:
            faults.append(f'{name}: the guest got {len(mine)} of its 2 events')
            continue
        for event, kind in zip(mine, ('keydown', 'keyup')):
            said_it, want = (event.get('key'), key_name(code, shift)) if by_name else (event.get('code'), code)
            if (event.get('type'), said_it) != (kind, want):
                faults.append(f"{name}: the guest got {event.get('type')} {event.get('key') if by_name else event.get('code')}")
                break
            # Shift is held through the press; it may be let go before the release is seen.
            if kind == 'keydown' and bool(event.get('shift')) != shift:
                faults.append('{}: the guest got keydown {} {} Shift'.format(
                    name, code, 'with' if event.get('shift') else 'without'))
                break
    if len(got) > len(sent) * 2:
        faults.append(f'the guest got {len(got) - len(sent) * 2} key events nothing sent')
    return faults


def kind_of(rgb):
    """What a pixel of the input scene is: 'black', 'white', or the button
    whose mark has that colour; None for anything else."""
    r, g, b = rgb
    if max(r, g, b) < 64:
        return 'black'
    if min(r, g, b) > 192:
        return 'white'
    for name, (high, low1, low2) in (('left', (r, g, b)), ('middle', (g, r, b)), ('right', (b, r, g))):
        if high > 128 and low1 < 80 and low2 < 80:
            return name
    return None


def mark_samples(x, y, width, height):
    """The pixels read around a mark at (x, y), each with what it has to be:
    the mark's own pixel, pixels on its arms, and pixels beside them, those
    that lie on the desktop."""
    wanted = [((x, y), 'centre')]
    wanted += [((x + dx, y + dy), 'arm') for dx, dy in ((-8, 0), (8, 0), (0, -8), (0, 8))]
    wanted += [((x + dx, y + dy), 'white') for dx, dy in ((-8, -8), (8, -8), (-8, 8), (8, 8))]
    return [(at, what) for at, what in wanted if 0 <= at[0] < width and 0 <= at[1] < height]


def mark_faults(page, sent, width, height):
    """What is wrong with the marks the page shows for the presses `sent`."""
    faults = []
    for i, (x, y, button) in enumerate(sent):
        for (px, py), what in mark_samples(x, y, width, height):
            d = page.evaluate(f'window.remoPixels({px}, {py}, 1, 1).then((d) => [d[0], d[1], d[2]])', await_promise=True)
            want = {'centre': 'black', 'arm': button, 'white': 'white'}[what]
            if kind_of(tuple(d)) != want:
                faults.append(f'press {i + 1} at ({x}, {y}) {button}: the page shows {tuple(d)} at ({px}, {py}), '
                              f'where the mark is {want}')
                break
    return faults


# A sign-in script's keys, as the page's keyboard events name them.
STATISTICS_JS = "typeof window.remoStatistics === 'function' ? window.remoStatistics() : []"
SIGN_IN_KEYS = {'enter': 'Enter', 'tab': 'Tab', 'escape': 'Escape', 'space': 'Space',
                'up': 'ArrowUp', 'down': 'ArrowDown'}


def sign_in_steps(script):
    """A sign-in script's steps, each (kind, value)."""
    steps = []
    for word in script.split():
        kind, _, value = word.partition(':')
        if kind == 'wait' and value.isdigit():
            steps.append(('wait', int(value) / 1000))
        elif kind == 'key' and value in SIGN_IN_KEYS:
            steps.append(('key', SIGN_IN_KEYS[value]))
        elif kind == 'type-env' and value.replace('_', '').isalnum():
            steps.append(('type-env', value))
        elif word == 'redirect':
            steps.append(('redirect', None))
        else:
            raise ValueError(f'{word}: a step is wait:MS, key:NAME, type-env:NAME or redirect')
    return steps


def redirects_of(groups):
    """How many redirects the page has followed, by its own Statistics
    (`window.remoStatistics()`), or 0 where it says none.

    >>> redirects_of([{'title': 'Network', 'rows': [{'key': 'Sent', 'value': '2 KB'}, {'key': 'Redirects', 'value': '2'}]}])
    2
    >>> redirects_of([{'title': 'Video', 'rows': [{'key': 'Redirects', 'value': '5'}]}]), redirects_of([]), redirects_of(None)
    (0, 0, 0)
    >>> redirects_of([{'title': 'Network', 'rows': [{'key': 'Redirects', 'value': 'none'}]}])
    0
    """
    for group in groups or []:
        if group.get('title') == 'Network':
            for row in group.get('rows', []):
                if row.get('key') == 'Redirects' and str(row.get('value')).isdigit():
                    return int(row['value'])
    return 0


def share_at(samples, rate, hz):
    """How much of `samples`' power is at `hz`, 0 to 1 (Goertzel's filter): 1
    for a tone of that frequency alone, 0 for silence or another tone."""
    n = len(samples)
    total = sum(x * x for x in samples)
    if not n or total <= 0:
        return 0.0
    w = 2 * math.pi * hz / rate
    coeff = 2 * math.cos(w)
    s1 = s2 = 0.0
    for x in samples:
        s1, s2 = x + coeff * s1 - s2, s1
    power = s1 * s1 + s2 * s2 - coeff * s1 * s2
    return min(1.0, 2 * power / (n * total))


def loud_span(samples, floor=0.01):
    """(first, one past the last) of the samples louder than `floor`, or
    None where none is."""
    loud = [i for i, x in enumerate(samples) if abs(x) > floor]
    return (loud[0], loud[-1] + 1) if loud else None


def gaps(blocks):
    """The gaps in what was played, in milliseconds: `blocks` is (when it is
    to start in seconds, its frames, its rate) in the order they were handed
    over, and a gap is a block that starts more than a millisecond after the
    one before it ends."""
    out = []
    for (when, frames, rate), (after, _, _) in zip(blocks, blocks[1:]):
        gap = (after - (when + frames / rate)) * 1000
        if gap > 1:
            out.append(round(gap, 1))
    return out


def sound_faults(left, right, rate, blocks, seconds, left_hz, right_hz):
    """What is wrong with what the page played, as samples a side and the
    blocks they came in: `seconds` of `left_hz` on the left and `right_hz` on
    the right, each side its own tone, with no gap."""
    span = loud_span([max(abs(a), abs(b)) for a, b in zip(left, right)])
    if not span:
        return [f'nothing sounded: the page played {len(blocks)} blocks']
    faults = []
    sounded = (span[1] - span[0]) / rate
    if abs(sounded - seconds) > 0.3:
        faults.append(f'a tone of {seconds} s sounded for {round(sounded, 1)} s')
    for name, samples, mine, other, whose in (('left', left, left_hz, right_hz, 'right'),
                                                ('right', right, right_hz, left_hz, 'left')):
        heard = samples[span[0]:span[1]]
        own, cross = share_at(heard, rate, mine), share_at(heard, rate, other)
        if own < 0.9 or cross > 0.05:
            faults.append(f"the {name} side: {round(own * 100)} % of what sounded is at {mine} Hz, "
                          f"and {round(cross * 100)} % at {other} Hz, the {whose} side's")
    # The gaps while it sounded: a block that starts within the tone.
    during = gaps(blocks)
    if during and not faults:
        faults.append('{} gap{} in what was played, the longest {} ms'.format(
            len(during), '' if len(during) == 1 else 's', max(during)))
    return faults


# Put in the page before it loads: each block the page hands the browser to
# be played is kept, with the moment it is to sound, as the page gave them.
SOUND_TAP_JS = """
(() => {
  const heard = window.__remoSound = { blocks: [], rate: 0 };
  const start = AudioBufferSourceNode.prototype.start;
  AudioBufferSourceNode.prototype.start = function (when, ...rest) {
    try {
      const b = this.buffer;
      if (b) {
        heard.rate = b.sampleRate;
        heard.blocks.push({ when: when || this.context.currentTime, rate: b.sampleRate,
                            left: b.getChannelData(0).slice(), right: b.getChannelData(b.numberOfChannels > 1 ? 1 : 0).slice() });
      }
    } catch (_) { /* a block that cannot be read is played all the same */ }
    return start.call(this, when, ...rest);
  };
})()
"""
# What was kept, as the harness takes it: each side's samples as 32-bit
# floats in base64, and the blocks' moments and lengths.
SOUND_TAKE_JS = """
(() => {
  const heard = window.__remoSound;
  const frames = heard.blocks.reduce((n, b) => n + b.left.length, 0);
  const side = (name) => {
    const all = new Float32Array(frames);
    let at = 0;
    for (const b of heard.blocks) { all.set(b[name], at); at += b[name].length; }
    const bytes = new Uint8Array(all.buffer);
    let s = '';
    for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    return btoa(s);
  };
  return { rate: heard.rate, blocks: heard.blocks.map((b) => [b.when, b.left.length, b.rate]), left: side('left'), right: side('right') };
})()
"""


def free_port():
    with socket.socket() as s:
        s.bind(('127.0.0.1', 0))
        return s.getsockname()[1]


class Stage:
    """The stage served to the guest, and what its scene has said so far."""

    def __init__(self, listen):
        self.heard = queue.Queue()
        self.said = []
        self.server = record.serve_stage(listen, self.heard)

    def take(self, timeout=0.0):
        """Everything said by now, waiting up to `timeout` for the first."""
        try:
            self.said.append(self.heard.get(timeout=timeout) if timeout else self.heard.get_nowait())
            while True:
                self.said.append(self.heard.get_nowait())
        except queue.Empty:
            pass
        return self.said

    def wait_for(self, done, within):
        """Whether `done(said)` came true within `within` seconds."""
        deadline = time.monotonic() + within
        while not done(self.take()):
            left = deadline - time.monotonic()
            if left <= 0:
                return False
            self.take(min(left, 0.2))
        return True

    def close(self):
        self.server.shutdown()


def mouse(page, kind, x, y, button='none', buttons=0, clicks=0):
    rect = page.canvas_rect()
    size = page.canvas_size()
    page.call('Input.dispatchMouseEvent', {
        'type': kind, 'x': rect['x'] + (x + 0.5) * rect['w'] / size['w'],
        'y': rect['y'] + (y + 0.5) * rect['h'] / size['h'],
        'button': button, 'buttons': buttons, 'clickCount': clicks})


class Live:
    """A live check's set-up and its end: the stage served, a proxy of its
    own, headless Chrome signed in through it, and the guest's browser on a
    scene that has said it is ready."""

    def __init__(self, args, out, report):
        self.args, self.out, self.report = args, out, report
        self.scratch = tempfile.mkdtemp(prefix='remo-suite-')
        self.stage = self.proxy = self.cdp = self.page = None

    def open(self, scene, audio=False, before_load=None):
        """Sign in and start `scene`; the scene's `ready` event."""
        args, out = self.args, self.out
        host, port = os.environ['RDP_HOST'], int(os.environ.get('RDP_PORT') or 3389)
        self.stage = Stage(args.stage_listen)
        proxy_port = free_port()
        proxy_log = open(os.path.join(out, 'proxy.log'), 'w')  # noqa: SIM115
        self.proxy = subprocess.Popen(
            [os.path.join(ROOT, 'target', 'release', 'remo-proxy'), '--listen', f'127.0.0.1:{proxy_port}',
             '--allow-cidr', f'{host}/32:{port}', '--server-pin', os.environ['RDP_SERVER_PIN']],
            stdout=proxy_log, stderr=proxy_log)
        width, height = args.width, args.height
        argv = ['google-chrome', '--no-sandbox', '--no-first-run', '--remote-debugging-pipe',
                '--user-data-dir=' + os.path.join(self.scratch, 'chrome-profile'),
                f'--window-size={width + 40},{height + 120}', '--disable-background-timer-throttling',
                '--disable-renderer-backgrounding', '--autoplay-policy=no-user-gesture-required',
                '--headless=new', 'about:blank']
        self.cdp = br.Cdp(argv, open(os.path.join(out, 'chrome.log'), 'w'))  # noqa: SIM115
        page = self.page = br.Page(self.cdp, os.path.join(out, 'console.log'))
        if args.scale != 1:
            page.call('Emulation.setDeviceMetricsOverride', br.device_metrics(args.scale))
        if before_load:
            page.call('Page.addScriptToEvaluateOnNewDocument', {'source': before_load})
        deadline = time.monotonic() + 10
        while True:
            try:
                page.navigate(f'http://localhost:{proxy_port}/?log=debug')
                break
            except (RuntimeError, TimeoutError):
                if time.monotonic() > deadline:
                    raise
                time.sleep(0.2)
        ns = argparse.Namespace(user=os.environ['RDP_USER'], host=host, port=port, domain='', display=None,
                                width=width, height=height, expect_refusal=False, clipboard=None,
                                clipboard_controls=None, clipboard_auto=False, audio=audio)
        if not br.connect(page, ns, os.environ['RDP_PASSWORD']):
            raise RuntimeError(f'the page did not sign in: {page.status()}')
        # The server's own sign-in window, where it shows one: typed through the page, which
        # follows a redirect itself and counts it.
        redirects = 0
        for kind, value in sign_in_steps(args.sign_in or ''):
            if kind == 'redirect':
                redirects += 1
                deadline = time.monotonic() + 60
                while redirects_of(page.evaluate(STATISTICS_JS)) < redirects:
                    if time.monotonic() > deadline:
                        raise RuntimeError(f'redirect {redirects} of the sign-in did not come: {page.status()}')
                    time.sleep(0.1)
            elif kind == 'wait':
                time.sleep(value)
            elif kind == 'key':
                br.press_key(page, value)
            elif kind == 'type-env':
                try:
                    br.type_text(page, os.environ[value])
                except (KeyError, ValueError):
                    raise RuntimeError(f'{value} is not set, or has a character the harness cannot type') from None
        note('signed in; starting the scene')
        url = record.stage_url(args.stage_listen, scene)
        subprocess.run(args.start.replace('{url}', url), shell=True, check=True)
        if not self.stage.wait_for(lambda said: any(e.get('what') == 'ready' for e in said), 90):
            raise RuntimeError('the guest did not open the stage')
        ready = next(e for e in self.stage.said if e.get('what') == 'ready')
        size = page.canvas_size()
        self.report['guest'] = {k: ready.get(k) for k in ('width', 'height', 'ratio', 'focus')}
        self.report['canvas'] = size
        # The scene's page has drawn; let its first picture reach the canvas.
        time.sleep(1.5)
        return ready

    def press(self, x, y, button='left', shift=0):
        """One press and release at the desktop's pixel (x, y), the pointer
        moved onto it first; with `shift`, made that far to its right."""
        page = self.page
        bit = BUTTONS[button][0]
        near = x - 6 if x >= 6 else x + 6
        at = min(max(x + shift, 0), page.canvas_size()['w'] - 1)
        mouse(page, 'mouseMoved', near, y)
        time.sleep(0.05)
        mouse(page, 'mouseMoved', at, y)
        time.sleep(0.05)
        mouse(page, 'mousePressed', at, y, button, bit, 1)
        time.sleep(0.06)
        mouse(page, 'mouseReleased', at, y, button, 0, 1)

    def close(self):
        """Everything put back and the run's files written: the guest too."""
        report, out = self.report, self.out
        if self.cdp:
            self.cdp.close()
        if self.proxy:
            self.proxy.terminate()
            self.proxy.wait(5)
        if self.args.stop:
            subprocess.run(self.args.stop, shell=True, check=False)
        if self.stage:
            report['said'] = len(self.stage.take())
            with open(os.path.join(out, 'said.json'), 'w') as f:
                json.dump(self.stage.said, f, indent=1)
            self.stage.close()
        shutil.rmtree(self.scratch, ignore_errors=True)
        with open(os.path.join(out, 'report.json'), 'w') as f:
            json.dump(report, f, indent=1)
        for dirpath, _, names in os.walk(out):
            for name in names:
                os.chmod(os.path.join(dirpath, name), 0o600)


def sound_check(args, out):
    """The `sound` check: the report, with `passed`."""
    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {'check': 'sound', 'server': args.server, 'passed': False, 'faults': []}
    live = Live(args, out, report)
    try:
        live.open('sound', audio=True, before_load=SOUND_TAP_JS)
        page, stage = live.page, live.stage
        # A connection never heard begins muted: the speaker on the bar is opened and its Mute
        # pressed, as a person would, unless the check is to be shown a fault.
        page.evaluate("document.getElementById('audioMarker').click()")
        time.sleep(0.3)
        muted = page.evaluate("document.getElementById('barMute').getAttribute('aria-pressed') === 'true'")
        if muted and not args.muted:
            page.evaluate("document.getElementById('barMute').click()")
            time.sleep(0.3)
        page.evaluate("document.getElementById('audioMarker').click()")
        report['began_muted'] = bool(muted)
        size = page.canvas_size()
        live.press(size['w'] // 2, size['h'] // 2)
        if not stage.wait_for(lambda said: any(e.get('what') == 'playing' for e in said), SAID_WITHIN_S):
            raise RuntimeError('the scene did not say it played: the press did not reach it')
        playing = next(e for e in stage.said if e.get('what') == 'playing')
        report['played'] = {k: playing.get(k) for k in ('seconds', 'left', 'right', 'rate')}
        if not stage.wait_for(lambda said: any(e.get('what') == 'silent' for e in said), playing['seconds'] + 10):
            raise RuntimeError('the scene did not say its tone ended')
        # What is still on its way plays out.
        time.sleep(2.0)
        took = page.evaluate(SOUND_TAKE_JS)
        left, right = (array.array('f', base64.b64decode(took[name])).tolist() for name in ('left', 'right'))
        blocks = [tuple(b) for b in took['blocks']]
        span = loud_span([max(abs(a), abs(b)) for a, b in zip(left, right)])
        report['heard'] = {
            'rate': took['rate'], 'blocks': len(blocks), 'seconds': round(len(left) / took['rate'], 2) if took['rate'] else 0,
            'sounded_s': round((span[1] - span[0]) / took['rate'], 2) if span else 0,
            'peak': round(max((abs(x) for x in left + right), default=0), 3), 'gaps_ms': gaps(blocks),
        }
        if span:
            for name, samples in (('left', left), ('right', right)):
                heard = samples[span[0]:span[1]]
                report['heard'][name] = {str(hz): round(share_at(heard, took['rate'], hz), 3)
                                         for hz in (playing['left'], playing['right'])}
        report['statistics'] = [g for g in page.evaluate('window.remoStatistics()') if g.get('title') == 'Sound']
        report['faults'] += sound_faults(left, right, took['rate'] or 1, blocks, playing['seconds'],
                                         playing['left'], playing['right'])
        report['passed'] = not report['faults']
    except Exception as e:  # noqa: BLE001  # said in the report; the guest is still put back
        report['error'] = f'{type(e).__name__}: {e}'
        note(report['error'])
    finally:
        live.close()
    return report


def input_check(args, out):
    """The `input` check: the report, with `passed`."""
    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {'check': 'input', 'server': args.server, 'scale': args.scale, 'passed': False, 'faults': []}
    live = Live(args, out, report)
    try:
        ready = live.open('input')
        page, stage = live.page, live.stage
        size = page.canvas_size()
        if (ready.get('width'), ready.get('height')) != (size['w'], size['h']):
            raise RuntimeError('the scene is {}x{} of the screen\'s pixels and the desktop {}x{}: a press could not '
                               'be held to its pixel'.format(ready.get('width'), ready.get('height'),
                                                             size['w'], size['h']))
        # The guest's own ratio is the server's to choose (xrdp shows a desktop asked for at 200 %
        # at 100 %, with twice the room): the scene counts in the screen's pixels either way.
        if ready.get('ratio') != args.scale:
            note('the guest shows the scene at a ratio of {}, where the page asked for {}'.format(
                ready.get('ratio'), args.scale))

        sent = presses(size['w'], size['h'])
        for i, (x, y, button) in enumerate(sent):
            # `--shift` makes each press beside where it is said to be made:
            # the check's own check, which has to fail.
            live.press(x, y, button, args.shift)
            want = (i + 1) * 2
            if not stage.wait_for(lambda said, want=want: len(
                    [e for e in said if e.get('what') == 'pointer' and e.get('type') != 'dblclick']) >= want,
                                  SAID_WITHIN_S):
                note(f'press {i + 1} at ({x}, {y}) {button}: the guest did not say it within {SAID_WITHIN_S} s')
        # Where each press is to land: its own pixel, or the last the server lets a pointer reach.
        landed = [(*landing((x, y), size['w'], size['h'], args.far_edge), button) for x, y, button in sent]
        report['faults'] += press_faults(landed, stage.take(0.3))
        report['presses'] = len(sent)

        # The wheel, three steps one way and two the other, over the middle.
        x, y = size['w'] // 2 + 60, size['h'] // 2 + 60
        mouse(page, 'mouseMoved', x, y)
        turns = [120, 120, 120, -120, -120]
        for delta in turns:
            rect = page.canvas_rect()
            page.call('Input.dispatchMouseEvent', {
                'type': 'mouseWheel', 'x': rect['x'] + (x + 0.5) * rect['w'] / size['w'],
                'y': rect['y'] + (y + 0.5) * rect['h'] / size['h'], 'deltaX': 0, 'deltaY': delta})
            time.sleep(0.15)
        stage.wait_for(lambda said: len(in_order(said, 'wheel')) >= len(turns), SAID_WITHIN_S)
        wheel = [e.get('dy') for e in in_order(stage.take(0.3), 'wheel')]
        report['wheel'] = wheel
        down, up = wheel.count(1), wheel.count(-1)
        if not (down >= 1 and up >= 1 and wheel == [1] * down + [-1] * up):
            report['faults'].append(f'the wheel, turned down and then up: the guest got {wheel}')

        # Keys: the first press above gave the scene's page the keyboard.
        for code, shift in KEYS:
            if shift:
                br.key_event(page, 'keyDown', 'ShiftLeft', 'Shift', 16, modifiers=8)
            key, vk = br.KEY_CODES.get(code) or ((code[3].lower(), ord(code[3])) if code.startswith('Key')
                                                 else (code[5], ord(code[5])))
            typed = key.upper() if shift and len(key) == 1 else key
            br.key_event(page, 'keyDown', code, typed, vk, typed if len(typed) == 1 else None, 8 if shift else 0)
            time.sleep(0.04)
            br.key_event(page, 'keyUp', code, typed, vk, modifiers=8 if shift else 0)
            if shift:
                br.key_event(page, 'keyUp', 'ShiftLeft', 'Shift', 16)
            time.sleep(0.08)
        want = len(KEYS) * 2
        stage.wait_for(lambda said: len(
            [e for e in in_order(said, 'key') if not str(e.get('code', '')).startswith('Shift')]) >= want,
                       SAID_WITHIN_S)
        report['faults'] += key_faults(KEYS, stage.take(0.3), by_name=args.key_names)
        report['keys'] = len(KEYS)

        # The marks, once the picture has stood for a moment.
        time.sleep(1.5)
        report['faults'] += mark_faults(page, landed, size['w'], size['h'])
        shot = page.evaluate('window.remoScreenshot()', await_promise=True)
        if isinstance(shot, str) and ',' in shot:
            import base64
            with open(os.path.join(out, 'canvas.png'), 'wb') as f:
                f.write(base64.b64decode(shot.split(',', 1)[1]))
        report['passed'] = not report['faults']
    except Exception as e:  # noqa: BLE001  # said in the report; the guest is still put back
        report['error'] = f'{type(e).__name__}: {e}'
        note(report['error'])
    finally:
        live.close()
    return report


def main():
    ap = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    sub = ap.add_subparsers(dest='what', required=True)
    inp = sub.add_parser('input', help='presses, the wheel and keys through the page, held to what the guest got')
    snd = sub.add_parser('sound', help='a tone the guest plays, held to what the page hands the browser to play')
    for check in (inp, snd):
        check.add_argument('--stage-listen', required=True, metavar='ADDRESS:PORT',
                           help='where the stage is served: an address of this machine the guest reaches')
        check.add_argument('--start', required=True,
                           help="a command that shows {url} full screen in the guest's browser")
        check.add_argument('--stop', help='a command that puts the guest back, run when the check is over')
        check.add_argument('--server', default='', help='what is checked, for the report and the run\'s name')
        check.add_argument('--width', type=int, default=1280, help='the size asked for, as it looks (%(default)s)')
        check.add_argument('--height', type=int, default=800)
        check.add_argument('--sign-in', metavar='STEPS',
                           help="a sign-in typed through the page once it has connected, for a server that "
                                "shows a window of its own first: wait:MS, key:NAME, type-env:NAME, redirect")
        check.add_argument('--out', help='where the run is written (recordings/runs/<time> by default)')
    inp.add_argument('--scale', type=float, default=1,
                     help='show the page this devicePixelRatio, so that it asks for a desktop of that many '
                          'pixels to each of its own, and a pointer has to reach every one of them (1)')
    inp.add_argument('--shift', type=int, default=0, metavar='PIXELS',
                     help='press this far to the right of where each press is held to be: the check\'s own '
                          'check, which has to fail')
    inp.add_argument('--far-edge', type=int, default=0, metavar='PIXELS',
                     help="how far the server keeps a pointer off its desktop's last column and row "
                          '(xorgxrdp: 1), where a press there lands')
    inp.add_argument('--key-names', action='store_true',
                     help="hold each key by the name the guest gives it and not by its place: for a guest "
                          "whose browser reads the place off a server that numbers keys another way "
                          '(Firefox on xrdp)')
    snd.add_argument('--muted', action='store_true',
                     help='leave the page muted, as a connection never heard begins: the check\'s own check, '
                          'which has to fail')
    snd.set_defaults(scale=1)
    ap.add_argument('--verbose', action='store_true')
    args = ap.parse_args()
    harness_log.setup(verbose=args.verbose)
    for name in ('RDP_HOST', 'RDP_USER', 'RDP_PASSWORD', 'RDP_SERVER_PIN'):
        if not os.environ.get(name):
            ap.error(f'{name} is not set (the sign-in is the RDP_* variables\')')
    out = args.out or os.path.join(ROOT, 'recordings', 'runs', time.strftime('%Y%m%d-%H%M%S'))
    where = os.path.join(out, f'live-{args.server or "server"}-{args.what}')
    if args.what == 'sound':
        report = sound_check(args, where)
        heard = report.get('heard') or {}
        summary = '{} s of sound in {} blocks at {} Hz, {} s of it loud; gaps {}; {} faults'.format(
            heard.get('seconds'), heard.get('blocks'), heard.get('rate'), heard.get('sounded_s'),
            heard.get('gaps_ms'), len(report['faults']))
    else:
        report = input_check(args, where)
        summary = '{} presses, {} keys, the wheel {}; {} faults'.format(
            report.get('presses'), report.get('keys'), report.get('wheel'), len(report['faults']))
    for fault in report['faults']:
        print('  ' + fault)
    print('{}  {} {}: {}'.format('pass' if report['passed'] else 'FAIL', args.server or os.environ['RDP_HOST'],
                                 args.what, report.get('error') or summary))
    print(f'the run is in {out}')
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    sys.exit(main())
