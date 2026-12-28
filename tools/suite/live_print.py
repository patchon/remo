#!/usr/bin/env python3
"""The test suite's `print` check (docs/design/2026-12-27-printing-to-this-computer.md): documents
printed on the remote desktop, on the printer the page puts there, held to what the browser saves
of them.

    RDP_HOST=... RDP_PORT=3389 RDP_USER=... RDP_PASSWORD=... RDP_SERVER_PIN=sha256//... \\
    python3 tools/suite/live.py print --guest-print 'COMMAND that runs tools/suite/print_guest.ps1
        in the guest and prints its lines' [--remembered] [--alter-print]

The check signs in, turns Print to this computer on in Settings' Devices, as a person would (with
`--remembered` the connection is saved with it on and no switch is pressed), and has a program in
the guest's own session print two documents of computed lines on the printer named remo:

- **the page says they came, and does nothing else**: its card is there with a row a print, and
  until a button is pressed no file is saved and no tab opened;
- **Open**, pressed with the mouse, opens the first in a tab of its own; the card keeps it;
- **Save**, on each, saves a PDF under the page's name for it, and **its text is what was
  printed**, line for line and page for page (read by `pdftotext`), on the paper asked for;
- the presses take no focus from the remote desktop, and the card goes with its last print;
- **the switch off again takes the printer away** from the guest.

`--alter-print` holds the documents to one line other than was printed: the check's own check,
which has to fail. Windows alone takes a printer from the page (xrdp and gnome-remote-desktop
redirect none).

What is printed, and what is wrong with a text that is not it:

    >>> document_lines(1, 2)[0], document_lines(1, 2)[-1], len(document_lines(1, 2))
    ('remo job 1 line 1 112648', 'remo job 1 line 80 386215', 80)
    >>> page = lambda job, n: chr(10).join('  ' + line for line in document_lines(job, 2)[40 * (n - 1):40 * n]) + chr(10) + chr(12)
    >>> text_faults(page(1, 1) + page(1, 2), 1, 2)
    []
    >>> text_faults(page(1, 1), 1, 2)
    ['1 pages of 2', "line 41 is None, not 'remo job 1 line 41 301796'"]
    >>> text_faults(page(2, 1) + page(2, 2), 1, 2)
    ["line 1 is 'remo job 2 line 1 120567', not 'remo job 1 line 1 112648'"]
    >>> text_faults(page(1, 1) + page(1, 2), 1, 2, altered=True)
    ["line 7 is 'remo job 1 line 7 741022', not 'remo job 1 line 7 741023'"]
    >>> guest_said(['printer|remo (redirected 2)|Microsoft Print To PDF|TS001', 'printed|1|2|A4', 'noise'])
    {'printer': [['remo (redirected 2)', 'Microsoft Print To PDF', 'TS001']], 'printed': [['1', '2', 'A4']]}
    >>> print_name('Print 2026-12-28 14.05.pdf'), print_name('Print 2026-12-28 14.05 (2).pdf'), print_name('x.pdf')
    (True, True, False)
"""

import json
import os
import re
import subprocess
import time

# A page of the guest's program, and the paper it asks for (print_guest.ps1).
LINES_A_PAGE = 40
JOBS, PAGES, PAPER = 2, 2, "A4"
# A4 in points, as pdfinfo says it: 210 x 297 mm at 72 to the inch.
A4_PT = (595.3, 841.9)
SWITCH = "Print to this computer"
# How long a print may take from the guest's program to the page's card, and a
# press on the card to show what it did.
PRINT_WITHIN_S = 30
PRESS_WITHIN_S = 10

# The card as a person sees it: whether it shows, its title, and of each row
# its line and where the middle of each button is, with whether a press there
# reaches the button.
CARD_JS = """
(() => {
  const card = document.getElementById('prints');
  if (card.hidden || card.dataset.shown !== 'true') return { shown: false, rows: [] };
  const spot = (b) => {
    const r = b.getBoundingClientRect();
    const x = r.x + r.width / 2, y = r.y + r.height / 2;
    const hit = document.elementFromPoint(x, y);
    return { word: b.textContent.trim() || b.getAttribute('aria-label'), x, y, w: r.width, h: r.height, reached: !!hit && (hit === b || b.contains(hit)) };
  };
  const box = document.getElementById('printsCard').getBoundingClientRect();
  return {
    shown: true, title: document.getElementById('printsTitle').textContent, box: [box.x, box.y, box.width, box.height], view: [innerWidth, innerHeight],
    rows: [...document.querySelectorAll('#printsList .print')].map((row) =>
      ({ line: row.querySelector('.printLine').textContent, buttons: [...row.querySelectorAll('a, button')].map(spot) })),
  };
})()
"""


