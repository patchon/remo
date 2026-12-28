# Checking Remote Desktop licences

This page shows you how to check that remo gets, keeps and gives back a
Remote Desktop licence, against a real Remote Desktop Session Host. What it
rests on is in [the design](../design/2026-12-28-remote-desktop-licensing.md).
The other testing guides are listed in the [testing index](readme.md).

## Before you start

- Build the proxy with `make proxy`. The check runs the page as it ships,
  through a proxy of its own, in a new Chrome that has never been there.
- A Windows Server with the roles Remote Desktop Session Host and Remote
  Desktop Licensing, licensing **per device** from its own licence server.
  The licence server need not be activated: it then issues temporary
  licences, 90 days each.
- The server and a test account, in the variables the
  [test server guide](test-server.md) describes: `RDP_HOST`, `RDP_PORT`,
  `RDP_USER`, `RDP_PASSWORD` and `RDP_SERVER_PIN`.
- A command of yours that runs `tools/suite/license_guest.ps1` on the server
  as an administrator, and prints what the script printed: the licensing mode
  and each licence issued.

## The check

```bash
# Sign in twice, and compare what the browser keeps with the server's list
$ > python3 tools/suite/live.py license --guest-licenses 'COMMAND'
```

It passes when:

- after the first sign-in the browser keeps one ID and one licence, and the
  licence server has issued one licence more, to that ID;
- the second sign-in, after a disconnect and a fresh load of the page, gives
  that licence back, and the licence server's list is as it was.

Each run uses up one licence. It takes about 10 s.

## See the check fail

A check is believed once it has been seen to fail on a fault:

```bash
# The browser forgets its ID and licence between the two sign-ins
$ > python3 tools/suite/live.py license --guest-licenses 'COMMAND' --forget
```

It has to fail, with two licences issued and not one.

## Core alone

`make live_login` signs in without the page, with an ID and a licence file of
your choosing ([the test server guide](test-server.md)). It is how the runs in
the design were made: another ID, a damaged licence, one that has run out.

## Not covered

- A server that refuses. None was seen to, not even with its grace period
  over. What the page says then rests on the specification and on tests with
  made-up refusals.
- An activated licence server and the permanent licences it issues, and
  servers older than Windows Server 2025.
