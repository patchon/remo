//! A camera of this computer's in the session: MS-RDPECAM, the Video Capture
//! Virtual Channel Extension (`docs/design/2026-12-03-camera-microphone-and-usb.md`).
//!
//! The server opens [`ENUMERATOR_CHANNEL`]; the client announces each camera
//! the person shares on it with a channel name of its own, which the server
//! then opens for that camera's requests. [`CameraHub`] is sans-I/O and keyed
//! by the dynamic channel's id: `drdynvc` routes every camera channel's data
//! here and wraps what it answers in DVC PDUs.
//!
//! The exchange, the client's side (MS-RDPECAM 1.3, 3.2):
//!
//! 1. The server opens the enumeration channel and the client sends a Select
//!    Version Request naming version 2, the highest it speaks (2.2.2.1). The
//!    server's Select Version Response (2.2.2.2) names the version every
//!    later message carries, 1 or 2, and [`CameraEvent::Ready`] says a
//!    camera can be added.
//! 2. Each camera the frontend adds is a Device Added Notification (2.2.2.3)
//!    naming its display name and its device channel,
//!    [`device_channel_name`], which the server then opens.
//! 3. On the device channel the server sends requests, and the hub answers
//!    each from what the frontend gave it (3.2.5.5 to 3.2.5.21): Activate
//!    and Deactivate, the stream list (one colour capture stream), its media
//!    types and the current one, and in version 2 the property list, which
//!    is empty. Start Streams, each Sample Request and Stop Streams are the
//!    frontend's to act on ([`CameraEvent::Started`],
//!    [`CameraEvent::SampleWanted`], [`CameraEvent::Stopped`]), and each
//!    sample it encodes is a Sample Response (2.2.3.14).
//! 4. A camera the person stops sharing is a Device Removed Notification
//!    (2.2.2.4).
//!
//! gnome-remote-desktop 51.0, read in its source
//! (`grd-rdp-dvc-camera-device.c`, `grd-rdp-camera-stream.c`), sends
//! Activate, Stream List, a Media Type List for each stream, in version 2
//! the Property List and a Property Value for each property, and then, once
//! an application in the session opens the camera, Start Streams and a
//! Sample Request at each tick of a frame clock at the started frame rate,
//! as many unanswered as its PipeWire stream has buffers free (2 to 8). It
//! sends no Current Media Type Request and never deactivates. It removes the
//! device at any Error Response, at a Success Response it did not ask for,
//! and at a Sample Response or Sample Error Response naming a stream it does
//! not know; a Sample Error Response for a known stream costs one picture.
//! When it stops the streams it first waits up to 2 s (`SAMPLE_TIMEOUT_MS`)
//! for the samples owed, then drops them and sends Stop Streams.
//!
//! A Windows 11 server (build 26300, measured 2026-12-04 with Edge opening
//! the camera) opens the device channel several times over, each a channel
//! of its own by the one name. Two come as the camera is announced and
//! again whenever something looks at it: on one Activate, Stream List,
//! Media Type List and Current Media Type, on the other Activate and
//! Property List, each then deactivated and closed. A third comes when an
//! application opens the camera, on which the same four requests are
//! followed by Start Streams, and a fourth, on which no Activate ever
//! comes, for the Sample Requests. It ends a stream by deactivating the
//! third, with no Stop Streams. So the device's state (3.1.1: Deactivated,
//! Activated, Streaming) is the camera's, whichever of its channels a
//! request comes on, which is how FreeRDP's client keeps it: a channel
//! holds only the activations made on it, which go when it does, and a
//! sample answers its request on the channel that asked. The hub first
//! kept the state a channel, and a Windows session never got a picture:
//! its Sample Requests were a deactivated device's, and it waited five
//! seconds for a first sample and began again.
//!
//! What a camera carries is the person's (CLAUDE.md, Devices from this
//! computer): a sample's bytes are never logged, and [`CameraOutput`]'s
//! `Debug` prints lengths. Nor is a camera's display name logged or kept.

use std::borrow::Cow;

use crate::core::lines::{log_per_message, PerMessage};
use crate::error::RdpError;

mod pdu;

use pdu::{
    message_name, ClientMessage, ErrorCode, RawMediaType, ServerMessage, StartStreamInfo,
    StreamDescription, Unread, CATEGORY_CAPTURE, FRAME_SOURCE_COLOR, HEADER_LEN,
    PROPERTY_SET_CAMERA_CONTROL, PROPERTY_SET_VIDEO_PROC_AMP, SAMPLE_REQUEST,
};

/// The channel the server opens to learn the client's cameras (MS-RDPECAM 2.1).
pub const ENUMERATOR_CHANNEL: &str = "RDCamera_Device_Enumerator";

/// What every camera's device channel is named, its id in decimal after it:
/// `RDCamera_Device_7`. The name is the client's to choose, "a
/// null-terminated ANSI encoded character string containing a maximum of 256
/// characters" (2.1), and this one is the specification's own example's
/// (4.2.1). gnome-remote-desktop refuses a name over 256 characters and the
/// names of the channels other protocols own (`reserved_dvc_names` in
/// `grd-rdp-dvc-camera-enumerator.c`), of which only the enumerator's starts
/// so; these are at most 26 characters and never the enumerator's.
pub const DEVICE_CHANNEL_PREFIX: &str = "RDCamera_Device_";

/// The highest version of the protocol this client speaks, which its Select
/// Version Request names (2.2.2.1, 3.2.5.1). It speaks version 1 too, as a
/// client MUST every version under its highest (1.3.1); version 1 has no
/// property messages (2.2.1).
pub const VERSION: u8 = 2;

/// The most cameras shared at once. The page shares one (the design's
/// section 8); the bound holds the channels a server can have the hub keep
/// to one for the enumerator and one a camera.
pub const MAX_CAMERAS: usize = 8;

