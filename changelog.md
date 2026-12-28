# Changelog

This file lists what each release of remo brings, newest first.

## Unreleased

- **One Windows program in place of the whole desktop.** In a connection's
  settings, under Connection, choose One program and give its name. The
  program fills the tab, with its menus and dialogs over it. Microsoft calls
  this RemoteApp, and whoever runs the Windows computer has to allow the
  program first.
- **A folder of this computer's in the session.** Choose a folder in
  Settings, under Devices, and open its files on a Windows or xrdp desktop
  without copying them there first. It is read-only, and shared until you
  stop it or the session ends. In Chrome and Edge.
- **Printing to this computer.** Turn on Print to this computer in Settings,
  under Devices, and a Windows server has a printer named remo. What you
  print on it comes to your browser as a PDF, to open, save or print here.
- **Signing in to a company's terminal server.** A Windows Server set up as a
  Remote Desktop Session Host asks for a Remote Desktop licence, and remo now
  answers. The browser keeps a random ID and the licence it is given, so it
  uses one of the company's licences however often you sign in.
- A text copied on this computer and pasted on a Windows desktop now arrives
  every time. Often nothing was pasted, and sometimes the copy before it.
- A Windows server that points at an empty place in its picture cache
  (ClearCodec) no longer leaves a column of the old picture on the screen.

## 0.1.0 (2026-12-21)

The first release of remo: Remote Desktop in the browser, made of
remo-client, the app in the browser, and remo-proxy, the program that serves
it and carries its connection to the RDP server.

### What it does

#### Encrypted from the browser to the server

- The TLS to the RDP server is remo-client's own, TLS 1.3 or 1.2 with
  X25519MLKEM768 offered first, carried over a WebSocket through remo-proxy,
  which relays what it cannot read.
- It checks the server's certificate by a pin, a certificate authority, or,
  for a test, the handshake signature alone.
- It signs in with CredSSP and NTLMv2, tied to that certificate.

#### The picture

- H.264 goes through the browser's own decoder (WebCodecs), in a background
  worker, and falls back to software decoding by itself.
- For servers that send no video, ClearCodec, Planar and RemoteFX Progressive
  in the graphics pipeline, and RLE, planar and NSCodec bitmaps on the older
  path, are decoded by remo itself.

#### Two monitors

- Two monitors in one window, or, in Chrome and Edge, a window on each of two
  screens.
- The desktop follows the window's size, at full resolution on a high-DPI
  screen if you want.
- Or it can be up to twice the window's size and shown whole in it, for more
  room on the desktop, shrunk by the browser or, if you turn it on, by a
  sharper Lanczos filter of remo's own.

#### The clipboard

- Shared both ways, for each connection, and off by default: text, images
  (PNG, JPEG, GIF and bitmaps) and files, with a large copy saved straight to
  disk.
- Control characters are removed by default from text that comes from the
  remote desktop.
- A large paste goes a slice at a time, so sound and typing carry on while it
  crosses. Each connection sets its largest text: 2 MiB unless you choose 8
  or 32.
- With Sync automatically in Chrome, a copy made while the session is
  reconnecting is offered once it is back, and a copy it has already sent to
  the remote desktop is not sent again when you paste it there.

#### Sound

- Opus or PCM, with volume and mute on the session bar.
- Kept whole on a shaky connection: a little later, rather than broken up.
- Where it still runs dry, it fades out and back in rather than stopping
  hard, and Logs says how long each gap was.

#### Your camera, microphone and USB devices

- Your camera and microphone can be shared with the remote computer's
  applications, from Settings, under Devices, and each connection remembers
  whether it shares them.
- A Windows server also takes other USB devices that your browser can open
  with WebUSB.
- Nothing is shared until you share it, and the session bar shows a mark
  while anything is.

#### The keyboard

- Keys arrive as the keys you pressed, with Mac shortcuts and AltGr on
  Windows.
