<p align="center">
  <img src="docs/images/header.png" width="384" height="256" alt="The remo robot beside a browser window showing a remote desktop">
</p>

<h1 align="center">remo</h1>

<p align="center">
  <strong>Remote Desktop directly in the browser.</strong>
</p>

<p align="center">
  <a href="#screenshots">Screenshots</a> ·
  <a href="#features">Features</a> ·
  <a href="#compatibility">Compatibility</a> ·
  <a href="#install">Install</a> ·
  <a href="#configuration">Configuration</a> ·
  <a href="#deployment">Deployment</a> ·
  <a href="#security-model">Security model</a> ·
  <a href="#documentation">Documentation</a> ·
  <a href="#development">Development</a>
</p>

---

<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screenshots/gnome-desktop-dark.webp">
    <img src="docs/images/screenshots/gnome-desktop-light.webp" alt="A GNOME desktop in a browser tab, with Files, a terminal and remo's session bar over the top">
  </picture>
</p>

## What is remo

With remo, you can connect to any supported [RDP](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/5073f4ed-1e93-45e1-b039-6e30c385867c)
server directly from your browser.

Normally you would need a remote desktop client, such as [Windows' Remote
Desktop Connection](https://support.microsoft.com/en-us/windows/experience/connectivity-networking/how-to-use-remote-desktop) or [Remmina](https://remmina.org/), and use it to connect straight to the other
computer. With remo you will only need a modern browser.

<p align="center">
  <img src="docs/images/connection.svg" alt="remo-client runs in
    your browser, with nothing to install, and holds one TLS connection to the
    remote computer's built-in Remote Desktop on Windows or Linux, carrying your
    screen, keys, sound and clipboard. It goes as a WebSocket over HTTPS on port
    443 through your optional reverse proxy to remo-proxy on port 8443, which
    checks the origin, the target and RDP's first bytes and carries the same TLS
    on over TCP to port 3389. Only remo-client and the remote computer hold
    the TLS keys.">
</p>

### What it is

- A remote desktop app that runs in your browser tab, **remo-client**,
  written in Rust and compiled into WebAssembly. Nothing to download or
  install. The [client guide](docs/client.md) shows how to use it.
- A small program, **remo-proxy**, that runs next to the computer you
  connect to. It hands your browser remo-client, then carries its connection
  to the remote computer (where the RDP server is running), since a web page
  cannot open that connection itself. Read
  [how the proxy works](docs/proxy.md#how-the-proxy-works) for the details.
- Encrypted from your browser all the way to the remote computer. The proxy,
  and anything in front of it, carries your session without being able to
  read it.
- Works with Windows Remote Desktop, GNOME Remote Desktop and xrdp.

### What it is not

- Not an app to install. There is no desktop or phone client, only the
  page.
- Not a sign-in gateway. The proxy signs nobody in, so on the internet it
  goes behind a reverse proxy that does.
- Not a VPN or a general tunnel. It only reaches the RDP servers you allow,
  and only carries RDP.
- Not an RDP server. The computer you connect to needs its own, such as
  GNOME Remote Desktop's Remote Login, xrdp or Windows' Remote Desktop.

## Screenshots

<table>
  <tr>
    <td width="25%">
      <a href="docs/images/screenshots/monitor-light.webp">
        <picture>
          <source media="(prefers-color-scheme: dark)" srcset="docs/images/screenshots/monitor-dark.webp">
          <img src="docs/images/screenshots/monitor-light.webp" width="100%" alt="Monitor's live charts of what the session received and sent">
        </picture>
      </a>
    </td>
    <td width="25%">
      <a href="docs/images/screenshots/windows-start-light.webp">
        <picture>
          <source media="(prefers-color-scheme: dark)" srcset="docs/images/screenshots/windows-start-dark.webp">
          <img src="docs/images/screenshots/windows-start-light.webp" width="100%" alt="Windows 11's Start menu open in remo">
        </picture>
      </a>
    </td>
    <td width="25%">
      <a href="docs/images/screenshots/settings-light.webp">
        <picture>
          <source media="(prefers-color-scheme: dark)" srcset="docs/images/screenshots/settings-dark.webp">
          <img src="docs/images/screenshots/settings-light.webp" width="100%" alt="remo's settings window at Display, with Desktop size and its choices">
        </picture>
      </a>
    </td>
    <td width="25%">
      <a href="docs/images/screenshots/card-light.webp">
        <picture>
          <source media="(prefers-color-scheme: dark)" srcset="docs/images/screenshots/card-dark.webp">
          <img src="docs/images/screenshots/card-light.webp" width="100%" alt="remo's card: Connect to, Password, Connect, and five saved connections">
        </picture>
      </a>
    </td>
  </tr>
  <tr>
    <td align="center">Monitor</td>
    <td align="center">Windows 11</td>
    <td align="center">Settings</td>
    <td align="center">The card</td>
  </tr>
</table>

> [!TIP]
> [All the screenshots](docs/screenshots.md) show the sound, Logs, GNOME's
> overview and remo on a phone too, in both themes.

## Features

### Secure

<img src="docs/images/avatars/end-to-end-encryption.png" width="50" align="right" hspace="2" alt="">

- Encrypted from your browser to the remote computer, with a post-quantum
  key exchange offered first.

- Signs in with Network Level Authentication, tied to the server's checked
  key.

- Never stores your password.

### Screen and Video

<img src="docs/images/avatars/multiple-monitors.png" width="50" align="right" hspace="2" alt="">

- Two monitors, in one window or, in Chrome, across two screens.

- Follows your window's size, at full resolution on a high-DPI screen.

- Smooth H.264 video through your browser's own decoder, and every other
  picture format the servers send.

### Clipboard and Files

<img src="docs/images/avatars/clipboard-file-transfer.png" width="50" align="right" hspace="2" alt="">

- Text, images and files both ways, for each connection, and off by default.

- Control characters removed from incoming text, so a paste cannot hide a
  command.

- Clipboard contents are never logged or stored.

### Keyboard, Mouse and Sound

<img src="docs/images/avatars/video-audio.png" width="50" align="right" hspace="2" alt="">

- Keys go as the keys you press, with Mac shortcuts.

- No repeated letters on a slow or dropped connection.

- Sound, and your camera, microphone and USB devices in the session.

> [!TIP]
> The [full list of features](docs/features.md) describes each of them.

## Compatibility

| Server | Status |
|---|---|
| [GNOME Remote Desktop](https://gitlab.gnome.org/GNOME/gnome-remote-desktop) | Tested daily ([GNOME Remote Desktop 51](https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/tags/51.0), [Fedora](https://fedoraproject.org/) 45, H.264 through [NVENC](https://developer.nvidia.com/video-codec-sdk)); in the lab, GNOME Remote Desktop 51 on Fedora 45 and GNOME Remote Desktop 46 on [Ubuntu](https://ubuntu.com/) 24.04 without a hardware encoder |
| [xrdp](https://github.com/neutrinolabs/xrdp) | Tested in the lab: xrdp 0.10.1 with xorgxrdp 0.10.2, [Debian](https://www.debian.org/) 13 |
| [Windows](https://learn.microsoft.com/en-us/windows-server/remote/remote-desktop-services/welcome-to-rds) | Tested in the lab: Windows 10 22H2, Windows 11 26H2, Windows Server 2016 with its updates, Windows Server 2019 and 2025 |
| Windows without the May 2018 updates; Windows Server 2012 R2 and Windows 8.1 | [refused](docs/compatibility.md#windows) |

Every codec these servers send is decoded, and in the lab each server is
held to remo's [test suite](docs/design/2026-11-17-the-test-suite.md). xrdp shows its
own sign-in window, where you type the password; a Windows server sends 30
pictures a second unless told otherwise.

The browser client is built and tested in **Chrome**, on desktops and on
Android, and needs a secure origin (`https://` or `http://localhost`). Firefox and Safari
are best effort. Drive, printer and smart card redirection, RemoteApp, RD
Gateway and Kerberos sign-in are not supported.

The [compatibility documentation](docs/compatibility.md) has the details for
each server and browser, with workarounds for known issues.

## Install

The quickest way to run remo is its container image, on the computer you want
to reach, with GNOME Remote Desktop's Remote Login turned on:

1. Find the server's pin, a fingerprint of its key:

   ```bash
   $ > sudo openssl x509 -pubkey -noout -in "$(sudo grdctl --system status 2>/dev/null |
                                                    sed -n 's/^[[:space:]]*TLS certificate: //p')" |
            openssl pkey -pubin -outform der |
            openssl dgst -sha256 -binary     |
            base64 | sed 's|^|sha256//|'

   # Prints sha256// and 44 characters of base64, for example
   sha256//AbC...=
   ```

2. Start remo, with your pin in place of the example:

   ```bash
   $ > podman run -d --name remo --network host -v remo:/var/lib/remo:Z \
         -e REMO_TARGET=127.0.0.1                                       \
         -e REMO_SERVER_PIN='sha256//AbC...='                           \
         ghcr.io/patchon/remo
   ```

3. Open `https://<this computer's name or address>:8443`, accept the
   certificate once, and connect to `<user>@127.0.0.1`.

The [installation guide](docs/install.md) covers the rest: another RDP server,
checking the server against a certificate authority, opening the port, and
running remo as a standalone service instead. The
[container guide](docs/container.md) also shows how to start it at boot.

## Configuration

The proxy is configured with its flags, and remo-client with two parameters
in its address. The [configuration guide](docs/configuration.md) describes
them, what remo-client keeps in the browser, and the proxy's log. Every flag
is described in depth in the [proxy reference](docs/proxy.md).

## Deployment

The proxy signs nobody in, so on the internet remo goes behind a gateway: a
reverse proxy that signs every user in, on every path it serves, `/ws` included,
before anything reaches remo. The gateway then also handles HTTPS
with a real certificate, and remo listens on loopback behind it, its own
default.

- The [step-by-step guide to deploying with Cloudflare and nginx](docs/example-deployment-nginx-cloudflare.md)
  sets up sign-in with Google through Cloudflare Access and a tunnel from
  anywhere, and nginx with basic authentication on your own network.
- The [proxy reference](docs/proxy.md#behind-an-auth-gateway) says
  what any gateway has to do, and which of the proxy's flags go with it
  (`--allowed-origin`, `--trusted-proxy`).

## Security model

- The encryption runs from remo-client in your browser all the way to the
  remote computer, so nothing in between can read your session: not the
  proxy, a reverse proxy, Cloudflare or a firewall that inspects TLS.
- Before trusting the remote computer, remo-client checks its certificate,
  against a certificate authority or a pinned key, and only sends your
  password through a sign-in tied to that certificate.
- The proxy signs nobody in. On the internet, it belongs behind a gateway
  that does.

> [!IMPORTANT]
>
> - The proxy hands you remo-client, so whoever runs the proxy, or can change
>   what your browser downloads on its way to you, could hand you a different
>   one. This protects you from anyone reading along, **not from** someone
>   who can change what your browser is given.
>
> - Your user name is not hidden. RDP sends it before the encryption starts,
>   so the proxy, and anything in front of it that opens up web traffic, can
>   see it, along with which computer you connect to.

The [security model](docs/security-model.md) explains what happens when you
connect, what is protected and what is not, and what the proxy does. To
report a security problem, see the [security policy](security.md).

## Documentation

For people using remo:

- [client guide](docs/client.md): connecting, the session bar, every
  setting, and remo on a phone
- [features](docs/features.md): everything remo can do
- [screenshots](docs/screenshots.md): remo on GNOME, on Windows 11 and on a
  phone

For people running remo:

- [installation guide](docs/install.md): installing remo in a container or as
  a standalone service
- [container guide](docs/container.md): the container image step by step,
  starting it at boot, and building it yourself
- [configuration guide](docs/configuration.md): the proxy's flags,
  remo-client's address parameters, and logging
- [deploying with Cloudflare and nginx](docs/example-deployment-nginx-cloudflare.md):
  a step-by-step guide to remo behind a gateway
- [proxy reference](docs/proxy.md): every check and flag of the proxy
- [compatibility](docs/compatibility.md): the servers and browsers remo works
  with, and workarounds for known issues
- [security model](docs/security-model.md): what is protected, and what is not
- [protocols and formats](docs/protocols-and-formats.md): every specification, codec,
  sound and clipboard format, and TLS parameter

For people working on remo:

- [development guide](docs/development.md): building, tests, benchmarks and
  fuzzing
- [architecture](docs/architecture.md): how the code is put together, and why
- [testing guides](docs/testing/readme.md): the test server, and the checks
  that need a real server or browser
- the dated records of each design and each audit, in `docs/design/` and
  `docs/audit/`

## Development
<img src="docs/images/avatars/debugging-hacking.png" width="50" align="right" hspace="2" alt="">

You are more than welcome to contribute to remo.

To start developing on remo I recommend using [claude](https://claude.ai),
but if you want to do development by yourself, the commands below should get
you started:

```bash
# The gate: lint, every test, the wasm32 builds and the fuzz crate's checks
$ > make check

# Build and serve on http://localhost:8081, allowing the server on this computer
$ > make serve RDP_ALLOW=127.0.0.1:3389 PROXY_FLAGS=--server-pin=sha256//AbC...=
```

The [development guide](docs/development.md) has the prerequisites and
everything else, and the [architecture page](docs/architecture.md) describes
the crates and how they fit together.

## History and licence

The project began as a fork of [nakagami/rustrdp](https://github.com/nakagami/rustrdp)
and was previously called rustrdp.

The project's own work is licensed under the GNU Affero General Public License,
version 3 or later (AGPL-3.0-or-later), in [license](LICENSE). The original
work it began from was published under the GNU General Public License,
version 3, in [license-gpl-3.0](LICENSE-GPL-3.0). Section 13 of the GPL lets
the two be combined and conveyed together: the GPL keeps applying to the
parts that are the original work's, and the AGPL's section 13, on use over a
network, applies to the combination as a whole. The original work is
Copyright (C) Hajime Nakagami; everything since is Copyright (C) Patrik
Martinsson.