/// The most media types a camera offers. The page lists the standard sizes
/// its camera reaches, about a dozen.
pub const MAX_MEDIA_TYPES: usize = 64;

/// The longest display name a camera is announced with, in UTF-16 code
/// units. The specification sets none (2.2.2.3); this is the bound it sets
/// a channel's name (2.1).
pub const MAX_NAME_UNITS: usize = 256;

/// The most Sample Requests a stream holds unanswered; one more is answered
/// at once with a Sample Error Response. gnome-remote-desktop has at most as
/// many outstanding as its PipeWire stream has buffers, 2 to 8
/// (`grd-rdp-camera-stream.c`).
pub const MAX_OWED_SAMPLES: u32 = 16;

/// The largest sample a Sample Response carries; a larger one goes as a
/// Sample Error Response. It bounds what one call puts on the wire: a
/// server's own bound may be lower, and gnome-remote-desktop's is its
/// decoder's buffer, 256 KiB and 400 bytes a macroblock
/// (`grd-decode-session-sw-avc.c`: 3.4 MB at 1920 x 1080), past which it
/// drops the sample as failed.
pub const MAX_SAMPLE_BYTES: usize = 16 * 1024 * 1024;

/// The one stream a camera has: its index in the Stream List Response
/// (2.2.3.6).
const STREAM: u8 = 0;

/// The one stream's description (2.2.3.6.1): colour, capture, selected to
/// produce video, and not shared between applications. The specification's
/// example (4.4.4) has it shareable; FreeRDP 3.34.1's client, which Windows
/// servers run against, says it is not
/// (`channels/rdpecam/client/camera_device_main.c`), and this client says as
/// that one does. gnome-remote-desktop reads the field only into a log line,
/// and a Windows 11 server asked the same of the camera with either value
/// (measured 2026-12-04).
const STREAM_DESCRIPTION: StreamDescription = StreamDescription {
    frame_source_types: FRAME_SOURCE_COLOR,
    category: CATEGORY_CAPTURE,
    selected: 1,
    can_be_shared: 0,
};

/// A camera the frontend shares, by an id the frontend chose.
pub type CameraId = u32;

/// The name of the device channel a camera is announced with (2.1, 2.2.2.3):
/// [`DEVICE_CHANNEL_PREFIX`] and the id in decimal.
pub fn device_channel_name(camera: CameraId) -> String {
    format!("{DEVICE_CHANNEL_PREFIX}{camera}")
}

/// A video format: a MEDIA_TYPE_DESCRIPTION's `Format` (MS-RDPECAM 2.2.3.8.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VideoFormat {
    /// H.264, Annex B (`CAM_MEDIA_FORMAT_H264`).
    H264,
    /// Motion JPEG.
    Mjpg,
    /// YUY2, packed 4:2:2.
    Yuy2,
    /// NV12, 4:2:0 with interleaved chroma.
    Nv12,
    /// I420, planar 4:2:0.
    I420,
    /// 24-bit RGB.
    Rgb24,
    /// 32-bit RGB.
    Rgb32,
}

/// One media type a camera offers (`CAM_MEDIA_TYPE_DESCRIPTION`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaType {
    /// How a sample is encoded.
    pub format: VideoFormat,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Frames a second, as numerator over denominator.
    pub frame_rate_numerator: u32,
    /// See [`frame_rate_numerator`](Self::frame_rate_numerator).
    pub frame_rate_denominator: u32,
    /// A pixel's shape, as numerator over denominator: 1 over 1 is square.
    pub pixel_aspect_ratio_numerator: u32,
    /// See [`pixel_aspect_ratio_numerator`](Self::pixel_aspect_ratio_numerator).
    pub pixel_aspect_ratio_denominator: u32,
    /// `CAM_MEDIA_TYPE_DESCRIPTION_FLAGS`: [`DECODING_REQUIRED`](Self::DECODING_REQUIRED)
    /// for a compressed format the server decodes,
    /// [`BOTTOM_UP_IMAGE`](Self::BOTTOM_UP_IMAGE).
    pub flags: u8,
}

impl MediaType {
    /// `DecodingRequired` (2.2.3.8.1): "The video samples from the stream
    /// format SHOULD be decoded on the server", as H.264's are.
    pub const DECODING_REQUIRED: u8 = 0x01;
    /// `BottomUpImage` (2.2.3.8.1): the last row of pixels comes first.
    pub const BOTTOM_UP_IMAGE: u8 = 0x02;
}

/// What makes a media type one the hub does not announce, if anything.
///
/// A side, a frame rate's numerator or denominator, or a pixel shape's
/// numerator or denominator of 0 is no picture a camera makes, and
/// gnome-remote-desktop passes over a media type with any of the last three
/// (`has_supported_media_type` in `grd-rdp-dvc-camera-device.c`). A flag
/// 2.2.3.8.1 does not define breaks its "MUST contain a combination of zero
/// or more flags", and FreeRDP's server, which gnome-remote-desktop's camera
/// runs on, refuses the whole Media Type List Response for one
/// (`rdpecam_valid_MediaTypeDescriptionFlags`): the server would never hear
/// of the camera's sizes.
fn media_type_fault(m: &MediaType) -> Option<&'static str> {
    if m.width == 0 || m.height == 0 {
        Some("has a side of 0")
    } else if m.frame_rate_numerator == 0 || m.frame_rate_denominator == 0 {
        Some("has a frame rate with a 0 in it")
    } else if m.pixel_aspect_ratio_numerator == 0 || m.pixel_aspect_ratio_denominator == 0 {
        Some("has a pixel shape with a 0 in it")
    } else if m.flags & !(MediaType::DECODING_REQUIRED | MediaType::BOTTOM_UP_IMAGE) != 0 {
        Some("has a flag MS-RDPECAM 2.2.3.8.1 does not define")
    } else {
        None
    }
}

