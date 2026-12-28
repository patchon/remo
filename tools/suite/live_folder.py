#!/usr/bin/env python3
"""The test suite's `folder` check (docs/design/2026-12-28-a-folder-of-this-computers.md): a folder
of this computer's shared by the page, copied out of the session by the guest's own copying, every
file held to the one it is a copy of.

    RDP_HOST=... RDP_PORT=3389 RDP_USER=... RDP_PASSWORD=... RDP_SERVER_PIN=sha256//... \\
    python3 tools/suite/live.py folder --guest-folder 'COMMAND that runs folder_guest.ps1 or
        folder_guest.sh in the guest and prints its lines' [--up-kbit KBIT] [--delay-ms MS]
        [--big-mib MIB] [--many N] [--cut]
        [--alter-folder]

The check makes a folder of computed files (empty, of 1,000 to 3,000,000 bytes, one of `--big-mib`,
names past ASCII, folders in folders, a folder of many), signs in, and presses Choose in Settings'
Devices. The browser's own picker is the system's and nothing here can press it, so the page's one
call of it is answered with the very handle Chrome gives for that folder dropped on the page: a
folder on the disk, read as a picked one is. Then:

- a program in the guest's own session copies all of it out: **each file has the size and the
  SHA-256 of the one here**, and none is missing or added;
- **nothing there can be changed**, and nothing here was;
- while the files cross, **what the page sends behind them waits no longer than `WAIT_MS`**, by the
  page's own round trip to the proxy (with `--up-kbit` the browser's upload is held to that rate, as
  a home connection holds it), and the page's thread is never held for `TASK_MS`;
- Stop takes the folder away from the guest.

`--alter-folder` holds the copy to one byte other than was shared: the check's own check, which has
to fail. Windows and xrdp take a folder (gnome-remote-desktop takes none).

What is shared, and what is wrong with a copy that is not it:

    >>> files = dict(folder_files(1))
    >>> len(files), len(files['big.bin']), len(files['s200000.bin']), folder_files(1) == folder_files(1)
    (210, 1048576, 200000, True)
    >>> import base64, hashlib
    >>> line = lambda path, data: [base64.b64encode(path.encode()).decode(), str(len(data)), hashlib.sha256(data).hexdigest()]
    >>> said = {'file': [line(path, data) for path, data in files.items()]}
    >>> copy_faults(files, said)
    []
    >>> copy_faults(files, said, altered=True)
    ['s1000.bin: other contents, its 1000 bytes the right number']
    >>> copy_faults(files, {'file': said['file'][1:] + [line('more', b'')]})
    ['big.bin: not copied', 'more: not shared']
"""

import base64
import hashlib
import json
import os
import random
import threading
import time

import live_print  # beside this file: the guest's command and its lines

# How long the page's own ping behind the files may take at 95 in 100, beyond
# what it takes with nothing being read, and a task of its thread at most.
WAIT_MS = 150
TASK_MS = 50
CHANGES = ("new", "append", "rename", "delete")
SHARE = "work"

# Settings' Devices open, and where the middle of the folder's button is.
FOLDER_JS = """
(() => {
  const by = (id) => document.getElementById(id);
  const shown = (el) => el.getClientRects().length > 0 && el.checkVisibility({ visibilityProperty: true });
  if (!shown(by('paneDevices'))) {
    if (!shown(by('navDevices'))) by('settingsBtn').click();
    by('navDevices').click();
  }
  const button = by('devFolderBtn');
  button.scrollIntoView({ block: 'center' });
  const b = button.getBoundingClientRect(), x = b.x + b.width / 2, y = b.y + b.height / 2;
  return { name: by('devFolderName').textContent, line: by('devFolderLine').textContent, word: button.textContent,
           disabled: button.disabled, x, y, reached: document.elementFromPoint(x, y) === button,
           mark: by('devicesMarker').hidden ? '' : by('devicesMarker').getAttribute('aria-label') };
})()
"""

