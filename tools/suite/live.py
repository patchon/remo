#!/usr/bin/env python3
"""The test suite's live checks: the page as it ships, signed in to a real
server through a proxy of its own, and held to what the server's own side
says it got (docs/design/2026-11-17-the-test-suite.md, layer 2).

    RDP_HOST=... RDP_PORT=3389 RDP_USER=... RDP_PASSWORD=... RDP_SERVER_PIN=sha256//... \\
    python3 tools/suite/live.py input --stage-listen ADDRESS:PORT \\
        --start 'COMMAND that shows {url} full screen in the guest' [--stop 'COMMAND']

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

A mark is a cross in its button's colour through a black pixel, on white:

    >>> kind_of((0, 0, 0)), kind_of((224, 0, 0)), kind_of((0, 160, 0)), kind_of((0, 0, 224)), kind_of((255, 255, 255))
    ('black', 'left', 'middle', 'right', 'white')
    >>> kind_of((120, 120, 120)) is None
    True
    >>> mark_samples(0, 0, 1280, 800)
    [((0, 0), 'centre'), ((8, 0), 'arm'), ((0, 8), 'arm'), ((8, 8), 'white')]
    >>> len(mark_samples(640, 400, 1280, 800))
    9
"""
import argparse
import json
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


def key_faults(sent, said):
    """What is wrong with the key events the guest said for the keys `sent`,
    each (code, whether Shift was held): a keydown and a keyup of that code,
    with Shift as it was. Shift's own events are not counted."""
    got = [e for e in in_order(said, 'key') if not str(e.get('code', '')).startswith('Shift')]
    faults = []
    for i, (code, shift) in enumerate(sent):
        mine = got[i * 2:i * 2 + 2]
        name = f'key {i + 1} {code}' + (' with Shift' if shift else '')
        if len(mine) < 2:
            faults.append(f'{name}: the guest got {len(mine)} of its 2 events')
            continue
        for event, kind in zip(mine, ('keydown', 'keyup')):
            if (event.get('type'), event.get('code')) != (kind, code):
                faults.append(f"{name}: the guest got {event.get('type')} {event.get('code')}")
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


def input_check(args, out):
    """The `input` check: the report, with `passed`."""
    os.makedirs(out, mode=0o700, exist_ok=True)
    scratch = tempfile.mkdtemp(prefix='remo-suite-')
    report = {'check': 'input', 'server': args.server, 'scale': args.scale, 'passed': False, 'faults': []}
    stage = proxy = cdp = None
    host, port = os.environ['RDP_HOST'], int(os.environ.get('RDP_PORT') or 3389)
    try:
        stage = Stage(args.stage_listen)
        proxy_port = free_port()
        proxy_log = open(os.path.join(out, 'proxy.log'), 'w')  # noqa: SIM115
        proxy = subprocess.Popen(
            [os.path.join(ROOT, 'target', 'release', 'remo-proxy'), '--listen', f'127.0.0.1:{proxy_port}',
             '--allow-cidr', f'{host}/32:{port}', '--server-pin', os.environ['RDP_SERVER_PIN']],
            stdout=proxy_log, stderr=proxy_log)
        width, height = args.width, args.height
        argv = ['google-chrome', '--no-sandbox', '--no-first-run', '--remote-debugging-pipe',
                '--user-data-dir=' + os.path.join(scratch, 'chrome-profile'),
                f'--window-size={width + 40},{height + 120}', '--disable-background-timer-throttling',
                '--disable-renderer-backgrounding', '--headless=new', 'about:blank']
        cdp = br.Cdp(argv, open(os.path.join(out, 'chrome.log'), 'w'))  # noqa: SIM115
        page = br.Page(cdp, os.path.join(out, 'console.log'))
        if args.scale != 1:
            page.call('Emulation.setDeviceMetricsOverride', br.device_metrics(args.scale))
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
                                clipboard_controls=None, clipboard_auto=False, audio=False)
        if not br.connect(page, ns, os.environ['RDP_PASSWORD']):
            raise RuntimeError(f'the page did not sign in: {page.status()}')
        note('signed in; starting the scene')
        url = record.stage_url(args.stage_listen, 'input')
        subprocess.run(args.start.replace('{url}', url), shell=True, check=True)
        if not stage.wait_for(lambda said: any(e.get('what') == 'ready' for e in said), 90):
            raise RuntimeError('the guest did not open the stage')
        ready = next(e for e in stage.said if e.get('what') == 'ready')
        size = page.canvas_size()
        report['guest'] = {k: ready.get(k) for k in ('width', 'height', 'ratio', 'focus')}
        report['canvas'] = size
        if (ready.get('width'), ready.get('height')) != (size['w'], size['h']):
            raise RuntimeError('the scene is {}x{} of the screen\'s pixels and the desktop {}x{}: a press could not '
                               'be held to its pixel'.format(ready.get('width'), ready.get('height'),
                                                             size['w'], size['h']))
        if ready.get('ratio') != args.scale:
            raise RuntimeError('the guest shows the scene at a ratio of {}, and the page asked for {}'.format(
                ready.get('ratio'), args.scale))
        # The scene's page has drawn; let its first picture reach the canvas.
        time.sleep(1.5)

        sent = presses(size['w'], size['h'])
        for i, (x, y, button) in enumerate(sent):
            bit = BUTTONS[button][0]
            near = x - 6 if x >= 6 else x + 6
            # `--shift` makes each press beside where it is said to be made:
            # the check's own check, which has to fail.
            at = min(max(x + args.shift, 0), size['w'] - 1)
            mouse(page, 'mouseMoved', near, y)
            time.sleep(0.05)
            mouse(page, 'mouseMoved', at, y)
            time.sleep(0.05)
            mouse(page, 'mousePressed', at, y, button, bit, 1)
            time.sleep(0.06)
            mouse(page, 'mouseReleased', at, y, button, 0, 1)
            want = (i + 1) * 2
            if not stage.wait_for(lambda said, want=want: len(
                    [e for e in said if e.get('what') == 'pointer' and e.get('type') != 'dblclick']) >= want,
                                  SAID_WITHIN_S):
                note(f'press {i + 1} at ({x}, {y}) {button}: the guest did not say it within {SAID_WITHIN_S} s')
        report['faults'] += press_faults(sent, stage.take(0.3))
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
        report['faults'] += key_faults(KEYS, stage.take(0.3))
        report['keys'] = len(KEYS)

        # The marks, once the picture has stood for a moment.
        time.sleep(1.5)
        report['faults'] += mark_faults(page, sent, size['w'], size['h'])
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
        if cdp:
            cdp.close()
        if proxy:
            proxy.terminate()
            proxy.wait(5)
        if args.stop:
            subprocess.run(args.stop, shell=True, check=False)
        if stage:
            report['said'] = len(stage.take())
            with open(os.path.join(out, 'said.json'), 'w') as f:
                json.dump(stage.said, f, indent=1)
            stage.close()
        shutil.rmtree(scratch, ignore_errors=True)
    with open(os.path.join(out, 'report.json'), 'w') as f:
        json.dump(report, f, indent=1)
    for dirpath, _, names in os.walk(out):
        for name in names:
            os.chmod(os.path.join(dirpath, name), 0o600)
    return report