/// What the camera protocol tells the frontend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CameraEvent {
    /// The server opened the enumerator and a version is agreed: a camera
    /// can be added.
    Ready,
    /// The enumerator closed: no camera can be added, and every camera the
    /// frontend shared is gone.
    Gone,
    /// The server opened a camera's channel and activated it.
    Activated {
        /// The camera.
        camera: CameraId,
    },
    /// The server started a stream in this media type: encode it.
    Started {
        /// The camera.
        camera: CameraId,
        /// The stream's index.
        stream: u8,
        /// What to encode.
        media_type: MediaType,
    },
    /// The server asks for the stream's next sample: one access unit,
    /// answered with [`CameraHub::sample`] or [`CameraHub::sample_failed`].
    SampleWanted {
        /// The camera.
        camera: CameraId,
        /// The stream's index.
        stream: u8,
    },
    /// The server stopped the camera's streams: stop encoding.
    Stopped {
        /// The camera.
        camera: CameraId,
    },
    /// The server deactivated the camera or closed its channel.
    Deactivated {
        /// The camera.
        camera: CameraId,
    },
}

/// What one call into a hub produced.
#[derive(Default)]
pub struct CameraOutput {
    /// Payloads to send, each on the dynamic channel it names, not yet
    /// wrapped in DVC PDUs.
    pub sends: Vec<(u32, Vec<u8>)>,
    /// Channels the client closes (MS-RDPEDYC 2.2.4): ones the hub no longer
    /// holds, whose later data it drops, such as a camera's channel opened
    /// again on another id, or the cameras' channels when their enumerator
    /// goes. Each is to be closed with a DYNVC_CLOSE and forgotten.
    pub closes: Vec<u32>,
    /// What the frontend hears.
    pub events: Vec<CameraEvent>,
}

impl std::fmt::Debug for CameraOutput {
    /// Lengths alone: a sample is the person's camera picture.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let sends: Vec<(u32, usize)> = self.sends.iter().map(|(c, p)| (*c, p.len())).collect();
        f.debug_struct("CameraOutput")
            .field("sends", &sends)
            .field("closes", &self.closes)
            .field("events", &self.events)
            .finish()
    }
}

/// The enumeration channel, open.
#[derive(Debug)]
struct Enumerator {
    channel: u32,
    /// The version the server selected, once its Select Version Response
    /// came (2.2.2.2).
    version: Option<u8>,
}

/// A camera the frontend shares, announced to the server.
#[derive(Debug)]
struct Camera {
    id: CameraId,
    /// Its device channel's name, [`device_channel_name`].
    channel_name: String,
    media_types: Vec<MediaType>,
    /// What the camera is to the server.
    device: Device,
}

/// The most channels the server holds open for one camera at once; past
/// it the oldest is closed. A Windows 11 server holds four while a stream
/// runs, and two more for as long as something else looks at the camera
/// (the module's own account).
pub const MAX_CHANNELS_PER_CAMERA: usize = 16;

/// The device a camera is to the server, and its state (3.1.1), which is
/// one whichever of its channels a request comes on: a Windows server
/// activates the device on one channel, starts its stream on another and
/// asks for the samples on a third (the module's own account).
#[derive(Debug, Default)]
struct Device {
    /// Its device channels the server has open, oldest first.
    channels: Vec<Channel>,
    /// While the device is Streaming (3.1.1), the channel its Start Streams
    /// Request came on, whose deactivation or close ends the stream.
    streaming: Option<u32>,
    /// The media type last started, which is what a stream that runs
    /// produces and what a Current Media Type Request names ("the stream
    /// format currently selected", 2.2.3.10); the camera's first before
    /// any.
    selected: Option<MediaType>,
    /// The channel of each Sample Request not yet answered, oldest first:
    /// each is owed one Sample Response or Sample Error Response
    /// (2.2.3.13), on the channel that asked. Every one is a channel still
    /// open.
    owed: std::collections::VecDeque<u32>,
}

/// One of a camera's device channels, open.
#[derive(Debug)]
struct Channel {
    /// The dynamic channel's id.
    id: u32,
    /// Activate Device Requests on this channel not yet matched by a
    /// Deactivate on it. The device "does not enter the Deactivated state
    /// until it receives the same number of Deactivate Device Request
    /// messages" (3.1.1), and those a channel made go with the channel,
    /// through which alone they could be taken back.
    activations: u32,
}

impl Device {
    /// Whether the device is out of the Deactivated state (3.1.1): some
    /// channel holds an activation.
    fn activated(&self) -> bool {
        self.channels.iter().any(|c| c.activations > 0)
    }

    /// An Activate Device Request on `channel` (3.2.5.5), said to the
    /// frontend when it is the device's first.
    fn activate(&mut self, id: CameraId, channel: u32, events: &mut Vec<CameraEvent>) {
        let was = self.activated();
        if let Some(on) = self.channels.iter_mut().find(|c| c.id == channel) {
            on.activations = on.activations.saturating_add(1);
        }
        if !was && self.activated() {
            log::debug!("[rdpecam] camera {id} activated");
            events.push(CameraEvent::Activated { camera: id });
        }
    }

