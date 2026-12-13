#!/usr/bin/env python3
"""The test suite's `usb` check (docs/design/2026-12-03-camera-microphone-and-usb.md, 7): a USB
device of this computer shared through the page into a Windows guest by RemoteFX USB redirection
(MS-RDPEUSB), and held to what a program in the guest's own session gets of it through WinUSB.

    sudo python3 tools/usb_gadget.py up          # once: the device built on this computer
    RDP_HOST=... RDP_PORT=3389 RDP_USER=... RDP_PASSWORD=... RDP_SERVER_PIN=sha256//... \\
    python3 tools/suite/live.py usb --guest-usb 'COMMAND that runs tools/suite/usb_guest.ps1 in
        the guest and prints its lines' [--alter-usb [echo|counter|control]]

The device is tools/usb_gadget.py's, made by the kernel with no hardware: vendor class, a bulk
echo (each byte XOR 0x5A), an interrupt counter and three vendor requests, every answer computed
so that a looped, stale or altered one is told from a right one. The check:

- **serves the device** (`--gadget`, `sudo -n python3 tools/usb_gadget.py serve` unless given)
  for its own length, and first holds it to its rules through this computer's own USB stack
  (`usb_gadget.probe_answers`), so that a fault of the device is not taken for one of the path;
- **grants it to the harness's Chrome** as the browser's chooser would, by the grant Chrome itself
  writes into its profile for the page's origin (`webusb_grant`): the page lists it among the
  devices this browser was allowed before (`navigator.usb.getDevices()`), and no chooser opens;
- **signs in**, as live.py's checks do, opens the session window's Settings at Devices
  (`#settingsBtn`, `#navDevices`, the pane `#paneDevices`) and presses Share on the device's row;
- **asks the guest** (`--guest-usb`, a command that runs tools/suite/usb_guest.ps1 in the guest's
  own session and prints its lines): the device has to be present there, its status OK, its
  driver WinUSB, and a program has to get through WinUSB what the device computes: each bulk
  transfer's echo, three counts one after another, request 0x01's pattern and what request 0x02
  kept read back by 0x03, held by length and SHA-256 (the guest says no device byte itself).

`--alter-usb` serves the device answering wrong (the echo by default; `counter` or `control`
another part), and the check has to fail by what the guest got: a check is shown to see a fault
before its passing is believed. The device then answers this computer's own probe wrong too,
which is said and not counted.

Windows offers RemoteFX USB redirection only where the policy "Do not allow supported Plug and
Play device redirection" is Disabled (HKLM\\SOFTWARE\\Policies\\Microsoft\\Windows NT\\Terminal
Services, fDisablePNPRedir = 0), and reads it when Remote Desktop Services start: for a guest
that never opens the channel the page's Devices offers no Add a device, which the check says.
gnome-remote-desktop and xrdp have no USB redirection at all.

What the guest says, its lines held to what the device computes:

    >>> import usb_gadget
    >>> want = usb_gadget.expected()
    >>> lines = ['device|USB\\\\VID_1209&PID_0001&REV_0100\\\\3&2&0&TSUSB-SESSION2|OK|USBDevice|WINUSB|winusb.inf|TS_USB_HUB',
    ...          'ids|USB\\\\VID_1209&PID_0001&REV_0100;USB\\\\VID_1209&PID_0001|USB\\\\MS_COMP_WINUSB',
    ...          'opened|\\\\\\\\?\\\\usb#vid_1209&pid_0001',
    ...          'pattern|{}|{}'.format(*want['pattern']), 'kept|{}|{}'.format(*want['kept'])]
    >>> lines += ['echo|{}|{}'.format(n, digest) for n, digest in want['echo']] + ['counter|4,5,6']
    >>> got = guest_answers(lines)
    >>> got['device']['service'], got['counter'], len(got['echo'])
    ('WINUSB', [4, 5, 6], 5)
    >>> guest_faults(got)
    []
    >>> guest_faults(guest_answers(lines[:3]))[:2]
    ['bulk: 0 echoes of 5', 'control: request 0x01 answered None bytes that are not the 64 computed from wValue 0x1234']
    >>> guest_faults(guest_answers([line.replace('OK|USBDevice|WINUSB|winusb.inf', 'Error|||') for line in lines]))
    ["the guest's device has status Error and no driver (Windows binds WinUSB by itself for the compatible ID USB\\\\MS_COMP_WINUSB, which the client sends where the device names WinUSB in its Microsoft OS descriptors)"]
    >>> by_hand = [line.replace('OK|USBDevice|WINUSB|winusb.inf', 'Error|||') for line in lines[:2]] + ['installed|WinUsb Device'] + lines[2:]
    >>> guest_faults(guest_answers(by_hand))
    ["the guest's device came with no driver, and its program installed WinUSB on it by hand (the client sent the compatible IDs USB\\\\MS_COMP_WINUSB)"]
    >>> guest_faults(guest_answers(by_hand), winusb_by_hand=True)
    []
    >>> guest_faults(guest_answers(['error|no device 1209:0001 present']))
    ['the guest has no device 1209:0001: no device 1209:0001 present']

The grant Chrome keeps for a device chosen for an origin, as it writes it into the profile:

    >>> grant = webusb_grant('http://localhost:9300')
    >>> list(grant['profile']['content_settings']['exceptions']['usb_chooser_data'])
    ['http://localhost:9300,*']
    >>> grant['profile']['content_settings']['exceptions']['usb_chooser_data']['http://localhost:9300,*']['setting']
    {'chosen-objects': [{'name': 'remo test device', 'product-id': 1, 'serial-number': 'remo-test-0001', 'vendor-id': 4617}]}
"""

