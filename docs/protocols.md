# Protocols and formats in remo

What remo speaks, and how far: the specifications it is built to, the
graphics codecs it decodes, the sound and clipboard formats it offers, and
the TLS it negotiates with the remote computer. The
[README](../readme.md) says what remo is and how to run it, and
the [compatibility documentation](compatibility.md) names the servers and
browsers it works with.

remo is two programs. The web client runs in the browser and speaks RDP
itself, TLS included. The proxy hands the browser that client and relays its
connection to the RDP server as TLS records it cannot read. Everything below
is the web client's, but for the WebSocket between the two.

## Specifications

| Specification | What remo uses it for |
|---|---|
| [MS-RDPBCGR](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/) | The connection, input and output, channels, [redirection](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/df3d59e6-30a8-4a36-bd2d-9d11bcd96c3e) and [RDSTLS](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/1c38825f-e5dd-4e18-a1d7-0284dab92ec9) |
| [MS-CSSP](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-cssp/) | CredSSP: Network Level Authentication, bound to the server's key |
| [MS-NLMP](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-nlmp/) | NTLMv2 inside CredSSP, with a message integrity code |
| [MS-RDPELE](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpele/) | Licensing: a server that licenses the client at once (a valid-client error alert, a new or upgraded licence) is taken; one that asks for a client licence (a license request or a platform challenge) is refused, since the client half of the protocol is not implemented |
| [MS-RDPEGFX](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/) | The graphics pipeline: surfaces, cache, H.264, frame acknowledgements, ZGFX |
| [MS-RDPEDYC](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpedyc/) | Dynamic virtual channels |
| [MS-RDPEDISP](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpedisp/) | Resolution, scale and monitor layout during a session |
| [MS-RDPECLIP](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeclip/) | The clipboard: text, images and files |
| [MS-RDPEA](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpea/) | Sound from the remote computer |
| [MS-RDPECAM](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpecam/) | A camera of this computer's, in the session |
| [MS-RDPEAI](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeai/) | A microphone of this computer's, in the session |
| [MS-RDPEUSB](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeusb/) | Other USB devices of this computer's, in the session (Windows servers) |
| [MS-RDPEFS](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpefs/) | Device redirection's initialization alone, with no device announced: a Windows server sets sound up only for a client that answers it |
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

## Graphics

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

AVC444's auxiliary chroma view is not combined yet. A part of the screen a
server sends in a codec not decoded yet stays as it was. An H.264 picture is
painted in the rectangles its stream names (regionRects), as full-range
BT.709 ([MS-RDPEGFX 3.3.8.3.1](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/954d7546-6873-4466-95c8-20a7569c43e5)).
A video a Windows server codes inside its desktop is decoded by the browser
and composed with the bitmaps around it, so a scroll or a cached piece of
the desktop carries the video's pixels with it. The regions of one
Progressive frame share their tiles
([MS-RDPEGFX 2.2.4.2.1.5](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpegfx/ffa9dcfc-610c-4cc5-86ba-d9435cfb37aa)).
ClearCodec, Planar
and Progressive are held, stream for stream, to what FreeRDP decodes the
same bytes to, on recordings of Windows 10 and 11, Windows Server 2019 and
2025, gnome-remote-desktop 46 and 51 and xrdp 0.10 (`make gfx_replay`).

## Sound

Sound is a setting of each connection, Play remote audio, off by default.
With it off the web client asks for no sound channel and nothing below is
offered.