- Each key goes pressed and released at once unless a connection chooses
  another way, so neither a delay nor a dropped connection can make the
  remote desktop repeat it.
- A modifier key whose release the browser never reported, as after a Mac's
  screenshot shortcut, is let go at the next event that says it is up, so
  Shift does not stay pressed on the remote desktop.

#### On a phone or tablet

- Touch gestures and zoom.
- A desktop in the screen's shape, drawn with the screen's own pixels, so its
  text stays sharp however far you zoom in.
- An on-screen keyboard that the picture and the session bar make room for,
  with a pinch out to see all of the desktop over it.

#### Reconnecting

- A lost connection reconnects by itself, back into the same session on
  GNOME Remote Desktop, also from a tab in the background on a computer,
  once while you are away.
- Coming back to the tab, or opening a laptop that slept, the page checks
  the connection at once and reconnects within a few seconds if it gets no
  answer.
- A line at the top of the window says when the connection is unstable.
- When a sign-in in front of the proxy has run out, such as Cloudflare
  Access's, the page says so and offers Sign in again rather than
  reconnecting for ever.

#### Seeing what is going on

- Logs, Statistics and a live Monitor of the session in the session window,
  which can pop out into a window of their own; Logs shows each line's time
  since Connect or, if you choose, its time of day.

#### The proxy

- It refuses by default: an allowlist checked after DNS, a check of RDP's
  first bytes in each direction, an Origin check, and limits on sessions,
  connections and time.
- It logs who connected and where to, never what was sent.
- `--version` names the build it came from.

#### Installing

- One container image, `ghcr.io/patchon/remo`, started with one command and a
  pin.
- Or a binary built from source and run as a systemd service.

### Tested with

- GNOME Remote Desktop 51 on Fedora 45, every day, with H.264 encoded by
  NVENC.
- In a lab of virtual machines:
  - GNOME Remote Desktop 51 on Fedora 45, and 46 on Ubuntu 24.04, without a
    hardware encoder;
  - xrdp 0.10.1 on Debian 13;
  - Windows 10 and 11, and Windows Server 2016, 2019 and 2025.
- Chrome, on desktops and on Android. Edge runs the same engine. Firefox and
  Safari are best effort: nothing is tested in them.

The [compatibility documentation](docs/compatibility.md) says what each
server does differently.

### Known limits

- Not decoded: the graphics pipeline's Alpha and RemoteFX codecs, Planar's
  YCoCg forms, and the second view of AVC444, whose pictures are shown at
  4:2:0 colour. No server tested sends the first three; an area sent in one
  of them is not drawn.
- A Windows server without the May 2018 updates is refused, and so are
  Windows Server 2012 R2 and Windows 8.1, which offer none of the ciphers
  remo-client takes.
- A server that does not ask for the password inside CredSSP, as xrdp, gets
  none from remo: you type it at the server's own sign-in window.
- A Windows server that asks the client for a Remote Desktop licence is
  refused.
- USB devices go to a Windows server alone, and only those of the classes a
  browser can open: a webcam or a microphone goes as a camera and a
  microphone, and a keyboard, a mouse or a disk not at all.
- On GNOME Remote Desktop a shared microphone can be silent for a whole
  recording, the server's own doing; a PipeWire setting on the server
  removes it (see the [compatibility documentation](docs/compatibility.md)).
- On a slow downlink, a burst of pictures from GNOME Remote Desktop, such as
  a terminal printing a long paste, can hold the sound up by a second: the
  sound waits behind the pictures in the one connection. Its gaps fade, and
  the picture is never held back for the sound.
- Not supported: drive, printer and smart card redirection, RemoteApp, RD
  Gateway and Kerberos sign-in.
- The container image is built for x86_64.

### Licence

The project's own work is AGPL-3.0-or-later. The original work it began
from, rustrdp by Hajime Nakagami, is GPL-3.0, which keeps applying to its
parts.
The readme's [history and licence](readme.md#history-and-licence) section
says more.