def document_lines(job, pages):
    """The lines print_guest.ps1 prints as document `job` of `pages` pages."""
    return [
        f"remo job {job} line {n} {(job * 7919 + n * 104729) % 1000003}"
        for n in range(1, LINES_A_PAGE * pages + 1)
    ]


def text_faults(text, job, pages, altered=False):
    """What `text`, as pdftotext reads a document, has other than document `job` of `pages` pages:
    the first line that differs, and the pages counted by their form feeds. `altered` holds it to
    a document with one line other than was printed."""
    faults = []
    came = text.count("\f")
    if came != pages:
        faults.append(f"{came} pages of {pages}")
    got = [line.strip() for line in text.replace("\f", "\n").splitlines()]
    got = [line for line in got if line]
    want = document_lines(job, pages)
    if altered:
        want[6] = want[6][:-1] + str((int(want[6][-1]) + 1) % 10)
    for n in range(max(len(want), len(got))):
        have = got[n] if n < len(got) else None
        need = want[n] if n < len(want) else None
        if have != need:
            faults.append(f"line {n + 1} is {have!r}, not {need!r}")
            break
    return faults


def guest_said(lines):
    """The guest's lines, KIND|..., by kind."""
    said = {}
    for line in lines:
        kind, bar, rest = line.strip().partition("|")
        if bar:
            said.setdefault(kind, []).append(rest.split("|"))
    return said


def print_name(name):
    """Whether `name` is the page's name for a print: its day and its time, and a number for a
    second one of the same minute."""
    return bool(
        re.fullmatch(r"Print \d{4}-\d\d-\d\d \d\d\.\d\d( \(\d+\))?\.pdf", name)
    )


def add_common(parser):
    """The options a check whose guest's side is a program has like every other."""
    parser.add_argument(
        "--proxy",
        metavar="BINARY",
        help="the proxy to check, page and all (this checkout's release build)",
    )
    parser.add_argument(
        "--stop",
        help="a command that puts the guest back, run when the check is over",
    )
    parser.add_argument(
        "--server",
        default="",
        help="what is checked, for the report and the run's name",
    )
    parser.add_argument(
        "--width",
        type=int,
        default=1280,
        help="the size asked for, as it looks (%(default)s)",
    )
    parser.add_argument("--height", type=int, default=800)
    parser.add_argument(
        "--scale",
        type=float,
        default=1,
        help="how many of the screen's pixels show each of the page's (%(default)s)",
    )
    parser.add_argument(
        "--sign-in",
        metavar="STEPS",
        help="a sign-in typed through the page once it has connected",
    )
    parser.add_argument(
        "--out",
        help="where the run is written (recordings/runs/<time> by default)",
    )


def add_parser(sub):
    """The `print` check's command line, on live.py's subcommands."""
    prn = sub.add_parser(
        "print",
        help="documents printed on the remote desktop's printer of the page's, held to what the "
        "browser saves of them",
    )
    prn.add_argument(
        "--guest-print",
        required=True,
        metavar="COMMAND",
        help="a command that runs tools/suite/print_guest.ps1 in the guest's own session and "
        "prints its lines (the lab's print-guest); with -Gone after it, the wait until the "
        "printer has gone",
    )
    prn.add_argument(
        "--remembered",
        action="store_true",
        help="the connection saved with Print to this computer on, and no switch pressed: the page "
        "puts the printer there by itself",
    )
    prn.add_argument(
        "--alter-print",
        action="store_true",
        help="hold the documents to one line other than was printed: the check's own check, which "
        "has to fail",
    )
    add_common(prn)


def summary(report):
    """One line of what the check found."""
    prints = report.get("prints") or []
    return "{} prints saved, {} bytes, on the card {} s after the guest printed; {} faults".format(
        len(prints),
        sum(p.get("bytes", 0) for p in prints),
        report.get("on_card_s"),
        len(report["faults"]),
    )


