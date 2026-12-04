//! Dynamic virtual channels (MS-RDPEDYC).
//!
//! One static channel, `drdynvc`, carries any number of dynamic ones inside
//! it: the server creates them by name, both sides address them by a channel
//! id, and long messages are split into fragments the receiver reassembles.
//! The channel this crate cares about most is
//! `Microsoft::Windows::RDS::Graphics`, which
//! [`rdpgfx`](crate::protocol::rdpgfx) decodes; display control and audio
//! are read too, and every other channel is refused.

use crate::bitmap::{Bitmap, Painted};
use crate::error::RdpError;
use crate::protocol::rdpeai::{AudioInput, MicEvent};
use crate::protocol::rdpecam::{CameraEvent, CameraHub, CameraId, MediaType};
use crate::protocol::rdpedisp::{DisplayControl, DisplayScale, Monitor, RdpedispHandler};
use crate::protocol::rdpeusb::{UsbCompletion, UsbDeviceInfo, UsbEvent, UsbHub, UsbId};
use crate::protocol::rdpgfx::{H264NalEvent, RdpgfxHandler};
use crate::protocol::rdpsnd::{AudioEvent, RdpsndHandler};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

// ── DYNVC message commands ────────────────────────────────────────────────────
const CMD_CREATE_REQ: u8 = 0x01;
const CMD_DATA_FIRST: u8 = 0x02;
const CMD_DATA: u8 = 0x03;
const CMD_CLOSE: u8 = 0x04;
const CMD_CAPABILITIES: u8 = 0x05;
/// DYNVC_DATA_FIRST_COMPRESSED and DYNVC_DATA_COMPRESSED (MS-RDPEDYC
/// 2.2.3.3, 2.2.3.4), version 3's, which this client never negotiates.
const CMD_DATA_FIRST_COMPRESSED: u8 = 0x06;
const CMD_DATA_COMPRESSED: u8 = 0x07;
/// The highest DYNVC_CAPS version answered: 3 is what allows the compressed
/// commands above, which are not decompressed here (CH-9).
const MAX_CAPS_VERSION: u16 = 2;
const CMD_SOFT_SYNC_REQUEST: u8 = 0x08;
const CMD_SOFT_SYNC_RESPONSE: u8 = 0x09;

const GFX_CHANNEL_NAME: &str = "Microsoft::Windows::RDS::Graphics";
const AUDIO_DVC_CHANNEL_NAME: &str = "AUDIO_PLAYBACK_DVC";
/// MS-RDPEDISP's channel. The server opens it and sends its caps; the client
/// sends a monitor layout on it to ask for a new desktop size.
const DISPLAY_CHANNEL_NAME: &str = "Microsoft::Windows::RDS::DisplayControl";
const AUDIO_LOSSY_CHANNEL_NAME: &str = "AUDIO_PLAYBACK_LOSSY_DVC";

/// Upper bound on one reassembled DVC message. MS-RDPEDYC 2.2.3.1 lets a
/// DYNVC_DATA_FIRST announce up to 4 GB and the spec never caps it, so the
/// client has to: the largest message it ever needs is one RDPGFX
/// WIRE_TO_SURFACE frame, and 32 MiB (the ceiling the bitmap path already
/// uses) holds an uncompressed 4K BGRA frame. A DATA_FIRST above it closes
/// the channel so the chunks that follow are not misread as messages.
const MAX_DVC_MESSAGE_LEN: usize = 32 * 1024 * 1024;

/// Upper bound on the number of channels reassembling a fragmented message
/// at the same time. MS-RDPEDYC 3.1.5.2.1 has the receiver store the
/// DYNVC_DATA_FIRST payload and wait for the DYNVC_DATA PDUs that complete
/// the message (3.1.5.2.3); every data PDU names its ChannelId, so that state
/// is kept per channel, and 2.2.2.1 puts no bound on the number of channels
/// a server may create. Each in-progress `Fragment` (up to
/// `MAX_DVC_MESSAGE_LEN` bytes) is therefore memory the server pins until it
/// completes the message or closes the channel. A session fragments on a
/// handful of channels at most (graphics, audio, video); eight leaves room
/// for that and keeps the aggregate at most 256 MiB, plus at most one DATA
/// chunk of overshoot per entry.
const MAX_DVC_REASSEMBLIES: usize = 8;

/// Upper bound on the number of dynamic channels open at once. MS-RDPEDYC
/// 2.2.2.1 has the server pick the ChannelId and only requires it to be
/// unique within the static virtual channel connection; nothing caps how
/// many channels it may create, and an entry lives until the server sends
/// DYNVC_CLOSE (2.2.4), so the map is memory a server can pin at will. A
/// session opens one channel per redirected feature (graphics, audio,
/// clipboard, input, display control) and, when static channels are
/// tunnelled over DVCs (3.1.5.4), one more per static channel, of which
/// MS-RDPBCGR 2.2.1.3.4 allows at most 31; 64 holds both with room to
/// spare.
const MAX_DVC_CHANNELS: usize = 64;

/// The failing CreationStatus this client answers a DYNVC_CREATE_REQ with.
/// MS-RDPEDYC 2.2.2.2: CreationStatus is an HRESULT (MS-ERREF 2.1) and
/// "a zero or positive value indicates success; a negative value indicates
/// failure". 0x80004005 is E_FAIL, the unspecified failure.
const CREATE_STATUS_E_FAIL: u32 = 0x8000_4005;

/// In-progress reassembly for a fragmented DVC message.
struct Fragment {
    buf: Vec<u8>,
    expected: usize,
}

enum DvcChannel {
    Gfx(Box<RdpgfxHandler>),
    Audio(RdpsndHandler),
    Display(RdpedispHandler),
    /// A camera channel, the enumerator or a camera's: the [`CameraHub`]
    /// keeps its state by the channel's id.
    Camera,
    /// The audio input channel: the [`AudioInput`] keeps its state.
    Microphone,
    /// A `URBDRC` channel, the control channel or a device's: the
    /// [`UsbHub`] keeps its state by the channel's id.
    Usb,
}

/// Which of the devices' hubs takes a channel the server opens
/// (docs/design/2026-12-03-camera-microphone-and-usb.md).
#[derive(Clone, Copy)]
enum DeviceKind {
    Camera,
    Microphone,
    Usb,
}

/// Everything one DRDYNVC payload can produce.
///
/// It is also the sink the handlers below write into: they take one `&mut`
/// to this instead of the seven out-parameters they used to thread through
/// each other, which is what `clippy::too_many_arguments` was complaining
/// about. A field is easier to get right than a position, and nothing here
/// has to stay in a particular order any more.
// No `Debug`: none of the payload types has one, and a frame's bytes are
// not something a log line wants anyway.
#[derive(Default)]
pub struct DvcOutput {
    /// Bitmaps decoded from this payload.
    pub bitmaps: Vec<Bitmap>,
    /// Raw H.264 NAL events, for the frontend to decode.
    pub h264_nals: Vec<H264NalEvent>,
    /// PDUs to send back on the same channel.
    pub outgoing: Vec<Vec<u8>>,
    /// Audio events from the `rdpsnd` dynamic channel.
    pub audio: Vec<AudioEvent>,
    /// What the server reset the graphics to: the desktop size and, with
    /// several monitors, where each one is.
    pub reset: Option<crate::protocol::rdpgfx::GraphicsReset>,
    /// The pictures of bitmaps that ended in this payload, and their codecs
    /// (`RdpEvent::Painted`).
    pub painted: Painted,
    /// The steps of the pictures the frontend keeps for core, each at the
    /// number of [`bitmaps`](Self::bitmaps) before it (`RdpEvent::Pictures`).
    pub picture_steps: Vec<(usize, crate::protocol::rdpgfx::PictureStep)>,
    /// The reads of kept pictures core asked (`RdpEvent::PictureRead`).
    pub picture_reads: Vec<crate::protocol::rdpgfx::Readback>,
    /// What the camera channels tell the frontend (`RdpEvent::Camera`).
    pub camera: Vec<CameraEvent>,
    /// What the audio input channel tells the frontend
    /// (`RdpEvent::Microphone`).
    pub microphone: Vec<MicEvent>,
    /// What the USB channels tell the frontend (`RdpEvent::Usb`).
    pub usb: Vec<UsbEvent>,
}

/// The dynamic virtual channel multiplexer (MS-RDPEDYC).
///
/// Tracks the channels the server has created, reassembles the fragments each
/// long message arrives in, and routes a graphics channel's data into an
/// [`RdpgfxHandler`].
pub struct DrdynvcHandler {
    channels: HashMap<u32, DvcChannel>,
    fragments: HashMap<u32, Fragment>,
    server_version: u16,
    /// `set_ack_frames_when_decoded`, for graphics channels created later.
    ack_frames_when_decoded: bool,
    /// Whether to accept the server's audio channels (`LoginOptions::audio`).
    audio: bool,
    /// Whether an audio channel opened later offers Opus back
    /// (`LoginOptions::audio_opus`), passed to its `RdpsndHandler`.
    announce_opus: bool,
    /// Whether compressed data has been warned of: once a handler.
    warned_compressed: bool,
    /// The session's count of pictures asked back
    /// (`RdpgfxHandler::share_tickets`): one count for every graphics
    /// channel it opens, so a ticket is never given twice.
    picture_tickets: Rc<Cell<u32>>,
    /// Whether the server's camera channels are accepted
    /// (`LoginOptions::camera`).
    camera: bool,
    /// Whether the server's audio input channel is accepted
    /// (`LoginOptions::microphone`).
    microphone: bool,
    /// Whether the server's USB channels are accepted (`LoginOptions::usb`).
    usb: bool,
    /// Every camera channel's state (MS-RDPECAM).
    cameras: CameraHub,
    /// The audio input channel's state (MS-RDPEAI).
    audio_input: AudioInput,
    /// Every `URBDRC` channel's state (MS-RDPEUSB).
    usb_hub: UsbHub,
    /// A harness's ear on the graphics channel (`set_graphics_tap`).
    #[cfg(any(test, feature = "testing"))]
    graphics_tap: Option<GraphicsTap>,
}

/// What a harness hears each graphics message with, before core decodes it
/// (`DrdynvcHandler::set_graphics_tap`).
#[cfg(any(test, feature = "testing"))]
pub type GraphicsTap = Box<dyn FnMut(&[u8])>;

impl Default for DrdynvcHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl DrdynvcHandler {
    /// A multiplexer with no channels open. A graphics channel forwards
    /// H.264 raw to the frontend.
    pub fn new() -> Self {
        DrdynvcHandler {
            channels: HashMap::new(),
            fragments: HashMap::new(),
            server_version: 1,
            ack_frames_when_decoded: false,
            audio: true,
            announce_opus: false,
            warned_compressed: false,
            picture_tickets: Rc::new(Cell::new(0)),
            camera: false,
            microphone: false,
            usb: false,
            cameras: CameraHub::new(),
            audio_input: AudioInput::new(),
            usb_hub: UsbHub::new(),
            #[cfg(any(test, feature = "testing"))]
            graphics_tap: None,
        }
    }

    /// Accept or refuse the devices' channels (`LoginOptions::camera`,
    /// `microphone` and `usb`): off, a CREATE_REQ for one is answered with
    /// E_FAIL as any channel this client does not read (BUG-024), so a
    /// server that was not asked for a device never waits on one.
    pub fn set_devices(&mut self, camera: bool, microphone: bool, usb: bool) {
        self.camera = camera;
        self.microphone = microphone;
        self.usb = usb;
    }

    /// The session's clock, for the USB hub's frame numbers
    /// (`UsbHub::set_clock`, from `LoginOptions::clock`).
    pub fn set_clock(&mut self, clock: crate::client::Clock) {
        self.usb_hub.set_clock(clock);
    }

    /// Which device hub takes a channel of this name, when the login asked
    /// for that device.
    fn device_for(&self, name: &str) -> Option<DeviceKind> {
        if self.camera && self.cameras.wants(name) {
            Some(DeviceKind::Camera)
        } else if self.microphone && self.audio_input.wants(name) {
            Some(DeviceKind::Microphone)
        } else if self.usb && self.usb_hub.wants(name) {
            Some(DeviceKind::Usb)
        } else {
            None
        }
    }

    /// Put what a device hub answered into `out`: each payload as the DVC
    /// PDUs that carry it on its channel (a sample of a camera is often
    /// longer than one PDU), each channel the hub closes as a DYNVC_CLOSE,
    /// forgotten here with any reassembly.
    fn absorb_device(&mut self, sends: Vec<(u32, Vec<u8>)>, closes: Vec<u32>, out: &mut DvcOutput) {
        for (ch_id, payload) in sends {
            if self.channels.contains_key(&ch_id) {
                out.outgoing
                    .extend(wrap_data_pdus(ch_id, ch_id_size(ch_id), &payload));
            } else {
                log::debug!(
                    "[drdynvc] {} bytes for ch={ch_id}, which is not open, not sent",
                    payload.len()
                );
            }
        }
        for ch_id in closes {
            if self.channels.remove(&ch_id).is_some() {
                self.fragments.remove(&ch_id);
                out.outgoing.push(build_close(ch_id, ch_id_size(ch_id)));
                log::debug!("[drdynvc] closing ch={ch_id}");
            }
        }
    }

    /// A device channel was closed or replaced: its hub forgets it, and
    /// what that tells the frontend goes into `out`.
    fn device_closed(&mut self, ch_id: u32, kind: DeviceKind, out: &mut DvcOutput) {
        match kind {
            DeviceKind::Camera => {
                let done = self.cameras.closed(ch_id);
                out.camera.extend(done.events);
                self.absorb_device(done.sends, done.closes, out);
            }
            DeviceKind::Microphone => {
                let done = self.audio_input.closed(ch_id);
                out.microphone.extend(done.events);
                self.absorb_device(done.sends, done.closes, out);
            }
            DeviceKind::Usb => {
                let done = self.usb_hub.closed(ch_id);
                out.usb.extend(done.events);
                self.absorb_device(done.sends, done.closes, out);
            }
        }
    }

    /// Which device hub has the channel open on `ch_id`, if one does.
    fn device_of(&self, ch_id: u32) -> Option<DeviceKind> {
        match self.channels.get(&ch_id) {
            Some(DvcChannel::Camera) => Some(DeviceKind::Camera),
            Some(DvcChannel::Microphone) => Some(DeviceKind::Microphone),
            Some(DvcChannel::Usb) => Some(DeviceKind::Usb),
            _ => None,
        }
    }

    /// Announce a camera the person shares (MS-RDPECAM's Device Added
    /// Notification), as `CameraHub::add_camera`.
    ///
    /// # Errors
    ///
    /// As `CameraHub::add_camera`, and when this session takes no camera.
    pub fn add_camera(
        &mut self,
        camera: CameraId,
        name: &str,
        media_types: &[MediaType],
    ) -> Result<DvcOutput, RdpError> {
        if !self.camera {
            return Err(RdpError::Protocol(
                "camera: this session did not ask for the camera channels".into(),
            ));
        }
        let done = self.cameras.add_camera(camera, name, media_types)?;
        let mut out = DvcOutput::default();
        out.camera.extend(done.events);
        self.absorb_device(done.sends, done.closes, &mut out);
        Ok(out)
    }

    /// The person stopped sharing a camera, as `CameraHub::remove_camera`.
    pub fn remove_camera(&mut self, camera: CameraId) -> DvcOutput {
        let done = self.cameras.remove_camera(camera);
        let mut out = DvcOutput::default();
        out.camera.extend(done.events);
        self.absorb_device(done.sends, done.closes, &mut out);
        out
    }

    /// One encoded sample the server asked for, as `CameraHub::sample`.
    pub fn camera_sample(&mut self, camera: CameraId, stream: u8, bytes: &[u8]) -> DvcOutput {
        let done = self.cameras.sample(camera, stream, bytes);
        let mut out = DvcOutput::default();
        out.camera.extend(done.events);
        self.absorb_device(done.sends, done.closes, &mut out);
        out
    }

    /// No sample could be made, as `CameraHub::sample_failed`.
    pub fn camera_sample_failed(&mut self, camera: CameraId, stream: u8) -> DvcOutput {
        let done = self.cameras.sample_failed(camera, stream);
        let mut out = DvcOutput::default();
        out.camera.extend(done.events);
        self.absorb_device(done.sends, done.closes, &mut out);
        out
    }

    /// One packet of the microphone, as `AudioInput::data`.
    pub fn microphone_data(&mut self, bytes: &[u8]) -> DvcOutput {
        let done = self.audio_input.data(bytes);
        let mut out = DvcOutput::default();
        out.microphone.extend(done.events);
        self.absorb_device(done.sends, done.closes, &mut out);
        out
    }

    /// Share a USB device, as `UsbHub::add_device`.
    ///
    /// # Errors
    ///
    /// As `UsbHub::add_device`, and when this session takes no USB device.
    pub fn usb_add(&mut self, device: UsbId, info: &UsbDeviceInfo) -> Result<DvcOutput, RdpError> {
        if !self.usb {
            return Err(RdpError::Protocol(
                "usb: this session did not ask for the USB channels".into(),
            ));
        }
        let done = self.usb_hub.add_device(device, info)?;
        let mut out = DvcOutput::default();
        out.usb.extend(done.events);
        self.absorb_device(done.sends, done.closes, &mut out);
        Ok(out)
    }

    /// The person stopped sharing a USB device, as `UsbHub::remove_device`.
    pub fn usb_remove(&mut self, device: UsbId) -> DvcOutput {
        let done = self.usb_hub.remove_device(device);
        let mut out = DvcOutput::default();
        out.usb.extend(done.events);
        self.absorb_device(done.sends, done.closes, &mut out);
        out
    }

    /// The frontend's answer to a USB request, as `UsbHub::complete`.
    pub fn usb_complete(
        &mut self,
        device: UsbId,
        request: u32,
        completion: &UsbCompletion,
    ) -> DvcOutput {
        let done = self.usb_hub.complete(device, request, completion);
        let mut out = DvcOutput::default();
        out.usb.extend(done.events);
        self.absorb_device(done.sends, done.closes, &mut out);
        out
    }

    /// Hand every message of the graphics channel to `tap` as it arrives,
    /// reassembled and still ZGFX-wrapped, before it is decoded: what
    /// `gfx_capture` records. For a harness alone (the `testing` feature):
    /// a graphics message is the remote screen, which nothing that ships
    /// keeps.
    #[cfg(any(test, feature = "testing"))]
    pub fn set_graphics_tap(&mut self, tap: GraphicsTap) {
        self.graphics_tap = Some(tap);
    }

    /// Accept or refuse the server's audio channels. Off, a CREATE_REQ for
    /// either of them is answered with E_FAIL and nothing is registered, so
    /// the server stops offering it; the static `rdpsnd` channel is left out
    /// of the connection request by `login` for the same reason.
    pub fn set_audio(&mut self, on: bool) {
        self.audio = on;
    }

    /// Whether an audio DVC channel opened after this call offers Opus back
    /// when the server offers it (`RdpsndHandler::set_announce_opus`, from
    /// `LoginOptions::audio_opus`).
    pub fn set_announce_opus(&mut self, on: bool) {
        self.announce_opus = on;
    }

    /// Whether the graphics channel acknowledges a frame of raw H.264 only
    /// once [`frame_decoded`](Self::frame_decoded) says it was decoded
    /// (`RdpgfxHandler::set_ack_frames_when_decoded`). Applies to graphics
    /// channels created after the call.
    pub fn set_ack_frames_when_decoded(&mut self, on: bool) {
        self.ack_frames_when_decoded = on;
    }