import json
import os
import shlex
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, ".."))
sys.path.insert(0, HERE)
# tools/usb_gadget.py: the device, its rules and what it computes. Imported
# after sys.path names tools/, so it cannot go at the top.
import usb_gadget  # noqa: E402

ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
# How long the page is given to offer Add a device once signed in: the server
# opens URBDRC a moment after the desktop, and for a server that does not the
# page never offers it.
DEVICES_WITHIN_S = 30
# How long the guest's program waits for the device to appear after Share:
# Windows binds a driver to a new device first, WinUSB from its own store at
# the device's first connection.
GUEST_WAIT_S = 45
# The page's controls the check presses: the session bar's Settings, its
# window's Devices topic and that topic's pane, and Add a device, which the
# page offers only once the remote desktop takes USB devices
# (static/index.html; a popover of the bar's own until 2026-12-04).
SETTINGS_BUTTON, DEVICES_NAV, DEVICES_MENU, USB_ADD = (
    "settingsBtn",
    "navDevices",
    "paneDevices",
    "devUsbAdd",
)

# Press Share on the device's row of Devices: the row is the nearest element
# holding the device's name and one Share button alone. A string: the outcome,
# for the report.
SHARE_JS = """
(() => {
  const menu = document.getElementById(%(menu)s);
  if (!menu) return 'no-menu';
  const shares = [...menu.querySelectorAll('button')].filter(
    (b) => /^\\s*share\\s*$/i.test(b.textContent) || /^share\\b/i.test(b.getAttribute('aria-label') || ''));
  for (const button of shares) {
    for (let row = button.parentElement; row && row !== menu.parentElement; row = row.parentElement) {
      const inRow = shares.filter((b) => row.contains(b)).length;
      if (inRow > 1) break;
      if (row.textContent.includes(%(name)s)) {
        if (button.disabled) return 'disabled';
        button.click();
        return 'pressed';
      }
    }
  }
  return 'no-share: ' + menu.textContent.replace(/\\s+/g, ' ').trim().slice(0, 200);
})()
"""


