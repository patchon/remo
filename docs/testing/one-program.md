# Checking one program

This page shows you how to check that remo opens a single Windows program in
place of the desktop, against a real Windows computer. How it works and why is
in [the design](../design/2026-12-28-one-program-in-the-tab.md). The other
testing guides are listed in the [testing index](readme.md).

## Before you start

- Build the proxy with `make proxy`. The check runs the page as it ships,
  through a proxy of its own.
- A Windows computer that allows the program, `notepad` unless you say
  another. The [compatibility documentation](../compatibility.md#one-program-in-place-of-the-desktop)
  shows how to allow it. The name you give it has to be its process's too.
- The computer and a test account, in the variables the
  [test server guide](test-server.md) describes: `RDP_HOST`, `RDP_PORT`,
  `RDP_USER`, `RDP_PASSWORD` and `RDP_SERVER_PIN`. The account must not be
  signed in when the check starts.
- A command of yours that runs `tools/suite/program_guest.ps1` on the computer
  as an administrator, and prints what the script printed: the account's
  sessions, and which of them the program and the desktop run in. The script's
  first comment lists the lines and its arguments.

## The check

```bash
# Open Notepad, come back to it, minimise, close and start it again
$ > python3 tools/suite/live.py program --guest-program 'COMMAND'

# The same on a desktop of twice the pixels each way
$ > python3 tools/suite/live.py program --guest-program 'COMMAND' --scale 2
```

It passes when:

- one of the program runs there and no desktop, and next to nothing of the
  picture is black round it;
- ten different texts, each copied here and pasted there, all arrive in order;
- a second sign-in brings the same process back, and no other;
- minimised by its own button, it comes back filling the picture, and has the
  keyboard: the Alt+F4 that follows has to reach it;
- closed, the page says so, and **Start again** starts a new one;
- closed for good, Windows ends the session by itself, and the start page says
  the program is closed;
- a program the computer does not allow ends in the page's own words for it.

It takes about a minute, a third of it Windows' own wait before it ends the session.

## See the check fail

A check is believed once it has been seen to fail on a fault:

```bash
# The whole desktop is opened instead
$ > python3 tools/suite/live.py program --guest-program 'COMMAND' --desktop
```

It has to fail, with the desktop there as well.

For the pastes, `--proxy` with a build from before 2026-12-28 has to fail too,
naming the texts that never arrived
([why](../design/2026-12-28-a-paste-that-waits-for-the-clipboard.md)).

## What to try by hand

- A program with several windows, and its dialogs: closing one window is not
  closing the program. Windows 11's Notepad opens another with Ctrl+Shift+N.
- **Start it with** a file, with a variable in its path: `%windir%\win.ini` in
  Notepad.
- A connection with **Fit to browser window**, and the browser resized: the
  program follows.

## Core alone

The `rail` channel and the window orders have unit tests on the
specification's own byte examples, properties over arbitrary bytes, and a fuzz
target, `make fuzz TARGET=program`.

## Not covered

- A program published in a session collection.
- A program that shows a splash window first, or asks for an administrator's
  rights.
- The desktop's lock screen over a program.