| Format | Status |
|---|---|
| [PCM](https://en.wikipedia.org/wiki/Pulse-code_modulation) | Always offered when Play remote audio is on, over [`rdpsnd` and `AUDIO_PLAYBACK_DVC`](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpea/40527932-258d-4664-bf5a-e569222e23ed) |
| [Opus](https://datatracker.ietf.org/doc/html/rfc6716) | Also offered when the browser's [`AudioDecoder`](https://www.w3.org/TR/webcodecs/#audiodecoder-interface) can decode it |
| Microphone | PCM, 16 bits, one or two channels, 8000 to 48000 Hz, over [`AUDIO_INPUT`](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeai/): see Devices from this computer |

The server picks the format from those offered. A Windows server sets
sound up only for a client that answers
[device redirection](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpefs/)'s
initialization, which the web client does, announcing no device, and only
once something plays there: until then the speaker on the session bar
waits.

## Devices from this computer

A camera, a microphone and other USB devices of the computer in front of you
can be used in the session, each the way RDP carries it: a browser cannot
forward a webcam as a USB device, since
[WebUSB](https://wicg.github.io/webusb/) refuses the video, audio, keyboard
and mouse, storage, smart card and wireless classes. Nothing is shared until
you share it in Settings, under Devices, where the camera, the microphone and
USB devices each have a group of their own that says whether the remote
computer takes it. A connection remembers whether it shares the camera and
the microphone, and which, so its next session starts as you left it; a
connection you have not used before starts with neither, and USB devices are
picked each session. The camera and the microphone are turned on only while
an application on the remote computer uses them, and for a moment as you
turn a switch on, when the browser asks you; where the browser asks every
time, it asks as you connect. The session bar shows a mark while anything is
shared, lit while it is in use.

| Device | How | Format | Servers |
|---|---|---|---|
| Camera | [MS-RDPECAM](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpecam/), the camera read with [`getUserMedia`](https://www.w3.org/TR/mediacapture-streams/) | [H.264](https://www.itu.int/rec/T-REC-H.264) constrained baseline, encoded by the browser's [`VideoEncoder`](https://www.w3.org/TR/webcodecs/#videoencoder-interface), a sample each time the server asks | gnome-remote-desktop 51, Windows 10 and 11 |
| Microphone | [MS-RDPEAI](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeai/), asked for with `INFO_AUDIOCAPTURE` in the Client Info PDU | PCM, 16 bits, as the server chooses from those offered; silence until you share it | gnome-remote-desktop 51, Windows |
| Other USB devices | [MS-RDPEUSB](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeusb/), the device opened with WebUSB | The device's own transfers: control, bulk, interrupt and isochronous | Windows; Chromium's browsers alone, and only a device WebUSB opens (on Windows one with the WinUSB driver) |

A smart card reader is not among them. RDP carries one as
[MS-RDPESC](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpesc/),
the smart card calls themselves over the device redirection channel, which
Windows and gnome-remote-desktop 51 take; but a web page has no smart card
API to answer them with (the [Web Smart Card API](https://wicg.github.io/web-smart-card/)
is a draft for Isolated Web Apps on ChromeOS), and WebUSB refuses a reader.

## Clipboard

| Kind | Formats | Size limit |
|---|---|---|
| Text | [`CF_UNICODETEXT`](https://learn.microsoft.com/en-us/windows/win32/dataxchg/standard-clipboard-formats) | 2 MiB each way, or 8 or 32 MiB as the connection's Largest text says |
| Images | [PNG](https://www.w3.org/TR/png-3/), [JPEG](https://www.itu.int/rec/T-REC-T.81), [GIF](https://www.w3.org/Graphics/GIF/spec-gif89a.txt), [`CF_DIB`](https://learn.microsoft.com/en-us/windows/win32/dataxchg/standard-clipboard-formats), [`CF_DIBV5`](https://learn.microsoft.com/en-us/windows/win32/dataxchg/standard-clipboard-formats) | 32 MiB each way |
| Files | [`FileGroupDescriptorW`](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeclip/3570c2e4-cdd7-4460-8a7e-1a4595f5ebdc), [file contents](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeclip/cbc851d3-4e68-45f4-9292-26872a9209f2), folders | 256 MiB held in memory, more streamed to disk (below) |

The formats are named as in a [Format List](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpeclip/14e60d52-e0da-4e19-9455-e8643ff17673);
`CF_DIBV5` keeps transparency. An image copied on the remote computer as JPEG
or GIF arrives here as PNG, the one image type a browser can put on the
clipboard.

A copy of files from the remote computer larger than 256 MiB is saved
straight to disk in Chrome, Edge and Firefox, range by range; such a copy can
be saved but not dragged into a folder. Safari holds at most 256 MiB.

## TLS

| | Supported |
|---|---|
| Versions | [TLS 1.3](https://datatracker.ietf.org/doc/html/rfc8446), [TLS 1.2](https://datatracker.ietf.org/doc/html/rfc5246) |
| Cipher suites | [ECDHE](https://datatracker.ietf.org/doc/html/rfc8422) with [AEAD](https://datatracker.ietf.org/doc/html/rfc5116) only: [ChaCha20-Poly1305](https://datatracker.ietf.org/doc/html/rfc8439) first, then [AES-GCM](https://csrc.nist.gov/pubs/sp/800/38/d/final) |
| Key exchange groups | [X25519MLKEM768](https://datatracker.ietf.org/doc/html/rfc10024), [X25519](https://datatracker.ietf.org/doc/html/rfc7748), [secp256r1](https://www.secg.org/sec2-v2.pdf), [secp384r1](https://www.secg.org/sec2-v2.pdf) |
| Server keys | [RSA](https://datatracker.ietf.org/doc/html/rfc8017), [ECDSA](https://csrc.nist.gov/pubs/fips/186-5/final) [P-256 and P-384](https://csrc.nist.gov/pubs/sp/800/186/final), [Ed25519](https://datatracker.ietf.org/doc/html/rfc8032) |

Key shares go out for X25519MLKEM768 and X25519, so neither a post-quantum
server nor an X25519-only one needs a second round trip.

A server that takes AES-GCM, as every Windows server does whatever the
browser offers first, has its records decrypted by the browser's own AES-GCM
([Web Cryptography API](https://www.w3.org/TR/webcrypto-2/#aes-gcm)), which
runs in the browser's native code, wherever the browser has opened a record
ahead of the TLS client; the TLS client's own software AES decrypts the rest.

Refused, under every way of checking the server's certificate:

- a server that offers only [CBC](https://csrc.nist.gov/pubs/sp/800/38/a/final), static RSA or DHE suites;
- a server whose key is [ECDSA](https://csrc.nist.gov/pubs/fips/186-5/final) [P-521](https://csrc.nist.gov/pubs/sp/800/186/final), [ML-DSA](https://csrc.nist.gov/pubs/fips/204/final), or ECDSA in compressed form;
- an RSA key under 2048 bits (2041 in the browser, which rounds a key up to whole bytes) or over 8192, or one whose public exponent is not an odd number from 3 to 2^33 − 1;
- a certificate that is not X.509 version 3, or that carries a critical extension the checker does not know.

Under the default check, against the system's and your own CAs, a chain
signed by an ECDSA P-521 or ML-DSA key is refused too. gnome-remote-desktop's
RSA key is not affected.
