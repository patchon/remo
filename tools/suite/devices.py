#!/usr/bin/env python3
"""What the live checks of a camera and a microphone from this computer are
held to (docs/design/2026-12-03-camera-microphone-and-usb.md, 7; the test
suite's design, docs/design/2026-11-17-the-test-suite.md): the pictures and
the sound the harness's Chrome is given as its fake devices, the readers of
what comes back off the remote screen, and the rules a run is judged by.
tools/suite/live.py's `camera` and `microphone` checks use them; the parts
here are pure, so `make test_tools` runs their doctests.

**The camera** is a computed picture, a YUV4MPEG2 file Chrome plays as its
fake camera (`--use-file-for-fake-video-capture`), looping. Each frame says
its own number twice: as a row of 17 cells, black or white, that the harness
reads off the remote screen (the stage's clock strip's layout: white, black,
the number's 12 bits from the highest down, their parity, black, white), and
as large digits a person can read in a screenshot. Under them stand six
patches of fixed colours. The cells are 36 pixels of a 640 x 480 picture, so
that two lossy codecs and the scaling between (the page's H.264, the guest's
browser drawing the camera large, the server's codec for the screen) leave
them readable.

    >>> camera_cells(173)
    [1, 0, 0, 0, 0, 0, 1, 0, 1, 0, 1, 1, 0, 1, 1, 0, 1]
    >>> cells_number(camera_cells(173)), cells_number(camera_cells(0)), cells_number(camera_cells(4095))
    (173, 0, 4095)

A row whose parity or ends are wrong is no number, and a cell between black
and white is no bit:

    >>> bits = camera_cells(173); bits[5] ^= 1
    >>> cells_number(bits) is None
    True
    >>> cells_number([0] + camera_cells(173)[1:]) is None
    True
    >>> cell_bits([20, 230, 128]) is None, cell_bits([20, 230, 200])
    (True, [0, 1, 1])

A frame's own luma, read at its cells' middles, gives its number back, as the
harness reads it off the remote screen:

    >>> frame = camera_frame(173)
    >>> len(frame) == CAMERA_W * CAMERA_H * 3 // 2
    True
    >>> y = CELL_Y0 + CELL // 2
    >>> cells_number(cell_bits([frame[y * CAMERA_W + x] for x in cell_centres_x(CAMERA_W)]))
    173

**The microphone** is a computed tone, a WAV file Chrome plays as its fake
microphone (`--use-file-for-fake-audio-capture`), looping: 440 Hz for two
seconds, then 880 Hz for two, each a whole number of cycles, so the loop has
no seam. The guest's stage scene measures the frequency it hears and draws
it as cells the harness reads off the remote screen.
"""

import array
import itertools
import math
import struct

# The fake camera's picture (`camera_frame`), as Chrome plays it at its own
# frame rate.
CAMERA_W, CAMERA_H, CAMERA_FPS = 640, 480, 30
# Frames before the picture loops: 8 s, so a check of a few seconds sees one
# loop at most.
CAMERA_LOOP = 240
# The row of cells: 17 of 36 pixels, centred, 40 pixels from the top.
CELL, CELL_BITS = 36, 12
CELL_COUNT = CELL_BITS + 5
CELL_X0, CELL_Y0 = (CAMERA_W - CELL_COUNT * CELL) // 2, 40
# Black and white as YCbCr's limited range has them (BT.601: 16 and 235), and
# the ground.
BLACK, WHITE, GROUND = 16, 235, 128
# The patches, each 80 x 80 at an even place, so no 2 x 2 block of the
# picture's 4:2:0 chroma straddles two colours.
PATCHES = (
    ("red", (200, 40, 40)),
    ("green", (40, 160, 40)),
    ("blue", (40, 60, 200)),
    ("yellow", (220, 200, 40)),
    ("magenta", (190, 40, 190)),
    ("cyan", (40, 180, 200)),
)
PATCH, PATCH_X0, PATCH_STEP, PATCH_Y0 = 80, 32, 96, 320
# The digits: seven segments each, for a person reading a screenshot.
DIGIT_W, DIGIT_H, DIGIT_T, DIGIT_GAP, DIGIT_Y0 = 56, 104, 12, 16, 120
DIGIT_SEGMENTS = (
    "abcdef",
    "bc",
    "abged",
    "abgcd",
    "fgbc",
    "afgcd",
    "afgedc",
    "abc",
    "abcdefg",
    "abcdfg",
)

# The fake microphone's tone (`tone_wav`), and the one --alter-tone swaps in
# for it.
MIC_RATE = 48000
MIC_TONES = ((440, 2.0), (880, 2.0))
ALTERED_TONES = ((494, 2.0), (988, 2.0))


def camera_cells(n):
    """The cells, 1 white and 0 black, that say the number `n` (0 to 4095): the stage's clock
    strip's layout (tools/suite/stage/index.html, stripCells) with 12 bits."""
    bits = [(n >> (CELL_BITS - 1 - k)) & 1 for k in range(CELL_BITS)]
    return [1, 0] + bits + [sum(bits) % 2, 0, 1]


def cells_number(bits):
    """The number a row of cells says, or None where its ends or its parity are wrong."""
    if not bits or len(bits) < 6 or bits[:2] != [1, 0] or bits[-2:] != [0, 1]:
        return None
    count = bits[2:-3]
    if sum(count) % 2 != bits[-3]:
        return None
    value = 0
    for bit in count:
        value = value * 2 + bit
    return value


