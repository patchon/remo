# Changelog

## 0.1.0 (2026-11-08)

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
  in a background worker, falling back to software on its own; and RLE,
  planar and NSCodec bitmaps for servers that send no video.
- **Two monitors** in one window, or in Chrome and Edge a window on each of
  two screens; the desktop follows the window's size, at full resolution on a
  high-DPI screen if you want.
- **The clipboard** both ways, per connection and off by default: text,
  images (PNG, JPEG, GIF, bitmaps) and files, a large copy streamed to disk;
  control characters removed from text that comes from the remote by default.
- **Sound**, Opus or PCM, with volume and mute on the session bar.
- **The keyboard** as the keys pressed, Mac shortcuts, AltGr on Windows, four
  ways to send keys on a slow network; touch gestures, zoom and an on-screen
  keyboard on a phone.
- **Reconnects** on its own after a lost connection, back into the same
  session on gnome-remote-desktop.
- **remo-proxy** refuses by default: an allowlist checked after DNS, RDP's
  first bytes each way, Origin checks, session and connection limits and
  timeouts; it logs who and where, never what. `--version` names its build.
- **One container image**, `ghcr.io/patchon/remo`, started with one command
  and a pin, or a binary built from source and run as a systemd service.

### Known limits

- Tested against gnome-remote-desktop 51 on Fedora 45, with H.264 encoded with
  NVENC. grd sends H.264 only with a hardware encoder (an
  NVIDIA card, or VA-API on Intel or AMD); without one it sends RemoteFX
  Progressive, which remo does not decode yet, so no picture shows. Windows
  servers are built to the specifications and not yet tested.
- Not decoded: the graphics pipeline's RemoteFX, Progressive, ClearCodec,
  Planar and Alpha codecs; an area a server sends in one of them is not
  drawn.
- A Windows server that asks the client for a Remote Desktop licence is
  refused.
- Not supported: drive, printer, smart card and USB redirection, the
  microphone and camera, RemoteApp, RD Gateway and Kerberos sign-in.
- The container image is built for x86_64.

### Licence

remo's own work is AGPL-3.0-or-later; the original work it began from,
rustrdp by Hajime Nakagami, is GPL-3.0, which keeps applying to its parts.
See the README's History and licence.
