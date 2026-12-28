# Server compatibility: a test plan

Asked for by the maintainer on 2026-11-16: test remo against RDP servers
other than testhost's GNOME Remote Desktop, across RDP versions and operating
systems, to see at least that the simple things work: a sign-in, the
picture, the pointer and keys, sound, the clipboard.

The README's Compatibility table says of every server but GNOME Remote Desktop 51 "Not yet
tested; built to the specifications". This round replaces that line with
what was seen. It is a plan, not yet a record: section 9 is where the
results go.

Two kinds of statement are kept apart below. **From the code** is what remo
itself asks for and reads, read off the tree on 2026-11-16. **Expected** is
what a server is believed to do, from its documentation and from memory,
measured by nobody here yet; finding out is the point of the round.

## 1. What is in the round, and what is not

In: a server reached directly over TCP 3389 through remo-proxy, signed in to
with a user name and a password.

Not in, since remo has no code for it: Remote Desktop Gateway, RD Web and
Azure Virtual Desktop; Kerberos, smart cards and Entra sign-in (CredSSP
carries NTLMv2 alone, `ideas.md`); a Connection Broker's redirect
(`ideas.md`, the cookie password); microphone, drives, printers, USB;
RemoteApp.

## 2. What remo asks a server for (from the code)

This is what predicts where a server other than GNOME Remote Desktop will differ.

