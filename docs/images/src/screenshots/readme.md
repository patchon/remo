# The screenshots

`docs/images/screenshots/` holds the pictures of remo that the
[README](../../../../readme.md) and the [screenshots page](../../../screenshots.md)
show, each in a light and a dark version, which GitHub picks by the
reader's theme. `make.py` makes them in two steps.

## Taking them

`make.py` runs the page as it ships, through the release proxy
(`target/release/remo-proxy`, made by `make proxy`), in headless Chrome at
twice the pixels: a window of 1440 × 900, or with `--phone` a phone's
412 × 915 with touch. It saves PNG files under `recordings/screenshots/`,
which git ignores.

The card and its settings need nothing but the proxy. A session signs in to
the RDP server that `RDP_HOST`, `RDP_PORT`, `RDP_USER`, `RDP_PASSWORD` and
`RDP_SERVER_PIN` name, as the live checks read them
([test server guide](../../../testing/test-server.md)):

```sh
# The card, its settings, a session, Sound, Monitor and Logs, light and dark
python3 docs/images/src/screenshots/make.py --out recordings/screenshots/run \
  --prepare 'SETUP {scheme}' --sound 'PLAY' --type clear --type cal

# The card and a session on a phone
python3 docs/images/src/screenshots/make.py --out recordings/screenshots/run \
  --phone --prepare 'SETUP {scheme}' --type clear --type cal

# A session's desktop alone, with the Super or Windows key pressed for a
# second picture (GNOME's overview, Windows' Start menu)
python3 docs/images/src/screenshots/make.py --out recordings/screenshots/run \
  --session-only --desktop-only --prefix w11- --also start=Meta \
  --prepare 'SETUP {scheme}' --type clear --type ls
```

`--prepare` is your own command, run once signed in and again before the dark
pictures, with `{scheme}` replaced by `light` or `dark`. It sets the remote
desktop up for the pictures: its theme, a wallpaper, the windows on it.
`--sound` starts something playing there, for the Sound and Monitor
pictures. `--sign-in` types a server's own sign-in window, as the live checks
do. `--drag X1,Y1,X2,Y2` moves a window and `--type` types a line into the
one in front. `make.py --help` lists the rest. How a server is set up for the
pictures belongs to that server, so none of it is in this tree.

## Publishing them

```sh
python3 docs/images/src/screenshots/make.py publish recordings/screenshots/chosen
```

`publish` reads the chosen PNG files, named as the runs name them, and writes
`PUBLISHED`'s pictures into `docs/images/screenshots/` as WebP:

- a window's pictures at 1760 pixels wide, twice the 880 that GitHub shows at
  most;
- the start page (`start-page`) cut out round its card, the box that holds
  Connect, in the window's shape so that it sits in a row with the others;
- a phone's start page and session side by side;
- the corners rounded, with a thin outline round each picture so that it
  stands out on a white page and on a dark one.

If the hook's private-terms check (`git config hooks.privateTerms`) would
refuse a picture's compressed bytes, which can hold a term's letters by
chance, the picture is saved again one quality step lower.

## Nothing private in them

- Everything named in them is made up:
  - the saved connections (`EXAMPLES`) and the account, `alice`;
  - the name `desk-01`, which the proxy resolves through a hosts file of its
    own to `192.0.2.10`, an address reserved for documentation (RFC 5737);
  - in network namespaces of its own (`unshare`), a relay on that address
    that leads to the real server, so Logs and the proxy's own lines name
    nobody's machine.
- `make.py` refuses to save a picture whose page shows, as text in view, the
  real server's address, its key, the password, or a word of
  `SCREENSHOT_FORBID` (separated by commas).
- The remote desktop is a picture and is not checked by `make.py`. Look at
  every picture before it is committed: no machine's name or address, no
  account but the made-up one, nothing of a person's.
- What `make.py` takes stays under `recordings/` and is never committed.

The pictures were taken of:

- GNOME Remote Desktop 51 on Fedora 45, with GNOME Shell 51;
- Windows 11 Enterprise Evaluation, version 26H2.

remo asks a server for no wallpaper (Client Info's `PERF_DISABLE_WALLPAPER`),
which Windows honours, so its desktop is black. The pictures show GNOME's and
Windows' own interfaces and the icons that come with them, each its owner's.