def main():
    ap = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    sub = ap.add_subparsers(dest='what', required=True)
    inp = sub.add_parser('input', help='presses, the wheel and keys through the page, held to what the guest got')
    inp.add_argument('--stage-listen', required=True, metavar='ADDRESS:PORT',
                     help='where the stage is served: an address of this machine the guest reaches')
    inp.add_argument('--start', required=True, help="a command that shows {url} full screen in the guest's browser")
    inp.add_argument('--stop', help='a command that puts the guest back, run when the check is over')
    inp.add_argument('--server', default='', help='what is checked, for the report and the run\'s name')
    inp.add_argument('--width', type=int, default=1280, help='the size asked for, as it looks (%(default)s)')
    inp.add_argument('--height', type=int, default=800)
    inp.add_argument('--scale', type=float, default=1,
                     help='show the page this devicePixelRatio, so that it asks for a desktop of that many '
                          'pixels to each of its own, and a pointer has to reach every one of them (1)')
    inp.add_argument('--shift', type=int, default=0, metavar='PIXELS',
                     help='press this far to the right of where each press is held to be: the check\'s own '
                          'check, which has to fail')
    inp.add_argument('--out', help='where the run is written (recordings/runs/<time> by default)')
    ap.add_argument('--verbose', action='store_true')
    args = ap.parse_args()
    harness_log.setup(verbose=args.verbose)
    for name in ('RDP_HOST', 'RDP_USER', 'RDP_PASSWORD', 'RDP_SERVER_PIN'):
        if not os.environ.get(name):
            ap.error(f'{name} is not set (the sign-in is the RDP_* variables\')')
    out = args.out or os.path.join(ROOT, 'recordings', 'runs', time.strftime('%Y%m%d-%H%M%S'))
    report = input_check(args, os.path.join(out, f'live-{args.server or "server"}-input'))
    for fault in report['faults']:
        print('  ' + fault)
    print('{}  {} input: {}'.format(
        'pass' if report['passed'] else 'FAIL', args.server or os.environ['RDP_HOST'],
        report.get('error') or '{} presses, {} keys, the wheel {}; {} faults'.format(
            report.get('presses'), report.get('keys'), report.get('wheel'), len(report['faults']))))
    print(f'the run is in {out}')
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    sys.exit(main())
