#!/usr/bin/env python3
"""The test suite's `program` check (docs/design/2026-12-28-one-program-in-the-tab.md): one Windows
program opened in place of the desktop, held to what the guest says runs there.

    RDP_HOST=... RDP_PORT=3389 RDP_USER=... RDP_PASSWORD=... RDP_SERVER_PIN=sha256//... \\
    python3 tools/suite/live.py program --program notepad --guest-program 'COMMAND that runs
        tools/suite/program_guest.ps1 in the guest and prints its lines' [--desktop]

The guest is a Windows computer whose list of allowed programs (TSAppAllowList) has the program
under the name `--program` gives, the name of its process too. The connection opens it, and in one
browser:

- **the program is there and no desktop is**: by the guest, one process of it in one session of
  the account's, and no Explorer; by the page, its words over the stage until the program's window
  is there, and then a picture with next to nothing black round it;
- **every text pasted arrives**: ten different ones, each copied here and pasted there with the
  keyboard at once, then cut there and held to what comes back. Windows pasted nothing, or the copy
  before, while the page let Ctrl+V go before the server had the text
  (docs/design/2026-12-28-a-paste-that-waits-for-the-clipboard.md);
- **a second sign-in brings the same one back**: the guest names the same process, and no other;
- **minimised by its own button, it comes back**, and with the keyboard: the Alt+F4 that follows
  has to reach it;
- **closed with Alt+F4, the page says so**, and Start again starts a new one in the same session;
- **closed for good, Windows disconnects the session by itself**, and the card says the program
  closed;
- **a program the server does not allow** ends in the card's own words for it.

`--desktop` leaves One program off, so that the desktop opens: the check's own check, which has to
fail.

What the guest says, and what is wrong with it:

    >>> one = {'session': [['3', 'Active']], 'program': [['3', '4711']], 'done': [['']]}
    >>> running_faults(one)
    []
    >>> running_faults({'session': [['3', 'Active']], 'desktop': [['3']], 'done': [['']]})
    ['0 of the program run, not 1', 'the desktop is there as well']
    >>> twice = {**one, 'program': [['3', '4711'], ['3', '4712']]}
    >>> running_faults(twice, same='4711')
    ['2 of the program run, not 1']
    >>> running_faults(one, same='99'), running_faults(one, same='4711')
    (['the program is another one than before'], [])

The share of a picture that is black, as the desktop behind a window that does not fill it is:

    >>> black_share(bytes(3) * 3 + bytes([0, 0, 1]))
    0.75

What came back of the texts pasted, and what is wrong with it:

    >>> paste_fault(["a1 ", "b2 ", "c3 "], "a1 b2 c3 ")
    >>> paste_fault(["a1 ", "b2 ", "c3 "], "a1 a1 c3 ")
    '3 texts pasted, and what came back lacks 1 of them: number 2'
    >>> paste_fault(["a1 ", "b2 "], "a1 b2 b2 ")
    '2 texts pasted, and what came back has them in another order or more than once'
"""

import json
import os
import time

import live_print  # beside this file: the guest's command, its lines, a click

# How long the program may take to be there, and to be said to be closed; and
# how long Windows takes to end a session whose last window closed (19 to 24 s
# on Windows 10, 11, Server 2019 and Server 2025).
START_S = 40
CLOSED_S = 10
ENDED_S = 60
# A window made to fill the desktop leaves nothing black but its own text.
BLACK_MOST = 0.1
# The middle of a window's own minimise button, from its top right corner in the page's pixels:
# the second of three buttons 46 wide (Windows 10, 11, Server 2019 and 2025).
MINIMISE_AT = (115, 16)
NOT_ALLOWED = "remo-no-such-program"
# The texts pasted one after another, and how long each has to arrive.
PASTES = 10
PASTE_S = 0.8

STAGE_JS = """(() => {
  const view = document.getElementById('loading');
  const spans = document.getElementById('loadingStage').children;
  return { over: !view.hidden && !view.classList.contains('leaving'), mode: view.dataset.mode,
           words: spans.length ? spans[spans.length - 1].textContent : '' };
})()"""
CARD_JS = """({ title: document.getElementById('msgTitle').textContent,
  hint: document.getElementById('msgHint').textContent, shown: !document.getElementById('msgBox').hidden })"""
CANVAS_JS = """(() => {
  const at = document.getElementById('rdp-canvas').getBoundingClientRect();
  return { right: at.right, top: at.top };
})()"""
AGAIN_JS = """(() => {
  const at = document.getElementById('programAgain').getBoundingClientRect();
  return { x: at.x + at.width / 2, y: at.y + at.height / 2, width: at.width };
})()"""