    /// Whether the graphics channel has a frame open
    /// (`RdpgfxHandler::frame_open`); false with no graphics channel. For a
    /// harness alone.
    #[cfg(any(test, feature = "testing"))]
    pub fn graphics_frame_open(&self) -> bool {
        self.channels
            .values()
            .any(|channel| matches!(channel, DvcChannel::Gfx(gfx) if gfx.frame_open()))
    }

    /// One H.264 event of frame `frame_id` is done with, as
    /// `RdpgfxHandler::frame_decoded`: the DYNVC_DATA PDUs of any
    /// acknowledgements that are now due, ready to go out on `drdynvc`.
    pub fn frame_decoded(&mut self, frame_id: u32) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for (&ch_id, channel) in &mut self.channels {
            if let DvcChannel::Gfx(gfx) = channel {
                gfx.frame_decoded(frame_id);
                for ack in gfx.take_ready_acks() {
                    out.extend(wrap_data_pdus(ch_id, ch_id_size(ch_id), &ack));
                }
            }
        }
        out
    }

    /// The pixels of a picture a graphics channel asked back, as
    /// `RdpgfxHandler::picture_pixels`: what the channel did once it had
    /// them, everything that waited behind the picture included, as
    /// [`process`](Self::process) answers it. A ticket no channel waits
    /// for answers nothing.
    pub fn picture_pixels(&mut self, ticket: u32, pixels: Option<&[u8]>) -> DvcOutput {
        let mut out = DvcOutput::default();
        for (&ch_id, channel) in &mut self.channels {
            if let DvcChannel::Gfx(gfx) = channel {
                let (bitmaps, h264_nals, replies, reset) = gfx.picture_pixels(ticket, pixels);
                let at = out.bitmaps.len();
                out.picture_steps.extend(
                    gfx.take_picture_steps()
                        .into_iter()
                        .map(|(i, step)| (at + i, step)),
                );
                out.picture_reads.extend(gfx.take_picture_read());
                out.bitmaps.extend(bitmaps);
                out.h264_nals.extend(h264_nals);
                if reset.is_some() {
                    out.reset = reset;
                }
                out.painted.add(gfx.take_painted());
                for reply in replies.into_iter().chain(gfx.take_ready_acks()) {
                    out.outgoing
                        .extend(wrap_data_pdus(ch_id, ch_id_size(ch_id), &reply));
                }
            }
        }
        out
    }

    /// Whether a graphics channel waits for a picture's pixels
    /// ([`picture_pixels`](Self::picture_pixels)).
    pub fn awaits_picture(&self) -> bool {
        self.channels
            .values()
            .any(|channel| matches!(channel, DvcChannel::Gfx(gfx) if gfx.awaits_picture()))
    }

    /// Process one DVC PDU, received whole on the static `drdynvc` channel.
    ///
    /// Everything it produced is in the [`DvcOutput`]: the pictures and
    /// audio for the frontend, the DRDYNVC PDUs to send back, and a
    /// graphics reset.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] when a graphics channel's ZGFX stream is lost
    /// (`zgfx::STREAM_LOST`): a payload its decoder cannot read whole, a
    /// graphics message lost in the reassembly here, or any payload after
    /// either (DEC-REQ-004). Every other malformed PDU is dropped and said,
    /// as before.
    pub fn process(&mut self, data: &[u8]) -> Result<DvcOutput, RdpError> {
        let mut out = DvcOutput::default();
        if data.is_empty() {
            return Ok(out);
        }
        let header = data[0];
        let cmd = (header >> 4) & 0x0F;
        let sp = (header >> 2) & 0x03;
        let cb_ch_id = header & 0x03;

        match cmd {
            CMD_CAPABILITIES => {
                self.handle_capabilities(data, &mut out.outgoing);
            }
            CMD_CREATE_REQ => {
                self.handle_create(data, cb_ch_id, &mut out);
            }
            CMD_DATA_FIRST => {
                self.handle_data_first(data, cb_ch_id, sp, &mut out)?;
            }
            CMD_DATA => {
                self.handle_data(data, cb_ch_id, &mut out)?;
            }
            CMD_CLOSE => {
                // A close without its ChannelId names no channel (CH-21).
                if data.len() < 1 + ch_id_len(cb_ch_id) {
                    log::debug!("[drdynvc] CLOSE without a channel id ignored");
                    return Ok(out);
                }
                let ch_id = read_ch_id(data, 1, cb_ch_id);
                // A device's channel closing is news for its hub before the
                // channel is forgotten (the camera stops, the microphone stops
                // sending, the USB device is gone).
                if let Some(kind) = self.device_of(ch_id) {
                    self.device_closed(ch_id, kind, &mut out);
                }
                // MS-RDPEDYC 3.2.5.2: a close of an active channel is answered
                // with a DYNVC_CLOSE naming it, a MAY for the client that the
                // server's side (3.3.5.2) counts on and FreeRDP's client sends;
                // FreeRDP's server, gnome-remote-desktop's, forgets the channel
                // as it sends the request and drops the reply unread. One of
                // a channel that is not active MUST be ignored and SHOULD NOT
                // be answered.
                if self.channels.remove(&ch_id).is_some() {
                    self.fragments.remove(&ch_id);
                    out.outgoing.push(build_close(ch_id, ch_id_size(ch_id)));
                    log::debug!("[drdynvc] CLOSE ch={ch_id} answered");
                } else {
                    log::debug!("[drdynvc] CLOSE of a channel not open ch={ch_id} ignored");
                }
            }
            CMD_DATA_FIRST_COMPRESSED | CMD_DATA_COMPRESSED => {
                if !std::mem::replace(&mut self.warned_compressed, true) {
                    log::warn!(
                        "[drdynvc] compressed data (cmd={cmd}) dropped: version 3 was not \
                         negotiated and this client does not decompress it"
                    );
                }
            }
            CMD_SOFT_SYNC_REQUEST => {
                out.outgoing.push(build_soft_sync_response());
            }
            _ => {
                log::debug!("[drdynvc] unhandled cmd={}", cmd);
            }
        }

        Ok(out)
    }

    /// A DYNVC_DATA PDU asking the server for a `width` x `height` desktop,
    /// ready to go out on the `drdynvc` static channel.
    ///
    /// There is no reply on this channel. The answer, if the server gives
    /// one, is an RDPGFX ResetGraphics that surfaces as `RdpEvent::Resize`.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] when the session has no display control
    /// channel -- the server never opened one, or it has closed -- and
    /// otherwise whatever `RdpedispHandler::request_layout` refuses for: caps
    /// that have not arrived, or a size the spec or the server forbids.
    /// Every one of them is a reason the frontend can show, which is the
    /// point: a request that quietly went nowhere is the one failure that
    /// cannot be told apart from a server that ignores us.
    pub fn request_desktop_size(
        &self,
        width: u32,
        height: u32,
        scale: Option<DisplayScale>,
    ) -> Result<Vec<u8>, RdpError> {
        self.request_monitor_layout(&[Monitor::primary(width, height, scale)])
    }

    /// A DYNVC_DATA PDU asking the server for the layout `monitors`
    /// describe, as [`request_desktop_size`](Self::request_desktop_size) asks
    /// for one monitor, and refused for the same reasons.
    ///
    /// # Errors
    ///
    /// As [`request_desktop_size`](Self::request_desktop_size).
    pub fn request_monitor_layout(&self, monitors: &[Monitor]) -> Result<Vec<u8>, RdpError> {
        let (ch_id, display) = self
            .channels
            .iter()
            .find_map(|(id, ch)| match ch {
                DvcChannel::Display(d) => Some((*id, d)),
                _ => None,
            })
            .ok_or_else(|| {
                RdpError::Protocol(
                    "no display control channel: this server did not open one".into(),
                )
            })?;
        let payload = display.request_layout(monitors)?;
        // One PDU: a layout is at most 16 monitors of 40 bytes behind an
        // 8-byte header (MS-RDPEDISP 2.2.2.2), well within one DYNVC_DATA.
        Ok(wrap_data_pdu(ch_id, ch_id_size(ch_id), &payload))
    }

    /// Whether an audio channel open now has a format agreed with the
    /// server (`RdpsndHandler::agreed`, MS-RDPEA 2.2.2.2). A channel's list
    /// goes with its handler, so one closed, or opened again in place, holds
    /// none.
    pub(crate) fn audio_agreed(&self) -> bool {
        self.channels
            .values()
            .any(|channel| matches!(channel, DvcChannel::Audio(rdpsnd) if rdpsnd.agreed()))
    }

    /// Where display control stands on the channels open now: not opened,
    /// open without caps, or ready. [`DisplayControl::NoDynamicChannels`] is
    /// the session's to say, which knows whether a drdynvc channel exists.
    pub fn display_control(&self) -> DisplayControl {
        let display = self.channels.values().find_map(|ch| match ch {
            DvcChannel::Display(d) => Some(d),
            _ => None,
        });
        match display.map(RdpedispHandler::caps) {
            None => DisplayControl::NotOpened,
            Some(None) => DisplayControl::CapsPending,
            Some(Some(caps)) => DisplayControl::Ready(caps),
        }
    }

    // ── CAPABILITIES ──────────────────────────────────────────────────────────

    fn handle_capabilities(&mut self, data: &[u8], out: &mut Vec<Vec<u8>>) {
        // Header(1) + Pad(1) + Version(2)
        if data.len() < 4 {
            return;
        }
        self.server_version = u16::from_le_bytes([data[2], data[3]]);
        log::debug!(
            "[drdynvc] CAPABILITIES server_version={}",
            self.server_version
        );
        // DYNVC_CAPS_RSP (MS-RDPEDYC 2.2.1.2): Cmd=5, Sp=0, cbChId=0, Pad,
        // Version.
        let version = self.server_version.min(MAX_CAPS_VERSION);
        let mut pdu = vec![CMD_CAPABILITIES << 4, 0x00];
        pdu.extend_from_slice(&version.to_le_bytes());
        out.push(pdu);
    }

    // ── CREATE_REQ ────────────────────────────────────────────────────────────

    fn handle_create(&mut self, data: &[u8], cb_ch_id: u8, dvc_out: &mut DvcOutput) {
        let id_bytes = ch_id_len(cb_ch_id);
        if data.len() < 1 + id_bytes {
            return;
        }
        let ch_id = read_ch_id(data, 1, cb_ch_id);

        // Channel name is null-terminated UTF-8 after the channel ID
        let name_start = 1 + id_bytes;
        let name = read_cstring(&data[name_start..]);
        log::debug!("[drdynvc] CREATE_REQ ch={} name={}", ch_id, name);

        // Only the channels this client reads are accepted (BUG-024). Every
        // other one is refused with a failing CreationStatus (MS-RDPEDYC
        // 2.2.2.2), as mstsc and FreeRDP refuse a channel with no listener
        // (any negative value refuses; FreeRDP's is STATUS_NOT_FOUND),
        // and keeps no state, so the data PDUs that may follow are dropped
        // by the dispatch that finds no channel: an accepted channel nothing
        // reads has a server stream to it, or wait on it for an answer that
        // never comes. MS-RDPEVOR's channels are among them, and must be:
        // accepted, a server moves video off RDPGFX and the picture freezes.
        let audio = name == AUDIO_DVC_CHANNEL_NAME || name == AUDIO_LOSSY_CHANNEL_NAME;
        // The devices' channels are accepted when the login asked for the
        // device and its hub wants the name: the camera's enumerator and the
        // channels of the cameras the frontend announced, `AUDIO_INPUT`,
        // every `URBDRC` (docs/design/2026-12-03-camera-microphone-and-usb.md).
        let device = self.device_for(&name);
        let out = &mut dvc_out.outgoing;
        if !(name == GFX_CHANNEL_NAME || name == DISPLAY_CHANNEL_NAME || audio || device.is_some())
        {
            log::debug!(
                "[drdynvc] refusing {name} on ch={ch_id}: a channel this client does not read"
            );
            out.push(build_create_rsp(ch_id, cb_ch_id, CREATE_STATUS_E_FAIL));
            return;
        }

        // Audio this session did not ask for: refusing the channel is the
        // only way to stop a server that captures as soon as it is open.
        if audio && !self.audio {
            log::debug!("[drdynvc] refusing {name}: this session asked for no audio");
            out.push(build_create_rsp(ch_id, cb_ch_id, CREATE_STATUS_E_FAIL));
            return;
        }

        // One graphics channel a session (Q1-03 of
        // docs/audit/2026-11-06-release-review/). MS-RDPEGFX's abstract data
        // model is one pipeline's: one Graphics Output Buffer, "the end-user
        // visible output bitmap" (3.3.1.7), and one bitmap cache capped at
        // 100 or 16 MB (3.3.1.4). Every bound the graphics handler keeps
        // (its surfaces, their bytes, its cache, the frames it holds) is one
        // handler's, and a server that opened the channel on 64 ids held 64
        // times them. So the channel opened on a new id is taken and the one
        // open before it closed, with the unsolicited DYNVC_CLOSE a client
        // may send (MS-RDPEDYC 3.2.5.2). The new one is not refused: a server
        // that opens its new pipeline before it closes the old keeps its
        // picture. grd and FreeRDP close first, and never meet this.
        if name == GFX_CHANNEL_NAME {
            self.close_other_graphics(ch_id, out);
        }

        // A CREATE_REQ for a channel that is already open replaces it in
        // place; only a new ChannelId can grow the map. The channel that
        // would exceed the cap is refused with a failing CreationStatus
        // (2.2.2.2) and no state is kept for it, so the data PDUs that may
        // follow are dropped by the dispatch that finds no channel.
        if !self.channels.contains_key(&ch_id) && self.channels.len() >= MAX_DVC_CHANNELS {
            log::warn!(
                "[drdynvc] CREATE_REQ ch={} name={} would exceed {} open channels, refusing",
                ch_id,
                name,
                MAX_DVC_CHANNELS
            );
            out.push(build_create_rsp(ch_id, cb_ch_id, CREATE_STATUS_E_FAIL));
            return;
        }

        // A channel open on this id is replaced in place; a device's hub
        // hears that its channel went before the new one is registered.
        if let Some(kind) = self.device_of(ch_id) {
            self.device_closed(ch_id, kind, dvc_out);
        }
        // Send CREATE_RESPONSE (status=0 = S_OK).
        let out = &mut dvc_out.outgoing;
        out.push(build_create_rsp(ch_id, cb_ch_id, 0));
        // A channel re-opened in place starts clean: a reassembly the old
        // one left unfinished must not swallow the new one's first messages.
        self.fragments.remove(&ch_id);

        if name == GFX_CHANNEL_NAME {
            let mut gfx = RdpgfxHandler::new();
            gfx.set_ack_frames_when_decoded(self.ack_frames_when_decoded);
            gfx.share_tickets(Rc::clone(&self.picture_tickets));
            // Build CAPS_ADVERTISE and wrap it in a DATA PDU
            let caps_pdus = gfx.on_channel_created();
            self.channels.insert(ch_id, DvcChannel::Gfx(Box::new(gfx)));
            for pdu in caps_pdus {
                out.extend(wrap_data_pdus(ch_id, cb_ch_id, &pdu));
            }
        } else if name == DISPLAY_CHANNEL_NAME {
            log::debug!("[drdynvc] registering display control channel: {}", name);
            self.channels
                .insert(ch_id, DvcChannel::Display(RdpedispHandler::new()));
        } else if let Some(kind) = device {
            log::debug!("[drdynvc] registering device channel {name} on ch={ch_id}");
            match kind {
                DeviceKind::Camera => {
                    self.channels.insert(ch_id, DvcChannel::Camera);
                    let done = self.cameras.opened(ch_id, &name);
                    dvc_out.camera.extend(done.events);
                    self.absorb_device(done.sends, done.closes, dvc_out);
                }
                DeviceKind::Microphone => {
                    self.channels.insert(ch_id, DvcChannel::Microphone);
                    let done = self.audio_input.opened(ch_id);
                    dvc_out.microphone.extend(done.events);
                    self.absorb_device(done.sends, done.closes, dvc_out);
                }
                DeviceKind::Usb => {
                    self.channels.insert(ch_id, DvcChannel::Usb);
                    let done = self.usb_hub.opened(ch_id);
                    dvc_out.usb.extend(done.events);
                    self.absorb_device(done.sends, done.closes, dvc_out);
                }
            }
        } else {
            log::debug!("[drdynvc] registering audio DVC channel: {}", name);
            let mut audio = RdpsndHandler::new();
            audio.set_announce_opus(self.announce_opus);
            self.channels.insert(ch_id, DvcChannel::Audio(audio));
        }
    }

    /// Close the graphics channel open on an id other than `ch_id`, which
    /// the server is opening the channel on, with an unsolicited DYNVC_CLOSE
    /// (MS-RDPEDYC 2.2.4, 3.2.5.2) that the server does not answer, and
    /// forget its handler and any reassembly, so its later data is dropped
    /// as an unopened channel's. At most one is open, but every one other
    /// than `ch_id` goes, whatever the map holds.
    fn close_other_graphics(&mut self, ch_id: u32, out: &mut Vec<Vec<u8>>) {
        let others: Vec<u32> = self
            .channels
            .iter()
            .filter(|&(&id, channel)| id != ch_id && matches!(channel, DvcChannel::Gfx(_)))
            .map(|(&id, _)| id)
            .collect();
        for other in others {
            log::warn!(
                "[drdynvc] CREATE_REQ ch={ch_id} opens graphics while ch={other} has it open: \
                 closing the graphics channel on ch={other}, as a session keeps one"
            );
            self.channels.remove(&other);
            self.fragments.remove(&other);
            out.push(build_close(other, ch_id_size(other)));
        }
    }

    // ── DATA_FIRST ────────────────────────────────────────────────────────────

    fn handle_data_first(
        &mut self,
        data: &[u8],
        cb_ch_id: u8,
        sp: u8,
        out: &mut DvcOutput,
    ) -> Result<(), RdpError> {
        let id_bytes = ch_id_len(cb_ch_id);
        let len_bytes = len_field_len(sp);
        let header_sz = 1 + id_bytes + len_bytes;
        if data.len() < header_sz {
            return Ok(());
        }

        let ch_id = read_ch_id(data, 1, cb_ch_id);
        let total = read_len(&data[1 + id_bytes..], sp) as usize;
        let payload = &data[header_sz..];

        // Data for a channel never created has no reader, and must not
        // take a reassembly slot a real channel needs (CH-19).
        if !self.channels.contains_key(&ch_id) {
            log::debug!("[drdynvc] DATA_FIRST for unknown ch={} dropped", ch_id);
            return Ok(());
        }
        // Length is the whole message's size (2.2.3.1): a first chunk
        // longer than it is malformed, not the start of a fragment (CH-20).
        if payload.len() > total {
            log::warn!(
                "[drdynvc] DATA_FIRST ch={} carries {} bytes of a {}-byte message, dropped",
                ch_id,
                payload.len(),
                total
            );
            self.fragments.remove(&ch_id);
            return self.message_lost(ch_id);
        }

        if total > MAX_DVC_MESSAGE_LEN {
            log::warn!(
                "[drdynvc] DATA_FIRST ch={} Length={} exceeds {} bytes, closing channel",
                ch_id,
                total,
                MAX_DVC_MESSAGE_LEN
            );
            self.fragments.remove(&ch_id);
            // The message is lost as surely as one cut short: a graphics
            // channel's stream with it (DEC-REQ-004).
            self.message_lost(ch_id)?;
            if self.channels.remove(&ch_id).is_some() {
                out.outgoing.push(build_close(ch_id, ch_id_size(ch_id)));
            }
            return Ok(());
        }

        if total == payload.len() {
            // A whole message in its first chunk. A DATA_FIRST starts a
            // message (2.2.3.1), so a reassembly the channel still had is
            // over: left in place it would take the channel's next whole
            // DATA messages as its own chunks (audit 2026-10-22, BUG-001).
            if self.fragments.remove(&ch_id).is_some() {
                self.message_lost(ch_id)?;
            }
            self.dispatch_channel_data(ch_id, payload, out)?;
        } else {
            // A DATA_FIRST on a channel already reassembling restarts that
            // reassembly in place; only a new channel can grow the map. The
            // channel that would exceed the cap is closed rather than its
            // PDU dropped, for the same reason as the message-length cap
            // above: its later chunks must not be read as whole messages.
            if !self.fragments.contains_key(&ch_id) && self.fragments.len() >= MAX_DVC_REASSEMBLIES
            {
                log::warn!(
                    "[drdynvc] DATA_FIRST ch={} would exceed {} concurrent reassemblies, closing channel",
                    ch_id,
                    MAX_DVC_REASSEMBLIES
                );
                self.message_lost(ch_id)?;
                if self.channels.remove(&ch_id).is_some() {
                    out.outgoing.push(build_close(ch_id, ch_id_size(ch_id)));
                }
                return Ok(());
            }
            // The buffer grows with the bytes actually received; the wire
            // Length is only the completion mark, never an allocation size.
            let frag = Fragment {
                buf: payload.to_vec(),
                expected: total,
            };
            if self.fragments.insert(ch_id, frag).is_some() {
                self.message_lost(ch_id)?;
            }
        }
        Ok(())
    }

    // ── DATA ──────────────────────────────────────────────────────────────────

    fn handle_data(
        &mut self,
        data: &[u8],
        cb_ch_id: u8,
        out: &mut DvcOutput,
    ) -> Result<(), RdpError> {
        let id_bytes = ch_id_len(cb_ch_id);
        if data.len() < 1 + id_bytes {
            return Ok(());
        }
        let ch_id = read_ch_id(data, 1, cb_ch_id);
        let payload = &data[1 + id_bytes..];
        if !self.channels.contains_key(&ch_id) {
            log::debug!("[drdynvc] DATA for unknown ch={} dropped", ch_id);
            return Ok(());
        }

        // Reassemble or dispatch directly
        let Some(frag) = self.fragments.get_mut(&ch_id) else {
            // No fragment in progress → single-shot data
            return self.dispatch_channel_data(ch_id, payload, out);
        };
        frag.buf.extend_from_slice(payload);
        if frag.buf.len() < frag.expected {
            return Ok(());
        }
        let Some(frag) = self.fragments.remove(&ch_id) else {
            return Ok(());
        };
        // A message that ran past its Length is malformed (CH-20).
        if frag.buf.len() > frag.expected {
            log::warn!(
                "[drdynvc] DATA ch={} ran {} bytes past its {}-byte message, dropped",
                ch_id,
                frag.buf.len() - frag.expected,
                frag.expected
            );
            return self.message_lost(ch_id);
        }
        self.dispatch_channel_data(ch_id, &frag.buf, out)
    }

    /// A message on `ch_id` was lost in its reassembly. rdpsnd reads a
    /// message by its place rather than its header, a WaveInfo's Wave PDU
    /// (MS-RDPEA 2.2.3.4), so its handler is told (audit 2026-10-22,
    /// BUG-023). A graphics message is a ZGFX payload the server's history
    /// holds and ours never will, so it loses the stream, and the session
    /// with it (DEC-REQ-004).
    fn message_lost(&mut self, ch_id: u32) -> Result<(), RdpError> {
        match self.channels.get_mut(&ch_id) {
            Some(DvcChannel::Audio(rdpsnd)) => rdpsnd.message_lost(),
            Some(DvcChannel::Gfx(gfx)) => return Err(gfx.message_lost()),
            _ => {}
        }
        Ok(())
    }

    /// A message of the static `drdynvc` channel was lost below this layer,
    /// in its chunk reassembly (MS-RDPBCGR 3.1.5.2.2: a chain cut short, run
    /// past its length, or dropped unread), so whichever dynamic channel it
    /// carried data for lost it, with no way to say which. rdpsnd forgets a
    /// Wave it awaited, as for a DVC message it lost (BUG-023), and an open
    /// graphics channel's ZGFX stream is lost, which ends the session
    /// (DEC-REQ-004): its history may be one payload short of the server's.
    pub(crate) fn static_message_lost(&mut self) -> Result<(), RdpError> {
        let mut lost = None;
        for channel in self.channels.values_mut() {
            match channel {
                DvcChannel::Audio(rdpsnd) => rdpsnd.message_lost(),
                DvcChannel::Gfx(gfx) => lost = Some(gfx.message_lost()),
                _ => {}
            }
        }
        lost.map_or(Ok(()), Err)
    }

    // ── Channel dispatch ──────────────────────────────────────────────────────

    fn dispatch_channel_data(
        &mut self,
        ch_id: u32,
        data: &[u8],
        out: &mut DvcOutput,
    ) -> Result<(), RdpError> {
        let cb_ch_id = ch_id_size(ch_id);
        match self.channels.get_mut(&ch_id) {
            Some(DvcChannel::Gfx(gfx)) => {
                #[cfg(any(test, feature = "testing"))]
                if let Some(tap) = self.graphics_tap.as_mut() {
                    tap(data);
                }
                let (new_bitmaps, new_h264, replies, rs) = gfx.process(data)?;
                let at = out.bitmaps.len();
                out.picture_steps.extend(
                    gfx.take_picture_steps()
                        .into_iter()
                        .map(|(i, step)| (at + i, step)),
                );
                out.picture_reads.extend(gfx.take_picture_read());
                out.bitmaps.extend(new_bitmaps);
                out.h264_nals.extend(new_h264);
                if rs.is_some() {
                    out.reset = rs;
                }
                out.painted.add(gfx.take_painted());
                // With the replies, any acknowledgement the handler had to
                // give up waiting for (`MAX_FRAMES_AWAITING_DECODE`).
                for r in replies.into_iter().chain(gfx.take_ready_acks()) {
                    out.outgoing.extend(wrap_data_pdus(ch_id, cb_ch_id, &r));
                }
            }
            Some(DvcChannel::Audio(rdpsnd)) => {
                let (response, event) = rdpsnd.process_data(data);
                if !response.is_empty() {
                    out.outgoing
                        .extend(wrap_data_pdus(ch_id, cb_ch_id, &response));
                }
                if let Some(ev) = event {
                    out.audio.push(ev);
                }
            }
            Some(DvcChannel::Display(display)) => {
                // Untrusted bytes on a server-driven channel: a PDU we
                // cannot read costs this request, not the session.
                if let Err(e) = display.process(data) {
                    log::warn!("[drdynvc] display control: {e}");
                }
            }
            Some(DvcChannel::Camera) => {
                let done = self.cameras.process(ch_id, data);
                out.camera.extend(done.events);
                self.absorb_device(done.sends, done.closes, out);
            }
            Some(DvcChannel::Microphone) => {
                let done = self.audio_input.process(ch_id, data);
                out.microphone.extend(done.events);
                self.absorb_device(done.sends, done.closes, out);
            }
            Some(DvcChannel::Usb) => {
                let done = self.usb_hub.process(ch_id, data);
                out.usb.extend(done.events);
                self.absorb_device(done.sends, done.closes, out);
            }
            // A channel never opened, or one refused at its CREATE_REQ.
            // Dropping the data is right; dropping it in silence is not,
            // because then the only way to learn what a server sends on a
            // channel is to implement it first.
            None => {
                log::trace!("[drdynvc] {} bytes for unopened ch={}", data.len(), ch_id);
            }
        }
        Ok(())
    }
}

