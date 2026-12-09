# Compatibility

Which RDP servers and browsers remo works with, what each server does
differently, and what remo does not support. The [README](../readme.md) has
the short version; [protocols.md](protocols.md) lists every specification,
codec, format and cipher remo is built to.

## Servers

| Server | Status |
|---|---|
| [gnome-remote-desktop](https://gitlab.gnome.org/GNOME/gnome-remote-desktop) | Tested daily ([grd 51](https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/tags/51.0), [Fedora](https://fedoraproject.org/) 45, H.264 through [NVENC](https://developer.nvidia.com/video-codec-sdk)); in the lab, grd 51 on Fedora 45 and grd 46 on [Ubuntu](https://ubuntu.com/) 24.04 without a hardware encoder |
| [xrdp](https://github.com/neutrinolabs/xrdp) | Tested in the lab: xrdp 0.10.1 with xorgxrdp 0.10.2, [Debian](https://www.debian.org/) 13 |
| [Windows](https://learn.microsoft.com/en-us/windows-server/remote/remote-desktop-services/welcome-to-rds) | Tested in the lab: Windows 10 22H2, Windows 11 26H2, Windows Server 2016 with its updates, Windows Server 2019 and 2025 |
| Windows without the May 2018 updates; Windows Server 2012 R2 and Windows 8.1 | Refused (below) |

In the lab each is held to remo's [test suite](design/2026-11-17-the-test-suite.md):
a recorded session's picture against [FreeRDP](https://www.freerdp.com/)'s at
every point it rests, the time the page takes to show each picture, and, live,
where each press and key lands, what plays, and every desktop size with every
pixel of it. remo decodes every codec these servers send: H.264 in the
browser's own video decoder, and ClearCodec, Planar and Progressive itself (see
[Graphics](protocols.md#graphics)). What each server does differently,
and what was found, is [the compatibility round](audit/2026-11-16-server-compatibility.md).

### What each server does differently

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
  FreeRDP 3.32.2 ([the round's SC-24](audit/2026-11-16-server-compatibility.md)).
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
  ([the round's SC-38](audit/2026-11-16-server-compatibility.md)).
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
  ([the round's SC-39](audit/2026-11-16-server-compatibility.md)).

## gnome-remote-desktop without a hardware H.264 encoder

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

## Browsers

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
[docs/protocols.md](protocols.md).

## Not supported

Drive, printer and smart card redirection, USB devices of the classes a
browser cannot open (webcams, microphones, keyboards, mice and disks, which
go as a camera and a microphone, or not at all), RemoteApp, RD Gateway and
Kerberos sign-in. Files cross through the clipboard instead of a redirected
drive.

A Windows server that asks the client for a Remote Desktop licence, as a
Remote Desktop Session Host with licensing set up does, is refused: remo
does not implement the client side of RDP licensing. A Windows desktop's own
Remote Desktop, and gnome-remote-desktop, do not ask.