def add_parser(sub):
    """The `program` check's command line, on live.py's subcommands."""
    one = sub.add_parser(
        "program",
        help="one Windows program in place of the desktop, held to what the guest says runs there",
    )
    one.add_argument(
        "--program",
        default="notepad",
        help="the program's name on the server's list, and its process's (%(default)s)",
    )
    one.add_argument(
        "--guest-program",
        required=True,
        metavar="COMMAND",
        help="a command that runs tools/suite/program_guest.ps1 in the guest and prints its lines "
        "(the lab's program-guest)",
    )
    one.add_argument(
        "--desktop",
        action="store_true",
        help="open the whole desktop: the check's own check, which has to fail",
    )
    live_print.add_common(one)


def summary(report):
    """The check's one line."""
    return "{} there in {} s, back in {} s, session ended {} s after it closed; {} faults".format(
        report.get("program"),
        report.get("start_s"),
        report.get("back_s"),
        report.get("ended_s"),
        len(report["faults"]),
    )


def running_faults(said, same=None):
    """What runs in the guest, other than one of the program and no desktop; and with `same`, a
    process id, other than that very one."""
    faults = []
    programs = said.get("program", [])
    if len(programs) != 1:
        faults.append(f"{len(programs)} of the program run, not 1")
    elif same is not None and programs[0][1] != same:
        faults.append("the program is another one than before")
    if said.get("desktop"):
        faults.append("the desktop is there as well")
    return faults


def black_share(rgb):
    """The share of a picture's pixels that are black."""
    size = len(rgb) // 3
    black = sum(
        1
        for at in range(0, size * 3, 3)
        if rgb[at] == rgb[at + 1] == rgb[at + 2] == 0
    )
    return black / size if size else 1.0


def paste_fault(texts, back):
    """What is wrong with `back`, the document after `texts` were pasted into it one by one."""
    if back == "".join(texts):
        return None
    lost = [str(n) for n, text in enumerate(texts, 1) if text not in back]
    what = f"{len(texts)} texts pasted, and what came back "
    if lost:
        return what + f"lacks {len(lost)} of them: number {', '.join(lost)}"
    return what + "has them in another order or more than once"


def alt_f4(page):
    """Alt+F4, as a keyboard makes it."""
    import browser_repro as br  # on the path once live.py has run

    br.key_event(page, "keyDown", "AltLeft", "Alt", 18, modifiers=1)
    br.key_event(page, "keyDown", "F4", "F4", 115, modifiers=1)
    br.key_event(page, "keyUp", "F4", "F4", 115, modifiers=1)
    br.key_event(page, "keyUp", "AltLeft", "Alt", 18)