// ── Encoding helpers ──────────────────────────────────────────────────────────

/// Number of bytes used for the channel ID field.
fn ch_id_len(cb_ch_id: u8) -> usize {
    match cb_ch_id {
        0 => 1,
        1 => 2,
        _ => 4,
    }
}

/// Number of bytes used for the length field (DATA_FIRST only).
fn len_field_len(sp: u8) -> usize {
    match sp {
        0 => 1,
        1 => 2,
        _ => 4,
    }
}

/// Read a channel ID from `data[offset..]` based on `cb_ch_id`.
fn read_ch_id(data: &[u8], offset: usize, cb_ch_id: u8) -> u32 {
    let len = ch_id_len(cb_ch_id);
    if offset + len > data.len() {
        return 0;
    }
    match len {
        1 => u32::from(data[offset]),
        2 => u32::from(u16::from_le_bytes([data[offset], data[offset + 1]])),
        _ => u32::from_le_bytes([
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
        ]),
    }
}

/// Read a length field from `data[0..]` based on `sp`.
///
/// MS-RDPEDYC 2.2.3.1 defines Sp 0, 1 and 2 (one, two and four bytes). The
/// reserved value 3 must be read at the same width `len_field_len` skips
/// for it, so the two stay in step (FreeRDP reads it as four bytes too).
fn read_len(data: &[u8], sp: u8) -> u32 {
    match (sp, data) {
        (0, [b0, ..]) => u32::from(*b0),
        (1, [b0, b1, ..]) => u32::from(u16::from_le_bytes([*b0, *b1])),
        (2 | 3, [b0, b1, b2, b3, ..]) => u32::from_le_bytes([*b0, *b1, *b2, *b3]),
        _ => 0,
    }
}

/// Read a null-terminated UTF-8 string.
fn read_cstring(data: &[u8]) -> String {
    let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    String::from_utf8_lossy(&data[..end]).into_owned()
}

/// Determine cb_ch_id encoding for a given channel ID.
fn ch_id_size(ch_id: u32) -> u8 {
    if ch_id <= 0xFF {
        0
    } else if ch_id <= 0xFFFF {
        1
    } else {
        2
    }
}

/// Write a channel ID into a buffer, returning the number of bytes written.
fn write_ch_id(buf: &mut Vec<u8>, ch_id: u32, cb_ch_id: u8) {
    // MS-RDPEDYC 2.2.2.1: cbChId names how many octets ChannelId takes, and
    // the value is little-endian, so each width is a prefix of its bytes.
    let le = ch_id.to_le_bytes();
    buf.extend_from_slice(&le[..ch_id_len(cb_ch_id).min(le.len())]);
}

/// A DVC PDU's most bytes, its header included (MS-RDPEDYC 2.2.3.1, 2.2.3.2).
const MAX_DVC_PDU: usize = 1600;

/// The most message bytes a single DYNVC_DATA carries (2.2.3.2): a longer
/// message goes as a DYNVC_DATA_FIRST and DYNVC_DATA PDUs (3.1.5.1.1).
const MAX_SINGLE_DVC_DATA: usize = 1590;

/// `payload` on `ch_id` as the DVC PDUs that carry it: one DYNVC_DATA up to
/// [`MAX_SINGLE_DVC_DATA`] bytes, else a DYNVC_DATA_FIRST (2.2.3.1) with the
/// message's whole length and as much as fits in [`MAX_DVC_PDU`], then
/// DYNVC_DATA PDUs of the rest, each within it (3.1.5.1.1, 3.1.5.1.2). Each
/// PDU goes out as one static channel message. Until 2026-10-23 every reply
/// went as one DYNVC_DATA, whatever its length (audit 2026-10-22, BUG-022).
fn wrap_data_pdus(ch_id: u32, cb_ch_id: u8, payload: &[u8]) -> Vec<Vec<u8>> {
    if payload.len() <= MAX_SINGLE_DVC_DATA {
        return vec![wrap_data_pdu(ch_id, cb_ch_id, payload)];
    }
    // The Length field's width (Sp, 2.2.3.1): 16 bits unless the message
    // needs 32. A message is never longer than a u32.
    let total = u32::try_from(payload.len()).unwrap_or(u32::MAX);
    let (sp, length) = match u16::try_from(total) {
        Ok(short) => (1u8, short.to_le_bytes().to_vec()),
        Err(_) => (2u8, total.to_le_bytes().to_vec()),
    };
    let mut first = vec![(CMD_DATA_FIRST << 4) | (sp << 2) | (cb_ch_id & 0x03)];
    write_ch_id(&mut first, ch_id, cb_ch_id);
    first.extend_from_slice(&length);
    let (head, mut rest) =
        payload.split_at(MAX_DVC_PDU.saturating_sub(first.len()).min(payload.len()));
    first.extend_from_slice(head);
    let mut pdus = vec![first];
    let room = MAX_DVC_PDU - (1 + ch_id_len(cb_ch_id));
    while !rest.is_empty() {
        let (chunk, tail) = rest.split_at(room.min(rest.len()));
        pdus.push(wrap_data_pdu(ch_id, cb_ch_id, chunk));
        rest = tail;
    }
    pdus
}

/// One DYNVC_DATA PDU of `payload` (2.2.3.2), which the caller keeps within
/// [`MAX_SINGLE_DVC_DATA`] or [`wrap_data_pdus`] splits.
fn wrap_data_pdu(ch_id: u32, cb_ch_id: u8, payload: &[u8]) -> Vec<u8> {
    let mut pdu = Vec::with_capacity(1 + ch_id_len(cb_ch_id) + payload.len());
    let header = (CMD_DATA << 4) | (cb_ch_id & 0x03);
    pdu.push(header);
    write_ch_id(&mut pdu, ch_id, cb_ch_id);
    pdu.extend_from_slice(payload);
    pdu
}

/// DYNVC_SOFT_SYNC_RESPONSE (MS-RDPEDYC 2.2.5.2): the header (Cmd 9, Sp
/// and cbId 0), a Pad byte, NumberOfTunnels as a 32-bit integer, and the
/// tunnels, of which this client, which never advertises
/// SOFTSYNC_TCP_TO_UDP and so should never be asked (3.1.5.3), lists none.
/// It was five bytes until 2026-10-23 (CH-22), the Pad missing.
fn build_soft_sync_response() -> Vec<u8> {
    let mut pdu = vec![(CMD_SOFT_SYNC_RESPONSE << 4), 0x00];
    pdu.extend_from_slice(&0u32.to_le_bytes());
    pdu
}

/// Build DYNVC_CLOSE PDU (MS-RDPEDYC 2.2.4): either side may close a channel.
fn build_close(ch_id: u32, cb_ch_id: u8) -> Vec<u8> {
    let mut pdu = Vec::with_capacity(1 + ch_id_len(cb_ch_id));
    pdu.push((CMD_CLOSE << 4) | (cb_ch_id & 0x03));
    write_ch_id(&mut pdu, ch_id, cb_ch_id);
    pdu
}

/// Build DYNVC_CREATE_RSP PDU.
/// Header Cmd=1 (same as CREATE_REQ), direction implies it's the response.
fn build_create_rsp(ch_id: u32, cb_ch_id: u8, status: u32) -> Vec<u8> {
    let mut pdu = Vec::with_capacity(1 + ch_id_len(cb_ch_id) + 4);
    let header = (0x01u8 << 4) | (cb_ch_id & 0x03);
    pdu.push(header);
    write_ch_id(&mut pdu, ch_id, cb_ch_id);
    pdu.extend_from_slice(&status.to_le_bytes());
    pdu
}

#[cfg(test)]
mod tests {
    //! Characterization tests: they pin the handler's current behaviour for
    //! every DYNVC PDU (MS-RDPEDYC 2.2) so later changes are deliberate.
    use super::*;
    use crate::protocol::rdpgfx::build_caps_advertise;
    use crate::protocol::rdpgfx::tests::{
        create_surface, end_frame, map_surface, pdu, reset_graphics, start_frame, surfaces_held,
        wts1_uncompressed, zgfx_raw,
    };
    use log::Level;
    use proptest::prelude::*;

    const E_FAIL: u32 = 0x8000_4005;

    /// DYNVC header byte (2.2): Cmd, Sp, cbChId.
    fn header(cmd: u8, sp: u8, cb: u8) -> u8 {
        (cmd << 4) | ((sp & 3) << 2) | (cb & 3)
    }

    /// ChannelId at the width `cb` selects (0: u8, 1: u16, 2 or 3: u32).
    fn put_ch_id(buf: &mut Vec<u8>, ch_id: u32, cb: u8) {
        match cb {
            0 => buf.push(ch_id as u8),
            1 => buf.extend_from_slice(&(ch_id as u16).to_le_bytes()),
            _ => buf.extend_from_slice(&ch_id.to_le_bytes()),
        }
    }

    /// Length at the width `sp` selects (0: u8, 1: u16, 2 or 3: u32).
    fn put_len(buf: &mut Vec<u8>, len: u32, sp: u8) {
        match sp {
            0 => buf.push(len as u8),
            1 => buf.extend_from_slice(&(len as u16).to_le_bytes()),
            _ => buf.extend_from_slice(&len.to_le_bytes()),
        }
    }

    /// DYNVC_CAPS_VERSIONn request (2.2.1.1): header, pad, version, no priorities.
    fn caps_req(version: u16) -> Vec<u8> {
        let mut p = vec![header(CMD_CAPABILITIES, 0, 0), 0];
        p.extend_from_slice(&version.to_le_bytes());
        p
    }

    /// DYNVC_CREATE_REQ (2.2.2.1): header, ChannelId, NUL-terminated name.
    fn create_req(cb: u8, ch_id: u32, name: &str) -> Vec<u8> {
        let mut p = vec![header(CMD_CREATE_REQ, 0, cb)];
        put_ch_id(&mut p, ch_id, cb);
        p.extend_from_slice(name.as_bytes());
        p.push(0);
        p
    }

    /// DYNVC_DATA_FIRST (2.2.3.1): header, ChannelId, Length, Data.
    fn data_first(cb: u8, sp: u8, ch_id: u32, total: u32, payload: &[u8]) -> Vec<u8> {
        let mut p = vec![header(CMD_DATA_FIRST, sp, cb)];
        put_ch_id(&mut p, ch_id, cb);
        put_len(&mut p, total, sp);
        p.extend_from_slice(payload);
        p
    }

    /// DYNVC_DATA (2.2.3.2): header, ChannelId, Data.
    fn data(cb: u8, ch_id: u32, payload: &[u8]) -> Vec<u8> {
        let mut p = vec![header(CMD_DATA, 0, cb)];
        put_ch_id(&mut p, ch_id, cb);
        p.extend_from_slice(payload);
        p
    }

    /// DYNVC_CLOSE (2.2.4): header, ChannelId.
    fn close(cb: u8, ch_id: u32) -> Vec<u8> {
        let mut p = vec![header(CMD_CLOSE, 0, cb)];
        put_ch_id(&mut p, ch_id, cb);
        p
    }

    /// DYNVC_SOFT_SYNC_REQUEST (2.2.5.1): header, pad, Length, Flags, NumberOfTunnels.
    fn soft_sync_req() -> Vec<u8> {
        let mut p = vec![header(CMD_SOFT_SYNC_REQUEST, 0, 0), 0];
        p.extend_from_slice(&12u32.to_le_bytes());
        p.extend_from_slice(&0u16.to_le_bytes());
        p.extend_from_slice(&0u16.to_le_bytes());
        p
    }

