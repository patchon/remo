//! A camera of this computer's in the session: MS-RDPECAM, the Video Capture
//! Virtual Channel Extension (`docs/design/2026-12-03-camera-microphone-and-usb.md`).
//!
//! The server opens [`ENUMERATOR_CHANNEL`]; the client announces each camera
//! the person shares on it with a channel name of its own, which the server
//! then opens for that camera's requests. [`CameraHub`] is sans-I/O and keyed
//! by the dynamic channel's id: `drdynvc` routes every camera channel's data
//! here and wraps what it answers in DVC PDUs.
//!
//! What a camera carries is the person's (CLAUDE.md, Devices from this
//! computer): a sample's bytes are never logged, and [`CameraOutput`]'s
//! `Debug` prints lengths.

use crate::error::RdpError;

/// The channel the server opens to learn the client's cameras (MS-RDPECAM 2.1).
pub const ENUMERATOR_CHANNEL: &str = "RDCamera_Device_Enumerator";

/// A camera the frontend shares, by an id the frontend chose.
pub type CameraId = u32;

/// A video format (MS-RDPECAM 2.2.3.? `CAM_MEDIA_FORMAT`).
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
    /// `CAM_MEDIA_TYPE_DESCRIPTION_FLAGS`: `DecodingRequired` (0x01) for a
    /// compressed format the server decodes, `BottomUpImage` (0x02).
    pub flags: u8,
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
    /// Channels the client closes (MS-RDPEDYC 2.2.4).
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

/// Every camera channel of a session (MS-RDPECAM 3.2, the client's side).
#[derive(Default)]
pub struct CameraHub {}

impl CameraHub {
    /// A hub with no channel open.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a channel the server opens by this name is the hub's: the
    /// enumerator, or a camera's channel the client announced.
    pub fn wants(&self, name: &str) -> bool {
        name == ENUMERATOR_CHANNEL
    }

    /// The server opened `name` on `channel`.
    pub fn opened(&mut self, _channel: u32, _name: &str) -> CameraOutput {
        CameraOutput::default()
    }

    /// One whole message of `channel`.
    pub fn process(&mut self, _channel: u32, _data: &[u8]) -> CameraOutput {
        CameraOutput::default()
    }

    /// `channel` closed.
    pub fn closed(&mut self, _channel: u32) -> CameraOutput {
        CameraOutput::default()
    }

    /// Whether a camera can be added now.
    pub fn ready(&self) -> bool {
        false
    }

    /// Announce a camera the person shares (Device Added Notification).
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] while the enumerator is not ready, for an id
    /// already shared, a name or a list of media types the protocol cannot
    /// carry.
    pub fn add_camera(
        &mut self,
        _camera: CameraId,
        _name: &str,
        _media_types: &[MediaType],
    ) -> Result<CameraOutput, RdpError> {
        Err(RdpError::Protocol(
            "camera: the server has not opened its camera channel".into(),
        ))
    }

    /// The person stopped sharing the camera (Device Removed Notification).
    pub fn remove_camera(&mut self, _camera: CameraId) -> CameraOutput {
        CameraOutput::default()
    }

    /// One encoded sample for a [`CameraEvent::SampleWanted`].
    pub fn sample(&mut self, _camera: CameraId, _stream: u8, _bytes: &[u8]) -> CameraOutput {
        CameraOutput::default()
    }

    /// No sample can be made for a [`CameraEvent::SampleWanted`].
    pub fn sample_failed(&mut self, _camera: CameraId, _stream: u8) -> CameraOutput {
        CameraOutput::default()
    }
}
