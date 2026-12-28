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

`sizes --soften` blurs the page's canvas by a pixel on its way to the
screen, which the page's own pixels do not show, and the check has to fail
by what the browser shows.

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

`sound --paste-bytes BYTES` is the tone with a paste under it
(docs/design/2026-11-23-a-paste-in-slices.md): the session shares the
clipboard too, the scene is the stage's `sound-paste`, whose tone lasts ten
seconds and whose page says each paste it gets by its length and CRC-32,
and two seconds into the tone the page pastes a text of that many bytes on
the wire. So **the tone goes on whole while a text crosses**, **the guest
gets the text**, and **no task of the page's main thread takes longer than
the budget meanwhile** (`--task-budget-ms`, 50: the page's own record of
its long tasks, the thread its sound and its typing share).
`--cpu-slowdown N` runs the page N times slower, as on a slower computer.
`--paste-ascii` pastes ASCII alone, for a server whose own side escapes
every other character on its way to the guest (SC-24). The report also
says where the paste's own task went, by moments the page's clock is read
at: from the chord's keydown to the paste event (the browser's), the
page's handlers with the wasm's offer they queue, and how much of them the
browser's `getData` took. `--profile` samples the page's main thread
meanwhile and says where its time went by function, which slows the page:
for where, not for how much.
`--up-kbit KBIT` holds what the browser sends to that rate, by a relay
between it and the proxy (tools/netem_relay.py), as a slow uplink does: at
10000 a text of 5200000 bytes takes 4.2 s to cross, longer than the four
seconds gnome-remote-desktop waits for one, and the guest still has to get
it (the workaround of docs/design/2026-11-24-a-text-that-arrives-late.md;
before it the guest got nothing). The report says whether the page found
the text late (`arrived_late`).

`sound --burst` is the tone with the window scrolling under it three
seconds in, as a terminal printing about 100 pasted lines does (the stage's
`sound-burst`; docs/design/2026-12-11-a-paste-that-cuts-the-sound.md): the
server codes every frame of the scroll over the whole window, and those
bytes go ahead of the sound's on the one connection. `--down-kbit KBIT`
holds what the browser is sent to that rate, by the relay in front of the
proxy, so that the burst fills it as the maintainer's downlink was filled.
The page's canvas is read at every animation frame for the scene's clock
strip, so **the picture comes to the scroll's last frame** within 10 s of
its end (a picture that does not froze), and the report says how long that
took and the longest the picture stood. Every sound check also takes what
the browser plays at its output, by a ScriptProcessorNode put in front of
each AudioContext's destination, so **each gap fades out and in** and **the
sound does not dip while it plays on**: a cut, a missing fade or a fade
cancelled too late is a fault. With `--down-kbit` the gaps themselves are
counted, not faults. `--fixed-lead` turns Keep sound whole off, whose gaps
are not faded, and the check has to fail by it; `--proxy BINARY` checks
another build's proxy and page, such as the one before a change.

`sound --hole` is the tone with the guest's own sound stopped for 1.5 s
three seconds in (the stage's `sound-hole`; docs/design/2026-12-03-sound-
whole-on-a-shaky-connection.md, 6): gnome-remote-desktop sends nothing for
silence and never makes it up, so every block after it comes as late as
the hole was long. **The hole is one gap of about its length**, every block
that came is played and none at another speed; the page before
2026-12-16's change shed six blocks in seven after it, and has to fail
(`--proxy`).

`sizes` signs in, has the guest's browser show the stage's `sizes` scene,
and then asks for each desktop size the page offers, from its session
window's Desktop size, as a person would. The scene draws, in the screen's
own pixels, a band of 4 pixels along each edge in a colour of its own, each
corner in its own, and cells of 16 pixels in two greys, and draws it again
when its window changes. At each size:

- **the desktop is the size asked for**, and **the guest's window, the
  page's canvas and that size are one size**;
- **every pixel of the remote screen is where the page holds it**: each
  pixel of the page's canvas is the colour the scene drew there, so a
  pixel cut off, a row or column shifted or a picture scaled fails;
- **and where the browser shows it**: the browser's own screenshot of the
  page, in its device pixels, is the same pattern where the canvas lies,
  so a canvas drawn at a fraction of a pixel, or scaled on its way to the
  screen, fails too.