def program_check(args, out):
    """The `program` check: the report, with `passed`."""
    # beside this file; imported here, since live.py imports this module for
    # its command line
    import browser_repro as br
    import live

    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {
        "check": "program",
        "server": args.server,
        "program": args.program,
        "passed": False,
        "faults": [],
        "desktop": args.desktop,
    }
    faults = report["faults"]
    session = live.Live(args, out, report)

    def guest():
        return live_print.ask_guest(args.guest_program)

    def settled():
        """What the guest says once a program's own launcher has gone: Windows 11's notepad.exe
        starts the Notepad of its store and ends, two processes of the one name for a moment."""
        for _ in range(4):
            said = guest()
            if not running_faults(said):
                break
            time.sleep(1)
        return said

    def shown(what):
        """Seconds until the stage shows the program, the words over it meanwhile kept."""
        began = time.monotonic()
        words = []
        while time.monotonic() - began < START_S:
            stage = session.page.evaluate(STAGE_JS)
            if not stage["over"]:
                report.setdefault("words", {})[what] = words
                return round(time.monotonic() - began, 1)
            if stage["words"] not in words:
                words.append(stage["words"])
            time.sleep(0.05)
        raise RuntimeError(f"{what}: the stage still says {words}")

    def closed():
        """The program closed, and the page's word of it waited for."""
        alt_f4(session.page)
        if not live.wait_until(
            lambda: session.page.evaluate(STAGE_JS)["mode"] == "closed",
            CLOSED_S,
        ):
            raise RuntimeError("the page does not say the program is closed")

    try:
        entry = {
            "openProgram": not args.desktop,
            "programName": args.program,
        }
        session.open(None, clipboard="both", saved=entry)
        page = session.page
        report["start_s"] = shown("start")
        said = settled()
        faults += running_faults(said)
        width, height, rgb = live.held_pixels(page)
        report["canvas"] = [width, height]
        report["black"] = round(black_share(rgb), 3)
        if report["black"] > BLACK_MOST:
            faults.append(
                f"{report['black']:.0%} of the picture is black round the program"
            )
        live.save_canvas(page, os.path.join(out, "program.png"))
        if faults:
            raise RuntimeError("the program is not there as it should be")
        first = said["program"][0][1]
        live.note(f"there in {report['start_s']} s; pasting into it")

        # Windows 11's Notepad does not take keys yet as its window comes.
        time.sleep(1)
        texts = [f"paste {n} of {PASTES} " for n in range(1, PASTES + 1)]
        for text in texts:
            br.local_clipboard(page, text)
            br.press_chord(page, ["Control"], "KeyV", ["paste"])
            time.sleep(PASTE_S)
        br.press_chord(page, ["Control"], "KeyA")
        br.press_chord(page, ["Control"], "KeyX")
        time.sleep(1.5)
        fault = paste_fault(texts, br.local_clipboard(page))
        if fault:
            faults.append(fault)
        live.note(fault or f"{PASTES} texts pasted; signing in again")

        session.sign_in_again()
        report["back_s"] = shown("back")
        # A second copy comes a moment after the first is back.
        time.sleep(3)
        faults += [
            f"the second sign-in: {fault}"
            for fault in running_faults(guest(), same=first)
        ]
        live.note(f"back in {report['back_s']} s; minimising it")

        corner = page.evaluate(CANVAS_JS)
        live_print.click(
            page,
            corner["right"] - MINIMISE_AT[0],
            corner["top"] + MINIMISE_AT[1],
        )
        time.sleep(2)
        report["minimised_black"] = round(
            black_share(live.held_pixels(page)[2]), 3
        )
        if report["minimised_black"] > BLACK_MOST:
            faults.append("minimised, it did not come back")
        live.note("minimised and back; closing it")

        closed()
        left = guest()
        if left.get("program"):
            faults.append(
                "the page says it is closed and the guest that it runs"
            )
        button = page.evaluate(AGAIN_JS)
        if not button["width"]:
            raise RuntimeError("no Start again to press")
        live_print.click(page, button["x"], button["y"])
        report["again_s"] = shown("again")
        faults += [
            f"started again: {fault}" for fault in running_faults(settled())
        ]
        # Windows 11's Notepad does not take keys yet as its window comes.
        time.sleep(2)
        live.note("started again; closing it for good")

        closed()
        began = time.monotonic()
        if not live.wait_until(
            lambda: page.evaluate(CARD_JS)["shown"], ENDED_S
        ):
            raise RuntimeError("the session did not end by itself")
        report["ended_s"] = round(time.monotonic() - began, 1)
        report["card"] = page.evaluate(CARD_JS)
        if report["card"]["title"] != "The program is closed":
            faults.append(f"the card says {report['card']['title']!r}")
        # Disconnected, not signed out: Windows keeps the account signed in
        # unless a policy of its own says otherwise.
        report["left"] = [state for _, state in guest().get("session", [])]
        if "Active" in report["left"]:
            faults.append("the session goes on there")
        live.note("the session ended; asking for a program it does not allow")

        asked, url = session.asked
        page.evaluate(
            live.SAVE_ENTRY_JS
            % json.dumps(
                {
                    "id": 1,
                    "name": "saved",
                    "host": asked.host,
                    "port": asked.port,
                    "user": asked.user,
                    **entry,
                    "programName": NOT_ALLOWED,
                }
            ),
            await_promise=True,
        )
        page.navigate(url)
        # The session may be over before it is seen live.
        br.connect(page, asked, os.environ["RDP_PASSWORD"])
        live.wait_until(lambda: page.evaluate(CARD_JS)["shown"], START_S)
        report["refused"] = page.evaluate(CARD_JS)
        if NOT_ALLOWED not in report["refused"]["hint"]:
            faults.append(
                f"a program it does not allow: {report['refused']['title']!r}"
            )
        report["passed"] = not faults
    except Exception as e:
        report["error"] = f"{type(e).__name__}: {e}"
        live.note(report["error"])
    finally:
        session.close()
        with open(os.path.join(out, "report.json"), "w") as f:
            json.dump(report, f, indent=1)
    return report