    /// A Deactivate Device Request on `channel` (3.2.5.21): one of that
    /// channel's activations goes, and a channel that holds none takes
    /// none of another's. Streaming ends at a Deactivate as at a Stop
    /// (3.1.1): when the channel that started the stream holds no
    /// activation any more, which is how a Windows server ends one, and
    /// when no channel does, at which the device is Deactivated, said.
    fn deactivate(&mut self, id: CameraId, channel: u32, events: &mut Vec<CameraEvent>) {
        let Some(on) = self.channels.iter_mut().find(|c| c.id == channel) else {
            return;
        };
        if on.activations == 0 {
            log::debug!(
                "[rdpecam] camera {id}: a Deactivate Device Request on ch={channel}, which holds \
                 no activation: nothing changes"
            );
            return;
        }
        on.activations -= 1;
        let left_here = on.activations;
        let activated = self.activated();
        let started_here = self.streaming == Some(channel);
        if !activated || (left_here == 0 && started_here) {
            self.stop(id, events);
        }
        if !activated {
            log::debug!("[rdpecam] camera {id} deactivated");
            events.push(CameraEvent::Deactivated { camera: id });
        }
    }

    /// The streams stop (3.2.5.15), said if one ran. The samples still
    /// owed are forgotten: Sample Requests belong to the Streaming state
    /// (3.1.1), and gnome-remote-desktop sends Stop Streams only once it
    /// has given them up.
    fn stop(&mut self, id: CameraId, events: &mut Vec<CameraEvent>) {
        if self.streaming.take().is_none() {
            return;
        }
        if !self.owed.is_empty() {
            log::debug!(
                "[rdpecam] camera {id}: streams stopped with {} samples owed, forgotten",
                self.owed.len()
            );
        }
        self.owed.clear();
        log::debug!("[rdpecam] camera {id}: streams stopped");
        events.push(CameraEvent::Stopped { camera: id });
    }

    /// `channel` goes, as at its close: the activations it held go with
    /// it, and the samples owed on it are forgotten, there being no channel
    /// left to answer them on. The stream stops if this channel started it
    /// or held the device's last activation, and the device is Deactivated,
    /// said, if no other channel holds one.
    fn forget(&mut self, id: CameraId, channel: u32, events: &mut Vec<CameraEvent>) {
        let Some(index) = self.channels.iter().position(|c| c.id == channel) else {
            return;
        };
        let was = self.activated();
        self.channels.remove(index);
        self.owed.retain(|&on| on != channel);
        let activated = self.activated();
        let started_here = self.streaming == Some(channel);
        if !activated || started_here {
            self.stop(id, events);
        }
        if was && !activated {
            log::debug!("[rdpecam] camera {id} deactivated: no channel holds it activated");
            events.push(CameraEvent::Deactivated { camera: id });
        }
    }
}

/// Every camera channel of a session (MS-RDPECAM 3.2, the client's side).
#[derive(Debug, Default)]
pub struct CameraHub {
    enumerator: Option<Enumerator>,
    cameras: Vec<Camera>,
    lines: PerMessage,
}

impl CameraHub {
    /// A hub with no channel open.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a channel the server opens by this name is the hub's: the
    /// enumerator, or a camera's channel the client announced.
    pub fn wants(&self, name: &str) -> bool {
        name == ENUMERATOR_CHANNEL || self.cameras.iter().any(|c| c.channel_name == name)
    }

    /// The server opened `name` on `channel`.
    ///
    /// The enumerator is answered with the Select Version Request, the
    /// client's first message (3.2.5.1). A channel the hub held on that id
    /// is let go first, as at its close. The enumerator, or a camera's
    /// channel, opened again on another id replaces the one open before,
    /// which the client closes: the newer is the server's, as the graphics
    /// channel's is (Q1-03 of `docs/audit/2026-11-06-release-review/`).
    pub fn opened(&mut self, channel: u32, name: &str) -> CameraOutput {
        let mut out = CameraOutput::default();
        self.let_go(channel, "opened again in place", &mut out);
        if name == ENUMERATOR_CHANNEL {
            if let Some(old) = self.enumerator.as_ref().map(|e| e.channel) {
                log::warn!(
                    "[rdpecam] the server opened the camera enumeration channel on ch={channel} \
                     while ch={old} has it open: closing ch={old}"
                );
                out.closes.push(old);
                self.forget_enumerator(&mut out);
            }
            log::debug!(
                "[rdpecam] the server opened the camera enumeration channel on ch={channel}: \
                 asking for version {VERSION}"
            );
            self.enumerator = Some(Enumerator {
                channel,
                version: None,
            });
            out.sends.push((
                channel,
                ClientMessage::SelectVersionRequest.to_bytes(VERSION),
            ));
        } else if let Some(at) = self.cameras.iter().position(|c| c.channel_name == name) {
            let camera = &mut self.cameras[at];
            let id = camera.id;
            if camera.device.channels.len() >= MAX_CHANNELS_PER_CAMERA {
                let old = camera.device.channels[0].id;
                log::warn!(
                    "[rdpecam] the server opened camera {id}'s channel on ch={channel} with \
                     {MAX_CHANNELS_PER_CAMERA} open already: closing the oldest, ch={old}"
                );
                out.closes.push(old);
                camera.device.forget(id, old, &mut out.events);
            }
            log::debug!(
                "[rdpecam] the server opened camera {id}'s channel on ch={channel}, {} open \
                 before it",
                camera.device.channels.len()
            );
            camera.device.channels.push(Channel {
                id: channel,
                activations: 0,
            });
        } else {
            log::debug!("[rdpecam] {name} on ch={channel} is no camera channel, ignored");
        }
        out
    }

    /// One whole message of `channel`.
    ///
    /// A request on a camera's channel is answered, a malformed or
    /// out-of-sequence one with an Error Response (3.2.5); anything else
    /// malformed or out of place is dropped (3.1.5). None of it ends the
    /// session.
    pub fn process(&mut self, channel: u32, data: &[u8]) -> CameraOutput {
        let mut out = CameraOutput::default();
        if self
            .enumerator
            .as_ref()
            .is_some_and(|e| e.channel == channel)
        {
            self.on_enumerator_message(data, &mut out);
        } else if let Some(at) = self.device_at(channel) {
            self.on_device_message(at, channel, data, &mut out);
        } else {
            log_per_message!(
                self.lines,
                Debug,
                "no channel",
                "[rdpecam] a message of {} bytes on ch={channel}, which no camera holds, dropped",
                data.len()
            );
        }
        self.lines.finish("rdpecam");
        out
    }

