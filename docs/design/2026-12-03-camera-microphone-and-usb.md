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
  the server makes a camera of it inside the session. GNOME Remote Desktop 51.0 has it (read on
  testhost: its daemon carries `RDCamera_Device_Enumerator`, a camera device and a software H.264
  decoder that takes I and P slices alone), and so do Windows 10 and 11.
- **RDP carries a microphone as a microphone: MS-RDPEAI**, the Audio Input Redirection Virtual
  Channel Extension (`AUDIO_INPUT`). GNOME Remote Desktop 51.0 opens it only for a client whose
  Client Info PDU sets `INFO_AUDIOCAPTURE` (`grd-session-rdp.c`, FreeRDP's `AudioCapture`), as
  Windows does; it takes PCM and A-law.
- **RDP carries other USB devices as USB: MS-RDPEUSB** (`URBDRC`), RemoteFX USB redirection, which
  Windows has and GNOME Remote Desktop and xrdp do not. From a browser it reaches only what WebUSB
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
  Share camera on (a Device Added Notification); a microphone sends silence until the
  person turns Share microphone on; a USB device goes only once the person picks it in the
  browser's own chooser. Each stops at a switch, at Disconnect and at the session's end, and the
  browser's own indicator shows a camera or microphone in use as it does for any page. Since
  2026-12-04 the two switches are the connection's, as the person left them (section 11): a
  connection whose switch is on shares the device at each sign-in without being asked again, and
  that is still the person's doing, once.
- **What a device carries is the person's, as the clipboard is**: camera pictures, microphone sound
  and the bytes of a USB transfer are never logged at any level, stored or shown, but the camera's
  own preview and the microphone's level meter where the person shares them, which they see of
  themselves. Lines and Statistics say states, formats, counts, sizes and rates. Core's types that
  carry such bytes print their lengths in `Debug`.
- Each is shared from the session window's Settings, under Devices, a group a device (section 10,
  the maintainer's ask of 2026-12-04). Until then the bar had one button, Share devices, shown
  once the remote desktop had opened any of the three channels, its popover holding a group for
  each channel the server opened.

## 3. The camera (MS-RDPECAM)

- The server opens `RDCamera_Device_Enumerator`; the client sends a Select Version Request
  (2.2.2.1, version 2) and reads the Select Version Response. Core then says the enumerator is
  ready (`CameraEvent::Ready`), and the page's Share camera can be turned on.
- Share camera on: the page opens the camera, works out the media types it offers (H.264 at the
  standard sizes the camera's capabilities reach, at its frame rate, `DecodingRequired`), and asks
  core to add it with an id the page chose. Core sends a Device Added Notification (2.2.2.3) naming
  a channel `RDCamera_Device_<id>`, accepts that name when the server opens it, and answers the
  device's requests itself: Activate, Stream List (one colour capture stream), Media Type List and
  Current Media Type from the page's list, Property List (none), Deactivate. Start Streams tells
  the page the media type to encode (`CameraEvent::Started`); each Sample Request
  (`CameraEvent::SampleWanted`) is answered with one access unit the page encodes for it (Sample
  Response, 2.2.3.13), so the H.264 stream has no gap whatever the server's pace; Stop Streams
  stops the encoder, and the camera with it once no stream runs. A server may open the camera's
  channel several times over and send these on whichever it likes, as Windows does (section 9):
  the device's state is the camera's, and a sample answers its request on the channel that asked.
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
  in the session gets a microphone that is quiet rather than one that fails; the Microphone group
  says the remote desktop is listening and the bar says so once as news.
- GNOME Remote Desktop 51.0 (read in its `grd-rdp-dvc-audio-input.c`) opens the channel only
  while an application in the session records from its PipeWire source and closes it when the
  recording stops, so `Ready` and `Open` come together for each recording, which is why Share
  microphone can be turned on before either (section 10). It offers A-law and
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
  each hub's sequences (the spec's and GNOME Remote Desktop's, read in its 51.0 source).
- The page: pure helpers under `make test_js` (media types, H.264 levels, PCM conversion and
  resampling, the WebUSB operations with a fake device).
- Live (the test suite, `tools/suite/live.py`): `camera`, the harness's Chrome feeding a computed
  picture as its fake camera and the guest's stage scene showing the camera it gets, read back off
  the remote screen frame counter by frame counter; `microphone`, a computed tone as the fake
  microphone and the scene's own reading of its frequencies; `usb`, a virtual device made on this
  computer with the kernel's dummy controller and FunctionFS, echoing what it is sent, held to the
  guest's own reading of it. Each with a fault it has to see: `--alter-camera`, `--alter-tone`,
  `--alter-usb`. Since section 11 the `camera` check also holds the session bar's mark to be
  there, a camera and lit while the guest takes pictures, and gone once Share camera is off; and
  with `--remembered` the connection is saved before the sign-in as one that shares its camera,
  no switch is pressed and the page has to share it itself, `--forgotten` (the switch saved off)
  being the fault that has to fail.
- In the lab: GNOME Remote Desktop 51.0 (lab-grd-fedora) for the camera and the microphone, the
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
| `camera` | GNOME Remote Desktop 51.0 (lab-grd-fedora) | pass: 180 frame numbers in 6 s, 30 a second, the longest standing 99 ms; from the page's encoder to the screen 51 ms at the median, 68 at 95 in 100 | `--alter-camera` fails |
| `microphone` | GNOME Remote Desktop 51.0 | pass: 439 and 879 Hz while shared, silence before and after, the tone 102 ms after Share microphone | `--alter-tone` fails |
| `microphone` | Windows 11 | pass: 441 and 877 Hz, the tone 22 ms after Share microphone | |
| `usb` | Windows 10 (Plug and Play redirection allowed by policy) | pass: the device under WinUSB, every echo, the counter and the vendor requests as the device computes them | `--alter-usb` fails |
| `camera` | Windows 11 | pass, since the evening of 2026-12-04 (below), 4 runs of 4: 180 frame numbers in 6 s, 30 a second, the longest standing 57 to 67 ms; from the page's encoder to the screen 21 to 32 ms at the median; `--remembered` passes | `--alter-camera` fails, and `--forgotten` |
| `camera` | Windows 10 | pass, the same evening: 157 frame numbers in 6 s, 26 a second, the longest standing 150 ms; from the page's encoder to the screen 53 ms at the median, 70 at 95 in 100 | |

What the runs found, each fixed and held by a test:

- A microphone engine's `close()` lets the microphone go but keeps its packets coming as silence:
  the page closed the silence engine when the person shared and the two streams went on together,
  which GNOME Remote Desktop's rate matching played off pitch (440 Hz heard as 422). The page
  stops an engine before letting it go.
- A Windows server opens a camera's channel more than once at a time; the camera hub took the
  second for a replacement and closed the first, and the page took a deactivation for the camera
  lost. The hub holds each channel, what the frontend hears is the camera's own state, and a
  deactivated camera stays shared.
- **A Windows server uses a camera's channels as one device**, which is why no camera on Windows 11
  streamed until the evening of 2026-12-04. Read whole, the trace of a failing run has four
  channels by the camera's one name. Two come as the camera is announced and again whenever
  something looks at it: on one Activate, Stream List, Media Type List and Current Media Type, on
  the other Activate and Property List, each then deactivated and closed. When Edge opens the
  camera a third comes, on which the same four requests are followed by the Start Streams Request,
  and a fourth, on which no Activate ever comes, for the Sample Requests. The hub kept the device's
  state (MS-RDPECAM 3.1.1) a channel, so each Sample Request was a deactivated device's and was
  answered with a Sample Error Response; Windows waited five seconds for a first sample, deactivated
  the third channel and began again, for as long as the application asked, and Edge said
  `NotReadableError`. The state is the camera's now, whichever channel a request comes on, as
  FreeRDP's client keeps it: a channel holds only the activations made on it, a sample answers its
  request on the channel that asked, and the stream ends at a Stop Streams Request, when the
  channel that started it is deactivated or closed (Windows sends no Stop Streams), or when no
  channel holds the camera activated any more, so that another look at a streaming camera, two
  channels opened, asked and closed, leaves its stream alone. The first night's reading, that no
  Start Streams Request came, was of runs before the hub held every channel; with them held the
  request came, and the fourth channel's refusals went unread until that evening.
- The Remote Desktop USB Hub reads no Microsoft OS descriptor: a vendor device came up with no
  driver until core named `USB\MS_COMP_WINUSB` among its compatible ids.
- WebUSB cannot abort one transfer: a read Windows cancelled by its own timeout took the device's
  next answer, and every read after it came back short by it. Its late answer now goes to the
  endpoint's next read.

Open:

- **GNOME Remote Desktop's microphone gives no sound for a whole recording, at some recording
  starts, and it is its own doing** (SC-39 of `docs/audit/2026-11-16-server-compatibility.md`):
  7 of 15 runs were silent on the morning of 2026-12-04 and 1 of 8 that afternoon; in each the
  page sent the sound and the protocol ran as in a run that works, and the guest's source node
  gave a second listener nothing, at whose link GNOME Remote Desktop logged a PipeWire error and
  shut its audio input for the connection. **The cause, traced the same afternoon, is a PipeWire
  race that GNOME Remote Desktop's stream walks into by asking to be suspended when idle**
  (`node.suspend-on-idle`): a recorder that pauses and resumes its capture within milliseconds
  of starting it, as Firefox does, leaves the source running with no format on its ports. It is
  settled before `AUDIO_INPUT` is opened and was made with PipeWire's tools alone, so nothing a
  client does changes it; a stream rule in the remote desktop's PipeWire configuration that
  turns the property off for that node removed it (0 silent of 48 recording starts against 4 of
  33, and the `microphone` check 0 of 12 against 1 of 8, then 0 of 20 with the rule where
  every account reads it, `/etc/pipewire/client.conf.d/`). GNOME Remote Desktop reads it at each
  connection, so nothing is restarted for it; the readme's Compatibility gives it, and testhost and
  the lab's guest have it since the same day. The channel opened twice, taken for the cause on
  the first night ("once in four runs"), is not: a run with two channels within 5 ms played the
  tones whole. On a server without the rule, a person reconnects.
- Windows Server 2019 and 2025 open no camera and no USB channel without the Remote Desktop
  Session Host role; Windows 10 and 11 open `URBDRC` only with the policy "Do not allow supported
  Plug and Play device redirection" disabled and Remote Desktop Services restarted.

## 10. Shared from Settings, not from the bar (2026-12-04)

The maintainer, having used it on testhost the morning after: "I prefer to have it under settings
rather in the floating bar though, we try to keep that minimal", and of the camera and the
microphone, "Is it separate settings ... if so we should design it that way". They are: two
channels, two switches, neither following the other. So:

- **The bar has no Share devices button.** The session window's Settings has a topic, **Devices**,
  after Clipboard (`#navDevices`, `#paneDevices`). That morning it was a session's alone, nothing of
  it stored and so nothing to set before connecting (`SESSION_ONLY_TOPICS` in `store.mjs`); the same
  day's section 11 made the two switches the connection's, the topic the card's window's too, and
  that list went.
- **A group a device, each a setting of its own**: Camera, Microphone and USB devices, in that
  order, each under its own heading with its own switch or list, its own state and its own words.
  Sharing the camera shares no microphone, a webcam's own included, and the other way round.
- **Each group's chip said `This session`**, the window's third scope beside a connection's and
  Every connection (the Island's Settings): what is shared here is shared until its switch, a
  Disconnect or the session's end. Since section 11 the camera's and the microphone's chips name
  the connection, and USB devices' alone says `This session`.
- **Every group shows for the whole session, and says why where it cannot be used** (`deviceGroup`
  in `input.mjs`), where the popover showed a group only once its channel had come: `Not connected
  to the remote desktop` while a reconnect waits; `Devices cannot be shared in Use all screens`;
  `This browser cannot share a camera` (`a microphone`, `USB devices`) where Connect asked for
  none; `The remote desktop takes no camera` (`no USB devices`) while the server has not opened
  the channel, which for USB on GNOME Remote Desktop and xrdp is the whole session, the note under
  it saying that Windows takes them where its settings allow USB redirection. The answer to "why
  can I not share this here" is on the page.
- **The microphone can be shared before the remote desktop listens.** GNOME Remote Desktop opens
  the channel only while an application records, so with the group always there its switch works
  from go-live in every session that asked for the microphone: the browser asks at the switch,
  the microphone is let go at once, and it is opened again when the remote desktop's Open comes,
  as it already was between two recordings. A person turns it on before a call, not during it,
  and a reconnect shares it again at go-live for the same reason. The camera and a USB device
  still wait for their channel, which core announces a device on.
- **The camera's and the microphone's lines say the same things in the same words**
  (`cameraLine`, `microphoneLine`): what the switch does while it is off (`The remote desktop sees
  it while this is on`, `hears it`), `Shared, not in use by the remote desktop`, `In use by the
  remote desktop` (the camera's with its size), and the microphone's one line more, that the
  remote desktop is listening and hears silence.
- The microphone's level is drawn in its row, before the switch, and the camera's preview under
  its box at the picture's own shape, both while the topic shows. The cameras, the microphones and
  the USB devices this browser was allowed before are listed again each time the topic is shown,
  and when the browser says its devices changed (`devicechange`, Media Capture and Streams 9.2).
- **Nothing on the bar said that something is shared** that morning: the browser's own indicator
  and the camera's light do, as for any page, and Statistics' Devices. A mark on the bar only while
  something is shared, as the clipboard button's For files, was offered as the way back if that is
  missed, and the maintainer took it the same day (section 11).
- The mark has the button's name in the bar's order (`devices` in `BAR_ORDER`), so an order stored
  while the button existed keeps its place for the mark.
- The live checks open Settings at Devices where they opened the popover (`tools/suite/devices.py`,
  `live_usb.py`), and are otherwise as section 7 has them.

### Smart cards, and why not every USB device (asked the same day)

- **A smart card reader has a channel of its own in RDP: MS-RDPESC**, the Smart Card Virtual
  Channel Extension, which carries the PC/SC calls (list the readers, connect to a card, transmit)
  over the device redirection channel (`rdpdr`, MS-RDPEFS), not the reader's USB traffic. Windows
  takes it, and so does GNOME Remote Desktop 51.0 (read on testhost: its daemon carries
  `[RDP.SMARTCARD]` handlers for EstablishContext, ListReaders, Connect and the rest, and it ships
  a PC/SC daemon of its own, `grd-pcscd`).
- **A page cannot serve it.** The client's side is a PC/SC API, and a web page has none: the Web
  Smart Card API is a draft that Chrome offers to Isolated Web Apps on ChromeOS alone, and WebUSB
  refuses a reader's interface (class 0x0B, section 1). So neither the reader as a smart card nor
  the reader as USB can leave a browser tab. Not built; it needs a browser API that does not
  exist for a page, or a helper program on this computer, which is out of this product's scope.
- **RDP does forward USB devices, and remo does where both ends let it** (section 5). The two
  ends are the limit, not the protocol: the server has to take them, which Windows does and
  GNOME Remote Desktop and xrdp do not, and a page reaches a USB device only through WebUSB, which
  hands over no camera, microphone, keyboard, mouse, disk or smart card. A webcam as raw USB would
  also be the worst way to carry it: its isochronous transfers hold a network to USB's timing,
  uncompressed or MJPEG, which is why RDP has the camera channel and Windows' own client uses it.

## 11. Remembered for each connection, and a mark on the bar while shared (2026-12-04)

Asked of the two things section 10 left open, the maintainer: "Yes, remember sharing per
connection" and "Yes, show an icon when something is shared".

### What a connection remembers

- **Share camera and Share microphone are the connection's, as the person left them**: the entry's
  `shareCamera` and `shareMicrophone`, off unless stored `true`, and with them which camera and
  microphone (`cameraDevice`, `microphoneDevice`: the browser's `deviceId`, Media Capture and
  Streams 9.2.1, an identifier of the device for this origin; `''` is the browser's own choice) and
  what the camera gave when it was last read (`cameraTypes`, each size as width, height and frames
  a second). Whether and which, and sizes: never a picture, never sound. Their groups' chips name
  the connection, as every setting changed in a session does (the Island's Settings). **USB devices
  stay a session's**, picked in the browser's chooser each time, their chip `This session`: giving
  a device away takes it from this computer, and only Windows takes one.
- **A switch is what the connection is set to share, never what happens to be shared.** While it is
  on, the page shares the device whenever it can: the camera once its channel is ready and the
  microphone from go-live, **at each sign-in of the session**, the first, a redirect's and a
  reconnect's, once each (`shareWished`), and again when a remote desktop that stopped taking
  cameras takes them once more. A redirected login is given the microphone as it signs in, as
  go-live gives the first (`devicesSignedIn`). Its line says what became of it. So a daily connection has the
  camera before the call without a visit to Settings, a reconnect needs no list of what the lost
  session shared, and a redirect, which section 2 let share nothing, is given what the connection
  shares: GNOME Remote Desktop's sign-in is two or three logins, and the desktop is the last of
  them. A USB device is shared again by a reconnect, as before, and by a redirect not.
- **A new connection starts with neither** (`newEntrySettings`), whatever the one used last
  shares: a computer connected to for the first time is given no camera until the person turns it
  on there. Which camera and microphone they use is carried, as a setting is.
- **Devices shows before connecting too**, with the two switches as stored and what each does
  (`Each session starts with the camera shared`), so that a connection set to share its camera can
  be told not to without a session, which would share it. Which camera and microphone, the
  camera's picture, the microphone's level and USB devices are a session's and are not shown there
  (`data-when="session"`). A switch can be turned on wherever this browser can share the device
  and the card's Desktop size is not Use all screens (`deviceGroup` with `card`), and one that is
  on can always be turned off, in a session as well: a switch is never off for use while it is on.
- **A share that comes to nothing**: one the person just turned on puts its switch back off, as
  they see it happen, and that is what the connection keeps; one the page made by itself keeps the
  switch, the standing choice, which an unplugged camera does not change, says why in its line and
  is a notice on the bar (`Not sharing the camera: no camera found`), since something asked for did
  not happen; said once a session for one reason, since a sign-in of several logins fails the same
  way at each.
- **At a sign-in nothing is turned on that need not be.** Where the browser already lets the page
  use cameras or microphones (the permission's state `granted`, Permissions' `query()`), the
  microphone is shared without being opened, since it is opened when the remote desktop listens
  anyway, and the camera is offered by the media types it gave when last read and the name the
  browser lists it by (`cameraKnown`), and opened when the remote desktop takes pictures; what it
  gives then is kept again. So no camera light and no microphone, which on a Bluetooth headset is
  a change of profile, as you connect. Where the browser would ask, the device is opened as at the
  switch, and the browser asks as you connect: the connection is set to share it. A camera never
  read is read once.
- **The camera or microphone a connection remembers may be at another desk.** At a sign-in, and
  when a stream starts on a camera offered without being opened, one that is not there
  (`deviceGone`: getUserMedia's OverconstrainedError or NotFoundError) gives way to the browser's
  own choice, for that session alone: the connection's choice is kept for the desk it belongs to,
  and the camera standing in is read each time it is shared, what it gives never kept as the
  remembered one's. A camera or microphone picked or shared by hand in the session is the one
  asked for, at the switch and when the remote desktop uses it, and one that is gone fails.
- Use all screens asks for no device (section 2), so a connection's switches do nothing there, and
  say so.

### The mark on the bar

- **On the bar only while something is shared** (`#devicesMarker`, `devicesMarker` in `input.mjs`):
  a camera or a microphone shared, or a USB device given to the remote desktop. With nothing
  shared the bar is as it was, minimal.
- **One mark, its picture what is shared**: what the remote desktop uses now before what is only
  shared, and the camera before the microphone before a USB device, as a browser's own indicator
  orders them. Its accessible name and its tooltip say all of it (`Microphone in use, camera
  shared`; `The remote desktop is using the microphone. The camera is shared too. Click to change
  what is shared.`).
- **Lit while the remote desktop uses a camera or a microphone**: the lens or the capsule filled
  and a light at the mark's corner in the danger colour, as a recording light is, held to 3:1 on
  every tint of the bar as Disconnect's cross is (`tintPairs`). A USB device is the remote
  desktop's for as long as it is shared and lights nothing. In the bar's grammar the mark is
  `data-live`, the accent, while anything is shared, and its light is a second picture, never
  colour alone.
- **It shares nothing itself**: a click opens the session window at Devices, the window's second
  opener (`registerMenu`), which closes it at its own press; while that window shows the mark
  stays, so it never leaves from under the pointer as the last switch goes off.
- Its place in the bar's order is `devices`, after the clipboard, a control a person can carry as
  any other.
- The bar says what a sign-in shared by itself (`Sharing the camera`, after the first sign-in
  `Sharing the camera again`), as news, not a notice.

### Checked (2026-12-04, afternoon)

- `make check`, with the page's runs of each rule above in a fake DOM (`static/input.test.mjs`,
  `static/store.test.mjs`).
- In Chrome through a replayed session (`tools/suite/replay.py view`): the microphone shared by
  hand, the mark on the bar, the window opened by it at Devices, the two switches on the card
  after Disconnect, and the next session of the connection sharing the microphone by itself,
  not opened, the browser's permission `granted`.
- In the lab, GNOME Remote Desktop 51.0 (lab-grd-fedora), the `camera` check through this page:
  by hand, pass (180 frame numbers in 6 s, 30.0 a second, 41 ms at the median from encoder to
  screen), the mark there, a camera and lit while the guest took pictures and gone after;
  `--remembered`, pass (the same rate; Logs: the camera shared at two of the sign-in's logins,
  the sign-in window's and the desktop's, and not opened before the stream started, the
  permission `granted`); `--forgotten`, failing as it has to (`the guest's scene got no camera
  within 45 s`). The `microphone` check, by hand: 7 of 8 passes with the guest as installed, the
  one silent run SC-39's, and 12 of 12 with SC-39's rule on the guest.
- Not run again: the `usb` check (its path changed in the reconnect alone, which its page runs
  hold), and the Windows guests. Not checked live: the microphone shared at a sign-in against a
  real server (the camera's is), and a browser that asks at the sign-in.

### Not built

- **Remembering USB devices for a connection.** The browser keeps which devices the page may open
  (`getDevices`), so a device could be given to a Windows server again at sign-in; not asked for,
  and a device that leaves this computer by itself at every sign-in wants its own yes.
- **A setting for whether a connection remembers at all.** The two switches are remembered as every
  setting of a connection is; a person who shares for one call turns the switch off after it.

