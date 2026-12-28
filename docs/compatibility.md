# Compatibility

This page describes which remote desktops and browsers work with remo, what
you can expect from each of them, and how to work around the issues that are
known so far.

If you are looking for the protocols, picture formats and ciphers that remo
uses, you will find them in [protocols and formats](protocols-and-formats.md).

## Remote desktops

| Server | Status |
|---|---|
| [GNOME Remote Desktop](https://gitlab.gnome.org/GNOME/gnome-remote-desktop) | Tested daily ([GNOME Remote Desktop 51](https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/tags/51.0), [Fedora](https://fedoraproject.org/) 45, H.264 through [NVENC](https://developer.nvidia.com/video-codec-sdk)); in the lab, GNOME Remote Desktop 51 on Fedora 45 and GNOME Remote Desktop 46 on [Ubuntu](https://ubuntu.com/) 24.04 without a hardware encoder |
| [xrdp](https://github.com/neutrinolabs/xrdp) | Tested in the lab: xrdp 0.10.1 with xorgxrdp 0.10.2, [Debian](https://www.debian.org/) 13 |
| [Windows](https://learn.microsoft.com/en-us/windows-server/remote/remote-desktop-services/welcome-to-rds) | Tested in the lab: Windows 10 22H2, Windows 11 26H2, Windows Server 2016 with its updates, Windows Server 2019 and 2025 |
| Windows without the May 2018 updates; Windows Server 2012 R2 and Windows 8.1 | [refused](#windows) |

Every server in the lab is checked by remo's
[test suite](design/2026-11-17-the-test-suite.md). Recorded sessions must
show the same picture [FreeRDP](https://www.freerdp.com/) shows, and must
keep up with the server. In live sessions, every click, key, sound and
desktop size must arrive as intended.

Whatever picture format these servers send, remo-client can show it. H.264
video goes to the browser's own video decoder, and ClearCodec, Planar and
Progressive are decoded by remo-client itself.

## Known issues and workarounds

Most of these come from the server itself and happen with any RDP client.
The [compatibility testing notes](audit/2026-11-16-server-compatibility.md)
have the full details of each.

### GNOME Remote Desktop

#### Without a hardware H.264 encoder, the picture costs more

GNOME Remote Desktop only sends the picture as H.264 when the computer it
runs on can encode H.264 in hardware:

- an NVIDIA graphics card (NVENC), or
- from GNOME Remote Desktop 50, an Intel or AMD graphics card whose VA-API driver encodes
  H.264. Fedora's own Mesa does not for AMD, but RPM Fusion's
  `mesa-va-drivers-freeworld` does.

Without one, in a virtual machine for example, it sends RemoteFX Progressive
instead. The picture looks the same, but the server sends more data, and the
browser decodes it on its main thread instead of in its video decoder.

To see which encoder GNOME Remote Desktop found, run this on its computer:

```bash
$ > sudo journalctl -b | grep -E 'HWAccel|Did not initialize VAAPI'

# An NVIDIA card, for example
gnome-remote-desktop-daemon[1931521]: [HWAccel.CUDA] Initialization of CUDA was successful
```

`[HWAccel.CUDA]` or `[HWAccel.VAAPI] Successfully initialized` means H.264.
`Did not initialize VAAPI`, or no line at all, means Progressive.

#### A shared microphone can stay silent

Sometimes a microphone you share stays silent for a whole recording. It
happens when the application that records pauses and resumes within
milliseconds of starting, as Firefox does: GNOME Remote Desktop's microphone
source has asked [PipeWire](https://pipewire.org/) to suspend it when idle,
and is left running with nothing in it.

Disconnecting and connecting again gives the next recording a fresh source.
To fix it for good, run this on the computer that runs GNOME Remote Desktop:

```bash
# A directory for PipeWire's client settings
$ > sudo mkdir -p /etc/pipewire/client.conf.d

# Keep gnome-remote-desktop's microphone source from being suspended
$ > sudo tee /etc/pipewire/client.conf.d/50-grd-microphone.conf > /dev/null <<'EOF'
stream.rules = [
  {
    matches = [ { node.name = "grd_remote_audio_source" } ]
    actions = { update-props = { node.suspend-on-idle = false } }
  }
]
EOF
```

It changes that one setting for that one source, and nothing else. The next
connection picks it up, with nothing to restart.

#### Pasted text with accents arrives escaped

Text you paste into a GNOME desktop arrives with every character beyond
ASCII escaped, so `å` becomes `\u00e5`. GNOME Remote Desktop converts the
text with FreeRDP's clipboard code, which escapes such characters since
FreeRDP 3.32.2. Copying from GNOME to your own computer is not affected.

#### Animations are turned off in remote sessions

GNOME Remote Desktop turns GNOME's animations off for every remote session,
and GNOME tells its applications so. A browser on the remote desktop then
reports that you prefer reduced motion, and pages that honour it skip their
transitions. Your own animation setting is not changed, and the animations
are back at the computer's own screen.

#### The pointer over X11 applications can be the wrong size or shape

Some applications still draw through X11 rather than Wayland, many Flatpaks
and older programs among them. Over their windows GNOME sends a pointer that
can be wrong, the same to every RDP client:

- On a desktop at 200 %, the pointer is half its size. GNOME keeps the size
  it first worked out ([Mutter issue 5239](https://gitlab.gnome.org/GNOME/mutter/-/issues/5239)),
  and changing the cursor size and back makes it work it out again, until
  you sign out or connect at another scale.
- The pointer can keep the shape it had as it came onto the window, most
  often a resize arrow. No setting is known to mend it.

To mend the size, run this in a terminal on the remote desktop:

```bash
# Note the cursor size, usually 24
$ > gsettings get org.gnome.desktop.interface cursor-size
24

# Set it one higher and back, so X11 applications load their pointers again
$ > gsettings set org.gnome.desktop.interface cursor-size 25
$ > gsettings set org.gnome.desktop.interface cursor-size 24
```

#### On Ubuntu 24.04, the first sign-in after a boot can fail

On Ubuntu 24.04, GNOME Remote Desktop starts a second before the login
screen and misses it, so Remote Login takes no sign-in until it is
restarted. Once the computer is up:

```bash
$ > sudo systemctl restart gnome-remote-desktop
```

### xrdp

#### You type the password in xrdp's own sign-in window

xrdp shows its own sign-in window, with your user name filled in. Your
password is only sent to a server that asks for it inside its secure sign-in
([CredSSP](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-cssp/)),
and xrdp does not, so you type it there. Until you have signed in, xrdp has
no clipboard and does not change the desktop's size when asked.

### Windows

#### Windows sends 30 pictures a second

By default, Windows sends a remote session at most 30 pictures a second
([Microsoft](https://learn.microsoft.com/en-us/troubleshoot/windows-server/remote/frame-rate-limited-to-30-fps)),
where GNOME Remote Desktop sends up to 60, so video is less smooth. The
browser can take 60 from Windows too. To allow it, run this in PowerShell as
an administrator on the Windows computer:

```powershell
# Let Windows send up to 60 pictures a second to remote sessions
PS > New-ItemProperty -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server\WinStations' `
                      -Name DWMFRAMEINTERVAL -PropertyType DWord -Value 15 -Force

# Restart for it to take effect
PS > Restart-Computer
```

On Windows Server 2025, a video filling the screen then comes at 63 to 66
pictures a second, for about 10 % more data.

#### Windows without the May 2018 updates is refused

A Windows computer without the May 2018 updates has a sign-in with a known
weakness ([CVE-2018-0886](https://msrc.microsoft.com/update-guide/vulnerability/CVE-2018-0886)).
It is refused before your password is sent, and the page says the remote
desktop is missing a security update from 2018. Install Windows updates on
it, and it works.

#### Windows Server 2012 R2 and Windows 8.1 are refused

These offer none of the ciphers remo-client takes, so the connection
ends while agreeing on encryption. The page says the remote desktop ended the
connection at that point, as it does for any server too old for it.

#### What you print comes out as US Letter

With Print to this computer on, Windows sets the paper of the printer named
remo, and an English (United States) Windows sets US Letter whatever your
region is. Choose A4 in the print dialog, and the PDF that comes to your
browser is A4.

#### One program in place of the desktop

remo-client can open [one program](client.md#opening-one-program) on a Windows
computer (RemoteApp). **Windows opens only the programs it has been told to
allow**, and as installed it allows none, so each one is refused until you add
it.

On a Windows 10 or 11 computer, or a Windows Server that is not in a Remote
Desktop deployment, run this in PowerShell as an administrator:

```powershell
# Allow Notepad to be opened by the name notepad
PS > $list = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Terminal Server\TSAppAllowList\Applications'
PS > New-Item -Path "$list\notepad" -Force
PS > Set-ItemProperty "$list\notepad" Name 'Notepad'
PS > Set-ItemProperty "$list\notepad" Path 'C:\Windows\System32\notepad.exe'

# Let the person say what it is started with (0 allows nothing)
PS > Set-ItemProperty "$list\notepad" CommandLineSetting 1 -Type DWord
```

It applies from the next sign-in, with no restart. `notepad` at the end of the
key's name is what goes in **Program**. To take a program back, delete its key.

In a Remote Desktop deployment, publish the program in a session collection
instead, with Server Manager or
[`New-RDRemoteApp`](https://learn.microsoft.com/en-us/powershell/module/remotedesktop/new-rdremoteapp).
Its alias is what goes in **Program**. This way has not been tried with remo.

> [!IMPORTANT]
> The list is for convenience, not a wall. Many programs can start others,
> from an Open dialog for example. A person who can open one program has the
> rights their account has.

- **After the program closes, Windows disconnects the session but keeps the
  account signed in.** That is how Windows does it, and an administrator can
  have it sign out instead, with the policy **Set time limit for logoff of
  RemoteApp sessions**
  ([Microsoft](https://learn.microsoft.com/en-us/troubleshoot/windows-server/remote/remoteapp-sessions-disconnected)).
- **Give the program a name like its file's.** When you come back to a program
  left running, remo-client recognises it by the ID Windows gives its window,
  such as `microsoft.windows.notepad`. Under a name that is not in the ID
  (`word` for `WINWORD.EXE`), it asks for the program again, and you may get a
  second window of it.
- **A program whose window cannot be maximised**, such as Character Map, keeps
  its own size, with black round it.
- **xrdp** offers single programs without following the protocol to the end.
  With xrdp 0.10.1 its sign-in window comes up after 15 seconds. Nothing past
  that was tried, so choose Whole desktop there.

Checked with Notepad on Windows 10 and 11 and Windows Server 2016, 2019 and
2025 ([how it is checked](testing/one-program.md)).

#### Remote Desktop licences

A company's terminal server, a Windows Server set up as a Remote Desktop
Session Host, asks every client for a licence as it signs in. remo-client
answers, and there is nothing to set. A Windows computer or server without
that role does not ask, and neither does GNOME Remote Desktop or xrdp.

- **Each browser counts as one device.** Where the server licenses per
  device, its licence server gives each new ID one of the company's licences.
  remo-client makes an ID for the browser, keeps it with the licence, and
  gives both back at the next sign-in, so that browser uses no more.
- **Clearing the site's data, or a private window, makes a new ID**, which
  uses one more licence. An issued one runs out by itself: a temporary one
  after 90 days, a permanent one after 52 to 89 days, by
  [Microsoft's description](https://learn.microsoft.com/en-us/windows-server/remote/remote-desktop-services/rds-client-access-license).
- **Every browser is listed as `remo`** in a Windows Server 2025 licence
  server's list, so it is the ID that tells two apart. The
  [client guide](client.md#remote-desktop-licences) shows where to read it.
- **Per-user licensing** issues nothing to the browser, and lists nothing.

Checked against Windows Server 2025 with a licence server of its own that was
never activated, so it issued temporary licences alone. Permanent ones, and
older servers, have not been tried
([what the lab said](design/2026-12-28-remote-desktop-licensing.md#2-what-the-lab-said)).

## Browsers

### Supported browsers

| Browser | Support |
|---|---|
| Chrome, on desktops and Android | Built and tested |
| Edge and other Chromium browsers | Same engine as Chrome, expected to work the same |
| Firefox and Safari | Best effort: written to the web's specifications, but not tested |
| Any browser on an iPhone or iPad | Best effort: every browser there, Chrome included, is Safari underneath |

### What your browser needs

Whichever browser you use, remo-client needs:

- a secure origin, which means `https://` or `http://localhost`,
- WebCodecs, for the video, and
- WebAssembly's vector instructions (SIMD), which Chrome has had since
  version 91.

### Features that need Chrome or Edge

A few features rest on Chrome's own APIs, so they only work in Chrome and
Edge:

- Full screen keeps the shortcuts, Alt+Tab and the Windows key included,
  except on Android.
- Use all screens.
- Sharing the clipboard without a key press.
- Dragging files from the remote clipboard into a folder.
- Sharing a folder with the remote computer.
- Offering to save your password.

## Not supported

- Smart card redirection.
- Changing the files of a folder you share, which is read-only, and sharing
  one with GNOME Remote Desktop, which takes none. Files go both ways
  through the clipboard.
- Printing to this computer from anything but Windows: xrdp refuses a
  printer, and GNOME Remote Desktop has none.
- USB devices a browser cannot open, such as webcams, microphones, keyboards,
  mice and disks. Webcams and microphones go as a camera and a microphone
  instead.
- RD Gateway and Kerberos sign-in.
- One program in place of the desktop from anything but Windows, more than one
  program in a connection, and each window of a program in a browser window of
  its own.