def webusb_grant(origin):
    """The Preferences of a new Chrome profile in which `origin` has been allowed the test device:
    what Chrome writes there itself once a person picks a device in its chooser (content setting
    usb-chooser-data, one chosen object a device; a grant that lasts needs the device's serial
    number). Chrome matches the origin exactly: a pattern with any port was not honoured
    (measured in Chrome 160, 2026-12-04)."""
    device = {
        "name": usb_gadget.PRODUCT,
        "product-id": usb_gadget.PID,
        "serial-number": usb_gadget.SERIAL,
        "vendor-id": usb_gadget.VID,
    }
    return {
        "profile": {
            "content_settings": {
                "exceptions": {
                    "usb_chooser_data": {
                        f"{origin},*": {
                            "last_modified": "13380000000000000",
                            "setting": {"chosen-objects": [device]},
                        }
                    }
                }
            }
        }
    }


def guest_answers(lines):
    """What the guest's program said, by kind (tools/suite/usb_guest.ps1's lines)."""
    got = {
        "device": None,
        "ids": None,
        "opened": None,
        "echo": [],
        "pattern": None,
        "kept": None,
        "counter": [],
        "errors": [],
        "pipes": [],
        "installed": None,
    }
    for line in lines:
        kind, _, rest = line.strip().partition("|")
        parts = rest.split("|")
        if kind == "device" and got["device"] is None and len(parts) >= 6:
            got["device"] = dict(
                zip(
                    (
                        "instance",
                        "status",
                        "class",
                        "service",
                        "inf",
                        "parent",
                    ),
                    parts,
                )
            )
        elif kind == "ids" and len(parts) >= 2:
            got["ids"] = {
                "hardware": parts[0].split(";"),
                "compatible": parts[1].split(";"),
            }
        elif kind == "opened":
            got["opened"] = rest
        elif kind == "pipe":
            got["pipes"].append(rest)
        elif (
            kind in ("echo", "pattern", "kept")
            and len(parts) == 2
            and parts[0].isdigit()
        ):
            answer = (int(parts[0]), parts[1].lower())
            if kind == "echo":
                got["echo"].append(answer)
            else:
                got[kind] = answer
        elif kind == "counter":
            got["counter"] = [
                int(v) for v in rest.split(",") if v.strip().isdigit()
            ]
        elif kind == "installed":
            got["installed"] = rest
        elif kind == "error":
            got["errors"].append(rest)
    return got


def guest_faults(got, winusb_by_hand=False):
    """What is wrong with what the guest got: the device present, its status OK, its driver
    WinUSB, and each of its answers the one the device computes. A driver the guest's program
    installed by hand (its -InstallWinUsb) is a fault unless `winusb_by_hand` says it is expected:
    Windows binds WinUSB by itself only where the client's compatible IDs name
    USB\\MS_COMP_WINUSB."""
    device = got["device"]
    if not device:
        why = "; ".join(got["errors"]) or "its program said nothing of one"
        return [f"the guest has no device 1209:0001: {why}"]
    faults = []
    if got["installed"]:
        if not winusb_by_hand:
            compatible = ";".join((got["ids"] or {}).get("compatible") or [])
            faults.append(
                "the guest's device came with no driver, and its program installed WinUSB on it by hand "
                f"(the client sent the compatible IDs {compatible})"
            )
    elif device["status"] != "OK" or not device["service"]:
        faults.append(
            f"the guest's device has status {device['status']} and "
            + (
                f"the driver {device['service']}"
                if device["service"]
                else "no driver (Windows binds WinUSB by itself for the compatible ID USB\\MS_COMP_WINUSB, "
                "which the client sends where the device names WinUSB in its Microsoft OS descriptors)"
            )
        )
        if not device["service"]:
            return faults
    if (
        device["service"]
        and device["service"].upper() != "WINUSB"
        and not got["installed"]
    ):
        faults.append(
            f"the guest's device has the driver {device['service']}, not WinUSB"
        )
    if not got["opened"]:
        faults.append(
            "the guest could not open the device through WinUSB: "
            + "; ".join(got["errors"])
        )
        return faults
    faults += usb_gadget.answer_faults(got)
    faults += [f"the guest said: {e}" for e in got["errors"]]
    return faults