def cell_bits(lumas):
    """The bits of cells read as their middles' luma: white from 160, black to 96, and None for
    a row with a cell between, which no codec's loss makes of black or white."""
    bits = []
    for luma in lumas:
        if luma >= 160:
            bits.append(1)
        elif luma <= 96:
            bits.append(0)
        else:
            return None
    return bits


def cell_centres_x(width):
    """The middles of the cells across a picture `width` pixels wide, in its pixels.

    >>> cell_centres_x(640)[:3], cell_centres_x(320)[:3]
    ([32, 68, 104], [16, 34, 52])
    """
    return [
        int((CELL_X0 + (i + 0.5) * CELL) * width / CAMERA_W)
        for i in range(CELL_COUNT)
    ]


def ycbcr(rgb):
    """An sRGB colour as BT.601's YCbCr in its limited range, which is how a camera's I420 is read
    unless it says otherwise.

    >>> ycbcr((200, 40, 40)), ycbcr((0, 0, 0)), ycbcr((255, 255, 255))
    ((91, 104, 198), (16, 128, 128), (235, 128, 128))
    """
    r, g, b = (v / 255 for v in rgb)
    return (
        round(16 + 65.481 * r + 128.553 * g + 24.966 * b),
        round(128 - 37.797 * r - 74.203 * g + 112.0 * b),
        round(128 + 112.0 * r - 93.786 * g - 18.214 * b),
    )


def _fill(plane, stride, x, y, w, h, value):
    run = bytes([value]) * w
    for row in range(y, y + h):
        plane[row * stride + x : row * stride + x + w] = run