| Area | What remo does | Where |
|---|---|---|
| Security | Asks for TLS and CredSSP (NLA), RDSTLS on a redirected login alone. A server that selects neither TLS nor CredSSP (Standard RDP Security) is refused. | `client/login.rs`, `x224.rs` |
| Sign-in without NLA | A server that selects plain TLS gets the user name and **no password**: the person signs in on the remote logon screen. | `client/login.rs` (SEC-01) |
| Sign-in with NLA | NTLMv2 inside CredSSP, bound to the server's key. No Kerberos. | `protocol/nla/` |
| TLS | 1.3 and 1.2, ECDHE with AEAD alone. Refused: CBC, static RSA and DHE suites, RSA keys under 2048 bits, P-521. | `docs/protocols-and-formats.md`, TLS |
| RDP version | Client Core Data says 10.2 (`0x00080007`), 32 bpp wanted, auto-detect, Status Info and Error Info PDUs supported. | `t125/gcc.rs` |
| Licensing | A server that licenses at once is taken. One that sends a License Request or a Platform Challenge is **refused**: the client half of MS-RDPELE is not written. | `protocol/lic.rs` |
| Graphics pipeline | Advertises 8.0, 8.1 with AVC420, 10, 10.1 to 10.7, H.264 allowed in every 10.x set. Decodes **H.264** (AVC420; AVC444's main view, at 4:2:0) and **uncompressed**. Does **not** decode ClearCodec, Planar, Alpha, Progressive or RemoteFX: their area stays as it was, said once in Logs. | `rdpgfx/pdu.rs`, `todo.md` |
| Without the pipeline | Bitmap updates in Interleaved RLE (15, 16, 24 bpp) and Planar (32 bpp), surface commands in NSCodec. No drawing orders, and none advertised. remo always offers the pipeline; nothing turns it off. | `pdu/caps.rs` |
| Sound | `rdpsnd` and the two audio dynamic channels; PCM always, Opus where the browser decodes it. Nothing else is offered. | `protocol/rdpsnd.rs` |
| Clipboard | Text, images and files, long format names where the server has them. | `protocol/cliprdr/` |
| Keys | Scancodes, fast-path where the server allows it. Unicode key events (Keys, the phone's keyboard) only to a server with `INPUT_FLAG_UNICODE`. | `pdu/fastpath_input.rs` |
| Keyboard layout | The browser's login always names **`0x0409`, US English**: the wasm sets no other. | `client/options.rs` |
| Resize | MS-RDPEDISP, one monitor or a layout. A server without it keeps its size. | `protocol/rdpedisp.rs` |
| Reconnect | No auto-reconnect cookie. A reconnect signs in again with the password in the card's field, and passes GNOME Remote Desktop's routing token as `rejoin`. | `pdu/caps.rs` (CL-58) |

## 3. The servers

"RDP version" is the server's: 7.x is Windows 7 and Server 2008 R2, 8.0 is
Windows 8 and Server 2012, 8.1 is Windows 8.1 and Server 2012 R2, and
everything from Windows 10 and Server 2016 on is 10.x. The other servers
implement the same documents to their own extent and have no version of that
kind; the graphics capability set they confirm, which Logs names, is the
nearest thing.

### Tier 1: what a person will try first

| Id | Server | Why it is here |
|---|---|---|
| W11 | Windows 11 Pro or Enterprise, current release, NLA on | The commonest RDP server there is. RDP 10.x, TLS 1.3. |
| WS25 | Windows Server 2025 (or 2022), no RDS role | The server edition in its admin mode, two sessions, no licensing. |
| XRDP | xrdp 0.10 with xorgxrdp over Xfce, on Debian 13 | The commonest Linux server. No NLA, its own sign-in window, its own graphics choices. |
| GRD-SW | GNOME Remote Desktop in a VM with **no hardware H.264 encoder**, Fedora 45, GNOME Remote Desktop 51 | `todo.md`'s "No picture from a GNOME Remote Desktop without a hardware H.264 encoder": the measurement that item asks for first. |
| GRD-U | GNOME Remote Desktop on Ubuntu 24.04 (GNOME Remote Desktop 46), Remote Login | Another GNOME Remote Desktop version and another distribution's build. |

### Tier 2: breadth

| Id | Server | Why |
|---|---|---|
| W10 | Windows 10 22H2 Pro, from the consumer image (Microsoft took the Enterprise evaluation down with the end of support) | Still everywhere. RDP 10.x of an older build, TLS 1.2. |
| WS19 | Windows Server 2019 or 2016 | The first 10.x servers; TLS 1.2 alone. |
| XRDP9 | xrdp 0.9 on Ubuntu 22.04 or Debian 12 | No graphics pipeline at all: the legacy bitmap path, which GNOME Remote Desktop never uses. |
| KRDP | KDE's krdp, Plasma 6 | A third Linux server, H.264 through the pipeline. |
| SHADOW | FreeRDP's shadow server (`freerdp-shadow-cli`) over an X display | A server whose security and graphics are switches: the way to force one path at a time. |

### Tier 3: refusals, to see that the page says the right thing

| Id | Case | Expected |
|---|---|---|
| R-OLD | Windows Server 2012 R2 or Windows 8.1 | Refused at TLS: with an RSA certificate it is believed to offer ECDHE with CBC alone, and AES-GCM only with DHE or static RSA. |
| R-W7 | Windows 7 or Server 2008 R2, if an image is at hand (Microsoft offers none any more) | The same, or Standard RDP Security. |
| R-RDPSEC | Any Windows above set to "RDP Security Layer" | Refused: no TLS selected. From the code. |
| R-NONLA | W11 with NLA turned off | Not a refusal: plain TLS, the password typed on Windows' own logon screen. From the code. |
| R-LIC | A Windows Server with the RD Session Host role and no licence server, past its grace period or in per-device mode | Refused at licensing, if it sends a License Request. From the code, once the server does. |
| R-CERT | Any server, the proxy given no pin and no `--insecure-server-tls` | Refused, the last line of Logs naming the server's pin. |

## 4. Where the servers run

Virtual machines on testhost, on libvirt, on a NAT network of their own, so
nothing but testhost reaches them. They are built by the maintainer's
infrastructure repository (its `terraform/lab`), from pinned and checked
cloud images and one cloud-init template a guest, so the round can be run
again from nothing; that repository's README says how. Every guest has one
account, whose password is the RDP sign-in too, written with the guests'
addresses to an env file for `make live_login`.

- **Linux** (built 2026-11-16): XRDP on Debian 13, GRD-SW on Fedora 45,
  GRD-U on Ubuntu 24.04, each from its distribution's cloud image. 4 vCPUs,
  4 or 8 GB.
- **Windows** installs itself from Microsoft's ISO by an answer file, on
  UEFI with Secure Boot and, for Windows 11 and Server 2025, a TPM 2.0
  (swtpm). Its disk and network card are ones Windows has its own drivers
  for, so nothing is added to Setup. The images are Microsoft's evaluations
  (below), which run 90 days (Windows 11 Enterprise) or 180 (the servers)
  with no key; getting them means accepting Microsoft's terms, so the
  download is the maintainer's. One local account **with a password**, an
  administrator, since a passwordless or Windows Hello-only account cannot
  sign in over RDP. Remote Desktop is switched on and nothing else of it is
  set: Network Level Authentication, the security layer and the certificate
  are Windows' own defaults. Two things are set that Windows does not ship
  with: sleep is off, and on a server the Windows Audio service is on,
  without which Remote Desktop plays no sound to any client. No sound card
  is needed: Windows makes its own Remote Audio device for the session.
  The QEMU guest agent is installed, so testhost can read a guest's
  certificate and event logs and change a policy between two runs without
  a session.
- **No GPU in any VM.** That is the point of GRD-SW, and for Windows it
  means H.264 comes from its software encoder.

### The Windows images

Each page was fetched on 2026-11-16 and offered the image then.

| For | Image | Page |
|---|---|---|
| W11 | Windows 11 Enterprise evaluation, 26H2, x64 ISO, 90 days | <https://www.microsoft.com/en-us/evalcenter/evaluate-windows-11-enterprise> |
| WS25 | Windows Server 2025 evaluation, ISO, 180 days | <https://www.microsoft.com/en-us/evalcenter/evaluate-windows-server-2025> |
| WS19 | Windows Server 2019 evaluation, ISO, 180 days | <https://www.microsoft.com/en-us/evalcenter/evaluate-windows-server-2019> |
| WS19 (or) | Windows Server 2016 evaluation, ISO, 180 days | <https://www.microsoft.com/en-us/evalcenter/evaluate-windows-server-2016> |
| W10 | Windows 10 22H2, the consumer ISO (Home and Pro; Pro is the edition that hosts Remote Desktop) | <https://www.microsoft.com/en-us/software-download/windows10ISO> |
| R-OLD | Windows Server 2012 R2 evaluation, ISO, 180 days | <https://www.microsoft.com/en-us/evalcenter/evaluate-windows-server-2012-r2> |
| every Windows guest | The virtio-win disc, for the QEMU guest agent and the one driver it needs (fetched by the lab itself, pinned to 0.1.302) | <https://fedorapeople.org/groups/virt/virtio-win/direct-downloads/archive-virtio/virtio-win-0.1.302-1/> |

Windows 7, Windows 8.1 and the Windows 10 Enterprise evaluation have no
official source left, so R-W7 is run only if the maintainer has an image.
Windows Server 2022 has an evaluation too
(<https://www.microsoft.com/en-us/evalcenter/evaluate-windows-server-2022>);
it sits between 2019 and 2025 and is left for when there is time.

SHADOW can also run in a podman container over Xvfb, which is quicker to
stand up than a VM.

Machine names, addresses, accounts and pins stay out of this file, as out of
the rest of the tree.

## 5. The proxy for the round

A proxy of its own on its own port, so the deployed one keeps its one
target and its pin:

```sh
remo-proxy --listen <address>:9100 \
    --tls-cert remo-proxy/certs/cert.pem --tls-key remo-proxy/certs/key.pem \
    --allow-cidr <the VMs' network>/24:3389 \
    --server-pin sha256//<W11's> --server-pin sha256//<XRDP's> ... \
    --show-dial-steps --log-browser-debug
```

- Built from the commit under test, which the results name.
- **Pins, not `--insecure-server-tls`**: the pin is the documented way in,
  and each server family has its own shape of certificate, so R-CERT is run
  once per family first and the pin taken from the refusal. `--server-pin`
  is repeatable.
- `--show-dial-steps` and `--log-browser-debug` so a run leaves its evidence
  in the proxy's log.
- The page needs a secure origin: `--tls-cert` on the address the browser
  reaches, or an SSH tunnel to `http://localhost`.
- On testhost it is the infrastructure repository's `scripts/lab_proxy.sh`
  (`start <the built binary>`, `stop`, `log`): a copy of the binary as a
  user unit of its own on loopback, port 9100, allowed the VMs' network on
  3389 alone, with every guest's pin and no TLS of its own. A browser on
  another machine reaches it through `ssh -L 9100:localhost:9100`.

## 6. The checks

Each check has an id, what is done and what passes. Run in this order: a
server that fails S0 or S1 gets its finding written and the rest left.

### S0. The login, with no browser

```sh
RDP_HOST=<vm> RDP_PORT=3389 RDP_USER=... RDP_PASSWORD=... \
RDP_SERVER_PIN=sha256//... RUST_LOG=debug make live_login
```

Passes when it prints `logged in and served, after N redirect(s)`. Kept from
its trace: the protocol the server selected, the TLS version, suite and
group, the licensing message, the graphics capability set confirmed, the
channels joined, the Demand Active's desktop size and input flags. This is
the table of what each server negotiates, before any picture.

### S1. Connect in the browser

Connect from the card. Passes when the loading view's stages run to a
picture and the bar's signal turns on. Noted: the seconds to the first
picture; every `warn` and `error` line of Logs; on Windows, the loading
view's own words for the Status Info and Save Session Info PDUs (`todo.md`:
unchecked against a Windows server).

The first screen, headless (`tools/browser_repro.py`, which gained `stats`,
`pageshot:NAME` and `password` for this round: Statistics as lines, the whole
page as a picture, and the run's password typed into a remote sign-in screen
without being printed):

```sh
RDP_PASSWORD=... python3 tools/browser_repro.py --url "http://localhost:9100/?log=debug" \
    --host <vm> --user <account> --out <dir> wait:8 status stats shot:first pageshot:page
```

### S2. The picture

1. The first screen is whole: no black or stale area.
2. Open a text editor and type a paragraph: every letter shows as typed.
3. Drag a window across the desktop, then scroll a long page: nothing is
   left behind.
4. Play a video for 30 s in a window, then full screen.
5. Open and close menus and tooltips fast: small updates land.

Passes when all five show what the server's own screen would. Noted:
Statistics' Video (codec, pictures a second, skipped, decode ms), and Logs'
`codec ... is not decoded` lines, each naming a codec the server used.
`tools/sharpness.py` for text sharpness where the codec is AVC444.

### S3. Size

Fit to browser window through three window sizes; one fixed size; Use full
resolution on and off on a HiDPI screen. Passes when the remote desktop
takes each size, or the page says `The server kept …` and the picture is
still whole.

### S4. The pointer

Move over text, a link, a window's edge and a busy program: the cursor
changes shape with each, the I-beam visible on a light and on a dark
ground. Click, double click, right click, drag, wheel both ways, the mouse's
back button. Passes when each does on the remote desktop what it does
locally.

### S5. Keys

1. Letters, digits, Shift, Caps Lock, Tab, Enter, the arrows, a held key
   repeating.
2. The maintainer's own layout: `å ä ö`, and AltGr's `@ £ $ { [ ] } \ | ~`.
   Noted: which layout the remote session has at the logon screen and after
   sign-in, since the login names US English.
3. Ctrl+C, Ctrl+V, Alt+Tab inside the remote desktop (full screen).
4. Keys: Ctrl+Alt+Del, the Windows key, Print Screen, a character from
   Characters, a line of Type text.
5. Typing's four modes, a sentence in each.

Passes when what arrives is what was typed.

### S6. Sound

With Play remote audio on: the speaker turns on, a test tone and a video's
sound play, in time with the picture; mute and the slider work; five minutes
of music with no gap and no drift. Noted: Statistics' Sound (format, blocks
dropped and why, how often the queue ran dry). With Play remote audio off:
no speaker, and the remote desktop has no sound device or a silent one.

### S7. The clipboard

Text both ways, with `åäö`, an emoji and several lines. An image both ways
(a screenshot tool on each side). A small file, a folder, and a file over
256 MiB from the remote desktop; a file and several files to it, by paste
and by drop. Then Direction's three choices, each letting through only what
it says. Passes when what was copied is what is pasted.

### S8. The session's life

1. Disconnect, connect again: the same session, its windows as left.
2. Sign out inside the remote desktop: the card comes back with the
   server's reason, no reconnect.
3. Cut the VM's link for 10 s (`virsh domif-setlink`): the picture greys,
   then answers again. Cut it for 60 s: the page reconnects by itself into
   the same session. Noted: what a server that is not GNOME Remote Desktop does with the
   rejoin token.
4. Restart the server's RDP service, then reboot the server, while
   connected: the page says what happened and comes back or gives up with a
   reason.
5. A second client signs in to the same account from another machine: the
   first is ended with the server's reason, and does not fight for it by
   reconnecting.
6. A wrong password, and an account with no right to sign in remotely: the
   card's words are true of each.
7. An hour connected, half of it idle: no drop, memory and the inbound
   queue steady.

### S9. Two monitors (Tier 1 on Windows, otherwise when there is time)

Two monitors in this window; Use all screens at the desk. Passes when the
server gives two monitors and each picture lands on its own.

### The browsers

All of S1 to S8 in Chrome with real input. Then S1, S2, S5 and S6 alone in
Firefox and Safari, and on the phone, against W11 and XRDP. The headless
harness (`tools/browser_repro.py`) can run S1 and S2's first screen against
every server unattended; synthetic input proves nothing about S4 and S5.

## 7. Variants by server

- **Windows, graphics.** (a) as installed; (b) with the policy *Prioritize
  H.264/AVC 444 graphics mode for Remote Desktop Connections* on (Computer
  Configuration, Administrative Templates, Windows Components, Remote
  Desktop Services, Remote Desktop Session Host, Remote Session
  Environment). (a) is what a person has; (b) is expected to make the whole
  picture H.264.
- **Windows, sign-in.** NLA on with a local account; NLA off (R-NONLA); a
  Microsoft account if one is at hand.
- **xrdp.** Its sign-in window (no NLA: the card's password is not sent).
  0.10 with its graphics pipeline on and off in `xrdp.ini`; which codec a
  distribution's build sends is read from Logs.
- **GNOME Remote Desktop.** GRD-SW with the journal's `[HWAccel` lines kept. GRD-U in both of
  its modes.
- **SHADOW.** One run per switch: pipeline off (the legacy path), NSCodec,
  each security setting.

## 8. What I expect to find

Ordered by how likely and how much it would matter. Each is a prediction to
be confirmed or struck, and the first four decide what work follows.

1. **Windows as installed paints only part of the screen.** A Windows
   server is said to send text in ClearCodec and still pictures in
   Progressive or Planar, with H.264 for video alone, unless policy (b) is
   on; remo decodes none of the three (`todo.md`, CH-14). If so, the
   captures of this round are what that item waits for, and two cheaper
   answers are worth a spike first: asking Windows for full-screen AVC444
   by the capability flags, and a way to leave the pipeline out so Windows
   falls back to bitmap updates, which remo does decode.
2. **GRD-SW shows no picture**, as `todo.md` already reads from GNOME Remote Desktop's
   source. Every Linux VM and every machine without NVENC or a VA-API
   encoder is this case.
3. **The remote keyboard layout is US** on Windows whatever the person
   types on, since the login says so. A layout setting, or reading the
   browser's, would be new work.
4. **Coloured text is soft under AVC444**, the auxiliary chroma view being
   dropped (`todo.md`, CH-13). Windows is the server that picks AVC444.
5. **R-OLD and R-W7 are refused at TLS**, which the README can then say.
6. **xrdp works on its legacy path and its H.264**, and shows nothing for
   what a build sends as Progressive or RemoteFX.
7. **Windows-only messages are seen for the first time**: Status Info,
   Save Session Info, Set Error Info with a reason, a monochrome or
   inverting pointer (the I-beam), auto-detect at Windows' own pace. Each
   is read to the specification and never against the real thing.
8. **A reconnect to Windows is slower than to GNOME Remote Desktop** (a full sign-in, no
   rejoin), and what Windows does with the routing token is unknown.

## 9. Recording

One row a server in the table below, one cell a check: **ok**, **partial**
(with its finding's id), **fails**, **refused as designed**, or **not
run**. A finding is `SC-<n>` under the table: the server, the check, what
was done, what was seen, the lines of Logs and of the server's own log that
show it. Each is then fixed, or decided, in a commit of its own
(CLAUDE.md, Working rules); screenshots and captures stay out of the tree.

The server's side of a failure: on Windows, Event Viewer's
`Microsoft-Windows-RemoteDesktopServices-RdpCoreTS/Operational` and
`TerminalServices-LocalSessionManager/Operational`; on xrdp,
`/var/log/xrdp.log` and `xrdp-sesman.log`; on GNOME Remote Desktop, its journal.

| Server | Build of remo | S0 | S1 | S2 | S3 | S4 | S5 | S6 | S7 | S8 | S9 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| W11 | `d95d5db1` | ok | partial as installed (SC-6); ok with the AVC 444 policy | | | | | | | | |
| WS25 | `d95d5db1` | ok | partial as installed (SC-6); ok with the AVC 444 policy | | | | | | | | |
| W10 | `d95d5db1` | ok | partial as installed (SC-6); ok with the AVC 444 policy | | | | | | | | |
| WS19 (2019) | `d95d5db1` | ok | partial as installed (SC-6); ok with the AVC 444 policy | | | | | | | | |
| WS19 (2016, unpatched) | `d95d5db1` | refused as designed (SC-8) | refused as designed (SC-8) | | | | | | | | |
| R-OLD (Server 2012 R2) | `d95d5db1` | refused as designed (SC-9) | refused as designed (SC-9) | | | | | | | | |
| XRDP | `d95d5db1` | ok | fails (SC-3, SC-4) | | | | | | | | |
| GRD-SW | `d95d5db1` | ok | fails (SC-3) | | | | | | | | |
| GRD-U | `d95d5db1` | ok (SC-2) | fails (SC-3) | | | | | | | | |

### What each server negotiates (S0, 2026-11-16)

From `RUST_LOG=debug make live_login` at master `d95d5db` with SC-1's fix,
the harness's native client. Every guest was trusted by its pin; with no
pin each login was refused naming it (R-CERT), the two GNOME Remote Desktop guests'
certificates as a CA used as an end entity, as testhost's is.

| | XRDP | GRD-SW | GRD-U |
|---|---|---|---|
| Server | xrdp 0.10.1, xorgxrdp 0.10.2, Debian 13 | GNOME Remote Desktop 51.0, FreeRDP 3.33.1, Fedora 45 | GNOME Remote Desktop 46.3, Ubuntu 24.04 |
| Security selected | TLS alone (flags `0x01`) | CredSSP (flags `0x0b`), RDSTLS after the redirect | CredSSP (flags `0x0b`), RDSTLS after the redirect |
| TLS | 1.3, AES-256-GCM, X25519MLKEM768 | 1.3, AES-256-GCM, X25519MLKEM768 | 1.3, AES-256-GCM, X25519 |
| Server key | RSA 2048 | RSA 3072 (the lab's own) | RSA 3072 (the lab's own) |
| Sign-in | No password sent: xrdp's own window | NTLMv2 in CredSSP, version 6 | NTLMv2 in CredSSP, version 6 |
| Licensing | At once | At once | At once |
| Redirects | 0 | 1 | 1 |
| Input | Fast-path | Fast-path | Fast-path |
| Dynamic channels | Version 2; graphics and display control | Version 1; display control and `AUDIO_PLAYBACK_DVC` taken; Telemetry, Input and `RDCamera_Device_Enumerator` refused | Version 1 |
| Graphics set confirmed | 10.7, H.264 allowed (AVC420 and AVC444) | 10.7, H.264 allowed (AVC420 and AVC444) | 10.7, H.264 allowed (AVC420 and AVC444) |
| Network auto-detect | None | Not before the first picture | Bandwidth measured while connecting |

The harness decodes nothing and ends at the first thing drawn, so which
codec each server then sends is S1's and S2's to say.

The two Windows servers, the same way (Windows 11 Enterprise 26H2 build
26300, Windows Server 2025 Standard build 26100, both as installed):

| | W11 | WS25 |
|---|---|---|
| Security selected | CredSSP (flags `0x2f`) | CredSSP (flags `0x2f`) |
| TLS | 1.3, AES-256-GCM, X25519 | 1.3, AES-256-GCM, X25519 |
| Server key | RSA 2048, self-signed | RSA 2048, self-signed |
| Sign-in | NTLMv2 in CredSSP, version 6 | NTLMv2 in CredSSP, version 6 |
| Licensing | At once | At once |
| Redirects | 0 | 0 |
| Input | Fast-path | Fast-path |
| Dynamic channels | Version 3; graphics and display control taken; `CoreInput`, `MouseCursor`, `Video::Control` and `Video::Data` `v08.01`, `Geometry::v08.01`, `TextInput_ServerToClientDVC`, `Input`, `Notify`, `Location` and `RDCamera_Device_Enumerator` refused | The same |
| Graphics set confirmed | 10.7, H.264 allowed (AVC420 and AVC444) | 10.7, H.264 allowed (AVC420 and AVC444) |
| Server's own word | Save Session Info: the logon happened | The same, and a logon notice of type `0xFFFFFFFE` with data 3 (the session continues, a warning) |

The older ones (Windows 10 Pro 22H2 build 19045 from the consumer image,
not activated; Windows Server 2019 Standard build 17763; Windows Server
2016 Standard build 14393, each as its image installs it, with no update):

| | W10 | WS19 (2019) | WS19 (2016) |
|---|---|---|---|
| Security selected | CredSSP (flags `0x1f`) | CredSSP (flags `0x1f`) | CredSSP (flags `0x1f`) |
| TLS | 1.2, ECDHE-RSA with AES-256-GCM, secp384r1 | 1.2, the same | 1.2, the same suite, X25519 |
| Sign-in | NTLMv2 in CredSSP, version 6 | NTLMv2 in CredSSP, version 6 | CredSSP version 4: refused by remo (SC-8) |
| Dynamic channels | Version 3 | Version 3 | Not reached |
| Graphics set confirmed | 10.6, H.264 allowed | 10.6, H.264 allowed | Not reached |
| Server's own word | The logon happened; a logon notice `0xFFFFFFFE` with data 2 | The same | Not reached |

In the browser both behave as Windows 11 does: ClearCodec and Progressive
as installed, blank blocks on black (SC-6); H.264 alone and the whole
desktop with the AVC 444 policy on. An unactivated Windows 10 Pro hosts
Remote Desktop, which no official page had said.

Without a pin both were refused naming it (`UnknownIssuer`: a self-signed
certificate that is no CA, where GNOME Remote Desktop's is a CA used as an end entity).

### What each server sends (S1, headless, 2026-11-16)

Headless Chrome through the round's proxy, the page of `d95d5db1`, 1280 x
800, each run about 13 s. Every run reached `Connected` in under a second
and the session bar; none showed a picture.

| | XRDP | GRD-SW | GRD-U |
|---|---|---|---|
| Reaches `Connected` | Yes, 0.2 s | Yes, 0.25 s | Yes, 0.25 s |
| Graphics commands seen | WireToSurface1, codec `0x000A` (Planar), 64 x 64 tiles: 260 for its sign-in window; after the sign-in WireToSurface2, codec `0x0009` (Progressive) | WireToSurface2, Progressive | WireToSurface2, Progressive |
| H.264 sent | None | None | None |
| Pictures shown | 0 | 0 | 0 |
| Bytes received | 171 KiB at the sign-in window, 411 KiB after the sign-in | 741 KiB | 715 KiB |
| What the page shows | `Waiting for the first picture`, for as long as it is left | The same | The same |
| The server's own word | `xrdp_encoder_create: starting gfx rfx pro codec session` | No `[HWAccel` line: no encoder to report | The same |

Windows, as installed and with the policy *Prioritize H.264/AVC 444
graphics mode for Remote Desktop Connections* (variant b of section 7, set
through the guest agent as `AVC444ModePreferred` = 1 under
`HKLM\SOFTWARE\Policies\Microsoft\Windows NT\Terminal Services`, read
at the next connection):

| | W11 as installed | WS25 as installed | W11 with the policy | WS25 with the policy |
|---|---|---|---|---|
| Reaches `Connected` | Yes, 0.2 s | Yes, 0.2 s | Yes | Yes |
| Graphics commands seen | WireToSurface1, codec `0x0008` (ClearCodec), 182 in 24 s; WireToSurface2, Progressive, 35; solid fills | ClearCodec and Progressive, fewer on an emptier desktop; solid fills | H.264 alone | H.264 alone |
| H.264 sent | None | None | Yes, `avc1.4D4020`, the main view | Yes, `avc1.4D4020` |
| Pictures shown | 0 | 0 | 82 in 17 s, 1.1 ms each to decode | 3 on a still desktop |
| What the page shows | A black desktop with the solid fills alone: the taskbar and the Start menu as blank blocks, no text, no icon | The same | The whole desktop, sharp | The whole desktop, sharp |

So prediction 1 holds, and so does its cheapest answer: with the policy on,
a Windows server is the one kind of server here that shows a whole picture
today. The desktop's background is black in both: whether Windows left the
wallpaper out for this client or the evaluation has none is S2's to say.

xrdp's sign-in was made blind, the password typed into its window through
the page's keys and Enter pressed: `xrdp-sesman.log` shows the account
signed in and its Xorg session started. So the keys reach it, on the US
layout the login names, and the session behind the sign-in is drawn in
Progressive as well.

### Findings

What is being done about them is `docs/design/2026-11-16-a-picture-from-every-server.md`.
Fixed in the working tree on 2026-11-16, each against its test: SC-4 (Planar
is decoded in the graphics channel: xrdp's sign-in window shows whole),
SC-7 (the notice is logged at `debug`), SC-8 and SC-9 (the card has words
for both), and SC-3 and SC-6: Progressive and ClearCodec are decoded, and
headless every server here that signs in shows its whole desktop as
installed, with no setting changed on it. SC-5 is open: no server here
reaches it any more, and the loading view still has no words for a codec
core skips.

- **SC-6. Windows as installed shows blank blocks.** Windows 11 26H2 and
  Server 2025 send text and icons as ClearCodec (MS-RDPEGFX 2.2.4.1, codec
  `0x0008`) and pictures as Progressive, with H.264 for neither, though
  both confirmed set 10.7 with H.264 allowed; core decodes neither and
  draws only the solid fills, so a person sees a black desktop with white
  and grey blocks where the taskbar, a menu or a window is, and can do
  nothing with it. Unlike SC-3 the loading view goes away, a fill being
  something drawn, so the page looks broken rather than waiting. With the
  group policy *Prioritize H.264/AVC 444 graphics mode* on, the same
  servers send the whole desktop as H.264 and remo shows it whole
  (measured on both). Three things follow, in the order they cost: the
  README's Compatibility says that a Windows server needs that policy
  today; a spike asks whether a capability flag makes Windows choose
  H.264 without it (prediction 1's first cheaper answer); and ClearCodec
  joins Progressive on the list of codecs to decode, which also serves
  SC-3. Decoding the auxiliary view of AVC444 (prediction 4, `todo.md`
  CH-13) now has its test server too.

- **SC-10. xrdp has no clipboard at its sign-in window, and the page said
  only that the clipboard was not ready.** The maintainer's first act with
  real input, 2026-11-16: a password pasted at xrdp's sign-in window, and
  Logs said `the clipboard is not ready yet`. xrdp's clipboard is served by
  `xrdp-chansrv`, which its session manager starts with the desktop
  session: the server names `cliprdr` and joins its channel at the login,
  and sends no Monitor Ready (MS-RDPECLIP 2.2.2.2) until a person has
  signed in at its window. Seen both ways: the guest's `xrdp-sesman.log`
  says `Starting the xrdp channel server` only after a sign-in, and
  headless, with the clipboard shared, core's `[cliprdr] ready` comes only
  after the password is typed there. Core is right to offer nothing before
  Monitor Ready (`ClipboardOffer::NotReady`). The words were the page's own
  and read as its fault; fixed in the page: `The remote desktop has not
  started its clipboard yet`. What xrdp leaves a person with at that window
  is typing the password. Keys' Type text sends characters as Unicode
  keyboard events, and whether xrdp takes them was not measured.

- **SC-11. An xrdp session can lose its clipboard and sound for good, and
  nothing says so.** Seen twice on 2026-11-16, cause not found. xrdp's
  session manager logs `xrdp channel server pid N on display :10 finished`,
  the desktop session lives on without `xrdp-chansrv`, and every sign-in
  after that joins it with no channel server: no clipboard (the line of
  SC-10, for the whole session) and, since its sound goes the same way,
  presumably none.
  - The first time the helper ended at the moment the session's second
    connection ended (signed in to headless at 15:06, joined again at
    15:55), with nothing in its own log or the kernel's.
  - The second time it ended during a connection, half a second after the
    headless clipboard check pressed the copy chord on the Xfce desktop,
    which copies the desktop's icons as files: its log's last lines are
    `clipboard_get_file: Can't add client-side file
    /home/lab/thinclient_drives to clipboard` and `file [trash:///] does
    not exist`. So a copy of files it cannot list is one way to end it;
    whether anything remo answered had a part in it was not looked at.
  - A fresh session's first connection, with the clipboard shared and
    nothing copied, left the helper running when it ended.

  xrdp's own, unless something remo sends ends it: to be repeated with
  FreeRDP's client before anything is concluded. Ending the desktop session
  on the server (logging out there) gives the next sign-in a new one. An
  end during a connection also leaves the account's file mount dead for
  every session after it (SC-17).

- **SC-12. xrdp's sign-in window is drawn for 96 DPI whatever scale is
  asked.** The maintainer, 2026-11-16, on a high-resolution screen: the
  window was "really small". remo asked for 3600 × 2018 at a desktop scale
  of 200 % and xrdp gave it, with a sign-in window of 350 × 360 device
  pixels. xrdp 0.10.1 works that window's DPI out from millimetres alone,
  the primary monitor's `physicalHeight` or Client Core Data's
  `desktopPhysicalHeight` (`xrdp_login_wnd_get_monitor_dpi`), and its log
  said `No information is available to determine login screen DPI` and
  `Using the default_dpi of 96`: remo sent 0 for both, which MS-RDPBCGR
  2.2.1.3.2 allows. Sent the size the window has by CSS's inch, xrdp logs
  `1600 pixels over 211 mm (192 DPI)` and draws the window 614 × 630, and
  every other server of the round draws as before (the spike's table is in
  `docs/design/2026-11-16-what-a-server-has-started.md`, 1). Fixed in core:
  a desktop or monitor asked for with a scale is asked for with its
  physical size. xrdp's desktop after sign-in reads none of it: its X
  screen is 96 DPI either way, so on such a screen Use full resolution off
  is what makes it readable.

- **SC-13. xrdp takes no resize at its sign-in window, and the page showed
  nothing where the size was chosen.** The same session: a Desktop size
  picked in the session window did nothing. xrdp had display control open
  and its capabilities sent, read each request and dropped it, its log
  saying `Not allowing resize. Login in progress.` (`xrdp_wm_can_resize`);
  MS-RDPEDISP has no acknowledgement, so the client hears nothing. The page
  did what it does for any server that keeps its size, `The server kept …`
  on the bar after five seconds and a line in Logs, and the list itself
  said nothing, the control going back to the size running. Not
  detectable, so nothing is greyed; fixed in the page: the row asked for
  says it is being asked for, and then that the remote desktop kept its
  size (the same design, 2). With SC-10 the page also shows a clipboard
  the server has not started as waiting (3).

- **SC-14. A black square round the pointer on an xrdp desktop.** The
  maintainer, 2026-11-16, signed in to Xfce: a black square of about
  1.5 cm round the pointer. xorgxrdp sends an X cursor that has an alpha
  channel as a 32 bpp pointer whose AND mask is all zeros
  (`rdpCursor.c`, `memset(cur_mask, 0, ...)` beside the ARGB copy), its
  transparency the alpha alone, at up to 96 x 96 for a client with the
  large pointer flag. MS-RDPBCGR 2.2.9.1.1.4.5 gives the XOR mask a depth
  and says nothing of alpha; core read each pixel's alpha and, where it
  was 0, the AND bit, so every transparent pixel came out opaque black.
  Counted on the other servers with a spike's line, reverted: Windows 11
  (64 x 64: 493 pixels with alpha, 3,603 with alpha 0 and the AND bit 1),
  Server 2019 (two of 32 x 32) and Fedora's GNOME Remote Desktop (64 x 64,
  no AND mask at all) send no pixel with alpha 0 and the AND bit 0, so
  only xorgxrdp met that reading. xrdp's own sign-in window's pointer is
  drawn right. Fixed in core: a 32 bpp pointer with any alpha is read by
  its alpha alone; one with none by its AND mask, as before; and one of
  zeros alone under a mask of zeros, a hidden cursor as xorgxrdp sends
  it, is drawn as nothing. The maintainer, 2026-11-17, on the signed-in
  desktop with the fix deployed: the square is gone. Not measured:
  whether X's premultiplied alpha is sent as it is, which would darken a
  pointer's soft edge.

- **SC-15. An xrdp desktop's pointer keeps the size its session was born
  with.** The maintainer, 2026-11-17, on Xfce: the pointer was "really
  large", and one press of + on Xfce's mouse size put it back to the
  regular size. The server's own, whatever the client. Xfce's
  `/Gtk/CursorThemeSize` is 0 as installed, which xfsettingsd writes as
  `Xcursor.size: 0`, and with no size libXcursor 1.2.3 takes `Xft.dpi`
  × 16 / 72 and, with none in the resources a program read, the screen's
  shorter side in pixels over 48 (`_XcursorGetDisplayInfo`), then the
  theme's nearest (Adwaita: 24, 30, 36, 48, 72, 96); a program keeps the
  pointer it loaded. The sizes measured are the last rule's (2082 / 48
  is 43, nearest 48; 1038 / 48 is 21, nearest 24) and not the DPI's,
  which is 24 for both; which program set the desktop's pointer, and why
  it had no `Xft.dpi`, which `xrdb` shows as 96 once the session is up,
  was not traced. The
  maintainer's session began at 3600 × 2018 (Use full resolution on, at
  200 %) and was then asked down to about 1754 × 1006 (off), each remote
  pixel a CSS pixel, so a pointer loaded for the large screen was drawn
  twice the size the desktop under it was. Measured 2026-11-17 in
  sessions of a second account made for it, the X server's pointer read
  with XFixes' `GetCursorImage` and the page's with the harness's
  `cursor:NAME`:

  | Session | `CursorThemeSize` | The X server's pointer | The page's |
  |---|---|---|---|
  | Begun at 3680 × 2082, 200 % | 0 | 48 × 48 | 48 × 48 as 1x beside 96 × 96 as 2x |
  | The same, joined again at 1794 × 1038, 100 % | 0 | 48 × 48 | SC-16 |
  | The same, the size set to 16 | 16 | 24 × 24 | not read |
  | Begun at 1794 × 1038, 100 % | 0 | 24 × 24 | 24 × 24 |

  The page draws the pointer it is sent at the desktop's own scale, so
  nothing is changed in remo. On the server, a mouse size set in Xfce, or
  a new session at the size it will be used at, gives the regular pointer.

- **SC-16. After joining a running xrdp session again, the pointer is
  xrdp's own arrow until the desktop's next changes.** Seen in SC-15's
  second row: 14 s after the sign-in that joined the session, with the
  pointer moved over the desktop, the page still showed the 32 × 32 arrow
  of xrdp's sign-in window, while the X server's pointer there was the
  session's 48 × 48 one. xorgxrdp sends a pointer where X sets one
  (`rdpSpriteSetCursor`, to every connection it has then), and its
  handling of a new connection (`rdpClientConGotConnection`) sends none,
  so a client that connects to a session whose pointer does not change
  hears of none. Read from xorgxrdp 0.10.2's source and the page's cursor;
  not measured on the wire, since core logs no pointer update, so that
  one came and was dropped is not excluded, nor was another client tried.
  It mends itself at the first widget whose pointer differs.

- **SC-17. After xrdp's channel server ends uncleanly during a
  connection, no file pasted from this computer arrives, in any later
  session of that account, and nothing says so.** The maintainer,
  2026-11-17: a file pasted from their computer, the clipboard box saying
  `1 file from this computer`, and Xfce saying there was nothing on the
  clipboard to paste. xrdp's own. Its channel server serves a pasted
  file from a FUSE mount in the account's home (`thinclient_drives`),
  there while a client is connected and unmounted when it leaves. One
  that ends while a client is connected leaves the mount dead,
  `Transport endpoint is not connected`, as a kill does and as one of
  SC-11's two ends must have, the lab account's being dead by that
  evening's last session; and it outlives the session: every channel
  server after it, in every later session, fails `xfuse_init` at its
  check of the mount point (its log: `mkdir .../thinclient_drives
  failed (File exists)`, twice as a client connects), has
  no file system, and drops each file of a list it is given
  (`clipboard_c2s_in_files: failed to add clip dir item`,
  `xfuse_add_clip_dir_item` with no `g_xfs`), so the selection it
  offers X holds no file. On the wire remo's Format List is answered
  OK, the file list is asked for and sent, and no File Contents Request
  ever comes, which is also what a list nobody has pasted yet looks
  like, so the page cannot tell and what it says is what the server
  acknowledged. Measured 2026-11-17 in sessions of a second account,
  with the harness's `drop:PATH` (a 300,000-byte file whose name has a
  space and a letter outside ASCII, dropped on the Xfce desktop, which
  pastes it):

  | The account's mount | The file on the remote Desktop | xrdp's channel server's log |
  |---|---|---|
  | A new session, none left behind | whole, the same SHA-256 | nothing |
  | A new session after one whose channel server was killed mid-connection | none | `mkdir ... failed (File exists)`, `failed to add clip dir item` |
  | The same session, the dead mount unmounted (`fusermount3 -u`), joined again | whole, the same SHA-256 | nothing new |

  So a text still crosses and a file does not, until the dead mount is
  unmounted on the server and the client connects again. Not looked at:
  files copied on such a desktop coming here, and whether another client
  fares the same, which the server's log gives no reason to doubt.

- **SC-19. A video on Windows turned the desktop green around it, and a
  Windows server set no sound up.** The maintainer, 2026-11-17, signed in
  to Windows Server 2025 and playing a video in its browser: the picture
  green everywhere but the video's rectangle and a few white blocks, and
  the bar's speaker never set up. Reproduced the same day in a headless
  session on the lab's Server 2025 with a 960 x 720 video in Edge; a canvas
  animation and a test pattern stayed in ClearCodec, a natural-looking
  picture was what Windows coded as video. Five causes, each measured:

  1. **Each H.264 picture was painted whole.** Windows sends a video as
     AVC420 (MS-RDPEGFX 2.2.4.4) on the surface it draws the desktop on,
     and codes the video's rectangle alone: the stream's regionRects name
     it, and the rest of each decoded picture is the decoder's green. Core
     handed every picture on to be drawn at its surface's size, which is
     exact for GNOME Remote Desktop, whose pictures are the surface. Now
     each `H264NalEvent` carries its regions, core's
     `PictureClip::painted` places them and cuts them to the picture's
     clip, and the page paints only those (`clipToRects`); a picture
     overtaken before it was painted leaves its rectangles to the one that
     overtook it (`mergedRects`), since the newer decoded picture holds
     what the older coded too.
  2. **The first H.264 picture took the whole surface from core.** Around
     the video Windows goes on drawing in ClearCodec, Progressive and
     uncompressed pixels, with SolidFill, SurfaceToSurface and
     SurfaceToCache / CacheToSurface of that same surface. Core counted the
     surface as one whose pixels it did not hold from its first H.264
     picture on, so after a video had played, every cache entry taken from
     the surface was empty and File Explorer opened as black holes. What
     core does not hold is now a region of the surface
     (`rdpgfx/regions.rs`): each picture's rectangles, less whatever core
     paints over them; a copy or a cache entry is taken from the buffer
     wherever it does not meet that region, and a picture that names the
     whole surface, as GNOME Remote Desktop's first does, loses the whole
     as before.
  3. **A bitmap could be painted before a picture sent ahead of it.** A
     bitmap is painted as it comes and an H.264 picture a decode and an
     animation frame later (21 ms a picture in the headless run, the
     server's frames 33 ms apart), so a video's last picture could land on
     what the server drew in its place. What a bitmap covers is now cut
     out of every picture still on its way (`rectsLess`, the decoders'
     `painted`). Within one message core hands bitmaps and pictures on as
     two lists, so their order inside a message is not kept; a frame is a
     consistent picture and Windows was not seen to overlap the two inside
     one.
  4. **The video's colours were BT.601's.** MS-RDPEGFX 3.3.8.3.1: the
     conversion "is based on full-range BT.709". Windows' sequence
     parameter set says full range and names no matrix
     (`colour_description_present_flag` 0), and Chrome 158 then takes
     JPEG's, BT.601: a green the server drew as (12, 182, 1) in a bitmap
     was (26, 214, 9) in the video beside it. **The first fix did nothing,
     and its check was wrong.** A `colorSpace` in the decoder's
     configuration (WebCodecs 7.6 says it overrides the stream's) was
     added and "verified" by a seam that had gone, which had gone because
     the whole area was video in that run: two video regions were compared
     with each other. The test suite, built the same evening
     (`docs/design/2026-11-17-the-test-suite.md`), held the page to
     FreeRDP's picture of a recording and still measured BT.601, exactly:
     FreeRDP's (252, 125, 238) drawn as (243, 105, 235). Chrome's software
     decoder keeps its own guess for a full-range stream over the
     configuration's. The fix that works is in core (`avc::sps`): the
     colour description is written into the stream's own parameter set.
     With it the page is FreeRDP's picture to within one level of luma
     and chroma over that recording's video. A hardware decoder was not
     measured.

  5. **Windows sets sound up only for a client that takes part in device
     redirection.** With `rdpsnd` named and the audio dynamic channels
     opened, no Server Audio Formats came, whatever played. FreeRDP names
     `rdpdr` whenever it names `rdpsnd` ("rdpsnd requires rdpdr to be
     registered", `client/common/cmdline.c`). Core now names `rdpdr` with
     sound and answers its initialization (MS-RDPEFS 1.3.1 and 3.2.5.1:
     the announce, the client's name, which is the fixed `remo`, the
     capabilities, and a device list of no devices), nothing more
     (`protocol/rdpdr.rs`). Then, on Windows 10, 11, Server 2019 and 2025,
     the formats come **once something plays**, and not before: a session
     on a silent desktop reads `Waiting for the remote desktop to set up
     sound` until the first sound, then PCM at 44.1 kHz. xrdp (its device
     redirection at version 1.12) and GNOME Remote Desktop take the
     channel and play as before. FreeRDP is sent AAC there; remo offers
     PCM and Opus, so Windows picks PCM.

  Checked after: the video playing, the browser closed, the Start menu
  and File Explorer opened, each drawn whole; testhost's own
  GNOME Remote Desktop through `tools/perf_session.py`'s scroll and
  typing; sound played on four Windows guests, on xrdp as a temporary
  account, and on both lab GNOME guests. Not checked: a hardware decoder,
  Use all screens against Windows, and AVC444, which no server at hand
  sent with a part of a surface.

- **SC-20. A page scrolled under a playing video on Windows was drawn
  wrong.** The maintainer, 2026-11-17, on Windows Server 2025 after SC-19:
  stale and misplaced blocks while a page with a video in it scrolled.
  Recorded the same evening as a scene of the test suite
  (`recordings/ws2025/scroll-video.rcap`, a page with a video that plays,
  scrolls down, up and to its bottom, standing still between) and replayed
  to the page against FreeRDP's whole client: 23 of its 43 holds failed.
  Two causes, each a finding of its own:

  1. **A copy out of a video's rectangle had nothing to copy** (19 holds,
     325,000 to 600,000 pixels each). A scroll is SurfaceToSurface copies
     and cache entries of the surface, and since SC-19 the video's
     rectangle was the page's to draw and no part of core's buffer, so a
     copy that took from it drew nothing and the page was not told to move
     what it had painted. Now a picture on a surface core paints is asked
     back: the page decodes it, copies the rectangle core names out of the
     decoded frame (`VideoFrame.copyTo` as RGBA) and hands it over, core
     puts it on the surface and draws it as a bitmap, and nothing more of
     the graphics channel is dispatched until it has
     (`docs/design/2026-11-17-a-video-among-the-desktop.md`). The same
     ends SC-19's third cause for such a surface: a frame's bitmaps and
     its picture are drawn in the server's order (2 holds of
     `video.rcap`, up to 520 pixels). A surface that is H.264 alone, as
     GNOME Remote Desktop's all are, is drawn by the page as before.
     Found on the way: Chrome 158 asked to copy from an odd corner of a
     4:2:0 picture copies from the even one before it and says nothing,
     where WebCodecs has it throw; core asks for even corners alone.
  2. **Core's Progressive decoder painted a region from its own tiles
     alone** (4 holds, 35,000 to 61,000 pixels, all before any H.264 had
     come). MS-RDPEGFX 2.2.4.2.1.5: the regions of one frame "can share
     the tiles defined in the tiles field of each entry. In this scenario,
     tiles are not repeated in successive RFX_PROGRESSIVE_REGION entries",
     and the frame is the graphics channel's, over as many streams as it
     has. Windows sends a playing video as two streams a frame, in two
     codec contexts: a row of tiles under rectangles that cover a corner
     of them, then the rest of the video, whose rectangles reach into
     those tiles and which carries none of them. That band kept the
     picture before, until the next frame that sent it whole. `make
     suite_decoders`, added for this, named the decoder and the stream:
     43 of the recording's 58 Progressive streams decoded otherwise than
     FreeRDP decodes them. Core now paints each region from its own tiles
     and from those decoded earlier in the frame where its rectangles
     reach them. The twelve captures of 2026-11-16 decode as before; none
     of them had a frame of two streams.

  After both: the three recordings at hand pass, 68 holds, each equal to
  FreeRDP's picture or within one level of luma and chroma of it, and
  every ClearCodec and Progressive stream of them decodes as FreeRDP's.
  Not checked: a hardware decoder, which may hold a picture until the
  next is fed (the design, 5); Use all screens against Windows; and the
  cost at 4K, 15 ms a picture for the copy alone, which the suite's third
  layer is to hold to the budget.

- **SC-35. A text that takes over four seconds to upload is pasted as
  nothing on GNOME Remote Desktop, and uploaded twice. The server's own
  deadline; worked round in remo 2026-11-24.** Found 2026-11-24 while
  measuring a paste of 2.5 MB against the sound on testhost's
  GNOME Remote Desktop 51.0: with the upload held to 10 Mbit/s the text,
  5.2 MB as CF_UNICODETEXT, takes 4.2 s, nothing was pasted, the browser
  sent the text twice, and the server logged `Possible protocol
  violation: Client did not send format data response (Timeout reached)`;
  at 20 Mbit/s, 2.1 s, it was whole. The server's side, read in its
  source: `MAX_WAIT_TIME_MS` is 4000 (`src/grd-clipboard-rdp.c`), set from
  its Format Data Request, and FreeRDP hands it an answer only once the
  last chunk is in, so it sees nothing of one still arriving and drops one
  that lands after the timer. It asks as the text is offered, and again
  when the application pastes, and both requests die. MS-RDPECLIP has no
  deadline for a Format Data Response and no way for a client to ask for
  time, so this is no fault of the client's by the specification, and the
  fix that removes it is the server's (not reported upstream; nothing
  public without the maintainer's word). Until then it means that Largest
  text's sizes cannot be pasted over an ordinary uplink: 2.5 MB needs more
  than 10 Mbit/s. remo's own share was to say nothing and upload twice.
  Worked round, the maintainer's choice of 2026-11-24 ("it must be clearly
  commented and documented why we are making this workaround"): the last
  chunk of a late text's answer is kept back until the application's own
  request is there to take it
  (`docs/design/2026-11-24-a-text-that-arrives-late.md`). Built and
  measured the same day (the design, 8): the same paste is whole and sent
  once with no cap, at 12, 10.4, 10 and 2 Mbit/s (21 s), the server's
  timeout logged at the last two; the lab's Fedora guest's own paste is
  whole at 10 Mbit/s too. Images, and a text or image offered with no
  paste behind it, the same day (the design, 10, 11 and 13): the server
  asks for a picture's PNG as it is offered and serves the paste from it,
  so a picture dies the same way, and is kept the same way.

- **SC-38. On a GNOME desktop reached remotely, a web page's animations
  do not run. GNOME's own doing; nothing of remo's.** The maintainer's
  question of 2026-11-25: a web dashboard in Chrome on testhost's
  desktop slid its cards open and shut with no animation, as under
  Chrome's energy saver, which was not on. Read off testhost (GNOME Shell
  51.1, GNOME Remote Desktop 51.0, xdg-desktop-portal-gnome 51.0, Chrome
  159 beta) and off the sources: GNOME Remote Desktop starts every session
  with `disable-animations` true (`src/grd-session.c`); GNOME Shell turns
  animations off while a remote access handle that says so exists
  (`_shouldEnableAnimations` in `js/ui/main.js`), and its
  `org.gnome.Shell.Introspect` then says `AnimationsEnabled` false, which
  it did; the settings portal says `org.gnome.desktop.interface
  enable-animations` false, which it did, while the person's own setting
  read `true`; a browser takes that as `prefers-reduced-motion: reduce`
  (not read inside the running browser), and the dashboard's own code
  skips its animation under that query. RDP gives a client no say in it.
  For whoever wants them back: Chrome has
  `--force-prefers-no-reduced-motion` (its opposite,
  `--force-prefers-reduced-motion`, was seen to work in a headless Chrome,
  which reports no reduced motion by itself, so this direction was not
  shown), and GNOME Shell has `--force-animations`, which brings back the
  desktop's own animations too, more picture to send for no gain. Said in
  the readme's Compatibility.

- **SC-39. GNOME Remote Desktop's microphone gives no sound for a whole
  recording, at some recording starts. A PipeWire race that its own
  stream setting walks into; nothing of remo's, and nothing a client can
  change. One setting on the server removes it, which testhost and the lab's
  guest have. Not reported upstream.** Found
  2026-12-04 with the `microphone` check
  (`docs/design/2026-12-03-camera-microphone-and-usb.md`) on the lab's
  Fedora guest, GNOME Remote Desktop 51.0 with PipeWire 1.6.11, WirePlumber
  0.5.19 and Firefox 160 as the guest's browser: 7 of 15 runs that morning
  heard silence while the microphone was shared, and 1 of 8 that afternoon.
  In the silent runs the page had sent the sound (Statistics' Devices:
  about 759 packets in 6 s, 1 or 2 of them silence, the level -6 to -8 dB),
  and GNOME Remote Desktop's own debug log is the log of a run that works:
  an `AUDIO_INPUT` channel, the client's version and formats, the Format
  Change, `Received Open Reply PDU, HRESULT: 0`, and no warning. A second
  listener on its source (`parec -d grd_remote_audio_source`) read the
  tones in runs that worked and nothing in silent ones, and as it linked
  GNOME Remote Desktop logged `PipeWire stream error: error get output
  format: No such file or directory` and tore its audio input down for the
  rest of the connection. The channel opened twice within milliseconds,
  which the first night's run took for the cause, is not it: such runs
  played the tones whole as often as not.

  **The cause, traced that afternoon** with PipeWire's debug logging on
  both its daemon and GNOME Remote Desktop, a silent start read line by
  line (the traces, the scripts and the counts are kept outside the tree).
  GNOME Remote Desktop makes its microphone source as a PipeWire stream
  with `node.suspend-on-idle = true` (`set_up_audio_source` in
  `src/grd-rdp-dvc-audio-input.c`, the same in 51.0 and on its master). A
  stream's node lives twice, in the PipeWire daemon and in the client that
  exports it, and both copies read that property. When the daemon sends the
  client a Pause, the client's copy goes idle and suspends itself, which
  clears the format of its two output ports. Normally the daemon suspends
  its own copy at the same moment and negotiates the formats again at the
  next start. Two orders of events leave the daemon's copy unsuspended:
  (1) a pause that comes while the node's Start has not been answered:
  PipeWire 1.6's `suspend_node()` returns at once because the node's state
  still reads suspended, and only a Pause goes out (mended on PipeWire's
  master by its commit [52b23384](https://gitlab.freedesktop.org/pipewire/pipewire/-/commit/52b23384e06b3c95613431b02c208e73664a1efe) of 2026-03-23, "impl-node: correctly
  synchronize suspend state with remote node", which is in no 1.6 release
  up to 1.6.12); (2) a pause followed by a start before the daemon has
  completed the idle state: the pending idle is cancelled, and the daemon's
  own suspend-on-idle with it (not mended by that commit: measured with
  it). After either, the node runs with no format on its output ports and
  gives nothing; the daemon still holds its ports as configured, so a
  recorder that connects then is refused with the error above, and
  GNOME Remote Desktop ends its audio input for the connection. What sets
  it off is a recording application that pauses and resumes its capture
  stream within milliseconds of starting it: Firefox does (6 ms after the
  stream starts, for 7 ms, in the traced start); `parec` does not, 0 silent
  of 16.

  **Nothing in remo changes it, and nothing in remo can see it.** It is
  settled before GNOME Remote Desktop opens `AUDIO_INPUT` (in the traced
  start the source was broken 276 ms before `Trying to open DVC`), or
  before its client's first answer has arrived; MS-RDPEAI carries no word
  back of what the server did with the sound; and the same silence was
  made with PipeWire's own tools alone, a `pw-cat` source with the property
  and a recorder that pauses and resumes: 8 silent of 81 under the logging,
  0 of 45 with the property off, no GNOME Remote Desktop and no RDP in it.

  **What removes it, measured**: a stream rule in the remote desktop's
  PipeWire client configuration that turns the property off for this one
  node, a file of any name ending `.conf` in `/etc/pipewire/client.conf.d/`,
  for every account, or in one account's own
  `~/.config/pipewire/client.conf.d/`:

  ```
  stream.rules = [
    {
      matches = [ { node.name = "grd_remote_audio_source" } ]
      actions = { update-props = { node.suspend-on-idle = false } }
    }
  ]
  ```

  With it in the account's own directory, recording starts by Firefox in
  running sessions: 0 silent of 48, where the guest as installed gave 4 of
  33 and lost the source in 1 of 3 sessions (under the debug logging, which
  slows both processes, 0 of 12 against 7 of 7); and the `microphone` check
  itself, a session a run: 0 silent of 12, against 1 of 8 the same hour
  without it. With it in `/etc/pipewire/client.conf.d/`, later that day: the
  `microphone` check 0 silent of 20, and in each of those sessions the
  source's own property, read off the session's PipeWire graph
  (`pw-dump`), was `false`, where the guest as installed says `true`. With
  the daemon on a libpipewire 1.6.11 carrying 52b23384 and no rule: 2 of 20
  under the logging, the source never lost. GNOME Remote Desktop closes its
  channel when its stream is paused, which a Pause alone gives, so it loses
  nothing by not asking to be suspended as well.

  **GNOME Remote Desktop reads the rule at each connection, so nothing is
  restarted for it.** A PipeWire client reads its configuration as it
  makes its context, and GNOME Remote Desktop makes one for a connection's
  microphone (`set_up_pipewire`, from `grd_rdp_dvc_audio_input_new`).
  Measured with the `reconnect` check, the file put in place while its
  session was running: the connection under way kept `true`, and the next
  connection to the same session, 3 s later, had `false`.

  **Where the rule is.** The readme's Compatibility gives it to whoever
  runs a GNOME Remote Desktop server. testhost and the lab's Fedora guest have
  it since 2026-12-04, one file both get from the lab's configuration as
  `/etc/pipewire/client.conf.d/50-remo-grd-microphone.conf`, whose
  comments say that it is this workaround, what was measured and when it
  can go: once GNOME Remote Desktop no longer sets the property on this
  stream, or the PipeWire a server runs keeps both copies of a node in
  step. On testhost the source's property read `true` before the file was
  there and `false` at the maintainer's next connection, their own reading
  that evening. The lab's guest was then rebuilt from its template
  (GNOME Remote Desktop 51.0, PipeWire 1.6.12 as testhost has, Firefox 161):
  the file was there from its first boot, the property `false` in each of
  12 sessions, and the tones whole in the 11 that recorded; in the first,
  a fresh desktop's first start, the guest's browser opened no microphone
  within the check's 30 s. That was the lab's own, found the same evening
  (the test suite's design, 30): GNOME Shell's welcome dialog lay over the
  stage at the account's first desktop, and Firefox gives a page without
  the focus no list of devices. The lab's runner records the dialog as
  shown before a desktop starts, and on the guest rebuilt once more the
  first check of all, this one, heard both tones.

  Not measured: a recording on testhost itself, whose GNOME Remote Desktop
  51.0 and PipeWire 1.6.12 have the same code; an application other than
  Firefox and `parec`; a busy desktop, as in a call, where both windows are
  wider; which of the two orders the silent starts without logging were.
  Not reported: a report to GNOME Remote Desktop (not to set the property
  on this stream) and a request to PipeWire to backport 52b23384 are
  drafted, and the maintainer's word on 2026-12-04 was not now
  (`ideas.md`). For a person on a server without the rule: a remote
  application that hears nothing while Devices says `In use by the remote
  desktop` is helped by disconnecting and connecting again, the source
  being the connection's; stopping and starting the recording there may
  only end it, since the next listener is what makes GNOME Remote Desktop
  shut its audio input.

- **SC-36. On Windows the sound breaks for seconds while a large text
  uploads slowly. Open.** Found 2026-11-24 with the check SC-35 brought
  (`live.py sound --paste-bytes 5200000 --up-kbit 10000`, Windows 11): the
  paste is whole after 4.6 s, and of the ten seconds' tone 6.5 s sounded,
  with gaps of 1.8 and 1.6 s; with no cap the tone is whole. The same with
  and without SC-35's workaround. Not measured further. What is known:
  `WebSocket.send` takes every slice of the text within a fraction of a
  second, so whatever else the browser sends meanwhile, a sound block's
  confirmation (MS-RDPEA 2.2.3.8) among it, crosses behind megabytes of
  text. GNOME Remote Desktop's tone is whole in the same check. A way to
  look at is in `ideas.md` (slices paced by what the socket still holds).
  Left as it is (2026-12-14, the maintainer's word): it shows only for a
  paste of megabytes over a slow upload.

- **SC-37. On xrdp a text that takes over about a second to upload is
  pasted as nothing. Open.** Found the same way, on Debian 13's xrdp
  0.10.1 with Firefox as the guest's browser: at 10 Mbit/s the guest's
  paste came after 1.28 s with 0 characters, where the text needed 4.2 s;
  with no cap a text of 4 MB is whole in 0.46 s. The same with and without
  SC-35's workaround. Whether the wait that gives up is xrdp's or the
  application's was not read. SC-35's way does not reach it as built: it
  keeps the last chunk only for a text four seconds late. Left as it is
  (2026-12-14, the maintainer's word), as SC-36.

- **SC-40. Windows drops presses sent just after it says a desktop's new
  size. Windows' own doing; the page waits it out on a touch screen.**
  Found 2026-12-08 with the page as a phone, as a pinch asked Windows 11
  for the same desktop at another scale
  (`docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md`, 3). The
  server answers a Display Control request with its ResetGraphics 30 to
  60 ms after it is asked and goes on changing to the new desktop. Of 37
  taps made as a desktop went from 1120 x 1498 at 175 % to 2240 x 2996 at
  350 %, 11 were never heard by the guest's browser, every one of them
  sent within 169 ms of the resize, where 8 others sent as early got
  through; none of the 18 sent later was lost, and none of 5 on the way
  back to 175 %. The page had sent each (Statistics' Input named its
  pixel). The server's first picture of the new desktop came 48 to 230 ms
  after the resize and marks nothing: taps sent as it came were among the
  lost. GNOME Remote Desktop 51 answers only once it has changed, 0.2 to
  0.4 s after it is asked, and lost none. So on a touch screen a finger's
  presses wait from a resize (`TOUCH_SETTLE_MS`): with a wait of 300 ms,
  24 taps of 24 were heard, and with the 400 ms the page has, 12 of 12. A
  mouse's press on a computer straight after a Desktop size is chosen goes
  as it comes and was not looked into.

- **SC-41. Ubuntu 24.04's GNOME takes the pixels of a desktop asked for
  and not its scale, and after a desktop asked back to a lower scale it
  reads a press at twice its coordinates. Its own doing. Open: on that
  server a phone's connection wants Use full resolution off.** Found the
  same evening the same way, on GNOME Remote Desktop 46.3. The guest's
  browser reads a ratio of 1 whatever scale the desktop is asked at (seen
  at SC-27, as xrdp's does), so a desktop asked for at 175 % is that many pixels with
  everything on it smaller, and at 350 % smaller still. And after the
  desktop was asked from 2240 x 2996 at 350 % back to 1120 x 1498 at
  175 %, which the server answered with that size, a tap the page sent at
  560, 426 of 1120 x 1498 was heard by the guest at 1119, 852: twice its
  coordinates, held to the desktop. 2 runs of 2; taps before the way back
  landed where they were sent. Not looked into: whether a change of size
  alone does it, and what in the server does. Nothing in RDP tells a
  client that a scale was not taken, so the page cannot turn its density
  off by itself; the Desktop size ? says when to.

- **SC-42. On a GNOME desktop reached remotely at 200 %, the pointer over
  an X11 application is half the size. GNOME's own doing, reported there;
  nothing of remo's. A change of the cursor size setting and back mends it
  for the session.** The maintainer's report of 2026-12-12: over Bambu
  Studio on testhost's desktop the pointer is "really tiny". That program
  is a Flatpak with the X11 socket alone, wxWidgets on GTK 3, so an X11
  client under Xwayland. Read off testhost without touching the session
  (Mutter 51.1, Xwayland 24.1.15, GNOME Remote Desktop 51.0, GTK 3.24.52
  and 4.24.2): the monitor is at scale 2 and X11 clients count in device
  pixels (an X screen of 3600 x 2018); XSETTINGS and the X resources say a
  cursor size of 48, and GTK 3 on X11 loads 48 x 48 there, inside the
  Flatpak too; and the cursor X itself showed over the window
  (XFixesGetCursorImage) was `default` at 24 x 24. Measured on the lab's
  Fedora guest, the same versions, through the page as it ships, by a
  harness written for the day over `tools/suite/live.py` and not kept in
  the tree, each run a fresh sign-in: at 200 % the pointer the page is
  sent over an X11 window that sets no cursor is 24 x 24, its arrow 13 x
  22 desktop pixels, where over a Wayland window it is 64 x 64 with an
  arrow of 26 x 44; the resize pointers of the X11 window's frame are 24 x
  24 as well, drawn 18 x 18 against the Wayland window's 38 x 37; at 100 %
  the two arrows are both 13 x 22, which is the control. An X11 window
  whose program sets its cursor (GTK 3, by name) has 48 x 48. With the X
  root window's cursor set at 48 by a program in the session, the content
  of a framed and of an undecorated X11 window both showed 48 x 48: a
  window that sets no cursor shows the root's. Read in Mutter 51.1
  (`src/x11/meta-x11-display.c`): Mutter defines the root's cursor at the
  cursor size times the scale X11 clients are given, when it makes the X11
  display and when the cursor size or theme setting changes, and not when
  that scale changes; that X is made before the connection's monitor has
  its scale is inferred, from two fresh sign-ins at 200 % that both had
  the root's at 24. GTK 4's X11 backend, which draws the frame
  (`mutter-x11-frames`), likewise keeps the cursor size it first worked
  out (`gdk/x11/gdkcursor-x11.c`). What a client gets is that image: the
  screen cast writes the cursor's own pixels and GNOME Remote Desktop
  changes their row and byte order alone (read: `meta-stream-source.c`,
  `grd-rdp-cursor-renderer.c`), and a monitor on that computer would show
  the same 24 device pixels (read). The page draws every pointer at the
  ratio its desktop was asked at (`PixelRatio::cursor_pair`), so this one
  12 CSS pixels wide, which is what it was sent. The remedy, measured in
  the lab: in the session, once connected, `gsettings set
  org.gnome.desktop.interface cursor-size 32` and then back to 24; X11
  pointers, the frame's included, are 48 x 48 from then on. By the source
  it holds until the session ends, Xwayland living as long, so it is
  needed once a sign-in, and again after a connection at another scale.
  On testhost a program in the desktop session does that by itself since
  2026-12-13, the deployment's own and not this tree's: it follows the
  scale Mutter gives X11 clients (`org.gnome.Mutter.X11`'s
  `UiScalingFactor` on the session bus) and, at its start and once after
  every change of it, sets the cursor size one higher for two seconds and
  puts back what was there. Measured on the lab's guest with it: one
  higher is enough, 24 to 25; ten seconds after a fresh sign-in at 200 %,
  nothing done by hand, X11 pointers are 48 x 48, the frame's included,
  where the same sign-in without it gave 24 x 24; after a connection at
  100 % they are 24 x 24 and at 200 % again 48 x 48; and the scale there
  goes to 1 whenever the client leaves, so every connection is a change
  and a reload. On testhost, by then on Mutter 51.2, whose X11 source is
  the same in this: the pointer over an X11 window's frame was 24 x 24
  before the program's start and 48 x 48 after.
  Reported to Mutter on 2026-11-24 by someone else, as issue 5239, "X11
  cursors are not reloaded when the Xwayland UI scaling factor changes",
  with merge request 5498 open: there the scale went down and the pointer
  was twice the size, the cause and the remedy the same. Not built: a
  pointer enlarged by the page. RDP says nothing of how large a pointer is
  meant to be, so the page would be guessing which ones are wrong, and
  would show another pointer than the server sent, enlarged from half the
  pixels.

- **SC-43. On a GNOME desktop reached remotely, the pointer over an X11
  application keeps the shape it came in with, most often a resize arrow.
  GNOME's own doing, reported there; nothing of remo's, and no setting
  found.** The same report: the pointer "switches to resize mousepointer
  even though im not in the corner". Measured on the lab's Fedora guest
  the same way, at 100 % and at 200 % alike. The zone in which a window's
  edge is taken is ordinary: 12 logical pixels outside an X11 frame's
  visible edge and 23 along it at a corner (GTK 4's `RESIZE_HANDLE_SIZE`
  and `RESIZE_HANDLE_CORNER_SIZE`, 12 and 24), 10 around a GTK 3 Wayland
  window. What is wrong is the pointer's image: over X11 windows the one
  the page is sent does not follow X's cursor. It changes only when the
  pointer comes onto an X11 window from the desktop or from a Wayland
  window, and is then the cursor X had where its pointer last was. Having
  come in through the frame's border, the page showed the resize arrow
  over the content and the title bar, through 5 s, 40 moves and a click,
  while X itself said `default` there; having come in at the content, it
  showed the plain arrow in the border while X said `e-resize`. Over a
  Wayland window the page followed every change, out and back, by the
  harness's next read, which is the control: the page shows the pointer
  updates it is sent. A hand's pointer crosses the border on its way in,
  so over a window that is not maximised the shape that stays is usually a
  resize arrow, and a program's own shapes, a text field's or a link's, do
  not show. Read, and not traced on the wire: Xwayland 24.1.15 holds a new
  cursor back while the frame callback of the one before is outstanding
  (`hw/xwayland/xwayland-cursor.c`) and sends the cursor it has when the
  pointer enters one of its surfaces, before the entry's own motion has
  chosen the new one (`xwayland-input.c`, `dix/events.c`); Mutter 51.1
  answers a cursor surface's frame callback only once the cursor was
  painted (`src/wayland/meta-wayland-cursor-surface.c`), and a virtual
  monitor cast with the cursor as metadata, which is what
  GNOME Remote Desktop's remote login asks for
  (`grd-rdp-layout-manager.c`), never paints it
  (`src/backends/meta-cursor-renderer.c`,
  `meta-stream-source-virtual.c`). Reported to Mutter on 2026-11-05 by
  someone else, as issue 5188, "X11 cursor stops updating while
  screencasting", from Mutter 50.5 on, as a regression from its merge
  request 5207, with the same reading of the two sources; open. A program
  run as a Wayland client is not affected; whether Bambu Studio can be was
  not tried.

- **SC-47. Windows reads the name of a shared folder a byte a character,
  where MS-RDPEFS has it as UTF-16.** 2.2.3.1 puts a drive's full name in
  DeviceData "as a null-terminated Unicode string", and 1.1 says "Unicode
  strings follow the UTF-16LE encoding scheme". Measured 2026-12-28 in the
  lab with a throwaway drive: `remo` in UTF-16 was `\\tsclient\r` and `r on
  remo` under This PC on Windows 11, and the same name in single bytes was
  whole on Windows 10, 11 and Server 2025. With no DeviceData and no DRIVE_CAPS_SET, which the
  specification allows, the name in PreferredDosName, at most seven ASCII
  characters, was whole on Windows 10 and Server 2025; with
  DRIVE_CAPS_SET and no DeviceData there was no folder on Server 2025.
  So remo names a folder in PreferredDosName alone, cut to seven characters
  (`docs/design/2026-12-28-a-folder-of-this-computers.md`).

- **SC-46. Windows drops a redirected drive at the first message of more
  than one chunk that carries CHANNEL_FLAG_SHOW_PROTOCOL, which
  MS-RDPBCGR 3.1.5.2.1 requires on it.** Measured 2026-12-28 on Windows 11
  and Server 2025, a run each way on each: the answer to the first 64 KiB
  read, in chunks of 1,600 bytes with the flag, ended the device (`The
  device is not connected`), and without the flag reads went on, in 1 MiB
  pieces. The clipboard's channel takes the flag on the same servers, and
  xrdp takes it on this one. Answers short enough for one chunk are no way
  round: Windows' `copy` then wrote files of the right length with other
  contents and reported success. Printing is not affected, since a
  client's answers to it are all under one chunk. **Decided 2026-12-28, the
  maintainer: the flag is left out on `rdpdr`, toward every server, as
  FreeRDP and IronRDP leave it out**, a stated departure on this channel
  alone (`docs/design/2026-12-28-a-folder-of-this-computers.md`, 3). With it
  out, 32 MiB files came whole on Windows 10 and 11, and 8 MiB on Server
  2025, by their SHA-256.

- **SC-44. On a GNOME desktop reached remotely, an X11 application whose
  window X holds outside its screen is drawn on the desktop and takes no
  clicks. Between GNOME and the position the application stored for its
  window; nothing of remo's. Taking the stored position out of the
  application's settings mended it.** The maintainer's report of
  2026-12-13: in SolidCraft on testhost's desktop "i cant click or control
  anything". That program (0.61.0, Rust on winit 0.30.13) runs as an X11
  client under Xwayland. Read off testhost without touching the session
  (Mutter 51.2, Xwayland 24.1.15; one monitor at scale 2, an X screen of
  3600 x 2018, the work area 3600 x 1922 from 0,0): the program's X
  window, 3600 x 1922, undecorated, a child of the root, was at root
  -4052,0 by X's own word, with that position in its `WM_NORMAL_HINTS` as
  the user's (`USPosition`), while the maintainer saw it over the whole
  work area; X's pointer (`XQueryPointer`) stood at x 0 over no window,
  through 8 s and through 30 s of the maintainer's use, y alone differing
  between the readings; the program's settings held that position as its
  window's; and the program ended and started again had the same window
  at the same place and the same dead clicks. With the stored position
  taken out by the maintainer and the program started again, the window
  was at root 0,0, maximised, with no position among its hints, X's
  pointer took 52 places over it in 6 s, each over that window, and
  clicks worked. Read: Xwayland 24.1.15 makes X's pointer from X's own
  place for the window, plus the place inside the surface times the scale
  (`hw/xwayland/xwayland-input.c`), and the X server holds its pointer
  inside the screen (`mi/mipointer.c`), so over a window X has left of 0
  every pointer event lands at x 0, where that window is not. Mutter 51.1
  and 51.2 tell X a window's position only when the place they give it
  differs from their own record of it, which for an ordinary window
  starts empty and is not read from X (`src/x11/window-x11.c`,
  `meta_window_x11_move_resize_internal`: `need_move_client`, then `CWX |
  CWY`). The program asks for the position it stored, unchecked: its fit
  of a restored window to the work area is compiled for Windows alone,
  winit hands the position on as the user's, and what it stores is X's
  word of where the window is. Inferred, and not reproduced: on testhost
  Mutter put the window at 0,0, the work area's corner there, which is
  where its empty record stood already, so X was never told and kept the
  -4052 the window was made at. Measured on the lab's Fedora guest (Mutter
  51.1), through the page as it ships, with a harness of the day and an
  X11 client written for it: there the work area starts under the top
  bar, at y 64, and a window asked for at -4052,0 was at 0,64 by X's word
  too and took 10 presses of 10, as SolidCraft itself did when started
  with that stored position, so the lab did not show testhost's start.
  What it did show: a window X holds left of 0 takes every press at one
  column (X at -3540: 10 presses of 10 across the shown window, all at
  window x 3540); a window that carries a stored negative position as its
  hint is sent off the screen by a connection of a phone's size and
  scale, Mutter then keeping 75 logical pixels of it on screen
  (`src/core/constraints.c`), and stays off at 200 % again, 3 runs of 3,
  and not without a stored position; and a change of scale leaves X's
  numbers for every window as they were (no ConfigureNotify, a window
  shown at half the place X says), after which the program stores X's
  stale place. How testhost's -4052 was first stored is not known. What
  put a stuck window right in the lab: maximising it (Super+Up), for as
  long as it stays maximised; a move by the keyboard (Alt+F7, one run);
  and the program's own Wayland backend (`SOLIDCRAFT_WAYLAND=1`), which
  has no X window, took presses before and after a phone's visit and
  stored no position. The program ended and started again was put right
  in the lab and was not on testhost. The page's part, measured: every
  press reached a window that X and Mutter place alike at the pixel it
  was made on. No report of this was found among Mutter's issues or the
  program's, by their titles, and none was made.

- **SC-45. GNOME Remote Desktop 51.1's system daemon aborts on an
  assertion when a rejoin, a connection with a routing token, is not taken
  by its handover daemon within 30 s. Its own doing, whatever the client
  does; nothing of remo's changes it. Reported as UP-48 of
  `2026-12-14-upstream-bugs.md`.** Seen on testhost on 2026-12-19 at
  17:59:54, with the GPU's driver failing: the page's watch ended the silent
  session, and its first retry, a rejoin, was never answered; 30 s after its
  connection the daemon died, `ERROR:../src/grd-rdp-server.c:592:
  on_connection_timed_out: assertion failed: (removed)`, SIGABRT, every
  handover daemon logging `[DaemonHandover] org.gnome.RemoteDesktop name
  vanished`, and the next sign-in was sent to a new GDM greeter, the
  restarted daemon no longer knowing the desktop's handover daemon. Read in
  51.1's source, which `main` still has: the throttler
  (`grd-throttler.c`) tracks every connection until the connection object
  is freed, and 30 s after it (`AUTHENTICATE_TIMEOUT_US`) signals
  `connection-timed-out` for any not marked authenticated, which only a
  session the server made itself ever is (`on_session_post_connect`);
  `on_connection_timed_out` then removes the connection from the server's
  `sessions` table and asserts it was there. A connection with a routing
  token never is: `on_routing_token_peeked` hands it to the system daemon
  (`on_incoming_redirected_connection`), which keeps a reference until the
  session's handover daemon calls `TakeClient`, and arms no timer of its own
  for it. So a rejoin that the handover daemon does not take within 30 s
  kills the system daemon; testhost's handover daemon was then blocked in
  GPU calls, the driver's firmware not answering for 45 s at a time. That
  remo's sign-in deadline is also 30 s was taken for the cause on
  2026-12-19 and is none: the client's close does not free the connection
  the daemon holds, so a deadline of any length meets the same abort, and
  remo's stays as it is (decided 2026-12-20). What would mend it is
  upstream's: the timeout handler leaving a connection it did not make, or
  the system daemon taking a routed connection out of the throttler or
  giving it a timeout of its own.

- **SC-34. A video on Windows stuttered where testhost's own desktop played
  it smooth. remo's in part; mended 2026-11-20.** Found by the maintainer:
  YouTube full screen on testhost's own desktop (GNOME Remote Desktop, H.264
  from its GPU) "almost lag free", and on Windows 11 and Server 2025 it
  "doesn't feel smooth at all". Measured on Server 2025 with the suite's
  new `fullvideo` scene, the stage's video filling 1920 x 1080: Windows
  sends 32 frames a second at most, its own cap (Microsoft documents a
  default of 30 for remote sessions, raised by `DWMFRAMEINTERVAL`; every
  Windows recording of the round tops out at 32 or 33, GNOME Remote Desktop's
  at 59); it sends the first 4.5 s of a video as Progressive tiles at 3.4 MB
  a second and then the video's rectangle as AVC420 at 1.8 MB a second, and
  it paces itself by the page's acknowledgements, so a page that cannot keep
  up gets fewer frames. remo's part: every AVC420 picture on the desktop's
  surface was read back into core (SC-20), about 17 ms of the page's main
  thread a 1920 x 1080 picture, so with Chrome's CPU throttled four times
  the page took 13 pictures a second of Windows' 30, its main thread 93 %
  busy, where GNOME Remote Desktop's pictures cost it nearly nothing. Such
  a picture is now kept by the page, drawn at a step core puts among the
  frame's bitmaps, and read only where a copy, a cache entry or a
  ClearCodec stream takes from it
  (`docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md`).
  Measured after, on the same scene: replayed at the server's pace, an
  AVC420 picture of 1920 x 1080 costs the page's main thread about 2.6 ms
  where it cost 20 (`replay.py cost`, added for this); live, the page takes
  Windows' 32 pictures a second at testhost's speed and with Chrome's CPU
  throttled four times, where it took 30 and 13, its main thread 40 % busy
  throttled where it was 93. Most of what is left of that 40 % is TLS:
  Windows Server 2025 chooses TLS_AES_256_GCM_SHA384 whatever the browser
  offers first, which ring decrypts in software on wasm32, five to seven
  times slower than ChaCha20 (S3 of `docs/design/2026-10-09-browser-tls.md`),
  where the replay's server takes the browser's ChaCha20. The suite holds
  it as before: every recording's pictures to FreeRDP's at every hold (`make
  suite_replay`, 25 of 25), every picture of the 14 with no H.264 a frame
  of FreeRDP's (`make suite_motion`), and the page's delay within the
  budget (`make suite_lag`, 13 of 14, the Windows recordings with video a
  few milliseconds quicker at the 95th percentile than on 2026-11-18;
  `fullvideo` fails it in its tile seconds, before and after); the canvas
  at rest is Server 2025's own screenshot within the bounds (`live.py
  shot`).
  Not remo's, each a step of its own (the design, 8): Windows' 30 a second,
  at which a 24 fps video shows every fourth frame twice (at 60, Server
  2025 with `DWMFRAMEINTERVAL` 15, the page took 63 to 65 pictures a second
  live, 50 to 61 throttled; the lab's Windows guests have it since, and the
  readme says how); the tiles first;
  and the tiles' decoding on the page's main thread, which they fill at
  1920 x 1080 (`Progressive::blocks` alone 35 to 40 % of it). That decoding
  was made faster the same day
  (`docs/design/2026-11-20-tiles-in-time-on-windows.md`): with both, `make
  suite_lag` puts `fullvideo` at 92.9 to 103.8 ms at 95 in 100 and the
  scene at 60 frames a second at 98.4 to 104.0, over three runs each, where
  they were at 989 and 1,455: at the budget, five runs of nine within it.
  The TLS that was most of what was left is the browser's own AES-GCM since
  the same day (`docs/design/2026-11-20-records-decrypted-by-the-browser.md`):
  on the recording at 60 frames a second, replayed under AES-256-GCM as
  Windows takes it, ring's AES-GCM went from 1.6 to 1.7 s of the page's main
  thread a run to 12 to 26 ms, and the video's seconds from 133 to 175 ms
  busy a second to 98 and 108, about what they cost under ChaCha20 (92);
  live against Server 2025 at 60 frames a second, from 218 to 227 ms busy a
  second to 155 and 157, at 63 and 64 pictures.

- **SC-33. The pointer vanished over every text field on Windows. remo's;
  mended 2026-11-19.** Found by the maintainer on Windows 11, in Edge: over
  the address bar and YouTube's search field the pointer was gone, and
  came back away from them. Reproduced on Windows Server 2025 over a
  Notepad, where the page's cursor was 32 x 32 with not one opaque pixel,
  and recorded there: Windows sends its text cursor as a 24 bpp pointer
  whose AND mask leaves out every pixel and whose XOR mask is white at 26
  of them, a stem of one pixel and its serifs, which Windows' cursors read
  as the screen inverted (Win32's CreateCursor). Core read a 24 bpp pointer,
  and one of 32 bpp with no alpha, by its AND bit alone, so the whole
  cursor was transparent. No browser cursor can invert, so such a pixel is
  now drawn black, and every transparent pixel touching one white: an
  I-beam that shows on a light field and a dark one, 90 pixels where there
  were none. 1 bpp's inverting pixel, black alone until then, takes the
  same outline, since black alone vanishes on a dark field. FreeRDP draws
  such a pixel as a checkerboard of black and white
  (`freerdp_image_inverted_pointer_color` in 3.33.1's
  `libfreerdp/codec/color.c`), a grey dotted line at one pixel's width,
  which was not followed; it also draws any other colour under the AND bit
  1 opaque, which core keeps transparent, no server having been seen to
  send one. Every other pointer in the suite's recordings, each with an
  alpha channel, converts as before.

- **SC-32. A server that confirms the 8.0 graphics set alone sent its
  screen in RemoteFX, which core does not decode. remo's; mended
  2026-11-19.** Found reading which servers send the codecs core does not
  decode: the client advertised the 8.0 set (MS-RDPEGFX 2.2.3.1) with
  RDPGFX_CAPS_FLAG_THINCLIENT, which besides a 16 MB cache says "the
  RemoteFX Codec ... MUST be used in place of the RemoteFX Progressive
  Codec". Every server of the round confirms a 10.x set, so none ever read
  it; a server whose newest set is 8.0 would. Measured with a throwaway
  client that advertised the 8.0 set alone to Windows Server 2025: under
  THINCLIENT it confirmed 8.0 and sent the whole 1280 x 800 screen in
  RemoteFX (0x0003), which the page leaves empty; under SMALL_CACHE it sent
  37 ClearCodec and 3 Progressive streams, each decoded as FreeRDP decodes
  it. FreeRDP's client advertises SMALL_CACHE there unless told it is a
  thin client. The 8.0 set now carries SMALL_CACHE; the cache's bound,
  16 MB, is the same under either.

- **SC-31. A dark pixel at a Progressive tile's last place was drawn light
  where its neighbours are light. xrdp's encoder's; mended in remo
  2026-11-19, the maintainer's ask.** Found by the test suite's guest
  screenshot check, 2026-11-19 (the design, 29): on xrdp, the stage's
  `picture` scene's diagonal lines of one pixel pass through three tiles'
  bottom-right pixel, at (127, 319), (319, 319) and (511, 319), and at all
  three the page drew white where the guest's own screen (XGetImage of
  xorgxrdp's root) had black, the pixels beside each within a level; no
  other of the 240 tile corners on screen differed by more than 8 levels,
  and those three are the corners where the scene's patterns put a dark
  pixel among light ones. xrdp's tiles are simple tiles under
  RFX_DWT_REDUCE_EXTRAPOLATE (MS-RDPEGFX 2.2.4.2.1.5), whose first level
  extrapolates a 65th sample from the last two of each line (3.2.8.1.2.2:
  "It is possible for the extrapolated 65th coefficient to lie outside of
  the normal pixel range"). Where both dimensions' extrapolated samples
  meet, the first level's low band holds 4 x(63, 63) - 2 x(62, 63) -
  2 x(63, 62) + x(62, 62): nine times the largest sample at most, where
  every other value of the transform is within 6.6 times it (the sums of
  its weights). A decoder holds samples at 32 times a pixel's level
  (-4,096 to 4,064), so black at the corner, white beside it and black
  diagonally in is -36,736, past what 16 bits hold.

  The cause is xrdp's encoder, measured: librfxcodec's
  `rfxencode_dwt_rem.c` keeps the 65th sample (`x2n2 = 2 * x2n1 - x2n`)
  and the first level's low band in `sint16`, and at the three tiles the
  corner came coded as +28,832, which is -36,704 wrapped by 65,536 (read
  off core's inverse transform as it decoded the recorded stream). That
  value fits 16 bits, so no decoder's arithmetic lost anything: core and
  FreeRDP decoded each of the scene's 327 streams alike (`make
  suite_decoders`), and both drew the corner white. The first reading of
  this entry, that the decoders' own 16 bits wrapped it, was half of it:
  that happens too, but to a corner an encoder computes whole, which the
  specification's forward transform, then core's inverse, showed in core's
  own tests at the codec's whole range.

  Mended for both (`inverse_extrapolated` in `progressive/dwt.rs`), the
  rest of the transform kept as it was, in 16 bits and in its vector
  loops: the low band's last coefficient goes from each level to the next
  in 32 bits, and what is made from half of it is made from the whole (an
  encoder's corner past 16 bits); and the first level's last low row's
  last sample, half its sample before and the corner, is known only
  modulo 2^15 where the corner was wrapped, and is taken as the one of its
  values 32,768 apart that lies within 16,384 of zero, as every sample of
  that row, 2 x(63, x) - x(62, x), does (an encoder's 16 bits, xrdp's).
  Held by core's tests: the specification's forward transform at +-3,200
  and at the whole range, each encoder, as coded and as xrdp quantizes,
  gives every sample back; and the transform is FreeRDP's written a
  sample at a time everywhere else, a tile differing only in the last
  three samples of its last column, and only where the corner passes 16
  bits or was wrapped. On the recordings, every stream of every capture
  decodes as FreeRDP decodes it but four of xrdp's `picture` scene, those
  tiles; the suite's two oracles run Fedora's FreeRDP rebuilt with the same
  change (`tools/freerdp/remo-sc31.patch`), so they hold remo to FreeRDP
  value for value everywhere else. The check passes on xrdp: worst pixel
  40 where it was 255, no fault. The cost: the transform alone, timed
  against the one before over the same coefficients, 4,630 ns before and
  4,666 after, 36 ns more (0.8 %), which is 28 us of a 1280 x 800 frame of
  260 tiles, 0.2 to 0.4 % of decoding it; and `cargo bench -p remo-core
  --bench gfx_codecs`, the baseline's binary and the change's alternated
  five times each on the same cores, a frame of Reduce-Extrapolate tiles
  7.62 ms before and 7.72 after with no coefficients, 9.22 and 9.29 at 40
  bytes a component, 18.07 and 17.97 scrolled, and of ordinary ones, which
  the change does not touch, 10.16 and 10.09: within the runs' own spread.

  Two more things read on the way. FreeRDP 3.33.1 clamps a sum past 16
  bits in this transform (`clampi16` in `progressive.c`) where core wraps
  it, as both do in the ordinary one; no sum of a picture's coefficients
  but the corner passes them. And Windows' corners were all within a
  level, but no dark corner on light lay in what Windows coded lossily, so
  whether Microsoft's encoder keeps the corner whole is not known.

- **SC-30. Files a client copies to Windows are read back by name and size
  alone, and Edge pastes none of them into a page. Not remo's.** The test
  suite's `files` check, 2026-11-19, on Windows 10, 11, Server 2016, 2019
  and 2025: two files dropped on the page are offered and Windows pulls
  every byte of them (Statistics' 1.5 MiB out), and the clipboard in the
  account's session offers them as RDP's virtual files: a
  FileGroupDescriptorW that names both with their sizes exactly, read over
  OLE in the session (the lab's `scripts/lab_read_files.ps1`), and no
  FileContents among its formats, which asked for by index in either
  storage is refused (DV_E_FORMATETC); a plain list of paths
  (`Get-Clipboard -Format FileDropList`) is none, and the shell's Paste
  from a hidden task brought nothing. Edge's paste into the scene's field
  held no type at all. On xrdp and both GNOME guests the same files are
  read back off the session's clipboard byte for byte. So on Windows the
  check holds the guest's names and sizes and the page's sending every
  byte, and says the content was not read back; the other way, files
  copied in a Windows session arrive byte for byte.

- **SC-29. xrdp hands the guest a picture from the client as image/bmp
  alone, which Firefox does not paste. Not remo's.** The test suite's
  `images` check, 2026-11-19: remo offered the picture as PNG, CF_DIBV5
  and CF_DIB; xrdp asked for CF_DIB twice and was given it (24,616 bytes
  each time); the X clipboard in the session then offered TARGETS,
  TIMESTAMP, MULTIPLE and image/bmp alone (read over libX11 in the
  session, the guest having no xclip), and the paste event of Firefox 153
  ESR held no type at all. A picture Firefox copies itself offers 15
  targets, image/png first. The check is told (`live.py images
  --guest-reads-no-bmp`, which the lab's script passes for xrdp) and holds
  the page to sending the picture and the guest's paste to coming empty;
  the other way, xrdp's picture arrives pixel for pixel since SC-28.

- **SC-28. xrdp lists CF_DIBV5 for a picture copied in its session and
  fails a request for it. remo's to answer; fixed 2026-11-19.** The
  `images` check: for a picture Firefox copied, xrdp's Format List named
  [49156, 3, 8, 17], CF_DIB and CF_DIBV5 among them, and it answered
  remo's request for CF_DIBV5, the format remo prefers after PNG, with
  CB_RESPONSE_FAIL, upon which remo gave up and the page said the remote
  copy could not be read. A client may ask again after a failed request
  (MS-RDPECLIP 2.2.5.2), so core now asks for the list's next image format
  in its order after a failed one, and never for the text in a picture's
  place (D3 of `docs/design/2026-10-17-clipboard-images.md`); xrdp serves
  CF_DIB, and the picture arrives pixel for pixel.

- **SC-27. GNOME on Fedora at 150 % reads a press up to two pixels off, up
  and to the left. Not remo's.** The test suite's `input` check at a ratio
  of 1.5, 2026-11-19: of ten presses, Firefox in the guest said six one or
  two pixels left of or above where they were made ((1919, 1199) as (1917,
  1198), (481, 900) as (480, 900)), and drew the scene's mark there, which
  the page then showed exactly where the guest drew it. The same page and
  harness at the same ratio land every press on its pixel on Windows 10,
  11, Server 2016, 2019 and 2025 by the guest's own word, and remo sends a
  server the desktop's pixel whatever the server, so the place is lost in
  the guest: GNOME's fractional scaling, which only Fedora's GNOME uses
  here (Ubuntu's and xrdp's showed the scene at a ratio of 1), and Firefox's
  reading of the pointer. No one rounding rule fits the ten. The check is
  told (`live.py input --pointer-within 2`, which the lab's script passes
  for the GNOME guests at a scale that is not a whole number) and holds the
  guest's word to within two pixels and the page's mark to where the guest
  said, exactly.

- **SC-26. Edge on Windows sizes a full-screen window in whole CSS pixels:
  at 150 % a desktop that is a part of one short has a window a pixel past
  it. Not remo's.** The test suite's `sizes` check at a ratio of 1.5,
  2026-11-19: remo asked for 1980 x 1250 (Fit to browser window), the
  server gave it, and the page's canvas and the browser's screen were that
  size to the pixel; the stage in the guest's Edge, measuring itself with
  ResizeObserver's devicePixelContentBoxSize, said 1980 x 1251, its
  innerHeight 834 where 1250 / 1.5 is 833 1/3. So the window reaches a row
  past the screen, which cuts it off. Seen on Windows 10, 11, Server 2016,
  2019 and 2025, and likewise at 1.25 for 1800 x 1124 (1125). The check is
  told (`live.py sizes --whole-css-pixels`, which the lab's script passes
  for its Windows guests) and holds the guest's window to the desktop
  rounded up so, and the scene to what it drew for that window, cut to
  the desktop. The stage measured itself by `innerWidth` times the ratio
  until then, which put the same row in its own drawing; it measures in
  device pixels since.

- **SC-25. A frame spread over several messages was shown in part.
  remo's; fixed 2026-11-18.** The test suite's motion check (the suite's
  design, 24) replays a recording at its own pace and reads the page's
  whole canvas at every animation frame. On Windows Server 2016's scrolled
  page, 273 of the 802 pictures the page showed were no frame's end of
  FreeRDP's: each was, pixel for pixel, the frame before it or the frame
  after it, a frame drawn in part, up a median 17 ms and at most 42 ms, so
  half of them across a display refresh, part of the page at its new place
  and part at its old. xrdp and both gnome-remote-desktops showed none
  (why their frames reached the page whole was not measured). Core handed on what it painted as each
  message was read, frame open or not, and the page drew it as it came;
  MS-RDPEGFX 3.3.5.12 copies a frame's surfaces to "the end-user visible
  output bitmap" (3.3.1.7) once its END_FRAME is decoded, which is what
  FreeRDP does. Core now holds what an open frame paints and hands it on
  with the frame's end (`docs/design/2026-11-18-a-frame-shown-whole.md`),
  and Server 2016's scroll shows only whole frames, 0 of 521.

- **SC-24. Text with characters beyond ASCII, pasted into GNOME from any
  RDP client, arrives as `\u` escapes. Not remo's.** The test suite's
  clipboard check, 2026-11-18, on both GNOME guests: `åäö ÅÄÖ ü ß € 漢字 🦀
  éè ñ` arrived in the guest's browser as `\u00e5\u00e4\u00f6 …`, the emoji
  as its two UTF-16 halves `\ud83e\udd80`, and a C1 control and a bidi
  override likewise, the ASCII controls raw; Windows 10, 11, Server 2016,
  2019 and 2025 and xrdp got the same offer from the same page whole. Read
  in the guest's session through Xwayland, GNOME's clipboard itself holds
  the escaped text under `text/plain;charset=utf-8` and `UTF8_STRING`.
  GNOME Remote Desktop (46.3 and 51.0) turns a client's CF_UNICODETEXT
  into those types through WinPR's clipboard conversion to `text/plain`
  (`convert_client_content_for_server` in `grd-clipboard-rdp.c`), and
  FreeRDP 3.32.2 made WinPR's `text/plain` "ASCII with \u escapes for all
  other characters" off Windows (`winpr_utf8ToUtfEscapedString` in
  `winpr/libwinpr/clipboard/synthetic.c`, first in 3.32.2, not in 3.32.1;
  3.33.1 keeps it and says so in a comment). Fedora 45 and Ubuntu 24.04
  both ship 3.32.2 or later now, testhost since 2026-10-14. The other way,
  GNOME to the client, is unaffected.

  Nothing in remo to change: the page offers CF_UNICODETEXT as MS-RDPECLIP
  has it, and any client's paste is escaped the same way. The fix is
  upstream's, in GNOME Remote Desktop asking WinPR for its UTF-8 types or
  in FreeRDP; not reported there yet (the maintainer's to decide). The
  clipboard check fails on both GNOME guests by these two texts until it
  is fixed.

- **SC-23. Pastes of new copies 15 ms apart paste the copy before on
  Windows, at no person's pace. Not a fault of remo's.** The first run of
  the clipboard check pasted its six texts within 100 ms on Server 2025,
  and the guest got the first text for every paste: Windows asked the page
  for the first offer's text and for no later one. Holding the paste
  chord's keys until the server answered each offer (MS-RDPECLIP 2.2.3.2)
  changed nothing, so Windows answers before its clipboard has taken the
  offer. With a person's pause of 1.5 s between pastes the page as it was
  passes on every Windows guest, Windows asking for each offer's text as
  it is pasted, so the page keeps its order (the offer, then the chord) and
  the check pastes at that pace.

- **SC-21. An xrdp desktop's last column and row take no pointer, and a
  browser there reads the arrow keys' places wrong. Neither is remo's.**
  The test suite's input check, 2026-11-18, its first run on xrdp
  (`docs/design/2026-11-17-the-test-suite.md`, 18): of ten presses, the
  three at the desktop's far edges landed one pixel short, and the four
  arrow keys came with other keys' codes.

  1. **The pointer.** Presses at x = 1276, 1277 and 1278 of a desktop
     1280 wide landed on their own pixel, and one at 1279 on 1278; the
     same at the bottom, 799 landing on 798. remo sends the position it
     was pressed at (the same check is exact at every edge on Windows
     10, 11, Server 2025 and both GNOME guests). xorgxrdp bounds every
     move itself, `rdpInputMouse` in `xrdpmouse/rdpMouse.c`: "without
     the minus 2, strange things happen when dragging past the width or
     height", `l_bound_by(param1, 0, dev->width - 2)` and the same for
     the height. So a click on the last column or row of an xrdp desktop
     lands one pixel in, from any client. The check is told
     (`--far-edge 1`) and holds a press there to the pixel xrdp gives.
  2. **The keys.** For the four arrows the guest's Firefox said
     `KeyboardEvent.code` `Convert`, `NonConvert`, an empty code and
     `NumpadEnter`, and `key` `ArrowLeft`, `ArrowRight`, `ArrowUp` and
     `ArrowDown`. xrdp's X server numbers its keys as XFree86 did
     (`setxkbmap -query`: rules `base`, model `pc104`), where the arrows
     are 100, 102, 98 and 104, and Firefox reads a key's place off the
     number as evdev has it. The keys themselves arrive as pressed: an
     application goes by the name, and the eleven other keys of the
     check have the right code too. The check is told (`--key-names`)
     and holds each key by its name there.

  Nothing to change in remo. A page in the guest that goes by `code`
  (a game, a remote desktop inside the remote desktop) gets the wrong
  arrows from Firefox on xrdp, with any client.

- **SC-22. The page did not keep up with a whole screen of Progressive
  at 30 pictures a second, which is what xrdp and a GNOME Remote Desktop
  without a hardware encoder send while a page scrolls.** Fixed the same
  day (below). The test
  suite's lag check, 2026-11-18, on the scene of a page with a video
  that plays and is scrolled, recorded on the lab's three Linux guests
  (none sends H.264; each sends Progressive's simple tiles, MS-RDPEGFX
  2.2.4.2.1.5.3):

  | | xrdp | GNOME, Fedora | GNOME, Ubuntu |
  |---|---|---|---|
  | What the server sent | 63 MB | 105 MB, 978 frames, 120,750 tiles | 129 MB |
  | Counts of the clock | 449 | 828 | 813 |
  | Shown after, median | 25.8 ms | 22.9 ms | 19.1 ms |
  | 95 in 100 | 76.9 ms | 1,635.5 ms | 1,310.6 ms |
  | At most | 120.0 ms | 1,744.3 ms | 1,463.7 ms |
  | Over the 100 ms budget | 8 | 353 | 282, and 4 never shown |

  On GNOME the delay is 17 to 19 ms at the median, 62 at most, for the
  ten seconds the video alone plays, and grows from the first scrolled
  picture: every picture is then the whole screen, 260 tiles, the page
  takes longer over each than the server took to send it, and the delay
  reaches 1.7 s before the scene rests and the page catches up. The
  picture itself is right throughout: all 32 holds of each recording
  equal FreeRDP's.

  Measured besides: core's own run of Fedora's recording, natively, in a
  release build, takes 11.0 s for the scene's 27.5 s (xrdp's 6.8 s): 91
  µs a tile, 24 ms for a whole screen, against the 33 ms a picture has
  at 30 a second, before the same code runs as wasm and the page paints
  what it decoded.

  The benchmark there is for it (`cargo bench -p remo-core --bench
  gfx_codecs`, a 1280 x 800 screen as 260 simple tiles through the
  graphics handler) says where most of it goes: 17.2 ms with the bytes a
  real tile has, and 15.5 ms with no coefficients at all, so nine tenths
  is the inverse transform, the colour conversion and the painting, and
  a tenth the entropy decoding.

  Not measured: which of those three (the profiler is refused to a user
  on testhost by its SELinux policy); the wasm's own time a tile, and the
  page's for painting 260 bitmaps a picture; and what a person sees on
  the live server. A replay sends what the server sent the recorder at
  the pace it sent it, whatever the page acknowledges, where
  GNOME Remote Desktop paces by acknowledgements and sends a slower
  client fewer pictures: there the delay is bounded by its window and
  the cost is pictures not sent. Either is a page slower than it should
  be. A GNOME Remote Desktop with a hardware encoder sends H.264, which
  the browser decodes, and is not affected: the maintainer's own is so.

  **Fixed** (`docs/design/2026-11-18-a-screen-of-tiles-in-time.md`).
  The lag check's `--profile`, added for this, sampled the page's main
  thread on Fedora's recording: 21 s busy in a scene of 27.5, 7.3 s of it
  in the inverse transform, 7.9 s in the rest of a tile's decoding and
  2.1 s in the page taking a bitmap a tile. Three changes: the two
  inverse transforms go a row of the tile at a time in 16 bits, value
  for value what they were; the bundle is built with wasm's 128-bit
  vector instructions, without which the first change is nothing in a
  browser (measured); and a stream's tiles are handed to the page as the
  rectangles they make together, a scrolled screen one bitmap where it
  was 260. After them, the same recordings, median / 95 in 100 / most:

  | | xrdp | GNOME, Fedora | GNOME, Ubuntu |
  |---|---|---|---|
  | Shown after | 21.1 / 23.9 / 42.8 ms | 19.8 / 24.6 / 47.2 ms | 18.3 / 31.9 / 67.2 ms |
  | Over the 100 ms budget | 0 of 449 | 0 of 828 | 0 of 813 |

  The benchmark's scrolled screen: 25.8 ms to 18.5 natively. The three
  Windows recordings pass as before, a little sooner (95 in 100 at 20 to
  22 ms where it was 25 to 37). Every recorded stream still decodes as
  FreeRDP decodes it, and every hold of every recording is still
  FreeRDP's picture.

  What it asks: a browser with wasm's vector instructions (Chrome 91,
  Firefox 89, Safari 16.4), which every browser the page otherwise runs
  in has. What is left: entropy decoding is now the largest part and
  serial by nature, a whole screen of tiles still takes about 30 ms of
  the 33 a thread has on the machine measured, so a slower machine falls
  behind where the server does not pace; and the live server is still
  not measured.

- **SC-18. xrdp reports no round trip, and neither did Windows; what the
  page builds on it stays blank there.** The maintainer, 2026-11-17, on
  xrdp: no round trip and no count of pictures. The round trip is the
  server's own measurement (MS-RDPBCGR 2.2.14: its RTT Measure Request,
  the client's response, and its Network Characteristics Result), so a
  client has it only from a server that measures. Counted 2026-11-17 in
  the page at `?log=trace`, one session each of 49 to 58 s with a few
  pointer moves and keys:

  | | XRDP | GRD-SW | W11 |
  |---|---|---|---|
  | Message channel in the login | None | Yes | Yes |
  | RTT Measure Requests | 0 | 131 | 0 |
  | Network Characteristics Results | 0 | 37 | 0 |
  | Bandwidth measurements begun | 0 | 7 | 8 |
  | Statistics' Connection | `Not measured yet` | `Local (2 ms)` | `Not measured yet` |

  Server 2019 read `Not measured yet` too, after 35 s at `?log=debug`,
  where the requests are not written. So on xrdp, and on Windows as remo
  asks it, for the whole session: the bar's signal has no bar lit and
  says it is not measured; Monitor's Round trip has no point; Typing's
  Automatic never leaves as you type, since it switches on a reported
  round trip; and a connection gone silent is neither greyed, but at
  the browser's own `offline`, nor ended as lost by the page's watch,
  which arms on the server's requests, so a dead connection waits for
  the browser's own close.

  **Windows measured a round trip for FreeRDP and not for remo: remo
  sent no Client Multitransport Channel Data** (the spike of 2026-11-17,
  the maintainer's ask, and its sequel the same day; fixed, below). Declaring `CONNECTION_TYPE_AUTODETECT` (0x07,
  MS-RDPBCGR 2.2.1.3.2) where remo says LAN (0x06) made each Windows
  guest measure bandwidth more often and send more, and none asked for
  a round trip, one session of 50 s each at `?log=trace`:

  | | W11 | WS2019 | WS2025 | W10 |
  |---|---|---|---|---|
  | Bandwidth measurements, LAN | 10 | 7 | 15 | 30 |
  | Bandwidth measurements, auto-detect | 134 | 45 | 47 | 82 |
  | Received, LAN | 56.0 KiB | 35.0 KiB | 99.3 KiB | 430.1 KiB |
  | Received, auto-detect | 590.0 KiB | 218.9 KiB | 255.3 KiB | 364.6 KiB |
  | RTT Measure Requests, either | 0 | 0 | 0 | 0 |
  | Network Characteristics Results, either | 0 | 0 | 0 | 0 |

  The same W11 guest asks FreeRDP 3.33.1 (the lab's control client,
  `/network:lan`, 40 s) for a round trip and reports one, in every form
  tried:

  | FreeRDP | Bandwidth measurements | RTT Measure Requests | Network Characteristics Results |
  |---|---|---|---|
  | `/network:lan` | 38 | 21 | 7 |
  | `/network:auto` (45 s) | 29 | 153 | 16 |
  | `-multitransport` | 36 | 12 | 5 |
  | `-heartbeat` | 40 | 23 | 7 |
  | `-gfx` | 41 | 23 | 6 |
  | `-multitransport -heartbeat` | 31 | 19 | 7 |

  Its first result came after four bandwidth results, before any RTT
  Measure Request. Core's native client (`make live_capture`, 30 s, no
  browser and no proxy) gets what the page gets, 17 bandwidth
  measurements and nothing else, so the difference is in what core
  sends, not in the browser's path. Ruled out, each by a native run of
  20 s or a browser run of 50 s that changed nothing: the connection
  type; a Bandwidth Measure Results as FreeRDP writes it (the Stop's own
  10 bytes counted, which makes the first burst 3226 bytes in both
  clients where core says 3216, and a `timeDelta` of 0, which FreeRDP
  sends for a burst inside a millisecond where core sends 1);
  FreeRDP's other early capability flags (strong asymmetric keys,
  monitor layout PDU, dynamic time zone, heartbeat). Read and found the
  same in both: the response's header, type and security flag, the MCS
  request it goes in, and the message channel joined.

  The cause, from FreeRDP's own record of a session (`/dump:record`,
  kept outside the tree and deleted, since it holds the sign-in): its
  Client Info is followed by 12 bytes on the message channel, the answer
  to an Initiate Multitransport Request (MS-RDPBCGR 2.2.15), and its GCC
  client data always ends in Client Multitransport Channel Data
  (2.2.1.3.8), with no flags when its multitransport is off, where core
  sent none. With that block and no flags core's native client was
  asked at once (20 s: 4 requests, 4 results), and so were the other
  three guests (25 s: WS2019 2 and 2, WS2025 2 and 2, W10 7 and 5); no
  Initiate Multitransport Request came, and both GNOME Remote Desktop
  guests and xrdp's sign-in window take the block unchanged. Core sends
  it since (CLAUDE.md, Events, The round trip is the server's own).

  What a Windows server then says needed three more things, each
  measured on W11:

  - **Its still desktop is silent, and it asks only as it paints.** An
    idle native session of 127 s got 5 requests, 99.7 s between two of
    them, and nothing at all for 60, 33 and 22 s; each request came
    inside a bandwidth measurement, after its start and before its
    pictures. The page's watch for a silent connection armed on any
    server that had asked on three readings, so it would have greyed
    such a desktop after 3 s and ended it as lost after 20. Core now
    counts the requests a server sends straight after another
    (`rtt_requests_unprompted`), as GNOME Remote Desktop does on a still
    desktop, and the watch and Monitor's climbing round trip go by those:
    with the lab's proxy stopped for 6 s under a session, GRD-SW read
    `Local (3 ms)`, `Not answering`, then `Bad (461 ms)`, and W11
    `Local (11 ms)` throughout, its age growing.
  - **Its first result is no measurement.** It comes before the first
    request and says 5 ms and 10,000 kbit/s; through a relay adding
    120 ms to the round trip it said the same and stood for 16 s. Core
    keeps no result that comes before the login's first request.
  - **Its average is not one.** Through the same relay the results after
    it said a `baseRTT` of 133 and then 122 ms with an `averageRTT` of
    11 and then 21. Core reads a result's round trip as its average, or
    its lowest where the average is below that.

  In the page after all of it, about 20 s of input and then a still
  minute, each session `Connected` at its end and never greyed:

  | | W11 | WS2019 | WS2025 | W10 |
  |---|---|---|---|---|
  | RTT Measure Requests | 3 | 2 | 2 | 6 |
  | Network Characteristics Results, the opening one among them | 3 | 1 | 2 | 5 |
  | Statistics' Connection, after the input | `Good (42 ms)` | `Not measured yet` | `Good (43 ms)` | `Good (41 ms)` |
  | The same after the still minute | `Good (42 ms, 1 min ago)` | `Not measured yet` | `Good (43 ms, 1 min ago)` | `Good (41 ms, 1 min ago)` |

  WS2019's one result was its opening word, so it read nothing yet: a
  Windows server reports only after a few bandwidth measurements, and
  again only as it paints. The 41 to 43 ms on a network whose
  GNOME Remote Desktop reads 3 are what the server timed while the page
  was busiest, drawing the sign-in's first pictures, which is when it
  asks; another run read `Local (11 ms)`. A Windows server
  reports rarely on a quiet desktop, so the signal there is its last
  word with its age. xrdp measures nothing, as before.

  **A dead connection to Windows is told by its heartbeats** (the same
  day, the maintainer's ask). With `RNS_UD_CS_SUPPORT_HEARTBEAT_PDU` set
  in Client Core Data a Windows server sends a Heartbeat PDU (MS-RDPBCGR
  1.3.10, 2.2.16.1) whenever it has sent nothing else for its period: an
  idle native session of 100 s on W11 got 58, and its longest silence
  fell from 60 s to 2.0 s. Each says its period and after how many
  missed ones to warn and to reconnect:

  | | W11 | WS2025 | WS2019 | W10 | GRD-SW |
  |---|---|---|---|---|---|
  | Heartbeats in 20 s, native | 58 in 100 s | 14 | 15 | 15 | 0 |
  | Period | 1 s | 1 s | 1 s | 1 s | |
  | Warn after | 8 missed | 8 | 8 | 8 | |
  | Reconnect after | 12 more | 12 more | 8 more | 8 more | |

  Core counts them and the page's watch takes them for a cadence, with
  the heartbeat's own waits where they are longer than its 3 s and 20 s.
  With the lab's proxy stopped under a W11 session in the page: for 11 s,
  `Not answering` and then the session as before; for 24 s, the session
  ended as lost at 20 s and was reconnected into once the proxy ran
  again. The same 6 s under GRD-SW read `Not answering` and came back
  as before, and xrdp's sign-in window shows.

  **A Windows server's reports do not show a stall.** Typing in the
  page through a relay that added 40 ms and held everything for 1.5 s
  and later for 3 s: its results came about every 7 s, their lowest 43
  to 48 ms throughout, their average 43 to 46 but for one of 94 ms six
  seconds after the first stall. So Typing's Automatic, which switches
  on a reported round trip of 300 ms, does not switch on Windows by the
  server's word, as it cannot on xrdp, which says none.

  **A round trip of the page's own, for xrdp and for a stall anywhere**
  (the same day, `docs/design/2026-11-17-a-round-trip-of-our-own.md`).
  RDP gives a client no echo, so the page asks the proxy on the session's
  own WebSocket (`PING: <n>`, answered `PONG: <n>` in order with what is
  relayed) and times the path to it and back. Where the server does not
  measure on a clock of its own that is the connection's measurement,
  said as one; Typing's Automatic goes by it too, and the watch for a
  silent connection takes its answers for a cadence. Read in the page:

  | | XRDP | W11 | GRD-SW |
  |---|---|---|---|
  | Statistics' Connection | `Local (1 ms to the proxy)` | `Local (1 ms to the proxy)` | `Local (1 ms)` |
  | Round trip to the proxy | `0 ms` | `0 ms` | `1 ms` |
  | Round trip the server reports | none | `42 ms` once it reports | `1 ms` |
  | The lab's proxy stopped for 6 s | `Not answering`, `no answer for 3 s`, then back | (heartbeats, above) | `Not answering`, then back |

  With a relay between the browser and the proxy adding 40 ms, a W11
  session read `Good (42 ms to the proxy)`, and typing through a stall
  of 1.5 s there switched Automatic to whole key presses; the same stall
  on xrdp, the proxy stopped, switched it too. The same relay between
  the proxy and the server switched nothing: that leg is not timed, the
  proxy being a pipe there, and in the documented deployment it is the
  few milliseconds of the dial. xrdp itself still measures nothing.

  **The count of pictures was the page's own gap, closed 2026-11-17.**
  Statistics' Pictures and Codec, Monitor's Pictures and the end note
  counted H.264 pictures alone, and xrdp paints in Planar and
  Progressive, as GNOME Remote Desktop without a hardware encoder and
  Windows as installed do; all four sessions above read `0 shown`. The
  page cannot count them by what it is handed: xrdp sends START_FRAME,
  each WireToSurface and END_FRAME as messages of their own, and one
  session's 45 frames were 961 rectangles. So core counts a frame of the
  graphics channel that painted, at its END_FRAME (`RdpEvent::Painted`,
  CLAUDE.md, Events), and the page adds that count to its decoders'.
  Read after it in the page, with the frames counted off the same
  session's trace:

  | | XRDP | GRD-SW | W11 | WS2019 |
  |---|---|---|---|---|
  | Frames ended | 59 | 2 | 13 | 8 |
  | Of them, painted nothing | 0 | 0 | 1 | 1 |
  | Statistics' Pictures | `59 shown` | `2 shown` | `12 shown` | `7 shown` |
  | Statistics' Codec | `Planar, Progressive` | `Progressive` | `ClearCodec, Progressive` | `ClearCodec, Progressive` |
  | Rectangles handed to the page | 1702 | 261 | 73 | 25 |

  Decoding and Decoder hint stay a dash in such a session: the time core
  takes to decode is not measured, and there is no decoder to hint.
  Monitor's Key to picture and Click to picture took a bitmap as the
  picture that answers before this. The rest of Statistics read as on
  any server: bytes each way, the queue, Display, Input and Clipboard;
  Sound was not looked at here.

- **SC-9. Windows Server 2012 R2 is refused at TLS, and the page says only
  that the connection broke.** Prediction 5, confirmed on build 9600 as its
  image installs it: the server selects CredSSP in the X.224 exchange and
  resets the connection at the ClientHello, having no suite in common with
  a client that offers ECDHE with an AEAD cipher alone. The native check
  reads `TLS handshake failed: Connection reset by peer`; the browser, whose
  proxy sees the reset, gets `1011 server side failed`, and the card's box
  says `The connection to the server broke`, `The server or the network
  between it and the proxy dropped it`. True, and it sends a person looking
  at their network. A connection that ends between the server's
  Connection Confirm and the end of the TLS handshake could say that the
  remote computer may be too old for this client's encryption. The README's
  Compatibility can now name Windows Server 2012 R2 and Windows 8.1 as
  refused. (The lab's guest has Secure Boot off and no guest agent: its
  2014 boot files are refused by today's revocation list, and it takes no
  current driver's signature.)

- **SC-8. A Windows server without the 2018 CredSSP update is refused, in
  the protocol's words.** Windows Server 2016 as its 2016 image installs it
  answers with CredSSP version 4; core refuses a server below version 5,
  which lacks the binding hash of CVE-2018-0886 (deliberate, and the same
  in the native check and the browser). The card's box reads `Couldn't
  connect` over core's own line (`Protocol error: CredSSP: the server
  speaks version 4; versions below 5 lack the CVE-2018-0886 binding hash,
  so the login is refused`): right, and no words for a person, who needs
  to hear that the remote computer is missing a security update from 2018
  and that installing Windows updates on it is the remedy. `explainFailure`
  gains a row; the README's Compatibility says that a Windows server needs
  the May 2018 updates or later.

  Both done (the page says `The remote desktop is missing a security
  update from 2018` and that the password was not sent; the README says
  it). The lab's guest took the November 2026 servicing stack and
  cumulative update on 2026-11-18 (the lab's `scripts/lab_packages.py`) and signs in since: the test suite passes on
  it, its picture against FreeRDP's, the time to a picture (24 ms at 95 in
  100), input at both ratios, sound and every desktop size.

- **SC-7. A Windows server's ordinary sign-in notice is logged as a logon
  error.** Server 2025 sends a Save Session Info of type
  `0xFFFFFFFE` with data 3 at every sign-in, Server 2019 and Windows 10
  the same with data 2 (MS-RDPBCGR 2.2.10.1.1.4: LOGON_MSG_SESSION_CONTINUE,
  with LOGON_WARNING or LOGON_FAILED_OTHER), which core writes at `warn`
  as `logon error notification`. The page's words for it are right (`The
  server is continuing the sign-in`); the line's level and name are not,
  for something every sign-in to that server does.

- **SC-3. No picture from a server that sends Progressive, which is every
  Linux server here.** GNOME Remote Desktop 51 and 46 without a hardware
  H.264 encoder (no NVENC, no VA-API: every virtual machine, and every
  machine whose GPU has no encoder) and xrdp 0.10.1's sessions send the
  whole desktop as RemoteFX Progressive (MS-RDPEGFX 2.2.4.2, codec
  `0x0009`), though all three confirmed capability set 10.7 with H.264
  allowed. Core says so once (`[rdpgfx] codec 0x0009 (Progressive) is not
  decoded, its area stays as it was`) and draws nothing. Prediction 2,
  confirmed for both GNOME Remote Desktop guests; prediction 6 was wrong about xrdp, which
  never falls back to its legacy path for a client that takes the graphics
  channel, and whose Debian 13 build sent no H.264. This is the round's
  largest finding: outside a machine with a hardware encoder, remo shows
  nothing of a Linux desktop. `todo.md` has it since 2026-11-08, read from
  GNOME Remote Desktop's source and to be measured first: this is the measurement, and its
  step 2, a Progressive decoder in core, now has three test servers (GNOME Remote Desktop
  sends TILE_SIMPLE tiles alone; what xrdp sends is to be read from a
  capture).

- **SC-4. xrdp's sign-in window is Planar in the graphics channel.** xrdp
  0.10.1 draws its own sign-in window as WireToSurface1 tiles of codec
  `0x000A` (Planar, MS-RDPEGFX 2.2.4.3), which RDPGFX's dispatcher does not
  decode, though core has a Planar decoder on its legacy bitmap path. A
  person cannot see where to type; signed in blind, the session is SC-3's.

- **SC-5. The page waits for a first picture it knows cannot come.** With
  SC-3 and SC-4 the loading view reads `Waiting for the first picture`
  under its changing words for as long as the session is left, the bar's
  signal green, nothing in the bar's notices; the one line that says why is
  a warning in Logs. The page has words for a browser that cannot decode
  (`noPicture`), and none for a server that sends what core does not
  decode. Whatever becomes of SC-3, a codec core skipped should be said in
  the loading view once nothing has been drawn (step 1 of the same
  `todo.md` item).

- **SC-2. Ubuntu 24.04's remote login takes no sign-in after a boot, from
  any client.** Not remo's: FreeRDP 3.33.1 fails the same way against the
  same guest and works against GRD-SW. GNOME Remote Desktop 46 reads GDM's
  displays once, when GDM's name appears on the bus; Ubuntu 24.04 starts it
  a second before GDM, its question is refused (`Error calling
  GetManagedObjects() when name owner ... came back`), and it then tells
  every greeter `No connection waiting for handover`. The client is signed
  in to the system daemon and waits for a redirect that never comes: remo's
  harness gave up after its 30 s, and FreeRDP was ended by the server with
  ERRINFO_LOGOFF_BY_USER. Restarting the service once GDM is up mends it,
  measured; the lab's guest now starts it after GDM. Worth a line in the
  README's Compatibility once S1 shows what the page says while it waits:
  a person meets this as remo not connecting.

- **SC-1. `make live_login` traced nothing.** `docs/test-server.md` says
  `RUST_LOG=debug make live_login` traces the whole login, and the test
  installed no logger, so the variable did nothing: S0 had no table to
  give. Found 2026-11-16 at the first run against GRD-SW. Fixed in the
  test: it calls `remo_log::init()` first, as the proxy does.

When the round is done the README's Compatibility table and
`docs/protocols-and-formats.md` say what was seen, server by server, and `todo.md`'s
four items that waited for another server are updated or taken out.

## 10. The order of work

1. **Stand up Tier 1**: the VM network, the five VMs, the test proxy.
2. **S0 against all five**: the negotiation table. An hour, unattended.
3. **S1 and S2's first screen, headless, against all five**: a screenshot
   each. This already answers predictions 1, 2 and 6.
4. **Decide** from 2 and 3 what is fixed before the pass with real input:
   there is little to learn from S4 to S8 on a server with no picture.
5. **S1 to S8 with real input**, the maintainer at the desk, about half an
   hour a server.
6. **Tier 2, then Tier 3.**
7. **Write up**: the table, the findings, the README.