def add_parser(sub):
    """The `usb` check's command line, on live.py's subcommands."""
    usb = sub.add_parser(
        "usb",
        help="a USB device of this computer shared into the guest through the page, held "
        "to what a program in the guest's session gets of it",
    )
    usb.add_argument(
        "--guest-usb",
        required=True,
        metavar="COMMAND",
        help="a command that runs tools/suite/usb_guest.ps1 in the guest's own session and prints "
        "its lines (the lab's usb-read)",
    )
    usb.add_argument(
        "--gadget",
        default=f"sudo -n {shlex.quote(sys.executable)} "
        f"{shlex.quote(os.path.join(ROOT, 'tools', 'usb_gadget.py'))} serve",
        metavar="COMMAND",
        help="the command that serves the device for the check's length (%(default)s); "
        "`usb_gadget.py up` has built it",
    )
    usb.add_argument(
        "--alter-usb",
        nargs="?",
        const="echo",
        choices=usb_gadget.ALTERS,
        help="serve the device answering this wrong (the echo unless said): the check's own check, "
        "which has to fail",
    )
    usb.add_argument(
        "--winusb-by-hand",
        action="store_true",
        help="the guest command installs WinUSB on the device itself (usb_guest.ps1 -InstallWinUsb), "
        "for a client that sends no USB\\MS_COMP_WINUSB: said in the report, not a fault",
    )
    usb.add_argument(
        "--stop",
        help="a command that puts the guest back, run when the check is over",
    )
    usb.add_argument(
        "--server",
        default="",
        help="what is checked, for the report and the run's name",
    )
    usb.add_argument(
        "--width",
        type=int,
        default=1280,
        help="the size asked for, as it looks (%(default)s)",
    )
    usb.add_argument("--height", type=int, default=800)
    usb.add_argument(
        "--sign-in",
        metavar="STEPS",
        help="a sign-in typed through the page once it has connected, for a server that shows a "
        "window of its own first: wait:MS, key:NAME, type-env:NAME, redirect",
    )
    usb.add_argument(
        "--out",
        help="where the run is written (recordings/runs/<time> by default)",
    )
    usb.set_defaults(scale=1)
    return usb


def summary(report):
    """The check's one line, after its faults."""
    device = report.get("guest_device") or {}
    return "the guest's device {} with {}; echoes {}, counter {}; {} faults".format(
        device.get("status", "absent"),
        device.get("service") or "no driver",
        report.get("echoes"),
        report.get("counter"),
        len(report["faults"]),
    )


def serve_gadget(args, report):
    """The device served for the check, its node this user's: (the server process, the probe's
    faults here)."""
    if not os.path.isdir(usb_gadget.GADGET):
        raise RuntimeError(
            f"no device built: `sudo python3 {os.path.join(ROOT, 'tools', 'usb_gadget.py')} up` "
            "builds it, once"
        )
    if usb_gadget.find_device():
        raise RuntimeError(
            "the device is connected already: another `usb_gadget.py serve` runs, which this check "
            "cannot alter or stop"
        )
    argv = shlex.split(args.gadget) + (
        ["--alter", args.alter_usb] if args.alter_usb else []
    )
    server = subprocess.Popen(
        argv, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True
    )
    deadline = time.monotonic() + 10
    while True:
        found = usb_gadget.find_device()
        if found and os.access(
            usb_gadget.device_node(found), os.R_OK | os.W_OK
        ):
            break
        if server.poll() is not None or time.monotonic() > deadline:
            said = (
                server.communicate(timeout=5)[0]
                if server.poll() is not None
                else ""
            )
            server.kill()
            raise RuntimeError(
                "the device was not served, or its node is not this user's: "
                + " ".join(said.strip().splitlines()[-2:])
            )
        time.sleep(0.1)
    report["device_node"] = usb_gadget.device_node(found)
    return server, usb_gadget.probe_answers(found)[1]


def stop_gadget(server):
    if server and server.poll() is None:
        server.terminate()
        try:
            return server.communicate(timeout=10)[0]
        except subprocess.TimeoutExpired:
            server.kill()
    return ""