    /// `channel` closed.
    ///
    /// The enumerator's close is [`CameraEvent::Gone`]: every camera is
    /// forgotten, and the channels the server opened for them are closed. A
    /// camera's channel closing stops and deactivates it, and the camera
    /// stays announced, for the server may open its channel again.
    pub fn closed(&mut self, channel: u32) -> CameraOutput {
        let mut out = CameraOutput::default();
        self.let_go(channel, "closed", &mut out);
        out
    }

    /// Whether a camera can be added now.
    pub fn ready(&self) -> bool {
        self.version().is_some()
    }

    /// The version the server selected, once it has (2.2.2.2): what every
    /// message of the session after it carries.
    pub fn version(&self) -> Option<u8> {
        self.enumerator.as_ref().and_then(|e| e.version)
    }

    /// Announce a camera the person shares (Device Added Notification,
    /// 2.2.2.3), on the device channel [`device_channel_name`] names.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] while the enumerator is not ready, for an id
    /// already shared, past [`MAX_CAMERAS`], for a name or a list of media
    /// types the protocol cannot carry: a name with a U+0000, which would end
    /// it early, or longer than [`MAX_NAME_UNITS`]; no media type (a Media
    /// Type List Response holds "1 or more", 2.2.3.8), more than
    /// [`MAX_MEDIA_TYPES`], or one with a 0 where a size or a ratio goes or
    /// a flag 2.2.3.8.1 does not define.
    pub fn add_camera(
        &mut self,
        camera: CameraId,
        name: &str,
        media_types: &[MediaType],
    ) -> Result<CameraOutput, RdpError> {
        let refuse = |why: String| Err(RdpError::Protocol(format!("camera: {why}")));
        let Some(enumerator) = &self.enumerator else {
            return refuse("the server has not opened its camera channel".into());
        };
        let Some(version) = enumerator.version else {
            return refuse("the server has not agreed a camera protocol version yet".into());
        };
        let channel = enumerator.channel;
        if self.cameras.iter().any(|c| c.id == camera) {
            return refuse(format!("camera {camera} is already shared"));
        }
        if self.cameras.len() >= MAX_CAMERAS {
            return refuse(format!("{MAX_CAMERAS} cameras are shared already"));
        }
        if media_types.is_empty() {
            return refuse("a camera with no media type cannot be announced".into());
        }
        if media_types.len() > MAX_MEDIA_TYPES {
            return refuse(format!(
                "{} media types are more than the {MAX_MEDIA_TYPES} a camera is announced with",
                media_types.len()
            ));
        }
        if let Some((index, fault)) = media_types
            .iter()
            .enumerate()
            .find_map(|(index, m)| media_type_fault(m).map(|fault| (index, fault)))
        {
            return refuse(format!("media type {index} {fault}"));
        }
        if name.contains('\0') {
            return refuse("a name with a U+0000 in it cannot be announced".into());
        }
        let units = name.encode_utf16().count();
        if units > MAX_NAME_UNITS {
            return refuse(format!(
                "a name of {units} UTF-16 units is longer than the {MAX_NAME_UNITS} announced"
            ));
        }
        let channel_name = device_channel_name(camera);
        let announcement = ClientMessage::DeviceAddedNotification {
            name: Cow::Borrowed(name),
            channel: Cow::Borrowed(&channel_name),
        };
        let mut out = CameraOutput::default();
        out.sends.push((channel, announcement.to_bytes(version)));
        log::debug!(
            "[rdpecam] camera {camera} announced on {channel_name} with {} media types",
            media_types.len()
        );
        self.cameras.push(Camera {
            id: camera,
            channel_name,
            media_types: media_types.to_vec(),
            device: Device::default(),
        });
        Ok(out)
    }

    /// The person stopped sharing the camera (Device Removed Notification,
    /// 2.2.2.4).
    ///
    /// The camera is forgotten, the samples owed with it, and the frontend
    /// is told nothing, having asked. After the notification "the server
    /// MUST stop using the corresponding device channel" (1.3.3), and closing
    /// it is the server's; what it sends there meanwhile is dropped.
    pub fn remove_camera(&mut self, camera: CameraId) -> CameraOutput {
        let mut out = CameraOutput::default();
        let Some(at) = self.cameras.iter().position(|c| c.id == camera) else {
            log::debug!("[rdpecam] camera {camera} is not shared: nothing to remove");
            return out;
        };
        let removed = self.cameras.remove(at);
        if let Some(Enumerator {
            channel,
            version: Some(version),
        }) = self.enumerator
        {
            let removal = ClientMessage::DeviceRemovedNotification {
                channel: Cow::Borrowed(&removed.channel_name),
            };
            out.sends.push((channel, removal.to_bytes(version)));
        }
        log::debug!(
            "[rdpecam] camera {camera} removed from {}",
            removed.channel_name
        );
        out
    }