    /// The DYNVC_CREATE_RSP the handler is expected to send back.
    fn create_rsp(cb: u8, ch_id: u32, status: u32) -> Vec<u8> {
        let mut p = vec![header(CMD_CREATE_REQ, 0, cb)];
        put_ch_id(&mut p, ch_id, cb);
        p.extend_from_slice(&status.to_le_bytes());
        p
    }

    /// RDPSND Training PDU and its confirm, the simplest request/response
    /// pair to prove data reached the audio channel.
    const TRAINING: [u8; 8] = [0x06, 0x00, 0x04, 0x00, 0x34, 0x12, 0x00, 0x04];

    fn empty(out: &DvcOutput) -> bool {
        out.bitmaps.is_empty()
            && out.h264_nals.is_empty()
            && out.outgoing.is_empty()
            && out.audio.is_empty()
            && out.reset.is_none()
            && out.painted.is_empty()
    }

    fn with_audio(cb: u8, ch_id: u32) -> DrdynvcHandler {
        let mut h = DrdynvcHandler::new();
        let out = h
            .process(&create_req(cb, ch_id, AUDIO_DVC_CHANNEL_NAME))
            .unwrap();
        assert_eq!(out.outgoing, vec![create_rsp(cb, ch_id, 0)]);
        h
    }

    fn with_gfx(cb: u8, ch_id: u32) -> DrdynvcHandler {
        let mut h = DrdynvcHandler::new();
        let out = h.process(&create_req(cb, ch_id, GFX_CHANNEL_NAME)).unwrap();
        assert_eq!(out.outgoing.len(), 2);
        h
    }

    #[test]
    fn default_and_new_start_with_no_channels() {
        let h = DrdynvcHandler::default();
        assert!(h.channels.is_empty());
        assert!(h.fragments.is_empty());
        assert_eq!(h.server_version, 1);
    }

    #[test]
    fn empty_input_produces_nothing() {
        let mut h = DrdynvcHandler::new();
        assert!(empty(&h.process(&[]).unwrap()));
    }

    #[test]
    fn capabilities_are_answered_with_the_lower_of_server_and_two() {
        // CH-9: version 3 is what lets the server send DATA_FIRST_COMPRESSED
        // and DATA_COMPRESSED (MS-RDPEDYC 2.2.3.3, 2.2.3.4), which this
        // client does not decompress, so it never claims it. This test
        // pinned the answer of 3 and now asserts 2.
        for (server, expected) in [(1u16, 1u16), (2, 2), (3, 2), (4, 2), (0xffff, 2), (0, 0)] {
            let mut h = DrdynvcHandler::new();
            let out = h.process(&caps_req(server)).unwrap();
            assert_eq!(h.server_version, server);
            let mut rsp = vec![0x50, 0x00];
            rsp.extend_from_slice(&expected.to_le_bytes());
            assert_eq!(out.outgoing, vec![rsp], "server version {server}");
        }
    }

    #[test]
    fn capabilities_shorter_than_four_bytes_are_ignored() {
        let mut h = DrdynvcHandler::new();
        assert!(empty(&h.process(&caps_req(2)[..3]).unwrap()));
        assert_eq!(h.server_version, 1);
    }

    #[test]
    fn create_gfx_answers_ok_then_caps_advertise_at_the_request_id_width() {
        for cb in 0..=3u8 {
            let ch_id = 0x0A;
            let mut h = DrdynvcHandler::new();
            let out = h.process(&create_req(cb, ch_id, GFX_CHANNEL_NAME)).unwrap();
            let mut wrapped = vec![header(CMD_DATA, 0, cb)];
            put_ch_id(&mut wrapped, ch_id, cb);
            wrapped.extend_from_slice(&build_caps_advertise());
            assert_eq!(
                out.outgoing,
                vec![create_rsp(cb, ch_id, 0), wrapped],
                "cb={cb}"
            );
            assert!(matches!(h.channels.get(&ch_id), Some(DvcChannel::Gfx(_))));
        }
    }

    /// RDPGFX_WIRE_TO_SURFACE_PDU_1 (MS-RDPEGFX 2.2.2.1) carrying an AVC420
    /// bitmap (2.2.4.4) of one region and one IDR slice.
    fn avc420_frame(surface: u16) -> Vec<u8> {
        let rect = [0u16, 0, 16, 16];
        let mut bmp = 1u32.to_le_bytes().to_vec();
        for v in rect {
            bmp.extend_from_slice(&v.to_le_bytes());
        }
        bmp.extend_from_slice(&[0x00, 0x00]);
        bmp.extend_from_slice(&[0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00]);
        let mut body = surface.to_le_bytes().to_vec();
        body.extend_from_slice(&0x000Bu16.to_le_bytes()); // RDPGFX_CODECID_AVC420
        body.push(0x20);
        for v in rect {
            body.extend_from_slice(&v.to_le_bytes());
        }
        body.extend_from_slice(&(bmp.len() as u32).to_le_bytes());
        body.extend_from_slice(&bmp);
        pdu(0x0001, &body)
    }

    /// Every graphics channel hands H.264 on raw, a channel the server
    /// opens again included, each access unit naming its surface.
    #[test]
    fn every_gfx_channel_hands_h264_on_raw() {
        let mut h = DrdynvcHandler::new();
        for ch_id in [1, 2] {
            h.process(&create_req(0, ch_id, GFX_CHANNEL_NAME)).unwrap();
            h.process(&data(0, ch_id, &zgfx_raw(&create_surface(1, 16, 16))))
                .unwrap();
            let out = h
                .process(&data(0, ch_id, &zgfx_raw(&avc420_frame(1))))
                .unwrap();
            assert!(out.bitmaps.is_empty(), "channel {ch_id}");
            let units: Vec<_> = out
                .h264_nals
                .iter()
                .map(|nal| (nal.surface_id, nal.is_key, nal.data.clone()))
                .collect();
            assert_eq!(
                units,
                [(1, true, vec![0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00])],
                "channel {ch_id}"
            );
        }
    }

