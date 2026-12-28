# Checking printing and shared folders

This page shows you how to check printing to this computer and a shared
folder against a real server: the two live checks, what the guest needs for
them, and what is left to try by hand.

Both are part of the [test suite](../design/2026-11-17-the-test-suite.md)'s
live half, `tools/suite/live.py`. The other testing guides are listed in the
[testing index](readme.md).

## Before you start

- Build the proxy with `make proxy`. The checks run the page as it ships,
  through a proxy of their own.
- Chrome, and for the print check `pdftotext` and `pdfinfo`, which Fedora has
  in `poppler-utils`.
- The server and a test account, in the variables the
  [test server guide](test-server.md) describes: `RDP_HOST`, `RDP_PORT`,
  `RDP_USER`, `RDP_PASSWORD` and `RDP_SERVER_PIN`.
- A command of yours that runs a script in the guest, in the test account's
  own session, and prints what the script printed. A printer and a folder
  belong to one session, so a script run as another user, or as a service,
  does not see them.

| Check | Servers | The script your command runs |
|---|---|---|
| `print` | Windows 10 and 11, Windows Server 2016 and later | `tools/suite/print_guest.ps1` |
| `folder` | Windows 10 and 11, Windows Server 2025, xrdp | `tools/suite/folder_guest.ps1`, or `folder_guest.sh` on xrdp |

The scripts' first comments list the lines they print. The check adds
`-Gone` (`gone` for a folder) to your command when it waits for the printer
or the folder to go.

## Printing

```bash
# Print two documents on the page's printer, and compare what Save saves
$ > python3 tools/suite/live.py print --guest-print 'COMMAND'

# The same, with the switch remembered by the connection and never pressed
$ > python3 tools/suite/live.py print --guest-print 'COMMAND' --remembered
```

It turns Print to this computer on, has the guest print two documents of
computed lines, and passes when:

- the card shows a row for each, and nothing opened or was saved before a
  button was pressed;
- Open opens a tab, and Save saves a PDF whose text, pages and paper are what
  was printed;
- the printer goes from the guest once the switch is off.

## A folder

```bash
# Share a folder of computed files, and compare the guest's copy of it
$ > python3 tools/suite/live.py folder --guest-folder 'COMMAND'

# On a home connection: 20 Mbit/s up, and 40 ms more each round trip
$ > python3 tools/suite/live.py folder --guest-folder 'COMMAND' \
                                       --up-kbit 20000 --delay-ms 20 --many 5

# With the connection cut once the folder is shared
$ > python3 tools/suite/live.py folder --guest-folder 'COMMAND' --cut
```

It passes when:

- every file of the guest's copy has the size and the SHA-256 of the one
  here, none missing and none added;
- creating, changing, renaming and deleting were all refused;
- the page's round trip to the proxy stayed short while the files crossed;
- the folder goes from the guest after Stop, and with `--cut` came back by
  itself first.

A few things to know:

- With a delay, share few files (`--many 5`). A guest asks some twenty
  questions a file, one after another, so the usual 200 small files take
  longer than the check waits.
- No script can press the browser's own folder picker, so the check drops
  its folder on the page and answers the page's one call of the picker with
  that. It gives the same kind of handle.
- xrdp shows its own sign-in window, which `--sign-in` types into, and shows
  again after a cut.

## See each check fail

A check that cannot fail proves nothing. Each has a switch that holds it to
something that did not happen, and has to fail with it:

```bash
# One line other than was printed
$ > python3 tools/suite/live.py print --guest-print 'COMMAND' --alter-print

# One byte other than was shared
$ > python3 tools/suite/live.py folder --guest-folder 'COMMAND' --alter-folder
```

## By hand

These need a person:

- the browser's folder picker, and the question it asks before the page may
  read the folder;
- an Office document opened straight from the folder, and a folder of
  thousands of files;
- Open and Save on a phone.

## Without a server

`make check` runs the parsers' and the page's own tests of both. Two fuzz
targets feed core a server's requests in any order, `rdpdr` with a printer
and `folder` with a folder and the page's answers:

```bash
$ > make fuzz TARGET=folder TIME=300
```