    /// One encoded sample for a [`CameraEvent::SampleWanted`]: a Sample
    /// Response (2.2.3.14) for the oldest request of that stream still owed,
    /// and nothing while none is, which a `debug` line says.
    ///
    /// An empty sample, or one over [`MAX_SAMPLE_BYTES`], goes as a Sample
    /// Error Response, so the request is still answered.
    pub fn sample(&mut self, camera: CameraId, stream: u8, bytes: &[u8]) -> CameraOutput {
        let mut out = CameraOutput::default();
        let Some((channel, version)) = self.take_owed(camera, stream) else {
            return out;
        };
        let answer = if bytes.is_empty() || bytes.len() > MAX_SAMPLE_BYTES {
            log::warn!(
                "[rdpecam] camera {camera} stream {stream}: a sample of {} bytes cannot be sent, \
                 a Sample Error Response goes in its place",
                bytes.len()
            );
            ClientMessage::SampleErrorResponse {
                stream,
                code: ErrorCode::UnexpectedError,
            }
        } else {
            log::trace!(
                "[rdpecam] camera {camera} stream {stream}: a sample of {} bytes sent",
                bytes.len()
            );
            ClientMessage::SampleResponse {
                stream,
                sample: Cow::Borrowed(bytes),
            }
        };
        out.sends.push((channel, answer.to_bytes(version)));
        out
    }

    /// No sample can be made for a [`CameraEvent::SampleWanted`]: a Sample
    /// Error Response (2.2.3.15) for the oldest request still owed, with
    /// UnexpectedError, the one code of 2.2.3.2 that says the camera failed
    /// to make it rather than that the request was wrong. Nothing while none
    /// is owed.
    pub fn sample_failed(&mut self, camera: CameraId, stream: u8) -> CameraOutput {
        let mut out = CameraOutput::default();
        let Some((channel, version)) = self.take_owed(camera, stream) else {
            return out;
        };
        log::debug!("[rdpecam] camera {camera} stream {stream}: no sample made, said so");
        let answer = ClientMessage::SampleErrorResponse {
            stream,
            code: ErrorCode::UnexpectedError,
        };
        out.sends.push((channel, answer.to_bytes(version)));
        out
    }

    /// The device channel and version a sample of `camera`'s `stream` goes
    /// with, its request taken off what is owed; `None`, with a `debug` line
    /// saying why, while no request of it is owed.
    fn take_owed(&mut self, camera: CameraId, stream: u8) -> Option<(u32, u8)> {
        let Some(version) = self.version() else {
            log::debug!("[rdpecam] no camera channel is open: camera {camera}'s sample is dropped");
            return None;
        };
        let Some(found) = self.cameras.iter_mut().find(|c| c.id == camera) else {
            log::debug!("[rdpecam] camera {camera} is not shared: its sample is dropped");
            return None;
        };
        if stream == STREAM {
            if let Some(channel) = found.device.owed.pop_front() {
                return Some((channel, version));
            }
        }
        log::debug!("[rdpecam] camera {camera} stream {stream}: no sample is owed, dropped");
        None
    }

    /// The camera one of whose device channels is `channel`.
    fn device_at(&self, channel: u32) -> Option<usize> {
        self.cameras
            .iter()
            .position(|c| c.device.channels.iter().any(|on| on.id == channel))
    }

    /// Let go of what the hub holds on `channel`, as at its close; `why`
    /// says what happened to the channel, for the line.
    fn let_go(&mut self, channel: u32, why: &str, out: &mut CameraOutput) {
        if self
            .enumerator
            .as_ref()
            .is_some_and(|e| e.channel == channel)
        {
            log::debug!("[rdpecam] the camera enumeration channel ch={channel} {why}");
            self.forget_enumerator(out);
        } else if let Some(at) = self.device_at(channel) {
            log::debug!(
                "[rdpecam] camera {}'s channel ch={channel} {why}",
                self.cameras[at].id
            );
            let camera = &mut self.cameras[at];
            camera.device.forget(camera.id, channel, &mut out.events);
        }
    }

    /// The enumerator goes, and every camera with it: the frontend hears
    /// [`CameraEvent::Gone`] if it heard `Ready`, and the channels the
    /// server opened for the cameras are closed, there being nothing behind
    /// them to answer their requests and no enumerator left to say a camera
    /// was removed on.
    fn forget_enumerator(&mut self, out: &mut CameraOutput) {
        let Some(enumerator) = self.enumerator.take() else {
            return;
        };
        for camera in self.cameras.drain(..) {
            out.closes
                .extend(camera.device.channels.iter().map(|on| on.id));
        }
        if enumerator.version.is_some() {
            out.events.push(CameraEvent::Gone);
        }
    }

    fn on_enumerator_message(&mut self, data: &[u8], out: &mut CameraOutput) {
        let Some(Enumerator { channel, version }) = self.enumerator else {
            return;
        };
        match ServerMessage::read(data) {
            Ok((selected, ServerMessage::SelectVersionResponse)) if version.is_none() => {
                // The server answers with its highest version "not greater
                // than" the client's (2.2.2.2), and one the client does not
                // speak ends the protocol: the client "MUST not continue"
                // (3.2.5.2), which closing the channel says.
                if selected == 0 || selected > VERSION {
                    log::warn!(
                        "[rdpecam] the server selected camera protocol version {selected}, \
                         which this client does not speak: closing the camera enumeration \
                         channel"
                    );
                    out.closes.push(channel);
                    self.enumerator = None;
                    return;
                }
                if let Some(enumerator) = &mut self.enumerator {
                    enumerator.version = Some(selected);
                }
                log::debug!(
                    "[rdpecam] camera protocol version {selected} agreed: a camera can be added"
                );
                out.events.push(CameraEvent::Ready);
            }
            Ok((_, message)) => {
                log_per_message!(
                    self.lines,
                    Warn,
                    "out of place",
                    "[rdpecam] a {} on the camera enumeration channel is out of sequence, dropped",
                    message_name(message.id())
                );
            }
            Err(unread) => {
                log_per_message!(
                    self.lines,
                    Warn,
                    "unread",
                    "[rdpecam] a message of {} bytes on the camera enumeration channel, {unread}, \
                     dropped",
                    data.len()
                );
            }
        }
    }

