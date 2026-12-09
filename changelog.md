# Changelog

## 0.1.0 (unreleased)

The first release of remo: Remote Desktop in the browser, made of
remo-client, the app in the browser, and remo-proxy, the program that serves
it and carries its connection to the RDP server.

### What it does

- **Encrypted from the browser to the server.** remo-client does the RDP
  server's TLS itself (1.3 or 1.2, X25519MLKEM768 offered first), over a
  WebSocket through remo-proxy, which relays what it cannot read. It checks
  the server's certificate by a pin, a CA, or (for a test) the handshake
  signature alone, and signs in with CredSSP and NTLMv2 tied to that
  certificate.
- **The picture** as H.264 through the browser's own decoder (WebCodecs),
  in a background worker, falling back to software on its own; and for
  servers that send no video, ClearCodec, Planar and RemoteFX Progressive in
  the graphics pipeline, and RLE, planar and NSCodec bitmaps on the older
  path, decoded by remo itself.
- **Two monitors** in one window, or in Chrome and Edge a window on each of
  two screens; the desktop follows the window's size, at full resolution on a
  high-DPI screen if you want, or up to twice the window's size and shown
  whole in it, for more room on the desktop, shrunk by the browser or, if you
  turn it on, by a sharper Lanczos filter of remo's own.
- **The clipboard** both ways, per connection and off by default: text,
  images (PNG, JPEG, GIF, bitmaps) and files, a large copy streamed to disk;
  control characters removed from text that comes from the remote by default.
  A large paste goes a slice at a time, so sound and typing carry on while it
  crosses; each connection says its largest text, 2 MiB unless you choose 8
  or 32. With Sync automatically in Chrome, a copy made while the session is
  reconnecting is offered once it is back, and a copy it has already sent to
  the remote desktop is not sent again when you paste it there.
- **Sound**, Opus or PCM, with volume and mute on the session bar, kept whole
  on a shaky connection: a little later rather than broken up. Where it
  still runs dry, it fades out and back in rather than stopping hard, and
  Logs says how long each gap was.
- **Your camera and microphone** shared with the remote computer's
  applications, from Settings, under Devices, each connection remembering
  whether it shares them; and to a Windows server other USB devices your
  browser can open with WebUSB. Nothing is shared until you share it, and
  the session bar shows a mark while anything is.
- **The keyboard** as the keys pressed, Mac shortcuts, AltGr on Windows. Each
  key goes pressed and released at once unless a connection chooses another
  way, so neither a delay nor a connection that drops can make the remote
  repeat it.
- **On a phone or tablet**, touch gestures and zoom, a desktop in the
  screen's shape, drawn with the screen's own pixels so its text is sharp
  however far you zoom in, and an on-screen keyboard the picture and the
  session bar make room for, with a pinch out to see all of the desktop over
  it.
- **Reconnects** on its own after a lost connection, back into the same
  session on gnome-remote-desktop, also from a tab in the background on a
  computer; a line at the top of the window says when the connection is
  unstable.
- **remo-proxy** refuses by default: an allowlist checked after DNS, RDP's
  first bytes each way, Origin checks, session and connection limits and
  timeouts; it logs who and where, never what. `--version` names its build.
- **One container image**, `ghcr.io/patchon/remo`, started with one command
  and a pin, or a binary built from source and run as a systemd service.

### Tested with

- gnome-remote-desktop 51 on Fedora 45 every day, with H.264 encoded with
  NVENC; and in a lab of virtual machines gnome-remote-desktop 51 on Fedora
  45 and 46 on Ubuntu 24.04 without a hardware encoder, xrdp 0.10.1 on
  Debian 13, Windows 10 and 11, and Windows Server 2016, 2019 and 2025.
- Chrome, on desktops and on Android. Edge runs the same engine. Firefox
  and Safari are best effort: nothing is tested in them.

The [compatibility documentation](docs/compatibility.md) says what each
server does differently.

### Known limits

- Not decoded: the graphics pipeline's Alpha and RemoteFX codecs, Planar's
  YCoCg forms, and the second view of AVC444, whose pictures are shown at
  4:2:0 colour. No server tested sends the first three; an area sent in one
  of them is not drawn.
- A Windows server without the May 2018 updates is refused, and so are
  Windows Server 2012 R2 and Windows 8.1, which offer none of the ciphers
  remo takes.
- A server that does not ask for the password inside CredSSP, as xrdp, gets
  none from remo: you type it at the server's own sign-in window.
- A Windows server that asks the client for a Remote Desktop licence is
  refused.
- USB devices go to a Windows server alone, and only those of the classes a
  browser can open: a webcam or a microphone goes as a camera and a
  microphone, and a keyboard, a mouse or a disk not at all.
- On gnome-remote-desktop a shared microphone can be silent for a whole
  recording, the server's own doing; a PipeWire setting on the server
  removes it (see the [compatibility documentation](docs/compatibility.md)).
- Not supported: drive, printer and smart card redirection, RemoteApp, RD
  Gateway and Kerberos sign-in.
- On a slow downlink, a burst of pictures from gnome-remote-desktop, such as
  a terminal printing a long paste, can hold the sound up by a second: the
  sound waits behind the pictures in the one connection. Its gaps fade, and
  the picture is never held back for the sound.
- The container image is built for x86_64.

### Licence

remo's own work is AGPL-3.0-or-later; the original work it began from,
rustrdp by Hajime Nakagami, is GPL-3.0, which keeps applying to its parts.
See the README's History and licence.