def usb_check(args, out):
    """The `usb` check: the report, with `passed`."""
    # beside this file; imported here, since live.py imports this module for
    # its command line
    import live

    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {
        "check": "usb",
        "server": args.server,
        "alter": args.alter_usb,
        "passed": False,
        "faults": [],
    }
    session = live.Live(args, out, report)
    server = None
    try:
        server, local = serve_gadget(args, report)
        report["local_faults"] = local
        if args.alter_usb:
            # The fault is the device's: this computer's own reading has to
            # show it too, or the alteration did not take.
            if not local:
                raise RuntimeError(
                    f"the device answered this computer right with --alter-usb {args.alter_usb}"
                )
            live.note(
                f"the device answers {args.alter_usb} wrong, here too: {local[0]}"
            )
        elif local:
            raise RuntimeError(
                "the device itself answers this computer wrong: "
                + "; ".join(local)
            )
        page = open_desktop(live, session)
        if not live.wait_until(
            lambda: page.evaluate(
                f"(() => {{ const b = document.getElementById('{USB_ADD}'); return !!b && !b.hidden; }})()"
            ),
            DEVICES_WITHIN_S,
        ):
            raise RuntimeError(
                "the page offers no USB device to share: the remote desktop did not open URBDRC (on Windows "
                '"Do not allow supported Plug and Play device redirection" has to be Disabled)'
            )
        # Settings, then Devices, as a person would: the window opened where it
        # is closed, which is hidden by its visibility and keeps its boxes
        # (CSSOM View, checkVisibility).
        page.evaluate(
            f"(() => {{ const nav = document.getElementById('{DEVICES_NAV}'); "
            f"if (!nav.checkVisibility({{ visibilityProperty: true }})) document.getElementById('{SETTINGS_BUTTON}').click(); "
            "nav.click(); })()",
            user_gesture=True,
        )
        shared = "no-menu"
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            shared = page.evaluate(
                SHARE_JS
                % {
                    "menu": json.dumps(DEVICES_MENU),
                    "name": json.dumps(usb_gadget.PRODUCT),
                },
                user_gesture=True,
            )
            if shared == "pressed":
                break
            time.sleep(0.5)
        report["share"] = shared
        if shared != "pressed":
            raise RuntimeError(
                f"Devices offers no Share for {usb_gadget.PRODUCT}: {shared}"
            )
        live.note("shared; asking the guest")
        reading = subprocess.run(
            args.guest_usb,
            shell=True,
            capture_output=True,
            text=True,
            timeout=GUEST_WAIT_S * 4,
        )
        lines = [line for line in reading.stdout.splitlines() if "|" in line]
        report["guest"] = lines[-40:]
        if reading.returncode != 0 and not lines:
            raise RuntimeError(
                "the guest command failed: "
                + " ".join((reading.stderr or reading.stdout).split())[-300:]
            )
        got = guest_answers(lines)
        report["guest_device"] = got["device"]
        report["guest_ids"] = got["ids"]
        report["echoes"] = len(got["echo"])
        report["counter"] = got["counter"]
        report["winusb_installed_in_guest"] = got["installed"]
        report["faults"] += guest_faults(got, args.winusb_by_hand)
        live.note(
            "the guest: "
            + (
                "every answer the device computes"
                if not report["faults"]
                else f"{len(report['faults'])} faults"
            )
        )
        report["passed"] = not report["faults"]
    # noqa: BLE001  # said in the report; the guest and the device are still
    # put back
    except Exception as e:
        report["error"] = f"{type(e).__name__}: {e}"
        live.note(report["error"])
    finally:
        session.close()
        said = stop_gadget(server)
        report["gadget"] = said.strip().splitlines()[-1:] if said else []
        with open(os.path.join(out, "report.json"), "w") as f:
            json.dump(report, f, indent=1)
    return report