    /// A message on one of camera `at`'s device channels, `channel`,
    /// answered (3.2.5).
    fn on_device_message(&mut self, at: usize, channel: u32, data: &[u8], out: &mut CameraOutput) {
        // A camera exists only while a version is agreed.
        let Some(version) = self.version() else {
            return;
        };
        let Some(camera) = self.cameras.get_mut(at) else {
            return;
        };
        let id = camera.id;
        let mut events = Vec::new();
        let answer = match ServerMessage::read(data) {
            // "All subsequent protocol messages MUST use the negotiated
            // protocol version" (1.3.1), and InvalidMessage covers "the
            // protocol version or message type is unexpected" (2.2.3.2).
            Ok((read, request)) if read != version => {
                log_per_message!(
                    self.lines,
                    Warn,
                    "wrong version",
                    "[rdpecam] camera {id}: a {} of version {read} where {version} was agreed, \
                     answered as invalid",
                    message_name(request.id())
                );
                Some(refusal(&request, ErrorCode::InvalidMessage))
            }
            // The enumerator's one message, out of sequence on a device
            // channel: a message type that is unexpected there.
            Ok((_, ServerMessage::SelectVersionResponse)) => {
                log_per_message!(
                    self.lines,
                    Warn,
                    "out of place",
                    "[rdpecam] camera {id}: a Select Version Response on its channel, answered \
                     as invalid"
                );
                Some(ClientMessage::ErrorResponse {
                    code: ErrorCode::InvalidMessage,
                })
            }
            Ok((_, request)) if version < 2 && request.version_2_only() => {
                log_per_message!(
                    self.lines,
                    Warn,
                    "not in version 1",
                    "[rdpecam] camera {id}: a {}, which version 1 does not have, answered as \
                     invalid",
                    message_name(request.id())
                );
                Some(ClientMessage::ErrorResponse {
                    code: ErrorCode::InvalidMessage,
                })
            }
            Ok((_, request)) => answer(
                id,
                &camera.media_types,
                &mut camera.device,
                channel,
                request,
                &mut events,
            ),
            // A Sample Request is answered with a Sample Error Response when
            // it fails (3.2.5.13, 3.2.5.23), so one that names its stream is
            // answered so even malformed, keeping the server's count of
            // requests outstanding; one too short to name a stream gets the
            // Error Response 3.2.5 asks for a malformed request.
            Err(Unread::Malformed(SAMPLE_REQUEST)) if data.len() > HEADER_LEN => {
                log_per_message!(
                    self.lines,
                    Warn,
                    "malformed sample request",
                    "[rdpecam] camera {id}: a Sample Request of {} bytes, answered as invalid",
                    data.len()
                );
                data.get(HEADER_LEN)
                    .map(|&stream| ClientMessage::SampleErrorResponse {
                        stream,
                        code: ErrorCode::InvalidMessage,
                    })
            }
            Err(unread) => {
                log_per_message!(
                    self.lines,
                    Warn,
                    "unread",
                    "[rdpecam] camera {id}: a message of {} bytes, {unread}, answered as invalid",
                    data.len()
                );
                Some(ClientMessage::ErrorResponse {
                    code: ErrorCode::InvalidMessage,
                })
            }
        };
        let asked = data
            .get(1)
            .map_or("an empty message", |&id| message_name(id));
        if let Some(answer) = answer {
            let bytes = answer.to_bytes(version);
            log_per_message!(
                self.lines,
                Debug,
                "answered",
                "[rdpecam] camera {id} ch={channel}: {asked} answered with {}",
                bytes.get(1).map_or("nothing", |&id| message_name(id))
            );
            out.sends.push((channel, bytes));
        } else {
            log_per_message!(
                self.lines,
                Debug,
                "answered",
                "[rdpecam] camera {id} ch={channel}: {asked}, its answer the frontend's"
            );
        }
        out.events.extend(events);
    }
}

/// The refusal of a request with `code`: a Sample Error Response for a
/// Sample Request (3.2.5.24), an Error Response for any other (3.2.5.23).
fn refusal(request: &ServerMessage, code: ErrorCode) -> ClientMessage<'static> {
    match request {
        ServerMessage::SampleRequest { stream } => ClientMessage::SampleErrorResponse {
            stream: *stream,
            code,
        },
        _ => ClientMessage::ErrorResponse { code },
    }
}