def ask_guest(command, more=""):
    """`command`, with `more` after it, run: the guest's lines by kind."""
    done = subprocess.run(
        f"{command} {more}".strip(),
        shell=True,
        capture_output=True,
        text=True,
        timeout=180,
    )
    said = guest_said(done.stdout.splitlines())
    if not said:
        raise RuntimeError(
            "the guest command said nothing: "
            + " ".join((done.stderr or done.stdout).split())[-300:]
        )
    if "error" in said:
        raise RuntimeError(f"the guest: {'|'.join(said['error'][0])}")
    return said


def click(page, x, y):
    """The left button pressed and let go at a point of the page."""
    for kind, buttons, clicks in (
        ("mouseMoved", 0, 0),
        ("mousePressed", 1, 1),
        ("mouseReleased", 0, 1),
    ):
        page.call(
            "Input.dispatchMouseEvent",
            {
                "type": kind,
                "x": x,
                "y": y,
                "button": "left" if clicks else "none",
                "buttons": buttons,
                "clickCount": clicks,
            },
        )
        time.sleep(0.06)


def press_button(page, row, word):
    """The button named `word` of the card's row `row` pressed with the mouse where it is drawn:
    what stopped it, or None."""
    card = page.evaluate(CARD_JS)
    if row >= len(card["rows"]):
        return f"the card has {len(card['rows'])} rows"
    spot = next(
        (b for b in card["rows"][row]["buttons"] if b["word"] == word), None
    )
    if spot is None:
        return f"row {row + 1} has no {word}"
    if not spot["reached"]:
        return f"a press on row {row + 1}'s {word} lands on something else"
    click(page, spot["x"], spot["y"])
    return None


def blob_tabs(cdp):
    """The tabs open on a document of the page's."""
    targets = cdp.call("Target.getTargets", {})["targetInfos"]
    return [
        t["targetId"]
        for t in targets
        if t["type"] == "page" and t["url"].startswith("blob:")
    ]


def saved_files(folder):
    """The files a browser has finished saving in `folder`, none while one is under way. Chrome's
    own extension packages are left out, by the CRX format's first bytes: a Chrome with extensions
    its computer's policy installs fetches their updates some seconds after it starts, into the
    folder the harness lets it save in (measured 2026-12-28, with no page of remo's open).

    >>> import tempfile
    >>> with tempfile.TemporaryDirectory() as folder:
    ...     for name, data in (('a.pdf', b'%PDF-1.7'), ('downloads.html', b'Cr24' + bytes(8))):
    ...         _ = open(os.path.join(folder, name), 'wb').write(data)
    ...     whole = saved_files(folder)
    ...     _ = open(os.path.join(folder, 'b.pdf.crdownload'), 'wb').write(b'%PDF')
    ...     whole, saved_files(folder)
    (['a.pdf'], [])
    """
    names = []
    for name in sorted(os.listdir(folder)):
        try:
            with open(os.path.join(folder, name), "rb") as f:
                if f.read(4) != b"Cr24":
                    names.append(name)
        except FileNotFoundError:
            # A download under way, renamed as it finished.
            names.append(name)
    return [] if any(n.endswith(".crdownload") for n in names) else names