    /// The ids of the graphics channels open now.
    fn graphics_channels(h: &DrdynvcHandler) -> Vec<u32> {
        let mut ids: Vec<u32> = h
            .channels
            .iter()
            .filter(|(_, ch)| matches!(ch, DvcChannel::Gfx(_)))
            .map(|(&id, _)| id)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// The surfaces every graphics handler of the session holds together, in
    /// number and in the bytes counted against `MAX_SURFACE_BYTES`.
    fn graphics_surfaces_held(h: &DrdynvcHandler) -> (usize, u64) {
        h.channels
            .values()
            .filter_map(|ch| match ch {
                DvcChannel::Gfx(gfx) => Some(surfaces_held(gfx)),
                _ => None,
            })
            .fold((0, 0), |(count, bytes), (more, held)| {
                (count + more, bytes + held as u64)
            })
    }

    /// Q1-03 (release review 2026-11-06): the surface bounds, and the bitmap
    /// cache's, are one graphics handler's, and every graphics channel the
    /// server opened had a handler of its own, up to 64 at once: five
    /// channels of four 8192x8192 surfaces held 5 GiB, past wasm32's 4 GiB,
    /// and two of 256 empty ones held 512 surfaces. A session keeps one
    /// graphics channel: one opened on a new id closes the one open before
    /// it (an unsolicited DYNVC_CLOSE, MS-RDPEDYC 3.2.5.2), whose data is
    /// then dropped as an unopened channel's, so the bounds are the
    /// session's.
    #[test]
    fn a_session_keeps_one_graphics_channel_so_the_surface_bounds_are_its_own() {
        crate::test_log::install();
        let mut h = DrdynvcHandler::new();
        let four_monitors: Vec<u8> = (1..=4)
            .flat_map(|id| create_surface(id, 8192, 8192))
            .collect();
        let mut replies = Vec::new();
        for ch_id in 1..=5u32 {
            let out = h.process(&create_req(0, ch_id, GFX_CHANNEL_NAME)).unwrap();
            replies.push(out.outgoing);
            h.process(&data(0, ch_id, &zgfx_raw(&four_monitors)))
                .unwrap();
        }
        assert_eq!(
            graphics_surfaces_held(&h),
            (4, 4 * 8192 * 8192 * 4),
            "one channel's four monitors, 1 GiB"
        );
        assert_eq!(graphics_channels(&h), [5]);
        for (ch_id, replies) in (1..=5u32).zip(replies) {
            let mut advertise = vec![header(CMD_DATA, 0, 0), ch_id as u8];
            advertise.extend_from_slice(&build_caps_advertise());
            let mut expected = Vec::new();
            if ch_id > 1 {
                expected.push(close(0, ch_id - 1));
            }
            expected.extend([create_rsp(0, ch_id, 0), advertise]);
            assert_eq!(replies, expected, "ch={ch_id}");
        }
        let said = crate::test_log::records()
            .into_iter()
            .filter(|(level, text)| {
                *level == Level::Warn && text.contains("closing the graphics channel")
            })
            .count();
        assert_eq!(said, 4, "one warning for each channel closed");
        // A closed channel's frame is acknowledged by nobody, the open one's
        // as ever.
        assert!(empty(
            &h.process(&data(0, 4, &zgfx_raw(&end_frame(9)))).unwrap()
        ));
        let out = h.process(&data(0, 5, &zgfx_raw(&end_frame(9)))).unwrap();
        assert_eq!(out.outgoing.len(), 1, "channel 5 acknowledges its frame");

        // 256 surfaces of 0x0 on each of two channels: 256 held, not 512.
        let mut h = DrdynvcHandler::new();
        let empty_ones: Vec<u8> = (0..256u16)
            .flat_map(|id| create_surface(id, 0, 0))
            .collect();
        for ch_id in [1, 2] {
            h.process(&create_req(0, ch_id, GFX_CHANNEL_NAME)).unwrap();
            // 3,842 bytes: a DATA_FIRST and the DATA PDUs of the rest.
            for chunk in wrap_data_pdus(ch_id, 0, &zgfx_raw(&empty_ones)) {
                h.process(&chunk).unwrap();
            }
        }
        assert_eq!(graphics_surfaces_held(&h), (256, 0));
        assert_eq!(graphics_channels(&h), [2]);
    }

    /// The graphics channel closed for another forgets the message it was
    /// reassembling (T1-01, docs/audit/2026-11-06-release-review/): nothing
    /// clears it later, since the closed id's DATA PDUs are dropped as an
    /// unopened channel's and the server's own DYNVC_CLOSE for it finds no
    /// channel, so a stale fragment would hold one of the
    /// `MAX_DVC_REASSEMBLIES` slots for the session, and the eighth message
    /// begun on a live channel after it would close that channel.
    #[test]
    fn a_graphics_channel_closed_for_another_forgets_its_reassembly() {
        let mut h = with_gfx(0, 1);
        h.process(&data_first(0, 1, 1, 3000, &[0; 100])).unwrap();
        assert!(h.fragments.contains_key(&1), "a message begun on ch=1");
        h.process(&create_req(0, 2, GFX_CHANNEL_NAME)).unwrap();
        assert!(!h.fragments.contains_key(&1), "ch=1's message forgotten");

        // Every slot is a live channel's: a message begun on the graphics
        // channel and on seven audio channels, none closed for the cap.
        for ch_id in 10..17 {
            let out = h
                .process(&create_req(0, ch_id, AUDIO_DVC_CHANNEL_NAME))
                .unwrap();
            assert_eq!(out.outgoing, vec![create_rsp(0, ch_id, 0)]);
        }
        for ch_id in std::iter::once(2).chain(10..17) {
            let out = h
                .process(&data_first(0, 1, ch_id, 3000, &[0; 100]))
                .unwrap();
            assert!(out.outgoing.is_empty(), "ch={ch_id} kept open");
        }
        assert_eq!(h.fragments.len(), MAX_DVC_REASSEMBLIES);
    }

    /// A graphics channel opened again on its own id replaces its handler in
    /// place and closes nothing; one opened after the server closed the
    /// last is the one open, as grd and FreeRDP reopen it.
    #[test]
    fn a_graphics_channel_reopened_in_place_or_after_its_close_closes_nothing() {
        let mut h = with_gfx(0, 1);
        let out = h.process(&create_req(0, 1, GFX_CHANNEL_NAME)).unwrap();
        assert_eq!(out.outgoing.len(), 2, "the answer and CAPS_ADVERTISE");
        assert_eq!(out.outgoing[0], create_rsp(0, 1, 0));
        assert_eq!(graphics_channels(&h), [1]);
        let out = h.process(&close(0, 1)).unwrap();
        assert_eq!(out.outgoing, vec![close(0, 1)], "the close answered");
        let out = h.process(&create_req(0, 2, GFX_CHANNEL_NAME)).unwrap();
        assert_eq!(out.outgoing.len(), 2, "the answer and CAPS_ADVERTISE");
        assert_eq!(out.outgoing[0], create_rsp(0, 2, 0));
        assert_eq!(graphics_channels(&h), [2]);
    }

    #[test]
    fn create_audio_registers_either_audio_channel_name() {
        for name in [AUDIO_DVC_CHANNEL_NAME, AUDIO_LOSSY_CHANNEL_NAME] {
            let mut h = DrdynvcHandler::new();
            let out = h.process(&create_req(0, 5, name)).unwrap();
            assert_eq!(out.outgoing, vec![create_rsp(0, 5, 0)], "{name}");
            assert!(matches!(h.channels.get(&5), Some(DvcChannel::Audio(_))));
        }
    }

    /// The static rdpsnd channel is only half of it: the server also opens
    /// AUDIO_PLAYBACK_DVC, and accepting that is enough to start the capture
    /// the caller asked to avoid. Refuse it the way the VOR channels are
    /// refused, so the server stops offering it.
    #[test]
    fn audio_off_refuses_both_audio_channels() {
        for name in [AUDIO_DVC_CHANNEL_NAME, AUDIO_LOSSY_CHANNEL_NAME] {
            let mut h = DrdynvcHandler::new();
            h.set_audio(false);
            let out = h.process(&create_req(0, 5, name)).unwrap();
            assert_eq!(out.outgoing, vec![create_rsp(0, 5, E_FAIL)], "{name}");
            assert!(h.channels.is_empty(), "{name}");
        }
    }

    /// The dynamic channels grd 51 opens beside the ones this client reads
    /// (`grd-rdp-dvc-telemetry.c`, `grd-rdp-dvc-input.c`,
    /// `grd-rdp-dvc-camera-enumerator.c`).
    const GRD_CHANNELS_NOT_READ: [&str; 3] = [
        "Microsoft::Windows::RDS::Telemetry",
        "Microsoft::Windows::RDS::Input",
        "RDCamera_Device_Enumerator",
    ];

    /// MS-RDPEVOR's channels, which once went to a server that then moved
    /// video off RDPGFX and froze the picture.
    const VOR_CHANNELS: [&str; 3] = [
        "Microsoft::Windows::RDS::Video::Control::v08.01",
        "Microsoft::Windows::RDS::Video::Data::v08.01",
        "Microsoft::Windows::RDS::Geometry::v08.01",
    ];

    /// BUG-024: a channel this client does not read is refused with E_FAIL
    /// (MS-RDPEDYC 2.2.2.2) and leaves nothing behind, so its data is
    /// dropped by the dispatch that finds no channel, and the refusal is
    /// said at `debug` by the channel's name.
    #[test]
    fn a_channel_this_client_does_not_read_is_refused_and_its_data_dropped() {
        crate::test_log::install();
        for name in GRD_CHANNELS_NOT_READ.into_iter().chain(["ECHO"]) {
            let mut h = DrdynvcHandler::new();
            let out = h.process(&create_req(0, 9, name)).unwrap();
            assert_eq!(out.outgoing, vec![create_rsp(0, 9, E_FAIL)], "{name}");
            assert!(h.channels.is_empty(), "{name}");
            assert!(empty(&h.process(&data(0, 9, &TRAINING)).unwrap()), "{name}");
            assert!(empty(
                &h.process(&data_first(0, 0, 9, 8, &TRAINING[..3])).unwrap()
            ));
            assert!(h.fragments.is_empty(), "{name}");
            let said =
                format!("[drdynvc] refusing {name} on ch=9: a channel this client does not read");
            assert!(
                crate::test_log::records()
                    .iter()
                    .any(|(l, m)| *l == Level::Debug && *m == said),
                "{said:?}"
            );
        }
    }

    #[test]
    fn create_vor_channels_is_refused_with_e_fail_and_not_registered() {
        for name in VOR_CHANNELS {
            let mut h = DrdynvcHandler::new();
            let out = h.process(&create_req(1, 0x1234, name)).unwrap();
            assert_eq!(out.outgoing, vec![create_rsp(1, 0x1234, E_FAIL)], "{name}");
            assert!(h.channels.is_empty());
        }
    }

    /// The devices' channels (docs/design/2026-12-03-camera-microphone-and-usb.md)
    /// are refused as any channel this client does not read while the login
    /// did not ask for that device, whatever it asked for the others, and
    /// accepted, registered and closed as a device's once it did.
    #[test]
    fn a_devices_channel_is_accepted_only_when_the_login_asked_for_that_device() {
        for (name, camera, microphone, usb) in [
            ("RDCamera_Device_Enumerator", true, false, false),
            ("AUDIO_INPUT", false, true, false),
            ("URBDRC", false, false, true),
        ] {
            for others in [false, true] {
                let mut h = DrdynvcHandler::new();
                h.set_devices(others && !camera, others && !microphone, others && !usb);
                let out = h.process(&create_req(0, 9, name)).unwrap();
                assert_eq!(out.outgoing, vec![create_rsp(0, 9, E_FAIL)], "{name}");
                assert!(h.channels.is_empty(), "{name}");
            }
            let mut h = DrdynvcHandler::new();
            h.set_devices(camera, microphone, usb);
            let out = h.process(&create_req(0, 9, name)).unwrap();
            assert_eq!(out.outgoing.first(), Some(&create_rsp(0, 9, 0)), "{name}");
            assert!(h.device_of(9).is_some(), "{name}");
            let out = h.process(&close(0, 9)).unwrap();
            assert!(out.outgoing.contains(&close(0, 9)), "{name}");
            assert!(h.channels.is_empty(), "{name}");
        }
    }

    /// What a device hub answers goes out as the DVC PDUs that carry it on
    /// its channel, a long one as DATA_FIRST and DATA (MS-RDPEDYC 3.1.5.1)
    /// that read back to the payload, nothing for a channel that is not
    /// open, and a channel the hub closes as a DYNVC_CLOSE, forgotten.
    #[test]
    fn a_hubs_answer_goes_out_wrapped_and_its_closes_close() {
        let mut h = DrdynvcHandler::new();
        h.set_devices(true, false, false);
        h.process(&create_req(0, 9, "RDCamera_Device_Enumerator"))
            .unwrap();
        let payload: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
        let mut out = DvcOutput::default();
        h.absorb_device(
            vec![(9, payload.clone()), (12, vec![1; 8])],
            vec![],
            &mut out,
        );
        assert!(out.outgoing.len() > 1, "a 5000-byte answer is fragmented");
        assert_eq!(out.outgoing, wrap_data_pdus(9, 0, &payload));
        for pdu in &out.outgoing {
            assert!(pdu.len() <= MAX_DVC_PDU);
        }
        let mut out = DvcOutput::default();
        h.absorb_device(vec![], vec![9, 12], &mut out);
        assert_eq!(out.outgoing, vec![close(0, 9)]);
        assert!(h.channels.is_empty());
    }

    /// The microphone through the multiplexer in gnome-remote-desktop 51.0's
    /// own sequence (its `grd-rdp-dvc-audio-input.c`): the channel opened,
    /// its Version and Sound Formats (A-law then PCM, two channels, 44100
    /// Hz) answered, the Open answered with a Format Change and the Open
    /// Reply, and a packet of 441 frames sent as an Incoming Data PDU and a
    /// Data PDU long enough to need DATA_FIRST (MS-RDPEAI 1.3, MS-RDPEDYC
    /// 3.1.5.1). Each answer is a whole DVC message, in order.
    #[test]
    fn a_microphone_runs_through_the_multiplexer_as_gnome_remote_desktop_drives_it() {
        let format = |tag: u16, avg: u32, align: u16, bits: u16| {
            let mut f = tag.to_le_bytes().to_vec();
            f.extend_from_slice(&2u16.to_le_bytes());
            f.extend_from_slice(&44_100u32.to_le_bytes());
            f.extend_from_slice(&avg.to_le_bytes());
            f.extend_from_slice(&align.to_le_bytes());
            f.extend_from_slice(&bits.to_le_bytes());
            f.extend_from_slice(&0u16.to_le_bytes());
            f
        };
        let alaw = format(0x0006, 88_200, 2, 8);
        let pcm = format(0x0001, 176_400, 4, 16);
        let mut h = DrdynvcHandler::new();
        h.set_devices(false, true, false);
        let out = h.process(&create_req(0, 7, "AUDIO_INPUT")).unwrap();
        assert_eq!(
            out.outgoing,
            vec![create_rsp(0, 7, 0)],
            "the server speaks first"
        );

        let out = h.process(&data(0, 7, &[0x01, 2, 0, 0, 0])).unwrap();
        assert_eq!(out.outgoing, wrap_data_pdus(7, 0, &[0x01, 2, 0, 0, 0]));

        let mut formats = vec![0x02];
        formats.extend_from_slice(&2u32.to_le_bytes());
        formats.extend_from_slice(&(9 + 2 * 18u32).to_le_bytes());
        formats.extend_from_slice(&alaw);
        formats.extend_from_slice(&pcm);
        let out = h.process(&data(0, 7, &formats)).unwrap();
        let mut ours = vec![0x02];
        ours.extend_from_slice(&1u32.to_le_bytes());
        ours.extend_from_slice(&(9 + 18u32).to_le_bytes());
        ours.extend_from_slice(&pcm);
        let mut expected = wrap_data_pdus(7, 0, &[0x05]);
        expected.extend(wrap_data_pdus(7, 0, &ours));
        assert_eq!(out.outgoing, expected, "Incoming Data, then PCM alone");
        assert_eq!(out.microphone, vec![MicEvent::Ready]);

        let mut open = vec![0x03];
        open.extend_from_slice(&441u32.to_le_bytes());
        open.extend_from_slice(&0u32.to_le_bytes());
        open.extend_from_slice(&pcm);
        let out = h.process(&data(0, 7, &open)).unwrap();
        let mut expected = wrap_data_pdus(7, 0, &[0x07, 0, 0, 0, 0]);
        expected.extend(wrap_data_pdus(7, 0, &[0x04, 0, 0, 0, 0]));
        assert_eq!(
            out.outgoing, expected,
            "a Format Change, then the Open Reply"
        );
        let [MicEvent::Open {
            format,
            frames_per_packet,
        }] = out.microphone.as_slice()
        else {
            panic!("one Open");
        };
        assert_eq!(
            (format.tag, format.channels, format.samples_per_sec),
            (1, 2, 44_100)
        );
        assert_eq!(*frames_per_packet, 441);

        let packet = vec![0u8; 441 * 4];
        let out = h.microphone_data(&packet);
        let mut message = vec![0x06];
        message.extend_from_slice(&packet);
        let mut expected = wrap_data_pdus(7, 0, &[0x05]);
        expected.extend(wrap_data_pdus(7, 0, &message));
        assert_eq!(out.outgoing, expected);
        assert!(
            out.outgoing.len() >= 3,
            "the Data PDU needs DATA_FIRST and DATA"
        );

        let out = h.process(&close(0, 7)).unwrap();
        assert_eq!(out.microphone, vec![MicEvent::Closed]);
        assert!(
            h.microphone_data(&packet).outgoing.is_empty(),
            "nothing once closed"
        );
    }

    /// A camera through the multiplexer in gnome-remote-desktop 51.0's own
    /// sequence (its `grd-rdp-dvc-camera-enumerator.c` and
    /// `grd-rdp-dvc-camera-device.c`): the enumerator opened and the
    /// version agreed, the camera announced by the frontend, its channel
    /// opened and accepted, activated, its stream and media types listed,
    /// no property, a stream started, a sample asked for and answered with
    /// one longer than a DVC PDU (DATA_FIRST and DATA, MS-RDPEDYC 3.1.5.1),
    /// the stream stopped. MS-RDPECAM 1.3, 2.2.
    #[test]
    fn a_camera_runs_through_the_multiplexer_as_gnome_remote_desktop_drives_it() {
        let media = MediaType {
            format: crate::protocol::rdpecam::VideoFormat::H264,
            width: 640,
            height: 480,
            frame_rate_numerator: 30,
            frame_rate_denominator: 1,
            pixel_aspect_ratio_numerator: 1,
            pixel_aspect_ratio_denominator: 1,
            flags: 0x01,
        };
        let mut media_bytes = vec![0x01];
        for v in [640u32, 480, 30, 1, 1, 1] {
            media_bytes.extend_from_slice(&v.to_le_bytes());
        }
        media_bytes.push(0x01);

        let mut h = DrdynvcHandler::new();
        h.set_devices(true, false, false);
        let out = h
            .process(&create_req(0, 5, "RDCamera_Device_Enumerator"))
            .unwrap();
        let mut expected = vec![create_rsp(0, 5, 0)];
        expected.extend(wrap_data_pdus(5, 0, &[0x02, 0x03]));
        assert_eq!(out.outgoing, expected, "the client asks for version 2");
        assert!(
            h.add_camera(1, "Camera", &[media]).is_err(),
            "not before the version"
        );

        let out = h.process(&data(0, 5, &[0x02, 0x04])).unwrap();
        assert_eq!(out.camera, vec![CameraEvent::Ready]);

        let out = h.add_camera(1, "Camera", &[media]).unwrap();
        let mut added = vec![0x02, 0x05];
        for unit in "Camera".encode_utf16().chain([0]) {
            added.extend_from_slice(&unit.to_le_bytes());
        }
        added.extend_from_slice(b"RDCamera_Device_1\0");
        assert_eq!(out.outgoing, wrap_data_pdus(5, 0, &added));

        let out = h.process(&create_req(0, 6, "RDCamera_Device_1")).unwrap();
        assert_eq!(out.outgoing.first(), Some(&create_rsp(0, 6, 0)));

        let ask = |h: &mut DrdynvcHandler, msg: &[u8]| h.process(&data(0, 6, msg)).unwrap();
        let out = ask(&mut h, &[0x02, 0x07]);
        assert_eq!(out.outgoing, wrap_data_pdus(6, 0, &[0x02, 0x01]));
        assert_eq!(out.camera, vec![CameraEvent::Activated { camera: 1 }]);
        let out = ask(&mut h, &[0x02, 0x09]);
        assert_eq!(
            out.outgoing,
            wrap_data_pdus(6, 0, &[0x02, 0x0A, 0x01, 0x00, 0x01, 0x01, 0x01])
        );
        let out = ask(&mut h, &[0x02, 0x0B, 0x00]);
        let mut list = vec![0x02, 0x0C];
        list.extend_from_slice(&media_bytes);
        assert_eq!(out.outgoing, wrap_data_pdus(6, 0, &list));
        let out = ask(&mut h, &[0x02, 0x14]);
        assert_eq!(out.outgoing, wrap_data_pdus(6, 0, &[0x02, 0x15]));

        let mut start = vec![0x02, 0x0F, 0x00];
        start.extend_from_slice(&media_bytes);
        let out = ask(&mut h, &start);
        assert_eq!(out.outgoing, wrap_data_pdus(6, 0, &[0x02, 0x01]));
        assert_eq!(
            out.camera,
            vec![CameraEvent::Started {
                camera: 1,
                stream: 0,
                media_type: media,
            }]
        );

        let out = ask(&mut h, &[0x02, 0x11, 0x00]);
        assert!(
            out.outgoing.is_empty(),
            "the sample is the frontend's to make"
        );
        assert_eq!(
            out.camera,
            vec![CameraEvent::SampleWanted {
                camera: 1,
                stream: 0
            }]
        );
        let sample: Vec<u8> = (0..4000u32).map(|i| (i % 253) as u8).collect();
        let out = h.camera_sample(1, 0, &sample);
        let mut response = vec![0x02, 0x12, 0x00];
        response.extend_from_slice(&sample);
        assert_eq!(out.outgoing, wrap_data_pdus(6, 0, &response));
        assert!(out.outgoing.len() >= 3, "longer than a DVC PDU");
        assert!(
            h.camera_sample(1, 0, &sample).outgoing.is_empty(),
            "a sample no request owes is not sent"
        );

        let out = ask(&mut h, &[0x02, 0x10]);
        assert_eq!(out.outgoing, wrap_data_pdus(6, 0, &[0x02, 0x01]));
        assert_eq!(out.camera, vec![CameraEvent::Stopped { camera: 1 }]);

        let out = h.remove_camera(1);
        let mut removed = vec![0x02, 0x06];
        removed.extend_from_slice(b"RDCamera_Device_1\0");
        assert_eq!(out.outgoing, wrap_data_pdus(5, 0, &removed));
    }

    /// A camera's own channel is the hub's only once the frontend announced
    /// that camera: a server that opens one it was never told of is refused.
    #[test]
    fn a_camera_channel_never_announced_is_refused() {
        let mut h = DrdynvcHandler::new();
        h.set_devices(true, false, false);
        let out = h.process(&create_req(0, 9, "RDCamera_Device_7")).unwrap();
        assert_eq!(out.outgoing, vec![create_rsp(0, 9, E_FAIL)]);
        assert!(h.channels.is_empty());
    }

    /// A frontend's call for a device the login did not ask for is an
    /// error the frontend can say, not a message sent on no channel.
    #[test]
    fn a_device_call_the_login_did_not_ask_for_is_refused() {
        let mut h = DrdynvcHandler::new();
        let media = MediaType {
            format: crate::protocol::rdpecam::VideoFormat::H264,
            width: 640,
            height: 480,
            frame_rate_numerator: 30,
            frame_rate_denominator: 1,
            pixel_aspect_ratio_numerator: 1,
            pixel_aspect_ratio_denominator: 1,
            flags: 1,
        };
        assert!(h.add_camera(1, "Camera", &[media]).is_err());
        let info = UsbDeviceInfo {
            device_descriptor: vec![0; 18],
            configurations: vec![],
            product: None,
            manufacturer: None,
            serial: None,
            high_speed: true,
        };
        assert!(h.usb_add(1, &info).is_err());
        assert!(h.microphone_data(&[0; 4]).outgoing.is_empty());
    }

    #[test]
    fn create_without_a_channel_id_is_ignored() {
        let mut h = DrdynvcHandler::new();
        assert!(empty(
            &h.process(&[header(CMD_CREATE_REQ, 0, 1), 0x01]).unwrap()
        ));
        assert!(h.channels.is_empty());
    }

    /// A name the PDU ends before its NUL is read to the end; an empty one
    /// names no channel this client reads, so it is refused (BUG-024).
    #[test]
    fn create_name_without_a_terminator_registers_and_an_empty_one_is_refused() {
        let mut h = DrdynvcHandler::new();
        let mut req = create_req(0, 4, AUDIO_DVC_CHANNEL_NAME);
        req.pop();
        h.process(&req).unwrap();
        assert!(matches!(h.channels.get(&4), Some(DvcChannel::Audio(_))));

        let out = h.process(&[header(CMD_CREATE_REQ, 0, 0), 6]).unwrap();
        assert_eq!(out.outgoing, vec![create_rsp(0, 6, E_FAIL)]);
        assert!(!h.channels.contains_key(&6));
    }

    /// A name that is not UTF-8 is read lossily, and so is no name this
    /// client reads: it is refused (BUG-024).
    #[test]
    fn create_name_with_invalid_utf8_is_read_lossily_and_refused() {
        let mut h = DrdynvcHandler::new();
        let out = h
            .process(&[header(CMD_CREATE_REQ, 0, 0), 6, 0xff, 0xfe, 0])
            .unwrap();
        assert_eq!(out.outgoing, vec![create_rsp(0, 6, E_FAIL)]);
        assert!(h.channels.is_empty());
        assert_eq!(read_cstring(&[0xff, 0xfe, 0]), "\u{fffd}\u{fffd}");
    }

    #[test]
    fn data_to_an_audio_channel_returns_the_wrapped_reply() {
        let mut h = with_audio(0, 3);
        let out = h.process(&data(0, 3, &TRAINING)).unwrap();
        assert_eq!(out.outgoing, vec![data(0, 3, &TRAINING)]);
        assert!(out.audio.is_empty());
    }

    #[test]
    fn audio_delivered_over_a_dvc_channel_comes_back_as_an_audio_event() {
        // Server Audio Formats with one 8-bit mono PCM entry, then Wave2.
        let mut formats = vec![0x07, 0x00, 38, 0];
        formats.extend_from_slice(&[0u8; 14]);
        formats.extend_from_slice(&[1, 0, 0, 6, 0, 0]);
        formats.extend_from_slice(&[
            1, 0, 1, 0, 0x40, 0x1f, 0, 0, 0x40, 0x1f, 0, 0, 1, 0, 8, 0, 0, 0,
        ]);
        let mut wave2 = vec![0x0D, 0x00, 15, 0, 1, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0];
        wave2.extend_from_slice(&[7, 8, 9]);

        let mut h = with_audio(0, 3);
        let out = h.process(&data(0, 3, &formats)).unwrap();
        assert_eq!(out.outgoing.len(), 1, "Client Formats reply");
        assert!(out.audio.is_empty());
        let out = h.process(&data(0, 3, &wave2)).unwrap();
        assert_eq!(
            out.outgoing,
            vec![data(0, 3, &[0x05, 0, 4, 0, 1, 0, 3, 0])],
            "Wave Confirm"
        );
        assert_eq!(out.audio.len(), 1);
        assert_eq!(out.audio[0].data, vec![7, 8, 9]);
        assert_eq!(out.audio[0].format.sample_rate, 8000);
    }

    /// A Server Audio Formats PDU (MS-RDPEA 2.2.2.1), version 6, offering
    /// one 8-bit mono format at 8 kHz tagged `tag`: PCM (1) is one this
    /// client takes, ADPCM (2) one it does not.
    fn server_formats(tag: u16) -> Vec<u8> {
        let mut p = vec![0x07, 0x00, 38, 0];
        p.extend_from_slice(&[0u8; 14]);
        p.extend_from_slice(&[1, 0, 0, 6, 0, 0]);
        p.extend_from_slice(&tag.to_le_bytes());
        p.extend_from_slice(&[1, 0, 0x40, 0x1f, 0, 0, 0x40, 0x1f, 0, 0, 1, 0, 8, 0, 0, 0]);
        p
    }

    /// The audio dynamic channels carry MS-RDPEA as the static one does, so
    /// a format is agreed on one once its answer lists one (2.2.2.2), and
    /// only while it is open: closed (MS-RDPEDYC 2.2.4), or closed by this
    /// side for a message past the cap, its list goes with it (R3-11, RD-14
    /// of docs/audit/2026-11-06-release-review/).
    #[test]
    fn an_audio_channel_agrees_a_format_while_it_is_open() {
        let too_long = u32::try_from(MAX_DVC_MESSAGE_LEN + 1).unwrap();
        for name in [AUDIO_DVC_CHANNEL_NAME, AUDIO_LOSSY_CHANNEL_NAME] {
            for (how, closing) in [
                ("closed", close(0, 3)),
                ("past the cap", data_first(0, 2, 3, too_long, &[0])),
            ] {
                let mut h = DrdynvcHandler::new();
                assert!(!h.audio_agreed(), "{name}: no channel");
                h.process(&create_req(0, 3, name)).unwrap();
                assert!(!h.audio_agreed(), "{name}: open, nothing answered");
                let out = h.process(&data(0, 3, &server_formats(1))).unwrap();
                assert_eq!(out.outgoing.len(), 1, "{name}: the answer");
                assert!(h.audio_agreed(), "{name}");
                h.process(&closing).unwrap();
                assert!(h.channels.is_empty(), "{name}: {how}");
                assert!(!h.audio_agreed(), "{name}: {how}");
            }
        }
    }

    /// A CREATE_REQ for an audio channel already open replaces it with a
    /// handler that has answered nothing, and an answer listing no format
    /// agrees none, as on the static channel.
    #[test]
    fn an_audio_channel_opened_again_or_answered_with_none_agrees_none() {
        let mut h = with_audio(0, 3);
        h.process(&data(0, 3, &server_formats(1))).unwrap();
        assert!(h.audio_agreed());
        h.process(&create_req(0, 3, AUDIO_DVC_CHANNEL_NAME))
            .unwrap();
        assert!(!h.audio_agreed(), "opened again in place");

        let mut h = with_audio(0, 3);
        let out = h.process(&data(0, 3, &server_formats(2))).unwrap();
        assert_eq!(out.outgoing.len(), 1, "an empty answer goes all the same");
        assert!(!h.audio_agreed());
    }

    /// Two audio channels agree apart: one closing leaves the other's.
    #[test]
    fn one_audio_channel_closing_leaves_the_others_agreement() {
        let mut h = with_audio(0, 3);
        h.process(&create_req(0, 5, AUDIO_LOSSY_CHANNEL_NAME))
            .unwrap();
        h.process(&data(0, 3, &server_formats(1))).unwrap();
        h.process(&data(0, 5, &server_formats(1))).unwrap();
        h.process(&close(0, 3)).unwrap();
        assert!(h.audio_agreed(), "the lossy channel holds one still");
        h.process(&close(0, 5)).unwrap();
        assert!(!h.audio_agreed());
    }

    /// An audio channel refused at its CREATE_REQ, as a session that asked
    /// for no audio refuses it, keeps no handler, so its data agrees
    /// nothing.
    #[test]
    fn a_refused_audio_channel_agrees_nothing() {
        let mut h = DrdynvcHandler::new();
        h.set_audio(false);
        h.process(&create_req(0, 3, AUDIO_DVC_CHANNEL_NAME))
            .unwrap();
        let out = h.process(&data(0, 3, &server_formats(1))).unwrap();
        assert!(out.outgoing.is_empty(), "nothing answered");
        assert!(!h.audio_agreed());
    }

    #[test]
    fn replies_use_the_smallest_channel_id_width_regardless_of_the_request() {
        for (ch_id, reply_cb) in [(0x7fu32, 0u8), (0x100, 1), (0xffff, 1), (0x1_0000, 2)] {
            let mut h = with_audio(3, ch_id);
            let out = h.process(&data(3, ch_id, &TRAINING)).unwrap();
            assert_eq!(
                out.outgoing,
                vec![data(reply_cb, ch_id, &TRAINING)],
                "ch {ch_id:#x}"
            );
        }
    }

    #[test]
    fn data_to_an_unknown_or_unregistered_channel_is_dropped() {
        let mut h = DrdynvcHandler::new();
        assert!(empty(&h.process(&data(0, 42, &TRAINING)).unwrap()));
        assert!(empty(
            &h.process(&data_first(0, 0, 42, 8, &TRAINING)).unwrap()
        ));
        assert!(h.fragments.is_empty());
    }

    #[test]
    fn data_without_a_channel_id_is_ignored() {
        let mut h = with_audio(0, 3);
        assert!(empty(&h.process(&[header(CMD_DATA, 0, 2), 3, 0]).unwrap()));
    }

    #[test]
    fn data_first_with_a_matching_length_dispatches_at_once() {
        for sp in 0..=3u8 {
            let mut h = with_audio(0, 3);
            let out = h
                .process(&data_first(0, sp, 3, TRAINING.len() as u32, &TRAINING))
                .unwrap();
            assert_eq!(out.outgoing, vec![data(0, 3, &TRAINING)], "sp={sp}");
            assert!(h.fragments.is_empty());
        }
    }

    /// The reserved Sp=3 is sized as four bytes by `len_field_len`, so the
    /// Length must be read from those four bytes too; otherwise the header
    /// is skipped but the message is taken as empty, a zero-length fragment
    /// is opened and the payload is glued onto the next DATA.
    #[test]
    fn data_first_with_the_reserved_sp_value_reads_a_four_byte_length() {
        assert_eq!(read_len(&[8, 0, 0, 0], 3), 8);
        assert_eq!(read_len(&[8, 0, 0], 3), 0, "short field reads as zero");
        let mut h = with_audio(0, 3);
        let out = h.process(&data_first(0, 3, 3, 8, &TRAINING)).unwrap();
        assert_eq!(out.outgoing, vec![data(0, 3, &TRAINING)]);
        assert!(h.fragments.is_empty());
    }

    #[test]
    fn data_first_shorter_than_its_header_is_ignored() {
        let mut h = with_audio(0, 3);
        let p = data_first(1, 2, 3, 8, &[]);
        for n in 0..p.len() {
            assert!(empty(&h.process(&p[..n]).unwrap()), "{n}");
        }
        assert!(h.fragments.is_empty());
    }

    #[test]
    fn the_message_cap_is_the_32_mib_its_doc_names() {
        assert_eq!(MAX_DVC_MESSAGE_LEN, 33_554_432);
    }

    #[test]
    fn a_data_first_of_its_header_alone_opens_the_reassembly() {
        // A DATA_FIRST may carry no data yet: its Length opens the
        // reassembly the DATA PDUs fill (cargo-mutants, 2026-10-30: `<`
        // read as `<=` lived, which ignored exactly this PDU).
        let mut h = with_audio(0, 3);
        assert!(empty(&h.process(&data_first(0, 1, 3, 8, &[])).unwrap()));
        assert_eq!(h.fragments[&3].expected, 8);
        assert!(h.fragments[&3].buf.is_empty());
        assert!(empty(&h.process(&data(0, 3, &TRAINING[..5])).unwrap()));
        let out = h.process(&data(0, 3, &TRAINING[5..])).unwrap();
        assert_eq!(out.outgoing, vec![data(0, 3, &TRAINING)]);
        assert!(h.fragments.is_empty());
    }

    #[test]
    fn a_loss_in_the_static_channel_makes_audio_forget_the_wave_it_awaited() {
        // `static_message_lost` reaches every dynamic channel; without its
        // audio arm (a mutant of 2026-10-30) the next Wave2's body would be
        // taken for the one the lost message carried.
        let mut formats = vec![0x07, 0x00, 38, 0];
        formats.extend_from_slice(&[0u8; 14]);
        formats.extend_from_slice(&[1, 0, 0, 6, 0, 0]);
        formats.extend_from_slice(&[
            1, 0, 1, 0, 0x40, 0x1f, 0, 0, 0x40, 0x1f, 0, 0, 1, 0, 8, 0, 0, 0,
        ]);
        let wave_info = [
            0x02, 0, 12, 0, 0x0B, 0x0A, 0, 0, 5, 0, 0, 0, 0xEE, 0xEE, 0xEE, 0xEE,
        ];
        let mut wave2 = vec![0x0D, 0x00, 15, 0, 1, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0];
        wave2.extend_from_slice(&[7, 8, 9]);
        let mut h = with_audio(0, 3);
        h.process(&data(0, 3, &formats)).unwrap();
        assert!(empty(&h.process(&data(0, 3, &wave_info)).unwrap()));
        h.static_message_lost().unwrap();
        let out = h.process(&data(0, 3, &wave2)).unwrap();
        assert_eq!(
            out.outgoing,
            vec![data(0, 3, &[0x05, 0, 4, 0, 1, 0, 3, 0])],
            "the Wave2's confirm alone"
        );
        assert_eq!(out.audio.len(), 1);
        assert_eq!(out.audio[0].data, vec![7, 8, 9], "the Wave2's own samples");
    }

    /// A DATA PDU of its header alone still reaches its channel, as an empty
    /// message (cargo-mutants, 2026-10-30: `<` read as `<=` lived, which
    /// dropped it): for audio awaiting a Wave PDU it is the wave's body,
    /// with no samples past the four the WaveInfo carried.
    #[test]
    fn a_data_pdu_of_its_header_alone_is_an_empty_message_to_its_channel() {
        let mut formats = vec![0x07, 0x00, 38, 0];
        formats.extend_from_slice(&[0u8; 14]);
        formats.extend_from_slice(&[1, 0, 0, 6, 0, 0]);
        formats.extend_from_slice(&[
            1, 0, 1, 0, 0x40, 0x1f, 0, 0, 0x40, 0x1f, 0, 0, 1, 0, 8, 0, 0, 0,
        ]);
        let wave_info = [
            0x02, 0, 12, 0, 0x0B, 0x0A, 0, 0, 5, 0, 0, 0, 0xEE, 0xEE, 0xEE, 0xEE,
        ];
        let mut h = with_audio(0, 3);
        h.process(&data(0, 3, &formats)).unwrap();
        assert!(empty(&h.process(&data(0, 3, &wave_info)).unwrap()));
        let out = h.process(&data(0, 3, &[])).unwrap();
        assert_eq!(
            out.outgoing,
            vec![data(0, 3, &[0x05, 0, 4, 0, 0x0B, 0x0A, 5, 0])],
            "the wave's confirm"
        );
        assert_eq!(out.audio.len(), 1);
        assert_eq!(
            out.audio[0].data,
            vec![0xEE; 4],
            "the WaveInfo's four bytes alone"
        );
    }

    #[test]
    fn fragments_are_reassembled_until_the_announced_length_is_reached() {
        let mut h = with_audio(0, 3);
        let (a, b, c) = (&TRAINING[..3], &TRAINING[3..5], &TRAINING[5..]);
        assert!(empty(&h.process(&data_first(0, 1, 3, 8, a)).unwrap()));
        assert_eq!(h.fragments[&3].expected, 8);
        assert!(empty(&h.process(&data(0, 3, b)).unwrap()));
        assert_eq!(h.fragments[&3].buf, &TRAINING[..5]);
        let out = h.process(&data(0, 3, c)).unwrap();
        assert_eq!(out.outgoing, vec![data(0, 3, &TRAINING)]);
        assert!(h.fragments.is_empty());
    }

    /// A message lost in the reassembly of an audio channel is the Wave
    /// PDU its rdpsnd handler awaited, if it awaited one, so the next
    /// message is read as a PDU of its own rather than as that wave's body
    /// (audit 2026-10-22, BUG-023). Each way this reassembly loses a
    /// message is tried, the stale fragment a whole DATA_FIRST ends
    /// included.
    #[test]
    fn a_wave_body_lost_in_reassembly_is_not_taken_from_the_next_message() {
        // Server Audio Formats with one 8-bit mono PCM entry, a WaveInfo
        // (MS-RDPEA 2.2.3.3) for it, and a Wave2 (2.2.3.10).
        let mut formats = vec![0x07, 0x00, 38, 0];
        formats.extend_from_slice(&[0u8; 14]);
        formats.extend_from_slice(&[1, 0, 0, 6, 0, 0]);
        formats.extend_from_slice(&[
            1, 0, 1, 0, 0x40, 0x1f, 0, 0, 0x40, 0x1f, 0, 0, 1, 0, 8, 0, 0, 0,
        ]);
        let wave_info = [
            0x02, 0, 12, 0, 0x0B, 0x0A, 0, 0, 5, 0, 0, 0, 0xEE, 0xEE, 0xEE, 0xEE,
        ];
        let mut wave2 = vec![0x0D, 0x00, 15, 0, 1, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0];
        wave2.extend_from_slice(&[7, 8, 9]);
        let total = wave2.len() as u32;

        let lost = [
            (
                "a DATA_FIRST longer than its Length",
                vec![data_first(0, 0, 3, 2, &[0; 10])],
                vec![data(0, 3, &wave2)],
            ),
            (
                "a DATA past its Length",
                vec![data_first(0, 0, 3, 12, &[0; 10]), data(0, 3, &[0; 10])],
                vec![data(0, 3, &wave2)],
            ),
            (
                "a stale fragment a whole DATA_FIRST ends",
                vec![data_first(0, 0, 3, 100, &[0; 10])],
                vec![data_first(0, 0, 3, total, &wave2)],
            ),
            (
                "a fragment a new DATA_FIRST replaces",
                vec![data_first(0, 0, 3, 100, &[0; 10])],
                vec![
                    data_first(0, 0, 3, total, &wave2[..5]),
                    data(0, 3, &wave2[5..]),
                ],
            ),
        ];
        for (how, losing, next) in lost {
            let mut h = with_audio(0, 3);
            h.process(&data(0, 3, &formats)).unwrap();
            assert!(empty(&h.process(&data(0, 3, &wave_info)).unwrap()), "{how}");
            for pdu in losing {
                assert!(
                    empty(&h.process(&pdu).unwrap()),
                    "{how}: nothing from the loss"
                );
            }
            let mut outgoing = vec![];
            let mut audio = vec![];
            for pdu in next {
                let out = h.process(&pdu).unwrap();
                outgoing.extend(out.outgoing);
                audio.extend(out.audio);
            }
            assert_eq!(
                outgoing,
                vec![data(0, 3, &[0x05, 0, 4, 0, 1, 0, 3, 0])],
                "{how}: the Wave2's confirm alone"
            );
            assert_eq!(audio.len(), 1, "{how}");
            assert_eq!(
                audio[0].data,
                vec![7, 8, 9],
                "{how}: the Wave2's own samples"
            );
        }
    }

    /// MS-RDPEDYC 4.3.1 and 4.3.2's annotated dumps: a 3,195-byte message
    /// on channel 3 goes as a DYNVC_DATA_FIRST (0x24: Len 1, a 16-bit
    /// Length of 0x0c7b) with 1,600 - 4 bytes, then DYNVC_DATA PDUs of
    /// 1,600 - 2 bytes and the one byte left. The dump's DATA header is
    /// 0x34, its unused Sp 1; ours is 0x30, as 2.2.3.2 says Sp SHOULD be 0
    /// (audit 2026-10-22, BUG-022).
    #[test]
    fn a_message_past_1590_bytes_goes_out_as_the_spec_fragments_it() {
        let message = vec![0x71u8; 3195];
        let pdus = wrap_data_pdus(3, 0, &message);
        assert_eq!(pdus.len(), 3);
        assert_eq!(pdus[0][..4], [0x24, 0x03, 0x7b, 0x0c]);
        assert_eq!(pdus[0].len(), 1600);
        assert_eq!(pdus[1][..2], [0x30, 0x03]);
        assert_eq!(pdus[1].len(), 1600);
        assert_eq!(pdus[2], [0x30, 0x03, 0x71]);
        // 2.2.3.2: a single DYNVC_DATA up to 1,590 bytes of message.
        assert_eq!(wrap_data_pdus(3, 0, &[0; 1590]), [data(0, 3, &[0; 1590])]);
        assert_eq!(wrap_data_pdus(3, 0, &[0; 1591])[0][0] >> 4, CMD_DATA_FIRST);
    }

    /// The audio channel's Client Formats echo each accepted format with
    /// the extra data the server gave it, so a server can make the reply
    /// longer than one DVC PDU: it goes fragmented, every PDU within 1,600
    /// bytes, and joins back into the reply.
    #[test]
    fn a_long_audio_reply_is_fragmented() {
        let mut formats = vec![0x07, 0x00, 0, 0];
        formats.extend_from_slice(&[0u8; 14]);
        formats.extend_from_slice(&[1, 0, 0, 6, 0, 0]);
        let extra = 2000u16;
        formats.extend_from_slice(&[1, 0, 1, 0, 0x40, 0x1f, 0, 0, 0x40, 0x1f, 0, 0, 1, 0, 8, 0]);
        formats.extend_from_slice(&extra.to_le_bytes());
        formats.extend_from_slice(&vec![0x5A; usize::from(extra)]);
        let body = u16::try_from(formats.len() - 4).unwrap();
        formats[2..4].copy_from_slice(&body.to_le_bytes());

        let mut h = with_audio(0, 3);
        let mut wire = Vec::new();
        for chunk in formats.chunks(1500) {
            wire.push(chunk.to_vec());
        }
        let out = h
            .process(&data_first(0, 1, 3, formats.len() as u32, &wire[0]))
            .unwrap();
        assert!(out.outgoing.is_empty());
        let out = h.process(&data(0, 3, &wire[1])).unwrap();
        assert!(
            out.outgoing.len() > 1,
            "fragmented: {} PDU",
            out.outgoing.len()
        );
        assert!(out.outgoing.iter().all(|pdu| pdu.len() <= 1600));
        assert_eq!(out.outgoing[0][0] >> 4, CMD_DATA_FIRST);
        let joined: Vec<u8> = out
            .outgoing
            .iter()
            .enumerate()
            .flat_map(|(i, pdu)| pdu[if i == 0 { 4 } else { 2 }..].to_vec())
            .collect();
        assert_eq!(joined[0], 0x07, "SNDC_FORMATS");
        assert!(
            joined.windows(2000).any(|w| w.iter().all(|&b| b == 0x5A)),
            "the format's extra data echoed whole"
        );
    }

    #[test]
    fn a_fragment_that_overshoots_is_dropped() {
        // CH-20: Length is the message's total size (MS-RDPEDYC 2.2.3.1); a
        // DATA that runs past it once dispatched every byte. This test
        // pinned the overshoot and now asserts the drop.
        let mut h = with_audio(0, 3);
        h.process(&data_first(0, 0, 3, 6, &TRAINING[..4])).unwrap();
        assert!(empty(&h.process(&data(0, 3, &TRAINING[4..])).unwrap()));
        assert!(h.fragments.is_empty());
        // The channel stays open for the next message.
        let out = h.process(&data(0, 3, &TRAINING)).unwrap();
        assert_eq!(out.outgoing, vec![data(0, 3, &TRAINING)]);
    }

    #[test]
    fn data_first_with_a_smaller_length_than_its_payload_is_dropped() {
        // CH-20: it once opened a fragment the next message was glued onto.
        let mut h = with_audio(0, 3);
        assert!(empty(
            &h.process(&data_first(0, 0, 3, 2, &TRAINING)).unwrap()
        ));
        assert!(h.fragments.is_empty());
        let out = h.process(&data(0, 3, &TRAINING)).unwrap();
        assert_eq!(
            out.outgoing,
            vec![data(0, 3, &TRAINING)],
            "the next DATA is a message of its own"
        );
    }

    /// A DATA_FIRST starts a message (MS-RDPEDYC 2.2.3.1), so one whole in
    /// its first chunk ends any reassembly its channel had, as a CREATE_REQ
    /// re-opening the channel does; a stale fragment would otherwise take
    /// the channel's next whole DATA messages as its own chunks and hand
    /// nothing on until its announced length filled up.
    #[test]
    fn a_whole_data_first_or_a_new_create_drops_a_stale_fragment() {
        let mut h = with_audio(0, 3);
        h.process(&data_first(0, 0, 3, 100, &[1])).unwrap();
        assert!(h.fragments.contains_key(&3));
        let out = h.process(&data_first(0, 0, 3, 8, &TRAINING)).unwrap();
        assert_eq!(out.outgoing, vec![data(0, 3, &TRAINING)]);
        assert!(
            h.fragments.is_empty(),
            "the whole message ended the reassembly"
        );
        let out = h.process(&data(0, 3, &TRAINING)).unwrap();
        assert_eq!(
            out.outgoing,
            vec![data(0, 3, &TRAINING)],
            "read as its own message"
        );

        h.process(&data_first(0, 0, 3, 100, &[1])).unwrap();
        assert!(h.fragments.contains_key(&3));
        let out = h
            .process(&create_req(0, 3, AUDIO_DVC_CHANNEL_NAME))
            .unwrap();
        assert_eq!(out.outgoing, vec![create_rsp(0, 3, 0)]);
        assert!(h.fragments.is_empty(), "the re-opened channel starts clean");
        let out = h.process(&data(0, 3, &TRAINING)).unwrap();
        assert_eq!(out.outgoing, vec![data(0, 3, &TRAINING)]);
    }

    #[test]
    fn data_for_a_channel_never_created_holds_no_reassembly() {
        // CH-19: DATA_FIRSTs on unknown ids filled the reassembly slots,
        // and the graphics channel's next fragmented message closed it.
        let mut h = with_gfx(0, 1);
        for id in 100..100 + MAX_DVC_REASSEMBLIES as u32 {
            assert!(empty(
                &h.process(&data_first(0, 0, id, 50, &[1, 2, 3])).unwrap()
            ));
        }
        assert!(h.fragments.is_empty());
        let out = h.process(&data_first(0, 0, 1, 50, &[1, 2, 3])).unwrap();
        assert!(out.outgoing.is_empty(), "graphics not closed");
        assert!(h.channels.contains_key(&1));
        assert!(h.fragments.contains_key(&1));
    }

    #[test]
    fn a_new_data_first_replaces_a_pending_fragment() {
        let mut h = with_audio(0, 3);
        h.process(&data_first(0, 0, 3, 100, &[1, 2, 3])).unwrap();
        h.process(&data_first(0, 0, 3, 8, &TRAINING[..2])).unwrap();
        assert_eq!(h.fragments[&3].expected, 8);
        let out = h.process(&data(0, 3, &TRAINING[2..])).unwrap();
        assert_eq!(out.outgoing, vec![data(0, 3, &TRAINING)]);
    }

    /// A close of an active channel is answered with a DYNVC_CLOSE naming
    /// it (MS-RDPEDYC 3.2.5.2, a MAY the server's 3.3.5.2 counts on), and
    /// the channel and its fragment are forgotten.
    #[test]
    fn close_forgets_the_channel_and_its_fragment() {
        let mut h = with_audio(0, 3);
        h.process(&data_first(0, 0, 3, 100, &[1])).unwrap();
        let out = h.process(&close(0, 3)).unwrap();
        assert_eq!(out.outgoing, vec![close(0, 3)]);
        assert!(h.channels.is_empty());
        assert!(h.fragments.is_empty());
        assert!(empty(&h.process(&data(0, 3, &TRAINING)).unwrap()));
    }

    #[test]
    fn close_without_a_channel_id_or_of_an_unknown_channel_is_harmless() {
        let mut h = with_audio(0, 0);
        assert!(empty(&h.process(&close(0, 9)).unwrap()));
        // CH-21: a missing id once read as channel 0 and closed it.
        assert!(empty(&h.process(&[header(CMD_CLOSE, 0, 2), 1, 2]).unwrap()));
        assert!(empty(&h.process(&[header(CMD_CLOSE, 0, 0)]).unwrap()));
        assert!(h.channels.contains_key(&0));
        // The close of the active channel 0 is the one answered (3.2.5.2:
        // one of a channel not active MUST be ignored, SHOULD NOT be answered).
        assert_eq!(h.process(&close(0, 0)).unwrap().outgoing, vec![close(0, 0)]);
        assert!(h.channels.is_empty());
        assert!(empty(&h.process(&close(0, 0)).unwrap()));
    }

    #[test]
    fn soft_sync_request_gets_the_fixed_response() {
        let mut h = DrdynvcHandler::new();
        let out = h.process(&soft_sync_req()).unwrap();
        // 2.2.5.2: header, Pad, NumberOfTunnels (4 bytes) of 0, no tunnels.
        assert_eq!(
            out.outgoing,
            vec![vec![header(CMD_SOFT_SYNC_RESPONSE, 0, 0), 0, 0, 0, 0, 0]]
        );
        let header_only = h.process(&[header(CMD_SOFT_SYNC_REQUEST, 0, 0)]).unwrap();
        assert_eq!(header_only.outgoing, out.outgoing, "the body is never read");
    }

    #[test]
    fn unknown_commands_produce_nothing() {
        let mut h = with_audio(0, 3);
        for cmd in [0x00u8, 0x06, 0x07, 0x09, 0x0a, 0x0f] {
            let mut p = vec![header(cmd, 0, 0), 3];
            p.extend_from_slice(&TRAINING);
            assert!(empty(&h.process(&p).unwrap()), "cmd {cmd}");
        }
    }

    #[test]
    fn compressed_data_is_dropped_with_one_warning() {
        // CH-9: never negotiated, but a server sending it loses graphics or
        // audio, which is worth one line rather than `debug`.
        crate::test_log::install();
        let mut h = with_audio(0, 3);
        for cmd in [0x06u8, 0x07, 0x06] {
            assert!(empty(&h.process(&[header(cmd, 0, 0), 3, 1, 2]).unwrap()));
        }
        let warnings = crate::test_log::records()
            .into_iter()
            .filter(|(l, m)| *l == Level::Warn && m.contains("compressed"))
            .count();
        assert_eq!(warnings, 1);
    }

    #[test]
    fn gfx_data_is_zgfx_decoded_and_frame_acks_are_wrapped() {
        let mut h = with_gfx(0, 1);
        let out = h
            .process(&data(0, 1, &zgfx_raw(&end_frame(0x11223344))))
            .unwrap();
        assert_eq!(out.outgoing.len(), 1);
        let reply = &out.outgoing[0];
        assert_eq!(&reply[..2], &[header(CMD_DATA, 0, 0), 1]);
        let ack = &reply[2..];
        assert_eq!(&ack[0..2], &0x000Du16.to_le_bytes(), "FRAME_ACKNOWLEDGE");
        assert_eq!(&ack[12..16], &0x11223344u32.to_le_bytes());
        assert_eq!(&ack[16..20], &1u32.to_le_bytes(), "totalFramesDecoded");
        assert_eq!(out.reset, None);
    }

    /// A frame's bitmaps, and its count as one picture, come with the
    /// message that ends it (`RdpEvent::Painted`; MS-RDPEGFX 3.3.5.12, SC-25).
    #[test]
    fn a_graphics_frames_count_comes_with_the_message_that_ends_it() {
        let mut h = with_gfx(0, 1);
        let mut frame = create_surface(1, 8, 8);
        frame.extend(map_surface(1, 0, 0));
        frame.extend(start_frame(5));
        frame.extend(wts1_uncompressed(1, (0, 0, 2, 2), 0x33));
        let out = h.process(&data(0, 1, &zgfx_raw(&frame))).unwrap();
        assert!(out.bitmaps.is_empty(), "held for the frame's end");
        assert!(out.painted.is_empty(), "the frame is open");
        let out = h.process(&data(0, 1, &zgfx_raw(&end_frame(5)))).unwrap();
        assert_eq!(out.bitmaps.len(), 1);
        assert_eq!(out.painted.pictures, 1);
        assert_eq!(
            out.painted.codecs.names().collect::<Vec<_>>(),
            ["Uncompressed"]
        );
    }

    #[test]
    fn gfx_data_with_an_empty_payload_produces_nothing_and_a_cut_one_is_an_error() {
        let mut h = with_gfx(0, 1);
        assert!(empty(&h.process(&data(0, 1, &[])).unwrap()));
        // A descriptor with no segment: the ZGFX stream is lost, and with it
        // every payload after (DEC-REQ-004).
        for payload in [&[0xE0][..], &zgfx_raw(&end_frame(1))[..]] {
            let Err(RdpError::Protocol(text)) = h.process(&data(0, 1, payload)) else {
                panic!("a graphics payload after a lost one was taken");
            };
            assert!(
                text.starts_with(crate::protocol::zgfx::STREAM_LOST),
                "{text}"
            );
        }
    }

    /// A graphics message the decoder cannot read is refused when its last
    /// chunk completes it, as a whole one is, and the stream stays lost.
    #[test]
    fn an_undecodable_graphics_message_rebuilt_from_its_chunks_is_an_error() {
        let mut h = with_gfx(0, 1);
        let bad = [0xE2u8, 1, 2, 3]; // a descriptor ZGFX does not know
        assert!(empty(
            &h.process(&data_first(0, 0, 1, bad.len() as u32, &bad[..2]))
                .unwrap()
        ));
        let Err(RdpError::Protocol(text)) = h.process(&data(0, 1, &bad[2..])) else {
            panic!("an undecodable reassembled graphics message was taken");
        };
        assert!(
            text.starts_with(crate::protocol::zgfx::STREAM_LOST),
            "{text}"
        );
        assert!(h.process(&data(0, 1, &zgfx_raw(&end_frame(1)))).is_err());
    }

    /// Both caps close a channel whose message they will not hold. A
    /// graphics channel's message is lost to ZGFX's history all the same, so
    /// its stream is lost and the session with it, rather than the picture
    /// freezing behind a closed channel (DEC-REQ-004).
    #[test]
    fn a_graphics_message_over_a_reassembly_cap_is_an_error() {
        let mut h = with_gfx(0, 1);
        let Err(RdpError::Protocol(text)) =
            h.process(&data_first(0, 2, 1, MAX_DVC_MESSAGE_LEN as u32 + 1, &[1]))
        else {
            panic!("a graphics message over the length cap was dropped quietly");
        };
        assert!(
            text.starts_with(crate::protocol::zgfx::STREAM_LOST),
            "{text}"
        );

        let mut h = DrdynvcHandler::new();
        let cap = MAX_DVC_REASSEMBLIES as u32;
        for ch_id in 0..cap {
            h.process(&create_req(1, ch_id, AUDIO_DVC_CHANNEL_NAME))
                .unwrap();
            h.process(&data_first(1, 0, ch_id, 8, &TRAINING[..5]))
                .unwrap();
        }
        h.process(&create_req(1, cap, GFX_CHANNEL_NAME)).unwrap();
        let Err(RdpError::Protocol(text)) = h.process(&data_first(1, 0, cap, 50, &[0xE0])) else {
            panic!("a graphics message past the reassembly cap was dropped quietly");
        };
        assert!(
            text.starts_with(crate::protocol::zgfx::STREAM_LOST),
            "{text}"
        );
    }

    /// A message of the static `drdynvc` channel lost below this layer
    /// carried data for a dynamic channel nobody can name, so an open
    /// graphics channel's stream is lost (DEC-REQ-004) and rdpsnd forgets a
    /// Wave it awaited, as for a DVC message it lost (BUG-023).
    #[test]
    fn a_static_message_lost_loses_an_open_graphics_stream() {
        let mut h = with_audio(0, 3);
        h.static_message_lost().unwrap();
        h.process(&create_req(0, 1, GFX_CHANNEL_NAME)).unwrap();
        let Err(RdpError::Protocol(text)) = h.static_message_lost() else {
            panic!("an open graphics channel kept its stream");
        };
        assert!(
            text.starts_with(crate::protocol::zgfx::STREAM_LOST),
            "{text}"
        );
        assert!(h.process(&data(0, 1, &zgfx_raw(&end_frame(1)))).is_err());
    }

    #[test]
    fn a_graphics_message_lost_in_its_reassembly_is_an_error() {
        // A DATA_FIRST that cuts a reassembly short: the server's history
        // holds the cut message and ours never will (DEC-REQ-004).
        let mut h = with_gfx(0, 1);
        let whole = zgfx_raw(&end_frame(7));
        h.process(&data_first(0, 0, 1, whole.len() as u32 + 4, &whole))
            .unwrap();
        let Err(RdpError::Protocol(text)) =
            h.process(&data_first(0, 0, 1, whole.len() as u32, &whole))
        else {
            panic!("a lost graphics message was taken");
        };
        assert!(text.contains("a graphics message was lost"), "{text}");
        // And one cut by a DATA_FIRST that is itself a fragment.
        let mut h = with_gfx(0, 1);
        h.process(&data_first(0, 0, 1, whole.len() as u32 + 4, &whole[..1]))
            .unwrap();
        let Err(RdpError::Protocol(text)) =
            h.process(&data_first(0, 0, 1, whole.len() as u32, &whole[..1]))
        else {
            panic!("a graphics message cut by a fragmented DATA_FIRST was taken");
        };
        assert!(
            text.starts_with(crate::protocol::zgfx::STREAM_LOST),
            "{text}"
        );
        // And one that runs past its Length.
        let mut h = with_gfx(0, 1);
        h.process(&data_first(0, 0, 1, 2, &whole[..1])).unwrap();
        assert!(h.process(&data(0, 1, &whole[1..])).is_err());
        // An audio message lost so is the audio handler's, as before.
        let mut h = with_both();
        assert!(h.process(&data_first(0, 0, 3, 10, &[0; 4])).is_ok());
        assert!(h.process(&data_first(0, 0, 3, 4, &[0; 4])).is_ok());
    }

    #[test]
    fn gfx_fragments_are_reassembled_before_zgfx_decoding() {
        let mut h = with_gfx(1, 0x200);
        let whole = zgfx_raw(&end_frame(7));
        h.process(&data_first(1, 0, 0x200, whole.len() as u32, &whole[..5]))
            .unwrap();
        let out = h.process(&data(1, 0x200, &whole[5..])).unwrap();
        assert_eq!(out.outgoing.len(), 1);
        assert_eq!(&out.outgoing[0][..3], &[header(CMD_DATA, 0, 1), 0x00, 0x02]);
    }

    /// CP-06: one DATA_FIRST with Length = 0xFFFFFFFF reserves 4 GB up front.
    #[test]
    fn drdynvc_data_first_capacity_is_bounded() {
        let mut h = with_audio(0, 7);
        h.process(&data_first(0, 2, 7, 0xFFFF_FFFF, &[1])).unwrap();
        let reserved = h.fragments.get(&7).map_or(0, |f| f.buf.capacity());
        assert!(
            reserved < 1 << 30,
            "reserved {reserved} bytes from the wire Length"
        );
    }

    /// CP-06: a Length at the cap is accepted, but the buffer is sized by
    /// what arrived, not by what was announced.
    #[test]
    fn drdynvc_data_first_reserves_only_the_received_bytes() {
        let mut h = with_audio(0, 7);
        let out = h
            .process(&data_first(0, 2, 7, MAX_DVC_MESSAGE_LEN as u32, &[1]))
            .unwrap();
        assert!(empty(&out));
        let frag = h.fragments.get(&7).expect("fragment opened");
        assert_eq!(frag.expected, MAX_DVC_MESSAGE_LEN);
        assert_eq!(frag.buf, vec![1]);
        assert!(
            frag.buf.capacity() < 4096,
            "reserved {}",
            frag.buf.capacity()
        );
    }

    /// CP-06: a Length above the cap closes the channel, so the chunks that
    /// follow are dropped instead of being read as single-shot messages.
    #[test]
    fn drdynvc_data_first_above_the_message_cap_closes_the_channel() {
        let mut h = with_audio(0, 7);
        let out = h
            .process(&data_first(0, 2, 7, MAX_DVC_MESSAGE_LEN as u32 + 1, &[1]))
            .unwrap();
        assert_eq!(out.outgoing, vec![close(0, 7)]);
        assert!(h.fragments.is_empty());
        assert!(h.channels.is_empty());
        assert!(empty(&h.process(&data(0, 7, &TRAINING)).unwrap()));
    }

    /// CP-06: an oversized DATA_FIRST for a channel that was never created
    /// is dropped without answering; there is nothing to close.
    #[test]
    fn drdynvc_oversized_data_first_on_an_unknown_channel_is_ignored() {
        let mut h = DrdynvcHandler::new();
        let out = h
            .process(&data_first(1, 2, 0x1234, 0xFFFF_FFFF, &[1]))
            .unwrap();
        assert!(empty(&out));
        assert!(h.fragments.is_empty());
    }

    /// CP-09: never-completed fragments for distinct channels accumulate.
    #[test]
    fn drdynvc_fragment_map_is_bounded() {
        let mut h = DrdynvcHandler::new();
        let opened = 10_000u32;
        for ch_id in 0..opened {
            h.process(&create_req(1, ch_id, AUDIO_DVC_CHANNEL_NAME))
                .unwrap();
            h.process(&data_first(1, 0, ch_id, 2, &[1])).unwrap();
        }
        assert!(
            h.fragments.len() <= MAX_DVC_REASSEMBLIES,
            "{} fragments in progress",
            h.fragments.len()
        );
    }

    /// CP-09: the DATA_FIRST that would exceed the reassembly cap closes
    /// its channel, as an oversized one does, so the chunks that follow are
    /// dropped instead of being read as single-shot messages. Channels that
    /// were reassembling already are untouched.
    #[test]
    fn drdynvc_data_first_beyond_the_reassembly_cap_closes_the_channel() {
        let mut h = DrdynvcHandler::new();
        let cap = MAX_DVC_REASSEMBLIES as u32;
        for ch_id in 0..=cap {
            h.process(&create_req(1, ch_id, AUDIO_DVC_CHANNEL_NAME))
                .unwrap();
        }
        for ch_id in 0..cap {
            assert!(empty(
                &h.process(&data_first(1, 0, ch_id, 8, &TRAINING[..5]))
                    .unwrap()
            ));
        }
        let out = h
            .process(&data_first(1, 0, cap, 8, &TRAINING[..5]))
            .unwrap();
        assert_eq!(out.outgoing, vec![close(ch_id_size(cap), cap)]);
        assert_eq!(h.fragments.len(), MAX_DVC_REASSEMBLIES);
        assert!(!h.channels.contains_key(&cap));
        assert!(empty(&h.process(&data(1, cap, &TRAINING[5..])).unwrap()));
        // The channels that were in progress still complete normally.
        let out = h.process(&data(1, 0, &TRAINING[5..])).unwrap();
        assert_eq!(out.outgoing, vec![data(ch_id_size(0), 0, &TRAINING)]);
        assert_eq!(h.fragments.len(), MAX_DVC_REASSEMBLIES - 1);
    }

    /// CP-09: a repeated DATA_FIRST on a channel already reassembling
    /// restarts that reassembly; it is not a new entry and never trips the cap.
    #[test]
    fn drdynvc_data_first_restart_at_the_cap_is_not_a_new_entry() {
        let mut h = DrdynvcHandler::new();
        let cap = MAX_DVC_REASSEMBLIES as u32;
        for ch_id in 0..cap {
            h.process(&create_req(1, ch_id, AUDIO_DVC_CHANNEL_NAME))
                .unwrap();
            assert!(empty(
                &h.process(&data_first(1, 0, ch_id, 8, &TRAINING[..5]))
                    .unwrap()
            ));
        }
        assert!(empty(
            &h.process(&data_first(1, 0, 0, 8, &TRAINING[..3])).unwrap()
        ));
        assert_eq!(h.fragments.len(), MAX_DVC_REASSEMBLIES);
        assert_eq!(h.fragments[&0].buf, &TRAINING[..3]);
        assert_eq!(h.channels.len(), MAX_DVC_REASSEMBLIES);
    }

    /// CP-09 adjacent: a DYNVC_CREATE_REQ (MS-RDPEDYC 2.2.2.1) opens one
    /// channel entry per ChannelId and only DYNVC_CLOSE frees it, so the
    /// channels a server asks for must not accumulate without bound.
    #[test]
    fn drdynvc_channel_map_is_bounded() {
        let mut h = DrdynvcHandler::new();
        let opened = 10_000u32;
        for ch_id in 0..opened {
            h.process(&create_req(1, ch_id, AUDIO_DVC_CHANNEL_NAME))
                .unwrap();
        }
        assert!(
            h.channels.len() <= MAX_DVC_CHANNELS,
            "{} channels open",
            h.channels.len()
        );
    }

    /// CP-09 adjacent: the CREATE_REQ past the channel cap is answered with
    /// a failing CreationStatus (MS-RDPEDYC 2.2.2.2) and no channel state,
    /// so the data that may follow on it is dropped. The channels already
    /// open are untouched and still answer.
    #[test]
    fn drdynvc_create_req_beyond_the_channel_cap_is_refused() {
        let mut h = DrdynvcHandler::new();
        let cap = MAX_DVC_CHANNELS as u32;
        for ch_id in 0..cap {
            let out = h
                .process(&create_req(1, ch_id, AUDIO_DVC_CHANNEL_NAME))
                .unwrap();
            assert_eq!(out.outgoing, vec![create_rsp(1, ch_id, 0)]);
        }
        let out = h
            .process(&create_req(1, cap, AUDIO_DVC_CHANNEL_NAME))
            .unwrap();
        assert_eq!(out.outgoing, vec![create_rsp(1, cap, E_FAIL)]);
        assert_eq!(h.channels.len(), MAX_DVC_CHANNELS);
        assert!(!h.channels.contains_key(&cap));
        assert!(empty(&h.process(&data(1, cap, &TRAINING)).unwrap()));
        let out = h.process(&data(1, 0, &TRAINING)).unwrap();
        assert_eq!(out.outgoing, vec![data(ch_id_size(0), 0, &TRAINING)]);
    }

    /// CP-09 adjacent: a CREATE_REQ for a ChannelId that is already open
    /// replaces that channel; it is not a new entry and never trips the cap.
    #[test]
    fn drdynvc_create_req_at_the_cap_for_an_open_channel_is_not_a_new_entry() {
        let mut h = DrdynvcHandler::new();
        let cap = MAX_DVC_CHANNELS as u32;
        for ch_id in 0..cap {
            h.process(&create_req(1, ch_id, AUDIO_DVC_CHANNEL_NAME))
                .unwrap();
        }
        let out = h.process(&create_req(1, 0, GFX_CHANNEL_NAME)).unwrap();
        assert_eq!(out.outgoing[0], create_rsp(1, 0, 0));
        assert!(matches!(h.channels.get(&0), Some(DvcChannel::Gfx(_))));
        assert_eq!(h.channels.len(), MAX_DVC_CHANNELS);
    }

    fn cb_strategy() -> impl Strategy<Value = u8> {
        0u8..=3
    }

    /// Every Sp value: MS-RDPEDYC 2.2.3.1 defines 0..=2 (1, 2 and 4 byte
    /// Length); the reserved 3 is read like 2, as `len_field_len` sizes it.
    fn sp_strategy() -> impl Strategy<Value = u8> {
        0u8..=3
    }

    /// Every valid PDU shape, against a handler with an audio and a GFX channel.
    fn valid_pdus() -> Vec<Vec<u8>> {
        vec![
            caps_req(3),
            create_req(0, 3, AUDIO_DVC_CHANNEL_NAME),
            create_req(1, 0x100, GFX_CHANNEL_NAME),
            create_req(2, 0x1_0000, VOR_CHANNELS[0]),
            data_first(0, 1, 3, 8, &TRAINING[..3]),
            data(0, 3, &TRAINING[3..]),
            data(1, 0x100, &zgfx_raw(&end_frame(1))),
            data(1, 0x100, &zgfx_raw(&reset_graphics(800, 600))),
            close(0, 3),
            soft_sync_req(),
        ]
    }

    fn with_both() -> DrdynvcHandler {
        let mut h = with_gfx(1, 0x100);
        h.process(&create_req(0, 3, AUDIO_DVC_CHANNEL_NAME))
            .unwrap();
        h
    }

    /// Bound on what one PDU may send back: a CREATE answers with at most
    /// two PDUs; data replies are one per GFX PDU (each at least 8 bytes of
    /// decompressed input) or one per audio PDU. ZGFX can expand its input,
    /// so the GFX bound is on bytes, generous but finite.
    fn assert_bounded(out: &DvcOutput) {
        let bytes: usize = out.outgoing.iter().map(Vec::len).sum();
        assert!(bytes <= 1 << 20, "{} bytes of replies", bytes);
        assert!(out.audio.len() <= 1, "{} audio events", out.audio.len());
    }

    /// Bounded output, or the one error this handler returns: a graphics
    /// channel's lost ZGFX stream (DEC-REQ-004), which malformed graphics
    /// data may well be.
    #[track_caller]
    fn assert_bounded_or_lost(got: Result<DvcOutput, RdpError>) {
        match got {
            Ok(out) => assert_bounded(&out),
            Err(RdpError::Protocol(text)) => {
                assert!(
                    text.starts_with(crate::protocol::zgfx::STREAM_LOST),
                    "{text}"
                );
            }
            Err(e) => panic!("{e:?}"),
        }
    }

    proptest! {
        #[test]
        fn channel_id_round_trips_at_every_width(cb in cb_strategy(), ch_id in any::<u32>()) {
            let ch_id = match cb {
                0 => ch_id & 0xff,
                1 => ch_id & 0xffff,
                _ => ch_id,
            };
            let mut buf = vec![0xAA];
            write_ch_id(&mut buf, ch_id, cb);
            prop_assert_eq!(buf.len(), 1 + ch_id_len(cb));
            prop_assert_eq!(read_ch_id(&buf, 1, cb), ch_id);
        }

        #[test]
        fn the_smallest_width_is_chosen_and_round_trips(ch_id in any::<u32>()) {
            let cb = ch_id_size(ch_id);
            let expected = match ch_id {
                0..=0xff => 0,
                0x100..=0xffff => 1,
                _ => 2,
            };
            prop_assert_eq!(cb, expected);
            let mut buf = Vec::new();
            write_ch_id(&mut buf, ch_id, cb);
            prop_assert_eq!(read_ch_id(&buf, 0, cb), ch_id);
        }

        #[test]
        fn a_short_channel_id_field_reads_as_zero(
            cb in cb_strategy(),
            bytes in proptest::collection::vec(1u8..=255, 0..4),
        ) {
            if bytes.len() < ch_id_len(cb) {
                prop_assert_eq!(read_ch_id(&bytes, 0, cb), 0);
            }
        }

        #[test]
        fn length_round_trips_at_every_width(sp in sp_strategy(), len in any::<u32>()) {
            let len = match sp {
                0 => len & 0xff,
                1 => len & 0xffff,
                _ => len,
            };
            let mut buf = Vec::new();
            put_len(&mut buf, len, sp);
            prop_assert_eq!(buf.len(), len_field_len(sp));
            prop_assert_eq!(read_len(&buf, sp), len);
            prop_assert_eq!(read_len(&buf[..buf.len() - 1], sp), 0, "short field reads as zero");
        }

        /// Every message goes out in PDUs of at most 1,600 bytes that join
        /// back into it: one DYNVC_DATA up to 1,590 bytes, else a
        /// DYNVC_DATA_FIRST whose Length is the message's, then DYNVC_DATAs.
        #[test]
        fn fragmented_data_joins_back_into_the_message(
            cb in cb_strategy(),
            ch_id in any::<u32>(),
            len in prop_oneof![0usize..1700, 1700usize..70_000],
        ) {
            let ch_id = match cb {
                0 => ch_id & 0xff,
                1 => ch_id & 0xffff,
                _ => ch_id,
            };
            let message: Vec<u8> = (0..len).map(|i| i as u8).collect();
            let pdus = wrap_data_pdus(ch_id, cb, &message);
            prop_assert!(pdus.iter().all(|pdu| pdu.len() <= 1600));
            let id = 1 + ch_id_len(cb);
            let mut joined = Vec::new();
            for (i, pdu) in pdus.iter().enumerate() {
                prop_assert_eq!(read_ch_id(pdu, 1, pdu[0] & 0x03), ch_id);
                if i == 0 && len > 1590 {
                    prop_assert_eq!(pdu[0] >> 4, CMD_DATA_FIRST);
                    let sp = (pdu[0] >> 2) & 0x03;
                    prop_assert_eq!(read_len(&pdu[id..], sp) as usize, len);
                    joined.extend_from_slice(&pdu[id + len_field_len(sp)..]);
                } else {
                    prop_assert_eq!(pdu[0] >> 4, CMD_DATA);
                    joined.extend_from_slice(&pdu[id..]);
                }
            }
            prop_assert_eq!(joined, message);
        }

        #[test]
        fn wrapped_data_and_create_rsp_have_the_wire_layout(
            cb in cb_strategy(),
            ch_id in any::<u32>(),
            status in any::<u32>(),
            payload in proptest::collection::vec(any::<u8>(), 0..32),
        ) {
            let ch_id = match cb {
                0 => ch_id & 0xff,
                1 => ch_id & 0xffff,
                _ => ch_id,
            };
            prop_assert_eq!(wrap_data_pdu(ch_id, cb, &payload), data(cb, ch_id, &payload));
            prop_assert_eq!(build_create_rsp(ch_id, cb, status), create_rsp(cb, ch_id, status));
        }

        #[test]
        fn cstring_stops_at_the_first_nul(
            head in "[^\\x00]{0,20}",
            tail in proptest::collection::vec(any::<u8>(), 0..8),
        ) {
            let mut bytes = head.as_bytes().to_vec();
            bytes.push(0);
            bytes.extend_from_slice(&tail);
            prop_assert_eq!(&read_cstring(&bytes), &head);
            prop_assert_eq!(read_cstring(head.as_bytes()), head);
        }

        #[test]
        fn create_and_data_round_trip_through_the_audio_channel(
            cb in cb_strategy(),
            sp in sp_strategy(),
            ch_id in any::<u32>(),
            split in 0usize..=8,
        ) {
            let ch_id = match cb {
                0 => ch_id & 0xff,
                1 => ch_id & 0xffff,
                _ => ch_id,
            };
            let mut h = with_audio(cb, ch_id);
            let (a, b) = TRAINING.split_at(split);
            let first = h.process(&data_first(cb, sp, ch_id, TRAINING.len() as u32, a)).unwrap();
            let out = if split == TRAINING.len() {
                first
            } else {
                prop_assert!(empty(&first));
                h.process(&data(cb, ch_id, b)).unwrap()
            };
            prop_assert_eq!(out.outgoing, vec![data(ch_id_size(ch_id), ch_id, &TRAINING)]);
            prop_assert!(h.fragments.is_empty());
        }

        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..128)) {
            let mut h = with_both();
            assert_bounded_or_lost(h.process(&bytes));
        }

