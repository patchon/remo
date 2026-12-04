# A camera, a microphone and USB devices from this computer

Decided 2026-12-03, the maintainer's ask: to use this computer's USB devices, and its webcam, in
the remote session. They chose, from the three ways below, all three, the camera first.

## 1. What a browser can and cannot forward

- **A webcam cannot go as a USB device from a browser.** WebUSB (the one way a page reaches USB)
  refuses the interface classes that matter here, its *protected interface classes*: audio (0x01),
  HID (0x03), mass storage (0x08), smart card (0x0B), video (0x0E), audio/video (0x10) and
  wireless controller (0xE0) (WebUSB, "Protected interface classes"), and this computer's own
  driver has the camera besides. So the camera goes the way RDP carries a camera.
- **RDP carries a camera as a camera: MS-RDPECAM**, the Video Capture Virtual Channel Extension.
  The page reads the webcam (`getUserMedia`), encodes it to H.264 (WebCodecs' `VideoEncoder`), and
  the server makes a camera of it inside the session. gnome-remote-desktop 51.0 has it (read on
  testhost: its daemon carries `RDCamera_Device_Enumerator`, a camera device and a software H.264
  decoder that takes I and P slices alone), and so do Windows 10 and 11.
- **RDP carries a microphone as a microphone: MS-RDPEAI**, the Audio Input Redirection Virtual
  Channel Extension (`AUDIO_INPUT`). gnome-remote-desktop 51.0 opens it only for a client whose
  Client Info PDU sets `INFO_AUDIOCAPTURE` (`grd-session-rdp.c`, FreeRDP's `AudioCapture`), as
  Windows does; it takes PCM and A-law.
- **RDP carries other USB devices as USB: MS-RDPEUSB** (`URBDRC`), RemoteFX USB redirection, which
  Windows has and gnome-remote-desktop and xrdp do not. From a browser it reaches only what WebUSB
  opens: a device outside the protected classes, which on Windows also needs the WinUSB driver and
  on Linux and macOS no kernel driver of its own, in Chromium's browsers alone. A development
  board, a programmer, a vendor dongle: never a webcam, a microphone, a keyboard, a mouse, a disk
  or a smart card. The page says so where a device is added.

## 2. One rule for all three: offered by the server, shared by the person

- The page asks for each channel at Connect only where this browser can serve it (the camera:
  `getUserMedia` and an H.264 `VideoEncoder`; the microphone: `getUserMedia` and `AudioWorklet`;
  USB: `navigator.usb`), as connect options `camera`, `microphone` and `usb`. Core then accepts the
  channel when the server opens it (BUG-024's list grows by four names) and, for the microphone,
  sets `INFO_AUDIOCAPTURE` in Client Info.
- **Accepting a channel shares nothing.** A camera exists in the session only once the person turns
  Share camera on in a session (a Device Added Notification); a microphone sends silence until the
  person turns Share microphone on; a USB device goes only once the person picks it in the
  browser's own chooser. Each stops at a switch, at Disconnect and at the session's end, and the
  browser's own indicator shows a camera or microphone in use as it does for any page.
- **What a device carries is the person's, as the clipboard is**: camera pictures, microphone sound
  and the bytes of a USB transfer are never logged at any level, stored or shown, but the camera's
  own preview and the microphone's level meter in the popover, which the person sees of
  themselves. Lines and Statistics say states, formats, counts, sizes and rates. Core's types that
  carry such bytes print their lengths in `Debug`.
- The bar gets one button, Share devices (`#devicesBtn`), shown once the remote desktop has opened
  any of the three channels, marked live (the accent picture, `data-live`) while anything is
  shared, its popover (`#devicesMenu`) holding a group for each channel the server opened.

## 3. The camera (MS-RDPECAM)

- The server opens `RDCamera_Device_Enumerator`; the client sends a Select Version Request
  (2.2.2.1, version 2) and reads the Select Version Response. Core then says the enumerator is
  ready (`CameraEvent::Ready`), and the page shows the Camera group.
- Share camera on: the page opens the camera, works out the media types it offers (H.264 at the
  standard sizes the camera's capabilities reach, at its frame rate, `DecodingRequired`), and asks
  core to add it with an id the page chose. Core sends a Device Added Notification (2.2.2.3) naming
  a channel `RDCamera_Device_<id>`, accepts that name when the server opens it, and answers the
  device's requests itself: Activate, Stream List (one colour capture stream), Media Type List and
  Current Media Type from the page's list, Property List (none), Deactivate. Start Streams tells
  the page the media type to encode (`CameraEvent::Started`); each Sample Request
  (`CameraEvent::SampleWanted`) is answered with one access unit the page encodes for it (Sample
  Response, 2.2.3.13), so the H.264 stream has no gap whatever the server's pace; Stop Streams
  stops the encoder, and the camera with it once no stream runs.
- The encoder: constrained baseline (`avc1.42E0xx`, the level from the size and rate), Annex B,
  `latencyMode: 'realtime'`, a keyframe at the first sample after Start Streams and every 2 s. A
  sample the encoder cannot make is a Sample Error Response.
- Share camera off: Device Removed Notification (2.2.2.4), the camera stopped.

## 4. The microphone (MS-RDPEAI)

- The server opens `AUDIO_INPUT` and sends Version; core answers with its Version and, to the
  server's Sound Formats, the formats of the server's list the page can make: PCM, 16 bits, one or
  two channels, 8000 to 48000 Hz. An Open (2.2.2.3) is `MicEvent::Open` with the format and the
  frames a packet; core answers the Open with a Format Change and the Open Reply (as FreeRDP's
  client does) and the page sends a packet at a time (`microphone_data`, an Incoming Data PDU and a
  Data PDU each).
- Before the person shares, the page sends silence of the open format, so an application recording
  in the session gets a microphone that is quiet rather than one that fails; the popover says the
  remote desktop is listening and the bar says so once as news.
- gnome-remote-desktop 51.0 (read in its `grd-rdp-dvc-audio-input.c`) opens the channel only
  while an application in the session records from its PipeWire source and closes it when the
  recording stops, so `Ready` and `Open` come together for each recording, and the Microphone
  group shows while something records and stays for the session once shown. It offers A-law and
  PCM, two channels at 44100 Hz, and asks for 441 frames (10 ms) a packet: about 1.4 Mbit/s of
  PCM upstream, which A-law would halve (not built). It ends its audio input for the rest of the
  connection at any misstep: no Open Reply within 10 s, a client Sound Formats or Data PDU not
  behind an Incoming Data PDU, no exact format match, a Format Change of the client's own, an Open
  Reply that fails. Core never makes one of these: it answers at once, in that order.
- The browser's capture: `getUserMedia` with its echo cancellation, noise suppression and gain
  control on, an `AudioWorklet` (`static/mic-worklet.mjs`) handing the page each block, resampled to
  the open rate and channels and converted to 16-bit PCM in pure functions.

## 5. USB devices (MS-RDPEUSB)

- Every channel is named `URBDRC`: the first the server opens is the control channel (capabilities,
  `CHANNEL_CREATED`), each later one a device's, opened for a client's ADD_VIRTUAL_CHANNEL.
- Add a device: the browser's chooser (`navigator.usb.requestDevice`), the page opens the device,
  reads its device, configuration and string descriptors with standard GET_DESCRIPTOR control
  transfers, and asks core to add it with an id the page chose. Core sends ADD_VIRTUAL_CHANNEL,
  and on the next `URBDRC` channel the server opens, its ADD_DEVICE (2.2.4.2: instance, hardware
  and compatibility ids made from the descriptors).
- The server's requests (IO_CONTROL, INTERNAL_IO_CONTROL, QUERY_DEVICE_TEXT, TRANSFER_IN_REQUEST,
  TRANSFER_OUT_REQUEST and their TS_URBs, 2.2.6 to 2.2.9) are core's to read: what it can answer
  alone (port status, frame number, device text, a pipe's handle) it answers; what needs the device
  it hands the page as one operation (`UsbOp`: select a configuration or an interface's alternate
  setting, a control, bulk or interrupt transfer either way, an isochronous one, clear a halt,
  reset), which the page runs with WebUSB and answers (`usb_complete`), and core builds the
  completion the URB's function calls for. A standard SET_CONFIGURATION or SET_INTERFACE sent as a
  control transfer goes as the WebUSB call that does it, since WebUSB refuses them as transfers.
- A device removed by the page closes its channel; a server's RETRACT_DEVICE ends it here.

## 6. Interfaces

Core keeps one hub a protocol, each sans-I/O and keyed by the dynamic channel's id; `drdynvc`
accepts a name when the hub wants it and routes the channel's data to it, and the session's
methods wrap what a hub answers in DVC PDUs (`wrap_data_pdus`) on `drdynvc`.

- `protocol::rdpecam::CameraHub`: `wants(name)`, `opened(ch, name)`, `process(ch, data)`,
  `closed(ch)`, `add_camera(id, name, media_types)`, `remove_camera(id)`, `sample(id, stream,
  bytes)`, `sample_failed(id, stream)`; events `Ready`, `Gone`, `Activated`, `Started`, `SampleWanted`,
  `Stopped`, `Deactivated`.
- `protocol::rdpeai::AudioInput`: `opened(ch)`, `process(data)`, `closed()`, `data(bytes)`; events
  `Ready`, `Open`, `FormatChanged`, `Closed`.
- `protocol::rdpeusb::UsbHub`: `opened(ch)`, `process(ch, data)`, `closed(ch)`, `add_device(id,
  info)`, `remove_device(id)`, `complete(id, request, completion)`; events `Ready`, `Gone`, `Added`,
  `Request`, `Cancel`, `Retracted`.
- `LoginOptions::{camera, microphone, usb}`, kept by `follow()` and `rejoin()`; `RdpEvent::{Camera,
  Microphone, Usb}`.
- The wasm: connect options `camera`, `microphone`, `usb` with callbacks `onCamera`,
  `onMicrophone`, `onUsb`; the controller's `add_camera`, `remove_camera`, `camera_sample`,
  `camera_sample_failed`, `microphone_data`, `usb_add`, `usb_remove`, `usb_complete`, each through
  the input queue.

## 7. How it is checked

- Core: each PDU of the three specifications built and read, the annotated dumps of each spec's
  section 4 as fixtures, proptests of every reader over arbitrary bytes and of each round trip, and
  each hub's sequences (the spec's and gnome-remote-desktop's, read in its 51.0 source).
- The page: pure helpers under `make test_js` (media types, H.264 levels, PCM conversion and
  resampling, the WebUSB operations with a fake device).
- Live (the test suite, `tools/suite/live.py`): `camera`, the harness's Chrome feeding a computed
  picture as its fake camera and the guest's stage scene showing the camera it gets, read back off
  the remote screen frame counter by frame counter; `microphone`, a computed tone as the fake
  microphone and the scene's own reading of its frequencies; `usb`, a virtual device made on this
  computer with the kernel's dummy controller and FunctionFS, echoing what it is sent, held to the
  guest's own reading of it. Each with a fault it has to see: `--alter-camera`, `--alter-tone`,
  `--alter-usb`.
- In the lab: gnome-remote-desktop 51.0 (lab-grd-fedora) for the camera and the microphone, the
  Windows guests for all three.

## 8. Not covered

- A camera's own controls (MS-RDPECAM's properties): the list is empty.
- Several cameras at once: the page shares one; core takes several.
- A USB device in a class WebUSB protects, and so any webcam, microphone, keyboard, mouse, disk or
  smart card as USB: not possible from a browser.
- Firefox and Safari: best effort (no WebUSB; Safari's `VideoEncoder` H.264 untested).

## 9. What the lab showed (2026-12-04)

Each check run in the lab from this branch, and its fault run, which has to fail:

| Check | Server | Result | Fault run |
|---|---|---|---|
| `camera` | gnome-remote-desktop 51.0 (lab-grd-fedora) | pass: 180 frame numbers in 6 s, 30 a second, the longest standing 99 ms; from the page's encoder to the screen 51 ms at the median, 68 at 95 in 100 | `--alter-camera` fails |
| `microphone` | gnome-remote-desktop 51.0 | pass: 439 and 879 Hz while shared, silence before and after, the tone 102 ms after Share microphone | `--alter-tone` fails |
| `microphone` | Windows 11 | pass: 441 and 877 Hz, the tone 22 ms after Share microphone | |
| `usb` | Windows 10 (Plug and Play redirection allowed by policy) | pass: the device under WinUSB, every echo, the counter and the vendor requests as the device computes them | `--alter-usb` fails |
| `camera` | Windows 11 | fails: see below | |

What the runs found, each fixed and held by a test:

- A microphone engine's `close()` lets the microphone go but keeps its packets coming as silence:
  the page closed the silence engine when the person shared and the two streams went on together,
  which gnome-remote-desktop's rate matching played off pitch (440 Hz heard as 422). The page
  stops an engine before letting it go.
- A Windows server opens a camera's channel more than once at a time; the camera hub took the
  second for a replacement and closed the first, and the page took a deactivation for the camera
  lost. The hub holds each channel, what the frontend hears is the camera's own state, and a
  deactivated camera stays shared.
- The Remote Desktop USB Hub reads no Microsoft OS descriptor: a vendor device came up with no
  driver until core named `USB\MS_COMP_WINUSB` among its compatible ids.
- WebUSB cannot abort one transfer: a read Windows cancelled by its own timeout took the device's
  next answer, and every read after it came back short by it. Its late answer now goes to the
  endpoint's next read.

Open:

- **A camera on Windows 11 never streams.** The server asks for the stream list, media types,
  current media type and properties, all answered, and its frame server sets the output to NV12
  and waits five seconds for a stream that no Start Streams Request asks the client for, then
  starts over; Edge says `NotReadableError`. Windows' H.264 decoder is there. Neither the stream's
  shareable flag nor the channels held changed it. Next: a FreeRDP client with a real camera
  against the same guest, to see what Windows asks of a client it streams from.
- **gnome-remote-desktop's microphone gives no sound for a whole recording, at some recording
  starts, and it is its own doing** (SC-39 of `docs/audit/2026-11-16-server-compatibility.md`):
  7 of 15 runs were silent on the morning of 2026-12-04 and 1 of 8 that afternoon; in each the
  page sent the sound and the protocol ran as in a run that works, and the guest's source node
  gave a second listener nothing, at whose link gnome-remote-desktop logged a PipeWire error and
  shut its audio input for the connection. **The cause, traced the same afternoon, is a PipeWire
  race that gnome-remote-desktop's stream walks into by asking to be suspended when idle**
  (`node.suspend-on-idle`): a recorder that pauses and resumes its capture within milliseconds
  of starting it, as Firefox does, leaves the source running with no format on its ports. It is
  settled before `AUDIO_INPUT` is opened and was made with PipeWire's tools alone, so nothing a
  client does changes it; a stream rule in the remote desktop's PipeWire configuration that
  turns the property off for that node removed it (0 silent of 48 recording starts against 4 of
  33, and the `microphone` check 0 of 12 against 1 of 8, then 0 of 20 with the rule where
  every account reads it, `/etc/pipewire/client.conf.d/`). gnome-remote-desktop reads it at each
  connection, so nothing is restarted for it; the readme's Compatibility gives it, and testhost and
  the lab's guest have it since the same day. The channel opened twice, taken for the cause on
  the first night ("once in four runs"), is not: a run with two channels within 5 ms played the
  tones whole. On a server without the rule, a person reconnects.
- Windows Server 2019 and 2025 open no camera and no USB channel without the Remote Desktop
  Session Host role; Windows 10 and 11 open `URBDRC` only with the policy "Do not allow supported
  Plug and Play device redirection" disabled and Remote Desktop Services restarted.