# The next drop on the page is this check's, and its folder what the picker
# gives; and each long task of the page's thread is kept.
TAKE_DROP_JS = """
(() => {
  window.remoTasks = [];
  new PerformanceObserver((list) => { for (const e of list.getEntries()) window.remoTasks.push(e.duration); }).observe({ type: 'longtask' });
  const over = (e) => { e.preventDefault(); e.stopImmediatePropagation(); };
  for (const kind of ['dragenter', 'dragover']) addEventListener(kind, over, { capture: true });
  addEventListener('drop', (e) => {
    over(e);
    for (const kind of ['dragenter', 'dragover']) removeEventListener(kind, over, { capture: true });
    const handle = e.dataTransfer.items[0].getAsFileSystemHandle();
    window.showDirectoryPicker = () => handle;
    handle.then((h) => { window.remoPicked = h.kind + ' ' + h.name; });
  }, { capture: true, once: true });
})()
"""

# What Statistics says of the round trip to the proxy, and of the folder.
NUMBERS_JS = """
(() => {
  const rows = window.remoStatistics().flatMap((g) => g.rows);
  const of = (key) => (rows.find((r) => r.key === key) || {}).value || '';
  return { path: of('Round trip to the proxy'), opened: of('Files opened / folders listed'), read: of('Read from the folder') };
})()
"""


def folder_files(big_mib, many=200):
    """The files of the folder shared: (path, bytes), computed, the same each time."""
    data = random.Random(20261228)
    files = [("big.bin", data.randbytes(big_mib << 20)), ("empty.txt", b"")]
    for size in (1000, 10_000, 200_000, 3_000_000):
        files.append((f"s{size}.bin", data.randbytes(size)))
    files.append(("Rapport å 日本 2026.txt", data.randbytes(1234)))
    files.append(("docs/with/some way/down.bin", data.randbytes(70_000)))
    files.append((".hidden", b"dot"))
    files.append(("docs/A Long Name That Goes On.and.on.txt", b"name"))
    for n in range(many):
        files.append((f"many/file {n:03}.bin", data.randbytes(100 + 7 * n)))
    return files


def copy_faults(files, said, altered=False):
    """What the guest's copy, by its `file` lines, has other than `files`, bytes by path."""
    have = {
        base64.b64decode(path).decode(): (int(size), sha)
        for path, size, sha in said.get("file", [])
    }
    faults = []
    for path, data in files.items():
        if altered and path == "s1000.bin":
            data = bytes([data[0] ^ 1]) + data[1:]
        size, sha = have.pop(path, (None, None))
        if size is None:
            faults.append(f"{path}: not copied")
        elif size != len(data):
            faults.append(f"{path}: {size} bytes of {len(data)}")
        elif sha != hashlib.sha256(data).hexdigest():
            faults.append(
                f"{path}: other contents, its {size} bytes the right number"
            )
    return faults + [f"{path}: not shared" for path in have]


def add_parser(sub):
    """The `folder` check's command line, on live.py's subcommands."""
    fol = sub.add_parser(
        "folder",
        help="a folder of this computer's shared by the page and copied out of the session, each "
        "file held to the one here",
    )
    fol.add_argument(
        "--guest-folder",
        required=True,
        metavar="COMMAND",
        help="a command that runs tools/suite/folder_guest.ps1 or .sh in the guest's own session "
        "and prints its lines (the lab's folder-guest); with `gone` after it, the wait until the "
        "folder has gone",
    )
    fol.add_argument(
        "--big-mib",
        type=int,
        default=32,
        help="the size of the largest file (%(default)s)",
    )
    fol.add_argument(
        "--many",
        type=int,
        default=200,
        help="how many small files are in one folder (%(default)s): a guest asks some twenty "
        "questions a file, one after another, so a path with a delay wants few",
    )
    fol.add_argument(
        "--up-kbit",
        type=int,
        default=0,
        help="hold what the browser sends to this rate (the network's own)",
    )
    fol.add_argument(
        "--delay-ms",
        type=int,
        default=0,
        help="hold what goes between the browser and the proxy back so long, each way",
    )
    fol.add_argument(
        "--cut",
        action="store_true",
        help="cut the connection once the folder is shared: the page has to put it back by itself "
        "in the session it returns to, before the guest copies it",
    )
    fol.add_argument(
        "--alter-folder",
        action="store_true",
        help="hold the copy to one byte other than was shared: the check's own check, which has "
        "to fail",
    )
    live_print.add_common(fol)


