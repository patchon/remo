#!/usr/bin/env python3
"""The test suite's `license` check (docs/design/2026-12-28-remote-desktop-licensing.md): a Remote
Desktop Session Host that asks for a licence, signed in to twice by the page, held to what its
licence server says it issued.

    RDP_HOST=... RDP_PORT=3389 RDP_USER=... RDP_PASSWORD=... RDP_SERVER_PIN=sha256//... \\
    python3 tools/suite/live.py license --guest-licenses 'COMMAND that runs
        tools/suite/license_guest.ps1 in the guest and prints its lines' [--forget]

The guest is a Windows Server with the session host's role, in its per-device mode, and a licence
server of its own. The page signs in, is disconnected and loaded again, and signs in once more, in
one browser that has never been there:

- **before the first sign-in the browser keeps nothing** for licensing, and after it one ID and
  one licence;
- **the licence server issued one licence**, to that ID, under the name the connection began with:
  Windows Server 2025 lists Client Core Data's clientName, `remo` for every browser, and not the
  name in the licence request;
- **the second sign-in gives that licence back**, by the page's own log, and uses no other: the
  licence server's list is as it was, and the browser keeps the same ID and one licence.

`--forget` clears what the browser keeps between the two, as clearing the site's data does: the
check's own check, which has to fail, by the second licence that uses up.

What the guest says, and what is wrong with it:

    >>> listed_id('6d685ba4c5f56d68')
    'a45b686d686df5c5'
    >>> before = licenses({'license': [['0800' + 'AA' * 16, 'remo', '2027-03-28']]})
    >>> mine = '000102030405060708090a0b0c0d0e0f'
    >>> after = {**before, '080003020100070605040b0a09080f0e0d0c': 'remo'}
    >>> issued_faults(before, after, mine)
    []
    >>> issued_faults(before, before, mine)
    ['the licence server issued 0 licences, not 1']
    >>> issued_faults({}, after, mine)
    ['the licence server issued 2 licences, not 1']
    >>> issued_faults(before, {**before, '0800' + 'bc' * 16: 'other'}, mine)
    ["the licence is another ID's than the browser's", "the licence is listed as 'other', not 'remo'"]
"""

import json
import os
import re

import live_print  # beside this file: the guest's command and its lines

KEPT_JS = "JSON.parse(localStorage.getItem('remo.licenses'))"
# Core's words in the page's Logs (remo-core/src/protocol/lic/mod.rs), read
# whatever the log's filter shows.
LOG_JS = "document.getElementById('detailsBox').textContent"
ISSUED = "the server issued this client a licence"
GIVEN = "giving the server the licence it issued before"
# Client Core Data's clientName, as core sends it.
NAME = "remo"


def add_parser(sub):
    """The `license` check's command line, on live.py's subcommands."""
    lic = sub.add_parser(
        "license",
        help="two sign-ins to a session host that asks for a licence, held to what its licence "
        "server issued",
    )
    lic.add_argument(
        "--guest-licenses",
        required=True,
        metavar="COMMAND",
        help="a command that runs tools/suite/license_guest.ps1 in the guest and prints its lines "
        "(the lab's license-guest)",
    )
    lic.add_argument(
        "--forget",
        action="store_true",
        help="clear what the browser keeps between the two sign-ins: the check's own check, which "
        "has to fail",
    )
    live_print.add_common(lic)


def summary(report):
    """The check's one line."""
    return "{} issued over two sign-ins, listed as {}; {} faults".format(
        report.get("issued"), report.get("name"), len(report["faults"])
    )


def licenses(said):
    """The licences the guest named: name by hardware ID, in lower case."""
    return {
        hardware.lower(): name
        for hardware, name, _ends in said.get("license", [])
    }


def listed_id(identity):
    """An ID as the licence server lists it: CLIENT_HARDWARE_ID's Data1 to Data4 (MS-RDPELE
    2.2.2.3.1), four little-endian numbers each written as a number, where the browser keeps their
    bytes."""
    numbers = [identity[at : at + 8] for at in range(0, len(identity), 8)]
    return "".join(bytes.fromhex(n)[::-1].hex() for n in numbers)


def issued_faults(before, after, identity):
    """What the licence server issued between two lists, other than one licence to `identity`, the
    ID the browser keeps."""
    new = {
        hardware: name
        for hardware, name in after.items()
        if hardware not in before
    }
    if len(new) != 1:
        return [f"the licence server issued {len(new)} licences, not 1"]
    faults = []
    ((hardware, name),) = new.items()
    # What comes before it is the platform's.
    if not hardware.endswith(listed_id(identity)):
        faults.append("the licence is another ID's than the browser's")
    if name != NAME:
        faults.append(f"the licence is listed as {name!r}, not {NAME!r}")
    return faults


def kept_faults(kept):
    """What the browser keeps, other than an ID and one licence."""
    if not kept or not re.fullmatch(r"[0-9a-f]{32}", kept.get("id") or ""):
        return ["the browser keeps no ID"]
    if len(kept["held"]) != 1:
        return [f"the browser keeps {len(kept['held'])} licences, not 1"]
    return []


def license_check(args, out):
    """The `license` check: the report, with `passed`."""
    # beside this file; imported here, since live.py imports this module for
    # its command line
    import live

    os.makedirs(out, mode=0o700, exist_ok=True)
    report = {
        "check": "license",
        "server": args.server,
        "passed": False,
        "faults": [],
        "forget": args.forget,
    }
    faults = report["faults"]
    session = live.Live(args, out, report)
    try:
        said = live_print.ask_guest(args.guest_licenses)
        report["mode"] = said["server"][0][0]
        if report["mode"] != "PerDevice":
            raise RuntimeError(
                f"the guest licenses {report['mode']}, not per device"
            )
        before = licenses(said)

        session.open(None)
        page = session.page
        if ISSUED not in page.evaluate(LOG_JS):
            faults.append("the page's log has no licence issued")
        first = page.evaluate(KEPT_JS)
        faults += kept_faults(first)
        if faults:
            raise RuntimeError("the first sign-in left no licence kept")
        after = licenses(live_print.ask_guest(args.guest_licenses))
        faults += issued_faults(before, after, first["id"])
        live.note("one licence issued and kept; signing in again")

        if args.forget:
            page.evaluate("localStorage.removeItem('remo.licenses')")
        session.sign_in_again()
        if GIVEN not in page.evaluate(LOG_JS):
            faults.append("the second sign-in gave no licence back")
        second = page.evaluate(KEPT_JS)
        faults += kept_faults(second)
        if second and second["id"] != first["id"]:
            faults.append("the browser asked with another ID")
        again = licenses(live_print.ask_guest(args.guest_licenses))
        faults += [
            f"over both sign-ins: {fault}"
            for fault in issued_faults(before, again, first["id"])
        ]
        report["issued"] = len(again.keys() - before.keys())
        report["name"] = again.get(
            next((h for h in again if h.endswith(listed_id(first["id"]))), "")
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