`shot` signs in, has the guest's browser show the stage's `picture` scene,
and once the page's canvas has stood still, has the guest's own session
screenshot its screen (`--guest-shot`, a command that prints it as a PNG in
base64). The screenshot is the truth, and the server's codec lost what it
lost: so the canvas is held to it by what a lossy codec does and a fault does
not (remo-live's `picture_compare --screen`): no pixel far off, no block off
on the whole, no tile's colour off one way, and no tile with detail that fits
better moved a pixel. `--alter-shot` alters the canvas on its way there, and
the check has to fail.

`camera` gives the harness's Chrome a fake camera that plays a computed
picture (tools/suite/devices.py: each frame its number as a row of cells, and
colour patches), signs in, turns the page's Share camera on, as a person would
in Settings under Devices, and has the guest's browser show the stage's
`camera` scene, which opens the camera the session gives it and draws it
large. The page's canvas is read where the scene draws it, at every animation
frame, for some seconds. So **the camera the guest gets is this computer's,
moving**: its frame numbers move on, so many different ones a second, and never
go back but where the picture loops; **its colours are its own**, within a
codec's loss; and **Share camera off takes it away** from the guest. How long a
frame took from the page's encoder to the remote screen is said too.
`--alter-camera` has the page answer every sample with the camera's first
picture, and the check has to fail by it. While the guest takes the camera's
pictures **the session bar's mark for the devices is there, a camera, and
lit**, and with Share camera off again it is gone. With `--remembered` the
connection is saved, before the page signs in, as one that shares its camera,
as an earlier session would have left it, with what the camera gave then, in
a browser that lets the page use cameras with no question, and no switch is
pressed: **the page shares the camera itself at the sign-in**, whichever login
of the server's sign-in the desktop is, **and does not turn it on until the
remote desktop takes pictures** (Logs has no `opened at` of the camera before
the stream's `started`). `--forgotten` saves it with the switch off, and the
check has to fail, the guest getting no camera.

`microphone` gives Chrome a fake microphone that plays 440 Hz for two seconds
and 880 Hz for two, signs in, and has the guest's browser show the stage's
`microphone` scene, which opens the microphone the session gives it and draws
the frequency it hears as cells, read off the page's canvas. So **with Share
microphone off the guest hears silence** (the page sends silence), and **with
it on it hears both tones, each within a bin of its frequency**. `--alter-tone`
plays other frequencies, and the check has to fail by it.

A pixel is the colour of the scene's it lies nearest:

    >>> size_region(0, 0, 64, 48), size_region(63, 0, 64, 48), size_region(3, 47, 64, 48), size_region(60, 44, 64, 48)
    ('top-left', 'top-right', 'bottom-left', 'bottom-right')
    >>> size_region(4, 3, 64, 48), size_region(4, 44, 64, 48), size_region(3, 4, 64, 48), size_region(60, 4, 64, 48)
    ('top', 'bottom', 'left', 'right')
    >>> size_region(4, 4, 64, 48), size_region(16, 4, 64, 48), size_region(16, 16, 64, 48)
    ('light', 'dark', 'light')
    >>> nearest((210, 12, 8)), nearest((100, 92, 97)), nearest((250, 250, 245))
    ('top', 'dark', 'bottom-right')

The scene's own picture passes; the same one pixel to the right, or with a
row lost, or with a column cut off, does not:

    >>> w, h = 64, 48
    >>> drawn = scene_pattern(w, h)
    >>> pattern_faults(drawn, w, h, 'the page')
    []
    >>> shifted = b''.join(drawn[y * w * 3:(y * w + 1) * 3] + drawn[y * w * 3:((y + 1) * w - 1) * 3] for y in range(h))
    >>> pattern_faults(shifted, w, h, 'the page')[0]
    'the page: 216 of 3072 pixels are not what the scene drew there, between (4, 0) and (60, 47): 80 of light, 80 of dark, 40 of right, 4 of top, 4 of top-right, 4 of bottom, 4 of bottom-right'
    >>> pattern_faults(shifted, w, h, 'the page', left_out=[(0, 0, w, h)])
    []
    >>> lost = drawn[w * 3:] + drawn[-w * 3:]
    >>> len(pattern_faults(lost, w, h, 'the page')) == 1
    True
    >>> pattern_faults(drawn, w + 2, h, 'the page')
    ['the page: 9216 bytes are no picture of 66 x 48']

A canvas the browser shows at a fraction of a device pixel is drawn over two:

    >>> device_offset(10.0, 2), device_offset(10.5, 2), device_offset(10.25, 2)
    (20, 21, None)

A choice of the Desktop size list is the size it asks for, in the screen's
pixels:

    >>> asked_size('1024 × 768', 1), asked_size('1440 × 900', 2), asked_size('Fit to browser window', 1)
    ((1024, 768), (2880, 1800), None)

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
import re
import shlex
import shutil
import socket
import statistics
import subprocess
import sys
import tempfile
import time
import zlib

sys.path.insert(
    0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
)
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import browser_repro as br  # tools/browser_repro.py, found through the path above
import devices  # beside this file: the camera's and the microphone's files, readers and rules
import harness_log
import record  # beside this file: the stage's server
import live_folder  # beside this file: the folder check
import live_license  # beside this file: the licence check
import live_program  # beside this file: one program's check
import live_print  # beside this file: the print check
import live_usb  # beside this file: the usb check

ROOT = os.path.abspath(
    os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
)
# How long the guest is given to say an event it was sent.
SAID_WITHIN_S = 5
# The buttons as CDP names them, with the bit each has in `buttons` and the
# number a pointer event's `button` has.
BUTTONS = {"left": (1, 0), "middle": (4, 1), "right": (2, 2)}
# The keys pressed, by their code: letters, digits, the keys that edit and
# move, and one with Shift held.
KEYS = [
    ("KeyA", False),
    ("KeyQ", False),
    ("KeyZ", False),
    ("Digit1", False),
    ("Digit9", False),
    ("Space", False),
    ("Enter", False),
    ("Tab", False),
    ("Backspace", False),
    ("ArrowLeft", False),
    ("ArrowRight", False),
    ("ArrowUp", False),
    ("ArrowDown", False),
    ("KeyA", True),
    ("Digit5", True),
]


def note(text):
    harness_log.logging.info(text)


def presses(width, height):
    """Where the pointer is pressed on a desktop of `width` x `height`, and
    with which button: its four corners, its middle, and points between, no
    two near enough for their marks to meet."""
    w, h = width - 1, height - 1
    return [
        (0, 0, "left"),
        (w, h, "left"),
        (w, 0, "right"),
        (0, h, "middle"),
        (width // 2, height // 2, "left"),
        (width // 2 - 41, height // 2 - 33, "right"),
        (width // 4 + 1, height * 3 // 4, "middle"),
        (width * 3 // 4, height // 4 + 1, "left"),
        (77, 301, "left"),
        (w - 100, h - 57, "right"),
    ]


def in_order(said, what):
    """The events of kind `what` the stage said, in the order it said them."""
    return sorted(
        (e for e in said if e.get("what") == what), key=lambda e: e.get("n", 0)
    )


def landing(at, width, height, inside):
    """Where a press at `at` lands on a server that keeps the pointer
    `inside` pixels off its desktop's last column and row."""
    return (min(at[0], width - 1 - inside), min(at[1], height - 1 - inside))


def key_name(code, shift):
    """The name a US keyboard's key has for the guest (KeyboardEvent.key)."""
    if code.startswith("Key"):
        return code[3] if shift else code[3].lower()
    if code.startswith("Digit"):
        return ")!@#$%^&*("[int(code[5])] if shift else code[5]
    return " " if code == "Space" else code


def press_faults(sent, said, within=0):
    """What is wrong with the pointer events the guest said for the presses
    `sent`, each (x, y, button): a press is a pointerdown and a pointerup at
    its own pixel with its own button, in order, and nothing else comes. With
    `within`, a guest told to read a press only that near (`--pointer-within`)
    may say a place up to that many pixels off each way.

    >>> said = [{'what': 'pointer', 'n': 1, 'type': 'pointerdown', 'x': 480, 'y': 900, 'button': 0},
    ...         {'what': 'pointer', 'n': 2, 'type': 'pointerup', 'x': 480, 'y': 900, 'button': 0}]
    >>> press_faults([(481, 900, 'left')], said)
    ['press 1 at (481, 900) left: the guest got pointerdown at (480, 900) button 0']
    >>> press_faults([(481, 900, 'left')], said, within=2), press_faults([(484, 900, 'left')], said, within=2) != []
    ([], True)
    """
    got = [
        e
        for e in in_order(said, "pointer")
        if e.get("type") in ("pointerdown", "pointerup")
    ]
    faults = []
    for i, (x, y, button) in enumerate(sent):
        mine = got[i * 2 : i * 2 + 2]
        name = f"press {i + 1} at ({x}, {y}) {button}"
        if len(mine) < 2:
            faults.append(f"{name}: the guest got {len(mine)} of its 2 events")
            continue
        for event, kind in zip(mine, ("pointerdown", "pointerup")):
            near = (
                isinstance(event.get("x"), int)
                and isinstance(event.get("y"), int)
                and abs(event["x"] - x) <= within
                and abs(event["y"] - y) <= within
            )
            if (event.get("type"), event.get("button")) != (
                kind,
                BUTTONS[button][1],
            ) or not near:
                faults.append(
                    "{}: the guest got {} at ({}, {}) button {}".format(
                        name,
                        event.get("type"),
                        event.get("x"),
                        event.get("y"),
                        event.get("button"),
                    )
                )
                break
    if len(got) > len(sent) * 2:
        faults.append(
            f"the guest got {len(got) - len(sent) * 2} pointer events nothing sent"
        )
    return faults


def key_faults(sent, said, by_name=False):
    """What is wrong with the key events the guest said for the keys `sent`,
    each (code, whether Shift was held): a keydown and a keyup of that code,
    with Shift as it was. Shift's own events are not counted. With `by_name`
    a key is the name the guest gives it, not its place."""
    got = [
        e
        for e in in_order(said, "key")
        if not str(e.get("code", "")).startswith("Shift")
    ]
    faults = []
    for i, (code, shift) in enumerate(sent):
        mine = got[i * 2 : i * 2 + 2]
        name = f"key {i + 1} {code}" + (" with Shift" if shift else "")
        if len(mine) < 2:
            faults.append(f"{name}: the guest got {len(mine)} of its 2 events")
            continue
        for event, kind in zip(mine, ("keydown", "keyup")):
            said_it, want = (
                (event.get("key"), key_name(code, shift))
                if by_name
                else (event.get("code"), code)
            )
            if (event.get("type"), said_it) != (kind, want):
                faults.append(
                    f"{name}: the guest got {event.get('type')} {event.get('key') if by_name else event.get('code')}"
                )
                break
            # Shift is held through the press; it may be let go before the
            # release is seen.
            if kind == "keydown" and bool(event.get("shift")) != shift:
                faults.append(
                    "{}: the guest got keydown {} {} Shift".format(
                        name, code, "with" if event.get("shift") else "without"
                    )
                )
                break
    if len(got) > len(sent) * 2:
        faults.append(
            f"the guest got {len(got) - len(sent) * 2} key events nothing sent"
        )
    return faults


def kind_of(rgb):
    """What a pixel of the input scene is: 'black', 'white', or the button
    whose mark has that colour; None for anything else."""
    r, g, b = rgb
    if max(r, g, b) < 64:
        return "black"
    if min(r, g, b) > 192:
        return "white"
    for name, (high, low1, low2) in (
        ("left", (r, g, b)),
        ("middle", (g, r, b)),
        ("right", (b, r, g)),
    ):
        if high > 128 and low1 < 80 and low2 < 80:
            return name
    return None


def mark_samples(x, y, width, height):
    """The pixels read around a mark at (x, y), each with what it has to be:
    the mark's own pixel, pixels on its arms, and pixels beside them, those
    that lie on the desktop."""
    wanted = [((x, y), "centre")]
    wanted += [
        ((x + dx, y + dy), "arm")
        for dx, dy in ((-8, 0), (8, 0), (0, -8), (0, 8))
    ]
    wanted += [
        ((x + dx, y + dy), "white")
        for dx, dy in ((-8, -8), (8, -8), (-8, 8), (8, 8))
    ]
    return [
        (at, what)
        for at, what in wanted
        if 0 <= at[0] < width and 0 <= at[1] < height
    ]


def mark_faults(page, sent, width, height):
    """What is wrong with the marks the page shows for the presses `sent`."""
    faults = []
    for i, (x, y, button) in enumerate(sent):
        for (px, py), what in mark_samples(x, y, width, height):
            d = page.evaluate(
                f"window.remoPixels({px}, {py}, 1, 1).then((d) => [d[0], d[1], d[2]])",
                await_promise=True,
            )
            want = {"centre": "black", "arm": button, "white": "white"}[what]
            if kind_of(tuple(d)) != want:
                faults.append(
                    f"press {i + 1} at ({x}, {y}) {button}: the page shows {tuple(d)} at ({px}, {py}), "
                    f"where the mark is {want}"
                )
                break
    return faults


# The `sizes` scene's layout (tools/suite/stage/index.html, its `sizes`): a
# band along each edge, each corner, and cells inside, each in a colour of its
# own.
SIZE_BAND, SIZE_CELL = 4, 16
SIZE_COLOURS = {
    "top": (0xE0, 0x00, 0x00),
    "bottom": (0x00, 0xB0, 0x00),
    "left": (0x00, 0x00, 0xE0),
    "right": (0xE0, 0xE0, 0x00),
    "top-left": (0xE0, 0x00, 0xE0),
    "top-right": (0x00, 0xE0, 0xE0),
    "bottom-left": (0x00, 0x00, 0x00),
    "bottom-right": (0xFF, 0xFF, 0xFF),
    "light": (0xC0, 0xC0, 0xC0),
    "dark": (0x60, 0x60, 0x60),
}
# The sizes the check asks for, in the order it asks, from the session window's
# Desktop size list (static/store.mjs, FIXED_CHOICES and FIT_TO_WINDOW):
# smaller, larger than the browser window, the window's own, and back to where
# the page signs in.
SIZE_STEPS = [
    "1024 \u00d7 768",
    "1440 \u00d7 900",
    "1920 \u00d7 1080",
    "Fit to browser window",
    "1280 \u00d7 800",
]
# How long a server is given to take a size, and the guest's browser to be
# drawn again at it.
SIZE_WITHIN_S = 30
# How long a text is given to cross the clipboard, a long one included.
CLIPBOARD_WITHIN_S = 15
# Between two pastes, as a person pastes: no server is asked to take a copy
# every 15 ms.
CLIPBOARD_PAUSE_S = 1.5


def size_region(x, y, width, height):
    """Which of the `sizes` scene's colours it drew at (x, y) of a picture `width` x `height`."""
    left, right = x < SIZE_BAND, x >= width - SIZE_BAND
    top, bottom = y < SIZE_BAND, y >= height - SIZE_BAND
    if (top or bottom) and (left or right):
        return (
            ("top" if top else "bottom") + "-" + ("left" if left else "right")
        )
    if top or bottom:
        return "top" if top else "bottom"
    if left or right:
        return "left" if left else "right"
    return "light" if (x // SIZE_CELL + y // SIZE_CELL) % 2 == 0 else "dark"


def nearest(rgb):
    """The scene's colour `rgb` lies nearest, by the distance between them."""
    return min(
        SIZE_COLOURS,
        key=lambda name: sum(
            (a - b) ** 2 for a, b in zip(rgb, SIZE_COLOURS[name])
        ),
    )


def scene_pattern(width, height):
    """The `sizes` scene's picture as it draws it, three bytes a pixel: what the checks are held to."""
    return b"".join(
        bytes(SIZE_COLOURS[size_region(x, y, width, height)])
        for y in range(height)
        for x in range(width)
    )


def whole_css_pixels(size, ratio):
    """The screen pixels a window has whose browser sizes it in whole CSS pixels, where the
    desktop it fills is `size` of them at `ratio`: the desktop's CSS size rounded up. Edge on
    Windows Server 2025 at 150 % drew a desktop 1250 pixels tall, 833 1/3 CSS pixels, in a window
    of 834 (2026-11-19, SC-26).

    >>> whole_css_pixels(1250, 1.5), whole_css_pixels(1980, 1.5), whole_css_pixels(1200, 1.5)
    (1251, 1980, 1200)
    >>> whole_css_pixels(800, 1), whole_css_pixels(1000, 1.25), whole_css_pixels(1004, 1.25)
    (800, 1000, 1005)
    """
    return round(math.ceil(size / ratio - 1e-9) * ratio)


def scene_cut(width, height, drawn=None):
    """The `sizes` scene's picture where a desktop `width` x `height` shows it, three bytes a
    pixel: drawn for that size, or for `drawn`, the size of a window that reaches past the
    desktop on the right or the bottom, and cut to the desktop."""
    dw, dh = drawn or (width, height)
    whole = scene_pattern(dw, dh)
    return b"".join(
        whole[y * dw * 3 : (y * dw + width) * 3] for y in range(height)
    )


def pattern_faults(rgb, width, height, where, left_out=(), drawn=None):
    """What is wrong with `rgb`, three bytes a pixel of a picture `width` x `height`, as the
    `sizes` scene's picture, outside the rectangles `left_out` (x0, y0, x1, y1): at most one
    fault, saying how many pixels are another colour, where, and of which of the scene's colours
    they are. With `drawn`, the scene was drawn for a window of that size, past the desktop on
    the right or the bottom (`whole_css_pixels`), and is held to that, cut to the desktop.

    >>> pattern_faults(scene_pattern(40, 36), 40, 36, 'canvas')
    []
    >>> cut = scene_cut(40, 36, (40, 37))
    >>> pattern_faults(cut, 40, 36, 'canvas', drawn=(40, 37))
    []
    >>> pattern_faults(cut, 40, 36, 'canvas')[0].split(':')[1].split(' between')[0]
    ' 40 of 1440 pixels are not what the scene drew there,'
    """
    if len(rgb) != width * height * 3:
        return [
            f"{where}: {len(rgb)} bytes are no picture of {width} x {height}"
        ]
    dw, dh = drawn or (width, height)
    # A row is one of four: the top band's, the bottom band's, or one of the
    # cells' two.
    rows = {}
    seen = {}
    wrong, counts = 0, {}
    first = last = None
    for y in range(height):
        kind = (
            "t"
            if y < SIZE_BAND
            else "b"
            if y >= dh - SIZE_BAND
            else (y // SIZE_CELL) % 2
        )
        want = rows.get(kind)
        if want is None:
            want = rows[kind] = [
                size_region(x, y, dw, dh) for x in range(width)
            ]
        row = rgb[y * width * 3 : (y + 1) * width * 3]
        skip = [(a, b) for a, c, b, d in left_out if c <= y < d]
        for x in range(width):
            if skip and any(a <= x < b for a, b in skip):
                continue
            pixel = row[x * 3 : x * 3 + 3]
            got = seen.get(pixel)
            if got is None:
                got = seen[pixel] = nearest(tuple(pixel))
            if got != want[x]:
                wrong += 1
                counts[want[x]] = counts.get(want[x], 0) + 1
                first = (
                    (min(first[0], x), min(first[1], y)) if first else (x, y)
                )
                last = (max(last[0], x), max(last[1], y)) if last else (x, y)
    if not wrong:
        return []
    kinds = ", ".join(
        f"{n} of {name}"
        for name, n in sorted(counts.items(), key=lambda kv: -kv[1])
    )
    return [
        f"{where}: {wrong} of {width * height} pixels are not what the scene drew there, between "
        f"{first} and {last}: {kinds}"
    ]


def overlay_rect(spec, width, height, ratio=1):
    """A guest's own overlay, `RIGHT,BOTTOM,WIDTH,HEIGHT` from the desktop's bottom-right corner
    in the guest's own CSS pixels, as a rectangle (x0, y0, x1, y1) of a desktop `width` x `height`
    of screen pixels at the guest's `ratio`: a guest draws its overlay at its own scale (Windows
    10's "Activate Windows" was half as large again at 150 %, 2026-11-19), rounded outwards.

    >>> overlay_rect('24,56,320,88', 1280, 800)
    (936, 656, 1256, 744)
    >>> overlay_rect('24,56,320,88', 1920, 1200, 1.5)
    (1404, 984, 1884, 1116)
    """
    right, bottom, w, h = (float(n) * ratio for n in spec.split(","))
    return (
        math.floor(width - right - w),
        math.floor(height - bottom - h),
        math.ceil(width - right),
        math.ceil(height - bottom),
    )


def device_offset(css, scale):
    """Where a canvas at `css` pixels lies in the browser's device pixels, or None where that is a
    fraction of one, and every pixel of it is drawn over two."""
    device = css * scale
    return round(device) if abs(device - round(device)) < 0.01 else None


def asked_size(choice, scale):
    """The desktop a choice of the Desktop size list asks for, in the screen's pixels: its
    numbers at the page's ratio (Use full resolution, on by default), each side then rounded down
    to an even number as the page's own policy has it (`displaySize` in static/store.mjs), or None
    for one that names no size.

    >>> asked_size('1440 \u00d7 900', 1), asked_size('1440 \u00d7 900', 1.25), asked_size('1280 \u00d7 800', 1.5)
    ((1440, 900), (1800, 1124), (1920, 1200))
    >>> asked_size('Fit to browser window', 2) is None
    True
    """
    numbers = choice.replace("\u00d7", "x").split("x")
    if len(numbers) != 2 or not all(n.strip().isdigit() for n in numbers):
        return None
    return tuple(
        n - n % 2 for n in (int(round(int(m) * scale)) for m in numbers)
    )


def png_pixels(data):
    """(width, height, three bytes a pixel) of a PNG of 8 bits a sample, RGB or RGBA, not
    interlaced: what Chrome's screenshots are (PNG, ISO/IEC 15948, 9: filters 0 to 4).

    >>> import zlib, struct
    >>> def chunk(kind, body):
    ...     return struct.pack('>I', len(body)) + kind + body + struct.pack('>I', zlib.crc32(kind + body))
    >>> rows = [bytes([10, 20, 30, 255, 40, 50, 60, 255]), bytes([70, 80, 90, 255, 100, 110, 120, 255])]
    >>> # Row 0 filtered by Sub (1): each byte less the one four before it; row 1 by Up (2).
    >>> sub = bytes([1]) + bytes(rows[0][:4]) + bytes((rows[0][i] - rows[0][i - 4]) % 256 for i in range(4, 8))
    >>> up = bytes([2]) + bytes((rows[1][i] - rows[0][i]) % 256 for i in range(8))
    >>> png = (b'\\x89PNG\\r\\n\\x1a\\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', 2, 2, 8, 6, 0, 0, 0))
    ...        + chunk(b'IDAT', zlib.compress(sub + up)) + chunk(b'IEND', b''))
    >>> png_pixels(png)
    (2, 2, b'\\n\\x14\\x1e(2<FPZdnx')
    >>> # Average (3) and Paeth (4), against the same rows.
    >>> def paeth(a, b, c):
    ...     p = a + b - c
    ...     pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    ...     return a if pa <= pb and pa <= pc else b if pb <= pc else c
    >>> avg = bytes([3]) + bytes((rows[0][i] - ((rows[0][i - 4] if i >= 4 else 0) // 2)) % 256 for i in range(8))
    >>> pth = bytes([4]) + bytes((rows[1][i] - paeth(rows[1][i - 4] if i >= 4 else 0, rows[0][i], rows[0][i - 4] if i >= 4 else 0)) % 256 for i in range(8))
    >>> png2 = png.replace(chunk(b'IDAT', zlib.compress(sub + up)), chunk(b'IDAT', zlib.compress(avg + pth)))
    >>> png_pixels(png2) == png_pixels(png)
    True
    """
    import struct
    import zlib

    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not a PNG")
    at, idat, header = 8, b"", None
    while at < len(data):
        (length,), kind = (
            struct.unpack(">I", data[at : at + 4]),
            data[at + 4 : at + 8],
        )
        body = data[at + 8 : at + 8 + length]
        if kind == b"IHDR":
            header = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            idat += body
        at += 12 + length
    width, height, depth, colour, _, _, interlace = header
    if depth != 8 or colour not in (2, 6) or interlace:
        raise ValueError("a PNG of another kind than a screenshot")
    step = 3 if colour == 2 else 4
    raw = zlib.decompress(idat)
    stride = width * step
    out = bytearray(height * width * 3)
    prev = bytearray(stride)
    for y in range(height):
        kind, line = (
            raw[y * (stride + 1)],
            bytearray(raw[y * (stride + 1) + 1 : (y + 1) * (stride + 1)]),
        )
        for i in range(stride):
            a = line[i - step] if i >= step else 0
            b = prev[i]
            c = prev[i - step] if i >= step else 0
            if kind == 1:
                line[i] = (line[i] + a) & 0xFF
            elif kind == 2:
                line[i] = (line[i] + b) & 0xFF
            elif kind == 3:
                line[i] = (line[i] + (a + b) // 2) & 0xFF
            elif kind == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (
                    line[i]
                    + (a if pa <= pb and pa <= pc else b if pb <= pc else c)
                ) & 0xFF
        rgb = out[y * width * 3 : (y + 1) * width * 3]
        rgb[0::3], rgb[1::3], rgb[2::3] = (
            line[0::step],
            line[1::step],
            line[2::step],
        )
        out[y * width * 3 : (y + 1) * width * 3] = rgb
        prev = line
    return width, height, bytes(out)


# A sign-in script's keys, as the page's keyboard events name them.
STATISTICS_JS = "typeof window.remoStatistics === 'function' ? window.remoStatistics() : []"
SIGN_IN_KEYS = {
    "enter": "Enter",
    "tab": "Tab",
    "escape": "Escape",
    "space": "Space",
    "up": "ArrowUp",
    "down": "ArrowDown",
}


def sign_in_steps(script):
    """A sign-in script's steps, each (kind, value)."""
    steps = []
    for word in script.split():
        kind, _, value = word.partition(":")
        if kind == "wait" and value.isdigit():
            steps.append(("wait", int(value) / 1000))
        elif kind == "key" and value in SIGN_IN_KEYS:
            steps.append(("key", SIGN_IN_KEYS[value]))
        elif kind == "type-env" and value.replace("_", "").isalnum():
            steps.append(("type-env", value))
        elif word == "redirect":
            steps.append(("redirect", None))
        else:
            raise ValueError(
                f"{word}: a step is wait:MS, key:NAME, type-env:NAME or redirect"
            )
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
        if group.get("title") == "Network":
            for row in group.get("rows", []):
                if (
                    row.get("key") == "Redirects"
                    and str(row.get("value")).isdigit()
                ):
                    return int(row["value"])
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


def tone_share(samples, rate, hz):
    """How much of `samples`' power is at `hz`, 0 to 1: the median of share_at over windows of a
    tenth of a second, which hold whole cycles of the stage's 440 and 880 Hz at any rate. A block
    dropped to catch up breaks the tone's phase where it falls, and over the whole that spreads
    its power off the one frequency share_at reads, a bin 0.1 Hz wide over ten seconds; a window
    holds the break where it falls and leaves every other as it was. Windows of silence are not
    counted, and samples shorter than a window are read whole.

    >>> rate = 8000
    >>> tone = [math.sin(2 * math.pi * 440 * i / rate) for i in range(2 * rate)]
    >>> round(tone_share(tone, rate, 440), 2), round(tone_share(tone, rate, 880), 2)
    (1.0, 0.0)
    >>> broken = tone[:5000] + tone[5013:10000] + tone[10007:]
    >>> share_at(broken, rate, 440) < 0.8, round(tone_share(broken, rate, 440), 2)
    (True, 1.0)
    """
    step = max(1, round(rate / 10))
    if len(samples) < step:
        return share_at(samples, rate, hz)
    shares = [
        share_at(samples[i : i + step], rate, hz)
        for i in range(0, len(samples) - step + 1, step)
        if any(samples[i : i + step])
    ]
    return statistics.median(shares) if shares else 0.0


def loud_span(samples, floor=0.01):
    """(first, one past the last) of the samples louder than `floor`, or
    None where none is."""
    loud = [i for i, x in enumerate(samples) if abs(x) > floor]
    return (loud[0], loud[-1] + 1) if loud else None


def gaps(blocks):
    """The gaps in what was played, in milliseconds: `blocks` is (when it is
    to start in seconds, its frames, its rate, and the speed it plays at,
    1 where not given) in the order they were handed over, and a gap is a
    block that starts more than a millisecond after the one before it ends.
    A block played 2 % slower lasts 2 % longer (Keep sound whole's fill).

    >>> gaps([(0.0, 8192, 44100), (0.1858, 8192, 44100), (0.5, 8192, 44100)])
    [128.4]
    >>> gaps([(0.0, 8192, 44100, 1 / 1.02), (0.1895, 8192, 44100)])
    []
    """
    out = []
    for block, after in zip(blocks, blocks[1:]):
        when, frames, rate = block[:3]
        speed = block[3] if len(block) > 3 and block[3] else 1
        gap = (after[0] - (when + frames / rate / speed)) * 1000
        if gap > 1:
            out.append(round(gap, 1))
    return out


def stalled_tone_faults(sounded, seconds, during):
    """What is wrong with a tone of `seconds` played through stalls the page
    keeps its sound whole through (docs/design/2026-12-03-sound-whole-on-a-
    shaky-connection.md): `sounded` the seconds of it the page played, end to
    end, and `during` the gaps between them in ms. Every block played, none
    thrown away, and a gap at the first stall alone, which comes before the
    page has seen how late its sound can come.

    >>> stalled_tone_faults(9.98, 10, [380.0])
    []
    >>> stalled_tone_faults(9.2, 10, [380.0, 260.5, 270.0])
    ['0.8 s of the tone was not played', '3 gaps in what was played, where the first stall alone may leave one, the longest 380 ms']
    """
    faults = []
    if sounded < seconds - 0.1:
        faults.append(
            f"{round(seconds - sounded, 1)} s of the tone was not played"
        )
    if len(during) > 1:
        faults.append(
            f"{len(during)} gaps in what was played, where the first stall alone may leave one, "
            f"the longest {round(max(during))} ms"
        )
    return faults


def hole_tone_faults(sounded, seconds, hole_ms, during, dropped, changed):
    """What is wrong with a tone of `seconds` whose guest stopped its own
    sound for `hole_ms` three seconds in and then went on, the server having
    nothing of it to send meanwhile (docs/design/2026-12-03-sound-whole-on-a-
    shaky-connection.md, 6): `sounded` the seconds of it the page played,
    end to end with no gap between, `during` the gaps between the blocks
    played in ms, `dropped` the blocks that came and were not played, and
    `changed` those played at another speed. The hole is one gap of about
    its length, and nothing else is lost or played otherwise: the page's
    rule as it stood took the blocks after a hole for late ones and shed six
    in seven.

    >>> hole_tone_faults(10.02, 10, 1500, [1520.0], 0, 0)
    []
    >>> hole_tone_faults(6.8, 10, 1500, [1530.2, 85.0, 90.1], 160, 0)
    ['3.2 s of the tone was not played', '3 gaps in what was played, where the hole alone may leave one, the longest 1530 ms', '160 blocks came and were not played']
    >>> hole_tone_faults(10.0, 10, 1500, [1100.0], 0, 12)
    ['the gap was 1100 ms for a hole of 1500 ms', '12 blocks played at another speed']
    >>> hole_tone_faults(10.0, 10, 1500, [], 0, 0)[0]
    'no gap where the guest stopped its sound for 1500 ms: the server sent something for it, so there was no hole'
    """
    faults = []
    if sounded < seconds - 0.1:
        faults.append(
            f"{round(seconds - sounded, 1)} s of the tone was not played"
        )
    if not during:
        faults.append(
            f"no gap where the guest stopped its sound for {hole_ms:g} ms: "
            "the server sent something for it, so there was no hole"
        )
    elif len(during) > 1:
        faults.append(
            f"{len(during)} gaps in what was played, where the hole alone may leave one, "
            f"the longest {round(max(during))} ms"
        )
    elif abs(during[0] - hole_ms) > 250:
        faults.append(
            f"the gap was {round(during[0])} ms for a hole of {hole_ms:g} ms"
        )
    if dropped:
        faults.append(f"{dropped} blocks came and were not played")
    if changed:
        faults.append(f"{changed} blocks played at another speed")
    return faults


def sound_faults(
    left,
    right,
    rate,
    blocks,
    seconds,
    left_hz,
    right_hz,
    stalls=0,
    gaps_allowed=False,
    hole_ms=0,
    came=0,
):
    """What is wrong with what the page played, as samples a side and the
    blocks they came in: `seconds` of `left_hz` on the left and `right_hz` on
    the right, each side its own tone, with no gap; through `stalls`, held
    to stalled_tone_faults' rule instead of no gap. With `gaps_allowed` (a
    downlink a burst of pictures fills ahead of the sound), the gaps and
    what was not played are what the check measures, not faults: how the
    sound goes into and out of each gap is held instead (output_gaps). With
    `hole_ms`, the guest stopped its sound for that long, held to
    hole_tone_faults' rule, `came` the blocks that reached the page's
    player, played or not."""
    span = loud_span([max(abs(a), abs(b)) for a, b in zip(left, right)])
    if not span:
        return [f"nothing sounded: the page played {len(blocks)} blocks"]
    faults = []
    sounded = (span[1] - span[0]) / rate
    if hole_ms:
        changed = sum(1 for b in blocks if len(b) > 3 and b[3] and b[3] != 1)
        faults += hole_tone_faults(
            sounded,
            seconds,
            hole_ms,
            gaps(blocks),
            max(0, came - len(blocks)),
            changed,
        )
    elif stalls:
        faults += stalled_tone_faults(sounded, seconds, gaps(blocks))
    elif not gaps_allowed and abs(sounded - seconds) > 0.3:
        faults.append(
            f"a tone of {seconds} s sounded for {round(sounded, 1)} s"
        )
    for name, samples, mine, other, whose in (
        ("left", left, left_hz, right_hz, "right"),
        ("right", right, right_hz, left_hz, "left"),
    ):
        heard = samples[span[0] : span[1]]
        own, cross = (
            tone_share(heard, rate, mine),
            tone_share(heard, rate, other),
        )
        if own < 0.9 or cross > 0.05:
            faults.append(
                f"the {name} side: {round(own * 100)} % of what sounded is at {mine} Hz, "
                f"and {round(cross * 100)} % at {other} Hz, the {whose} side's"
            )
    # The gaps while it sounded: a block that starts within the tone.
    during = gaps(blocks)
    if (
        during
        and not faults
        and not stalls
        and not gaps_allowed
        and not hole_ms
    ):
        faults.append(
            "{} gap{} in what was played, the longest {} ms".format(
                len(during), "" if len(during) == 1 else "s", max(during)
            )
        )
    return faults


# Put in the page before it loads: each block the page hands the browser to
# be played is kept, with the moment it is to sound, as the page gave them.
SOUND_TAP_JS = """
(() => {
  const heard = window.__remoSound = { blocks: [], rate: 0, came: [] };
  // The moment each decoded block reached the page's player, played or not (the page makes
  // an AudioBuffer of each), on the context's clock.
  const make = AudioContext.prototype.createBuffer;
  AudioContext.prototype.createBuffer = function (...args) {
    try { heard.came.push(this.currentTime); } catch (_) { /* the block is made all the same */ }
    return make.apply(this, args);
  };
  const start = AudioBufferSourceNode.prototype.start;
  AudioBufferSourceNode.prototype.start = function (when, ...rest) {
    try {
      const b = this.buffer;
      if (b) {
        heard.rate = b.sampleRate;
        heard.blocks.push({ when: when || this.context.currentTime, rate: b.sampleRate, came: this.context.currentTime,
                            speed: this.playbackRate.value,
                            left: b.getChannelData(0).slice(), right: b.getChannelData(b.numberOfChannels > 1 ? 1 : 0).slice() });
      }
    } catch (_) { /* a block that cannot be read is played all the same */ }
    return start.call(this, when, ...rest);
  };
})()
"""
# Keep sound whole on a shaky connection turned off for the session, from the
# session window's Sound, as a person turns it off: its switch, then the window
# closed.
FIXED_LEAD_JS = """
(() => {
  document.getElementById('settingsBtn').click();
  const box = document.getElementById('soundWhole');
  box.checked = false;
  box.dispatchEvent(new Event('change', { bubbles: true }));
  document.getElementById('settingsBtn').click();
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
  return { rate: heard.rate, blocks: heard.blocks.map((b) => [b.when, b.left.length, b.rate, b.speed]), left: side('left'), right: side('right'),
           timing: heard.blocks.map((b) => [b.came, b.when, b.left.length / b.rate, b.speed]), came: heard.came };
})()
"""

# What the browser plays, as it renders it
# (docs/design/2026-12-11-a-paste-that-cuts-the-sound.md): whatever the page
# connects to an AudioContext's destination goes through a ScriptProcessorNode
# put in front of the destination, which passes it on as it came and keeps the
# loudest sample of every OUTPUT_WINDOW frames, both sides. So a fade, a cut,
# and a fade the page cancelled are measured as the browser made them, where
# SOUND_TAP_JS keeps what the page handed it. A buffer is 16384 frames, 341 ms
# at 48 kHz: the node runs on the page's main thread, which can be busy that
# long before a buffer is lost, and a lost one shows as a jump in the buffers'
# times.
OUTPUT_WINDOW = 32
OUTPUT_TAP_JS = (
    """
(() => {
  const taps = window.__remoOutput = [];
  const connect = AudioNode.prototype.connect;
  const tapOf = new WeakMap();
  const tapFor = (ctx) => {
    let node = tapOf.get(ctx);
    if (node) return node;
    const size = 16384, window = %d;
    node = ctx.createScriptProcessor(size, 2, 2);
    const kept = { rate: ctx.sampleRate, size, window, buffers: [] };
    taps.push(kept);
    node.onaudioprocess = (e) => {
      const l = e.inputBuffer.getChannelData(0), r = e.inputBuffer.getChannelData(1);
      e.outputBuffer.getChannelData(0).set(l);
      e.outputBuffer.getChannelData(1).set(r);
      const loudest = [];
      for (let w = 0; w < size; w += window) {
        let most = 0;
        for (let i = w; i < w + window; i++) most = Math.max(most, Math.abs(l[i]), Math.abs(r[i]));
        loudest.push(Math.round(most * 1e4) / 1e4);
      }
      kept.buffers.push([e.playbackTime, loudest]);
      if (kept.buffers.length > 240) kept.buffers.shift();
    };
    connect.call(node, ctx.destination);
    tapOf.set(ctx, node);
    return node;
  };
  AudioNode.prototype.connect = function (to, ...rest) {
    if (to instanceof AudioDestinationNode) {
      try {
        connect.call(this, tapFor(this.context), ...rest);
        return to;
      } catch (_) { /* played as the page asked, unmeasured */ }
    }
    return connect.call(this, to, ...rest);
  };
  return true;
})()
"""
    % OUTPUT_WINDOW
)
OUTPUT_TAKE_JS = "(window.__remoOutput || []).map((k) => ({ rate: k.rate, size: k.size, window: k.window, buffers: k.buffers }))"


def output_envelope(buffers, size, window, rate):
    """The output tap's buffers as one envelope, the loudest sample of each `window` frames in the
    order the browser played them, with None for each window of a buffer lost between two kept
    (a jump in their times, `size` frames at `rate` each); and how many buffers were lost.

    >>> output_envelope([[0.0, [1, 2]], [0.5, [3, 4]], [1.5, [5, 6]]], 4, 2, 8)
    ([1, 2, 3, 4, None, None, 5, 6], 1)
    >>> output_envelope([], 4, 2, 8)
    ([], 0)
    """
    env, lost, last = [], 0, None
    step = size / rate
    for at, loudest in buffers:
        if last is not None and at - last > step * 1.5:
            missing = round((at - last) / step) - 1
            lost += missing
            env += [None] * (missing * (size // window))
        env += list(loudest)
        last = at
    return env, lost


def output_gaps(
    env, window_ms, floor=0.02, faded=0.35, dip=0.6, near_ms=12.0, least_ms=3.0
):
    """The silences inside what the browser played, and how the sound went into and came out of
    each, by `output_envelope`'s envelope (each value the loudest sample of `window_ms`, None where
    the tap lost it). The level is the median of the windows at half the loudest or more; a window
    under `floor` of it is silent, and a run of them `least_ms` long or more between the first and
    the last loud window is a gap. For each gap: where it begins and how long it is, in ms, and
    the level in the two windows before it (`before`) and the one after it (`after`), as shares of
    the level: a fade-out of 10 ms leaves the last windows a tenth of it or less, a cut leaves
    them whole; None where the tap lost a window beside it. A dip is a run of windows under `dip`
    of the level, `near_ms` or more from any gap and from either end, inside sound that goes on.
    One that fades down to silence and comes back by a fade-in (its lowest window at most 0.15 of
    the level, the two before it and the one after it at most `faded`) is the page's own fade
    around a block it dropped, out and back in (`crossfades`); any other is a fault: a fade-out the
    page cancelled too late, which comes back at once, or a cut followed by a silence too short to
    be a gap, which does not fade out. The faults are each gap whose `before` or `after` is over
    `faded`, and the dips.

    >>> loud, quiet = [0.5] * 40, [0.0] * 30
    >>> ramp = [0.5 * k / 15 for k in range(15, 0, -1)]
    >>> r = output_gaps(loud + ramp + quiet + [0.05, 0.2, 0.4] + loud, 0.5)
    >>> r['level'], [(g['ms'], g['before'], g['after']) for g in r['gaps']], r['dips'], r['faults']
    (0.5, [(15.0, 0.13, 0.1)], 0, [])
    >>> cut = output_gaps(loud + quiet + loud, 0.5)
    >>> [(g['before'], g['after']) for g in cut['gaps']]
    [(1.0, 1.0)]
    >>> cut['faults'][0]
    'a gap of 15 ms ends the sound hard (100 % of its level just before it)'
    >>> cut['faults'][1]
    'a gap of 15 ms starts the sound hard (100 % of its level just after it)'
    >>> dipped = output_gaps(loud + loud + [0.1] * 4 + loud + loud, 0.5)
    >>> dipped['dips'], dipped['crossfades'], dipped['faults']
    (1, 0, ['the sound dips under 60 % of its level 1 time while it plays on'])
    >>> back_in = [0.5 * k / 7 for k in range(1, 8)]
    >>> around_a_drop = output_gaps(loud + loud + ramp + back_in + loud + loud, 0.5)
    >>> around_a_drop['dips'], around_a_drop['crossfades'], around_a_drop['faults']
    (0, 1, [])
    >>> too_late = output_gaps(loud + loud + ramp + loud + loud, 0.5)
    >>> too_late['dips'], too_late['crossfades']
    (1, 0)
    >>> cut_short = output_gaps(loud + loud + [0.0, 0.0] + back_in + loud + loud, 0.5)
    >>> cut_short['dips'], cut_short['crossfades']
    (1, 0)
    >>> output_gaps([None] * 10, 0.5)['faults'], output_gaps([], 0.5)['faults']
    (["nothing reached the browser's output"], ["nothing reached the browser's output"])
    """
    known = [v for v in env if v is not None]
    top = max(known, default=0)
    if top <= 0:
        return {
            "level": 0,
            "gaps": [],
            "dips": 0,
            "crossfades": 0,
            "faults": ["nothing reached the browser's output"],
        }
    level = statistics.median(v for v in known if v >= top / 2)
    loud = [i for i, v in enumerate(env) if v is not None and v >= level / 2]
    first, last = loud[0], loud[-1]
    silent = [v is not None and v < floor * level for v in env]
    runs, i = [], first
    while i <= last:
        if silent[i]:
            j = i
            while j <= last and silent[j]:
                j += 1
            if (j - i) * window_ms >= least_ms:
                runs.append((i, j))
            i = j
        else:
            i += 1

    def share(values):
        return (
            None
            if not values or any(v is None for v in values)
            else round(max(values) / level, 2)
        )

    gaps = [
        {
            "at_ms": round(s * window_ms, 1),
            "ms": round((e - s) * window_ms, 1),
            "before": share(env[max(first, s - 2) : s]),
            "after": share(env[e : e + 1]),
        }
        for s, e in runs
    ]
    near = round(near_ms / window_ms)

    def away(k):
        return first + near <= k <= last - near and all(
            k < s - near or k >= e + near for s, e in runs
        )

    dips, crossfades, k = 0, 0, first
    while k <= last:
        # A silence too short to be a gap is part of a dip, so that a cut
        # before it is seen.
        if away(k) and env[k] is not None and env[k] < dip * level:
            j = k
            while j <= last and env[j] is not None and env[j] < dip * level:
                j += 1
            low = min(range(k, j), key=lambda m: env[m])
            out = env[max(0, low - 2) : low]
            back = env[low + 1] if low + 1 < len(env) else None
            if (
                env[low] <= 0.15 * level
                and out
                and all(v is not None and v <= faded * level for v in out)
                and back is not None
                and back <= faded * level
            ):
                crossfades += 1
            else:
                dips += 1
            k = j
        else:
            k += 1
    faults = []
    for g in gaps:
        if g["before"] is not None and g["before"] > faded:
            faults.append(
                f"a gap of {round(g['ms'])} ms ends the sound hard ({round(g['before'] * 100)} % of its level just before it)"
            )
        if g["after"] is not None and g["after"] > faded:
            faults.append(
                f"a gap of {round(g['ms'])} ms starts the sound hard ({round(g['after'] * 100)} % of its level just after it)"
            )
    if dips:
        faults.append(
            f"the sound dips under {round(dip * 100)} % of its level {dips} time{'' if dips == 1 else 's'} while it plays on"
        )
    return {
        "level": round(level, 4),
        "gaps": gaps,
        "dips": dips,
        "crossfades": crossfades,
        "faults": faults,
    }


def burst_picture(samples, burst, still, until=None):
    """How the page's picture followed the scene's scroll, by the clock strip the page showed
    (`samples`: (when, count) as each new count first showed on its canvas) and what the scene
    said: `burst` and `still`, each (when the harness heard it, the count then), all in ms on one
    clock (Date.now()'s). `first_ms` is from the scroll's start to its first frame shown,
    `longest_ms` the longest the picture stood between two of its frames from then until the last
    one showed, or until `until` (the last sample where not given) where it never did;
    `caught_up_ms` is from the scroll's end to its last frame shown, None where that never showed:
    a picture that froze. `shown` is how many of its `frames` the page showed.

    >>> burst_picture([(900, 0), (1110, 3), (1180, 9), (1650, 30), (1700, 50)], (1000, 0), (1830, 50))
    {'first_ms': 110, 'longest_ms': 470, 'caught_up_ms': -130, 'shown': 4, 'frames': 50}
    >>> burst_picture([(900, 0), (1110, 3), (1180, 9)], (1000, 0), (1830, 50), until=4000)
    {'first_ms': 110, 'longest_ms': 2820, 'caught_up_ms': None, 'shown': 2, 'frames': 50}
    >>> burst_picture([(900, 0)], (1000, 0), (1830, 50))['first_ms'] is None
    True
    """
    (began_at, began), (ended_at, ended) = burst, still
    frames = (ended - began) % 65536
    moving = [
        (when, (count - began) % 65536)
        for when, count in samples
        if when >= began_at and 0 < (count - began) % 65536 <= frames
    ]
    done = next((when for when, k in moving if k == frames), None)
    times = [when for when, _ in moving if done is None or when <= done]
    if done is None and times:
        times.append(until if until is not None else samples[-1][0])
    longest = max(
        (round(b - a) for a, b in zip(times, times[1:])), default=None
    )
    return {
        "first_ms": round(moving[0][0] - began_at) if moving else None,
        "longest_ms": longest,
        "caught_up_ms": None if done is None else round(done - ended_at),
        "shown": len({k for _, k in moving}),
        "frames": frames,
    }


# The picture is held to have come to the scroll's last frame within this long
# of its end, past which it froze
# (docs/design/2026-12-11-a-paste-that-cuts-the-sound.md: no picture may
# freeze).
BURST_CAUGHT_UP_S = 10


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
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
            self.said.append(
                self.heard.get(timeout=timeout)
                if timeout
                else self.heard.get_nowait()
            )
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


def mouse(page, kind, x, y, button="none", buttons=0, clicks=0):
    rect = page.canvas_rect()
    size = page.canvas_size()
    page.call(
        "Input.dispatchMouseEvent",
        {
            "type": kind,
            "x": rect["x"] + (x + 0.5) * rect["w"] / size["w"],
            "y": rect["y"] + (y + 0.5) * rect["h"] / size["h"],
            "button": button,
            "buttons": buttons,
            "clickCount": clicks,
        },
    )


class Live:
    """A live check's set-up and its end: the stage served, a proxy of its
    own, headless Chrome signed in through it, and the guest's browser on a
    scene that has said it is ready."""

    def __init__(self, args, out, report):
        self.args, self.out, self.report = args, out, report
        self.scratch = tempfile.mkdtemp(prefix="remo-suite-")
        self.stage = self.proxy = self.cdp = self.page = self.relay = (
            self.uplink
        ) = None

    def start_relay(self, to, options, stalls=False):
        """A relay (tools/netem_relay.py) to `to`, started and listening: (the process, its port)."""
        relay_port = free_port()
        relay = subprocess.Popen(
            [
                sys.executable,
                os.path.join(ROOT, "tools", "netem_relay.py"),
                "--listen",
                f"127.0.0.1:{relay_port}",
                "--to",
                to,
            ]
            + options
            + (["--control"] if stalls else []),
            stdin=subprocess.PIPE if stalls else None,
            stdout=subprocess.PIPE if stalls else subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            text=True,
            bufsize=1,
        )
        deadline = time.monotonic() + 5
        while True:
            try:
                socket.create_connection(
                    ("127.0.0.1", relay_port), timeout=0.2
                ).close()
                return relay, relay_port
            except OSError:
                if time.monotonic() > deadline:
                    relay.terminate()
                    raise RuntimeError("the relay did not start") from None
                time.sleep(0.05)

    def open(
        self,
        scene,
        audio=False,
        before_load=None,
        seconds=None,
        clipboard=None,
        delay_ms=0,
        stalls=False,
        clipboard_limit=None,
        up_kbit=0,
        chrome_args=(),
        saved=None,
        grant=(),
        clipboard_auto=False,
        down_kbit=0,
        query=None,
        front_stalls=False,
        front_delay_ms=0,
    ):
        """Sign in and start `scene`, for `seconds` where it runs for a time of its own; the
        scene's `ready` event. `clipboard_limit` is the connection's Largest text in MiB, as the
        card's control holds it, or None for the page's own. `saved` is what the connection has
        stored beyond its target before the page signs in, as an earlier session left it (its
        Share camera, say): the page's own store writes it, and the page reads it at a load of its
        own. `grant` names permissions the browser gives the page with no question, as a person's
        Allow would have (the DevTools protocol's names: videoCapture, audioCapture). With
        `clipboard_auto` the connection's Sync automatically is on, so a copy made in this browser
        is offered with no key (the clipboard's permission is granted with `clipboard`). With
        `delay_ms` or `stalls`, the page reaches the server through
        the relay (tools/netem_relay.py): a delay each way, and stalls on command (`stall`). With
        `up_kbit`, what the page sends is held to that rate by a relay between the browser and the
        proxy, as a slow uplink holds it, and with `down_kbit` what the page is sent, by the same
        relay, as a slow downlink holds it; with `front_stalls` that relay is there whatever the caps
        and takes `stall_down`, and with `front_delay_ms` it holds each way back so long. `query` is the scene's own options, put on its address.
        `chrome_args` are the check's own flags for the harness's Chrome: its fake camera or
        microphone. With `scene` None no stage is served and the guest's browser is not started, for
        a check whose guest's side is a program: the page signed in, and None."""
        args, out = self.args, self.out
        host, port = (
            os.environ["RDP_HOST"],
            int(os.environ.get("RDP_PORT") or 3389),
        )
        if scene is not None:
            self.stage = Stage(args.stage_listen)
        if delay_ms or stalls:
            # A path's delay between the proxy and the server
            # (tools/netem_relay.py, a delay line each way), which the page
            # then reaches the server through.
            self.relay, relay_port = self.start_relay(
                f"{host}:{port}", ["--delay-ms", str(delay_ms)], stalls
            )
            host, port = "127.0.0.1", relay_port
        proxy_port = free_port()
        proxy_log = open(os.path.join(out, "proxy.log"), "w")  # noqa: SIM115
        # The proxy checked, and the page it serves: this checkout's release
        # build, or another's (`--proxy`), such as the build before a change,
        # which a check has to fail on.
        binary = getattr(self.args, "proxy", None) or os.path.join(
            ROOT, "target", "release", "remo-proxy"
        )
        self.proxy_argv = [
            binary,
            "--listen",
            f"127.0.0.1:{proxy_port}",
            "--allow-cidr",
            f"{host}/32:{port}",
            "--server-pin",
            os.environ["RDP_SERVER_PIN"],
        ]
        self.proxy_log = proxy_log
        self.proxy = subprocess.Popen(
            self.proxy_argv, stdout=proxy_log, stderr=proxy_log
        )
        # Where the browser finds the page: the proxy, or with `up_kbit` or
        # `down_kbit` a relay in front of it that caps what the browser sends
        # or is sent. In front, never behind: the proxy's echo is what the page
        # reads a pasted text's arrival off
        # (docs/design/2026-11-24-a-text-that-arrives-late.md), and behind the
        # proxy the echo would answer before the text had crossed; and a
        # downlink a burst of pictures fills holds the echo behind them as it
        # holds the sound, as the maintainer's did
        # (docs/design/2026-12-11-a-paste-that-cuts-the-sound.md).
        page_port = proxy_port
        if up_kbit or down_kbit or front_stalls or front_delay_ms:
            caps = (["--up-kbit", str(up_kbit)] if up_kbit else []) + (
                ["--down-kbit", str(down_kbit)] if down_kbit else []
            )
            if front_delay_ms:
                caps += ["--delay-ms", str(front_delay_ms)]
            self.uplink, page_port = self.start_relay(
                f"127.0.0.1:{proxy_port}", caps, front_stalls
            )
        width, height = args.width, args.height
        argv = [
            "google-chrome",
            "--no-sandbox",
            "--no-first-run",
            "--remote-debugging-pipe",
            "--user-data-dir=" + os.path.join(self.scratch, "chrome-profile"),
            f"--window-size={width + 40},{height + 120}",
            "--disable-background-timer-throttling",
            "--disable-renderer-backgrounding",
            "--autoplay-policy=no-user-gesture-required",
            br.MUTE_AUDIO,
            *chrome_args,
            "--headless=new",
            "about:blank",
        ]
        self.cdp = br.Cdp(argv, open(os.path.join(out, "chrome.log"), "w"))  # noqa: SIM115
        page = self.page = br.Page(self.cdp, os.path.join(out, "console.log"))
        if getattr(args, "scale", 1) != 1:
            page.call(
                "Emulation.setDeviceMetricsOverride",
                br.device_metrics(args.scale),
            )
        if clipboard:
            # The harness reads and writes this browser's clipboard as Allow
            # would let it, in a page that counts as focused, as a headless one
            # does not (browser_repro's own way).
            self.cdp.call(
                "Browser.grantPermissions",
                {
                    "permissions": [
                        "clipboardReadWrite",
                        "clipboardSanitizedWrite",
                    ],
                    "origin": f"http://localhost:{page_port}",
                },
            )
            page.call("Emulation.setFocusEmulationEnabled", {"enabled": True})
        if grant:
            self.cdp.call(
                "Browser.grantPermissions",
                {
                    "permissions": list(grant),
                    "origin": f"http://localhost:{page_port}",
                },
            )
        if before_load:
            page.call(
                "Page.addScriptToEvaluateOnNewDocument",
                {"source": before_load},
            )
        deadline = time.monotonic() + 10
        while True:
            try:
                page.navigate(f"http://localhost:{page_port}/?log=debug")
                break
            except (RuntimeError, TimeoutError):
                if time.monotonic() > deadline:
                    raise
                time.sleep(0.2)
        if saved is not None:
            entry = {
                "id": 1,
                "name": "saved",
                "host": host,
                "port": port,
                "user": os.environ["RDP_USER"],
                **saved,
            }
            page.evaluate(
                SAVE_ENTRY_JS % json.dumps(entry), await_promise=True
            )
            page.navigate(f"http://localhost:{page_port}/?log=debug")
        ns = argparse.Namespace(
            user=os.environ["RDP_USER"],
            host=host,
            port=port,
            domain="",
            display=None,
            width=width,
            height=height,
            expect_refusal=False,
            clipboard=clipboard,
            clipboard_controls=None,
            clipboard_auto=clipboard_auto,
            audio=audio,
            clipboard_limit=clipboard_limit,
        )
        self.asked = ns, f"http://localhost:{page_port}/?log=debug"
        if not br.connect(page, ns, os.environ["RDP_PASSWORD"]):
            raise RuntimeError(f"the page did not sign in: {page.status()}")
        self.type_sign_in(args.sign_in)
        if scene is None:
            note("signed in")
            return None
        note("signed in; starting the scene")
        url = (
            record.stage_url(args.stage_listen, scene)
            + (f"&seconds={seconds}" if seconds else "")
            + "".join(
                f"&{key}={value}" for key, value in (query or {}).items()
            )
        )
        subprocess.run(
            args.start.replace("{url}", shlex.quote(url)),
            shell=True,
            check=True,
        )
        if not self.stage.wait_for(
            lambda said: any(e.get("what") == "ready" for e in said), 90
        ):
            raise RuntimeError("the guest did not open the stage")
        ready = next(e for e in self.stage.said if e.get("what") == "ready")
        size = page.canvas_size()
        self.report["guest"] = {
            k: ready.get(k) for k in ("width", "height", "ratio", "focus")
        }
        self.report["canvas"] = size
        # The scene's page has drawn; let its first picture reach the canvas.
        time.sleep(1.5)
        return ready

    def sign_in_again(self):
        """Disconnected as Disconnect does, the page loaded anew in the same browser and signed in
        once more, as `open` signed it in."""
        page = self.page
        asked, url = self.asked
        page.evaluate("window.toggleConnect()")
        if not wait_until(lambda: "Disconnected" in page.status(), 10):
            raise RuntimeError(
                f"the page is not disconnected: {page.status()}"
            )
        page.navigate(url)
        if not br.connect(page, asked, os.environ["RDP_PASSWORD"]):
            raise RuntimeError(
                f"the page did not sign in again: {page.status()}"
            )
        self.type_sign_in(self.args.sign_in)

    def type_sign_in(self, script):
        """A server's own sign-in window, where it shows one: `script` typed through the page,
        which follows a redirect itself and counts it."""
        page = self.page
        redirects = 0
        for kind, value in sign_in_steps(script or ""):
            if kind == "redirect":
                redirects += 1
                deadline = time.monotonic() + 60
                while redirects_of(page.evaluate(STATISTICS_JS)) < redirects:
                    if time.monotonic() > deadline:
                        raise RuntimeError(
                            f"redirect {redirects} of the sign-in did not come: {page.status()}"
                        )
                    time.sleep(0.1)
            elif kind == "wait":
                time.sleep(value)
            elif kind == "key":
                br.press_key(page, value)
            elif kind == "type-env":
                try:
                    br.type_text(page, os.environ[value])
                except (KeyError, ValueError):
                    raise RuntimeError(
                        f"{value} is not set, or has a character the harness cannot type"
                    ) from None

    def cut(self, down_s, meanwhile=None, after_s=0.0):
        """The connection lost: the proxy killed, so the page's socket and the server's are cut as
        a network that drops them cuts them, and started again on its port `down_s` later.
        `meanwhile` is called `after_s` into the cut, while the connection is down."""
        self.proxy.kill()
        self.proxy.wait(5)
        if meanwhile is not None:
            time.sleep(after_s)
            meanwhile()
            down_s = max(0.0, down_s - after_s)
        time.sleep(down_s)
        self.proxy = subprocess.Popen(
            self.proxy_argv, stdout=self.proxy_log, stderr=self.proxy_log
        )

    def press(self, x, y, button="left", shift=0):
        """One press and release at the desktop's pixel (x, y), the pointer
        moved onto it first; with `shift`, made that far to its right."""
        page = self.page
        bit = BUTTONS[button][0]
        near = x - 6 if x >= 6 else x + 6
        at = min(max(x + shift, 0), page.canvas_size()["w"] - 1)
        mouse(page, "mouseMoved", near, y)
        time.sleep(0.05)
        mouse(page, "mouseMoved", at, y)
        time.sleep(0.05)
        mouse(page, "mousePressed", at, y, button, bit, 1)
        time.sleep(0.06)
        mouse(page, "mouseReleased", at, y, button, 0, 1)

    def close(self):
        """Everything put back and the run's files written: the guest too."""
        report, out = self.report, self.out
        if report.get("error") and self.page:
            # What the remote screen showed as the check gave up, for a person
            # reading the failure: a window over the scene, a dialog nobody
            # answered. Never a verdict.
            try:
                save_canvas(self.page, os.path.join(out, "failure.png"))
                unfocused = (report.get("guest") or {}).get("focus") is False
                note(
                    "the remote screen as the check gave up is failure.png"
                    + (
                        "; the scene began without the focus, as it does under a window or a dialog of the guest's"
                        if unfocused
                        else ""
                    )
                )
            except Exception as e:  # noqa: BLE001  # a picture of a failure never hides the failure
                note(f"no picture of the failure: {type(e).__name__}: {e}")
        if self.cdp:
            self.cdp.close()
        if self.proxy:
            self.proxy.terminate()
            self.proxy.wait(5)
        for relay in (self.relay, self.uplink):
            if relay:
                relay.terminate()
                relay.wait(5)
        if self.args.stop:
            subprocess.run(self.args.stop, shell=True, check=False)
        if self.stage:
            report["said"] = len(self.stage.take())
            with open(os.path.join(out, "said.json"), "w") as f:
                json.dump(self.stage.said, f, indent=1)
            self.stage.close()
        shutil.rmtree(self.scratch, ignore_errors=True)
        with open(os.path.join(out, "report.json"), "w") as f:
            json.dump(report, f, indent=1)
        for dirpath, _, names in os.walk(out):
            for name in names:
                os.chmod(os.path.join(dirpath, name), 0o600)

    def stall_down(self, ms):
        """Hold what the browser is sent on the connections it has open to the proxy, and on none it
        opens after, for `ms` from now (the relay in front of the proxy, opened with
        `front_stalls`), as a server's retransmission backoff holds a TCP connection that lived
        through a sleep (docs/design/2026-12-20-a-wake-check.md)."""
        self.uplink.stdin.write(f"stall-down {ms:g}\n")
        self.uplink.stdin.flush()
        for _ in range(100):
            said = self.uplink.stdout.readline()
            if not said or said.strip() == f"stalled-down {ms:g}":
                break
        if said.strip() != f"stalled-down {ms:g}":
            raise RuntimeError(f"the relay did not stall: {said.strip()!r}")

    def stall(self, ms):
        """Hold every byte between the proxy and the server, both ways, for `ms` from now (a relay
        opened with `stalls`): the wall-clock moments, in ms, it began and will end, on the clock
        the page's `Date.now()` keeps."""
        self.relay.stdin.write(f"stall {ms:g}\n")
        self.relay.stdin.flush()
        # Its log shares the stream: lines before the answer are its own news.
        for _ in range(100):
            said = self.relay.stdout.readline()
            if not said or said.strip() == f"stalled {ms:g}":
                break
        began = time.time() * 1000
        if said.strip() != f"stalled {ms:g}":
            raise RuntimeError(f"the relay did not stall: {said.strip()!r}")
        return began, began + ms


# Put in the page before it loads, with the sound's tap, for a paste while
# the tone plays: every task that held the page's main thread for 50 ms or
# more (Long Tasks API), as (when it began, how long it ran) in milliseconds
# on the page's own clock.
LONG_TASK_TAP_JS = """
(() => {
  const tasks = window.__remoTasks = [];
  try {
    new PerformanceObserver((list) => { for (const e of list.getEntries()) tasks.push([e.startTime, e.duration]); })
      .observe({ entryTypes: ['longtask'] });
  } catch (_) { /* a browser that reports none: the check then says so */ }
  // Where a paste's own task goes, on the page's clock: the paste chord's
  // keydown reaching the page, the paste event reaching it (the browser has
  // read the clipboard between the two), the page's handlers done, and the
  // work they queued as microtasks done (the wasm's offer). The first and
  // last listeners of each, so the page's own run between them.
  const marks = window.__remoPaste = {};
  addEventListener('keydown', (e) => { if (e.code === 'KeyV' && !e.repeat) marks.key = performance.now(); }, true);
  addEventListener('paste', () => { marks.event = performance.now(); }, true);
  // The browser's hand-over of the text inside the handlers: the first call
  // of getData is where it reads the clipboard.
  const getData = DataTransfer.prototype.getData;
  DataTransfer.prototype.getData = function (...args) {
    const began = performance.now();
    try { return getData.apply(this, args); } finally { marks.getData = (marks.getData || 0) + performance.now() - began; }
  };
  addEventListener('paste', () => {
    marks.handled = performance.now();
    // After every microtask the handlers queued, the wasm's task among them.
    setTimeout(() => { marks.next = performance.now(); }, 0);
    Promise.resolve().then(() => Promise.resolve()).then(() => { marks.offered = performance.now(); });
  });
})()
"""


def paste_phases(marks):
    """Where a paste's own task went, in milliseconds, from the marks the tap
    kept (`key`, `event`, `handled`, `offered`, each a moment on the page's
    clock, or missing): the browser's own, from the chord's keydown to the
    paste event; the page's handlers; and what they queued, the wasm's offer
    among it. None for a part whose marks are missing.

    >>> paste_phases({'key': 100.0, 'event': 126.4, 'handled': 139.0, 'offered': 147.2, 'getData': 9.04})
    {'browser_ms': 26.4, 'handlers_ms': 12.6, 'get_data_ms': 9.0, 'queued_ms': 8.2}
    >>> paste_phases({'key': 100.0})
    {'browser_ms': None, 'handlers_ms': None, 'get_data_ms': None, 'queued_ms': None}
    >>> paste_phases(None)
    {'browser_ms': None, 'handlers_ms': None, 'get_data_ms': None, 'queued_ms': None}
    """
    marks = marks or {}

    def between(a, b):
        return (
            round(marks[b] - marks[a], 1)
            if a in marks and b in marks
            else None
        )

    return {
        "browser_ms": between("key", "event"),
        "handlers_ms": between("event", "handled"),
        "get_data_ms": round(marks["getData"], 1)
        if "getData" in marks
        else None,
        "queued_ms": between("handled", "offered"),
    }


# How long a pasted text is given to reach the guest's page.
PASTE_WITHIN_S = 60
# The lines a pasted text is made of, in turn: source text, a line with
# characters of two and three UTF-8 bytes, and one with a character outside
# the Basic Multilingual Plane, two UTF-16 units.
PASTE_LINES = (
    "let total = items.iter().map(|item| item.price * item.count).sum::<u64>();",
    "    return Ok(total);",
    "}",
    "räksmörgås på en söndag kostar 95 €",
    "a crab \U0001f980 walks sideways across the line",
)


LARGEST_TEXT_MIB = (2, 8, 32)

# The session window's Largest text, read, and the size %d MiB chosen there as
# a person would: `{ before, after, statistics }`, the control's value before
# and after the press and what Statistics' Clipboard then says, or null where
# the page has no such control.
LARGEST_TEXT_JS = r"""
((mib) => {
  const select = document.getElementById('barClipboardLimit');
  const box = document.getElementById('barClipboardLimitChoices');
  if (!select || !box) return null;
  const before = select.value;
  const button = Array.from(box.children).find((b) => b.textContent === mib + ' MiB');
  if (button) button.click();
  const clipboard = (window.remoStatistics() || []).find((g) => g.title === 'Clipboard');
  const row = clipboard && clipboard.rows.find((r) => r.key === 'Largest text');
  return { before, after: select.value, statistics: row ? row.value : null };
})(%d)
"""

# Whether the page's Logs hold a line with this text: what the wasm said it
# did.
LOGS_SAY_JS = (
    "document.getElementById('detailsScroll').textContent.includes(%s)"
)


def wait_until(holds, seconds):
    """Whether `holds()` came true within `seconds`, asked every 50 ms.

    >>> wait_until(lambda: True, 0)
    True
    >>> wait_until(lambda: False, 0.1)
    False
    """
    deadline = time.monotonic() + seconds
    while True:
        if holds():
            return True
        if time.monotonic() >= deadline:
            return False
        time.sleep(0.05)


def largest_text_faults(chose, other, shown, took_it):
    """What is wrong with the session window's Largest text: `chose` the size
    the connection was given at Connect, `other` the one then chosen in the
    session, `shown` what LARGEST_TEXT_JS answered, `took_it` whether the
    wasm said the new limit.

    >>> largest_text_faults(8, 2, {'before': '8', 'after': '2', 'statistics': '2 MiB'}, True)
    []
    >>> largest_text_faults(8, 2, None, False)
    ['the session window has no Largest text']
    >>> largest_text_faults(8, 2, {'before': '2', 'after': '2', 'statistics': '2 MiB'}, True)
    ["the session window's Largest text read 2 MiB, where the connection was given 8"]
    >>> largest_text_faults(8, 2, {'before': '8', 'after': '8', 'statistics': '8 MiB'}, False)
    ['Largest text chosen as 2 MiB in the session reads 8 there and 8 MiB in Statistics', 'core was not given the new limit, by the Logs']
    """
    if not shown:
        return ["the session window has no Largest text"]
    faults = []
    if shown.get("before") != str(chose):
        faults.append(
            f"the session window's Largest text read {shown.get('before')} MiB, where the connection "
            f"was given {chose}"
        )
    if (
        shown.get("after") != str(other)
        or shown.get("statistics") != f"{other} MiB"
    ):
        faults.append(
            f"Largest text chosen as {other} MiB in the session reads {shown.get('after')} there and "
            f"{shown.get('statistics')} in Statistics"
        )
    if not took_it:
        faults.append("core was not given the new limit, by the Logs")
    return faults


def largest_text_for(wire):
    """The connection's Largest text that takes a paste of `wire` bytes: the
    smallest of the page's three sizes (store.mjs's `CLIPBOARD_LIMITS`, in
    MiB) it fits, and the largest for one past them all, which the page
    then refuses.

    >>> [largest_text_for(n) for n in (1, 1 << 20, 2 << 20, (2 << 20) + 2, 8 << 20, 32 << 20, 64 << 20)]
    [2, 2, 2, 8, 8, 32, 32]
    """
    return next(
        (mib for mib in LARGEST_TEXT_MIB if wire <= mib << 20),
        LARGEST_TEXT_MIB[-1],
    )


def text_wire_bytes(text):
    """What `text` is on the wire as CF_UNICODETEXT (MS-RDPECLIP 1.3.1.2, as
    core's `unicode_text_len` counts it): its UTF-16 units, a CR before each
    LF, and the closing NUL, two bytes each.

    >>> text_wire_bytes('')
    2
    >>> text_wire_bytes('ab\\n')
    10
    >>> text_wire_bytes('\U0001f980')
    6
    """
    return 2 * (len(text.encode("utf-16-le")) // 2 + text.count("\n") + 1)


def text_of_wire_bytes(wire, ascii_alone=False):
    """A text of numbered lines that is `wire` bytes on the wire or the few a
    line is under it: the shape a pasted text has, lines of uneven length
    ending in LF, most of them ASCII, or with `ascii_alone` all of them.

    >>> text_of_wire_bytes(200)
    '000000 let total = items.iter().map(|item| item.price * item.count).sum::<u64>();\\n'
    >>> [text_wire_bytes(text_of_wire_bytes(n)) <= n for n in (2, 200, 5000, 943718)]
    [True, True, True, True]
    >>> 5000 - text_wire_bytes(text_of_wire_bytes(5000)) < 200
    True
    >>> text = text_of_wire_bytes(5000)
    >>> 'ö' in text and '€' in text and '\U0001f980' in text
    True
    >>> plain = text_of_wire_bytes(5000, ascii_alone=True)
    >>> plain.isascii() and 5000 - text_wire_bytes(plain) < 200
    True
    """
    kinds = PASTE_LINES[:3] if ascii_alone else PASTE_LINES
    lines, left, i = [], wire - 2, 0
    while True:
        line = f"{i:06d} {kinds[i % len(kinds)]}\n"
        cost = text_wire_bytes(line) - 2
        if cost > left:
            return "".join(lines)
        lines.append(line)
        left -= cost
        i += 1


def text_crc(text):
    """The CRC-32 the stage's `sound-paste` scene says a pasted text by: of
    its UTF-16 units, low byte first, with CR LF made LF.

    >>> text_crc('a\\r\\nb') == text_crc('a\\nb') == zlib.crc32('a\\nb'.encode('utf-16-le'))
    True
    """
    return zlib.crc32(same_text(text).encode("utf-16-le"))


def longest_task(tasks, since, until):
    """The longest of `tasks`, each (when it began, how long it ran) in
    milliseconds on one clock, that ran any part of `since` to `until`, and
    how many of them did: (milliseconds, count).

    >>> longest_task([(10, 60), (100, 80), (400, 55)], 150, 300)
    (80, 1)
    >>> longest_task([(10, 60), (100, 80), (400, 55)], 0, 500)
    (80, 3)
    >>> longest_task([(10, 60)], 100, 200)
    (0, 0)
    """
    during = [
        took for began, took in tasks if began < until and began + took > since
    ]
    return (round(max(during)), len(during)) if during else (0, 0)


def paste_faults(sent, got, held_ms, budget_ms):
    """What is wrong with a paste made while the tone played: `sent` is the
    text, `got` the guest's word on its paste (its length and CRC-32, or None
    for no paste), and `held_ms` the longest the page's main thread was held
    while it crossed, against `budget_ms`.

    >>> text = 'one\\ntwo\\n'
    >>> paste_faults(text, {'length': 8, 'crc': text_crc(text)}, 12, 50)
    []
    >>> paste_faults(text, None, 12, 50)
    ["the paste: the guest's page got none within 60 s"]
    >>> paste_faults(text, {'length': 7, 'crc': 1}, 12, 50)
    ['the paste: the guest got 7 characters where 8 were sent']
    >>> paste_faults(text, {'length': 8, 'crc': 1}, 12, 50)
    ['the paste: the guest got 8 characters, as sent, but not the same ones']
    >>> paste_faults(text, {'length': 8, 'crc': text_crc(text)}, 66, 50)
    ["the paste held the page's main thread for 66 ms, where 50 ms is the most a task may take"]
    """
    faults = []
    want = same_text(sent)
    if got is None:
        faults.append(
            f"the paste: the guest's page got none within {PASTE_WITHIN_S} s"
        )
    elif got.get("length") != len(want.encode("utf-16-le")) // 2:
        faults.append(
            "the paste: the guest got {} characters where {} were sent".format(
                got.get("length"), len(want.encode("utf-16-le")) // 2
            )
        )
    elif got.get("crc") != text_crc(sent):
        faults.append(
            f"the paste: the guest got {got.get('length')} characters, as sent, but not the same ones"
        )
    if held_ms > budget_ms:
        faults.append(
            f"the paste held the page's main thread for {held_ms} ms, where {budget_ms:g} ms is "
            "the most a task may take"
        )
    return faults


def offer_counts(row):
    """Statistics' Clipboard `Offers` row as counts: the offers `sent`, None
    where the row says none, and those `already_offered`, 0 where the row
    has no such part, as a build before 2026-12-11 has not.

    >>> offer_counts('2 sent, 0 already there, 1 already offered, 0 refused')
    {'sent': 2, 'already_offered': 1}
    >>> offer_counts('2 sent, 0 already there, 0 refused')
    {'sent': 2, 'already_offered': 0}
    >>> offer_counts('')
    {'sent': None, 'already_offered': 0}
    """
    parts = {}
    for part in (row or "").split(","):
        count, _, what = part.strip().partition(" ")
        if count.isdigit():
            parts[what] = int(count)
    return {
        "sent": parts.get("sent"),
        "already_offered": parts.get("already offered", 0),
    }


def bytes_of(text):
    """A count of bytes as the page's formatBytes writes it, back in bytes
    (to its tenth of a unit), or None.

    >>> bytes_of('5.2 MiB, 12.0 KiB/s')
    5452595
    >>> bytes_of('512 B')
    512
    >>> bytes_of('—') is None
    True
    """
    m = re.match(r"\s*([0-9]+(?:\.[0-9])?) (B|KiB|MiB|GiB)\b", text or "")
    if not m:
        return None
    return int(
        float(m.group(1))
        * {"B": 1, "KiB": 1 << 10, "MiB": 1 << 20, "GiB": 1 << 30}[m.group(2)]
    )


def paste_auto_faults(counts, uploaded, text_bytes):
    """What is wrong with a paste of a copy Sync automatically has offered
    already (docs/design/2026-12-11-an-offer-sent-once.md): `counts` is
    offer_counts' answer, and `uploaded` what the page sent from the copy to
    the paste's end, in which the text's `text_bytes` have to cross once:
    gnome-remote-desktop fetches the text as the offer comes and a Windows
    server at the paste, so it is not told by when it crosses, only by how
    often.

    >>> paste_auto_faults({'sent': 1, 'already_offered': 1}, 5240000, 5200000)
    []
    >>> for f in paste_auto_faults({'sent': 2, 'already_offered': 0}, 10500000, 5200000): print(f)
    Statistics counts 2 offers sent and 0 already offered, where Sync automatically offers the copy once and the paste's own offer sends nothing
    10500000 bytes went up from the copy to the paste's end, 2.0 times the text's 5200000: the text crossed twice
    >>> paste_auto_faults({'sent': 1, 'already_offered': 1}, None, 5200000)
    ["the page's Sent total could not be read"]
    """
    faults = []
    if counts.get("sent") != 1 or counts.get("already_offered") != 1:
        faults.append(
            f"Statistics counts {counts.get('sent')} offers sent and {counts.get('already_offered')} "
            "already offered, where Sync automatically offers the copy once and the paste's own "
            "offer sends nothing"
        )
    if uploaded is None:
        faults.append("the page's Sent total could not be read")
    elif uploaded > text_bytes * 1.5:
        faults.append(
            f"{uploaded} bytes went up from the copy to the paste's end, {uploaded / text_bytes:.1f} "
            f"times the text's {text_bytes}: the text crossed twice"
        )
    return faults


def statistics_row(page, group, key):
    """One row of the page's Statistics, as it reads now, or ''."""
    state = page.evaluate(br.CLIPBOARD_STATE_JS) or {}
    return ((state.get("groups") or {}).get(group) or {}).get(key) or ""


def sent_settled(page, quiet_s=2.0, most_s=60.0):
    """Waits until the page's Sent total has not moved for `quiet_s`, at
    most `most_s`; the total then, in bytes, or None."""
    last, since = None, time.monotonic()
    deadline = time.monotonic() + most_s
    while time.monotonic() < deadline:
        now = bytes_of(statistics_row(page, "Network", "Sent"))
        if now != last:
            last, since = now, time.monotonic()
        elif time.monotonic() - since >= quiet_s:
            break
        time.sleep(0.25)
    return last


def sound_check(args, out):
    """The `sound` check: the report, with `passed`."""
    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {
        "check": "sound",
        "server": args.server,
        "passed": False,
        "faults": [],
    }
    live = Live(args, out, report)
    try:
        # With a paste, the scene whose tone lasts while one crosses and which
        # says each paste it gets, and the text on this browser's clipboard
        # before the tone starts, so that the harness's own write is in no
        # measurement.
        pasting = args.paste_bytes > 0
        stalling = args.stall_ms > 0
        bursting = args.burst
        # What the page hands the browser to play, and what the browser then
        # plays at its output.
        taps = SOUND_TAP_JS + ";" + OUTPUT_TAP_JS
        if pasting:
            live.open(
                "sound-paste",
                audio=True,
                before_load=taps + ";" + LONG_TASK_TAP_JS,
                clipboard="both",
                clipboard_limit=largest_text_for(args.paste_bytes),
                up_kbit=args.up_kbit,
                down_kbit=args.down_kbit,
                clipboard_auto=args.paste_auto,
            )
        elif stalling:
            # The ten seconds' tone, through the relay's stalls.
            live.open(
                "sound-paste",
                audio=True,
                before_load=taps,
                stalls=True,
                down_kbit=args.down_kbit,
            )
        elif bursting:
            # The ten seconds' tone with the window scrolling three seconds in,
            # as a terminal printing a paste does, through a downlink held to
            # --down-kbit where one is given. The scene's own number of lines
            # is put on its address only where it is not the scene's default,
            # which a guest's starter takes no other option than `seconds` for.
            ready = live.open(
                "sound-burst",
                audio=True,
                before_load=taps,
                down_kbit=args.down_kbit,
                query={"lines": args.burst_lines}
                if args.burst_lines != 100
                else None,
            )
        elif args.hole:
            # The ten seconds' tone with a hole of the scene's own length three
            # seconds in.
            ready = live.open(
                "sound-hole",
                audio=True,
                before_load=taps,
                down_kbit=args.down_kbit,
            )
            if not ready.get("hole"):
                raise RuntimeError("the scene said no hole")
            report["hole_ms"] = ready["hole"]
        else:
            live.open(
                "sound", audio=True, before_load=taps, down_kbit=args.down_kbit
            )
        page, stage = live.page, live.stage
        if bursting:
            # The scene's clock strip read off the page's canvas at every
            # animation frame, from now.
            import replay  # beside this file: the clock strip's reader

            if not ready.get("clock"):
                raise RuntimeError("the scene said no place for its clock")
            page.evaluate(replay.CLOCK_JS % json.dumps(ready["clock"]))
        if args.cpu_slowdown != 1:
            page.call(
                "Emulation.setCPUThrottlingRate", {"rate": args.cpu_slowdown}
            )
        text = (
            text_of_wire_bytes(args.paste_bytes, args.paste_ascii)
            if pasting
            else ""
        )
        # What the page had sent before the copy, for how often the text
        # crossed.
        sent_start = (
            bytes_of(statistics_row(page, "Network", "Sent"))
            if pasting and args.paste_auto
            else None
        )
        if pasting:
            br.local_clipboard(page, text)
        if pasting and args.paste_auto:
            # Sync automatically offers the copy as it is made, with no key;
            # the check waits for that offer to have gone and its text to have
            # crossed, so that what goes up while the paste crosses is the
            # paste's alone (docs/design/2026-12-11-an-offer-sent-once.md).
            if not wait_until(
                lambda: (
                    (
                        offer_counts(
                            statistics_row(page, "Clipboard", "Offers")
                        )["sent"]
                        or 0
                    )
                    >= 1
                ),
                10.0,
            ):
                raise RuntimeError(
                    "Sync automatically did not offer the copy within 10 s"
                )
            sent_settled(page)
            note("Sync automatically offered the copy, and its text crossed")
        # A connection never heard begins muted: the speaker on the bar is
        # opened and its Mute pressed, as a person would, unless the check is
        # to be shown a fault.
        page.evaluate("document.getElementById('audioMarker').click()")
        time.sleep(0.3)
        muted = page.evaluate(
            "document.getElementById('barMute').getAttribute('aria-pressed') === 'true'"
        )
        if muted and not args.muted:
            page.evaluate("document.getElementById('barMute').click()")
            time.sleep(0.3)
        page.evaluate("document.getElementById('audioMarker').click()")
        report["began_muted"] = bool(muted)
        if args.fixed_lead:
            # Keep sound whole on a shaky connection turned off from the
            # session window, as a person would, for the session: the check's
            # own check, which has to fail.
            page.evaluate(FIXED_LEAD_JS)
            time.sleep(0.3)
            report["fixed_lead"] = (
                page.evaluate("document.getElementById('soundWhole').checked")
                is False
            )
        size = page.canvas_size()
        live.press(size["w"] // 2, size["h"] // 2)
        if not stage.wait_for(
            lambda said: any(e.get("what") == "playing" for e in said),
            SAID_WITHIN_S,
        ):
            raise RuntimeError(
                "the scene did not say it played: the press did not reach it"
            )
        playing = next(e for e in stage.said if e.get("what") == "playing")
        report["played"] = {
            k: playing.get(k) for k in ("seconds", "left", "right", "rate")
        }
        if stalling:
            # Three stalls of the path between the proxy and the server, each
            # held back sound handed over at once when it ends, 2.5 s apart
            # from 2.5 s into the tone.
            report["stalls"] = {"ms": args.stall_ms, "count": 3}
            began = time.monotonic()
            for k in range(3):
                time.sleep(max(0.0, began + 2.5 * (k + 1) - time.monotonic()))
                live.stall(args.stall_ms)
                note(f"the path stalls for {args.stall_ms:g} ms")
        if pasting:
            # Two seconds of the tone alone, then the paste chord, which
            # Chrome's paste command turns into the page's paste event, as a
            # person's Ctrl+V does.
            time.sleep(2.0)
            if args.profile:
                # The page's main thread sampled while the paste crosses
                # (DevTools' profiler), which slows what it measures: for where
                # the time goes, not for how much.
                page.call("Profiler.enable")
                page.call("Profiler.setSamplingInterval", {"interval": 1000})
                page.call("Profiler.start")
            sent_before = (
                bytes_of(statistics_row(page, "Network", "Sent"))
                if args.paste_auto
                else None
            )
            since = page.evaluate("performance.now()")
            began = time.monotonic()
            br.press_chord(page, ["Control"], "KeyV", ["paste"])
            came = stage.wait_for(
                lambda said: any(e.get("what") == "pasted" for e in said),
                PASTE_WITHIN_S,
            )
            crossed = round(time.monotonic() - began, 2)
            sent_after = (
                bytes_of(statistics_row(page, "Network", "Sent"))
                if args.paste_auto
                else None
            )
            until = page.evaluate("performance.now()")
            if args.profile:
                time.sleep(0.5)
                sampled = page.call("Profiler.stop", timeout=120)["profile"]
                with open(os.path.join(out, "paste.cpuprofile"), "w") as f:
                    json.dump(sampled, f)
                import replay  # beside this file: a profile's times by function

                top, whole, idle = replay.self_times(sampled, most=20)
                report["profile"] = {
                    "whole_ms": whole,
                    "idle_ms": idle,
                    "self_ms": [
                        {"ms": ms, "function": name, "where": at}
                        for ms, name, at in top
                    ],
                }
                for ms, name, at in top:
                    note(f"{ms:8.1f} ms  {name}  {at}")
            got = (
                next(
                    (e for e in stage.said if e.get("what") == "pasted"), None
                )
                if came
                else None
            )
        if not stage.wait_for(
            lambda said: any(e.get("what") == "silent" for e in said),
            playing["seconds"] + 10,
        ):
            raise RuntimeError("the scene did not say its tone ended")
        # What is still on its way plays out.
        time.sleep(2.0)
        if bursting:
            # The picture given until BURST_CAUGHT_UP_S after the scroll ended
            # to come to its last frame, then held to how it got there.
            burst = next(
                (e for e in stage.said if e.get("what") == "burst"), None
            )
            still = next(
                (e for e in stage.said if e.get("what") == "still"), None
            )
            if not burst or not still:
                raise RuntimeError(
                    "the scene did not say its scroll began and ended"
                )
            began, ended = (
                (burst["heard_ms"], burst["count"]),
                (still["heard_ms"], still["count"]),
            )

            def shown():
                return [
                    tuple(s)
                    for s in page.evaluate("window.__remoClock.samples") or []
                ]

            wait_until(
                lambda: (
                    burst_picture(shown(), began, ended)["caught_up_ms"]
                    is not None
                ),
                max(
                    0.0,
                    still["heard_ms"] / 1000 + BURST_CAUGHT_UP_S - time.time(),
                ),
            )
            page.evaluate("window.__remoClock.stop = true")
            picture = burst_picture(
                shown(), began, ended, until=time.time() * 1000
            )
            report["burst"] = {
                "lines": burst.get("lines"),
                "per": burst.get("per"),
                "down_kbit": args.down_kbit,
                **picture,
            }
            if picture["caught_up_ms"] is None:
                report["faults"].append(
                    f"the picture did not come to the scroll's last frame within {BURST_CAUGHT_UP_S} s of its end: "
                    f"it showed {picture['shown']} of its {picture['frames']} frames, and stood {picture['longest_ms']} ms at most"
                )
        took = page.evaluate(SOUND_TAKE_JS)
        left, right = (
            array.array("f", base64.b64decode(took[name])).tolist()
            for name in ("left", "right")
        )
        blocks = [tuple(b) for b in took["blocks"]]
        span = loud_span([max(abs(a), abs(b)) for a, b in zip(left, right)])
        report["heard"] = {
            "rate": took["rate"],
            "blocks": len(blocks),
            "seconds": round(len(left) / took["rate"], 2)
            if took["rate"]
            else 0,
            "sounded_s": round((span[1] - span[0]) / took["rate"], 2)
            if span
            else 0,
            "peak": round(max((abs(x) for x in left + right), default=0), 3),
            "gaps_ms": gaps(blocks),
            # When each block came and was to start, its length and speed, and
            # when every block came, played or not: times alone, on the
            # context's clock, to say where a gap came from.
            "timing": [
                [round(x, 4) for x in t] for t in took.get("timing", [])
            ],
            "came": [round(x, 4) for x in took.get("came", [])],
        }
        if span:
            for name, samples in (("left", left), ("right", right)):
                heard = samples[span[0] : span[1]]
                report["heard"][name] = {
                    str(hz): round(tone_share(heard, took["rate"], hz), 3)
                    for hz in (playing["left"], playing["right"])
                }
        report["statistics"] = [
            g
            for g in page.evaluate("window.remoStatistics()")
            if g.get("title") == "Sound"
        ]
        report["faults"] += sound_faults(
            left,
            right,
            took["rate"] or 1,
            blocks,
            playing["seconds"],
            playing["left"],
            playing["right"],
            stalls=3 if stalling else 0,
            gaps_allowed=bursting and args.down_kbit > 0,
            hole_ms=report.get("hole_ms", 0),
            came=len(took.get("came", [])),
        )
        # What the browser played at its output, the context that played the
        # most: each gap faded out and in, and no dip where the sound went on.
        kept = page.evaluate(OUTPUT_TAKE_JS) or []
        tap = max(
            kept,
            key=lambda k: max(
                (max(b[1], default=0) for b in k["buffers"]), default=0
            ),
            default=None,
        )
        env, lost = (
            output_envelope(
                tap["buffers"], tap["size"], tap["window"], tap["rate"]
            )
            if tap
            else ([], 0)
        )
        played = output_gaps(
            env, tap["window"] / tap["rate"] * 1000 if tap else 1
        )
        report["output"] = {
            "level": played["level"],
            "gaps": played["gaps"],
            "dips": played["dips"],
            "crossfades": played["crossfades"],
            "lost_buffers": lost,
        }
        report["faults"] += played["faults"]
        # The envelope itself beside the report, on the context's clock, for a
        # look at a gap.
        with open(os.path.join(out, "output.json"), "w") as f:
            json.dump(
                {
                    "window_ms": tap["window"] / tap["rate"] * 1000
                    if tap
                    else None,
                    "from": tap["buffers"][0][0]
                    if tap and tap["buffers"]
                    else None,
                    "envelope": env,
                    "blocks": report["heard"].get("timing"),
                },
                f,
            )
        if pasting:
            tasks = page.evaluate("window.__remoTasks")
            if tasks is None:
                raise RuntimeError("the page kept no record of its long tasks")
            held, count = longest_task(tasks, since, until)
            report["paste"] = {
                "bytes": text_wire_bytes(text),
                "characters": len(text),
                "crossed_s": crossed if came else None,
                "whole": not paste_faults(text, got, 0, args.task_budget_ms),
                "held_ms": held,
                "long_tasks": count,
                "budget_ms": args.task_budget_ms,
                "cpu_slowdown": args.cpu_slowdown,
                **paste_phases(page.evaluate("window.__remoPaste")),
                # Whether the page found the text late for gnome-remote-desktop
                # and kept its last chunk for the paste
                # (docs/design/2026-11-24-a-text-that-arrives-late.md).
                "up_kbit": args.up_kbit,
                "arrived_late": bool(
                    page.evaluate(
                        LOGS_SAY_JS
                        % json.dumps("longer than gnome-remote-desktop waits")
                    )
                ),
            }
            report["faults"] += paste_faults(
                text, got, held, args.task_budget_ms
            )
            if args.paste_auto:
                counts = offer_counts(
                    statistics_row(page, "Clipboard", "Offers")
                )
                sent_end = sent_settled(page)
                during = (
                    sent_after - sent_before
                    if None not in (sent_after, sent_before)
                    else None
                )
                uploaded = (
                    sent_end - sent_start
                    if None not in (sent_end, sent_start)
                    else None
                )
                report["paste"].update(
                    {
                        "auto": True,
                        "offers": counts,
                        "uploaded_during_paste": during,
                        "uploaded_in_all": uploaded,
                    }
                )
                report["faults"] += paste_auto_faults(
                    counts, uploaded, text_wire_bytes(text)
                )
            # Last, the session window's Largest text: what the connection was
            # given at Connect is what the session shows, and another size
            # chosen there reaches core.
            chose = largest_text_for(args.paste_bytes)
            other = next(mib for mib in LARGEST_TEXT_MIB if mib != chose)
            shown = page.evaluate(LARGEST_TEXT_JS % other)
            took_it = wait_until(
                lambda: page.evaluate(
                    LOGS_SAY_JS
                    % json.dumps(f"clipboard text limit: {other << 20} bytes")
                ),
                3.0,
            )
            report["largest_text"] = {
                "chosen": chose,
                "shown": shown,
                "changed_to": other,
                "core_took_it": took_it,
            }
            report["faults"] += largest_text_faults(
                chose, other, shown, took_it
            )
        report["passed"] = not report["faults"]
    except Exception as e:  # noqa: BLE001  # said in the report; the guest is still put back
        report["error"] = f"{type(e).__name__}: {e}"
        note(report["error"])
    finally:
        live.close()
    return report


def input_check(args, out):
    """The `input` check: the report, with `passed`."""
    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {
        "check": "input",
        "server": args.server,
        "scale": args.scale,
        "passed": False,
        "faults": [],
    }
    live = Live(args, out, report)
    try:
        ready = live.open("input")
        page, stage = live.page, live.stage
        size = page.canvas_size()
        if (ready.get("width"), ready.get("height")) != (size["w"], size["h"]):
            raise RuntimeError(
                "the scene is {}x{} of the screen's pixels and the desktop {}x{}: a press could not "
                "be held to its pixel".format(
                    ready.get("width"),
                    ready.get("height"),
                    size["w"],
                    size["h"],
                )
            )
        # The guest's own ratio is the server's to choose (xrdp shows a desktop
        # asked for at 200 % at 100 %, with twice the room): the scene counts
        # in the screen's pixels either way.
        if ready.get("ratio") != args.scale:
            note(
                "the guest shows the scene at a ratio of {}, where the page asked for {}".format(
                    ready.get("ratio"), args.scale
                )
            )

        sent = presses(size["w"], size["h"])
        for i, (x, y, button) in enumerate(sent):
            # `--shift` makes each press beside where it is said to be made:
            # the check's own check, which has to fail.
            live.press(x, y, button, args.shift)
            want = (i + 1) * 2
            if not stage.wait_for(
                lambda said, want=want: (
                    len(
                        [
                            e
                            for e in said
                            if e.get("what") == "pointer"
                            and e.get("type") != "dblclick"
                        ]
                    )
                    >= want
                ),
                SAID_WITHIN_S,
            ):
                note(
                    f"press {i + 1} at ({x}, {y}) {button}: the guest did not say it within {SAID_WITHIN_S} s"
                )
        # Where each press is to land: its own pixel, or the last the server
        # lets a pointer reach.
        landed = [
            (*landing((x, y), size["w"], size["h"], args.far_edge), button)
            for x, y, button in sent
        ]
        said = stage.take(0.3)
        report["faults"] += press_faults(landed, said, args.pointer_within)
        report["presses"] = len(sent)
        # The scene marks a press where the guest read it: a guest told it
        # reads a press only near its pixel has its marks held to where it
        # said, so the picture is still held to the pixel.
        marks = landed
        if args.pointer_within:
            downs = [
                e
                for e in in_order(said, "pointer")
                if e.get("type") == "pointerdown"
            ]
            marks = [
                (d.get("x", x), d.get("y", y), button)
                for (x, y, button), d in zip(landed, downs)
            ]
            report["pointer_offsets"] = [
                (mx - x, my - y)
                for (x, y, _), (mx, my, _) in zip(landed, marks)
            ]
            note(
                f"the guest read the presses off by {report['pointer_offsets']} (--pointer-within "
                f"{args.pointer_within})"
            )

        # The wheel, three steps one way and two the other, over the middle.
        x, y = size["w"] // 2 + 60, size["h"] // 2 + 60
        mouse(page, "mouseMoved", x, y)
        turns = [120, 120, 120, -120, -120]
        for delta in turns:
            rect = page.canvas_rect()
            page.call(
                "Input.dispatchMouseEvent",
                {
                    "type": "mouseWheel",
                    "x": rect["x"] + (x + 0.5) * rect["w"] / size["w"],
                    "y": rect["y"] + (y + 0.5) * rect["h"] / size["h"],
                    "deltaX": 0,
                    "deltaY": delta,
                },
            )
            time.sleep(0.15)
        stage.wait_for(
            lambda said: len(in_order(said, "wheel")) >= len(turns),
            SAID_WITHIN_S,
        )
        wheel = [e.get("dy") for e in in_order(stage.take(0.3), "wheel")]
        report["wheel"] = wheel
        down, up = wheel.count(1), wheel.count(-1)
        if not (down >= 1 and up >= 1 and wheel == [1] * down + [-1] * up):
            report["faults"].append(
                f"the wheel, turned down and then up: the guest got {wheel}"
            )

        # Keys: the first press above gave the scene's page the keyboard.
        for code, shift in KEYS:
            if shift:
                br.key_event(
                    page, "keyDown", "ShiftLeft", "Shift", 16, modifiers=8
                )
            key, vk = br.KEY_CODES.get(code) or (
                (code[3].lower(), ord(code[3]))
                if code.startswith("Key")
                else (code[5], ord(code[5]))
            )
            typed = key.upper() if shift and len(key) == 1 else key
            br.key_event(
                page,
                "keyDown",
                code,
                typed,
                vk,
                typed if len(typed) == 1 else None,
                8 if shift else 0,
            )
            time.sleep(0.04)
            br.key_event(
                page, "keyUp", code, typed, vk, modifiers=8 if shift else 0
            )
            if shift:
                br.key_event(page, "keyUp", "ShiftLeft", "Shift", 16)
            time.sleep(0.08)
        want = len(KEYS) * 2
        stage.wait_for(
            lambda said: (
                len(
                    [
                        e
                        for e in in_order(said, "key")
                        if not str(e.get("code", "")).startswith("Shift")
                    ]
                )
                >= want
            ),
            SAID_WITHIN_S,
        )
        report["faults"] += key_faults(
            KEYS, stage.take(0.3), by_name=args.key_names
        )
        report["keys"] = len(KEYS)

        # The marks, once the picture has stood for a moment.
        time.sleep(1.5)
        report["faults"] += mark_faults(page, marks, size["w"], size["h"])
        shot = page.evaluate("window.remoScreenshot()", await_promise=True)
        if isinstance(shot, str) and "," in shot:
            import base64

            with open(os.path.join(out, "canvas.png"), "wb") as f:
                f.write(base64.b64decode(shot.split(",", 1)[1]))
        report["passed"] = not report["faults"]
    except Exception as e:  # noqa: BLE001  # said in the report; the guest is still put back
        report["error"] = f"{type(e).__name__}: {e}"
        note(report["error"])
    finally:
        live.close()
    return report


def screenshot(page):
    """The browser's own picture of the page, in its device pixels: (width, height, rgb)."""
    shot = page.call("Page.captureScreenshot", {"format": "png"})
    return png_pixels(base64.b64decode(shot["data"]))


# The session bar hidden and nothing shown where it hides (Appearance's Hide
# the session bar and Show where it hides: None, and its hint seen), set before
# the page loads, so that once the bar has tucked away nothing of the page's
# lies over the desktop and every pixel of it can be held.
BAR_AWAY_JS = """
try {
  localStorage.setItem('remo.prefs', JSON.stringify({ v: 1, barHide: true, barMark: 'none', barHints: 3 }));
} catch (_) {}
"""
# Whether the bar is out, which comes out for a notice and goes again by
# itself; and the part of the page the desktop is seen through, inside the
# scrollbars a desktop larger than the window has.
OVER_THE_DESKTOP_JS = """
(() => {
  const bar = document.getElementById('session');
  const out = bar && bar.getClientRects().length > 0 && !bar.classList.contains('tucked');
  const w = document.getElementById('canvasWrapper'), r = w.getBoundingClientRect();
  return { out, seen: [r.left + w.clientLeft, r.top + w.clientTop,
                       r.left + w.clientLeft + w.clientWidth, r.top + w.clientTop + w.clientHeight] };
})()
"""
# How long the bar is given to tuck away: it goes 3 s after go-live and slides
# for a third of one.
BAR_AWAY_WITHIN_S = 10


def exact_faults(got, want, width, where, region):
    """What differs between two pictures of `width` pixels a row, three bytes a pixel, inside
    `region` (x0, y0, x1, y1) and outside the rectangles `region` leaves out: at most one fault,
    with how many pixels differ, where, and by how much at most.

    >>> a = bytes(range(48))
    >>> exact_faults(a, a, 4, 'the screen', (0, 0, 4, 4, []))
    []
    >>> b = bytearray(a); b[3 * 5] += 9; b[3 * 6 + 1] += 1
    >>> exact_faults(bytes(b), a, 4, 'the screen', (0, 0, 4, 4, []))
    ["the screen: 2 of 16 pixels are not the page's own, between (1, 1) and (2, 1), by up to 9 levels"]
    >>> exact_faults(bytes(b), a, 4, 'the screen', (0, 0, 4, 4, [(0, 0, 2, 2)]))
    ["the screen: 1 of 12 pixels are not the page's own, between (2, 1) and (2, 1), by up to 1 levels"]
    """
    x0, y0, x1, y1, left_out = region
    wrong = shown = most = 0
    first = last = None
    for y in range(y0, y1):
        cuts = sorted(
            (max(x0, a), min(x1, b))
            for a, c, b, d in left_out
            if c <= y < d and max(x0, a) < min(x1, b)
        )
        spans, at = [], x0
        for a, b in cuts:
            if a > at:
                spans.append((at, a))
            at = max(at, b)
        if at < x1:
            spans.append((at, x1))
        for a, b in spans:
            shown += b - a
            g, w = (
                got[(y * width + a) * 3 : (y * width + b) * 3],
                want[(y * width + a) * 3 : (y * width + b) * 3],
            )
            if g == w:
                continue
            for x in range(a, b):
                i = (x - a) * 3
                d = max(abs(g[i + k] - w[i + k]) for k in range(3))
                if d:
                    wrong += 1
                    most = max(most, d)
                    first = (
                        (min(first[0], x), min(first[1], y))
                        if first
                        else (x, y)
                    )
                    last = (
                        (max(last[0], x), max(last[1], y)) if last else (x, y)
                    )
    if not wrong:
        return []
    return [
        f"{where}: {wrong} of {shown} pixels are not the page's own, between {first} and {last}, "
        f"by up to {most} levels"
    ]


def deviation(rgb, width, height, left_out=(), drawn=None):
    """The most any pixel of `rgb` differs from the `sizes` scene's colour there, and how many
    differ at all, outside `left_out`: what a lossy codec did to the scene, which the nearest
    colour forgives. `drawn` as `pattern_faults` takes it."""
    want = scene_cut(width, height, drawn)
    most = differ = 0
    for i in range(0, len(rgb), 3):
        if rgb[i : i + 3] != want[i : i + 3]:
            x, y = (i // 3) % width, (i // 3) // width
            if any(a <= x < b and c <= y < d for a, c, b, d in left_out):
                continue
            differ += 1
            most = max(
                most, max(abs(rgb[i + k] - want[i + k]) for k in range(3))
            )
    return most, differ


def shown_faults(
    page, held, width, height, scale, where, save=None, left_out=()
):
    """What is wrong with the canvas as the browser shows it: the part of it the desktop is seen
    in, read off the browser's screenshot in device pixels, held to `held`, the page's own
    pixels, pixel for pixel. The browser draws the
    canvas one pixel to one, so any difference is the picture softened, moved or scaled on its way
    to the screen. The session bar is hidden for the check (BAR_AWAY_JS) and is waited out where a
    notice brings it out. `save`, a path, keeps the screenshot as a PNG."""
    rect = page.canvas_rect()
    left, top = (
        device_offset(rect["x"], scale),
        device_offset(rect["y"], scale),
    )
    if left is None or top is None:
        return [
            f"{where}: the canvas lies at ({rect['x']}, {rect['y']}) of the page, a fraction of a device pixel, "
            "and every pixel of it is drawn over two"
        ]
    if (round(rect["w"] * scale), round(rect["h"] * scale)) != (width, height):
        return [
            f"{where}: the canvas is shown {rect['w'] * scale:g} x {rect['h'] * scale:g} device pixels for a "
            f"desktop of {width} x {height}: scaled"
        ]
    deadline = time.monotonic() + BAR_AWAY_WITHIN_S
    while page.evaluate(OVER_THE_DESKTOP_JS)["out"]:
        if time.monotonic() > deadline:
            return [
                f"{where}: the session bar did not tuck away within {BAR_AWAY_WITHIN_S} s"
            ]
        time.sleep(0.2)
    # Its slide away over, and the last frame of it drawn.
    time.sleep(0.6)
    shot_w, shot_h, shot = screenshot(page)
    if save:
        import replay

        with open(save, "wb") as f:
            f.write(replay.png(shot_w, shot_h, shot))
    seen = [int(v * scale) for v in page.evaluate(OVER_THE_DESKTOP_JS)["seen"]]
    # The part of the canvas the desktop is seen in, in the canvas's own
    # pixels.
    x0, y0 = max(0, seen[0] - left), max(0, seen[1] - top)
    x1, y1 = (
        min(width, shot_w - left, seen[2] - left),
        min(height, shot_h - top, seen[3] - top),
    )
    if x1 - x0 < 2 * SIZE_CELL or y1 - y0 < 2 * SIZE_CELL:
        return [
            f"{where}: too little of the canvas is in the viewport to hold it to anything"
        ]
    shown = bytearray(held)
    for y in range(y0, y1):
        at = ((top + y) * shot_w + left + x0) * 3
        shown[(y * width + x0) * 3 : (y * width + x1) * 3] = shot[
            at : at + (x1 - x0) * 3
        ]
    return exact_faults(
        bytes(shown), held, width, where, (x0, y0, x1, y1, list(left_out))
    )


def held_pixels(page):
    """The page's canvas as it holds it, once it has stood still: (width, height, rgb)."""
    import replay  # beside this file: the replay's readers of the canvas

    replay.settled(page)
    width, height, data = page.evaluate(replay.PIXELS_JS, await_promise=True)
    return width, height, replay.rgb_of(base64.b64decode(data))


def sizes_check(args, out):
    """The `sizes` check: the report, with `passed`."""
    import browser_repro
    import replay  # beside this file: the replay's readers of the canvas

    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {
        "check": "sizes",
        "server": args.server,
        "scale": args.scale,
        "passed": False,
        "faults": [],
        "steps": [],
    }
    live = Live(args, out, report)

    def guest_size():
        sizes = [e for e in live.stage.take() if e.get("what") == "size"]
        return sizes[-1] if sizes else None

    def window_fits(got, desktop, ratio):
        """Whether the guest's window `got` is the desktop's size: the same, or, for a guest the
        check is told sizes its window in whole CSS pixels, that rounded up (SC-26)."""
        if got == desktop:
            return True
        return bool(
            args.whole_css_pixels
            and ratio
            and got == tuple(whole_css_pixels(n, ratio) for n in desktop)
        )

    def hold(name, choice, want):
        """Wait for the page to say `choice` runs (it moves its list only when a resize confirms
        it) and for the guest's window and the page's canvas to be one size (`want` where the
        choice names one), then hold both pictures to the scene's."""
        page = live.page
        step = {"step": name, "asked": want}
        deadline = time.monotonic() + SIZE_WITHIN_S
        # The same answer twice running: the page's list, its canvas and the
        # guest are read one after another, and a resize that lands between two
        # reads pairs an old one with a new.
        before = None
        while True:
            said, size = guest_size(), page.canvas_size()
            got = (said["width"], said["height"]) if said else None
            desktop = (size["w"], size["h"])
            running = [
                r.get("value")
                for r in page.evaluate(browser_repro.SIZES_JS) or []
                if r.get("checked")
            ]
            ok = (
                got
                and window_fits(got, desktop, said.get("ratio"))
                and (want is None or desktop == tuple(want))
                and running == [choice]
            )
            if ok and before == (got, said.get("n")):
                break
            before = (got, said.get("n")) if ok else None
            if time.monotonic() > deadline:
                kept = [
                    r
                    for r in page.evaluate(browser_repro.SIZES_JS) or []
                    if r.get("kind") == "kept"
                ]
                fault = (
                    f"{name}: after {SIZE_WITHIN_S} s the guest's window is {got} and the page's canvas "
                    f"{size['w']}x{size['h']}"
                    + (f", asked {want[0]}x{want[1]}" if want else "")
                    + f", the page saying {running or 'no size'} runs"
                    + (
                        "; the page says the remote desktop kept its size"
                        if kept
                        else ""
                    )
                )
                report["faults"].append(fault)
                step["fault"] = fault
                report["steps"].append(step)
                return
            time.sleep(0.3)
        step["size"] = list(desktop)
        step["guest_ratio"] = said.get("ratio")
        if got != desktop:
            step["drawn"] = list(got)
            note(
                f"{name}: the guest's window is {got[0]}x{got[1]}, the desktop {desktop[0]}x{desktop[1]} "
                f"rounded up to whole CSS pixels at its ratio of {said.get('ratio')} (--whole-css-pixels)"
            )
        # A press in the middle of the scene, which it ignores, as a person
        # brings the window to the front after a change of size: Windows 10
        # draws its taskbar over a full-screen browser after one, until the
        # browser is pressed (seen 2026-11-18).
        live.press(desktop[0] // 2, desktop[1] // 2)
        time.sleep(1)
        for attempt in range(3):
            faults = look(name, step)
            if faults is not None:
                break
            note(
                f"{name}: the remote desktop changed while it was read; again"
            )
        else:
            faults = [
                f"{name}: the remote desktop kept changing while it was read"
            ]
        report["faults"] += faults
        step["faults"] = faults
        report["steps"].append(step)
        note(
            f"{name}: {step.get('size')}, "
            + ("as drawn" if not faults else f"{len(faults)} fault(s)")
            + f"; the page's pixels differ from the scene's in {step.get('differ')}, by up to {step.get('deviation')}"
        )

    def look(name, step):
        """The faults of the page's pixels and the browser's at this size, or None where the page's
        pixels were not the same after the browser's screenshot as before it."""
        page = live.page
        width, height, held = held_pixels(page)
        if [width, height] != step["size"]:
            return None
        left_out = [
            overlay_rect(spec, width, height, step.get("guest_ratio") or 1)
            for spec in args.guest_overlay or []
        ]
        if args.soften:
            # The check's own check: the page's picture, softened by a pixel on
            # its way to the screen, where the page holds it as it came. The
            # screen's comparison has to fail. Set at every step, since the
            # page lays its canvas's style out anew at each size. (Chrome 158
            # draws a blur of half a pixel as none at all: measured, it
            # passed.)
            page.evaluate(
                "document.getElementById('rdp-canvas').style.filter = 'blur(1px)'"
            )
        drawn = step.get("drawn")
        faults = pattern_faults(
            held, width, height, f"{name}: the page's canvas", left_out, drawn
        )
        step["deviation"], step["differ"] = deviation(
            held, width, height, left_out, drawn
        )
        file = "".join(c if c.isalnum() else "-" for c in name).strip("-")
        faults += shown_faults(
            page,
            held,
            width,
            height,
            args.scale,
            f"{name}: the browser's screen",
            save=os.path.join(out, f"{file}.screen.png"),
            left_out=left_out,
        )
        again = page.evaluate(replay.PIXELS_JS, await_promise=True)
        if (again[0], again[1]) != (width, height):
            return None
        later = replay.rgb_of(base64.b64decode(again[2]))
        # What moved inside a guest's own overlay is the guest's (Windows 10
        # redraws its watermark after a sign-in at 150 %): left out here as it
        # is from the comparison.
        moved = [
            i // 3
            for i in range(0, len(held), 3)
            if held[i : i + 3] != later[i : i + 3]
            and not any(
                a <= (i // 3) % width < b and c <= (i // 3) // width < d
                for a, c, b, d in left_out
            )
        ]
        if moved:
            # Where the remote desktop changed between the two reads, for the
            # report: what moved is the guest's to name.
            xs, ys = [i % width for i in moved], [i // width for i in moved]
            step.setdefault("changed", []).append(
                [min(xs), min(ys), max(xs), max(ys), len(moved)]
            )
            note(
                f"{name}: the remote desktop changed between ({min(xs)}, {min(ys)}) and ({max(xs)}, {max(ys)}), "
                f"{len(moved)} pixels, while it was read"
            )
            return None
        return faults

    try:
        ready = live.open("sizes", before_load=BAR_AWAY_JS, seconds=900)
        if ready.get("ratio") != args.scale:
            note(
                "the guest shows the scene at a ratio of {}, where the page asked for {}".format(
                    ready.get("ratio"), args.scale
                )
            )
        first = f"{args.width} \u00d7 {args.height}"
        hold("signed in", first, asked_size(first, args.scale))
        for choice in SIZE_STEPS:
            if not live.page.evaluate(browser_repro.pick_size_js(choice)):
                report["faults"].append(
                    f"{choice}: the session window offers no such size"
                )
                continue
            hold(choice, choice, asked_size(choice, args.scale))
        report["passed"] = not report["faults"]
    except Exception as e:  # noqa: BLE001  # said in the report; the guest is still put back
        report["error"] = f"{type(e).__name__}: {e}"
        note(report["error"])
    finally:
        live.close()
    return report


def same_text(text):
    """A text as two clipboards compare it: line breaks as LF, since a Windows clipboard holds
    CR LF (MS-RDPECLIP 1.3.1.2's CF_UNICODETEXT) and a browser's paste may hand either on.

    >>> same_text('a\\r\\nb\\rc\\nd') == 'a\\nb\\nc\\nd'
    True
    """
    return text.replace("\r\n", "\n").replace("\r", "\n")


def text_fault(what, got, want):
    """What differs between two texts, said by their lengths and where they part, never by what
    they hold beyond a few characters' code points.

    >>> text_fault('text 1', 'abc', 'abc')
    >>> text_fault('text 1', 'abX', 'abc')
    'text 1: 3 characters where 3 were sent, parting at character 2 (U+0058 for U+0063)'
    >>> text_fault('text 1', None, 'abc')
    'text 1: nothing where 3 characters were sent'
    >>> text_fault('text 1', 'ab', 'abc')
    'text 1: 2 characters where 3 were sent, parting at character 2 (the end for U+0063)'
    """
    if got == want:
        return None
    if got is None:
        return f"{what}: nothing where {len(want)} characters were sent"
    at = next(
        (i for i, (a, b) in enumerate(zip(got, want)) if a != b),
        min(len(got), len(want)),
    )
    mine = f"U+{ord(got[at]):04X}" if at < len(got) else "the end"
    theirs = f"U+{ord(want[at]):04X}" if at < len(want) else "the end"
    return f"{what}: {len(got)} characters where {len(want)} were sent, parting at character {at} ({mine} for {theirs})"


# `--away`: the two texts copied here, one before the connection is cut and one
# while it is down, and how far into the cut the second is copied: the page has
# seen the loss by then, and its first attempt back is still to come or under
# way (RECONNECT_DOWN_S, the reconnect check's). In ASCII:
# gnome-remote-desktop's own side escapes what is beyond it (SC-24), which is
# no part of what this mode asks.
AWAY_BEFORE = "remo: copied here before the connection was lost"
AWAY_MEANWHILE = "remo: copied here while the session was coming back"
AWAY_COPY_AFTER_S = 1.0
# Ctrl+V to the remote desktop by its keys alone, as a phone's row of keys or
# the remote desktop's own Paste makes it: key events the page handles and the
# browser does nothing more with, so no paste event comes here and nothing is
# offered by one. (A key press made through the DevTools protocol runs the
# browser's Paste command, whose paste event has the page offer this browser's
# clipboard then and there, which is how a keyboard's Ctrl+V mends a stale
# remote clipboard and a phone's does not.) The page lets the chord's keys go
# once no paste event has come (pasteHold).
KEYS_ALONE_JS = """
(() => {
  const canvas = document.getElementById('rdp-canvas');
  const key = (type, code, name, ctrl) => canvas.dispatchEvent(
    new KeyboardEvent(type, { code, key: name, ctrlKey: ctrl, bubbles: true, cancelable: true }));
  key('keydown', 'ControlLeft', 'Control', true);
  key('keydown', 'KeyV', 'v', true);
  key('keyup', 'KeyV', 'v', true);
  key('keyup', 'ControlLeft', 'Control', false);
  return true;
})()
"""
# How long the offer of the copy is given once the page says it is back: the
# login's clipboard has to start first.
AWAY_OFFER_WITHIN_S = 5


def away_fault(got, meanwhile, before):
    """What the guest's paste says of a text copied while the session was coming back: nothing
    where it is that text, else what it is instead, said by lengths alone.

    >>> away_fault('copied meanwhile', 'copied meanwhile', 'copied before') is None
    True
    >>> away_fault('copied before', 'copied meanwhile', 'copied before')
    'after the cut: the guest pasted the text copied before the connection was lost (13 characters), not the one copied while it was down'
    >>> away_fault(None, 'copied meanwhile', 'copied before')
    'after the cut: the guest pasted nothing'
    >>> away_fault('else', 'copied meanwhile', 'copied before')
    'after the cut: the guest pasted 4 characters that are neither text copied here'
    """
    if got is None:
        return "after the cut: the guest pasted nothing"
    if same_text(got) == same_text(meanwhile):
        return None
    if same_text(got) == same_text(before):
        return (
            f"after the cut: the guest pasted the text copied before the connection was lost ({len(got)} characters), "
            "not the one copied while it was down"
        )
    return f"after the cut: the guest pasted {len(got)} characters that are neither text copied here"


def clipboard_away(args, live, report, field):
    """`clipboard --away`: in a session that syncs the clipboard automatically, a text copied in
    this browser while the connection is cut has to be what the remote desktop pastes once the
    page is back. A phone does this at every return from another app: Android cuts a hidden
    page's connection, and Chrome says the clipboard changed once, as the page gets the focus,
    which is while it reconnects. With `--away-no-copy` no text is copied during the cut, so the
    guest pastes the one from before: the check's own check, which has to fail. With `--delay-ms`
    the path to the server is that much longer each way, as a phone's is: the copy is then offered
    before the server's own announcement of its clipboard has arrived, and has to survive it
    (docs/design/2026-10-19-reconnect.md, Lists that cross)."""
    page, stage = live.page, live.stage

    def pastes():
        return [e for e in stage.take() if e.get("what") == "pasted"]

    def paste_there():
        # Ctrl+V by its keys alone: what the guest's field gets is what the
        # remote clipboard holds.
        before = len(pastes())
        page.evaluate(KEYS_ALONE_JS)
        if not stage.wait_for(
            lambda said: (
                len([e for e in said if e.get("what") == "pasted"]) > before
            ),
            CLIPBOARD_WITHIN_S,
        ):
            return None
        return pastes()[before].get("text")

    live.press(*field)
    time.sleep(1)
    # Automatic mode at work before the cut: a copy made here is offered with
    # no key.
    sent = br.offers_sent(page.evaluate(br.CLIPBOARD_STATE_JS))
    br.local_clipboard(page, AWAY_BEFORE)
    if not br.offer_went(page, sent):
        raise RuntimeError(
            "a copy made here was not offered, so automatic mode is not what runs: "
            + br.clipboard_counts(page)
        )
    got = paste_there()
    fault = text_fault(
        "before the cut",
        None if got is None else same_text(got),
        same_text(AWAY_BEFORE),
    )
    if fault:
        report["faults"].append(fault)
    note(
        "before the cut: the guest pasted "
        + ("the text copied here" if not fault else "something else")
    )
    time.sleep(CLIPBOARD_PAUSE_S)

    # The cut, the copy made while the connection is down, and the page back by
    # itself.
    page.evaluate(BAR_SAID_JS)
    cut_at = time.monotonic()
    copied = not args.away_no_copy
    live.cut(
        RECONNECT_DOWN_S,
        (lambda: br.local_clipboard(page, AWAY_MEANWHILE)) if copied else None,
        AWAY_COPY_AFTER_S,
    )
    back = None
    while time.monotonic() - cut_at < RECONNECT_WITHIN_S:
        if RECONNECTED_WORD in (page.evaluate("window.__remoBarSaid") or []):
            back = time.monotonic() - cut_at
            break
        time.sleep(0.1)
    if back is None:
        raise RuntimeError(
            f"the page was not back within {RECONNECT_WITHIN_S} s of the cut: {page.status()}"
        )
    live.type_sign_in(args.reconnect_sign_in)
    # The copy is offered once the login's clipboard has started: Statistics
    # counts it.
    offered = wait_until(
        lambda: (
            (br.offers_sent(page.evaluate(br.CLIPBOARD_STATE_JS)) or 0) > 0
        ),
        AWAY_OFFER_WITHIN_S,
    )
    report["away"] = {
        "back_s": round(back, 1),
        "copied_meanwhile": copied,
        "offered_once_back": bool(offered),
    }
    note(
        f"back {back:.1f} s after the cut; "
        + (
            "the copy made meanwhile was offered"
            if offered
            else "nothing was offered once back"
        )
    )
    got = paste_there()
    fault = away_fault(got, AWAY_MEANWHILE, AWAY_BEFORE)
    if fault:
        report["faults"].append(fault + "; " + br.clipboard_counts(page))
    note(
        "after the cut: the guest pasted "
        + (
            "the text copied while the connection was down"
            if not fault
            else "something else"
        )
    )
    # What the page itself counted of automatic mode's steps (Statistics'
    # Clipboard): what a desktop Chrome does at a copy made during a cut, to
    # read a phone's own numbers against.
    rows = (
        (page.evaluate(br.CLIPBOARD_STATE_JS) or {}).get("groups") or {}
    ).get("Clipboard") or {}
    report["away"]["page"] = {
        key: rows.get(key)
        for key in ("This browser", "Copies heard", "Clipboard reads")
    }
    note(
        "automatic mode, by the page: "
        + "; ".join(
            f"{key} {value}" for key, value in report["away"]["page"].items()
        )
    )


def clipboard_check(args, out):
    """The `clipboard` check: the report, with `passed`."""
    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {
        "check": "clipboard",
        "server": args.server,
        "passed": False,
        "faults": [],
        "texts": 0,
    }
    live = Live(args, out, report)
    try:
        away = args.away or args.away_no_copy
        ready = live.open(
            "clipboard",
            seconds=600,
            clipboard="both",
            clipboard_auto=away,
            delay_ms=args.delay_ms,
        )
        page, stage = live.page, live.stage
        texts = ready.get("texts") or []
        report["texts"] = len(texts)
        width, height = ready["width"], ready["height"]
        field, copier = (
            (width // 4, height // 2),
            (3 * width // 4, height // 2),
        )
        if away:
            clipboard_away(args, live, report, field)
            report["passed"] = not report["faults"]
            return report

        # To the remote desktop: each text put on this browser's clipboard and
        # pasted into the scene's field with the paste chord, which Chrome's
        # paste command turns into the page's paste event, and the paste the
        # guest's field got held to the text.
        live.press(*field)
        time.sleep(1)
        for i, text in enumerate(texts):
            pasted = len(
                [e for e in stage.take() if e.get("what") == "pasted"]
            )
            br.local_clipboard(page, text)
            br.press_chord(page, ["Control"], "KeyV", ["paste"])
            if not stage.wait_for(
                lambda said, n=pasted: (
                    len([e for e in said if e.get("what") == "pasted"]) > n
                ),
                CLIPBOARD_WITHIN_S,
            ):
                report["faults"].append(
                    f"to the remote desktop, text {i}: the guest's field got no paste within "
                    f"{CLIPBOARD_WITHIN_S} s"
                )
                continue
            got = [e for e in stage.take() if e.get("what") == "pasted"][
                pasted
            ].get("text")
            fault = text_fault(
                f"to the remote desktop, text {i}",
                same_text(got),
                same_text(text),
            )
            if fault:
                report["faults"].append(fault)
            note(
                f"to the remote desktop, text {i} ({len(text)} characters): "
                + ("as sent" if not fault else "differs")
            )
            # A person's pause between two pastes.
            time.sleep(CLIPBOARD_PAUSE_S)

        # From the remote desktop: each press on the scene's right half copies
        # its next text there, and this browser's clipboard is then held to it,
        # as the page hands text on: under its default, with the control
        # characters a terminal could run taken out (core's `strip`).
        for i, text in enumerate(texts):
            sentinel = f"remo clipboard sentinel {i}"
            br.local_clipboard(page, sentinel)
            copied = len(
                [e for e in stage.take() if e.get("what") == "copied"]
            )
            live.press(*copier)
            if not stage.wait_for(
                lambda said, n=copied: (
                    len([e for e in said if e.get("what") == "copied"]) > n
                ),
                SAID_WITHIN_S,
            ):
                report["faults"].append(
                    f"from the remote desktop, text {i}: the guest did not say it copied"
                )
                continue
            said = [e for e in stage.take() if e.get("what") == "copied"][
                copied
            ]
            if not said.get("ok") or said.get("index") != i:
                report["faults"].append(
                    f"from the remote desktop, text {i}: the guest copied text {said.get('index')}, "
                    f"and its copy {'worked' if said.get('ok') else 'failed'}"
                )
                continue
            want = same_text(br.cleaned(text, "strip"))
            got = None
            deadline = time.monotonic() + CLIPBOARD_WITHIN_S
            while time.monotonic() < deadline:
                now = br.local_clipboard(page)
                if now != sentinel:
                    got = now
                    if same_text(now) == want:
                        break
                time.sleep(0.3)
            fault = text_fault(
                f"from the remote desktop, text {i}",
                None if got is None else same_text(got),
                want,
            )
            if fault:
                report["faults"].append(
                    fault
                    + (
                        ""
                        if got is not None
                        else "; " + br.clipboard_counts(page)
                    )
                )
            note(
                f"from the remote desktop, text {i} ({len(text)} characters): "
                + ("as copied" if not fault else "differs")
            )
        report["passed"] = not report["faults"] and bool(texts)
    except Exception as e:  # noqa: BLE001  # said in the report; the guest is still put back
        report["error"] = f"{type(e).__name__}: {e}"
        note(report["error"])
    finally:
        live.close()
    return report


# How long a picture is given to cross the clipboard either way: it is fetched
# on demand, encoded and decoded, which for a picture is more than for a text.
IMAGE_WITHIN_S = 20
# The harness's own picture, written to this browser's clipboard as a PNG, and
# its pixels' SHA-256 as the scene computes one (red, green, blue and alpha,
# the alpha 255): 96 x 64, every pixel computed, other than the scene's own.
# With `alter` the picture written has one pixel changed after its hash was
# taken: the check's own check, which has to fail. With `big` it is 512 x 384
# of computed noise, which no PNG compresses: about 590 kB, many slices of the
# clipboard's channel, for a picture that takes time to cross
# (`--big-picture`).
WRITE_IMAGE_JS = """
(async (alter, big) => {
  const [w, h] = big ? [512, 384] : [96, 64];
  const c = document.createElement('canvas');
  c.width = w; c.height = h;
  const g = c.getContext('2d');
  const image = g.createImageData(w, h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const i = (y * w + x) * 4;
    if (big) {
      // A hash of the pixel's place a channel (Math.imul keeps it in 32 bits).
      for (let ch = 0; ch < 3; ch++) {
        let v = Math.imul(x * 73856093 ^ y * 19349663 ^ (ch + 1) * 83492791, 2654435761);
        v ^= v >>> 15;
        image.data[i + ch] = Math.imul(v, 2246822519) >>> 24;
      }
    } else {
      image.data[i] = (x * 7 + y) & 255; image.data[i + 1] = (x * y + 11) & 255;
      image.data[i + 2] = (255 - x * 3 + y * 2) & 255;
    }
    image.data[i + 3] = 255;
  }
  const sha = [...new Uint8Array(await crypto.subtle.digest('SHA-256', image.data))]
    .map((b) => b.toString(16).padStart(2, '0')).join('');
  if (alter) image.data[(10 * w + 10) * 4] ^= 1;
  g.putImageData(image, 0, 0);
  const blob = await new Promise((resolve) => c.toBlob(resolve, 'image/png'));
  await navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })]);
  return [w, h, sha, blob.size];
})(%s, %s)
"""
# This browser's clipboard as a picture: its size and its pixels' SHA-256 as
# the scene computes one, or the types it holds where it holds no PNG. With
# `alter`, one pixel is changed before the hash: the check's own check, which
# has to fail.
READ_IMAGE_JS = """
(async (alter) => {
  const items = await navigator.clipboard.read();
  for (const item of items) {
    if (!item.types.includes('image/png')) continue;
    const bitmap = await createImageBitmap(await item.getType('image/png'),
                                           { colorSpaceConversion: 'none', premultiplyAlpha: 'none' });
    const c = document.createElement('canvas');
    c.width = bitmap.width; c.height = bitmap.height;
    const g = c.getContext('2d');
    g.drawImage(bitmap, 0, 0);
    const data = g.getImageData(0, 0, c.width, c.height).data;
    for (let i = 3; i < data.length; i += 4) data[i] = 255;
    if (alter) data[0] ^= 1;
    const sha = [...new Uint8Array(await crypto.subtle.digest('SHA-256', data))]
      .map((b) => b.toString(16).padStart(2, '0')).join('');
    return { width: c.width, height: c.height, sha };
  }
  return { types: items.flatMap((item) => item.types) };
})(%s)
"""


def images_sent(counts):
    """How many pictures the page sent, by Statistics' Clipboard rows as `clipboard_counts` says them.

    >>> images_sent('Statistics: Channel open, Images 0 in, 1 out, 0 already there, Image in / out 0 B / 24.1 KiB')
    1
    >>> images_sent('Statistics: no Clipboard section')
    0
    """
    import re

    found = re.search(r"Images (\d+) in, (\d+) out", counts)
    return int(found.group(2)) if found else 0


def images_check(args, out):
    """The `images` check: the report, with `passed`."""
    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {
        "check": "images",
        "server": args.server,
        "passed": False,
        "faults": [],
        "alter": args.alter_image,
    }
    live = Live(args, out, report)
    alter = "true" if args.alter_image else "false"
    try:
        ready = live.open(
            "images", seconds=600, clipboard="both", up_kbit=args.up_kbit
        )
        page, stage = live.page, live.stage
        if not ready.get("secure"):
            raise RuntimeError(
                "the guest's browser does not take the stage as a secure context, where the "
                "async clipboard is (the lab starts it so)"
            )
        width, height = ready["width"], ready["height"]
        field, copier = (
            (width // 4, height // 2),
            (3 * width // 4, height // 2),
        )
        big = "true" if args.big_picture else "false"

        # To the remote desktop: the harness's picture on this browser's
        # clipboard, pasted into the scene's field with the paste chord, and
        # what the guest decoded held to it pixel for pixel.
        live.press(*field)
        time.sleep(1)
        before = len(
            [
                e
                for e in stage.take()
                if str(e.get("what", "")).startswith("pasted")
            ]
        )
        w, h, sha, png_bytes = page.evaluate(
            WRITE_IMAGE_JS % (alter, big),
            await_promise=True,
            user_gesture=True,
        )
        began = time.monotonic()
        br.press_chord(page, ["Control"], "KeyV", ["paste"])
        came = stage.wait_for(
            lambda said: (
                len(
                    [
                        e
                        for e in said
                        if str(e.get("what", "")).startswith("pasted")
                    ]
                )
                > before
            ),
            IMAGE_WITHIN_S,
        )
        # How long the picture took, and whether the page found it late for
        # gnome-remote-desktop and kept its last chunk for the paste
        # (docs/design/2026-11-24-a-text-that-arrives-late.md).
        report["sent"] = {
            "png_bytes": png_bytes,
            "up_kbit": args.up_kbit,
            "crossed_s": round(time.monotonic() - began, 2),
            "arrived_late": bool(
                page.evaluate(
                    LOGS_SAY_JS
                    % json.dumps("longer than gnome-remote-desktop waits")
                )
            ),
        }
        note(
            f"to the remote desktop: a PNG of {png_bytes} bytes, {report['sent']}"
        )
        if not came:
            report["faults"].append(
                f"to the remote desktop: the guest's field got no paste within {IMAGE_WITHIN_S} s; "
                + br.clipboard_counts(page)
            )
        else:
            got = [
                e
                for e in stage.take()
                if str(e.get("what", "")).startswith("pasted")
            ][before]
            report["to_remote"] = {
                k: got.get(k)
                for k in ("what", "type", "width", "height", "types", "error")
            }
            sent_images = images_sent(br.clipboard_counts(page))
            if args.guest_reads_no_bmp:
                # Told (SC-29): the server gives the guest the picture as BMP
                # alone, which the guest's browser does not paste. Held: the
                # page sent it, and the paste came empty.
                note(
                    f"to the remote desktop: the page sent {sent_images} picture(s); the guest's paste got "
                    f"{got.get('what')} (--guest-reads-no-bmp)"
                )
                if not sent_images:
                    report["faults"].append(
                        "to the remote desktop: the page sent no picture; "
                        + br.clipboard_counts(page)
                    )
                elif got.get("what") != "pasted-nothing":
                    report["faults"].append(
                        f"to the remote desktop: the guest got {got.get('what')} where it was told "
                        "its browser pastes no BMP: tell the check no more"
                    )
            elif got.get("what") != "pasted-image" or got.get("error"):
                report["faults"].append(
                    f"to the remote desktop: the guest got {got.get('what')} "
                    f"({got.get('types') or got.get('type')}{', ' + got['error'] if got.get('error') else ''}), "
                    "where a picture was pasted"
                )
            elif (got.get("width"), got.get("height"), got.get("sha")) != (
                w,
                h,
                sha,
            ):
                report["faults"].append(
                    f"to the remote desktop: the guest got a {got.get('type')} of "
                    f"{got.get('width')} x {got.get('height')} whose pixels are not the {w} x {h} "
                    "picture pasted"
                )
            note(
                "to the remote desktop: "
                + (
                    "the picture, pixel for pixel"
                    if len(report["faults"]) == 0
                    else "differs"
                )
            )
        time.sleep(CLIPBOARD_PAUSE_S)

        # From the remote desktop: a press on the scene's right half copies its
        # picture there, and this browser's clipboard is then held to it, as
        # the page hands a picture on: written by the page under the activation
        # of the press, as a PNG.
        faults_before = len(report["faults"])
        br.local_clipboard(page, "remo images sentinel")
        copied = len(
            [e for e in stage.take() if e.get("what") == "copied-image"]
        )
        live.press(*copier)
        if not stage.wait_for(
            lambda said: (
                len([e for e in said if e.get("what") == "copied-image"])
                > copied
            ),
            SAID_WITHIN_S,
        ):
            report["faults"].append(
                "from the remote desktop: the guest did not say it copied its picture"
            )
        else:
            said = [
                e for e in stage.take() if e.get("what") == "copied-image"
            ][copied]
            if not said.get("ok"):
                report["faults"].append(
                    f"from the remote desktop: the guest could not copy its picture: {said.get('error')}"
                )
            else:
                got = None
                deadline = time.monotonic() + IMAGE_WITHIN_S
                while time.monotonic() < deadline:
                    got = page.evaluate(
                        READ_IMAGE_JS % alter,
                        await_promise=True,
                        user_gesture=True,
                    )
                    if got.get("sha"):
                        break
                    time.sleep(0.5)
                report["from_remote"] = {
                    k: (got or {}).get(k) for k in ("width", "height", "types")
                }
                if not got or not got.get("sha"):
                    report["faults"].append(
                        "from the remote desktop: this browser's clipboard got no picture within "
                        f"{IMAGE_WITHIN_S} s (it holds {(got or {}).get('types')}); "
                        + br.clipboard_counts(page)
                    )
                elif (got["width"], got["height"], got["sha"]) != (
                    said["width"],
                    said["height"],
                    said["sha"],
                ):
                    report["faults"].append(
                        f"from the remote desktop: this browser's clipboard holds a picture of "
                        f"{got['width']} x {got['height']} whose pixels are not the guest's "
                        f"{said['width']} x {said['height']}"
                    )
        note(
            "from the remote desktop: "
            + (
                "the picture, pixel for pixel"
                if len(report["faults"]) == faults_before
                else "differs"
            )
        )
        report["passed"] = not report["faults"]
    except Exception as e:  # noqa: BLE001  # said in the report; the guest is still put back
        report["error"] = f"{type(e).__name__}: {e}"
        note(report["error"])
    finally:
        live.close()
    return report


# How long files are given to cross either way: a range at a time, 1 MiB each.
FILES_WITHIN_S = 60


# The files the `files` check sends, each its name and its bytes, every byte
# computed from where it is: one small, one past the page's range of 1 MiB, so
# a file crosses in more than one range.
def files_to_send():
    """(name, bytes) of each file the check drops on the page.

    >>> [(name, len(data)) for name, data in files_to_send()]
    [('remo-small.txt', 2048), ('remo-large.bin', 1572864)]
    >>> files_to_send()[1][1][:4]
    b'\\x07&Ed'
    """
    small = bytes((k * 7 + 32) % 95 + 32 for k in range(2048))
    large = bytes((k * 31 + 7) % 256 for k in range(1536 * 1024))
    return [("remo-small.txt", small), ("remo-large.bin", large)]


def bytes_sent(counts):
    """The bytes the page sent the remote clipboard, by Statistics' Clipboard rows as
    `clipboard_counts` says them (`In / out 0 B / 1.5 MiB`), or None where they say none.

    >>> bytes_sent('Texts in 0, In / out 0 B / 1.5 MiB, Images 0 in'), bytes_sent('In / out 0 B / 2.0 KiB')
    (1572864, 2048)
    >>> bytes_sent('no Clipboard section') is None
    True
    """
    import re

    found = re.search(
        r"In / out [0-9.]+ [KMG]?i?B / ([0-9.]+) ([KMG]?)i?B", counts
    )
    if not found:
        return None
    return int(
        float(found.group(1))
        * {"": 1, "K": 1024, "M": 1024**2, "G": 1024**3}[found.group(2)]
    )


def guest_file_lines(text):
    """(name, size, sha256) of each `name|size|SHA256` line a guest's reading of its clipboard says.

    >>> guest_file_lines('remo-small.txt|2048|AB12\\r\\nnoise\\nremo-large.bin|1572864|CD34\\n')
    [('remo-small.txt', '2048', 'AB12'), ('remo-large.bin', '1572864', 'CD34')]
    """
    out = []
    for line in text.splitlines():
        parts = line.strip().split("|")
        if len(parts) == 3 and parts[1].isdigit():
            out.append(tuple(parts))
    return out


def saved_faults(saved, sent):
    """What is wrong with `saved`, the file a Save of the page wrote, against `sent`, (name, bytes)
    of each file copied: one file is itself, several are one zip of them all.

    >>> import tempfile, zipfile
    >>> d = tempfile.mkdtemp()
    >>> with zipfile.ZipFile(d + '/a.zip', 'w') as z:
    ...     z.writestr('one.txt', b'abc'); z.writestr('two.bin', b'xyz')
    >>> saved_faults(d + '/a.zip', [('one.txt', b'abc'), ('two.bin', b'xyz')])
    []
    >>> saved_faults(d + '/a.zip', [('one.txt', b'abc'), ('two.bin', b'xyy')])
    ['from the remote desktop: two.bin was saved as 3 bytes that are not the 3 copied']
    >>> saved_faults(None, [('one.txt', b'abc')])
    ['from the remote desktop: Save wrote no file']
    """
    import zipfile

    if not saved:
        return ["from the remote desktop: Save wrote no file"]
    if len(sent) == 1:
        with open(saved, "rb") as f:
            have = {sent[0][0]: f.read()}
    elif zipfile.is_zipfile(saved):
        with zipfile.ZipFile(saved) as z:
            have = {
                os.path.basename(n): z.read(n)
                for n in z.namelist()
                if not n.endswith("/")
            }
    else:
        return [
            f"from the remote desktop: Save wrote {os.path.basename(saved)}, no zip of the {len(sent)} files"
        ]
    faults = []
    for name, data in sent:
        if name not in have:
            faults.append(
                f"from the remote desktop: {name} is not among what was saved ({sorted(have)})"
            )
        elif have[name] != data:
            faults.append(
                f"from the remote desktop: {name} was saved as {len(have[name])} bytes that are not "
                f"the {len(data)} copied"
            )
    return faults


def files_check(args, out):
    """The `files` check: the report, with `passed`."""
    import hashlib

    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {
        "check": "files",
        "server": args.server,
        "passed": False,
        "faults": [],
    }
    live = Live(args, out, report)
    try:
        ready = live.open("images", seconds=600, clipboard="both")
        page, stage = live.page, live.stage
        if not ready.get("secure"):
            raise RuntimeError(
                "the guest's browser does not take the stage as a secure context, where "
                "SubtleCrypto is (the lab starts it so)"
            )
        width, height = ready["width"], ready["height"]
        field = (width // 4, height // 2)

        # To the remote desktop: files dropped on the page, as a person drags
        # them in from a folder. The page offers them and, once the server has
        # taken the offer, pastes them into the window last pressed, the
        # scene's field, which says each file it got.
        sent = files_to_send()
        # What the files are held to: as sent, or with `--alter-file` the small
        # one a byte longer, the check's own check, which has to fail both
        # ways.
        expected = [
            (name, data + (b"!" if args.alter_file and i == 0 else b""))
            for i, (name, data) in enumerate(sent)
        ]
        paths = []
        for name, data in sent:
            path = os.path.join(live.scratch, name)
            with open(path, "wb") as f:
                f.write(data)
            paths.append(path)
        live.press(*field)
        time.sleep(1)
        before = len(
            [
                e
                for e in stage.take()
                if str(e.get("what", "")).startswith("pasted")
            ]
        )
        rect, size = page.canvas_rect(), page.canvas_size()
        cx = rect["x"] + (field[0] + 0.5) * rect["w"] / size["w"]
        cy = rect["y"] + (field[1] + 0.5) * rect["h"] / size["h"]
        drag = {"items": [], "files": paths, "dragOperationsMask": 1}
        for kind in ("dragEnter", "dragOver", "drop"):
            page.call(
                "Input.dispatchDragEvent",
                {"type": kind, "x": cx, "y": cy, "data": drag},
            )
            time.sleep(0.1)
        want = {
            name: (len(data), hashlib.sha256(data).hexdigest())
            for name, data in expected
        }
        if args.guest_read:
            # The guest's own clipboard, read in its session by a command of
            # the lab's: each file's name, size and SHA-256, Windows fetching
            # the bytes from the page as it hands them over. What the scene's
            # field got of the page's paste is said beside it, the guest's
            # browser's.
            stage.wait_for(
                lambda said: (
                    len(
                        [
                            e
                            for e in said
                            if str(e.get("what", "")).startswith("pasted")
                        ]
                    )
                    > before
                ),
                CLIPBOARD_WITHIN_S,
            )
            pasted = [
                e
                for e in stage.take()
                if str(e.get("what", "")).startswith("pasted")
            ][before:]
            report["guest_paste"] = [
                {k: e.get(k) for k in ("what", "name", "size", "types")}
                for e in pasted
            ]
            reading = subprocess.run(
                args.guest_read,
                shell=True,
                capture_output=True,
                text=True,
                timeout=FILES_WITHIN_S * 2,
            )
            report["guest_read"] = reading.stdout.strip().splitlines()[-8:]
            got = [
                {
                    "what": "pasted-file",
                    "name": n,
                    "size": int(s),
                    "sha": h.lower(),
                }
                for n, s, h in guest_file_lines(reading.stdout)
            ]
            for n, _, why in guest_file_lines(reading.stdout):
                if n == "error":
                    report["faults"].append(
                        f"to the remote desktop: the guest could not read its clipboard: {why}"
                    )
            if reading.returncode != 0 and not got:
                report["faults"].append(
                    "to the remote desktop: the guest read no files off its clipboard: "
                    f"{reading.stdout.strip().splitlines()[-1:]}"
                )
        else:
            stage.wait_for(
                lambda said: (
                    len(
                        [
                            e
                            for e in said
                            if str(e.get("what", "")).startswith("pasted")
                        ]
                    )
                    >= before + len(sent)
                ),
                FILES_WITHIN_S,
            )
            got = [
                e
                for e in stage.take()
                if str(e.get("what", "")).startswith("pasted")
            ][before:]
        report["to_remote"] = [
            {k: e.get(k) for k in ("what", "name", "size", "type", "types")}
            for e in got
        ]
        have = {
            e.get("name"): (e.get("size"), e.get("sha"))
            for e in got
            if e.get("what") == "pasted-file"
        }
        # A guest that names and sizes the files but cannot read their bytes
        # back (SC-30) is held to those, and the page to having sent every byte
        # of them.
        unread = [name for name, (_, sha) in have.items() if sha == "-"]
        if unread:
            sent_bytes = bytes_sent(br.clipboard_counts(page))
            total = sum(len(data) for _, data in sent)
            report["content_unread"] = {
                "files": unread,
                "page_sent_bytes": sent_bytes,
                "of": total,
            }
            note(
                f"to the remote desktop: the guest names and sizes {unread} but reads no content back; the page "
                f"sent {sent_bytes} bytes of the {total} (SC-30)"
            )
            # Statistics says sizes to one decimal (formatBytes): 1574912 bytes
            # read as 1.5 MiB.
            if sent_bytes is not None and sent_bytes < total * 0.95:
                report["faults"].append(
                    f"to the remote desktop: the page sent {sent_bytes} bytes of the files' {total}"
                )
            have = {
                name: (
                    size,
                    want[name][1] if sha == "-" and name in want else sha,
                )
                for name, (size, sha) in have.items()
            }
        for name, (n, sha) in want.items():
            if name not in have:
                report["faults"].append(
                    f"to the remote desktop: the guest's field got no {name} "
                    f"(it said {[(e.get('what'), e.get('name') or e.get('types')) for e in got]}); "
                    + br.clipboard_counts(page)
                )
            elif have[name] != (n, sha):
                report["faults"].append(
                    f"to the remote desktop: {name} reached the guest as {have[name][0]} bytes "
                    f"that are not the {n} sent"
                )
        note(
            "to the remote desktop: "
            + (
                "differs"
                if report["faults"]
                else "every file by name and size, its bytes all sent"
                if unread
                else "every file, byte for byte"
            )
        )

        # From the remote desktop: the same files copied there in the guest's
        # own session by a command of the lab's (`--guest-copy`), the page told
        # of them, brought here when its clipboard box opens and saved, as a
        # person does: what is saved, several files as one zip (Bundle several
        # files into one, on by default), held to them byte for byte.
        if args.guest_copy:
            faults_before = len(report["faults"])
            report["from_remote"] = from_remote = {}
            downloads = os.path.join(live.scratch, "downloads")
            os.makedirs(downloads, exist_ok=True)
            live.cdp.call(
                "Browser.setDownloadBehavior",
                {"behavior": "allow", "downloadPath": downloads},
            )
            time.sleep(CLIPBOARD_PAUSE_S)
            copying = subprocess.Popen(
                args.guest_copy,
                shell=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
            )
            # Core fetches a remote copy only when it follows the person's own
            # key or button within 2 s (copy intent, MS-RDPECLIP's list
            # answered at once otherwise): presses on the scene's field go on
            # while the guest copies, as a person's click in a folder would.
            came = False
            deadline = time.monotonic() + FILES_WITHIN_S
            while time.monotonic() < deadline and not came:
                live.press(*field)
                time.sleep(0.5)
                came = page.evaluate(
                    "document.getElementById('clipboardMarker').dataset.files === 'waiting'"
                )
            said = (
                copying.communicate(timeout=FILES_WITHIN_S)[0]
                .strip()
                .splitlines()
            )
            from_remote["guest_said"] = said[-1:] if said else []
            if copying.returncode != 0:
                report["faults"].append(
                    f"from the remote desktop: the guest could not copy the files: {said[-3:]}"
                )
            elif not came:
                report["faults"].append(
                    "from the remote desktop: the page was told of no copy of files within "
                    f"{FILES_WITHIN_S} s; " + br.clipboard_counts(page)
                )
            else:
                page.evaluate(
                    "document.getElementById('clipboardMarker').click()",
                    user_gesture=True,
                )
                whole = False
                deadline = time.monotonic() + FILES_WITHIN_S
                while time.monotonic() < deadline and not whole:
                    time.sleep(0.5)
                    whole = page.evaluate(
                        "!document.getElementById('barFilesRow').hidden"
                    )
                from_remote["name"] = page.evaluate(
                    "document.getElementById('barFilesName').textContent"
                )
                if not whole:
                    report["faults"].append(
                        f"from the remote desktop: the files were not brought here within "
                        f"{FILES_WITHIN_S} s; " + br.clipboard_counts(page)
                    )
                else:
                    page.evaluate(
                        "document.getElementById('barFilesSave').click()",
                        user_gesture=True,
                    )
                    saved = None
                    deadline = time.monotonic() + FILES_WITHIN_S
                    while time.monotonic() < deadline and saved is None:
                        time.sleep(0.5)
                        done = [
                            n
                            for n in os.listdir(downloads)
                            if not n.endswith(".crdownload")
                        ]
                        busy = [
                            n
                            for n in os.listdir(downloads)
                            if n.endswith(".crdownload")
                        ]
                        if done and not busy:
                            saved = os.path.join(downloads, done[0])
                    from_remote["saved"] = (
                        os.path.basename(saved) if saved else None
                    )
                    report["faults"] += saved_faults(saved, expected)
            note(
                "from the remote desktop: "
                + (
                    "every file, byte for byte"
                    if len(report["faults"]) == faults_before
                    else "differs"
                )
            )
        report["passed"] = not report["faults"]
    except Exception as e:  # noqa: BLE001  # said in the report; the guest is still put back
        report["error"] = f"{type(e).__name__}: {e}"
        note(report["error"])
    finally:
        live.close()
    return report


# What a key or a press may cost to see, at 95 in 100 (the suite's design, 6),
# and how they are spaced: far enough apart that each one's picture has come
# before the next.
LATENCY_BUDGET_MS = 100
LATENCY_KEYS, LATENCY_PRESSES, LATENCY_GAP_S = 30, 20, 0.4
# When the page got each key and press, on the clock the clock strip's reader
# keeps (Date.now()), heard first, in the capture phase of the page's window,
# where the page's own handlers come after.
INPUTS_JS = """
(() => {
  const got = window.__remoInputs = [];
  const heard = (e) => { if (e.isTrusted && !e.repeat) got.push([Date.now(), e.type]); };
  addEventListener('keydown', heard, true);
  addEventListener('pointerdown', heard, true);
  return true;
})()
"""


def input_lags(inputs, shown, first=0):
    """The time from each input to the first time the page showed the count it made, in ms: the
    k-th input makes count k + `first` (the count before it). `inputs` is when each came, in
    order; `shown` is (when, count) as the page's canvas first showed each. None for one never
    shown.

    >>> input_lags([1000, 2000, 3000], [(990, 4), (1040, 5), (2055, 6), (3200, 8)], first=4)
    [40, 55, 200]
    >>> input_lags([1000], [(990, 0)], first=0)
    [None]
    """
    lags = []
    for k, at in enumerate(inputs, start=1):
        want = first + k
        seen = next(
            (
                when
                for when, count in shown
                if when >= at and (count - want) % 65536 < 32768
            ),
            None,
        )
        lags.append(None if seen is None else round(seen - at, 1))
    return lags


def across_stall(inputs, lags, stall):
    """Each input's time to its picture with a stall of the path taken in: `inputs` is when each
    came and `lags` their times as `input_lags` gives them, `stall` (began, ended) on the same
    clock, or None. A picture shown after the stall began was held by the path, not the page, so
    it is timed from when the stall ended, or from its input where that came later: what is left
    is what the page took once the path was back, a backlog it drained slowly included.

    >>> across_stall([1000, 1950, 2600, 4000], [30, 1100, 600, 40], (2000, 3000))
    [30, 50, 200, 40]
    >>> across_stall([1000], [None], (2000, 3000))
    [None]
    >>> across_stall([1000, 2500], [30, 600], None)
    [30, 600]
    """
    if not stall:
        return list(lags)
    out = []
    for at, lag in zip(inputs, lags):
        if lag is None or at + lag <= stall[0]:
            out.append(lag)
        else:
            out.append(round(at + lag - max(at, stall[1]), 1))
    return out


def latency_check(args, out):
    """The `latency` check: the report, with `passed`."""
    import replay  # beside this file: the clock strip's reader and the percentiles

    os.makedirs(out, mode=0o700, exist_ok=True)
    # A path's delay the check is told of is the path's to spend: the round
    # trip it adds is added to the budget, so what is held to the budget is
    # still what remo adds (the suite's design, 26).
    budget = LATENCY_BUDGET_MS + (
        2 * args.delay_ms if args.delay_in_budget else 0
    )
    report = {
        "check": "latency",
        "server": args.server,
        "passed": False,
        "faults": [],
        "budget_ms": budget,
        "delay_ms": args.delay_ms,
        "delay_in_budget": args.delay_in_budget,
        "stall_ms": args.stall_ms,
        "stall_untold": args.stall_untold,
    }
    live = Live(args, out, report)
    try:
        ready = live.open(
            "echo",
            seconds=600,
            delay_ms=args.delay_ms,
            stalls=bool(args.stall_ms),
        )
        page = live.page
        clock = ready.get("clock")
        if not clock:
            raise RuntimeError("the scene said no place for its clock")
        width, height = ready["width"], ready["height"]
        page.evaluate(replay.CLOCK_JS % json.dumps(clock))
        # A first press gives the scene the keyboard; its count is where the
        # timing starts from.
        live.press(width // 2, height // 2)
        time.sleep(1.5)
        samples = page.evaluate("window.__remoClock.samples") or []
        if not samples:
            raise RuntimeError(
                "the page shows no clock strip where the scene said it is"
            )
        first = samples[-1][1]
        page.evaluate(INPUTS_JS)
        for _ in range(LATENCY_KEYS):
            br.key_event(page, "keyDown", "KeyA", "a", 65, "a")
            time.sleep(0.04)
            br.key_event(page, "keyUp", "KeyA", "a", 65)
            time.sleep(LATENCY_GAP_S)
        stall = None
        for i in range(LATENCY_PRESSES):
            # The path stops halfway through the presses, and the presses go on
            # through it.
            if args.stall_ms and i == LATENCY_PRESSES // 2:
                stall = live.stall(args.stall_ms)
                note(f"the path stalls for {args.stall_ms:g} ms")
            live.press(
                width // 3 + (i * 37) % (width // 3),
                height // 3 + (i * 53) % (height // 3),
            )
            time.sleep(LATENCY_GAP_S)
        time.sleep(1)
        seen = page.evaluate(
            "(window.__remoClock.stop = true, window.__remoClock)"
        )
        inputs = [at for at, _ in page.evaluate("window.__remoInputs") or []]
        shown_lags = input_lags(
            inputs, [(when, count) for when, count in seen["samples"]], first
        )
        # Told of the stall, the check times what it held from its end; untold,
        # from each input, which a stall longer than the budget has to fail.
        lags = (
            shown_lags
            if args.stall_untold
            else across_stall(inputs, shown_lags, stall)
        )
        if stall:
            report["stall"] = {
                "began": stall[0],
                "ended": stall[1],
                "held": sum(
                    1
                    for at, lag in zip(inputs, shown_lags)
                    if lag is not None
                    and at < stall[1]
                    and at + lag > stall[0]
                ),
            }
        timed = [t for t in lags if t is not None]
        keys, presses = lags[:LATENCY_KEYS], lags[LATENCY_KEYS:]
        report.update(
            {
                "inputs": len(inputs),
                "never_shown": len(lags) - len(timed),
                "p50_ms": replay.percentile(timed, 50),
                "p95_ms": replay.percentile(timed, 95),
                "max_ms": max(timed, default=None),
                "keys_p95_ms": replay.percentile(
                    [t for t in keys if t is not None], 95
                ),
                "presses_p95_ms": replay.percentile(
                    [t for t in presses if t is not None], 95
                ),
            }
        )
        with open(os.path.join(out, "latency.json"), "w") as f:
            json.dump(
                {
                    "inputs": inputs,
                    "shown": seen["samples"],
                    "lags": lags,
                    "shown_lags": shown_lags,
                    "first": first,
                    "stall": stall,
                },
                f,
            )
        if len(inputs) != LATENCY_KEYS + LATENCY_PRESSES:
            report["faults"].append(
                f"the page heard {len(inputs)} of the {LATENCY_KEYS + LATENCY_PRESSES} keys and presses"
            )
        if report["never_shown"]:
            report["faults"].append(
                f"{report['never_shown']} keys and presses never showed their count"
            )
        if timed and report["p95_ms"] > budget:
            report["faults"].append(
                f"95 in 100 shown after {report['p95_ms']} ms, over the budget of {budget:g}"
            )
        report["passed"] = not report["faults"] and bool(timed)
    except Exception as e:  # noqa: BLE001  # said in the report; the guest is still put back
        report["error"] = f"{type(e).__name__}: {e}"
        note(report["error"])
    finally:
        live.close()
    return report


# How long the connection is cut, and how long the page is given to be back:
# its attempts come 1, 2 and 5 s apart (static/input.mjs, RECONNECT_DELAYS_MS),
# and a Windows guest's session is handed back a moment after its sign-in.
RECONNECT_DOWN_S = 3
RECONNECT_WITHIN_S = 60
# `--wake` (docs/design/2026-12-20-a-wake-check.md): how long the page is told
# it is hidden after the downlink of its open connection stops, how long that
# stays stopped (a server's retransmission backoff reaches two minutes), and
# how soon after the page is shown it has to be back: the wake check's 3 s, the
# reconnect's first delay of 1 s and a sign-in, with room. The build before
# the wake check takes the watch's 20 s, and has to fail.
WAKE_HIDDEN_S = 5
WAKE_STALL_S = 120
WAKE_BACK_S = 10
# What the page's bar says once a lost session is back (static/index.html, its
# sayOnBar).
RECONNECTED_WORD = "Reconnected"
# Every text the bar's live region is given, kept as it comes: a word said is
# soon replaced by the next, faster than a reader's poll.
BAR_SAID_JS = """
(() => {
  const el = document.getElementById('sessionStatus');
  window.__remoBarSaid = [];
  new MutationObserver(() => window.__remoBarSaid.push(el.textContent))
    .observe(el, { childList: true, characterData: true, subtree: true });
  return true;
})()
"""


# The page told it is hidden, or shown again: `document.hidden` and
# `visibilityState` answered by the harness and the event fired, which is all
# the page reads of it. Chrome's own slowing of a hidden page's timers is not
# in it. `offline` makes the browser say it is offline too, under which a
# hidden page holds its reconnect: `--hidden-offline`, the check's own check.
HIDE_PAGE_JS = """
((offline) => {
  Object.defineProperty(document, 'hidden', { configurable: true, get: () => true });
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'hidden' });
  if (offline) Object.defineProperty(navigator, 'onLine', { configurable: true, get: () => false });
  document.dispatchEvent(new Event('visibilitychange'));
})(%s)
"""
SHOW_PAGE_JS = """
(() => {
  delete document.hidden; delete document.visibilityState; delete navigator.onLine;
  document.dispatchEvent(new Event('visibilitychange'));
})()
"""


def reconnect_check(args, out):
    """The `reconnect` check: the report, with `passed`."""
    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {
        "check": "reconnect",
        "server": args.server,
        "passed": False,
        "faults": [],
    }
    live = Live(args, out, report)

    def pointer_events(said):
        return [
            e
            for e in said
            if e.get("what") == "pointer" and e.get("type") != "dblclick"
        ]

    def presses_at(points):
        before = len(pointer_events(live.stage.take()))
        for x, y, button in points:
            live.press(x, y, button)
            time.sleep(0.2)
        live.stage.wait_for(
            lambda said: len(pointer_events(said)) >= before + 2 * len(points),
            SAID_WITHIN_S,
        )
        return press_faults(
            points,
            [
                {"what": "pointer", **e}
                for e in pointer_events(live.stage.take())[before:]
            ],
        )

    try:
        ready = live.open("input", seconds=600, front_stalls=args.wake)
        page, stage = live.page, live.stage
        width, height = ready["width"], ready["height"]
        before = [
            (width // 5, height // 3, "left"),
            (width // 2, height // 2, "right"),
            (4 * width // 5, 2 * height // 3, "middle"),
        ]
        after = [
            (width // 3, 3 * height // 4, "left"),
            (2 * width // 3, height // 4, "middle"),
        ]
        report["faults"] += [
            f"before the cut, {f}" for f in presses_at(before)
        ]
        readies = len([e for e in stage.take() if e.get("what") == "ready"])

        page.evaluate(BAR_SAID_JS)
        if args.wake:
            # A wake (docs/design/2026-12-20-a-wake-check.md): the page hidden
            # while the downlink of its open connection stops, as a sleeping
            # computer's does with its server in retransmission backoff, and
            # then shown. It has to be back by itself, on a new connection,
            # within WAKE_BACK_S of being shown.
            page.evaluate(HIDE_PAGE_JS % "false")
            live.stall_down(WAKE_STALL_S * 1000)
            time.sleep(WAKE_HIDDEN_S)
            page.evaluate(SHOW_PAGE_JS)
            shown_at = time.monotonic()
            back = None
            while time.monotonic() - shown_at < RECONNECT_WITHIN_S:
                if RECONNECTED_WORD in (
                    page.evaluate("window.__remoBarSaid") or []
                ):
                    back = time.monotonic() - shown_at
                    break
                time.sleep(0.1)
            if back is None:
                raise RuntimeError(
                    f"the page was not back within {RECONNECT_WITHIN_S} s of being shown: "
                    f"{page.status()}"
                )
            report["wake"] = {
                "back_s": round(back, 1),
                "within_s": WAKE_BACK_S,
                "stalled_s": WAKE_STALL_S,
                "hidden_s": WAKE_HIDDEN_S,
            }
            note(
                f"back {back:.1f} s after the page was shown, its connection's downlink stopped "
                f"{WAKE_HIDDEN_S} s before"
            )
            if back > WAKE_BACK_S:
                report["faults"].append(
                    f"back {back:.1f} s after the page was shown, past the {WAKE_BACK_S} s a wake "
                    "may take"
                )
        hidden = False
        if not args.wake:
            # The cut, and the page back by itself. With `--hidden`, behind
            # another tab the while.
            hidden = args.hidden or args.hidden_offline
            if hidden:
                page.evaluate(
                    HIDE_PAGE_JS % ("true" if args.hidden_offline else "false")
                )
                report["hidden"] = {"offline": bool(args.hidden_offline)}
            cut_at = time.monotonic()
            if args.kill_scene and args.stop:
                # The check's own check: the scene closed while the connection
                # is down, so what comes back is not what was left. The check
                # has to fail by it.
                subprocess.run(args.stop, shell=True, check=False)
            live.cut(RECONNECT_DOWN_S)
            back = None
            while time.monotonic() - cut_at < RECONNECT_WITHIN_S:
                if RECONNECTED_WORD in (
                    page.evaluate("window.__remoBarSaid") or []
                ):
                    back = time.monotonic() - cut_at
                    break
                time.sleep(0.1)
            if back is None:
                raise RuntimeError(
                    f"the page was not back within {RECONNECT_WITHIN_S} s of the cut"
                    + (", hidden the while" if hidden else "")
                    + f": {page.status()}"
                )
            report["back_s"] = round(back, 1)
            note(
                f"back {back:.1f} s after the cut, the connection {RECONNECT_DOWN_S} s down"
                + (", the page hidden the while" if hidden else "")
            )
            if hidden:
                page.evaluate(SHOW_PAGE_JS)
        # A server that signs a client in at a window of its own asks again.
        live.type_sign_in(args.reconnect_sign_in)

        # The same session: the scene did not start again, and its marks are
        # still where they were.
        time.sleep(2)
        if (
            len([e for e in stage.take() if e.get("what") == "ready"])
            != readies
        ):
            report["faults"].append(
                "the guest's scene started again: the session came back as a new one"
            )
        report["faults"] += [
            f"after the cut, {f}"
            for f in mark_faults(page, before, width, height)
        ]
        # And input lands where it is made.
        report["faults"] += [f"after the cut, {f}" for f in presses_at(after)]
        time.sleep(1.5)
        report["faults"] += [
            f"after the cut, {f}"
            for f in mark_faults(page, after, width, height)
        ]
        report["passed"] = not report["faults"]
    except Exception as e:  # noqa: BLE001  # said in the report; the guest is still put back
        report["error"] = f"{type(e).__name__}: {e}"
        note(report["error"])
    finally:
        live.close()
    return report


# The page's canvas has to stand unchanged this long before the guest's
# screenshot is taken, and again after it, and be the same picture both times:
# a server refining a picture it sent in passes is not done before, and a
# notice that raised Windows 10's taskbar came between.
SHOT_QUIET_S = 3
SHOT_QUIET_WITHIN_S = 45
SHOT_ATTEMPTS = 3
# What --alter-shot does to the page's canvas on its way to the comparison: the
# check's own check, each of which has to fail.
SHOT_FAULTS = ("shift", "colour", "stale", "pixel")


def quiet_canvas(page, quiet_s, within_s):
    """Wait for the page's canvas to stand unchanged for `quiet_s`: whether it did within
    `within_s`."""
    import replay  # beside this file: the replay's readers of the canvas

    start = time.monotonic()
    last, since = None, start
    while time.monotonic() - start < within_s:
        now = page.evaluate(replay.HASH_JS, await_promise=True)
        if now != last:
            last, since = now, time.monotonic()
        elif time.monotonic() - since >= quiet_s:
            return True
        time.sleep(0.1)
    return False


def as_601(rgb):
    """A colour as a decoder that took BT.709's YCbCr for BT.601's draws it: colours off by the
    matrix, the fault SC-19's colour description mended.

    >>> as_601((230, 30, 40)), as_601((128, 128, 128))
    ((213, 8, 41), (128, 128, 128))
    """
    r, g, b = rgb
    y = 0.2126 * r + 0.7152 * g + 0.0722 * b
    cb, cr = (b - y) / 1.8556, (r - y) / 1.5748
    return tuple(
        max(0, min(255, round(v)))
        for v in (
            y + 1.402 * cr,
            y - 0.344136 * cb - 0.714136 * cr,
            y + 1.772 * cb,
        )
    )


def altered(rgb, width, height, fault):
    """`rgb`, three bytes a pixel, with `fault` (SHOT_FAULTS) done to it: moved a pixel to the
    right, its colours read through the wrong matrix, a block of 32 pixels in the `picture`
    scene's noise left from another place of it, or one pixel of its white margin made black.

    >>> w, h = 4, 2
    >>> rgb = bytes(range(24))
    >>> altered(rgb, w, h, 'shift')[:12] == rgb[:3] + rgb[:9]
    True
    >>> altered(bytes([255] * 12 * 12 * 3), 12, 12, 'pixel').count(0)
    3
    """
    out = bytearray(rgb)
    stride = width * 3
    if fault == "shift":
        for y in range(height):
            row = rgb[y * stride : (y + 1) * stride]
            out[y * stride : (y + 1) * stride] = row[:3] + row[:-3]
    elif fault == "colour":
        for i in range(0, len(rgb), 3):
            out[i : i + 3] = bytes(as_601(rgb[i : i + 3]))
    elif fault == "stale":
        # The scene's noise fills its bottom-left quarter, 8 pixels in.
        x0, y0, dx, dy = width // 8, height * 5 // 8, width // 8, height // 8
        for y in range(y0, y0 + 32):
            at, src = (y * width + x0) * 3, ((y + dy) * width + x0 + dx) * 3
            out[at : at + 96] = rgb[src : src + 96]
    elif fault == "pixel":
        at = (4 * width + 4) * 3
        out[at : at + 3] = bytes(255 - v for v in rgb[at : at + 3])
    return bytes(out)


SHOT_KINDS = {
    "pixel": "pixels more than {} levels from the guest's screen",
    "block": "blocks of 16 pixels whose luma is more than a mean of {} levels off",
    "bias": "tiles of 64 pixels whose colour is more than a mean of {} levels off one way",
    "shift": "tiles of 64 pixels that fit the guest's screen better moved a pixel",
}


def screen_faults(lines, reach):
    """The comparison's fault lines (`picture_compare --screen`) as faults a kind each: how many,
    and the first.

    >>> screen_faults(['pixel 127 319 255', 'pixel 319 319 255'], {'pixel': 128})
    ["2 pixels more than 128 levels from the guest's screen, the first at (127, 319): 255"]
    >>> screen_faults(['shift 64 0 1 0 8.10 0.70'], {})
    ["1 tiles of 64 pixels that fit the guest's screen better moved a pixel, the first at (64, 0): moved (1, 0), a mean of 8.10 levels of luma off in place and 0.70 moved"]
    >>> screen_faults([], {})
    []
    """
    out = []
    for kind, words in SHOT_KINDS.items():
        found = [line.split() for line in lines if line.split()[0] == kind]
        if not found:
            continue
        first = found[0]
        at = f"({first[1]}, {first[2]})"
        detail = {
            "pixel": lambda f: f[3],
            "block": lambda f: f"a mean of {f[3]}",
            "bias": lambda f: f"{'red green blue'.split()[int(f[3])]} {f[4]}",
            "shift": lambda f: (
                f"moved ({f[3]}, {f[4]}), a mean of {f[5]} levels of luma off in place and "
                f"{f[6]} moved"
            ),
        }[kind](first)
        out.append(
            f"{len(found)} {words.format(reach.get(kind))}, the first at {at}: {detail}"
        )
    return out


# The reach the comparison holds the canvas to, as CLAUDE.md and the design
# (29) have it.
SHOT_REACH = {"pixel": 128, "block": 12, "bias": 6}


def shot_check(args, out):
    """The `shot` check: the report, with `passed`."""
    import replay  # beside this file: the replay's readers and writers of pictures

    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {
        "check": "shot",
        "server": args.server,
        "scale": args.scale,
        "scene": args.scene,
        "alter": args.alter_shot,
        "passed": False,
        "faults": [],
    }
    live = Live(args, out, report)
    try:
        ready = live.open(args.scene, seconds=600)
        page = live.page
        report["guest"] = {
            k: ready.get(k) for k in ("width", "height", "ratio", "video")
        }
        for attempt in range(1, SHOT_ATTEMPTS + 1):
            if not quiet_canvas(page, SHOT_QUIET_S, SHOT_QUIET_WITHIN_S):
                raise RuntimeError(
                    f"the page's canvas did not stand still for {SHOT_QUIET_S} s within "
                    f"{SHOT_QUIET_WITHIN_S} s"
                )
            width, height, ours = held_pixels(page)
            began = time.monotonic()
            done = subprocess.run(
                args.guest_shot,
                shell=True,
                capture_output=True,
                text=True,
                timeout=300,
                check=False,
            )
            report["shot_s"] = round(time.monotonic() - began, 1)
            if done.returncode != 0:
                raise RuntimeError(
                    f"the guest's screenshot failed: {done.stderr.strip()[-300:]}"
                )
            gw, gh, theirs = png_pixels(
                base64.b64decode("".join(done.stdout.split()))
            )
            quiet = quiet_canvas(page, SHOT_QUIET_S, SHOT_QUIET_WITHIN_S)
            _, _, after = held_pixels(page)
            report["attempts"] = attempt
            if quiet and after == ours:
                break
            note(
                f"attempt {attempt}: the page's picture changed across the guest's screenshot; again"
            )
        else:
            raise RuntimeError(
                f"the page's picture changed across the guest's screenshot {SHOT_ATTEMPTS} times"
            )
        report["canvas"] = [width, height]
        report["guest_screen"] = [gw, gh]
        report["codecs"] = next(
            (
                row["value"]
                for g in page.evaluate(STATISTICS_JS)
                if g.get("title") == "Video"
                for row in g.get("rows", [])
                if row.get("key") == "Codec"
            ),
            None,
        )
        if (gw, gh) != (width, height):
            raise RuntimeError(
                f"the guest's screen is {gw}x{gh} and the page's canvas {width}x{height}"
            )
        if args.alter_shot:
            ours = altered(ours, width, height, args.alter_shot)
            note(
                f"the canvas altered on its way to the comparison: {args.alter_shot} (--alter-shot)"
            )
        compare = os.path.join(
            ROOT, "target", "release", "examples", "picture_compare"
        )
        a, b, m = (
            os.path.join(live.scratch, n)
            for n in ("ours.rgba", "guest.rgba", "marks")
        )
        with open(a, "wb") as f:
            f.write(replay.rgba_of(ours))
        with open(b, "wb") as f:
            f.write(replay.rgba_of(theirs))
        done = subprocess.run(
            [compare, a, b, str(width), str(height), "--screen", "--marks", m],
            capture_output=True,
            text=True,
            check=False,
        )
        if done.returncode not in (0, 1):
            raise RuntimeError(f"the comparison failed: {done.stderr.strip()}")
        first, *lines = done.stdout.strip().splitlines()
        report["verdict"] = {
            k: float(v) if "." in v else int(v)
            for k, v in (p.split("=") for p in first.split())
        }
        report["faults"] += screen_faults(lines, SHOT_REACH)
        with open(m, "rb") as f:
            marks = f.read()
        wide, rows = replay.side_by_side(
            width,
            height,
            [theirs, ours, replay.marked(width, height, ours, marks)],
        )
        for name, (w, picture) in (
            ("guest", (width, theirs)),
            ("ours", (width, ours)),
            ("diff", (wide, rows)),
        ):
            with open(os.path.join(out, f"shot.{name}.png"), "wb") as f:
                f.write(replay.png(w, height, picture))
        v = report["verdict"]
        note(
            "the page against the guest's screen: {} of {} tiles exact, worst pixel {}, block {}, bias {}; "
            "{} faults".format(
                v["exact_tiles"],
                v["tiles"],
                v["worst_pixel"],
                v["worst_block"],
                v["worst_bias"],
                v["faults"],
            )
        )
        report["passed"] = not report["faults"]
    except Exception as e:  # noqa: BLE001  # said in the report; the guest is still put back
        report["error"] = f"{type(e).__name__}: {e}"
        note(report["error"])
    finally:
        live.close()
    return report


# A switch of the page's Devices (Settings) can be turned once the remote
# desktop has opened its device's channel, a moment after the session is up
# (the microphone's from go-live): it is waited for this long.
DEVICES_WITHIN_S = 30
# From Share camera on to the guest's scene showing the camera: the page opens
# its camera, the server makes a device of it, and the guest's browser finds it
# at its next try, a second apart.
CAMERA_WITHIN_S = 45
# The camera's picture is let reach the page for this long, then watched for
# this long.
CAMERA_SETTLE_S, CAMERA_WATCH_S = 2, 6
# The fewest different frame numbers a second the page has to show of the
# guest's camera: the fake camera plays 30 and the server asks for samples at
# its own pace. A start, set before any lab ran; to be set from what the lab
# measures.
CAMERA_RATE_FLOOR = 10
# How far a patch's mean colour may lie from its own in one channel: two lossy
# codecs and whatever colour matrix and range each side reads it by. A start,
# to be set from what the lab measures.
CAMERA_COLOUR_BOUND = 48
# How long the guest's camera is given to end once Share camera is off.
CAMERA_OFF_WITHIN_S = 15
# The microphone: the scene is given this long to open one, then silence is
# held for MIC_QUIET_S before the person shares, the tones for MIC_SHARED_S
# while shared, and silence after, each but the first from MIC_SETTLE_S after
# its switch, for what is on its way.
MIC_WITHIN_S = 30
MIC_QUIET_S, MIC_SHARED_S, MIC_SETTLE_S = 4, 10, 2
# The fake devices: Chrome's own, playing the check's files, granted to the
# page with no prompt.
FAKE_DEVICES = [
    "--use-fake-device-for-media-stream",
    "--use-fake-ui-for-media-stream",
]


# A connection saved as the page's own store writes it (static/store.mjs:
# serialiseConnections keeps the keys it knows, and never a password), as this
# browser's last used, so that the page's next load has it as an earlier
# session left it.
SAVE_ENTRY_JS = r"""
(async (entry) => {
  const base = document.baseURI;
  const store = await import(new URL('store.mjs', base).href);
  const { macPlatform } = await import(new URL('input.mjs', base).href);
  const mac = macPlatform(navigator.platform);
  localStorage.setItem(store.CONNECTIONS_KEY, store.serialiseConnections({ items: [entry] }));
  const prefs = store.parsePrefs(localStorage.getItem(store.PREFS_KEY), mac);
  localStorage.setItem(store.PREFS_KEY, store.serialisePrefs({ ...prefs, lastUsed: entry.id }, mac));
  return true;
})(%s)
"""


def shared_by_itself(page, name, device):
    """A device its connection is set to share, shared by the page itself at the sign-in, with
    no switch pressed: waited for on the session bar's mark, which is there only while something
    is shared, and then read off Settings' Devices as `share_device` reads it."""
    deadline = time.monotonic() + DEVICES_WITHIN_S
    mark = None
    while time.monotonic() < deadline:
        mark = page.evaluate(devices.MARK_JS)
        if (
            isinstance(mark, dict)
            and mark.get("shown")
            and mark.get("icon") == device
        ):
            break
        time.sleep(0.5)
    else:
        raise RuntimeError(
            f"the page did not share the {device} by itself within {DEVICES_WITHIN_S} s of the sign-in; "
            f"its session bar's mark says {mark!r}"
        )
    # Read, never pressed: a press would be the person's, and this is the
    # page's own doing. The switch's state first, with Settings closed; then
    # Devices opened for its words, where a switch that is on already is left
    # as it is.
    if not (
        page.evaluate(devices.devices_js(name, True, press=False)) or {}
    ).get("on"):
        raise RuntimeError(
            f"{name} is off in Devices while the bar's mark says {mark.get('name')!r}"
        )
    opened = page.evaluate(devices.devices_js(name, True)) or {}
    page.evaluate(devices.DEVICES_CLOSE_JS)
    note(
        f"{name} on by itself: Devices says {opened.get('said')!r}; the bar's mark {mark.get('name')!r}"
    )
    return {
        "on": True,
        "said": opened.get("said"),
        "by_itself": True,
        "mark": mark,
    }


def share_device(page, name, on):
    """The switch `name` of Settings' Devices turned `on` or off, as a person would, once it can
    be: the switch's state a moment later, and what the pane says."""
    deadline = time.monotonic() + DEVICES_WITHIN_S
    while True:
        answer = page.evaluate(devices.devices_js(name, on)) or {}
        if answer.get("found") and not answer.get("disabled"):
            break
        if time.monotonic() > deadline:
            raise RuntimeError(
                "{}: {} within {} s; Devices says {!r}".format(
                    name,
                    answer.get("why") or "the switch stayed disabled",
                    DEVICES_WITHIN_S,
                    answer.get("said"),
                )
            )
        time.sleep(0.5)
    # What the page makes of the press: a device it could not open turns its
    # switch back off.
    time.sleep(1.5)
    answer = page.evaluate(devices.devices_js(name, on, press=False)) or {}
    page.evaluate(devices.DEVICES_CLOSE_JS)
    note(
        f"{name} {'on' if on else 'off'}: Devices says {answer.get('said')!r}"
    )
    if answer.get("on") != on:
        raise RuntimeError(
            f"{name} is {'off' if on else 'on'} again after it was pressed; Devices says "
            f"{answer.get('said')!r}"
        )
    return {"on": answer.get("on"), "said": answer.get("said")}


def save_canvas(page, path):
    """The page's canvas as a PNG, for a person reading a failure: the remote screen."""
    shot = page.evaluate("window.remoScreenshot()", await_promise=True)
    if isinstance(shot, str) and "," in shot:
        with open(path, "wb") as f:
            f.write(base64.b64decode(shot.split(",", 1)[1]))


def camera_check(args, out):
    """The `camera` check: the report, with `passed`."""
    import replay  # beside this file: the percentiles

    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {
        "check": "camera",
        "server": args.server,
        "passed": False,
        "faults": [],
        "alter": args.alter_camera,
        "floor_per_s": CAMERA_RATE_FLOOR,
        "colour_bound": CAMERA_COLOUR_BOUND,
        "remembered": bool(args.remembered or args.forgotten),
        "forgotten": bool(args.forgotten),
    }
    live = Live(args, out, report)
    try:
        # The fake camera's file in the run's scratch, which goes with the run:
        # 8 s of 640 x 480.
        y4m = os.path.join(live.scratch, "camera.y4m")
        devices.write_y4m(y4m)
        # --remembered: the connection as an earlier session left it, set to
        # share its camera, with what that camera gave kept, in a browser that
        # lets the page use cameras with no question; --forgotten the same with
        # the switch off, which has to fail.
        saved = (
            {
                "shareCamera": not args.forgotten,
                "cameraTypes": devices.REMEMBERED_TYPES,
            }
            if report["remembered"]
            else None
        )
        ready = live.open(
            "camera",
            seconds=600,
            before_load=devices.camera_tap_js(args.alter_camera),
            chrome_args=FAKE_DEVICES
            + [f"--use-file-for-fake-video-capture={y4m}"],
            saved=saved,
            grant=["videoCapture"] if report["remembered"] else (),
        )
        page, stage = live.page, live.stage
        if not ready.get("secure"):
            raise RuntimeError(
                "the guest's browser does not take the stage as a secure context, where getUserMedia "
                "is (the lab starts it so)"
            )
        size = page.canvas_size()
        if (ready.get("width"), ready.get("height")) != (size["w"], size["h"]):
            raise RuntimeError(
                "the scene is {}x{} of the screen's pixels and the desktop {}x{}: where it draws the "
                "camera is not where the page's canvas shows it".format(
                    ready.get("width"),
                    ready.get("height"),
                    size["w"],
                    size["h"],
                )
            )

        def said_of(what):
            return [e for e in stage.take() if e.get("what") == what]

        began = time.monotonic()
        # Nothing is pressed for a connection set to share its camera: the page
        # shares it itself.
        if not report["remembered"]:
            report["shared"] = share_device(page, "Share camera", True)
        elif not args.forgotten:
            report["shared"] = shared_by_itself(page, "Share camera", "camera")
        if not stage.wait_for(
            lambda said: any(e.get("what") == "camera" for e in said),
            CAMERA_WITHIN_S,
        ):
            why = said_of("no-camera")
            raise RuntimeError(
                f"the guest's scene got no camera within {CAMERA_WITHIN_S} s of Share camera on"
                + (
                    f": its last try said {why[-1].get('error')} {why[-1].get('message')!r}"
                    if why
                    else ""
                )
            )
        cam = said_of("camera")[-1]
        report["guest_camera"] = {
            k: cam.get(k)
            for k in ("label", "width", "height", "frameRate", "rect")
        }
        report["camera_after_s"] = round(time.monotonic() - began, 1)
        note(
            "the guest has the camera {!r}, {} x {} at {} a second, drawn at {}".format(
                cam.get("label"),
                cam.get("width"),
                cam.get("height"),
                cam.get("frameRate"),
                cam.get("rect"),
            )
        )
        rect = cam["rect"]
        page.evaluate(devices.strips_js([devices.camera_strip(rect)]))
        boxes = devices.patch_boxes(rect)
        time.sleep(CAMERA_SETTLE_S)
        start = page.evaluate("Date.now()")
        reads = []
        for _ in range(CAMERA_WATCH_S):
            time.sleep(1)
            reads.append(
                page.evaluate(devices.patches_js(boxes), await_promise=True)
                or {}
            )
        end = page.evaluate("Date.now()")
        seen = page.evaluate(
            "(window.__remoStrips.stop = true, window.__remoStrips)"
        )
        save_canvas(page, os.path.join(out, "camera.png"))
        watched = devices.window_of(
            [(int(d), v[0]) for d, _, v in seen["samples"]], start, end
        )
        faults, facts = devices.camera_faults(
            watched, round((end - start) / 1000, 1), CAMERA_RATE_FLOOR
        )
        report["frames"] = {
            **facts,
            "reads": seen["frames"],
            "unreadable": seen["unreadable"],
        }
        if not watched:
            faults = [
                (
                    "the page's canvas showed no frame number where the guest's scene draws the camera "
                    f"({seen['unreadable']} of {seen['frames']} reads had none)"
                )
            ]
        report["faults"] += faults
        report["colours"] = devices.mean_colours(reads)
        report["faults"] += devices.colour_faults(
            report["colours"], CAMERA_COLOUR_BOUND
        )
        # How long a frame took from the page's encoder to the remote screen,
        # where the tap saw the page encode it: both on the page's clock.
        tap = (
            page.evaluate(
                "window.__remoCamera ? { calls: window.__remoCamera.calls, unread: window.__remoCamera.unread, "
                "froze: window.__remoCamera.froze, encoded: window.__remoCamera.encoded } : null"
            )
            or {}
        )
        report["encoder"] = {
            k: tap.get(k) for k in ("calls", "unread", "froze")
        }
        if args.alter_camera and not tap.get("froze"):
            raise RuntimeError(
                "--alter-camera did not take: the page encoded no second frame through the VideoEncoder "
                "of its window, where the harness reaches"
            )
        delays = devices.camera_delays(
            tap.get("encoded") or [],
            [(p, v[0]) for _, p, v in seen["samples"]],
        )
        if delays:
            report["delay_ms"] = {
                "frames": len(delays),
                "p50": replay.percentile(delays, 50),
                "p95": replay.percentile(delays, 95),
                "max": max(delays),
            }
        note(
            "the page showed {distinct} frame numbers in {s} s, {per_second} a second, the longest standing {longest_ms} "
            "ms; colours {colours}; from encoder to screen {delay}".format(
                s=round((end - start) / 1000, 1),
                colours=report["colours"],
                delay=report.get("delay_ms"),
                **facts,
            )
        )
        # The session bar's mark, while the guest takes the camera's pictures:
        # there, a camera, and lit.
        report["mark"] = {"in_use": page.evaluate(devices.MARK_JS)}
        report["faults"] += devices.mark_faults(
            report["mark"]["in_use"], "camera", True
        )
        # A connection that shares its camera: how the page offered it at the
        # sign-in, turned on or not before the remote desktop took pictures.
        if report["remembered"] and not args.forgotten:
            report["sign_in"] = page.evaluate(
                devices.SIGN_IN_JS, await_promise=True
            )
            report["faults"] += devices.sign_in_faults(report["sign_in"])
            note(f"at the sign-in: {report['sign_in']}")
        # Share camera off takes the camera from the guest.
        ended = len(said_of("camera-ended"))
        report["unshared"] = share_device(page, "Share camera", False)
        if not stage.wait_for(
            lambda said: (
                len([e for e in said if e.get("what") == "camera-ended"])
                > ended
            ),
            CAMERA_OFF_WITHIN_S,
        ):
            report["faults"].append(
                f"the guest's camera did not end within {CAMERA_OFF_WITHIN_S} s of Share camera off"
            )
        # And with nothing shared the bar has no mark.
        report["mark"]["off"] = page.evaluate(devices.MARK_JS)
        report["faults"] += devices.mark_faults(
            report["mark"]["off"], None, False
        )
        report["passed"] = not report["faults"]
    except Exception as e:  # noqa: BLE001  # said in the report; the guest is still put back
        report["error"] = f"{type(e).__name__}: {e}"
        note(report["error"])
    finally:
        live.close()
    return report


def microphone_check(args, out):
    """The `microphone` check: the report, with `passed`."""
    os.makedirs(out, mode=0o700, exist_ok=True)
    tones = devices.ALTERED_TONES if args.alter_tone else devices.MIC_TONES
    report = {
        "check": "microphone",
        "server": args.server,
        "passed": False,
        "faults": [],
        "alter": args.alter_tone,
        "played": [hz for hz, _ in tones],
        "held_to": [hz for hz, _ in devices.MIC_TONES],
    }
    live = Live(args, out, report)
    try:
        wav = os.path.join(live.scratch, "tone.wav")
        with open(wav, "wb") as f:
            f.write(devices.tone_wav(tones))
        ready = live.open(
            "microphone",
            seconds=600,
            chrome_args=FAKE_DEVICES
            + [f"--use-file-for-fake-audio-capture={wav}"],
        )
        page, stage = live.page, live.stage
        if not ready.get("secure"):
            raise RuntimeError(
                "the guest's browser does not take the stage as a secure context, where getUserMedia "
                "is (the lab starts it so)"
            )
        size = page.canvas_size()
        if (ready.get("width"), ready.get("height")) != (size["w"], size["h"]):
            raise RuntimeError(
                "the scene is {}x{} of the screen's pixels and the desktop {}x{}: where it draws what it "
                "hears is not where the page's canvas shows it".format(
                    ready.get("width"),
                    ready.get("height"),
                    size["w"],
                    size["h"],
                )
            )
        # The scene's audio context starts at a press, which the page carries
        # to it.
        live.press(size["w"] // 2, size["h"] * 3 // 4)
        if not stage.wait_for(
            lambda said: any(e.get("what") == "listening" for e in said),
            MIC_WITHIN_S,
        ):
            why = [e for e in stage.take() if e.get("what") == "no-microphone"]
            raise RuntimeError(
                f"the guest's scene did not open a microphone within {MIC_WITHIN_S} s"
                + (
                    f": its last try said {why[-1].get('error')} {why[-1].get('message')!r}"
                    if why
                    else ""
                )
            )
        listening = next(
            e for e in stage.take() if e.get("what") == "listening"
        )
        report["guest_microphone"] = {
            k: listening.get(k) for k in ("label", "rate", "fftSize", "binHz")
        }
        note(
            "the guest listens to {!r} at {} Hz, a bin {:.2f} Hz wide".format(
                listening.get("label"),
                listening.get("rate"),
                listening.get("binHz"),
            )
        )
        page.evaluate(
            devices.strips_js(
                [devices.stage_strip(place) for place in listening["strips"]]
            )
        )

        def now():
            return page.evaluate("Date.now()")

        began = now()
        time.sleep(MIC_QUIET_S)
        on_at = now()
        report["shared"] = share_device(page, "Share microphone", True)
        on_done = now()
        time.sleep(MIC_SHARED_S)
        off_at = now()
        report["unshared"] = share_device(page, "Share microphone", False)
        off_done = now()
        time.sleep(MIC_QUIET_S)
        end = now()
        seen = page.evaluate(
            "(window.__remoStrips.stop = true, window.__remoStrips)"
        )
        samples = [(int(d), v[0]) for d, _, v in seen["samples"]]
        settle = MIC_SETTLE_S * 1000
        phases = [
            ("before Share microphone", began, on_at, "silence"),
            ("shared", on_done + settle, off_at, "tones"),
            ("after Share microphone off", off_done + settle, end, "silence"),
        ]
        report["reads"] = {
            "frames": seen["frames"],
            "unreadable": seen["unreadable"],
            "changes": len(samples),
        }
        report["heard"] = {}
        for name, start, stop, _ in phases:
            spans = devices.heard_spans(samples, start, stop)
            total = sum(ms for ms, _ in spans) or 1
            by_peak = {}
            for ms, peak in spans:
                by_peak[peak] = by_peak.get(peak, 0) + ms
            report["heard"][name] = [
                [peak, round(100 * ms / total)]
                for peak, ms in sorted(by_peak.items(), key=lambda kv: -kv[1])[
                    :4
                ]
            ]
        loud = next((t for t, peak in samples if t >= on_done and peak), None)
        report["tone_after_ms"] = None if loud is None else loud - on_done
        report["guest_said"] = len(
            [e for e in stage.take() if e.get("what") == "heard"]
        )
        if not samples:
            report["faults"].append(
                "the page's canvas showed no reading where the guest's scene draws what it hears "
                f"({seen['unreadable']} of {seen['frames']} reads had none)"
            )
        else:
            report["faults"] += devices.mic_faults(
                samples, phases, listening["binHz"]
            )
        note(
            f"heard, by phase, peak Hz and share of the time: {report['heard']}; the tone "
            f"{report['tone_after_ms']} ms after Share microphone on"
        )
        report["passed"] = not report["faults"]
    except Exception as e:  # noqa: BLE001  # said in the report; the guest is still put back
        report["error"] = f"{type(e).__name__}: {e}"
        note(report["error"])
    finally:
        live.close()
    return report


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = ap.add_subparsers(dest="what", required=True)
    inp = sub.add_parser(
        "input",
        help="presses, the wheel and keys through the page, held to what the guest got",
    )
    snd = sub.add_parser(
        "sound",
        help="a tone the guest plays, held to what the page hands the browser to play",
    )
    clp = sub.add_parser(
        "clipboard",
        help="texts pasted through the page into the guest and copied there back, "
        "held to what the guest got and copied",
    )
    lat = sub.add_parser(
        "latency",
        help="each key and press to its picture on the page, on a live server, held "
        "to the budget",
    )
    rec = sub.add_parser(
        "reconnect",
        help="the connection cut and the page back by itself, in the same "
        "session, its picture and input as before",
    )
    siz = sub.add_parser(
        "sizes",
        help="every desktop size the page offers, held to the guest's window and its "
        "every pixel to where the page holds and shows it",
    )
    img = sub.add_parser(
        "images",
        help="a picture pasted through the page into the guest and one copied there "
        "back, each held to the other pixel for pixel",
    )
    fil = sub.add_parser(
        "files",
        help="files dropped on the page held to what the guest got, and files copied "
        "there held to what the page saves",
    )
    fil.add_argument(
        "--guest-copy",
        metavar="COMMAND",
        help="a command that copies the check's files on the guest's clipboard in its own session "
        "(the lab's copy-files): without it, files are held one way only",
    )
    fil.add_argument(
        "--alter-file",
        action="store_true",
        help="hold the files to one a byte longer than sent: the check's own check, which has to "
        "fail both ways",
    )
    fil.add_argument(
        "--guest-read",
        metavar="COMMAND",
        help="a command that reads the files on the guest's clipboard in its own session, a line "
        "each, name|size|SHA256 (the lab's read-files): the guest's word on what reached it, "
        "where without it the scene's field is, which a guest's browser may not paste files into",
    )
    cam = sub.add_parser(
        "camera",
        help="a fake camera's computed picture shared through the page, held to what the "
        "guest's browser shows of it on the remote screen",
    )
    cam.add_argument(
        "--alter-camera",
        action="store_true",
        help="have the page answer every sample with the camera's first picture: the check's own check, "
        "which has to fail",
    )
    cam.add_argument(
        "--remembered",
        action="store_true",
        help="the connection saved as one that shares its camera, as an earlier session left it, and "
        "no switch pressed: the page has to share the camera itself at the sign-in",
    )
    cam.add_argument(
        "--forgotten",
        action="store_true",
        help="the same with the connection's Share camera off: the check's own check of --remembered, "
        "which has to fail, the guest getting no camera",
    )
    mic = sub.add_parser(
        "microphone",
        help="a fake microphone's tones shared through the page, held to what the "
        "guest's browser hears",
    )
    mic.add_argument(
        "--alter-tone",
        action="store_true",
        help="play 494 and 988 Hz where 440 and 880 are held to: the check's own check, which has to "
        "fail",
    )
    sht = sub.add_parser(
        "shot",
        help="the page's canvas at rest held to the guest's own screenshot of its screen",
    )
    sht.add_argument(
        "--guest-shot",
        required=True,
        metavar="COMMAND",
        help="a command that prints the guest's screen as its own session has it, a PNG in base64, "
        "on its standard output (the lab's screenshot)",
    )
    sht.add_argument(
        "--scene",
        default="picture",
        help="the stage's scene shown (%(default)s)",
    )
    sht.add_argument(
        "--alter-shot",
        choices=SHOT_FAULTS,
        help="alter the page's canvas on its way to the comparison: moved a pixel, its colours read "
        "through the wrong matrix, a block left from elsewhere, or one pixel lost; the check's own "
        "check, which has to fail",
    )
    sht.add_argument(
        "--scale",
        type=float,
        default=1,
        help="show the page this devicePixelRatio, so that it asks for a desktop of that many pixels "
        "to each of its own (1)",
    )
    for check in (inp, snd, siz, clp, img, fil, rec, lat, sht, cam, mic):
        check.add_argument(
            "--stage-listen",
            required=True,
            metavar="ADDRESS:PORT",
            help="where the stage is served: an address of this machine the guest reaches",
        )
        check.add_argument(
            "--start",
            required=True,
            help="a command that shows {url} full screen in the guest's browser",
        )
        check.add_argument(
            "--stop",
            help="a command that puts the guest back, run when the check is over",
        )
        check.add_argument(
            "--server",
            default="",
            help="what is checked, for the report and the run's name",
        )
        check.add_argument(
            "--width",
            type=int,
            default=1280,
            help="the size asked for, as it looks (%(default)s)",
        )
        check.add_argument("--height", type=int, default=800)
        check.add_argument(
            "--sign-in",
            metavar="STEPS",
            help="a sign-in typed through the page once it has connected, for a server that "
            "shows a window of its own first: wait:MS, key:NAME, type-env:NAME, redirect",
        )
        check.add_argument(
            "--out",
            help="where the run is written (recordings/runs/<time> by default)",
        )
        check.add_argument(
            "--proxy",
            metavar="BINARY",
            help="the proxy to check, and the page it serves (this checkout's release build): "
            "another build's, such as the one before a change, which a check has to fail on",
        )
    img.add_argument(
        "--guest-reads-no-bmp",
        action="store_true",
        help="the server gives the guest a picture as BMP alone, which the guest's browser does not "
        "paste (xrdp and Firefox, SC-29): the picture to the remote desktop is held to the page "
        "sending it and the paste coming empty",
    )
    img.add_argument(
        "--big-picture",
        action="store_true",
        help="paste a picture of 512 x 384 of computed noise, a PNG of about 590 kB, in place of "
        "the 96 x 64 one: a picture that leaves in slices and takes time to cross",
    )
    img.add_argument(
        "--up-kbit",
        type=float,
        default=0,
        metavar="KBIT",
        help="hold what the browser sends to this rate, by a relay between it and the proxy: with "
        "--big-picture, 1000 makes the picture take over 4 s, longer than gnome-remote-desktop "
        "waits for one, which the paste has to survive "
        "(docs/design/2026-11-24-a-text-that-arrives-late.md)",
    )
    img.add_argument(
        "--alter-image",
        action="store_true",
        help="change one pixel of the picture on its way each way: the check's own check, which "
        "has to fail both ways",
    )
    lat.add_argument(
        "--delay-ms",
        type=float,
        default=0,
        help="a delay each way between the proxy and the server (tools/netem_relay.py): the check's "
        "own check, which has to read twice that more and fail, unless --delay-in-budget",
    )
    lat.add_argument(
        "--delay-in-budget",
        action="store_true",
        help="the path's delay is the path's: the round trip it adds is added to the budget, so what "
        "is held to it is what remo adds",
    )
    lat.add_argument(
        "--stall-ms",
        type=float,
        default=0,
        help="stop the path both ways for this long halfway through the presses, which go on through "
        "it; a picture it held is timed from its end",
    )
    lat.add_argument(
        "--stall-untold",
        action="store_true",
        help="time the pictures a stall held from their inputs, as if the check did not know of it: "
        "a stall longer than the budget has to fail",
    )
    clp.add_argument(
        "--away",
        action="store_true",
        help="in a session that syncs the clipboard automatically, cut the connection, copy a text "
        "here while it is down, and hold what the guest pastes once the page is back to that "
        "text (a phone back from another app)",
    )
    clp.add_argument(
        "--delay-ms",
        type=float,
        default=0,
        help="a delay each way between the proxy and the server (tools/netem_relay.py), a path "
        "longer than a LAN: with --away at 40, the copy made during the cut is offered before "
        "the server's own announcement of its clipboard has arrived, every time, as from a "
        "phone (docs/design/2026-10-19-reconnect.md, Lists that cross)",
    )
    clp.add_argument(
        "--away-no-copy",
        action="store_true",
        help="as --away with no text copied during the cut, so the guest pastes the one from before: "
        "the check's own check, which has to fail",
    )
    clp.add_argument(
        "--reconnect-sign-in",
        metavar="STEPS",
        help="with --away, the sign-in typed again once the page is back, for a server that asks at "
        "a window of its own (xrdp): the same steps as --sign-in",
    )
    rec.add_argument(
        "--kill-scene",
        action="store_true",
        help="close the guest's scene while the connection is down (--stop): the check's own "
        "check, which has to fail",
    )
    rec.add_argument(
        "--hidden",
        action="store_true",
        help="tell the page it is hidden before the cut, as behind another tab: it has to be back "
        "while it still is (a computer's background reconnect)",
    )
    rec.add_argument(
        "--wake",
        action="store_true",
        help="in place of the cut: the page told it is hidden while the downlink of its open "
        "connection stops, as a sleeping computer's does, then shown; it has to be back within "
        f"{WAKE_BACK_S} s of being shown (docs/design/2026-12-20-a-wake-check.md). The build "
        "before the wake check, given as --proxy, has to fail",
    )
    rec.add_argument(
        "--hidden-offline",
        action="store_true",
        help="as --hidden, the browser also saying it is offline, under which a hidden page holds "
        "its reconnect: the check's own check, which has to fail",
    )
    rec.add_argument(
        "--reconnect-sign-in",
        metavar="STEPS",
        help="the sign-in typed again once the page is back, for a server that asks at a window of "
        "its own (xrdp): the same steps as --sign-in",
    )
    siz.add_argument(
        "--guest-overlay",
        action="append",
        metavar="RIGHT,BOTTOM,WIDTH,HEIGHT",
        help="a rectangle the guest draws over every window itself, from the desktop's bottom-right "
        "corner in its own CSS pixels, scaled by its ratio, left out of the check (Windows not "
        "activated: its watermark)",
    )
    siz.add_argument(
        "--soften",
        action="store_true",
        help="blur the page's canvas by a pixel on its way to the screen: the check's own "
        "check, which has to fail",
    )
    siz.add_argument(
        "--scale",
        type=float,
        default=1,
        help="show the page this devicePixelRatio, so that each size is asked for at that many "
        "pixels to each of its own (1)",
    )
    siz.add_argument(
        "--whole-css-pixels",
        action="store_true",
        help="the guest's browser sizes its window in whole CSS pixels, so a desktop that is a "
        "part of one short at its ratio has a window reaching past it on the right or the "
        "bottom (Edge on Windows at 150 %%, SC-26): held to that, and to the scene drawn so",
    )
    inp.add_argument(
        "--scale",
        type=float,
        default=1,
        help="show the page this devicePixelRatio, so that it asks for a desktop of that many "
        "pixels to each of its own, and a pointer has to reach every one of them (1)",
    )
    inp.add_argument(
        "--shift",
        type=int,
        default=0,
        metavar="PIXELS",
        help="press this far to the right of where each press is held to be: the check's own "
        "check, which has to fail",
    )
    inp.add_argument(
        "--far-edge",
        type=int,
        default=0,
        metavar="PIXELS",
        help="how far the server keeps a pointer off its desktop's last column and row "
        "(xorgxrdp: 1), where a press there lands",
    )
    inp.add_argument(
        "--pointer-within",
        type=int,
        default=0,
        metavar="PIXELS",
        help="how near the guest reads a press, each way: GNOME on Fedora at 150 %% read one up to "
        "two pixels off (SC-27); the scene's mark is then held to where the guest said",
    )
    inp.add_argument(
        "--key-names",
        action="store_true",
        help="hold each key by the name the guest gives it and not by its place: for a guest "
        "whose browser reads the place off a server that numbers keys another way "
        "(Firefox on xrdp)",
    )
    snd.add_argument(
        "--muted",
        action="store_true",
        help="leave the page muted, as a connection never heard begins: the check's own check, "
        "which has to fail",
    )
    snd.add_argument(
        "--paste-bytes",
        type=int,
        default=0,
        metavar="BYTES",
        help="paste a text of this many bytes on the wire into the guest two seconds into a tone "
        "of ten: the tone has to go on whole, the guest to get the text, and no task of the "
        "page's main thread to take longer than the budget while it crosses; the "
        "connection's Largest text is set to the smallest size that takes it",
    )
    snd.add_argument(
        "--up-kbit",
        type=float,
        default=0,
        metavar="KBIT",
        help="with --paste-bytes, hold what the browser sends to this rate, by a relay between "
        "it and the proxy: 10000 makes a text of 5200000 bytes take 4.2 s, longer than "
        "gnome-remote-desktop waits for one, which the paste has to survive "
        "(docs/design/2026-11-24-a-text-that-arrives-late.md)",
    )
    snd.add_argument(
        "--paste-auto",
        action="store_true",
        help="with --paste-bytes, the connection's Sync automatically on: the copy is offered as it "
        "is made, and the paste's own offer has to send nothing, Statistics counting it already "
        "offered and the text crossing once from the copy to the paste's end "
        "(docs/design/2026-12-11-an-offer-sent-once.md); a text of 1000000 bytes or more, since "
        "the page's Sent total is read to a tenth of a MiB",
    )
    snd.add_argument(
        "--paste-ascii",
        action="store_true",
        help="with --paste-bytes, paste ASCII alone: for a server whose own side hands a guest every "
        "other character as a \\u escape (gnome-remote-desktop on FreeRDP 3.32.2 or later, "
        "SC-24), which the clipboard check is the one to say",
    )
    snd.add_argument(
        "--task-budget-ms",
        type=float,
        default=50,
        metavar="MS",
        help="with --paste-bytes, the most one task of the page's main thread may take while the "
        "paste crosses (50, from which the browser reports a task as long)",
    )
    snd.add_argument(
        "--profile",
        action="store_true",
        help="with --paste-bytes, sample the page's main thread while the paste crosses and say "
        "where its time went, by function (paste.cpuprofile beside the report opens in "
        "DevTools); the sampling slows the page, so the times held are not a measurement",
    )
    snd.add_argument(
        "--cpu-slowdown",
        type=float,
        default=1,
        metavar="N",
        help="run the page N times slower (Chrome's CPU throttling), as on a slower computer",
    )
    snd.add_argument(
        "--stall-ms",
        type=float,
        default=0,
        metavar="MS",
        help="play a tone of ten seconds and stall the path between the proxy and the server for "
        "MS three times while it plays, each stall handing over what it held back at once: "
        "every block of the tone has to be played, and the first stall alone may leave a gap "
        "(Keep sound whole on a shaky connection, "
        "docs/design/2026-12-03-sound-whole-on-a-shaky-connection.md)",
    )
    snd.add_argument(
        "--fixed-lead",
        action="store_true",
        help="with --stall-ms or --burst, turn Keep sound whole off for the session from the session "
        "window, whose gaps are not faded: the check's own check, which has to fail",
    )
    snd.add_argument(
        "--hole",
        action="store_true",
        help="play a tone of ten seconds whose sound the guest stops for 1.5 s three seconds in, the "
        "server having nothing of it to send meanwhile (the stage's sound-hole): the hole has to "
        "be one gap of its length, with no block thrown away or played at another speed "
        "(docs/design/2026-12-03-sound-whole-on-a-shaky-connection.md, 6); its own check is "
        "--proxy with the build before 2026-12-16's change",
    )
    snd.add_argument(
        "--burst",
        action="store_true",
        help="play a tone of ten seconds and scroll the window three seconds into it, as a terminal "
        "printing about 100 pasted lines does: the picture has to come to the scroll's last frame "
        "within %d s of its end, and every gap in the sound has to fade out and in "
        "(docs/design/2026-12-11-a-paste-that-cuts-the-sound.md)"
        % BURST_CAUGHT_UP_S,
    )
    snd.add_argument(
        "--burst-lines",
        type=int,
        default=100,
        metavar="N",
        help="with --burst, how many lines the scroll prints, two a frame (%(default)s)",
    )
    snd.add_argument(
        "--down-kbit",
        type=float,
        default=0,
        metavar="KBIT",
        help="hold what the browser is sent to this rate, by a relay between it and the proxy, as a "
        "slow downlink does: with --burst, gaps in the sound are then counted, not faults",
    )
    snd.set_defaults(scale=1)
    live_print.add_parser(sub)
    live_folder.add_parser(sub)
    live_license.add_parser(sub)
    live_program.add_parser(sub)
    live_usb.add_parser(sub)
    ap.add_argument("--verbose", action="store_true")
    args = ap.parse_args()
    harness_log.setup(verbose=args.verbose)
    for name in ("RDP_HOST", "RDP_USER", "RDP_PASSWORD", "RDP_SERVER_PIN"):
        if not os.environ.get(name):
            ap.error(
                f"{name} is not set (the sign-in is the RDP_* variables')"
            )
    if getattr(args, "paste_auto", False) and args.paste_bytes < 1_000_000:
        ap.error(
            "--paste-auto needs --paste-bytes of 1000000 or more: the page's Sent total is read to a tenth of a MiB"
        )
    out = args.out or os.path.join(
        ROOT, "recordings", "runs", time.strftime("%Y%m%d-%H%M%S")
    )
    where = os.path.join(out, f"live-{args.server or 'server'}-{args.what}")
    if args.what == "sound":
        report = sound_check(args, where)
        heard = report.get("heard") or {}
        summary = "{} s of sound in {} blocks at {} Hz, {} s of it loud; gaps {}; {} faults".format(
            heard.get("seconds"),
            heard.get("blocks"),
            heard.get("rate"),
            heard.get("sounded_s"),
            heard.get("gaps_ms"),
            len(report["faults"]),
        )
        played = report.get("output") or {}
        summary += "; at the browser's output {} gaps, {} dips, {} fades around a dropped block".format(
            len(played.get("gaps") or []),
            played.get("dips"),
            played.get("crossfades"),
        )
        if report.get("burst"):
            summary += (
                "; the scroll's first frame shown after {first_ms} ms and its last {caught_up_ms} ms after it "
                "ended, the picture standing {longest_ms} ms at most, {shown} of {frames} frames shown"
            ).format(**report["burst"])
        if report.get("paste"):
            summary += (
                "; a paste of {bytes} bytes crossed in {crossed_s} s, whole: {whole}, the main thread held "
                "{held_ms} ms at most (its task: the browser {browser_ms} ms, the page's handlers "
                "{handlers_ms} ms, {get_data_ms} ms of it in getData, what they queued {queued_ms} ms)"
            ).format(**report["paste"])
            if report["paste"].get("auto"):
                summary += (
                    "; Sync automatically on: offers {offers}, {uploaded_in_all} bytes went up from the copy "
                    "to the paste's end, {uploaded_during_paste} of them while the paste crossed"
                ).format(**report["paste"])
    elif args.what == "latency":
        report = latency_check(args, where)
        summary = "{} keys and presses, shown after {} ms at the median, {} at 95 in 100 (keys {}, presses {}), {} at most; {} faults".format(
            report.get("inputs"),
            report.get("p50_ms"),
            report.get("p95_ms"),
            report.get("keys_p95_ms"),
            report.get("presses_p95_ms"),
            report.get("max_ms"),
            len(report["faults"]),
        )
    elif args.what == "reconnect":
        report = reconnect_check(args, where)
        if report.get("wake"):
            summary = "back {} s after the page was shown; {} faults".format(
                report["wake"].get("back_s"), len(report["faults"])
            )
        else:
            summary = "back {} s after the cut; {} faults".format(
                report.get("back_s"), len(report["faults"])
            )
    elif args.what == "clipboard":
        report = clipboard_check(args, where)
        if report.get("away"):
            summary = "back {} s after the cut, the copy made meanwhile {}; {} faults".format(
                report["away"].get("back_s"),
                "offered"
                if report["away"].get("offered_once_back")
                else "not offered",
                len(report["faults"]),
            )
        else:
            summary = "{} texts each way; {} faults".format(
                report.get("texts"), len(report["faults"])
            )
    elif args.what == "images":
        report = images_check(args, where)
        summary = "to the remote desktop {}, from it {}; {} faults".format(
            report.get("to_remote"),
            report.get("from_remote"),
            len(report["faults"]),
        )
    elif args.what == "files":
        report = files_check(args, where)
        summary = "to the remote desktop {}, from it {}; {} faults".format(
            [e.get("name") for e in report.get("to_remote") or []],
            report.get("from_remote"),
            len(report["faults"]),
        )
    elif args.what == "camera":
        report = camera_check(args, where)
        f, d = report.get("frames") or {}, report.get("delay_ms") or {}
        summary = (
            "{} different frame numbers, {} a second, the longest standing {} ms, {} of {} reads unreadable; "
            "from encoder to screen {} ms at the median, {} at 95 in 100; {} faults"
        ).format(
            f.get("distinct"),
            f.get("per_second"),
            f.get("longest_ms"),
            f.get("unreadable"),
            f.get("reads"),
            d.get("p50"),
            d.get("p95"),
            len(report["faults"]),
        )
    elif args.what == "microphone":
        report = microphone_check(args, where)
        summary = "heard {}; the tone {} ms after Share microphone on; {} faults".format(
            report.get("heard"),
            report.get("tone_after_ms"),
            len(report["faults"]),
        )
    elif args.what == "print":
        report = live_print.print_check(args, where)
        summary = live_print.summary(report)
    elif args.what == "folder":
        report = live_folder.folder_check(args, where)
        summary = live_folder.summary(report)
    elif args.what == "license":
        report = live_license.license_check(args, where)
        summary = live_license.summary(report)
    elif args.what == "program":
        report = live_program.program_check(args, where)
        summary = live_program.summary(report)
    elif args.what == "usb":
        report = live_usb.usb_check(args, where)
        summary = live_usb.summary(report)
    elif args.what == "shot":
        report = shot_check(args, where)
        v = report.get("verdict") or {}
        summary = "{} of {} tiles exact, worst pixel {}, block {}, bias {}; {} faults".format(
            v.get("exact_tiles"),
            v.get("tiles"),
            v.get("worst_pixel"),
            v.get("worst_block"),
            v.get("worst_bias"),
            v.get("faults", len(report["faults"])),
        )
    elif args.what == "sizes":
        report = sizes_check(args, where)
        summary = "{}; {} faults".format(
            ", ".join(
                "{} {}".format(
                    step["step"],
                    "x".join(map(str, step["size"]))
                    if step.get("size")
                    else "not reached",
                )
                for step in report.get("steps", [])
            ),
            len(report["faults"]),
        )
    else:
        report = input_check(args, where)
        summary = "{} presses, {} keys, the wheel {}; {} faults".format(
            report.get("presses"),
            report.get("keys"),
            report.get("wheel"),
            len(report["faults"]),
        )
    for fault in report["faults"]:
        print("  " + fault)
    print(
        "{}  {} {}: {}".format(
            "pass" if report["passed"] else "FAIL",
            args.server or os.environ["RDP_HOST"],
            args.what,
            report.get("error") or summary,
        )
    )
    print(f"the run is in {out}")
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