def summary(report):
    """One line of what the check found."""
    return "{} files copied, the {} MiB one in {} s; the page's ping {} ms at 95 in 100; {} faults".format(
        report.get("files"),
        report.get("big_mib"),
        report.get("big_s"),
        (report.get("ping_ms") or {}).get("p95"),
        len(report["faults"]),
    )


def press_folder(page, live):
    """The folder's button pressed with the mouse where it is drawn: what the group said before."""
    at = {}

    def stands():
        # The window grows into place as it opens: pressed once it stands.
        nonlocal at
        before, at = at, page.evaluate(FOLDER_JS)
        return at == before

    live.wait_until(stands, 3)
    if at["disabled"] or not at["reached"]:
        raise RuntimeError(f"the folder's button cannot be pressed: {at}")
    live_print.click(page, at["x"], at["y"])
    return at


def folder_check(args, out):
    """The `folder` check: the report, with `passed`."""
    # beside this file; imported here, since live.py imports this module for
    # its command line
    import live
    import replay  # beside this file: the percentiles

    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {
        "check": "folder",
        "server": args.server,
        "passed": False,
        "faults": [],
        "alter": args.alter_folder,
        "big_mib": args.big_mib,
        "many": args.many,
        "up_kbit": args.up_kbit,
        "delay_ms": args.delay_ms,
        "cut": args.cut,
    }
    faults = report["faults"]
    session = live.Live(args, out, report)
    try:
        files = dict(folder_files(args.big_mib, args.many))
        session.open(None, up_kbit=args.up_kbit, front_delay_ms=args.delay_ms)
        page = session.page
        here = os.path.join(session.scratch, SHARE)
        for path, data in files.items():
            whole = os.path.join(here, path)
            os.makedirs(os.path.dirname(whole), exist_ok=True)
            with open(whole, "wb") as f:
                f.write(data)

        page.evaluate(TAKE_DROP_JS)
        drag = {"items": [], "files": [here], "dragOperationsMask": 1}
        for kind in ("dragEnter", "dragOver", "drop"):
            page.call(
                "Input.dispatchDragEvent",
                {"type": kind, "x": 400, "y": 400, "data": drag},
            )
        if not live.wait_until(
            lambda: page.evaluate("window.remoPicked") == f"directory {SHARE}",
            5,
        ):
            raise RuntimeError("Chrome gave no handle for the folder dropped")
        report["before"] = press_folder(page, live)
        live.note(f"pressed: {report['before']}")
        if not live.wait_until(
            lambda: page.evaluate(FOLDER_JS)["line"].startswith("Read-only"),
            20,
        ):
            raise RuntimeError(
                f"the folder is not there: {page.evaluate(FOLDER_JS)['line']!r}"
            )
        report["shared"] = page.evaluate(FOLDER_JS)
        live.note(f"shared: {report['shared']['line']!r}")
        if report["shared"]["mark"] != "Folder shared":
            faults.append(
                f"the bar's mark says {report['shared']['mark']!r}, not Folder shared"
            )
        if args.cut:
            page.evaluate(live.BAR_SAID_JS)
            cut_at = time.monotonic()
            session.cut(2)
            if not live.wait_until(
                lambda: (
                    live.RECONNECTED_WORD
                    in (page.evaluate("window.__remoBarSaid") or [])
                ),
                live.RECONNECT_WITHIN_S,
            ):
                raise RuntimeError(f"not back after the cut: {page.status()}")
            report["back_s"] = round(time.monotonic() - cut_at, 1)
            # A server with a sign-in window of its own shows it again.
            session.type_sign_in(args.sign_in)
            if not live.wait_until(
                lambda: page.evaluate(FOLDER_JS)["line"].startswith(
                    "Read-only"
                ),
                20,
            ):
                raise RuntimeError(
                    "the folder is not back after the cut: "
                    f"{page.evaluate(FOLDER_JS)['line']!r}"
                )
            live.note(
                f"back {report['back_s']} s after the cut, the folder too"
            )

        # The guest copies while the page is watched.
        idle = [ping_ms(page) for _ in range(4) if not time.sleep(0.5)]
        answer = {}

        def ask():
            try:
                answer["said"] = live_print.ask_guest(args.guest_folder)
            except Exception as e:  # noqa: BLE001  # raised below
                answer["error"] = e

        asking = threading.Thread(target=ask)
        asking.start()
        pings = []
        while asking.is_alive():
            reading = page.evaluate(NUMBERS_JS)["read"]
            ping = ping_ms(page)
            if ping is not None and reading not in ("", "0 B", "—"):
                pings.append(ping)
            time.sleep(0.25)
        asking.join()
        if "error" in answer:
            raise answer["error"]
        said = answer["said"]
        report["numbers"] = page.evaluate(NUMBERS_JS)
        report["files"] = len(said.get("file", []))
        report["big_s"] = round(int(said["big"][0][0]) / 1000, 1)
        report["guest"] = {k: v for k, v in said.items() if k != "file"}
        live.note(f"the guest: {report['guest']}")
        still = max([p for p in idle if p is not None] or [0])
        report["ping_ms"] = {
            "still": still,
            "p50": replay.percentile(pings, 50),
            "p95": replay.percentile(pings, 95),
            "most": max(pings or [0]),
            "readings": len(pings),
        }
        tasks = page.evaluate("window.remoTasks")
        report["tasks_ms"] = sorted(map(round, tasks))[-5:]
        live.note(f"ping {report['ping_ms']}, long tasks {report['tasks_ms']}")

        faults += copy_faults(files, said, args.alter_folder)[:20]
        # Every file, and the folders they are in.
        folders = {
            path[:i]
            for path in files
            for i, char in enumerate(path)
            if char == "/"
        }
        listed = int(said["listed"][0][0])
        if listed != len(files) + len(folders):
            faults.append(
                f"{listed} files and folders listed of {len(files) + len(folders)}"
            )
        kept = {what for (what,) in said.get("kept", [])}
        for what in CHANGES:
            if what not in kept:
                faults.append(f"{what}: not refused")
        if said.get("missing") != [["yes"]]:
            faults.append("a file that is not there is not said to be missing")
        for path, data in files.items():
            with open(os.path.join(here, path), "rb") as f:
                if f.read() != data:
                    faults.append(f"{path}: changed on this computer")
        made = sum(len(names) for _, _, names in os.walk(here)) - len(files)
        if made:
            faults.append(f"{made} files more on this computer")
        if (report["ping_ms"]["p95"] or 0) > still + WAIT_MS:
            faults.append(
                f"what the page sends waits {report['ping_ms']['p95']} ms behind the files at 95 in "
                f"100, {still} ms with none"
            )
        if any(task > TASK_MS for task in tasks):
            faults.append(
                f"the page's thread was held {max(tasks):.0f} ms, more than {TASK_MS}"
            )

        press_folder(page, live)
        gone = live_print.ask_guest(args.guest_folder, "gone")
        report["gone"] = gone.get("gone")
        after = page.evaluate(FOLDER_JS)
        if after["word"] != "Choose" or after["mark"]:
            faults.append(f"the page after Stop: {after}")
        live.note(f"stopped: gone from the guest: {report['gone']}")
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


def ping_ms(page):
    """The page's round trip to the proxy as Statistics has it, or None before there is one."""
    word = page.evaluate(NUMBERS_JS)["path"].split(" ")[0]
    return int(word) if word.isdigit() else None
