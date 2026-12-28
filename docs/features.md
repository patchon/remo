# Features

This page describes everything remo can do, grouped by area.

How to use them is in the [client guide](client.md). Which servers and
browsers each feature works with is in the
[compatibility documentation](compatibility.md), and the protocols and
formats behind them are in [protocols and formats](protocols-and-formats.md).

## Secure

<img src="images/avatars/end-to-end-encryption.png" width="50" align="right" hspace="2" alt="">

### Private from end to end

The encryption runs from your browser to the remote computer:
[TLS 1.3](https://www.rfc-editor.org/info/rfc9846/) or
[TLS 1.2](https://www.rfc-editor.org/info/rfc5246/), with the post-quantum key
exchange [X25519MLKEM768](https://www.rfc-editor.org/info/rfc10024/) offered
first. Nothing in between can read it.

### Proper sign-in

Network Level Authentication: [CredSSP](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-cssp/e36b36f6-edf4-4df1-9905-9e53b7d7c7b7), carrying
[NTLMv2](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-nlmp/c50a85f0-5940-42d8-9e82-ed206902e919), Microsoft's older login protocol, which is what
GNOME Remote Desktop and Windows outside a domain use for a password sign-in.
It only runs inside the encrypted connection to the checked server, tied to
that server's key, so it cannot be read or relayed along the way. Your
password is sent only after the server has proven it already knows it.
Kerberos sign-in, which the remote computer can also offer, is not supported
yet.

### A company's terminal server

- A Remote Desktop Session Host that asks for a licence gets an answer by
  itself, and each browser uses one licence however often it signs in
  ([Remote Desktop licences](compatibility.md#remote-desktop-licences)).

### One program instead of a desktop

A connection can open a single Windows program that fills the tab, with its
menus and dialogs over it, and find it again as you left it the next time you
connect ([opening one program](client.md#opening-one-program)). Microsoft calls
this RemoteApp.

### No passwords stored

Your password is never saved by remo-client. Your browser's password manager
can still offer to save it and fill it in for you.

## Screen and Video

<img src="images/avatars/multiple-monitors.png" width="50" align="right" hspace="2" alt="">

### Two monitors

You can give the remote desktop two monitors in one window, or, in Chrome,
across two screens with a window on each (Use all screens).

### Fits your window

The remote desktop follows your window as you resize it, or stays at a size
you choose. With more space it can be up to twice the window's size each
way, shown whole in it, so more fits on it. On high-DPI screens it can use
the full resolution, with the remote's scale set to match. On a phone or
tablet that follows a pinch too: zoom in, and a remote desktop that takes
the scale (Windows, GNOME on Fedora) draws itself again for the pixels you
now see.

### Smooth video

The screen arrives as [H.264](https://www.rfc-editor.org/info/rfc6184/) video
and is decoded by your browser's own video decoder (WebCodecs), in a
background worker in a one-window session. It decodes in software by default
and in hardware as a setting, and goes back to software by itself if hardware
decoding fails.

### Works with servers that don't send video

Some servers send each changed part of the screen as a picture instead, and
remo-client decodes those itself: ClearCodec, Planar and RemoteFX Progressive
in the graphics pipeline, which is what Windows as installed, xrdp and a
GNOME Remote Desktop without a hardware encoder send, and on the older path
interleaved RLE at 15, 16 and 24 bits per pixel, planar at 32, and
[NSCodec](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpnsc/543fd1f1-8074-4122-8944-1017261810ca).

## Clipboard and Files

<img src="images/avatars/clipboard-file-transfer.png" width="50" align="right" hspace="2" alt="">

### Images both ways

Images go both ways as **.png**, **.jpg**, **.gif** and **.bmp**,
transparency included.

### Files both ways

- To the remote computer, paste them, or drop them onto its desktop.
- From the remote computer, save what you copy there, or drag it straight
  into a folder. Several files can go as one zip or tar file, and large
  copies (over 256 MiB) are written straight to disk instead of the
  browser's memory.

### Copy and paste text both ways

Control characters are removed from text that comes from the remote desktop
by default, so a paste into a terminal cannot carry a hidden command. Hidden
text-direction marks can be removed too. One copy can be up to 2 MiB of
text, or 8 or 32 MiB if you raise the connection's **Largest text**.

### Your choice

You decide whether a connection shares the clipboard, and which way: both
ways, only to the remote desktop, or only from it. Sharing can be paused
during a session, and in Chrome it syncs without a key press, if you want.

### Privacy

Clipboard contents are never logged or stored. Only their kind and size, and
the names of files, are shown.

> [!NOTE]
> Some of these depend on the browser; [browsers](compatibility.md#browsers) says which.

## Keyboard, Mouse and Sound

<img src="images/avatars/video-audio.png" width="50" align="right" hspace="2" alt="">

### Keyboard just works

Keys go as the physical keys you press (scancodes), so the remote computer's
own keyboard layout applies.

### Mac shortcuts

Command is the remote's **Windows key**, or its **Alt** with
**Swap Alt and Meta** on, and **Cmd+C**, **Cmd+X** and **Cmd+V** copy, cut
and paste while the clipboard is shared.

### § and < where they belong

On a Mac keyboard with a key left of Z, as most European ones have, macOS
names those two keys the wrong way round. If you want, remo-client corrects it, so
the remote desktop gets the key you press.

### No repeated letters on a slow or dropped connection

By default each key goes pressed and released at once, so neither a delay
nor a connection that drops can make the remote repeat it. Keyboard's Typing
setting chooses another way for each connection, such as keys held as you
hold them, for games.

### Sound just works

Turn sound on for a connection, and the remote computer's sound plays in your
tab, with volume controls in the session bar. It uses
[Opus](https://datatracker.ietf.org/doc/html/rfc6716) when your browser can
decode it, and plain [PCM](https://en.wikipedia.org/wiki/Pulse-code_modulation)
otherwise.

### Your camera and microphone in the session

- Share this computer's camera or microphone in Settings, under Devices,
  each with a switch of its own, and the remote computer's applications get
  them as a camera and a microphone of their own, for a call held over there.
- Each connection remembers its two switches, so the next session starts as
  you left it. They are only turned on while an application over there uses
  them, and for a moment as you turn a switch on.
- A Windows server also takes other USB devices, such as a development
  board, that your browser can open with WebUSB.
- Nothing is shared until you share it, and the session bar shows a mark
  while anything is
  ([devices from this computer](protocols-and-formats.md#devices-from-this-computer)).

### Printing to this computer

- A Windows server gets a printer named remo, once you turn on Print to this
  computer in Settings, under Devices.
- What you print on it comes to your browser as a PDF, and a card asks
  whether to open or save it. Your browser prints it on your own printer
  from there
  ([printing to this computer](protocols-and-formats.md#printing-to-this-computer)).

### A folder of yours in the session

- Choose a folder on this computer, in Settings, under Devices, and open its
  files on a Windows or xrdp desktop without copying them there first.
- It is read-only, and shared until you stop it or the session ends. It
  takes Chrome or Edge
  ([a folder of this computer's](protocols-and-formats.md#a-folder-of-this-computers)).