def open_desktop(live, session):
    """live.py's set-up with no stage: the guest's side of this check is a program in its session
    and not a scene in its browser. Chrome's profile holds the device's grant for the page's
    origin before Chrome starts, so the proxy's port is chosen first. `session` is a live.Live,
    whose close() ends what this starts; the page, signed in."""
    import argparse

    br = live.br
    args, out = session.args, session.out
    host, port = (
        os.environ["RDP_HOST"],
        int(os.environ.get("RDP_PORT") or 3389),
    )
    proxy_port = live.free_port()
    # noqa: SIM115
    session.proxy_log = open(os.path.join(out, "proxy.log"), "w")
    session.proxy_argv = [
        os.path.join(live.ROOT, "target", "release", "remo-proxy"),
        "--listen",
        f"127.0.0.1:{proxy_port}",
        "--allow-cidr",
        f"{host}/32:{port}",
        "--server-pin",
        os.environ["RDP_SERVER_PIN"],
    ]
    session.proxy = subprocess.Popen(
        session.proxy_argv, stdout=session.proxy_log, stderr=session.proxy_log
    )
    origin = f"http://localhost:{proxy_port}"
    profile = os.path.join(session.scratch, "chrome-profile")
    os.makedirs(os.path.join(profile, "Default"), exist_ok=True)
    with open(os.path.join(profile, "Default", "Preferences"), "w") as f:
        json.dump(webusb_grant(origin), f)
    argv = [
        "google-chrome",
        "--no-sandbox",
        "--no-first-run",
        "--remote-debugging-pipe",
        "--user-data-dir=" + profile,
        f"--window-size={args.width + 40},{args.height + 120}",
        "--disable-background-timer-throttling",
        "--disable-renderer-backgrounding",
        br.MUTE_AUDIO,
        "--headless=new",
        "about:blank",
    ]
    # noqa: SIM115
    session.cdp = br.Cdp(argv, open(os.path.join(out, "chrome.log"), "w"))
    page = session.page = br.Page(
        session.cdp, os.path.join(out, "console.log")
    )
    deadline = time.monotonic() + 10
    while True:
        try:
            page.navigate(f"{origin}/?log=debug")
            break
        except (RuntimeError, TimeoutError):
            if time.monotonic() > deadline:
                raise
            time.sleep(0.2)
    allowed = page.evaluate(
        "navigator.usb ? navigator.usb.getDevices().then((ds) => ds.map((d) => "
        "d.productName)) : null",
        await_promise=True,
    )
    session.report["allowed"] = allowed
    if not allowed or usb_gadget.PRODUCT not in allowed:
        raise RuntimeError(
            f"Chrome does not list the device as allowed for {origin}: {allowed}"
        )
    ns = argparse.Namespace(
        user=os.environ["RDP_USER"],
        host=host,
        port=port,
        domain="",
        display=None,
        width=args.width,
        height=args.height,
        expect_refusal=False,
        clipboard=None,
        clipboard_controls=None,
        clipboard_auto=False,
        audio=False,
        clipboard_limit=None,
    )
    if not br.connect(page, ns, os.environ["RDP_PASSWORD"]):
        raise RuntimeError(f"the page did not sign in: {page.status()}")
    session.type_sign_in(args.sign_in)
    live.note("signed in")
    return page


def main():
    """The check run on its own, as live.py runs its checks."""
    import argparse
    import harness_log

    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    add_parser(ap.add_subparsers(dest="what", required=True))
    ap.add_argument("--verbose", action="store_true")
    args = ap.parse_args()
    harness_log.setup(verbose=args.verbose)
    for name in ("RDP_HOST", "RDP_USER", "RDP_PASSWORD", "RDP_SERVER_PIN"):
        if not os.environ.get(name):
            ap.error(
                f"{name} is not set (the sign-in is the RDP_* variables')"
            )
    out = args.out or os.path.join(
        ROOT, "recordings", "runs", time.strftime("%Y%m%d-%H%M%S")
    )
    report = usb_check(
        args, os.path.join(out, f"live-{args.server or 'server'}-usb")
    )
    for fault in report["faults"]:
        print("  " + fault)
    print(
        "{}  {} usb: {}".format(
            "pass" if report["passed"] else "FAIL",
            args.server or os.environ["RDP_HOST"],
            report.get("error") or summary(report),
        )
    )
    print(f"the run is in {out}")
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
