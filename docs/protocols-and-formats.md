# Protocols and formats

This page lists the protocols and formats remo speaks, and how far it
supports each: the specifications it is built to, the picture formats it
decodes, the sound and clipboard formats it offers, and the TLS it agrees on
with the remote computer.

If you are looking for which servers and browsers remo works with, see the
[compatibility documentation](compatibility.md). The [readme](../readme.md)
describes what remo is and how to run it.

Almost everything below is done by remo-client, in the browser: it speaks
RDP itself, TLS included. The proxy only hands the browser remo-client, and
then relays its connection to the RDP server as encrypted records it cannot
read. The one exception is the WebSocket between the two.

## Specifications

| Specification | What remo uses it for |
|---|---|
| [MS-RDPBCGR](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/) | The connection, input and output, channels, [redirection](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/df3d59e6-30a8-4a36-bd2d-9d11bcd96c3e) and [RDSTLS](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/1c38825f-e5dd-4e18-a1d7-0284dab92ec9) |
| [MS-CSSP](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-cssp/) | CredSSP: Network Level Authentication, bound to the server's key |
| [MS-NLMP](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-nlmp/) | NTLMv2 inside CredSSP, with a message integrity code |
| [MS-RDPELE](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpele/) | [Remote Desktop licences](#remote-desktop-licences), for a server that asks the client for one |
| [MS-RDPEGFX](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/) | The graphics pipeline: surfaces, cache, H.264, frame acknowledgements, ZGFX |
| [MS-RDPEDYC](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpedyc/) | Dynamic virtual channels |
| [MS-RDPEDISP](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpedisp/) | Resolution, scale and monitor layout during a session |
| [MS-RDPECLIP](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeclip/) | The clipboard: text, images and files |
| [MS-RDPEA](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpea/) | Sound from the remote computer |
| [MS-RDPECAM](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpecam/) | Your camera, in the session |
| [MS-RDPEAI](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeai/) | Your microphone, in the session |
| [MS-RDPEFS](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpefs/) | A folder of your computer's in the session, read-only, and the channel a printer needs, and a Windows server before it sends sound |
| [MS-RDPEPC](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpepc/) | A printer in the session, whose documents come to your browser |
| [MS-RDPERP](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdperp/) | [One program](#one-program) in place of the desktop, on Windows |
| [MS-RDPEUSB](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeusb/) | Your other USB devices, in the session (Windows servers) |
| [MS-RDPEGDI](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegdi/) | The planar bitmap codec |
| [MS-RDPNSC](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpnsc/) | The NSCodec bitmap codec |
| [ITU-T X.224](https://www.itu.int/rec/T-REC-X.224) | The connection request and confirm |
| [ITU-T T.125](https://www.itu.int/rec/T-REC-T.125) | MCS, the channels a session runs over |
| [ITU-T T.124](https://www.itu.int/rec/T-REC-T.124) | GCC, the conference set up at connection |
| [ITU-T X.690](https://www.itu.int/rec/T-REC-X.690) | BER, the encoding of MCS's connect PDUs |
| [ITU-T X.691](https://www.itu.int/rec/T-REC-X.691) | PER, the encoding of GCC and MCS's other PDUs |
| [ITU-T H.264](https://www.itu.int/rec/T-REC-H.264) | Video, as access units in the Annex B byte stream |
| [RFC 1006](https://datatracker.ietf.org/doc/html/rfc1006) | TPKT, the framing of each RDP packet |
| [RFC 6455](https://datatracker.ietf.org/doc/html/rfc6455) | WebSocket, between the browser and the proxy |
| [RFC 8446](https://datatracker.ietf.org/doc/html/rfc8446) | TLS 1.3, from the browser to the remote computer |
| [RFC 5246](https://datatracker.ietf.org/doc/html/rfc5246) | TLS 1.2, for servers without TLS 1.3 |
| [RFC 10024](https://datatracker.ietf.org/doc/html/rfc10024) | X25519MLKEM768: X25519 with [ML-KEM-768](https://csrc.nist.gov/pubs/fips/203/final), post-quantum |
| [RFC 7469](https://datatracker.ietf.org/doc/html/rfc7469) | Public key pins, `sha256//AbC...=` |
| [RFC 7671](https://datatracker.ietf.org/doc/html/rfc7671) | DANE-EE: a pinned key counts, whatever the name and dates |
| [RFC 5280](https://datatracker.ietf.org/doc/html/rfc5280) | X.509 certificates |
| [RFC 6716](https://datatracker.ietf.org/doc/html/rfc6716) | Opus audio |
| [USB 2.0](https://www.usb.org/document-library/usb-20-specification), chapter 9 | A USB device's descriptors and standard requests |

## Remote Desktop licences

A Remote Desktop Session Host asks the client for a licence after the sign-in
and before the desktop, inside TLS (MS-RDPELE). A server that needs none says
so in its first message, and nothing more is sent.

| Step | Message | What remo-client does |
|---|---|---|
| The server asks | Server License Request (2.2.2.1) | Reads the product, the issuers and the server's certificate: the proprietary kind, its signature checked, or an X.509 chain, for its last certificate's key |
| With a licence for that product | Client License Information (2.2.2.3) | Gives it back, with the ID |
| Without one | Client New License Request (2.2.2.2) | Asks for one, with the user name and the name `remo-` and the ID's first six digits |
| The server checks | Server and Client Platform Challenge (2.2.2.4, 2.2.2.5) | Returns the challenge with the ID |
| The server answers | Server New or Upgrade License (2.2.2.7, 2.2.2.6), or that none is needed (2.2.1.12.1.3 of MS-RDPBCGR) | Keeps the licence, or goes on |

- **The ID** is the 16 random bytes after the platform in the Client Hardware
  Identification (2.2.2.3.1).
- **The keys** come of RSA with the certificate's key, MD5 and SHA-1, and the
  messages are RC4 with a MAC (5.1), which is what the protocol has. They
  protect nothing TLS has not already.
- **A message that is malformed, out of order or whose MAC does not match**
  ends the sign-in (3.3.5.8, 3.3.5.9).
- **The name in the request is not the one a Windows Server 2025 lists.**
  2.2.2.2 gives it for keeping track of licences, and that server lists the
  computer name the connection starts with (`clientName`, MS-RDPBCGR
  2.2.1.3.2), which is `remo` for every browser.

## One program

A sign-in that asks for one program sets `INFO_RAIL` in its Client Info
(MS-RDPERP 3.2.5.1.3), sends the Remote Programs and Window List capability
sets (2.2.1.1.1, 2.2.1.1.2) and names the static channel `rail`. A server
without those sets is left, as 3.2.5.1.5 has it. A sign-in to the whole desktop
sends none of this.

There are two ways to get the picture. remo-client asks for the ordinary one,
where the server draws the program's windows into the one desktop picture and
says beside it where each window is. It does not ask for Enhanced RemoteApp
(`INFO_HIDEF_RAIL_SUPPORTED`), where every window is a picture of its own.

| Step | Message | What remo-client does |
|---|---|---|
| The server begins | Server Handshake or HandshakeEx (2.2.2.2.1, 2.2.2.2.3) | Answers with its own handshake, Client Information (2.2.2.2.2) asking for no window icons, and its system parameters (2.2.2.4.1) |
| The windows already there | Window and Desktop Information Orders (2.2.1.3.1, 2.2.1.3.3), from the list's beginning to its end | Waits for the end. If a program's window is there, asks whose (Client Get Application ID, 2.2.2.6.5) |
| The program is not running | Client Execute (2.2.2.3.1) | Asks for `\|\|` and the program's name, with its arguments, whose environment variables the server expands |
| The server answers | Server Execute Result (2.2.2.3.2) | Goes on, or says why it was refused |
| A window comes | New or Existing Window (2.2.1.3.1.2.1) | Maximises it (Client System Command, 2.2.2.6.3), if it can be, and gives it the keyboard (Client Activate, 2.2.2.6.1) |
| The last window is minimised | The same order | Restores it, and gives it the keyboard |
| The last window goes | Deleted Window (2.2.1.3.1.2.4), or a list without it | The page says the program is closed |

- **No work area is sent** (`SPI_SETWORKAREA`). Told one, a program went back to
  that size after the desktop had grown.
- **Other orders are read past**: window icons, notification icons, and the
  local move and size of a window, which the server is told this client does
  not do.
- **A window's title is not used**, and neither it nor what the program is
  started with is in a log line.

## Graphics

These are the picture formats a server may send, and what remo-client does
with each:

| Codec | Carried by | Status |
|---|---|---|
| [H.264](https://www.itu.int/rec/T-REC-H.264) [AVC420](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/5f12c20e-2ea1-4ad1-a2a0-019ee3893731) | [Graphics pipeline](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/) | Decoded by the browser's [WebCodecs](https://www.w3.org/TR/webcodecs/#videodecoder-interface) |
| [AVC444](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/844018a5-d717-4bc9-bddb-8b4d6be5dd3f), [AVC444v2](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/3b337b87-f478-4786-a63b-97794aa72075) | [Graphics pipeline](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/) | Main view decoded, at 4:2:0 colour |
| [Uncompressed](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/fb919fce-cc97-4d2b-8cf5-a737a00ef1a6) | [Graphics pipeline](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/) | Supported |
| [ZGFX](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/8b1145d0-d254-4a19-95cb-484dc715d154) bulk compression | [Graphics pipeline](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/) | Supported |
| [Interleaved RLE](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/b6a3f5c2-0804-4c10-9d25-a321720fd23e) | [Bitmap updates](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/cf8fed19-573e-4bc3-bd87-66d45d2a8af0) | 15, 16 and 24 bits per pixel |
| [Planar](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegdi/9b422f69-8e05-4c6d-b6fb-fa02ef75a8f2) | [Bitmap updates](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/cf8fed19-573e-4bc3-bd87-66d45d2a8af0) | 32 bits per pixel |
| [NSCodec](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpnsc/) | [Surface commands](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/397d6c54-a897-498d-933b-300fed41ec8c) | Supported |
| [ClearCodec](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/f6c8a114-eaba-489f-9626-f41ad27a19b1) | [Graphics pipeline](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/) | Decoded: the residual, bands and subcodec layers (raw, NSCodec, RLEX) and the glyph cache |
| [Planar](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/fb919fce-cc97-4d2b-8cf5-a737a00ef1a6) | [Graphics pipeline](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/) | RGB planes, with or without run-length coding and an alpha plane; YCoCg planes not decoded yet |
| [Alpha](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/4c14f2a6-a025-476f-aa33-30f1718bd015) | [Graphics pipeline](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/) | Not decoded yet |
| [Progressive](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/0796cf31-578c-4f47-b4d3-4f005eef63d3) | [Graphics pipeline](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/) | Decoded: simple tiles and progressive passes, the ordinary and the Reduce-Extrapolate transform, difference tiles |
| [RemoteFX](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdprfx/) | [Graphics pipeline](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/) | Not decoded yet |

A few things to know about how the picture is drawn:

- AVC444's second view, which carries the rest of the colour, is not
  combined yet, so its pictures are shown at 4:2:0 colour.
- A part of the screen sent in a format that is not decoded yet stays as it
  was.
- An H.264 picture is only painted in the rectangles its stream names, and
  as full-range BT.709 colour
  ([MS-RDPEGFX 3.3.8.3.1](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/954d7546-6873-4466-95c8-20a7569c43e5)).
- A video that a Windows server places inside its desktop is decoded by the
  browser and combined with the rest of the desktop, so scrolling or a
  cached piece of the desktop carries the video's pixels with it.
- The regions of one Progressive frame share their tiles
  ([MS-RDPEGFX 2.2.4.2.1.5](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/ffa9dcfc-610c-4cc5-86ba-d9435cfb37aa)).
- ClearCodec, Planar and Progressive are checked against what FreeRDP
  decodes the same bytes to, stream for stream, on recordings of Windows 10
  and 11, Windows Server 2019 and 2025, GNOME Remote Desktop 46 and 51, and
  xrdp 0.10.

## Sound

Sound is a setting of each connection, **Play remote audio**, which is off
by default. With it off, remo-client asks for no sound at all, and nothing
below is offered.

| Format | Status |
|---|---|
| [PCM](https://en.wikipedia.org/wiki/Pulse-code_modulation) | Always offered when Play remote audio is on, over [`rdpsnd` and `AUDIO_PLAYBACK_DVC`](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpea/40527932-258d-4664-bf5a-e569222e23ed) |
| [Opus](https://datatracker.ietf.org/doc/html/rfc6716) | Also offered when the browser's [`AudioDecoder`](https://www.w3.org/TR/webcodecs/#audiodecoder-interface) can decode it |
| Microphone | PCM, 16 bits, one or two channels, 8000 to 48000 Hz, over [`AUDIO_INPUT`](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeai/): see [devices from this computer](#devices-from-this-computer) |

- The server picks the format from those offered.
- A Windows server only sets sound up for a client that answers the start of
  [device redirection](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpefs/),
  which remo-client does, announcing a device only once you share one.
- A Windows server also waits until something plays before it sets sound
  up, so until then the speaker on the session bar waits too.

## Devices from this computer

You can use the camera, the microphone and other USB devices of the
computer in front of you in the session, each the way RDP carries it. A
browser cannot pass a webcam on as a USB device, since
[WebUSB](https://wicg.github.io/webusb/) refuses the video, audio, keyboard
and mouse, storage, smart card and wireless classes.

- Nothing is shared until you share it, in Settings, under Devices. The
  camera, the microphone, the printer, a folder and USB devices each have a
  group of their own, which says whether the remote computer takes it.
- A connection remembers whether it shares the camera and the microphone,
  and which ones, and whether it prints here, so its next session starts as
  you left it. A connection you have not used before shares nothing, and a
  folder and USB devices are picked for each session.
- The camera and the microphone are only turned on while an application on
  the remote computer uses them, and for a moment as you turn a switch on,
  when the browser asks you. Where the browser asks every time, it asks as
  you connect.
- The session bar shows a mark while a camera, a microphone, a USB device or
  a folder is shared, lit while the remote computer uses the camera or the
  microphone.

| Device | How | Format | Servers |
|---|---|---|---|
| Camera | [MS-RDPECAM](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpecam/), the camera read with [`getUserMedia`](https://www.w3.org/TR/mediacapture-streams/) | [H.264](https://www.itu.int/rec/T-REC-H.264) constrained baseline, encoded by the browser's [`VideoEncoder`](https://www.w3.org/TR/webcodecs/#videoencoder-interface), a sample each time the server asks | GNOME Remote Desktop 51, Windows 10 and 11 |
| Microphone | [MS-RDPEAI](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeai/), asked for with `INFO_AUDIOCAPTURE` in the Client Info PDU | PCM, 16 bits, as the server chooses from those offered; silence until you share it | GNOME Remote Desktop 51, Windows |
| Other USB devices | [MS-RDPEUSB](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeusb/), the device opened with WebUSB | The device's own transfers: control, bulk, interrupt and isochronous | Windows; Chromium's browsers alone, and only a device WebUSB opens (on Windows one with the WinUSB driver) |

### Printing to this computer

Turn on Print to this computer, in Settings, under Devices, and the remote
computer has a printer named remo. What is printed on it comes to your
browser as a PDF.

- The printer is announced over
  [MS-RDPEPC](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpepc/)
  with the driver Microsoft Print To PDF, which Windows already has, so
  Windows itself writes the PDF and nothing is installed there.
- A card over the remote desktop says the print is ready, with Open, Save
  and a cross. Nothing opens or is saved until you press one of them, since
  any program on the remote computer can print.
- A print is at most 128 MiB, and the browser holds 256 MiB of them until
  you save or dismiss them, or the session ends.
- Windows sets the paper size, often US Letter. Choose A4 in the print
  dialog if that is what you use.
- It works with Windows 10 and 11, and Windows Server 2016 and later. xrdp
  refuses a printer, and GNOME Remote Desktop has none.

### A folder of this computer's

Choose a folder, in Settings, under Devices, and programs on the remote
computer open its files from there, without you copying them over first.

- It goes as a drive over
  [MS-RDPEFS](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpefs/),
  the folder read through the browser's
  [File System Access](https://wicg.github.io/file-system-access/).
- It is read-only. Making, changing, renaming and deleting are refused.
- While it is shared, any program on the remote computer can read all of it,
  the folders inside it too. It is shared until you stop it or the session
  ends, it comes back with the session after a lost connection, and it is
  not remembered.
- Windows shows it under This PC, and at `\\tsclient`. With xrdp it is in
  `thinclient_drives` in your home folder. GNOME Remote Desktop takes no
  folder.
- Its name there is the first seven letters and digits of the folder's own,
  the most Windows reads whole.
- Only Chrome and Edge let a page read a folder, and not in Use all screens.
- A server asks for one thing at a time and waits for each answer, so many
  small files over a slow connection take a while. The clipboard sends such
  files faster.
- One rule of the specification is left out, as other RDP clients leave it
  out: the channel's long messages do not carry
  `CHANNEL_FLAG_SHOW_PROTOCOL`
  ([MS-RDPBCGR](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/),
  3.1.5.2.1), since Windows drops the folder at the first one that does.

### Smart card readers

A smart card reader is not among them. RDP carries one as
[MS-RDPESC](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpesc/),
which Windows and GNOME Remote Desktop 51 both take, but a web page has no
smart card API to answer it with: the
[Web Smart Card API](https://wicg.github.io/web-smart-card/) is a draft for
Isolated Web Apps on ChromeOS, and WebUSB refuses a reader.

## Clipboard

| Kind | Formats | Size limit |
|---|---|---|
| Text | [`CF_UNICODETEXT`](https://learn.microsoft.com/en-us/windows/win32/dataxchg/standard-clipboard-formats) | 2 MiB each way, or 8 or 32 MiB as the connection's Largest text says |
| Images | [PNG](https://www.w3.org/TR/png-3/), [JPEG](https://www.itu.int/rec/T-REC-T.81), [GIF](https://www.w3.org/Graphics/GIF/spec-gif89a.txt), [`CF_DIB`](https://learn.microsoft.com/en-us/windows/win32/dataxchg/standard-clipboard-formats), [`CF_DIBV5`](https://learn.microsoft.com/en-us/windows/win32/dataxchg/standard-clipboard-formats) | 32 MiB each way |
| Files | [`FileGroupDescriptorW`](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeclip/3570c2e4-cdd7-4460-8a7e-1a4595f5ebdc), [file contents](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeclip/cbc851d3-4e68-45f4-9292-26872a9209f2), folders | 256 MiB held in memory, more streamed to disk (below) |

- The formats are named as they are in a
  [Format List](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeclip/14e60d52-e0da-4e19-9455-e8643ff17673).
- `CF_DIBV5` keeps transparency.
- An image copied on the remote computer as JPEG or GIF arrives here as PNG,
  the only image type a browser can put on the clipboard.
- Files copied on the remote computer that add up to more than 256 MiB are
  saved straight to disk in Chrome, Edge and Firefox, a piece at a time.
  Such a copy can be saved, but not dragged into a folder. Safari holds at
  most 256 MiB.

## TLS

| What | Supported |
|---|---|
| Versions | [TLS 1.3](https://datatracker.ietf.org/doc/html/rfc8446), [TLS 1.2](https://datatracker.ietf.org/doc/html/rfc5246) |
| Cipher suites | [ECDHE](https://datatracker.ietf.org/doc/html/rfc8422) with [AEAD](https://datatracker.ietf.org/doc/html/rfc5116) only: [ChaCha20-Poly1305](https://datatracker.ietf.org/doc/html/rfc8439) first, then [AES-GCM](https://csrc.nist.gov/pubs/sp/800/38/d/final) |
| Key exchange groups | [X25519MLKEM768](https://datatracker.ietf.org/doc/html/rfc10024), [X25519](https://datatracker.ietf.org/doc/html/rfc7748), [secp256r1](https://www.secg.org/sec2-v2.pdf), [secp384r1](https://www.secg.org/sec2-v2.pdf) |
| Server keys | [RSA](https://datatracker.ietf.org/doc/html/rfc8017), [ECDSA](https://csrc.nist.gov/pubs/fips/186-5/final) [P-256 and P-384](https://csrc.nist.gov/pubs/sp/800/186/final), [Ed25519](https://datatracker.ietf.org/doc/html/rfc8032) |

- Key shares go out for both X25519MLKEM768 and X25519, so neither a
  post-quantum server nor an X25519-only one needs a second round trip.
- Every Windows server picks AES-GCM, whatever the browser offers first. Its
  records are then decrypted by the browser's own AES-GCM, from the
  [Web Cryptography API](https://www.w3.org/TR/webcrypto-2/#aes-gcm), which
  runs in the browser's native code rather than in WebAssembly. The few
  records the browser has not opened in time are decrypted by remo-client
  itself.

These are refused under every way of checking the server's certificate:

- a server that offers only [CBC](https://csrc.nist.gov/pubs/sp/800/38/a/final), static RSA or DHE suites;
- a server whose key is [ECDSA](https://csrc.nist.gov/pubs/fips/186-5/final) [P-521](https://csrc.nist.gov/pubs/sp/800/186/final), [ML-DSA](https://csrc.nist.gov/pubs/fips/204/final), or ECDSA in compressed form;
- an RSA key under 2048 bits (2041 in the browser, which rounds a key up to whole bytes) or over 8192, or one whose public exponent is not an odd number from 3 to 2^33 − 1;
- a certificate that is not X.509 version 3, or that carries a critical extension the checker does not know.

Under the default check, against the system's and your own certificate
authorities, a chain signed by an ECDSA P-521 or ML-DSA key is refused too.
GNOME Remote Desktop's RSA key is not affected by any of these.

The [proxy reference](proxy.md#the-rdp-servers-certificate) describes the
three ways of checking the server's certificate.