        #[test]
        fn arbitrary_pdu_sequences_never_panic(
            pdus in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..64), 0..16),
        ) {
            let mut h = with_both();
            for p in &pdus {
                assert_bounded_or_lost(h.process(p));
            }
        }

        #[test]
        fn one_flipped_byte_in_a_valid_pdu_never_panics(
            which in 0usize..10,
            index in 0usize..64,
            value in any::<u8>(),
        ) {
            let mut p = valid_pdus()[which].clone();
            let index = index % p.len();
            p[index] = value;
            let mut h = with_both();
            assert_bounded_or_lost(h.process(&p));
        }

        #[test]
        fn valid_pdus_in_any_order_never_panic(
            order in proptest::collection::vec(0usize..10, 0..24),
        ) {
            let pdus = valid_pdus();
            let mut h = DrdynvcHandler::new();
            for &i in &order {
                assert_bounded_or_lost(h.process(&pdus[i]));
            }
        }

        /// Whatever channels the server opens and closes, on whichever ids,
        /// at most one graphics channel is open, so one handler's surface
        /// and cache bounds are the session's (Q1-03), and no message is
        /// reassembled for a channel that is not open, so no slot is held
        /// by a closed one (T1-01).
        #[test]
        fn at_most_one_graphics_channel_is_ever_open(
            steps in proptest::collection::vec((0u8..5, 0u32..6), 0..32),
        ) {
            let mut h = DrdynvcHandler::new();
            for (what, ch_id) in steps {
                let pdu = match what {
                    0 | 1 => create_req(0, ch_id, GFX_CHANNEL_NAME),
                    2 => create_req(0, ch_id, AUDIO_DVC_CHANNEL_NAME),
                    3 => close(0, ch_id),
                    _ => data_first(0, 1, ch_id, 3000, &[0; 100]),
                };
                let result = h.process(&pdu);
                // A graphics message begun again over one in progress loses
                // the ZGFX stream, which ends the session (DEC-REQ-004).
                if what != 4 {
                    result.unwrap();
                }
                let open = graphics_channels(&h);
                prop_assert!(open.len() <= 1, "graphics channels {:?} open", open);
                for id in h.fragments.keys() {
                    prop_assert!(
                        h.channels.contains_key(id),
                        "ch={} reassembles with no channel open", id
                    );
                }
            }
        }
    }

    #[test]
    fn every_valid_pdu_truncated_at_every_offset_never_panics() {
        for p in valid_pdus() {
            for n in 0..=p.len() {
                let mut h = with_both();
                assert_bounded_or_lost(h.process(&p[..n]));
            }
        }
    }

    #[test]
    fn data_first_lengths_off_by_one_and_at_every_maximum_never_panic() {
        let payload_len = TRAINING.len() as u32;
        for sp in 0..=3u8 {
            let max = match sp {
                0 => 0xff,
                1 => 0xffff,
                _ => 0xffff_ffff,
            };
            for total in [0, 1, payload_len - 1, payload_len, payload_len + 1, max] {
                let mut h = with_both();
                assert_bounded_or_lost(h.process(&data_first(0, sp, 3, total, &TRAINING)));
                assert_bounded_or_lost(h.process(&data(0, 3, &TRAINING)));
            }
        }
    }

    #[test]
    fn gfx_pdu_lengths_off_by_one_and_at_maximum_never_panic() {
        for len in [0u32, 7, 8, 11, 13, 0xffff_ffff] {
            let mut p = end_frame(1);
            p[4..8].copy_from_slice(&len.to_le_bytes());
            let mut h = with_gfx(0, 1);
            assert_bounded_or_lost(h.process(&data(0, 1, &zgfx_raw(&p))));
        }
    }
    // ── Display control (MS-RDPEDISP) ─────────────────────────────────────

    /// DISPLAYCONTROL_CAPS_PDU as the test server sends it: 20 bytes.
    fn disp_caps(max_monitors: u32, a: u32, b: u32) -> Vec<u8> {
        let mut p = 5u32.to_le_bytes().to_vec();
        p.extend_from_slice(&20u32.to_le_bytes());
        p.extend_from_slice(&max_monitors.to_le_bytes());
        p.extend_from_slice(&a.to_le_bytes());
        p.extend_from_slice(&b.to_le_bytes());
        p
    }

    #[test]
    fn the_display_control_channel_gets_a_handler_of_its_own() {
        // It used to be accepted with nothing to read it and its caps
        // dropped on the floor, which is how this client spent a year unable
        // to resize.
        let mut h = DrdynvcHandler::new();
        h.process(&create_req(0, 3, DISPLAY_CHANNEL_NAME)).unwrap();
        assert!(matches!(h.channels.get(&3), Some(DvcChannel::Display(_))));
    }

    #[test]
    fn a_request_needs_the_channel_and_then_the_caps() {
        let mut h = DrdynvcHandler::new();
        // No channel at all: the frontend must hear why, not watch a
        // request vanish into a session that never opened one.
        let no_channel = h.request_desktop_size(1280, 800, None).unwrap_err();
        assert!(
            format!("{no_channel}").contains("no display control channel"),
            "got {no_channel}"
        );

        h.process(&create_req(0, 3, DISPLAY_CHANNEL_NAME)).unwrap();
        let no_caps = h.request_desktop_size(1280, 800, None).unwrap_err();
        assert!(format!("{no_caps}").contains("caps"), "got {no_caps}");

        h.process(&data(0, 3, &disp_caps(16, 8192, 8192))).unwrap();
        assert!(h.request_desktop_size(1280, 800, None).is_ok());
    }

    /// What a frontend needs to decide between waiting and giving up on a
    /// resize: a channel not opened yet and caps not arrived yet can both
    /// still change; the frontend retries while they might.
    #[test]
    fn display_control_follows_the_channel_and_then_its_caps() {
        let mut h = DrdynvcHandler::new();
        assert_eq!(h.display_control(), DisplayControl::NotOpened);
        h.process(&create_req(0, 3, DISPLAY_CHANNEL_NAME)).unwrap();
        assert_eq!(h.display_control(), DisplayControl::CapsPending);
        h.process(&data(0, 3, &disp_caps(16, 8192, 8192))).unwrap();
        let DisplayControl::Ready(caps) = h.display_control() else {
            panic!("{:?}", h.display_control());
        };
        assert_eq!(caps.max_monitors, 16);
    }

    #[test]
    fn a_monitor_layout_goes_out_on_the_display_channel_whole() {
        use crate::protocol::rdpedisp::{build_monitor_layout, Monitor};
        let layout = [
            Monitor::primary(2600, 1600, None),
            Monitor {
                left: 2600,
                top: 0,
                width: 1920,
                height: 1080,
                primary: false,
                scale: None,
            },
        ];
        let mut h = DrdynvcHandler::new();
        assert!(h.request_monitor_layout(&layout).is_err(), "no channel");
        h.process(&create_req(0, 3, DISPLAY_CHANNEL_NAME)).unwrap();
        h.process(&data(0, 3, &disp_caps(16, 8192, 8192))).unwrap();

        let pdu = h.request_monitor_layout(&layout).unwrap();
        assert_eq!(pdu[0] >> 4, CMD_DATA);
        assert_eq!(pdu[1], 3, "the display channel's id");
        let DisplayControl::Ready(caps) = h.display_control() else {
            panic!("{:?}", h.display_control());
        };
        assert_eq!(pdu[2..], build_monitor_layout(&layout, &caps).unwrap());
    }

    #[test]
    fn a_frame_decoded_report_sends_the_graphics_channels_acknowledgement() {
        // docs/design/2026-09-23-frame-acks.md: the browser's session holds a
        // frame of raw H.264 until the page has decoded it.
        let mut h = DrdynvcHandler::new();
        h.set_ack_frames_when_decoded(true);
        h.process(&create_req(0, 1, GFX_CHANNEL_NAME)).unwrap();
        let mut frame = create_surface(0, 16, 16);
        let mut start = 0u32.to_le_bytes().to_vec(); // timestamp
        start.extend_from_slice(&5u32.to_le_bytes()); // frameId
        frame.extend(pdu(0x000B, &start)); // START_FRAME
        frame.extend(avc420_frame(0));
        frame.extend(end_frame(5));
        let out = h.process(&data(0, 1, &zgfx_raw(&frame))).unwrap();
        assert_eq!(out.h264_nals.len(), 1);
        assert!(out.outgoing.is_empty(), "held until decoded");

        let acks = h.frame_decoded(5);
        assert_eq!(acks.len(), 1);
        // DYNVC_DATA on channel 1, carrying RDPGFX_FRAME_ACKNOWLEDGE_PDU
        // (MS-RDPEGFX 2.2.2.13, cmdId 0x000D) for frame 5.
        assert_eq!((acks[0][0] >> 4, acks[0][1]), (CMD_DATA, 1));
        assert_eq!(acks[0][2..4], [0x0D, 0x00]);
        assert_eq!(acks[0][14..18], 5u32.to_le_bytes());
        assert!(h.frame_decoded(5).is_empty(), "sent once");
    }

    #[test]
    fn a_request_goes_out_as_dvc_data_on_the_display_channel() {
        let mut h = DrdynvcHandler::new();
        h.process(&create_req(0, 3, DISPLAY_CHANNEL_NAME)).unwrap();
        h.process(&data(0, 3, &disp_caps(16, 8192, 8192))).unwrap();

        let pdu = h.request_desktop_size(1920, 1080, None).unwrap();
        // DYNVC_DATA (MS-RDPEDYC 2.2.3.2): Cmd=3 in the top nibble, then the
        // channel id, then the payload.
        assert_eq!(pdu[0] >> 4, CMD_DATA);
        assert_eq!(pdu[1], 3, "the display channel's id");
        let payload = &pdu[2..];
        assert_eq!(
            u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]),
            2,
            "DISPLAYCONTROL_PDU_TYPE_MONITOR_LAYOUT"
        );
        assert_eq!(
            payload.len(),
            56,
            "header, two fields and one 40-byte entry"
        );
        assert_eq!(
            u32::from_le_bytes([payload[28], payload[29], payload[30], payload[31]]),
            1920
        );
    }

    #[test]
    fn a_malformed_caps_pdu_does_not_end_the_session() {
        // Untrusted bytes on a server-driven channel: the request that
        // follows is refused for want of caps, not for a poisoned handler.
        let mut h = DrdynvcHandler::new();
        h.process(&create_req(0, 3, DISPLAY_CHANNEL_NAME)).unwrap();
        h.process(&data(0, 3, &[0xff; 3])).unwrap();
        h.process(&data(0, 3, &[])).unwrap();
        assert!(h.request_desktop_size(1280, 800, None).is_err());
        h.process(&data(0, 3, &disp_caps(1, 4096, 4096))).unwrap();
        assert!(h.request_desktop_size(1280, 800, None).is_ok());
    }

    #[test]
    fn a_closed_display_channel_stops_taking_requests() {
        let mut h = DrdynvcHandler::new();
        h.process(&create_req(0, 3, DISPLAY_CHANNEL_NAME)).unwrap();
        h.process(&data(0, 3, &disp_caps(16, 8192, 8192))).unwrap();
        assert!(h.request_desktop_size(1280, 800, None).is_ok());
        h.process(&close(0, 3)).unwrap();
        assert!(h.request_desktop_size(1280, 800, None).is_err());
    }
}