def _digit_rects(digit):
    """The segments of a seven-segment digit as rectangles (x, y, w, h) in its box."""
    t, w, h, half = DIGIT_T, DIGIT_W, DIGIT_H, DIGIT_H // 2
    side = half - t - t // 2
    rects = {
        "a": (t, 0, w - 2 * t, t),
        "b": (w - t, t, t, side),
        "c": (w - t, half + t // 2, t, side),
        "d": (t, h - t, w - 2 * t, t),
        "e": (0, half + t // 2, t, side),
        "f": (0, t, t, side),
        "g": (t, half - t // 2, w - 2 * t, t),
    }
    return [rects[s] for s in DIGIT_SEGMENTS[digit]]


def camera_frame(n):
    """Frame `n` of the fake camera as I420 (its Y, Cb and Cr planes): its number as cells and as
    three digits, and the colour patches, on grey."""
    w, h = CAMERA_W, CAMERA_H
    luma = bytearray([GROUND]) * (w * h)
    blue = bytearray([128]) * (w * h // 4)
    red = bytearray([128]) * (w * h // 4)
    for i, bit in enumerate(camera_cells(n)):
        _fill(
            luma,
            w,
            CELL_X0 + i * CELL,
            CELL_Y0,
            CELL,
            CELL,
            WHITE if bit else BLACK,
        )
    digits = f"{n % 1000:03d}"
    x0 = (w - (len(digits) * DIGIT_W + (len(digits) - 1) * DIGIT_GAP)) // 2
    for k, digit in enumerate(digits):
        for x, y, dw, dh in _digit_rects(int(digit)):
            _fill(
                luma,
                w,
                x0 + k * (DIGIT_W + DIGIT_GAP) + x,
                DIGIT_Y0 + y,
                dw,
                dh,
                WHITE,
            )
    for i, (_, rgb) in enumerate(PATCHES):
        y_, cb, cr = ycbcr(rgb)
        x = PATCH_X0 + i * PATCH_STEP
        _fill(luma, w, x, PATCH_Y0, PATCH, PATCH, y_)
        _fill(blue, w // 2, x // 2, PATCH_Y0 // 2, PATCH // 2, PATCH // 2, cb)
        _fill(red, w // 2, x // 2, PATCH_Y0 // 2, PATCH // 2, PATCH // 2, cr)
    return bytes(luma + blue + red)


def write_y4m(path, frames=CAMERA_LOOP, frozen=False):
    """The fake camera's file: `frames` frames of `camera_frame`, each its own number, or with
    `frozen` every one frame 0's. YUV4MPEG2 as Chrome's file capture reads it (4:2:0, `C420jpeg`).

    >>> import os, tempfile
    >>> path = os.path.join(tempfile.mkdtemp(), 'camera.y4m')
    >>> write_y4m(path, frames=3)
    >>> data = open(path, 'rb').read()
    >>> data.split(b'\\n', 1)[0]
    b'YUV4MPEG2 W640 H480 F30:1 Ip A1:1 C420jpeg'
    >>> data.count(b'FRAME\\n'), len(data) == len(data.split(b'\\n', 1)[0]) + 1 + 3 * (6 + 640 * 480 * 3 // 2)
    (3, True)
    """
    with open(path, "wb") as f:
        f.write(
            f"YUV4MPEG2 W{CAMERA_W} H{CAMERA_H} F{CAMERA_FPS}:1 Ip A1:1 C420jpeg\n".encode()
        )
        still = camera_frame(0) if frozen else None
        for n in range(frames):
            f.write(b"FRAME\n")
            f.write(still or camera_frame(n))


def picture_point(rect, x, y):
    """Where the fake camera's pixel (x, y) is drawn on the remote screen, the camera drawn whole
    over `rect` (x, y, width, height) of it: the nearest pixel.

    >>> picture_point((100, 50, 960, 720), 320, 240), picture_point((0, 0, 640, 480), 32, 58)
    ((580, 410), (32, 58))
    """
    rx, ry, rw, rh = rect
    return (
        int(rx + (x + 0.5) * rw / CAMERA_W),
        int(ry + (y + 0.5) * rh / CAMERA_H),
    )


def camera_strip(rect):
    """The camera's row of cells where the remote screen shows it, for the harness's reader of
    cells (STRIPS_JS): a line across the picture through the cells' middles, the middles' places
    along it, and how far each side of a middle is read.

    >>> camera_strip((100, 50, 960, 720))
    {'name': 'frame', 'x': 100, 'y': 137, 'w': 960, 'centres': [48, 102, 156, 210, 264, 318, 372, 426, 480, 534, 588, 642, 696, 750, 804, 858, 912], 'half': 13}
    """
    rx, _, rw, _ = (round(v) for v in rect)
    _, y = picture_point(rect, 0, CELL_Y0 + CELL // 2)
    return {
        "name": "frame",
        "x": rx,
        "y": y,
        "w": rw,
        "centres": cell_centres_x(rw),
        "half": max(1, int(CELL * rw / CAMERA_W / 4)),
    }


def patch_boxes(rect):
    """Each colour patch's middle half where the remote screen shows it: (name, x0, y0, x1, y1).

    >>> patch_boxes((0, 0, 640, 480))[0]
    ('red', 52, 340, 92, 380)
    """
    out = []
    for i, (name, _) in enumerate(PATCHES):
        x = PATCH_X0 + i * PATCH_STEP
        x0, y0 = picture_point(rect, x + PATCH // 4, PATCH_Y0 + PATCH // 4)
        x1, y1 = picture_point(
            rect, x + 3 * PATCH // 4, PATCH_Y0 + 3 * PATCH // 4
        )
        out.append((name, x0, y0, x1, y1))
    return out


def colour_faults(measured, bound):
    """What is wrong with the patches as the remote screen shows them, `measured` each patch's
    mean colour by name: each has to lie nearest its own colour of the six, and no channel more
    than `bound` levels from it. A codec's loss, or a matrix or range read another way, moves a
    colour some levels; chroma lost or its two halves swapped makes it another of the six, or grey.

    >>> right = dict(PATCHES)
    >>> colour_faults(right, 40)
    []
    >>> colour_faults({**right, 'red': (60, 50, 190)}, 40)
    ['the red patch is (60, 50, 190), nearest the blue one']
    >>> colour_faults({**right, 'green': (60, 150, 60)}, 16)
    ['the green patch is (60, 150, 60), 20 levels from (40, 160, 40) in one channel, more than 16']
    >>> colour_faults({'red': None}, 40)
    ['the red patch was not read']
    """
    faults = []
    colours = dict(PATCHES)
    for name, got in measured.items():
        if got is None:
            faults.append(f"the {name} patch was not read")
            continue
        got = tuple(round(v) for v in got)
        near = min(
            colours,
            key=lambda other: sum(
                (a - b) ** 2 for a, b in zip(got, colours[other])
            ),
        )
        if near != name:
            faults.append(f"the {name} patch is {got}, nearest the {near} one")
            continue
        off = max(abs(a - b) for a, b in zip(got, colours[name]))
        if off > bound:
            faults.append(
                f"the {name} patch is {got}, {off} levels from {colours[name]} in one channel, "
                f"more than {bound}"
            )
    return faults


def camera_faults(seen, seconds, floor, loop=CAMERA_LOOP):
    """What is wrong with the camera's frame numbers as the remote screen showed them over
    `seconds`: `seen` is each number as it was first read, (when in ms, number), in order. The
    numbers have to move on, at least `floor` different ones a second, and never go back but where
    the picture loops (`loop` frames): a step forward is one of less than half a loop, the loop's
    end to its start included. The facts are said as well: how many, the longest a number stood.

    >>> seen = [(1000 + k * 50, k % 240) for k in range(230, 330)]
    >>> faults, facts = camera_faults(seen, 5.0, 10)
    >>> faults, facts['distinct'], facts['back'], facts['longest_ms']
    ([], 100, 0, 50)

    A camera that stands still, or goes back:

    >>> camera_faults([(1000, 7), (6000, 7)], 5.0, 10)[0]
    ['the camera showed 1 different frame number in 5.0 s, 0.2 a second, where 10 a second are held']
    >>> camera_faults([(1000 + k * 40, n) for k, n in enumerate(list(range(50, 100)) + [60, 61])], 2.0, 10)[0]
    ['the camera went back 1 time, the first from 99 to 60']
    """
    numbers = [n for _, n in seen]
    distinct = len(set(numbers))
    back = [
        (a, b)
        for a, b in itertools.pairwise(numbers)
        if (b - a) % loop >= loop // 2
    ]
    times = [t for t, _ in seen]
    facts = {
        "distinct": distinct,
        "changes": max(0, len(seen) - 1),
        "back": len(back),
        "per_second": round(distinct / seconds, 1) if seconds else 0,
        "longest_ms": max(
            (b - a for a, b in itertools.pairwise(times)), default=None
        ),
        "longest_step": max(
            ((b - a) % loop for a, b in itertools.pairwise(numbers)),
            default=None,
        ),
    }
    faults = []
    if seconds and distinct / seconds < floor:
        faults.append(
            f"the camera showed {distinct} different frame number{'' if distinct == 1 else 's'} in "
            f"{seconds} s, {round(distinct / seconds, 1)} a second, where {floor:g} a second are held"
        )
    if back:
        faults.append(
            f"the camera went back {len(back)} time{'' if len(back) == 1 else 's'}, the first from "
            f"{back[0][0]} to {back[0][1]}"
        )
    return faults, facts


def camera_delays(encoded, shown, loop=CAMERA_LOOP, fps=CAMERA_FPS):
    """How long each frame took from the page's encoder to the remote screen, in ms: `encoded` is
    (when, number) of each frame the page encoded, `shown` (when, number) of each the screen first
    showed, both on the page's clock. A number is timed from its first encoding in the half loop
    before it showed, since the picture loops; one never encoded so is left out.

    >>> camera_delays([(100, 5), (133, 6), (166, 6), (200, 7)], [(250, 5), (300, 7), (310, 9)])
    [150, 100]
    >>> camera_delays([(100, 5), (8100, 5)], [(8200, 5)])
    [100]
    """
    half = loop / fps * 1000 / 2
    out = []
    for when, n in shown:
        first = min(
            (t for t, m in encoded if m == n and when - half <= t <= when),
            default=None,
        )
        if first is not None:
            out.append(round(when - first))
    return out


def tone_wav(tones=MIC_TONES, rate=MIC_RATE, level=0.5):
    """The fake microphone's file: each (frequency, seconds) of `tones` in turn, one channel of
    16-bit PCM (RIFF WAVE). Each tone is a whole number of cycles, so the loop Chrome plays has no
    seam.

    >>> wav = tone_wav(((440, 0.5), (880, 0.5)), rate=8000)
    >>> wav[:4], wav[8:16], struct.unpack('<HHIIHH', wav[20:36])
    (b'RIFF', b'WAVEfmt ', (1, 1, 8000, 16000, 2, 16))
    >>> samples = array.array('h', wav[44:])
    >>> len(samples), max(samples), samples[0], samples[3999] < 200
    (8000, 16384, 0, True)
    >>> tone_wav(((441, 0.5),))
    Traceback (most recent call last):
    ...
    ValueError: 441 Hz for 0.5 s is no whole number of cycles
    """
    samples = array.array("h")
    for hz, seconds in tones:
        cycles = hz * seconds
        if abs(cycles - round(cycles)) > 1e-9:
            raise ValueError(
                f"{hz} Hz for {seconds} s is no whole number of cycles"
            )
        frames = round(seconds * rate)
        samples.extend(
            round(level * 32767 * math.sin(2 * math.pi * hz * k / rate))
            for k in range(frames)
        )
    body = samples.tobytes()
    return (
        b"RIFF"
        + struct.pack("<I", 36 + len(body))
        + b"WAVE"
        + b"fmt "
        + struct.pack("<IHHIIHH", 16, 1, 1, rate, rate * 2, 2, 16)
        + b"data"
        + struct.pack("<I", len(body))
        + body
    )


def heard_spans(samples, start, end):
    """What the scene heard from `start` to `end` (ms), as spans: `samples` is (when, peak Hz or
    0 for silence) as read, in order, each holding until the next; the spans are (ms, peak).

    >>> heard_spans([(0, 0), (1000, 440), (3000, 880), (5000, 0)], 500, 4000)
    [(500, 0), (2000, 440), (1000, 880)]
    >>> heard_spans([(0, 440)], 1000, 2000), heard_spans([(5000, 440)], 1000, 2000)
    ([(1000, 440)], [])
    """
    spans = []
    for (t, peak), after in zip(samples, samples[1:] + [(math.inf, None)]):
        a, b = max(t, start), min(after[0], end)
        if b > a:
            spans.append((round(b - a), peak))
    return spans


def mic_faults(samples, phases, bin_hz, want=tuple(hz for hz, _ in MIC_TONES)):
    """What is wrong with what the guest's scene heard, `samples` (when in ms, peak Hz, 0 for
    silence) as the remote screen showed them: in each of `phases`, (name, start ms, end ms, what
    is to be heard), 'silence' is silence, quiet at least 95 % of the time, and 'tones' is the
    microphone's tones, sound at least 80 % of the time, and of that each tone of `want` within a
    bin (`bin_hz`) a fifth at least and the two 85 %.

    >>> tones = [(0, 0), (1000, 439), (3000, 879), (5000, 439), (7000, 879), (9000, 0)]
    >>> mic_faults(tones, [('before', 0, 1000, 'silence'), ('shared', 1000, 9000, 'tones'), ('after', 9000, 12000, 'silence')], 5.9)
    []
    >>> mic_faults(tones, [('shared', 0, 9000, 'tones')], 5.9)
    []
    >>> other = [(0, 494), (2000, 988), (4000, 494)]
    >>> mic_faults(other, [('shared', 0, 6000, 'tones')], 5.9)
    ['shared: 0 % of the sound was at 440 Hz, 0 % at 880 Hz, where a fifth of each and 85 % of the two are held; it was at 494 Hz 67 %, 988 Hz 33 %']
    >>> mic_faults(tones, [('after', 0, 4000, 'silence')], 5.9)
    ['after: sound 75 % of the time, where silence is held: 439 Hz 67 %, 879 Hz 33 %']
    >>> mic_faults([(0, 0)], [('shared', 0, 4000, 'tones')], 5.9)
    ['shared: sound 0 % of the time, where the tones are held']
    """
    faults = []
    for name, start, end, what in phases:
        spans = heard_spans(samples, start, end)
        total = sum(ms for ms, _ in spans)
        loud = [(ms, peak) for ms, peak in spans if peak]
        loud_ms = sum(ms for ms, _ in loud)
        if not total:
            faults.append(f"{name}: nothing was read")
            continue
        by_peak = {}
        for ms, peak in loud:
            by_peak[peak] = by_peak.get(peak, 0) + ms
        heard = (
            ", ".join(
                f"{peak} Hz {round(100 * ms / loud_ms)} %"
                for peak, ms in sorted(by_peak.items(), key=lambda kv: -kv[1])[
                    :4
                ]
            )
            if loud_ms
            else ""
        )
        if what == "silence":
            if loud_ms > 0.05 * total:
                faults.append(
                    f"{name}: sound {round(100 * loud_ms / total)} % of the time, where silence is held: {heard}"
                )
            continue
        if loud_ms < 0.8 * total:
            faults.append(
                f"{name}: sound {round(100 * loud_ms / total)} % of the time, where the tones are held"
            )
            continue
        shares = [
            sum(ms for ms, peak in loud if abs(peak - hz) <= bin_hz + 1)
            / loud_ms
            for hz in want
        ]
        if min(shares) < 0.2 or sum(shares) < 0.85:
            faults.append(
                f"{name}: "
                + ", ".join(
                    f"{round(100 * s)} % of the sound was at {hz} Hz"
                    if i == 0
                    else f"{round(100 * s)} % at {hz} Hz"
                    for i, (hz, s) in enumerate(zip(want, shares))
                )
                + f", where a fifth of each and 85 % of the two are held; it was at {heard}"
            )
    return faults


# The reader of cells off the remote screen, asked of the page at every
# animation frame: for each strip, a line of three pixels' height through its
# cells' middles (window.remoPixels, wherever the page draws), each cell its
# luma averaged over `half` pixels each side of its middle, and the number the
# cells say. The numbers are kept each time one changes, with the moment on the
# wall clock and on the page's own (the page's encoder tap is timed on that
# one); a read in which any strip says no number is counted, never kept.
STRIPS_JS = """
(() => {
  const strips = STRIPS;
  const seen = window.__remoStrips = { samples: [], frames: 0, unreadable: 0, stop: false };
  const decode = (bits) => {
    const n = bits.length;
    if (bits[0] !== 1 || bits[1] !== 0 || bits[n - 2] !== 0 || bits[n - 1] !== 1) return null;
    const count = bits.slice(2, n - 3);
    if (count.reduce((a, b) => a + b, 0) % 2 !== bits[n - 3]) return null;
    return count.reduce((v, b) => v * 2 + b, 0);
  };
  const read = (d, s) => {
    const bits = [];
    for (const c of s.centres) {
      let sum = 0, k = 0;
      for (let x = Math.max(0, c - s.half); x <= Math.min(s.w - 1, c + s.half); x++) {
        for (let row = 0; row < 3; row++) {
          const at = (row * s.w + x) * 4;
          sum += (d[at] + 2 * d[at + 1] + d[at + 2]) / 4;
          k++;
        }
      }
      const luma = sum / k;
      if (luma >= 160) bits.push(1); else if (luma <= 96) bits.push(0); else return null;
    }
    return decode(bits);
  };
  let last = null;
  const tick = async () => {
    if (seen.stop) return;
    seen.frames++;
    try {
      const values = [];
      for (const s of strips) values.push(read(await window.remoPixels(s.x, s.y - 1, s.w, 3), s));
      if (values.some((v) => v === null)) seen.unreadable++;
      else {
        const key = values.join(',');
        if (key !== last) { last = key; seen.samples.push([Date.now(), performance.now(), values]); }
      }
    } catch (_) { seen.unreadable++; }
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  return true;
})()
"""


def strips_js(strips):
    """STRIPS_JS for `strips`, each a dict of name, x, y, w, centres and half (camera_strip)."""
    import json

    return STRIPS_JS.replace("STRIPS", json.dumps(strips))


def stage_strip(place):
    """A strip the stage draws, as its `place` says it (x, y, cell and bits in the screen's
    pixels), for the reader of cells.

    >>> stage_strip({'name': 'peak', 'x': 40, 'y': 100, 'cell': 24, 'bits': 16})['centres'][:3]
    [12, 36, 60]
    """
    cells = place["bits"] + 5
    return {
        "name": place.get("name", ""),
        "x": place["x"],
        "y": place["y"] + place["cell"] // 2,
        "w": cells * place["cell"],
        "centres": [
            (i * place["cell"]) + place["cell"] // 2 for i in range(cells)
        ],
        "half": max(1, place["cell"] // 4),
    }


# Put in the page before it loads: each frame the page hands its camera's H.264
# encoder (WebCodecs' VideoEncoder.encode, which the page calls for each sample
# the remote desktop asks for) is read for the number the fake camera drew in
# it, and kept with the moment, on the page's clock: what the remote screen's
# numbers are timed from. Nothing in the page knows of it. With FREEZE, every
# frame after the first is replaced by the first, so the page answers each
# sample with the same picture: --alter-camera, the check's own check, which
# has to fail.
CAMERA_TAP_JS = """
((freeze) => {
  const tap = window.__remoCamera = { encoded: [], calls: 0, unread: 0, froze: 0 };
  if (typeof VideoEncoder === 'undefined') return;
  const ROW = ROW_FRACTION, CENTRES = CENTRE_FRACTIONS;
  const numberOf = async (frame) => {
    const r = frame.visibleRect || { x: 0, y: 0, width: frame.codedWidth, height: frame.codedHeight };
    const x = r.x & ~1, width = r.width & ~1;
    const y = (r.y + Math.floor(r.height * ROW)) & ~1;
    const options = { rect: { x, y, width, height: 2 } };
    const buffer = new Uint8Array(frame.allocationSize(options));
    const layout = await frame.copyTo(buffer, options);
    const four = /^(RGBA|RGBX|BGRA|BGRX)$/.test(frame.format);
    const bits = [];
    for (const f of CENTRES) {
      const px = Math.floor(f * width);
      const at = layout[0].offset + (four ? px * 4 : px);
      const luma = four ? (buffer[at] + 2 * buffer[at + 1] + buffer[at + 2]) / 4 : buffer[at];
      if (luma >= 160) bits.push(1); else if (luma <= 96) bits.push(0); else return null;
    }
    const n = bits.length;
    if (bits[0] !== 1 || bits[1] !== 0 || bits[n - 2] !== 0 || bits[n - 1] !== 1) return null;
    const count = bits.slice(2, n - 3);
    if (count.reduce((a, b) => a + b, 0) % 2 !== bits[n - 3]) return null;
    return count.reduce((v, b) => v * 2 + b, 0);
  };
  const encode = VideoEncoder.prototype.encode;
  VideoEncoder.prototype.encode = function (frame, options) {
    tap.calls++;
    let sent = frame, made = null;
    try {
      if (freeze) {
        if (!tap.first) tap.first = frame.clone();
        else { made = sent = new VideoFrame(tap.first, { timestamp: frame.timestamp }); tap.froze++; }
      }
      const at = performance.now();
      const probe = sent.clone();
      numberOf(probe).then((n) => { if (n === null) tap.unread++; else tap.encoded.push([at, n]); },
                           () => { tap.unread++; }).finally(() => probe.close());
    } catch (_) { tap.unread++; }
    try {
      return encode.call(this, sent, options);
    } finally {
      if (made) made.close();
    }
  };
})(FREEZE)
"""


def camera_tap_js(freeze):
    """CAMERA_TAP_JS with the fake camera's layout, freezing or not.

    >>> 'const ROW = 0.1208' in camera_tap_js(False), camera_tap_js(True).rstrip().endswith('})(true)')
    (True, True)
    """
    import json

    centres = [
        round((CELL_X0 + (i + 0.5) * CELL) / CAMERA_W, 6)
        for i in range(CELL_COUNT)
    ]
    return (
        CAMERA_TAP_JS.replace(
            "ROW_FRACTION", f"{(CELL_Y0 + CELL / 2) / CAMERA_H:.6f}"
        )
        .replace("CENTRE_FRACTIONS", json.dumps(centres))
        .replace("FREEZE", "true" if freeze else "false")
    )


# The page's Devices, a topic of the session window's Settings
# (static/index.html: the bar's #settingsBtn opens the window, #navDevices
# shows #paneDevices; until 2026-12-04 a popover of the bar's own), and in it
# the switch whose name says `wanted` turned on or off, as a person would:
# Settings pressed to open the window where it is closed and Devices chosen
# where another topic shows, then the switch pressed where it is not already as
# wanted; or, without `press`, the switch's state read and nothing pressed.
# What it finds, and what the pane says, is the answer; nothing of the page's
# internals is read but those elements and the switches in the pane. Shown is
# seen: the window closed keeps its boxes and is hidden by its visibility
# (CSSOM View, checkVisibility), which a test of its boxes alone took for open,
# so that the switch was pressed in a window nobody could see (found
# 2026-12-04).
DEVICES_JS = """
((wanted, on, press) => {
  const settings = document.getElementById('settingsBtn');
  const nav = document.getElementById('navDevices');
  const menu = document.getElementById('paneDevices');
  const shown = (el) => !!el && !el.hidden && el.getClientRects().length > 0 && el.checkVisibility({ visibilityProperty: true });
  const said = () => (menu ? menu.innerText : '').replace(/\\s+/g, ' ').trim().slice(0, 600);
  if (!settings || !nav || !menu) return { found: false, why: "the page's Settings has no Devices" };
  if (!shown(settings)) return { found: false, why: 'the Settings button is not shown' };
  if (press && !shown(menu)) {
    if (!shown(nav)) settings.click();
    if (!shown(nav)) return { found: false, why: 'Settings did not open' };
    nav.click();
  }
  if (press && !shown(menu)) return { found: false, why: 'Settings did not show Devices', said: said() };
  const text = (el) => (el ? el.textContent : '').replace(/\\s+/g, ' ').trim();
  const own = (el) => {
    const parts = [el.getAttribute('aria-label') || ''];
    const by = el.getAttribute('aria-labelledby');
    if (by) parts.push(by.split(/\\s+/).map((id) => text(document.getElementById(id))).join(' '));
    for (const label of el.labels || []) parts.push(text(label));
    return parts.join(' ');
  };
  const controls = [...menu.querySelectorAll('input[type="checkbox"], [role="switch"], button[aria-pressed], button[aria-checked]')];
  const match = new RegExp(wanted, 'i');
  let control = controls.find((el) => match.test(own(el)));
  if (!control) {
    // A switch named by the row it stands in: the smallest row whose words say it.
    const rows = controls.map((el) => [el, el.closest('.prow, .entry, .selrow, label, li, div')])
      .filter(([, row]) => row && match.test(text(row)));
    rows.sort((a, b) => text(a[1]).length - text(b[1]).length);
    control = rows.length ? rows[0][0] : null;
  }
  if (!control) return { found: false, why: `no switch in Devices is named ${wanted}`, said: said() };
  const state = () => (control.matches('input') ? control.checked
    : (control.getAttribute('aria-checked') || control.getAttribute('aria-pressed')) === 'true');
  if (control.disabled || control.getAttribute('aria-disabled') === 'true') {
    return { found: true, disabled: true, on: state(), said: said() };
  }
  if (press && state() !== on) control.click();
  return { found: true, on: state(), said: said() };
})(WANTED, ON, PRESS)
"""


def devices_js(wanted, on, press=True):
    """DEVICES_JS for the switch named `wanted`, to be turned `on`, or only read.

    >>> devices_js('Share camera', True).rstrip().endswith('})("Share camera", true, true)')
    True
    >>> devices_js('Share microphone', False, press=False).rstrip().endswith('})("Share microphone", false, false)')
    True
    """
    import json

    return DEVICES_JS.replace(
        "WANTED, ON, PRESS",
        f"{json.dumps(wanted)}, {'true' if on else 'false'}, "
        f"{'true' if press else 'false'}",
    )


# The session window closed again, where it is open: by Settings, which closes
# what it opened.
DEVICES_CLOSE_JS = """
(() => {
  const settings = document.getElementById('settingsBtn');
  const menu = document.getElementById('paneDevices');
  if (settings && menu && !menu.hidden && menu.checkVisibility({ visibilityProperty: true })) settings.click();
  return true;
})()
"""


# The session bar's mark for the devices (static/input.mjs's devicesMarker),
# there only while something is shared: whether it shows, its name, its picture
# and its light.
MARK_JS = """
(() => {
  const mark = document.getElementById('devicesMarker');
  if (!mark) return null;
  return { shown: !mark.hidden && mark.getClientRects().length > 0, name: mark.getAttribute('aria-label') || '',
           icon: mark.dataset.icon || '', lit: mark.dataset.lit === 'true' };
})()
"""


def mark_faults(mark, device, in_use):
    """What the session bar's mark has wrong, as MARK_JS read it, while `device` ('camera' or
    'microphone') is shared, in use by the remote desktop or not, or with `device` None while
    nothing is shared: the mark is on the bar only while something is shared, shows what, and is
    lit while the remote desktop uses it.

    >>> mark_faults({'shown': True, 'name': 'Camera in use', 'icon': 'camera', 'lit': True}, 'camera', True)
    []
    >>> mark_faults({'shown': True, 'name': 'Camera shared', 'icon': 'camera', 'lit': False}, 'camera', False)
    []
    >>> mark_faults({'shown': False, 'name': 'Devices', 'icon': 'camera', 'lit': False}, None, False)
    []
    >>> mark_faults({'shown': False, 'name': 'Devices', 'icon': '', 'lit': False}, 'camera', True)
    ['the session bar shows no mark while the camera is shared']
    >>> mark_faults({'shown': True, 'name': 'Camera shared', 'icon': 'camera', 'lit': False}, 'camera', True)
    ["the session bar's mark says 'Camera shared', its light off, while the camera is in use"]
    >>> mark_faults({'shown': True, 'name': 'Microphone in use', 'icon': 'microphone', 'lit': True}, 'camera', True)
    ["the session bar's mark shows a microphone, as 'Microphone in use', while the camera is in use"]
    >>> mark_faults({'shown': True, 'name': 'Camera in use', 'icon': 'camera', 'lit': True}, None, False)
    ["the session bar's mark still shows, as 'Camera in use', with nothing shared"]
    >>> mark_faults(None, 'camera', True)
    ['the page has no mark for the devices on its session bar']
    """
    if not isinstance(mark, dict):
        return ["the page has no mark for the devices on its session bar"]
    name = mark.get("name")
    if device is None:
        return (
            [
                f"the session bar's mark still shows, as {name!r}, with nothing shared"
            ]
            if mark.get("shown")
            else []
        )
    if not mark.get("shown"):
        return [f"the session bar shows no mark while the {device} is shared"]
    state = "in use" if in_use else "shared"
    if mark.get("icon") != device:
        return [
            f"the session bar's mark shows a {mark.get('icon') or 'nothing'}, as {name!r}, while the {device} is {state}"
        ]
    if bool(mark.get("lit")) != bool(in_use) or not str(
        name
    ).lower().startswith(f"{device} {state}"):
        return [
            "the session bar's mark says {!r}, its light {}, while the {} is {}".format(
                name, "on" if mark.get("lit") else "off", device, state
            )
        ]
    return []


# What a camera its connection shares was offered as at the sign-in, for a
# connection that has what the fake camera gives (`REMEMBERED_TYPES`,
# static/input.mjs's cameraTypesKept of it): whether the browser lets the page
# use cameras with no question (Permissions' query), and Logs' lines of the
# camera before the remote desktop first started its stream, the engine's
# `opened at` (the camera turned on) and the page's `shared`.
REMEMBERED_TYPES = [
    [CAMERA_W, CAMERA_H, CAMERA_FPS],
    [CAMERA_W // 2, CAMERA_H // 2, CAMERA_FPS],
]
SIGN_IN_JS = """
(async () => {
  let allowed = 'unknown';
  try { allowed = (await navigator.permissions.query({ name: 'camera' })).state; } catch (_) { /* unknown */ }
  const lines = [...document.querySelectorAll('#detailsLines li')].map((li) => li.textContent.replace(/\\s+/g, ' '));
  const started = lines.findIndex((line) => /camera \\d+ stream \\d+ started/.test(line));
  const before = started < 0 ? lines : lines.slice(0, started);
  return { allowed, started: started >= 0, opened: before.filter((line) => /camera: opened at/.test(line)).length,
           shared: before.filter((line) => /camera \\d+ shared:/.test(line)).length };
})()
"""


def sign_in_faults(how):
    """What a sign-in that shared the camera by itself has wrong, as SIGN_IN_JS read it: in a
    browser that already lets the page use cameras, a camera whose connection keeps what it gives
    is offered without being turned on, and opened only when the remote desktop takes pictures.
    A browser that would ask is asked, the camera opened for it, which is no fault.

    >>> sign_in_faults({'allowed': 'granted', 'started': True, 'opened': 0, 'shared': 1})
    []
    >>> sign_in_faults({'allowed': 'granted', 'started': True, 'opened': 0, 'shared': 2})
    []
    >>> sign_in_faults({'allowed': 'prompt', 'started': True, 'opened': 1, 'shared': 1})
    []
    >>> sign_in_faults({'allowed': 'granted', 'started': True, 'opened': 2, 'shared': 2})
    ['the page turned the camera on 2 times before the remote desktop used it, in a browser that already lets it use cameras']
    >>> sign_in_faults({'allowed': 'granted', 'started': True, 'opened': 0, 'shared': 0})
    ["Logs has no line of the camera shared before the remote desktop's stream started"]
    >>> sign_in_faults({'allowed': 'granted', 'started': False, 'opened': 0, 'shared': 1})
    ["Logs has no line of the remote desktop's stream started"]
    >>> sign_in_faults(None)
    ['the page said nothing of how the camera was shared at the sign-in']
    """
    if not isinstance(how, dict):
        return [
            "the page said nothing of how the camera was shared at the sign-in"
        ]
    if not how.get("started"):
        return ["Logs has no line of the remote desktop's stream started"]
    if not how.get("shared"):
        return [
            "Logs has no line of the camera shared before the remote desktop's stream started"
        ]
    opened = how.get("opened") or 0
    if how.get("allowed") == "granted" and opened:
        return [
            "the page turned the camera on {} time{} before the remote desktop used it, in a browser that already "
            "lets it use cameras".format(opened, "" if opened == 1 else "s")
        ]
    return []


# Each colour patch's mean colour where the remote screen shows it, read off
# the page's canvas (window.remoPixels): (red, green, blue) by name, or null
# for a box with no pixel.
PATCHES_JS = """
(async (boxes) => {
  const out = {};
  for (const [name, x0, y0, x1, y1] of boxes) {
    const d = await window.remoPixels(x0, y0, Math.max(1, x1 - x0), Math.max(1, y1 - y0));
    let r = 0, g = 0, b = 0, n = 0;
    for (let i = 0; i < d.length; i += 4) { r += d[i]; g += d[i + 1]; b += d[i + 2]; n++; }
    out[name] = n ? [r / n, g / n, b / n] : null;
  }
  return out;
})(BOXES)
"""


def patches_js(boxes):
    """PATCHES_JS for `boxes` (patch_boxes)."""
    import json

    return PATCHES_JS.replace("BOXES", json.dumps(boxes))


def mean_colours(reads):
    """The patches' colours over several reads of PATCHES_JS, each patch the mean of its reads.

    >>> mean_colours([{'red': [200, 40, 40], 'blue': None}, {'red': [202, 42, 38], 'blue': [40, 60, 200]}])
    {'red': (201.0, 41.0, 39.0), 'blue': (40.0, 60.0, 200.0)}
    """
    out = {}
    for name in dict.fromkeys(name for read in reads for name in read):
        got = [read[name] for read in reads if read.get(name)]
        out[name] = (
            tuple(
                round(sum(c[i] for c in got) / len(got), 1) for i in range(3)
            )
            if got
            else None
        )
    return out


def window_of(samples, start, end):
    """The numbers read from `start` to `end` (ms), each (when, number): the one showing at
    `start`, as at `start`, and each read after it until `end`.

    >>> window_of([(0, 5), (900, 6), (1500, 7), (3000, 9)], 1000, 2000)
    [(1000, 6), (1500, 7)]
    >>> window_of([(1500, 7)], 1000, 2000)
    [(1500, 7)]
    """
    before = [s for s in samples if s[0] <= start]
    inside = [s for s in samples if start < s[0] <= end]
    return ([(start, before[-1][1])] if before else []) + inside