/// The answer to one request that came on `channel`, one of camera `id`'s
/// device channels (3.2.5.5 to 3.2.5.21), and what the frontend hears of
/// it: `None` for a Sample Request taken, whose answer is the frontend's
/// sample. The state it is answered from is the device's, whichever channel
/// it came on.
fn answer<'a>(
    id: CameraId,
    media_types: &'a [MediaType],
    device: &mut Device,
    channel: u32,
    request: ServerMessage,
    events: &mut Vec<CameraEvent>,
) -> Option<ClientMessage<'a>> {
    let answer = match request {
        // The enumerator's message, which the caller answers before this
        // as a message type unexpected on a device channel (2.2.3.2's
        // InvalidMessage).
        ServerMessage::SelectVersionResponse => ClientMessage::ErrorResponse {
            code: ErrorCode::InvalidMessage,
        },
        ServerMessage::ActivateDeviceRequest => {
            device.activate(id, channel, events);
            ClientMessage::SuccessResponse
        }
        // A Deactivated device fails "any requests sent to the device,
        // except for the Activate Device Request ... with a NotInitialized
        // (3) error code" (3.1.1).
        request if !device.activated() => {
            log::debug!(
                "[rdpecam] camera {id}: a {} while it is deactivated, refused",
                message_name(request.id())
            );
            refusal(&request, ErrorCode::NotInitialized)
        }
        ServerMessage::DeactivateDeviceRequest => {
            device.deactivate(id, channel, events);
            ClientMessage::SuccessResponse
        }
        ServerMessage::StreamListRequest => ClientMessage::StreamListResponse {
            streams: vec![STREAM_DESCRIPTION],
        },
        ServerMessage::MediaTypeListRequest { stream: STREAM } => {
            ClientMessage::MediaTypeListResponse {
                media_types: Cow::Borrowed(media_types),
            }
        }
        ServerMessage::CurrentMediaTypeRequest { stream: STREAM } => {
            match device.selected.or_else(|| media_types.first().copied()) {
                Some(media_type) => ClientMessage::CurrentMediaTypeResponse { media_type },
                None => ClientMessage::ErrorResponse {
                    code: ErrorCode::UnexpectedError,
                },
            }
        }
        ServerMessage::MediaTypeListRequest { stream }
        | ServerMessage::CurrentMediaTypeRequest { stream } => {
            log::debug!("[rdpecam] camera {id}: stream {stream} asked for, which it has not");
            ClientMessage::ErrorResponse {
                code: ErrorCode::InvalidStreamNumber,
            }
        }
        ServerMessage::StartStreamsRequest { infos } => {
            start(id, media_types, device, channel, &infos, events)
        }
        ServerMessage::StopStreamsRequest => {
            device.stop(id, events);
            ClientMessage::SuccessResponse
        }
        ServerMessage::SampleRequest { stream } => {
            return sample_request(id, device, channel, stream, events);
        }
        // The camera's controls are not offered (the design's section 8).
        ServerMessage::PropertyListRequest => ClientMessage::PropertyListResponse {
            properties: Vec::new(),
        },
        // With no property listed, a property asked for is one "the device
        // does not support" (ItemNotFound), in a set it does not support
        // when the set is neither of 2.2.3.17.1's (SetNotFound, 2.2.3.2).
        ServerMessage::PropertyValueRequest { set, .. }
        | ServerMessage::SetPropertyValueRequest { set, .. } => {
            log::debug!("[rdpecam] camera {id}: a property of set {set} asked for, none offered");
            ClientMessage::ErrorResponse {
                code: if set == PROPERTY_SET_CAMERA_CONTROL || set == PROPERTY_SET_VIDEO_PROC_AMP {
                    ErrorCode::ItemNotFound
                } else {
                    ErrorCode::SetNotFound
                },
            }
        }
    };
    Some(answer)
}

/// A Start Streams Request (3.2.5.12): every stream is checked before any
/// starts, so a refused request starts nothing. The one stream there is, in
/// a media type of the camera's own list ("the server MUST include a stream
/// format from this list", 3.1.1), compared field for field. The stream is
/// the device's, and `channel`, which asked for it, is the one whose
/// deactivation or close ends it.
fn start(
    id: CameraId,
    media_types: &[MediaType],
    device: &mut Device,
    channel: u32,
    infos: &[StartStreamInfo],
    events: &mut Vec<CameraEvent>,
) -> ClientMessage<'static> {
    let mut chosen = None;
    for info in infos {
        // A second START_STREAM_INFO for the one stream names a stream
        // twice, which no stream number makes valid.
        if info.stream != STREAM || chosen.is_some() {
            log::debug!(
                "[rdpecam] camera {id}: Start Streams for stream {}, refused",
                info.stream
            );
            return ClientMessage::ErrorResponse {
                code: ErrorCode::InvalidStreamNumber,
            };
        }
        let Some(media_type) = media_types
            .iter()
            .find(|m| RawMediaType::from(*m) == info.media_type)
        else {
            log::debug!(
                "[rdpecam] camera {id}: Start Streams in a media type it does not offer, refused"
            );
            return ClientMessage::ErrorResponse {
                code: ErrorCode::InvalidMediaType,
            };
        };
        chosen = Some(*media_type);
    }
    let Some(media_type) = chosen else {
        return ClientMessage::ErrorResponse {
            code: ErrorCode::InvalidMessage,
        };
    };
    device.streaming = Some(channel);
    device.selected = Some(media_type);
    log::debug!(
        "[rdpecam] camera {id}: stream {STREAM} started in {:?} at {} x {}, {}/{} frames a \
         second",
        media_type.format,
        media_type.width,
        media_type.height,
        media_type.frame_rate_numerator,
        media_type.frame_rate_denominator
    );
    events.push(CameraEvent::Started {
        camera: id,
        stream: STREAM,
        media_type,
    });
    ClientMessage::SuccessResponse
}

/// A Sample Request (3.2.5.13) on `channel`: owed there, and the frontend
/// asked for a sample, or refused with a Sample Error Response. Any channel
/// of the device may ask while its stream runs: a Windows server asks on one
/// it never activated and did not start the stream on.
fn sample_request(
    id: CameraId,
    device: &mut Device,
    channel: u32,
    stream: u8,
    events: &mut Vec<CameraEvent>,
) -> Option<ClientMessage<'static>> {
    let code = if stream != STREAM {
        ErrorCode::InvalidStreamNumber
    } else if device.streaming.is_none() {
        // An Activated device takes "any request ... except for the Sample
        // Request" (3.1.1): the request is "invalid in the current state".
        ErrorCode::InvalidRequest
    } else if device.owed.len() >= MAX_OWED_SAMPLES as usize {
        // The room the client keeps for requests is spent.
        log::warn!(
            "[rdpecam] camera {id}: {MAX_OWED_SAMPLES} samples owed already, a Sample Request \
             refused"
        );
        ErrorCode::OutOfMemory
    } else {
        device.owed.push_back(channel);
        log::trace!(
            "[rdpecam] camera {id} stream {stream}: a sample requested on ch={channel}, {} owed",
            device.owed.len()
        );
        events.push(CameraEvent::SampleWanted { camera: id, stream });
        return None;
    };
    log::debug!("[rdpecam] camera {id}: a Sample Request for stream {stream} refused");
    Some(ClientMessage::SampleErrorResponse { stream, code })
}

#[cfg(test)]
mod tests;
