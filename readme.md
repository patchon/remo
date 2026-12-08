<p align="center">
  <img src="docs/images/header.png" width="384" height="256" alt="The remo robot beside a browser window showing a remote desktop">
</p>

<h1 align="center">remo</h1>

<p align="center">
  <strong>Remote Desktop directly in the browser.</strong>
</p>

<p align="center">
  <a href="#features">Features</a> ·
  <a href="#compatibility">Compatibility</a> ·
  <a href="#install">Install</a> ·
  <a href="#configuration">Configuration</a> ·
  <a href="#deployment">Deployment</a> ·
  <a href="#security-model">Security model</a> ·
  <a href="#development">Development</a>
</p>

---

## What is remo

remo lets you use other computers' desktops from a web browser, as long as
those computers offer remote access over [RDP, the Remote Desktop Protocol](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/5073f4ed-1e93-45e1-b039-6e30c385867c).

Normally you would need a remote desktop client, such as [Windows' Remote
Desktop Connection](https://support.microsoft.com/en-us/windows/experience/connectivity-networking/how-to-use-remote-desktop) or [Remmina](https://remmina.org/), and use it to connect straight to the other
computer. With remo you will only need a modern browser.

remo is two things:

- **remo-client** (`remo-wasm`). The remote desktop app itself, as a web page.
  Your browser downloads it when you open remo's address and runs it in the tab.
  It is written in Rust and compiled into WebAssembly.

- **remo-proxy** (`remo-proxy`). A small program, written in Rust, that runs
  on a server, normally the computer you connect to or one beside it. It
  hands your browser remo-client, then carries remo-client's connection
  to the remote computer, since a web page is not allowed to make that
  connection itself.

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

### What happens when you connect

1. You open the proxy's address in your browser. The proxy sends back
   remo-client, which starts running in your tab.
2. You enter the remote computer details, such as `user@host`, and your
   password, and press Connect.
3. A web page may only talk to web servers, not straight to a remote
   desktop. So remo-client opens a lasting two-way connection, a
   WebSocket, to the proxy it came from, and asks it to reach that computer.
4. The proxy checks that the computer is on its list of ones it may reach,
   and connects to it. Since it is the proxy that connects, the address you
   typed counts from the proxy's side: if the proxy runs on the same
   computer as the remote desktop you want, you would type `127.0.0.1`.
5. Through that connection, remo-client and the remote computer set up
   their encryption and sign you in. The proxy passes everything along but
   has no key to it, so it cannot see your password, your screen or your
   typing.
6. From then on, you will interact with the remote computer through the
   websocket.

### Why the proxy cannot read your session

The encryption runs from remo-client in your tab all the way to the remote
computer. Everything in between, the proxy and anything in front of it, such
as [Cloudflare](https://cloudflare.com), a web server like [nginx](https://nginx.org/),
or a firewall that opens up web traffic to inspect it, such as a web application
firewall (WAF), passes your session along as scrambled data it has no key for.
Before remo-client trusts the remote computer, it checks the computer's
certificate, its proof of who it is, so it cannot be fooled into talking to
an impostor. How it checks is set on the proxy: against a certificate
authority, against a pinned key, or, for a test box, not at all (see
[Choose how the browser checks the RDP server](#choose-how-the-browser-checks-the-rdp-server)).
As a second safeguard, remo-client sends your password only
through a sign-in that is tied to that certificate. If someone in the middle
posed as the remote computer, your sign-in would name their certificate
instead of the real one, and the real computer would refuse it.

> [!IMPORTANT]
>
> - **remo-client comes from the proxy.** *Whoever runs the proxy, or can
>  change what your browser downloads on its way to you, could hand you a different remo-client.
>  This protects you from anyone reading along, **not from** someone who can
>  change what your browser is given.*
>
> - **Your user name is not hidden.** *RDP sends it before the encryption
>  starts, so the proxy, and anything in front of it that opens up web
>  traffic, can see it, along with which computer you connect to.*

> [!TIP]
> [Security model](#security-model) has the technical details, and everything
> this does and does not cover.

## Features

### Secure

<img src="docs/images/avatars/end-to-end-encryption.png" width="50" align="right" hspace="2" alt="">

- **Private from end to end.** *The encryption runs from your browser to the
  remote computer: *[TLS 1.3](https://www.rfc-editor.org/info/rfc9846/)* or
  *[TLS 1.2](https://www.rfc-editor.org/info/rfc5246/)*, with the
  post-quantum key exchange *[X25519MLKEM768](https://www.rfc-editor.org/info/rfc10024/)*
  offered first. Nothing in between can read it.*

- **Proper sign-in.** *Network Level Authentication: [CredSSP](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-cssp/e36b36f6-edf4-4df1-9905-9e53b7d7c7b7), carrying
  [NTLMv2](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-nlmp/c50a85f0-5940-42d8-9e82-ed206902e919), Microsoft's older login protocol, which is what
  gnome-remote-desktop and Windows outside a domain use for a password
  sign-in. remo runs it only inside the encrypted connection to the checked
  server, tied to that server's key, so it cannot be read or relayed along
  the way. Your password is sent only after the server has proven it
  already knows it (Kerberos sign-in, which also can be offered by the remote
  computer, is not yet supported)*.

- **No passwords stored.** *remo-client never saves your password. Your browser's password
  manager can however still offer to save it and fill it in automatically.*

### Screen and Video

<img src="docs/images/avatars/multiple-monitors.png" width="50" align="right" hspace="2" alt="">

- **Support multiple monitors**. *You can use multiple monitors in one window,
  or in Chrome across two screens with a window on each (use all screens).*

- **Fits your window.** *The remote desktop follows your window as you resize
  it, or stays at a size you choose. On high-DPI screens it can use the full
  resolution, with the remote's scale set to match. On a phone or tablet that
  follows a pinch too: zoom in, and a remote desktop that takes the scale
  (Windows, GNOME on Fedora) draws itself again for the pixels you now see.*

- **Smooth video.** *The screen arrives as [H.264](https://www.rfc-editor.org/info/rfc6184/)
  video and is decoded by your browser's own video decoder (WebCodecs), in a
  background worker in a one-window session. Software decoding by default,
  hardware as a setting, and back to software on its own if hardware decoding fails*.

- **Works with servers that don’t send video**. *Some servers send each
  changed part of the screen as a picture instead. remo decodes those itself:
  ClearCodec, Planar and RemoteFX Progressive in the graphics pipeline, which
  is what Windows as installed, xrdp and a gnome-remote-desktop without a
  hardware encoder send, and on the older path interleaved RLE at 15, 16 and
  24 bits per pixel, planar at 32, and
  [NSCodec](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpnsc/543fd1f1-8074-4122-8944-1017261810ca).*

### Clipboard and Files

<img src="docs/images/avatars/clipboard-file-transfer.png" width="50" align="right" hspace="2" alt="">

- **Images both ways.** *Supports **.png**, **.jpg**, **.gif** and **.bmp**,
  transparency included.*

- **Files both ways.**
  - **To the remote computer:** *Paste them, or drop them onto its desktop.*
  - **From the remote computer:** *Save what you copy there, or drag it
    straight into a folder. Several files can go as one zip or tar file,
    and large copies (over 256 MiB) are written straight to disk instead of
    the browser's memory.*

- **Copy and paste text both ways.** *Control characters are removed from
  text that comes from the remote desktop by default, so a paste into a
  terminal cannot carry a hidden command. Hidden text-direction marks can be
  removed too. One copy can be up to 2 MiB of text, or 8 or 32 MiB if you
  raise the connection's **Largest text**.*

- **Your choice.** *You decide whether a connection shares the clipboard,
  and which way: **both ways**, to the remote only or **from it only**.
  Sharing can be paused during a session, and in Chrome it syncs without
  a key press (if you want).*

- **Privacy.** *Clipboard contents are never logged or stored. remo-client
  shows only their kind and size, and the names of files.*

> [!NOTE]
> Some of these depend on the browser; [Browsers](#browsers) says which.

### Keyboard, Mouse and Sound

<img src="docs/images/avatars/video-audio.png" width="50" align="right" hspace="2" alt="">

- **Keyboard just works.** *Keys go as the physical keys you press
  (scancodes), so the remote computer's own keyboard layout applies.*

- **Mac shortcuts.** *Command is the remote's **Windows key**, or its
  **Alt** with **Swap Alt and Meta** on, and **Cmd+C**, **Cmd+X** and
  **Cmd+V** copy, cut and paste while the clipboard is shared.*

- **§ and < where they belong.** *On a Mac keyboard with a key left of Z,
  such as a Swedish one, macOS names those two keys the wrong way
  round. remo corrects it, so the remote desktop gets the key you press
  (if you want).*

- **No repeated letters on a slow or dropped connection.** *By default each
  key goes pressed and released at once, so neither a delay nor a
  connection that drops can make the remote repeat it. Keyboard's Typing
  setting chooses another way for each connection, such as keys held as
  you hold them, for games.*

- **Sound just works.** *Turn sound on for a connection and the remote
  computer's sound plays in your tab, with volume controls in the
  session bar. It supports [Opus](https://datatracker.ietf.org/doc/html/rfc6716)
  when your browser can decode it, and as plain
  [PCM](https://en.wikipedia.org/wiki/Pulse-code_modulation) otherwise.*

- **Your camera and microphone in the session.** *Share this computer's
  camera or microphone in Settings, under Devices, each with a switch of
  its own, and the remote computer's applications get them as a camera and
  a microphone of their own, for a call held over there. Each connection
  remembers its two switches, so the next session starts as you left it,
  and they are turned on only while an application over there uses them,
  and for a moment as you turn a switch on.
  A Windows server also takes other USB devices, such as a development
  board, that your browser can open with WebUSB. Nothing is shared until
  you share it, and the session bar shows a mark while anything is
  ([Devices from this computer](docs/protocols.md#devices-from-this-computer)).*

## Compatibility

### Servers

| Server | Status |
|---|---|
| [gnome-remote-desktop](https://gitlab.gnome.org/GNOME/gnome-remote-desktop) | Tested daily ([grd 51](https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/tags/51.0), [Fedora](https://fedoraproject.org/) 45, H.264 through [NVENC](https://developer.nvidia.com/video-codec-sdk)); in the lab, grd 51 on Fedora 45 and grd 46 on [Ubuntu](https://ubuntu.com/) 24.04 without a hardware encoder |
| [xrdp](https://github.com/neutrinolabs/xrdp) | Tested in the lab: xrdp 0.10.1 with xorgxrdp 0.10.2, [Debian](https://www.debian.org/) 13 |
| [Windows](https://learn.microsoft.com/en-us/windows-server/remote/remote-desktop-services/welcome-to-rds) | Tested in the lab: Windows 10 22H2, Windows 11 26H2, Windows Server 2016 with its updates, Windows Server 2019 and 2025 |
| Windows without the May 2018 updates; Windows Server 2012 R2 and Windows 8.1 | Refused (below) |

In the lab each is held to remo's [test suite](docs/design/2026-11-17-the-test-suite.md):
a recorded session's picture against [FreeRDP](https://www.freerdp.com/)'s at
every point it rests, the time the page takes to show each picture, and, live,
where each press and key lands, what plays, and every desktop size with every
pixel of it. remo decodes every codec these servers send: H.264 in the
browser's own video decoder, and ClearCodec, Planar and Progressive itself (see
[Graphics](docs/protocols.md#graphics)). What each server does differently,
and what was found, is [the compatibility round](docs/audit/2026-11-16-server-compatibility.md).

- **xrdp shows its own sign-in window,** with the user filled in: remo sends
  no password to a server that does not ask for it inside
  [CredSSP](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-cssp/),
  so you type it there. Until then xrdp has no clipboard and takes no new
  desktop size.
- **A Windows server without the May 2018 updates is refused** before your
  password is sent: its CredSSP is the one before
  [CVE-2018-0886](https://msrc.microsoft.com/update-guide/vulnerability/CVE-2018-0886),
  and the page says the remote desktop is missing a security update from
  2018. Install Windows updates on it.
- **Windows Server 2012 R2 and Windows 8.1 are refused** at the encryption:
  they offer none of the ciphers remo takes, and the page says the remote
  desktop ended the connection while agreeing on encryption, as one too old
  for it does.
- **A Windows server sends at most 30 pictures a second** to a remote
  session, Windows' own default
  ([Microsoft](https://learn.microsoft.com/en-us/troubleshoot/windows-server/remote/frame-rate-limited-to-30-fps)),
  where gnome-remote-desktop sends up to 60, so a video there is less
  smooth. remo takes 60 from Windows too. To have them, run this in
  PowerShell as an administrator on the server, then restart it:

  ```powershell
  New-ItemProperty -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server\WinStations' -Name DWMFRAMEINTERVAL -PropertyType DWord -Value 15 -Force
  ```

  On Windows Server 2025 a video filling the screen then comes at 63 to 66
  pictures a second, for about 10 % more bytes.
- **Text with characters beyond ASCII pasted into GNOME arrives escaped**
  (`\u00e5` for `å`), from any client: gnome-remote-desktop converts it
  through FreeRDP's clipboard code, which escapes such characters since
  FreeRDP 3.32.2 ([the round's SC-24](docs/audit/2026-11-16-server-compatibility.md)).
  Copying from GNOME to this computer is not affected.
- **On Ubuntu 24.04, gnome-remote-desktop's remote login can take no
  sign-in after a boot,** from any client: it starts a second before the
  sign-in screen and misses it. Restarting `gnome-remote-desktop` once the
  computer is up mends it.
- **Pages and applications on a GNOME desktop show no animations while it
  is reached remotely,** from any client: gnome-remote-desktop has GNOME
  turn animations off for every remote session, and GNOME tells its
  applications so. A browser there then reports that the person prefers
  reduced motion, and a page that honours that, as it should, skips its
  transitions. Your own animations setting is not changed, and at the
  computer's own screen they are back
  ([the round's SC-38](docs/audit/2026-11-16-server-compatibility.md)).
- **On gnome-remote-desktop, a microphone you share can stay silent for a
  whole recording,** whatever the client: its microphone source asks
  [PipeWire](https://pipewire.org/) to suspend it when idle, and when the
  application that records pauses and resumes within milliseconds of
  starting, as Firefox does, the source is left running with nothing in it.
  Disconnecting and connecting again gives the next recording a new source.
  To be rid of it, save this on the computer that runs gnome-remote-desktop
  as a file in `/etc/pipewire/client.conf.d/`, `50-grd-microphone.conf` for
  example; the next connection has it, with nothing restarted:

  ```
  stream.rules = [
    {
      matches = [ { node.name = "grd_remote_audio_source" } ]
      actions = { update-props = { node.suspend-on-idle = false } }
    }
  ]
  ```

  It turns that one setting off for that one source, and nothing else
  ([the round's SC-39](docs/audit/2026-11-16-server-compatibility.md)).

### gnome-remote-desktop without a hardware H.264 encoder

grd sends the picture as H.264 only when the computer it runs on can encode
H.264 in hardware:

- an NVIDIA graphics card (NVENC), or
- from grd 50, an Intel or AMD graphics card whose VA-API driver encodes
  H.264. Fedora's own Mesa does not for AMD; RPM Fusion's
  `mesa-va-drivers-freeworld` does.

Without one, in a virtual machine for example, grd sends the picture as
RemoteFX Progressive, which remo decodes itself: the picture is the same, the
remote computer sends more bytes, and the browser decodes it on its main
thread instead of its video decoder. On the computer that runs grd, this says
which encoder grd found:

```bash
$ > sudo journalctl -b | grep -E 'HWAccel|Did not initialize VAAPI'

# An NVIDIA card, for example
gnome-remote-desktop-daemon[1931521]: [HWAccel.CUDA] Initialization of CUDA was successful
```

`[HWAccel.CUDA]` or `[HWAccel.VAAPI] Successfully initialized` means H.264;
`Did not initialize VAAPI`, or no line at all, means Progressive.

### Browsers

remo-client is built and tested in **Chrome**, on desktops and on Android.
Chromium's other browsers, such as Edge, run the same engine and are expected
to behave the same. Firefox and Safari are best effort: remo is written to the
specifications it names, so they should work, but nothing is tested in them.
On an iPhone or iPad every browser, Chrome included, is Safari underneath.

It needs a secure origin, which means `https://` or `http://localhost`,
WebCodecs for the video, and WebAssembly's vector instructions (SIMD), which
Chrome has had since 91.

These rest on Chrome's own APIs, so they are there in Chrome and Edge alone:

- Full screen keeps the shortcuts, Alt+Tab and the Windows key too, except on
  Android.
- Use all screens.
- The clipboard without a key press.
- Dragging files from the remote clipboard into a folder.
- The offer to save the password.

Every specification remo is built to, every graphics codec, sound and
clipboard format, and the TLS it negotiates are listed in
[docs/protocols.md](docs/protocols.md).

### Not supported

Drive, printer and smart card redirection, USB devices of the classes a
browser cannot open (webcams, microphones, keyboards, mice and disks, which
go as a camera and a microphone, or not at all), RemoteApp, RD Gateway and
Kerberos sign-in. Files cross through the clipboard instead of a redirected
drive.

A Windows server that asks the client for a Remote Desktop licence, as a
Remote Desktop Session Host with licensing set up does, is refused: remo
does not implement the client side of RDP licensing. A Windows desktop's own
Remote Desktop, and gnome-remote-desktop, do not ask.

## Install

### Before you start: the RDP server

You are expected to have an RDP server up and running serving you a desktop.

If you use [GNOME](https://www.gnome.org), you can enable RDP by going to
* **Settings** → **System** → **Remote Desktop** → **Remote Login**,
* Turn it on and set a user name and password of its own.

The credentials you set in the step above are the ones remo will ask you for.
You then sign in to your real account at the login screen (when the RDP
session is up and established). The server listens on port 3389 by default.

You can run remo in a container or as a standalone program. A container based
setup is recommended for most people, since it doesn't require anything
but a container runtime.

If you put remo on the internet, put a gateway in front of it, a reverse
proxy that signs users in before anything reaches remo, since remo itself
doesn't sign anybody in; see [Deployment](#deployment) for an example setup.

No matter how you run it, you will need to do the [next step](#choose-how-the-browser-checks-the-rdp-server),
and, if other machines will open remo, [open its port](#open-the-port).

### Choose how the browser checks the RDP server

remo deals with two certificates.
1. One is remo-proxy's own HTTPS certificate, which your browser checks when it opens remo's address; the container and
the standalone setup below make one for you.

2. The other is the RDP server's: remo-client checks it itself, inside the encrypted connection, so nothing
between your browser and the server can pose as the server.

This step is about the second.
The proxy tells remo-client how to check, from its flags. Choose one:

| The RDP server's certificate | What to give remo | The catch |
|---|---|---|
| Self-signed, as gnome-remote-desktop's is | its pin: `--server-pin sha256//AbC...=`, or `REMO_SERVER_PIN` in the container | The pin changes when the server makes a new key; take it again then. |
| Issued by a public certificate authority (CA) | nothing: the system's trust store is the default | Connect by a name the certificate carries. A name that resolves to a private address needs `--allow-cidr` rather than `--allow`. |
| Issued by your own CA | `--server-ca /etc/remo/ca.pem` | The same as a public CA. |
| Not checked at all, for a test on a network you trust | `--insecure-server-tls` | A man in the middle still cannot complete your sign-in, but it gets your user name and a response to your password it can try to crack offline. Every session says so, in the proxy's log and in remo-client's Logs. |

The container's variables take a pin only. For a CA or no check, give
`remo-proxy`'s own flags as the container's arguments (see
[docs/container.md](docs/container.md)), which replace its variables, the
HTTPS certificate included, or run remo standalone.

The system's trust store is `SSL_CERT_FILE` or `SSL_CERT_DIR` when either is
set, else the system's PEM bundle, read again for every session.

#### Get the server's pin

A pin is the SHA-256 of the server's public key ([RFC 7469](https://datatracker.ietf.org/doc/html/rfc7469)).
remo-client then accepts the server only with that key, whatever the
certificate's name and dates say, and with a pin given no other key is
accepted. On the computer that runs gnome-remote-desktop:

```bash
$ > sudo openssl x509 -pubkey -noout -in "$(sudo grdctl --system status 2>/dev/null |
                                                 sed -n 's/^[[:space:]]*TLS certificate: //p')" |
         openssl pkey -pubin -outform der |
         openssl dgst -sha256 -binary     |
         base64 | sed 's|^|sha256//|'

# Prints sha256// and 44 characters of base64, for example
sha256//AbC...=
```

> [!NOTE]
> For Desktop Sharing instead of Remote Login, leave out both `sudo`s and
> `--system`. For any other server, give the certificate's file to the first
> `openssl` in place of the `grdctl` part: `openssl x509 -pubkey -noout -in cert.pem | ...`.

> [!TIP]
> You can also connect once and read the pin in remo-client's Logs: the refusal names it.

### Open the port

Both setups below listen on port 8443 on every interface, for browsers on
other machines. If you only open remo on the machine it runs on, or behind a
gateway on the same machine, skip this: nothing from outside needs in, and
remo reaches the RDP server on `127.0.0.1` without the firewall. Otherwise,
let port 8443 in; on Fedora Server, or another system with firewalld:

```bash
$ > sudo firewall-cmd --permanent --add-port=8443/tcp && sudo firewall-cmd --reload
```

> [!TIP]
> Fedora Workstation's firewall already lets it in.

### Container

You need podman (or another container runtime) on an x86_64 machine, which is
what the image is built for, and the RDP server above.
With your pin in place, start it like so:

```bash
$ > podman run -d --name remo --network host -v remo:/var/lib/remo:Z \
      -e REMO_TARGET=127.0.0.1                                       \
      -e REMO_SERVER_PIN='sha256//AbC...='                           \
      ghcr.io/patchon/remo
```

Then open `https://<this machine's name or address>:8443`. remo makes itself
a self-signed HTTPS certificate at its first start, naming the
machine's name and addresses, and keeps it in the `remo` volume; the browser
asks once whether to trust it. Connect to `<rdp-user>@127.0.0.1`, with the
user name and password from [the RDP server](#before-you-start-the-rdp-server):
`127.0.0.1` is the server as remo reaches it, and the only one it lets
through.

[docs/container.md](docs/container.md) has the rest: every variable, starting
remo at boot with a systemd unit the image writes itself, keeping the image
up to date, your own certificate, and giving `remo-proxy`'s flags directly.

### Standalone

#### Prerequisites

| Tool | Needed for |
|---|---|
| Rust 1.99 or newer: `cargo`, `rustc` | Everything. Fedora 44 packages 1.99 and Fedora 45 1.100; elsewhere rustup works. |
| The `wasm32-unknown-unknown` standard library | remo-client. `rust-std-static-wasm32-unknown-unknown` on Fedora, or `rustup target add wasm32-unknown-unknown`. |
| [wasm-pack](https://crates.io/crates/wasm-pack) 0.15 | remo-client. The Makefile finds it in `~/.cargo/bin` on its own. |
| A clang that targets wasm32 | ring's C code in remo-client. Fedora's `clang` can; on macOS, `brew install llvm`, which the Makefile finds. |
| `gcc`, `lld` | The proxy's own C code, and linking on x86_64 Linux |
| `git`, `make` | Fetching and building |
| `openssl` | The pin and the HTTPS certificate below |

The machine that runs remo needs none of them but `openssl`, for the HTTPS
certificate in step 3: the binary carries remo-client inside it, and
runs on any Linux of the same architecture with the glibc it was built
against or newer.

**1. Install the tools**

```bash
# On Fedora 44 or 45
$ > sudo dnf install git make gcc gcc-c++ clang lld openssl cargo \
                     rustc rust-std-static-wasm32-unknown-unknown

$ > cargo install --locked wasm-pack --version 0.15.0
```

**2. Build and install**

```bash
# Fetch the source
$ > git clone https://github.com/patchon/remo.git && cd remo

# Check the compiler and linker the build needs
$ > make preflight

# Build remo-client and the proxy
$ > make all

# Install the proxy
$ > sudo install -m 0755 target/release/remo-proxy /usr/local/bin/remo-proxy
```

> [!NOTE]
> `make install` puts it in `~/.cargo/bin` instead (`$CARGO_HOME/bin` when
> that is set), or in `<dir>/bin` with `INSTALL_ROOT=<dir>`.
>
> Build through the Makefile rather than with a bare
> `cargo build -p remo-proxy`, which fails on a clean tree: the Makefile is what
> puts remo-client's files where the build embeds them.

**3. An HTTPS certificate**

remo-client needs a secure origin, so remo-proxy serves HTTPS. A self-signed
certificate naming this machine:

```bash
# A directory for it
$ > sudo mkdir -p /etc/remo

# The names it carries: this machine's name, localhost and its addresses
$ > sans="DNS:$(hostname),DNS:localhost,IP:127.0.0.1$(for ip in $(hostname -I);do
                                                        printf ',IP:%s' "$ip";
                                                      done)"

# The certificate and its key
$ > sudo openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 825  \
    -keyout /etc/remo/tls.key -out /etc/remo/tls.crt -subj /CN=remo                      \
    -addext "subjectAltName=$sans"
```

> [!TIP]
> If you have your own certificate, put it and its key in `/etc/remo/` as
> `tls.crt` and `tls.key`, or point `--tls-cert` and `--tls-key` at them.

**4. Run it as a service**

The unit hands the certificate to the proxy through systemd's credentials, so the
proxy runs as an unprivileged user of its own that cannot read `/etc/remo` itself.
Create the unit file, with your pin in place of the example:

```ini
# /etc/systemd/system/remo-proxy.service
[Unit]
Description=remo-proxy, RDP in the browser
Wants=network-online.target
After=network-online.target gnome-remote-desktop.service

[Service]
ExecStart=/usr/local/bin/remo-proxy \
    --listen 0.0.0.0:8443 \
    --tls-cert %d/tls.crt \
    --tls-key %d/tls.key \
    --allow 127.0.0.1:3389 \
    --server-pin sha256//AbC...=
LoadCredential=tls.crt:/etc/remo/tls.crt
LoadCredential=tls.key:/etc/remo/tls.key
Environment=RUST_LOG=info
Restart=on-failure
RestartSec=5s

# The proxy needs no state and no privileges.
DynamicUser=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
PrivateDevices=yes
NoNewPrivileges=yes
CapabilityBoundingSet=
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
RestrictNamespaces=yes
LockPersonality=yes
MemoryDenyWriteExecute=yes
SystemCallArchitectures=native
SystemCallFilter=@system-service

[Install]
WantedBy=multi-user.target
```

Then start it:

```bash
# Reload systemd to pick up the unit file
$ > sudo systemctl daemon-reload

# Start remo now and at every boot
$ > sudo systemctl enable --now remo-proxy

# Follow its log
$ > journalctl -u remo-proxy -f
```

Open `https://<this machine's name or address>:8443`, accept the certificate
warning once, and connect to `<rdp-user>@127.0.0.1`.

> [!TIP]
> To try it in a terminal before installing the unit, run the same `remo-proxy`
> line with a certificate you can read, made with the command in step 3
> into your own directory.

For an RDP server on another machine, give its address and port to `--allow`
and its pin to `--server-pin`. [Configuration](#configuration) lists the other
flags.

## Configuration

### The proxy's flags

`remo-proxy -h` lists them, and `remo-proxy --help` gives the reasons behind
each; so does the [proxy README](remo-proxy/readme.md). The proxy's own
default address is `127.0.0.1:8081`, for a gateway on the same machine; the
container and the standalone unit in [Install](#install) listen on
`0.0.0.0:8443` with HTTPS of their own.

| Flag | Default | Description |
|---|---|---|
| **Help** | | |
| `-h` | | Print every flag with one line each |
| `--help` | | Print every flag with the reasons behind it |
| `--version` | | Print the version and the commit it was built from, such as `remo-proxy 0.1.0 (1a2b3c4d 2026-11-09)` |
| `-V` | | The same as `--version` |
| **Listening** | | |
| `--listen <ADDR>` | `127.0.0.1:8081` | The address and port to listen on. Bind another address only on purpose: the proxy signs in nobody. |
| `--static <DIR>` | none: remo-client built into the binary | Serve remo-client's files from this directory instead, for development. A file the directory lacks is a 404. |
| `--tls-cert <PATH>` | none: plain HTTP | A PEM certificate chain to serve HTTPS with, for when nothing in front of the proxy handles TLS. Needs `--tls-key`. |
| `--tls-key <PATH>` | none | The private key for `--tls-cert`, PEM: PKCS#8, PKCS#1 or SEC1, unencrypted |
| **Access control** | | |
| `--allow <HOST[:PORT]>` | none: every server is refused | An RDP server the browser may reach, `name[:port]` or `ip[:port]` (IPv6 in brackets). Repeatable. A name is checked after it is resolved and reaches public addresses only. |
| `--allow-cidr <CIDR[:PORT]>` | none | A network the browser may reach, `net/len[:port]`. Repeatable. The way to let a name reach loopback, private or link-local addresses. |
| `--allowed-origin <URL>` | remo-client from the proxy's own `Host`, and with `--tls-cert` only an `https` one | An origin, `scheme://host[:port]`, allowed to open `/ws`, for remo-client served from another origin than the one the browser reaches the proxy by. Repeatable. A request without an Origin is always refused. |
| `--trusted-proxy <IP\|CIDR>` | none: the header is ignored | A proxy in front of this one whose `X-Forwarded-For` names the client, for the log and for `--max-sessions-per-client`. Repeatable. Name the gateway, not its network. |
| `--show-dial-steps` | off: the browser hears only where the proxy connected, or that it could not | Send the browser every step of reaching the server, failures included, shown in remo-client's Logs. It tells whoever can open a session what the allowlist's names resolve to. |
| `--log-browser-debug` | off: remo-client shows no button that sends them | Write remo-client's debug lines (its layout lines and Statistics), when a user sends them, to the log at `info`, up to 200 a session |
| **The RDP server's certificate** ([choose one](#choose-how-the-browser-checks-the-rdp-server)) | | |
| `--server-pin <PIN>` | none | Trust exactly this key: `sha256//<base64>`, or a PEM file of the server's certificate. Repeatable. Not with `--server-ca` or `--insecure-server-tls`. |
| `--server-ca <PATH>` | none: the system's trust store only | A PEM file, or directory, of CAs the server's certificate may chain to, on top of the system's. Repeatable. |
| `--insecure-server-tls` | off | Check no certificate, only that the server signs the handshake with its key. Not with `--server-ca`. |
| **Limits and timeouts** | | |
| `--max-sessions <N>` | `64` | Sessions at once; past it the next is refused with 503 |
| `--max-sessions-per-client <N>` | `0`, no limit | Sessions one client address may hold at once (an IPv6 address counted by its /64); past it the next is refused with 503 |
| `--max-connections <N>` | 8 × `--max-sessions`, so `512` | TCP connections held open at once; past it new ones wait in the kernel's backlog |
| `--idle-timeout <SECONDS>` | `600` | End a session after this long with no data either way, 1 to 604800 (7 days). It cannot be turned off. |
| `--connect-timeout <SECONDS>` | `10` | Time to resolve the server and connect to it, 1 to 300. Keep it well under 30: remo-client gives reaching the server and the whole sign-in 30 seconds together. |
| `--max-session-duration <SECONDS>` | `0`, no limit | End a session after this long however busy, up to 2592000 (30 days) |
| `--keepalive-interval <SECONDS>` | `0`, off | Ping the browser this often, up to 3600, so a firewall on the way keeps a quiet connection open. A ping does not count as activity for `--idle-timeout`. |

Give every allowlist rule a port, 3389 for RDP. The proxy checks only that the
first bytes each way look like RDP, so a rule without a port also reaches any
other service in its range that answers the same way, and the proxy warns
about each such rule at start-up.

### remo-client's address parameters

Two parameters in remo's address change remo-client for one visit, for example
`https://remo.example:8443/?log=debug`:

| Parameter | Description |
|---|---|
| `?log=<level>` | Also write remo-client's log to the browser console, at `error`, `warn`, `info`, `debug` or `trace`; `off`, or anything else, writes nothing there. Without it the log is read in remo-client's Logs. |
| `?decoder=<hint>` | Ask the video decoder for `prefer-hardware`, `no-preference` or `prefer-software` for this visit, over the Decoder setting. Another value is named in Logs and ignored. |

remo-client keeps two entries in `localStorage`: `remo.prefs`, this browser's own
settings, and `remo.connections`, the saved connections with their settings.

> [!IMPORTANT]
> It never stores a password or anything from the clipboard, and it sets no
> cookies.

### Logging

The proxy writes its log to stderr, which systemd's journal and `podman logs`
collect. Each line is

```
<UTC time, RFC 3339 to the millisecond> <LEVEL> <module>: <message>
```

with the level one of `ERROR`, `WARN`, `INFO`, `DEBUG` or `TRACE`. Control
characters in a message, other than newline and tab, are written escaped, so a
line cannot drive the terminal. It names the client and the target, and never
what the session carries.

Every way to choose what is logged:

| Setting | Where | What it does |
|---|---|---|
| `RUST_LOG=<level>` | the proxy's environment | `off`, `error`, `warn`, `info`, `debug` or `trace`. Without it, `info`. |
| `RUST_LOG=<level>,<module>=<level>` | the proxy's environment | A level for each module, the most specific winning, for example `RUST_LOG=warn,remo_proxy=debug` |
| `RUST_LOG=<filter>/<text>` | the proxy's environment | Keep only the lines whose message contains the text as written (not a regular expression), for example `RUST_LOG=info/session` |
| The cap on libraries | always | Libraries outside remo log at `debug` at most, whatever `RUST_LOG` says, so a `trace` setting cannot make the WebSocket library print the frames it carries |
| `--show-dial-steps` | a proxy flag | Sends the browser every step of reaching the server, read in remo-client's Logs |
| `--log-browser-debug` | a proxy flag | Writes remo-client's debug lines, when a user sends them from Logs or Statistics, to the proxy's log at `info` |
| Browser notes | always | At each session's start after the first since remo-client was opened, after a reconnect for example, remo-client sends a line saying how the session before ended (how long it was up, why it ended, its video numbers), written at `info`, at most 4 a session; never a password, clipboard content, the user name or anything the server sent |
| remo-client's Logs | remo-client: Settings → Logs before connecting; in a session, Settings on the session bar → Logs | Every line of remo-client at `debug` and above, of the last attempt and the session, with Copy |
| `?log=<level>` | remo's address | The same lines in the browser console too, at that level, `trace` included |

One whole session at `debug`: remo-client loaded, a sign-in at
gnome-remote-desktop's login screen, the hand-over to the user's desktop (grd
moves the connection twice in one sign-in, and each move is a new
WebSocket), a sign-out, and the proxy stopped. Run as
`RUST_LOG=debug remo-proxy --listen 127.0.0.1:9620 --allow 127.0.0.1:3389 --server-pin sha256//AbC...=`:

```
2026-11-22T09:27:03.248Z INFO  remo_proxy: allowing target 127.0.0.1/32:3389
2026-11-22T09:27:03.248Z INFO  remo_proxy: no --allowed-origin given: /ws accepts only an Origin equal to the Host the request was sent to
2026-11-22T09:27:03.248Z INFO  remo_proxy: at most 512 concurrent connections and 64 sessions, each given 10s to reach its target and ended after 600s without data
2026-11-22T09:27:03.249Z INFO  remo_proxy: listening on http://127.0.0.1:9620
2026-11-22T09:27:04.596Z INFO  remo_proxy: http "GET" "/" -> 200 for 127.0.0.1:49434 in 38.4µs
2026-11-22T09:27:04.609Z INFO  remo_proxy: http "GET" "/robot-at-laptop.webp" -> 200 for 127.0.0.1:49434 in 23.6µs
2026-11-22T09:27:04.609Z INFO  remo_proxy: http "GET" "/robot-peeking.webp" -> 200 for 127.0.0.1:49450 in 4.2µs
2026-11-22T09:27:04.615Z INFO  remo_proxy: http "GET" "/robot-saved.webp" -> 200 for 127.0.0.1:49450 in 16.9µs
2026-11-22T09:27:04.615Z INFO  remo_proxy: http "GET" "/robot-error.webp" -> 200 for 127.0.0.1:49434 in 4.1µs
2026-11-22T09:27:04.626Z INFO  remo_proxy: http "GET" "/robot-flying.webp" -> 200 for 127.0.0.1:49434 in 59.0µs
2026-11-22T09:27:04.627Z INFO  remo_proxy: http "GET" "/robot-reconnecting.webp" -> 200 for 127.0.0.1:49450 in 4.7µs
2026-11-22T09:27:04.674Z INFO  remo_proxy: http "GET" "/pkg/rdp_wasm.js" -> 200 for 127.0.0.1:49450 in 21.8µs
2026-11-22T09:27:04.675Z INFO  remo_proxy: http "GET" "/input.mjs" -> 200 for 127.0.0.1:49434 in 7.9µs
2026-11-22T09:27:04.675Z INFO  remo_proxy: http "GET" "/store.mjs" -> 200 for 127.0.0.1:49454 in 7.0µs
2026-11-22T09:27:04.702Z INFO  remo_proxy: http "GET" "/pkg/rdp_wasm_bg.wasm" -> 200 for 127.0.0.1:49434 in 23.5µs
2026-11-22T09:27:04.711Z INFO  remo_proxy: http "GET" "/favicon.ico" -> 200 for 127.0.0.1:49454 in 39.8µs
2026-11-22T09:27:04.740Z INFO  remo_proxy: http "GET" "/proxy.json" -> 200 for 127.0.0.1:49434 in 13.1µs
2026-11-22T09:27:04.741Z INFO  remo_proxy: http "GET" "/version.json" -> 200 for 127.0.0.1:49454 in 14.1µs
2026-11-22T09:27:04.749Z INFO  remo_proxy: http "GET" "/video-worker.mjs" -> 200 for 127.0.0.1:49454 in 23.3µs
2026-11-22T09:27:04.764Z INFO  remo_proxy: http "GET" "/input.mjs" -> 200 for 127.0.0.1:49454 in 21.0µs
2026-11-22T09:27:04.834Z INFO  remo_proxy: websocket client 127.0.0.1:49460 connected, requesting target="127.0.0.1:3389"
2026-11-22T09:27:04.835Z INFO  remo_proxy: http "GET" "/ws" -> 101 for 127.0.0.1:49460 in 114.5µs
2026-11-22T09:27:04.835Z INFO  remo_proxy: session opened: 127.0.0.1:49460 -> "127.0.0.1:3389"
2026-11-22T09:27:04.835Z DEBUG remo_proxy: [127.0.0.1:49460 -> "127.0.0.1:3389"] policy sent: Pins, 1 entries, 51 bytes
2026-11-22T09:27:07.573Z DEBUG tungstenite::protocol: Received close frame: None
2026-11-22T09:27:07.573Z DEBUG tungstenite::protocol: Replying to close with Frame { header: FrameHeader { is_final: true, rsv1: false, rsv2: false, rsv3: false, opcode: Control(Close), mask: None }, payload: b"" }
2026-11-22T09:27:07.573Z DEBUG remo_proxy: [127.0.0.1:49460 -> "127.0.0.1:3389"] browser closed the websocket
2026-11-22T09:27:07.573Z INFO  remo_proxy: session closed: 127.0.0.1:49460 -> "127.0.0.1:3389" (browser side ended, close frame without a code, browser -> server 39 frames / 4853 bytes, server -> browser 65 frames / 353332 bytes)
2026-11-22T09:27:07.577Z INFO  remo_proxy: websocket client 127.0.0.1:49462 connected, requesting target="127.0.0.1:3389"
2026-11-22T09:27:07.577Z INFO  remo_proxy: http "GET" "/ws" -> 101 for 127.0.0.1:49462 in 128.6µs
2026-11-22T09:27:07.578Z INFO  remo_proxy: session opened: 127.0.0.1:49462 -> "127.0.0.1:3389"
2026-11-22T09:27:07.578Z DEBUG remo_proxy: [127.0.0.1:49462 -> "127.0.0.1:3389"] policy sent: Pins, 1 entries, 51 bytes
2026-11-22T09:27:19.896Z DEBUG tungstenite::protocol: Received close frame: None
2026-11-22T09:27:19.896Z DEBUG tungstenite::protocol: Replying to close with Frame { header: FrameHeader { is_final: true, rsv1: false, rsv2: false, rsv3: false, opcode: Control(Close), mask: None }, payload: b"" }
2026-11-22T09:27:19.896Z DEBUG remo_proxy: [127.0.0.1:49462 -> "127.0.0.1:3389"] browser closed the websocket
2026-11-22T09:27:19.896Z INFO  remo_proxy: session closed: 127.0.0.1:49462 -> "127.0.0.1:3389" (browser side ended, close frame without a code, browser -> server 234 frames / 13261 bytes, server -> browser 267 frames / 408859 bytes)
2026-11-22T09:27:19.899Z INFO  remo_proxy: websocket client 127.0.0.1:48130 connected, requesting target="127.0.0.1:3389"
2026-11-22T09:27:19.899Z INFO  remo_proxy: http "GET" "/ws" -> 101 for 127.0.0.1:48130 in 160.6µs
2026-11-22T09:27:19.899Z INFO  remo_proxy: session opened: 127.0.0.1:48130 -> "127.0.0.1:3389"
2026-11-22T09:27:19.900Z DEBUG remo_proxy: [127.0.0.1:48130 -> "127.0.0.1:3389"] policy sent: Pins, 1 entries, 51 bytes
2026-11-22T09:28:13.265Z DEBUG remo_proxy: [127.0.0.1:48130 -> "127.0.0.1:3389"] server closed the connection
2026-11-22T09:28:13.265Z DEBUG tungstenite::protocol: Received close frame: Some(CloseFrame { code: Normal, reason: Utf8Bytes(b"server side ended") })
2026-11-22T09:28:13.265Z INFO  remo_proxy: session closed: 127.0.0.1:48130 -> "127.0.0.1:3389" (server side ended, browser -> server 1456 frames / 69149 bytes, server -> browser 2463 frames / 2045827 bytes)
2026-11-22T09:28:13.274Z INFO  remo_proxy: http "GET" "/favicon.ico" -> 200 for 127.0.0.1:59852 in 16.7µs
2026-11-22T09:28:19.207Z INFO  remo_proxy: http "GET" "/sw.js" -> 200 for 127.0.0.1:59852 in 22.2µs
2026-11-22T09:28:22.354Z INFO  remo_proxy: stopping on SIGTERM: open sessions end with the process
```

## Deployment

remo signs in nobody, so on the internet it goes behind a gateway: a reverse
proxy that signs every user in, on every path it serves, `/ws` included,
before anything reaches remo. The gateway then also handles HTTPS
with a real certificate, and remo listens on loopback behind it, its own
default.

- [docs/example-deployment-nginx-cloudflare.md](docs/example-deployment-nginx-cloudflare.md)
  is an example deployment: Cloudflare Access and a tunnel from anywhere,
  nginx with basic authentication on the local network, and the unit, nginx
  and cloudflared configuration for each.
- [remo-proxy/readme.md](remo-proxy/readme.md#behind-an-auth-gateway) says
  what any gateway has to do, and which of the proxy's flags go with it
  (`--allowed-origin`, `--trusted-proxy`).

## Security model

- **What is protected.** Everything after the RDP server's TLS handshake:
  the password, every key, the picture, the sound and the clipboard. The web
  client does the RDP server's X.224 negotiation and TLS handshake itself,
  over the WebSocket, so the TLS runs from the browser to the server and no
  hop between them can read it, the proxy, a reverse proxy, Cloudflare and a
  TLS-inspecting middlebox included. The password is sent only once CredSSP
  has succeeded, and CredSSP is bound to the server's key, so a hop that
  ends the TLS itself can neither complete a sign-in nor receive the
  password. A server that does not ask for CredSSP gets no password, and you
  sign in on its own logon screen.
- **How the server is checked.** remo-client checks the server's
  certificate by a policy the proxy sends it, made from the proxy's flags:
  the system's trust store plus your own CAs, a pinned key, or, with
  `--insecure-server-tls`, only that the server holds the key of the
  certificate it shows ([Choose how the browser checks the RDP
  server](#choose-how-the-browser-checks-the-rdp-server)). Letting the proxy choose
  adds no trust in it, since it serves the checking code anyway. Under the
  insecure policy a hop that ends the TLS still cannot complete a sign-in,
  but it gets the NTLMv2 response, which it can try to crack offline. The
  proxy's log and remo-client's Logs say so for every such session.
- **What is not.** Whoever can change what the browser receives can serve it
  different code, so the path remo-client takes to the browser must be trusted not to rewrite it.
  This protects against reading, not against an active attacker on that path.
  Before TLS starts, the X.224 Connection Request carries the user name in
  the clear, in the `mstshash` cookie RDP allows there
  ([MS-RDPBCGR 2.2.1.1](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/18a27ef9-6f9a-4501-b000-94b1fe3c2c10)),
  so every hop sees it. Traffic analysis is not
  covered either: the target in `/ws?target=`, timing and sizes stay
  visible.
- **The proxy authenticates nobody.** Whoever reaches `/ws` gets a session to
  any allowed target with the credential they type. Put it behind a gateway
  that authenticates every path it serves, `/ws` included.
- **Server data is untrusted.** Every parser of network bytes returns errors
  on malformed input, carries property tests, and the important ones are
  fuzzed. The workspace forbids `unsafe` code outside a few argued blocks in
  test code and the native test harness.

### What the proxy does

Besides relaying, the proxy is where the checks a browser cannot make itself
live:

- **One program.** remo-client, its page, scripts and WebAssembly, is built
  into the proxy, and served compressed with brotli or gzip.
- **Refuses by default.** It reaches only the servers you allow, checked
  after the name is resolved, passes on neither side's first bytes unless
  they start like RDP, checks which site remo-client came from (the Origin),
  and listens only on this computer unless told otherwise.
- **Limits and timeouts.** Ceilings on sessions and connections, timeouts
  for idle sessions and for reaching the server, and, if you want them, a
  limit for each client, a cap on a session's whole length and a WebSocket
  keepalive for networks that drop quiet connections.
- **Logs who and where, never what.** It logs `client -> target` with byte
  counts, never what the session carries, and believes `X-Forwarded-For`
  only from proxies you name.
- **HTTPS of its own** when nothing in front of it handles TLS.

[docs/architecture.md](docs/architecture.md) explains why the browser needs a
proxy at all and what it is therefore trusted with.

## Development
<img src="docs/images/avatars/debugging-hacking.png" width="50" align="right" hspace="2" alt="">

You are more than welcome to contribute to remo.

To start developing on remo I recommend using [Claude](https://claude.ai),
but if you want to do development by yourself, the below should get you started:

```sh
make check                                 # the gate: fmt, clippy, docs, the native and JS tests, the wasm32 builds, the fuzz crate
make serve RDP_ALLOW=127.0.0.1:3389 PROXY_FLAGS=--server-pin=sha256//AbC...=   # build and serve on http://localhost:8081
make serve_debug RDP_ALLOW=127.0.0.1:3389 PROXY_FLAGS=--server-pin=sha256//AbC...=   # the same with a debug proxy
make serve_tls LISTEN=0.0.0.0 RDP_ALLOW=127.0.0.1:3389 PROXY_FLAGS=--server-pin=sha256//AbC...=   # HTTPS on port 9000 for other machines, with a self-signed certificate it makes on first use
make live_login                            # sign in to a real server: RDP_HOST, RDP_PORT, RDP_USER, RDP_PASSWORD and RDP_SERVER_PIN set (docs/development.md)
make fuzz TARGET=zgfx TIME=300             # one of the 25 fuzz targets, in podman
```

| Crate | What it is |
|---|---|
| `remo-core` | The RDP protocol library. No I/O, no codec, no rendering. Native and wasm32. |
| `remo-wasm` | remo-client's WebAssembly, built with wasm-pack |
| `remo-proxy` | The web server and WebSocket-to-TCP relay, with remo-client embedded |
| `remo-tls` | The one check of the RDP server's certificate, for every client: rustls on ring in the browser, on aws-lc-rs natively |
| `remo-spki` | The one X.509 public-key reader, with no dependencies |
| `remo-log` | The proxy's logger and help page |
| `remo-live` | Checks against a real RDP server. A test harness, not a client. |

The `serve` targets stop whatever listens on their port first. The checks
need, besides the build's tools, `rustfmt`, `clippy`, `node` or `deno`, and
`python3` (`sudo dnf install rustfmt clippy nodejs python3` on Fedora).

Read on:

- [docs/development.md](docs/development.md): building, tests, browser
  tests, benchmarks and fuzzing in detail
- [docs/architecture.md](docs/architecture.md): the design and the reasons
  behind it
- [docs/test-server.md](docs/test-server.md): the gnome-remote-desktop
  server the work is checked against
- [remo-proxy/readme.md](remo-proxy/readme.md): every proxy flag and the
  reasoning behind each
- [docs/container.md](docs/container.md): the container image, its
  variables, starting it at boot and building it yourself
- [docs/protocols.md](docs/protocols.md): every specification, codec,
  sound and clipboard format and TLS parameter
- [docs/example-deployment-nginx-cloudflare.md](docs/example-deployment-nginx-cloudflare.md):
  remo behind Cloudflare and nginx
- `docs/design/` and `docs/audit/`: one dated record per design and per audit
- [security.md](security.md): how to report a vulnerability

## History and licence

remo began as a fork of [nakagami/rustrdp](https://github.com/nakagami/rustrdp)
and was called rustrdp until 2026-11-02. The native desktop client it once
had (`rustrdp-sdl2`) was removed on 2026-10-18.

remo's own work is licensed under the GNU Affero General Public License,
version 3 or later (AGPL-3.0-or-later), in [LICENSE](LICENSE). The original
work it began from was published under the GNU General Public License,
version 3, in [LICENSE-GPL-3.0](LICENSE-GPL-3.0). Section 13 of the GPL lets
the two be combined and conveyed together: the GPL keeps applying to the
parts that are the original work's, and the AGPL's section 13, on use over a
network, applies to the combination as a whole. The original work is
Copyright (C) Hajime Nakagami; everything since is Copyright (C) Patrik
Martinsson.