def print_check(args, out):
    """The `print` check: the report, with `passed`."""
    # beside this file; imported here, since live.py imports this module for
    # its command line
    import live

    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {
        "check": "print",
        "server": args.server,
        "passed": False,
        "faults": [],
        "alter": args.alter_print,
        "prints": [],
    }
    faults = report["faults"]
    session = live.Live(args, out, report)
    try:
        session.open(
            None, saved={"sharePrinter": True} if args.remembered else None
        )
        page, cdp = session.page, session.cdp
        downloads = os.path.join(session.scratch, "downloads")
        os.makedirs(downloads)
        cdp.call(
            "Browser.setDownloadBehavior",
            {"behavior": "allow", "downloadPath": downloads},
        )
        if args.remembered:
            shared = page.evaluate(
                live.devices.devices_js(SWITCH, True, press=False)
            )
            if not (shared or {}).get("on"):
                raise RuntimeError(f"{SWITCH} is off, not as it was saved")
            report["shared"] = {"by_itself": True}
        else:
            report["shared"] = live.share_device(page, SWITCH, True)

        said = ask_guest(
            args.guest_print,
            f"-Jobs {JOBS} -Pages {PAGES} -Paper {PAPER}",
        )
        report["guest"] = said
        live.note(f"the guest printed on {said['printer'][0]}")
        since = time.monotonic()
        came = live.wait_until(
            lambda: len(page.evaluate(CARD_JS)["rows"]) == JOBS,
            PRINT_WITHIN_S,
        )
        report["on_card_s"] = round(time.monotonic() - since, 1)
        card = report["card"] = page.evaluate(CARD_JS)
        report["shared"]["said"] = (
            page.evaluate(live.devices.devices_js(SWITCH, True, press=False))
            or {}
        ).get("said")
        if not came:
            raise RuntimeError(
                f"{len(card['rows'])} of {JOBS} prints on the card within {PRINT_WITHIN_S} s"
            )
        live.note(f"the card: {card['title']!r}, {card['rows'][0]['line']!r}")
        x, y, w, h = card["box"]
        if (
            x < 0
            or y < 0
            or x + w > card["view"][0]
            or y + h > card["view"][1]
        ):
            faults.append(f"the card is not all in the window: {card['box']}")
        # Nothing by itself: a person has pressed nothing yet.
        early = [*blob_tabs(cdp), *saved_files(downloads)]
        if early:
            faults.append(
                f"a print was opened or saved with nothing pressed: {early}"
            )

        stopped = press_button(page, 0, "Open")
        if stopped:
            faults.append(stopped)
        elif not live.wait_until(lambda: blob_tabs(cdp), PRESS_WITHIN_S):
            faults.append("Open opened no tab")
        for tab in blob_tabs(cdp):
            cdp.call("Target.closeTarget", {"targetId": tab})
        if len(page.evaluate(CARD_JS)["rows"]) != JOBS:
            faults.append("Open took the print off the card")

        # The newest on top.
        for job in range(JOBS, 0, -1):
            before = set(saved_files(downloads))
            stopped = press_button(page, 0, "Save")
            if stopped:
                faults.append(stopped)
                break
            if not live.wait_until(
                lambda had=before: set(saved_files(downloads)) - had,
                PRESS_WITHIN_S,
            ):
                faults.append(
                    f"print {job}: Save saved no file: {sorted(os.listdir(downloads))} there, "
                    f"{sorted(before)} before"
                )
                break
            name = (set(saved_files(downloads)) - before).pop()
            path = os.path.join(downloads, name)
            with open(path, "rb") as f:
                data = f.read()
            read = subprocess.run(
                ["pdftotext", "-layout", path, "-"],
                capture_output=True,
                text=True,
            )
            info = subprocess.run(
                ["pdfinfo", path], capture_output=True, text=True
            )
            size = re.search(r"Page size:\s+([\d.]+) x ([\d.]+)", info.stdout)
            paper = tuple(float(v) for v in size.groups()) if size else None
            report["prints"].append(
                {"name": name, "bytes": len(data), "paper_pt": paper}
            )
            wrong = text_faults(read.stdout, job, PAGES, args.alter_print)
            if read.returncode or not data.startswith(b"%PDF"):
                wrong.insert(0, "is no PDF: " + read.stderr.strip()[:200])
            if not print_name(name):
                wrong.append(f"is saved as {name!r}")
            if paper is None or any(
                abs(a - b) > 2 for a, b in zip(paper, A4_PT)
            ):
                wrong.append(f"is on {paper} points, not {PAPER}")
            faults += [f"print {job}: {w}" for w in wrong]
        focus = page.evaluate("document.activeElement.id")
        if focus != "rdp-canvas":
            faults.append(
                f"the presses took the focus from the remote desktop to {focus!r}"
            )
        if not live.wait_until(
            lambda: page.evaluate("document.getElementById('prints').hidden"),
            PRESS_WITHIN_S,
        ):
            faults.append("the card is still there with no print on it")

        report["unshared"] = live.share_device(page, SWITCH, False)
        gone = ask_guest(args.guest_print, "-Gone")
        report["gone"] = gone.get("gone")
        live.note(f"switched off: the guest's printer gone: {report['gone']}")
        report["passed"] = not faults
    # noqa: BLE001  # said in the report; the guest is still put back
    except Exception as e:
        report["error"] = f"{type(e).__name__}: {e}"
        live.note(report["error"])
    finally:
        session.close()
        with open(os.path.join(out, "report.json"), "w") as f:
            json.dump(report, f, indent=1)
    return report
