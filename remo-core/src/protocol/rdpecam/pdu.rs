//! MS-RDPECAM's messages (2.2), read and written.
//!
//! Every message is the two-byte SHARED_MSG_HEADER (2.2.1) and a body that
//! is of a fixed size, an array of one fixed-size structure, or
//! null-terminated strings, so its length says what it holds. A message
//! whose length is not what its layout gives is malformed, and a malformed
//! message "MUST be discarded" (3.1.5) or, a request on a device channel,
//! answered with an Error Response (3.2.5). The readers here return
//! [`Unread`] for it, never a value read past or short of the bytes.
//!
//! The server's messages ([`ServerMessage`]) are read in every build and
//! written only by the tests, which make their fixtures and round trips
//! with them; the client's ([`ClientMessage`]) are written in every build
//! and read only by the tests.

use std::borrow::Cow;
use std::fmt;

use super::{MediaType, VideoFormat};

/// SHARED_MSG_HEADER: Version and MessageId, a byte each (2.2.1).
pub(crate) const HEADER_LEN: usize = 2;
/// MEDIA_TYPE_DESCRIPTION (2.2.3.8.1).
pub(crate) const MEDIA_TYPE_LEN: usize = 26;
/// STREAM_DESCRIPTION (2.2.3.6.1).
const STREAM_DESCRIPTION_LEN: usize = 5;
/// START_STREAM_INFO (2.2.3.11.1): StreamIndex and a MEDIA_TYPE_DESCRIPTION.
const START_STREAM_INFO_LEN: usize = 1 + MEDIA_TYPE_LEN;
/// PROPERTY_DESCRIPTION (2.2.3.17.1).
const PROPERTY_DESCRIPTION_LEN: usize = 19;
/// PROPERTY_VALUE (2.2.3.19.1).
const PROPERTY_VALUE_LEN: usize = 5;
/// The most STREAM_DESCRIPTION or START_STREAM_INFO structures a message
/// holds: "1 to 255" (2.2.3.6, 2.2.3.11).
pub(crate) const MAX_STREAMS: usize = 255;

// MessageId (2.2.1).
pub(crate) const SUCCESS_RESPONSE: u8 = 0x01;
pub(crate) const ERROR_RESPONSE: u8 = 0x02;
pub(crate) const SELECT_VERSION_REQUEST: u8 = 0x03;
pub(crate) const SELECT_VERSION_RESPONSE: u8 = 0x04;
pub(crate) const DEVICE_ADDED_NOTIFICATION: u8 = 0x05;
pub(crate) const DEVICE_REMOVED_NOTIFICATION: u8 = 0x06;
pub(crate) const ACTIVATE_DEVICE_REQUEST: u8 = 0x07;
pub(crate) const DEACTIVATE_DEVICE_REQUEST: u8 = 0x08;
pub(crate) const STREAM_LIST_REQUEST: u8 = 0x09;
pub(crate) const STREAM_LIST_RESPONSE: u8 = 0x0A;
pub(crate) const MEDIA_TYPE_LIST_REQUEST: u8 = 0x0B;
pub(crate) const MEDIA_TYPE_LIST_RESPONSE: u8 = 0x0C;
pub(crate) const CURRENT_MEDIA_TYPE_REQUEST: u8 = 0x0D;
pub(crate) const CURRENT_MEDIA_TYPE_RESPONSE: u8 = 0x0E;
pub(crate) const START_STREAMS_REQUEST: u8 = 0x0F;
pub(crate) const STOP_STREAMS_REQUEST: u8 = 0x10;
pub(crate) const SAMPLE_REQUEST: u8 = 0x11;
pub(crate) const SAMPLE_RESPONSE: u8 = 0x12;
pub(crate) const SAMPLE_ERROR_RESPONSE: u8 = 0x13;
pub(crate) const PROPERTY_LIST_REQUEST: u8 = 0x14;
pub(crate) const PROPERTY_LIST_RESPONSE: u8 = 0x15;
pub(crate) const PROPERTY_VALUE_REQUEST: u8 = 0x16;
pub(crate) const PROPERTY_VALUE_RESPONSE: u8 = 0x17;
pub(crate) const SET_PROPERTY_VALUE_REQUEST: u8 = 0x18;

/// FrameSourceTypes' Color (2.2.3.6.1).
pub(crate) const FRAME_SOURCE_COLOR: u16 = 0x0001;
/// StreamCategory's Capture (2.2.3.6.1).
pub(crate) const CATEGORY_CAPTURE: u8 = 0x01;
/// PropertySet's two sets, CameraControl and VideoProcAmp (2.2.3.17.1).
pub(crate) const PROPERTY_SET_CAMERA_CONTROL: u8 = 0x01;
pub(crate) const PROPERTY_SET_VIDEO_PROC_AMP: u8 = 0x02;

/// The specification's name for a MessageId, for log lines.
pub(crate) fn message_name(id: u8) -> &'static str {
    match id {
        SUCCESS_RESPONSE => "Success Response",
        ERROR_RESPONSE => "Error Response",
        SELECT_VERSION_REQUEST => "Select Version Request",
        SELECT_VERSION_RESPONSE => "Select Version Response",
        DEVICE_ADDED_NOTIFICATION => "Device Added Notification",
        DEVICE_REMOVED_NOTIFICATION => "Device Removed Notification",
        ACTIVATE_DEVICE_REQUEST => "Activate Device Request",
        DEACTIVATE_DEVICE_REQUEST => "Deactivate Device Request",
        STREAM_LIST_REQUEST => "Stream List Request",
        STREAM_LIST_RESPONSE => "Stream List Response",
        MEDIA_TYPE_LIST_REQUEST => "Media Type List Request",
        MEDIA_TYPE_LIST_RESPONSE => "Media Type List Response",
        CURRENT_MEDIA_TYPE_REQUEST => "Current Media Type Request",
        CURRENT_MEDIA_TYPE_RESPONSE => "Current Media Type Response",
        START_STREAMS_REQUEST => "Start Streams Request",
        STOP_STREAMS_REQUEST => "Stop Streams Request",
        SAMPLE_REQUEST => "Sample Request",
        SAMPLE_RESPONSE => "Sample Response",
        SAMPLE_ERROR_RESPONSE => "Sample Error Response",
        PROPERTY_LIST_REQUEST => "Property List Request",
        PROPERTY_LIST_RESPONSE => "Property List Response",
        PROPERTY_VALUE_REQUEST => "Property Value Request",
        PROPERTY_VALUE_RESPONSE => "Property Value Response",
        SET_PROPERTY_VALUE_REQUEST => "Set Property Value Request",
        _ => "message of no defined id",
    }
}

/// Why a message was not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unread {
    /// Shorter than SHARED_MSG_HEADER (2.2.1).
    NoHeader,
    /// A MessageId 2.2.1 does not define.
    UnknownId(u8),
    /// A message the other side sends: a reader of the server's messages
    /// met one of the client's, or the other way round.
    WrongSide(u8),
    /// A message whose length is not what its layout gives, or with a field
    /// its layout does not allow.
    Malformed(u8),
}

impl fmt::Display for Unread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unread::NoHeader => write!(f, "shorter than its header"),
            Unread::UnknownId(id) => {
                write!(
                    f,
                    "of message id 0x{id:02x}, which MS-RDPECAM does not define"
                )
            }
            Unread::WrongSide(id) => {
                write!(f, "a {}, which the other side sends", message_name(*id))
            }
            Unread::Malformed(id) => write!(
                f,
                "a {} whose length or fields its layout does not allow",
                message_name(*id)
            ),
        }
    }
}

/// An ErrorCode (2.2.3.2), of an Error Response or a Sample Error Response
/// (2.2.3.15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ErrorCode {
    /// "An unexpected error occurred."
    UnexpectedError,
    /// "Either the message is malformed, or the protocol version or message
    /// type is unexpected."
    InvalidMessage,
    /// "The object MUST be initialized before the requested operation can be
    /// carried out", such as a deactivated camera.
    NotInitialized,
    /// "The request is invalid in the current state."
    InvalidRequest,
    /// "The provided stream number was invalid."
    InvalidStreamNumber,
    /// "The data specified for the stream format is invalid, inconsistent,
    /// or not supported."
    InvalidMediaType,
    /// "The client ran out of memory."
    OutOfMemory,
    /// "The device does not support the requested property", version 2
    /// alone.
    ItemNotFound,
    /// "The device does not support the requested property set", version 2
    /// alone.
    SetNotFound,
    /// "The requested operation is not supported", version 2 alone.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "2.2.3.2's table is kept whole: the client sends every code but this one, \
                      which the tests read"
        )
    )]
    OperationNotSupported,
}

impl ErrorCode {
    /// Its value on the wire.
    pub(crate) fn wire(self) -> u32 {
        match self {
            ErrorCode::UnexpectedError => 0x01,
            ErrorCode::InvalidMessage => 0x02,
            ErrorCode::NotInitialized => 0x03,
            ErrorCode::InvalidRequest => 0x04,
            ErrorCode::InvalidStreamNumber => 0x05,
            ErrorCode::InvalidMediaType => 0x06,
            ErrorCode::OutOfMemory => 0x07,
            ErrorCode::ItemNotFound => 0x08,
            ErrorCode::SetNotFound => 0x09,
            ErrorCode::OperationNotSupported => 0x0A,
        }
    }

    /// The code a value names, if 2.2.3.2 defines it.
    #[cfg(test)]
    pub(crate) fn from_wire(value: u32) -> Option<Self> {
        Some(match value {
            0x01 => ErrorCode::UnexpectedError,
            0x02 => ErrorCode::InvalidMessage,
            0x03 => ErrorCode::NotInitialized,
            0x04 => ErrorCode::InvalidRequest,
            0x05 => ErrorCode::InvalidStreamNumber,
            0x06 => ErrorCode::InvalidMediaType,
            0x07 => ErrorCode::OutOfMemory,
            0x08 => ErrorCode::ItemNotFound,
            0x09 => ErrorCode::SetNotFound,
            0x0A => ErrorCode::OperationNotSupported,
            _ => return None,
        })
    }

    /// Whether version 1 lacks it: "This error code is generated only by
    /// version 2 of the protocol" (2.2.3.2).
    #[cfg(test)]
    pub(crate) fn version_2_only(self) -> bool {
        matches!(
            self,
            ErrorCode::ItemNotFound | ErrorCode::SetNotFound | ErrorCode::OperationNotSupported
        )
    }
}

impl VideoFormat {
    /// Its `Format` byte (2.2.3.8.1).
    pub(crate) fn wire(self) -> u8 {
        match self {
            VideoFormat::H264 => 0x01,
            VideoFormat::Mjpg => 0x02,
            VideoFormat::Yuy2 => 0x03,
            VideoFormat::Nv12 => 0x04,
            VideoFormat::I420 => 0x05,
            VideoFormat::Rgb24 => 0x06,
            VideoFormat::Rgb32 => 0x07,
        }
    }

    /// The format a `Format` byte names, if 2.2.3.8.1 defines it.
    #[cfg(test)]
    pub(crate) fn from_wire(value: u8) -> Option<Self> {
        Some(match value {
            0x01 => VideoFormat::H264,
            0x02 => VideoFormat::Mjpg,
            0x03 => VideoFormat::Yuy2,
            0x04 => VideoFormat::Nv12,
            0x05 => VideoFormat::I420,
            0x06 => VideoFormat::Rgb24,
            0x07 => VideoFormat::Rgb32,
            _ => return None,
        })
    }
}

/// A MEDIA_TYPE_DESCRIPTION as the server wrote it (2.2.3.8.1), its
/// `Format` byte as it came: a Start Streams Request whose media type names
/// a format 2.2.3.8.1 does not define is read, and answered as asking for a
/// media type the camera does not offer (InvalidMediaType), not as a
/// malformed message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RawMediaType {
    pub(crate) format: u8,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) frame_rate_numerator: u32,
    pub(crate) frame_rate_denominator: u32,
    pub(crate) pixel_aspect_ratio_numerator: u32,
    pub(crate) pixel_aspect_ratio_denominator: u32,
    pub(crate) flags: u8,
}

impl From<&MediaType> for RawMediaType {
    fn from(m: &MediaType) -> Self {
        RawMediaType {
            format: m.format.wire(),
            width: m.width,
            height: m.height,
            frame_rate_numerator: m.frame_rate_numerator,
            frame_rate_denominator: m.frame_rate_denominator,
            pixel_aspect_ratio_numerator: m.pixel_aspect_ratio_numerator,
            pixel_aspect_ratio_denominator: m.pixel_aspect_ratio_denominator,
            flags: m.flags,
        }
    }
}

impl RawMediaType {
    /// The media type, if its format is one 2.2.3.8.1 defines.
    #[cfg(test)]
    pub(crate) fn media_type(&self) -> Option<MediaType> {
        Some(MediaType {
            format: VideoFormat::from_wire(self.format)?,
            width: self.width,
            height: self.height,
            frame_rate_numerator: self.frame_rate_numerator,
            frame_rate_denominator: self.frame_rate_denominator,
            pixel_aspect_ratio_numerator: self.pixel_aspect_ratio_numerator,
            pixel_aspect_ratio_denominator: self.pixel_aspect_ratio_denominator,
            flags: self.flags,
        })
    }

    /// Read from exactly [`MEDIA_TYPE_LEN`] bytes.
    fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != MEDIA_TYPE_LEN {
            return None;
        }
        Some(RawMediaType {
            format: *bytes.first()?,
            width: u32_at(bytes, 1)?,
            height: u32_at(bytes, 5)?,
            frame_rate_numerator: u32_at(bytes, 9)?,
            frame_rate_denominator: u32_at(bytes, 13)?,
            pixel_aspect_ratio_numerator: u32_at(bytes, 17)?,
            pixel_aspect_ratio_denominator: u32_at(bytes, 21)?,
            flags: *bytes.get(25)?,
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.push(self.format);
        for field in [
            self.width,
            self.height,
            self.frame_rate_numerator,
            self.frame_rate_denominator,
            self.pixel_aspect_ratio_numerator,
            self.pixel_aspect_ratio_denominator,
        ] {
            out.extend_from_slice(&field.to_le_bytes());
        }
        out.push(self.flags);
    }
}

/// STREAM_DESCRIPTION (2.2.3.6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StreamDescription {
    /// FrameSourceTypes: Color 0x0001, Infrared 0x0002, Custom 0x0008.
    pub(crate) frame_source_types: u16,
    /// StreamCategory: Capture 0x01.
    pub(crate) category: u8,
    /// Selected: 1 while the stream is selected to produce video, else 0.
    pub(crate) selected: u8,
    /// CanBeShared: 1 if applications can share the stream, else 0.
    pub(crate) can_be_shared: u8,
}

/// PROPERTY_DESCRIPTION (2.2.3.17.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PropertyDescription {
    /// PropertySet: CameraControl 0x01, VideoProcAmp 0x02.
    pub(crate) set: u8,
    /// PropertyId, within its set.
    pub(crate) id: u8,
    /// Capabilities: Manual 0x01, Auto 0x02.
    pub(crate) capabilities: u8,
    pub(crate) min: i32,
    pub(crate) max: i32,
    pub(crate) step: i32,
    pub(crate) default: i32,
}

/// PROPERTY_VALUE (2.2.3.19.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PropertyValue {
    /// Mode: Manual 0x01, Auto 0x02.
    pub(crate) mode: u8,
    /// Value, ignored in Auto mode (2.2.3.20).
    pub(crate) value: i32,
}

impl PropertyValue {
    fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != PROPERTY_VALUE_LEN {
            return None;
        }
        Some(PropertyValue {
            mode: *bytes.first()?,
            value: i32_at(bytes, 1)?,
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.push(self.mode);
        out.extend_from_slice(&self.value.to_le_bytes());
    }
}

/// One START_STREAM_INFO (2.2.3.11.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StartStreamInfo {
    /// StreamIndex, into the Stream List Response's array.
    pub(crate) stream: u8,
    /// The media type the stream is to produce.
    pub(crate) media_type: RawMediaType,
}

/// A message the server sends (2.2.2.2, 2.2.3.3 to 2.2.3.20). Its version
/// is the header's, read beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ServerMessage {
    /// Select Version Response (2.2.2.2): the version the server selected
    /// is its header's.
    SelectVersionResponse,
    /// Activate Device Request (2.2.3.3).
    ActivateDeviceRequest,
    /// Deactivate Device Request (2.2.3.4).
    DeactivateDeviceRequest,
    /// Stream List Request (2.2.3.5).
    StreamListRequest,
    /// Media Type List Request (2.2.3.7).
    MediaTypeListRequest { stream: u8 },
    /// Current Media Type Request (2.2.3.9).
    CurrentMediaTypeRequest { stream: u8 },
    /// Start Streams Request (2.2.3.11): 1 to 255 streams.
    StartStreamsRequest { infos: Vec<StartStreamInfo> },
    /// Stop Streams Request (2.2.3.12).
    StopStreamsRequest,
    /// Sample Request (2.2.3.13).
    SampleRequest { stream: u8 },
    /// Property List Request (2.2.3.16), version 2 alone.
    PropertyListRequest,
    /// Property Value Request (2.2.3.18), version 2 alone.
    PropertyValueRequest { set: u8, id: u8 },
    /// Set Property Value Request (2.2.3.20), version 2 alone.
    SetPropertyValueRequest {
        set: u8,
        id: u8,
        value: PropertyValue,
    },
}

impl ServerMessage {
    /// Read one message of the server's: its header's version and the
    /// message.
    pub(crate) fn read(data: &[u8]) -> Result<(u8, Self), Unread> {
        let (version, id, body) = split(data).ok_or(Unread::NoHeader)?;
        let malformed = Unread::Malformed(id);
        let message = match id {
            SELECT_VERSION_RESPONSE => empty(body, Self::SelectVersionResponse, malformed)?,
            ACTIVATE_DEVICE_REQUEST => empty(body, Self::ActivateDeviceRequest, malformed)?,
            DEACTIVATE_DEVICE_REQUEST => empty(body, Self::DeactivateDeviceRequest, malformed)?,
            STREAM_LIST_REQUEST => empty(body, Self::StreamListRequest, malformed)?,
            STOP_STREAMS_REQUEST => empty(body, Self::StopStreamsRequest, malformed)?,
            PROPERTY_LIST_REQUEST => empty(body, Self::PropertyListRequest, malformed)?,
            MEDIA_TYPE_LIST_REQUEST => Self::MediaTypeListRequest {
                stream: one_byte(body).ok_or(malformed)?,
            },
            CURRENT_MEDIA_TYPE_REQUEST => Self::CurrentMediaTypeRequest {
                stream: one_byte(body).ok_or(malformed)?,
            },
            SAMPLE_REQUEST => Self::SampleRequest {
                stream: one_byte(body).ok_or(malformed)?,
            },
            START_STREAMS_REQUEST => Self::StartStreamsRequest {
                infos: start_stream_infos(body).ok_or(malformed)?,
            },
            PROPERTY_VALUE_REQUEST => match *body {
                [set, id] => Self::PropertyValueRequest { set, id },
                _ => return Err(malformed),
            },
            SET_PROPERTY_VALUE_REQUEST => match body {
                [set, id, value @ ..] => Self::SetPropertyValueRequest {
                    set: *set,
                    id: *id,
                    value: PropertyValue::read(value).ok_or(malformed)?,
                },
                _ => return Err(malformed),
            },
            SUCCESS_RESPONSE
            | ERROR_RESPONSE
            | SELECT_VERSION_REQUEST
            | DEVICE_ADDED_NOTIFICATION
            | DEVICE_REMOVED_NOTIFICATION
            | STREAM_LIST_RESPONSE
            | MEDIA_TYPE_LIST_RESPONSE
            | CURRENT_MEDIA_TYPE_RESPONSE
            | SAMPLE_RESPONSE
            | SAMPLE_ERROR_RESPONSE
            | PROPERTY_LIST_RESPONSE
            | PROPERTY_VALUE_RESPONSE => return Err(Unread::WrongSide(id)),
            other => return Err(Unread::UnknownId(other)),
        };
        Ok((version, message))
    }

    /// Its MessageId.
    pub(crate) fn id(&self) -> u8 {
        match self {
            Self::SelectVersionResponse => SELECT_VERSION_RESPONSE,
            Self::ActivateDeviceRequest => ACTIVATE_DEVICE_REQUEST,
            Self::DeactivateDeviceRequest => DEACTIVATE_DEVICE_REQUEST,
            Self::StreamListRequest => STREAM_LIST_REQUEST,
            Self::MediaTypeListRequest { .. } => MEDIA_TYPE_LIST_REQUEST,
            Self::CurrentMediaTypeRequest { .. } => CURRENT_MEDIA_TYPE_REQUEST,
            Self::StartStreamsRequest { .. } => START_STREAMS_REQUEST,
            Self::StopStreamsRequest => STOP_STREAMS_REQUEST,
            Self::SampleRequest { .. } => SAMPLE_REQUEST,
            Self::PropertyListRequest => PROPERTY_LIST_REQUEST,
            Self::PropertyValueRequest { .. } => PROPERTY_VALUE_REQUEST,
            Self::SetPropertyValueRequest { .. } => SET_PROPERTY_VALUE_REQUEST,
        }
    }

    /// Whether version 1 lacks it: the property messages are "supported only
    /// by version 2 of the protocol" (2.2.1).
    pub(crate) fn version_2_only(&self) -> bool {
        matches!(
            self,
            Self::PropertyListRequest
                | Self::PropertyValueRequest { .. }
                | Self::SetPropertyValueRequest { .. }
        )
    }

    /// The message as the server writes it, for the tests' fixtures.
    #[cfg(test)]
    pub(crate) fn to_bytes(&self, version: u8) -> Vec<u8> {
        let mut out = vec![version, self.id()];
        match self {
            Self::SelectVersionResponse
            | Self::ActivateDeviceRequest
            | Self::DeactivateDeviceRequest
            | Self::StreamListRequest
            | Self::StopStreamsRequest
            | Self::PropertyListRequest => {}
            Self::MediaTypeListRequest { stream }
            | Self::CurrentMediaTypeRequest { stream }
            | Self::SampleRequest { stream } => out.push(*stream),
            Self::StartStreamsRequest { infos } => {
                for info in infos {
                    out.push(info.stream);
                    info.media_type.write(&mut out);
                }
            }
            Self::PropertyValueRequest { set, id } => out.extend_from_slice(&[*set, *id]),
            Self::SetPropertyValueRequest { set, id, value } => {
                out.extend_from_slice(&[*set, *id]);
                value.write(&mut out);
            }
        }
        out
    }
}

/// A message the client sends (2.2.2.1, 2.2.2.3, 2.2.2.4, and the responses
/// of 2.2.3). What it borrows (a name, a sample, a list of media types) is
/// borrowed where the hub has it, and owned where a test reads it back.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ClientMessage<'a> {
    /// Select Version Request (2.2.2.1): the client's highest version is
    /// its header's.
    SelectVersionRequest,
    /// Device Added Notification (2.2.2.3): the device's display name and
    /// its device channel's name.
    DeviceAddedNotification {
        name: Cow<'a, str>,
        channel: Cow<'a, str>,
    },
    /// Device Removed Notification (2.2.2.4).
    DeviceRemovedNotification { channel: Cow<'a, str> },
    /// Success Response (2.2.3.1).
    SuccessResponse,
    /// Error Response (2.2.3.2).
    ErrorResponse { code: ErrorCode },
    /// Stream List Response (2.2.3.6): 1 to 255 streams.
    StreamListResponse { streams: Vec<StreamDescription> },
    /// Media Type List Response (2.2.3.8): one media type or more.
    MediaTypeListResponse { media_types: Cow<'a, [MediaType]> },
    /// Current Media Type Response (2.2.3.10).
    CurrentMediaTypeResponse { media_type: MediaType },
    /// Sample Response (2.2.3.14).
    SampleResponse { stream: u8, sample: Cow<'a, [u8]> },
    /// Sample Error Response (2.2.3.15).
    SampleErrorResponse { stream: u8, code: ErrorCode },
    /// Property List Response (2.2.3.17): zero properties or more.
    PropertyListResponse {
        properties: Vec<PropertyDescription>,
    },
    /// Property Value Response (2.2.3.19).
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the answer of a camera with properties: this client lists none, and the \
                      tests write and read it"
        )
    )]
    PropertyValueResponse { value: PropertyValue },
}

impl fmt::Debug for ClientMessage<'_> {
    /// A sample by its length alone, being the person's camera picture
    /// (CLAUDE.md, Devices from this computer), and a device's display name
    /// by its length too, as nothing here logs a device's name.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SelectVersionRequest => write!(f, "SelectVersionRequest"),
            Self::DeviceAddedNotification { name, channel } => f
                .debug_struct("DeviceAddedNotification")
                .field("name_len", &name.len())
                .field("channel", channel)
                .finish(),
            Self::DeviceRemovedNotification { channel } => f
                .debug_struct("DeviceRemovedNotification")
                .field("channel", channel)
                .finish(),
            Self::SuccessResponse => write!(f, "SuccessResponse"),
            Self::ErrorResponse { code } => {
                f.debug_struct("ErrorResponse").field("code", code).finish()
            }
            Self::StreamListResponse { streams } => f
                .debug_struct("StreamListResponse")
                .field("streams", streams)
                .finish(),
            Self::MediaTypeListResponse { media_types } => f
                .debug_struct("MediaTypeListResponse")
                .field("media_types", media_types)
                .finish(),
            Self::CurrentMediaTypeResponse { media_type } => f
                .debug_struct("CurrentMediaTypeResponse")
                .field("media_type", media_type)
                .finish(),
            Self::SampleResponse { stream, sample } => f
                .debug_struct("SampleResponse")
                .field("stream", stream)
                .field("sample_len", &sample.len())
                .finish(),
            Self::SampleErrorResponse { stream, code } => f
                .debug_struct("SampleErrorResponse")
                .field("stream", stream)
                .field("code", code)
                .finish(),
            Self::PropertyListResponse { properties } => f
                .debug_struct("PropertyListResponse")
                .field("properties", properties)
                .finish(),
            Self::PropertyValueResponse { value } => f
                .debug_struct("PropertyValueResponse")
                .field("value", value)
                .finish(),
        }
    }
}

impl ClientMessage<'_> {
    /// Its body's length, what follows the header: each layout's size, or
    /// its strings with their terminators.
    fn body_len(&self) -> usize {
        match self {
            Self::SelectVersionRequest | Self::SuccessResponse => 0,
            Self::DeviceAddedNotification { name, channel } => name
                .encode_utf16()
                .count()
                .saturating_add(1)
                .saturating_mul(2)
                .saturating_add(channel.len())
                .saturating_add(1),
            Self::DeviceRemovedNotification { channel } => channel.len().saturating_add(1),
            Self::ErrorResponse { .. } => 4,
            Self::StreamListResponse { streams } => {
                streams.len().saturating_mul(STREAM_DESCRIPTION_LEN)
            }
            Self::MediaTypeListResponse { media_types } => {
                media_types.len().saturating_mul(MEDIA_TYPE_LEN)
            }
            Self::CurrentMediaTypeResponse { .. } => MEDIA_TYPE_LEN,
            Self::SampleResponse { sample, .. } => sample.len().saturating_add(1),
            Self::SampleErrorResponse { .. } => 5,
            Self::PropertyListResponse { properties } => {
                properties.len().saturating_mul(PROPERTY_DESCRIPTION_LEN)
            }
            Self::PropertyValueResponse { .. } => PROPERTY_VALUE_LEN,
        }
    }

    /// Its MessageId.
    pub(crate) fn id(&self) -> u8 {
        match self {
            Self::SelectVersionRequest => SELECT_VERSION_REQUEST,
            Self::DeviceAddedNotification { .. } => DEVICE_ADDED_NOTIFICATION,
            Self::DeviceRemovedNotification { .. } => DEVICE_REMOVED_NOTIFICATION,
            Self::SuccessResponse => SUCCESS_RESPONSE,
            Self::ErrorResponse { .. } => ERROR_RESPONSE,
            Self::StreamListResponse { .. } => STREAM_LIST_RESPONSE,
            Self::MediaTypeListResponse { .. } => MEDIA_TYPE_LIST_RESPONSE,
            Self::CurrentMediaTypeResponse { .. } => CURRENT_MEDIA_TYPE_RESPONSE,
            Self::SampleResponse { .. } => SAMPLE_RESPONSE,
            Self::SampleErrorResponse { .. } => SAMPLE_ERROR_RESPONSE,
            Self::PropertyListResponse { .. } => PROPERTY_LIST_RESPONSE,
            Self::PropertyValueResponse { .. } => PROPERTY_VALUE_RESPONSE,
        }
    }

    /// The message as the client sends it, its header carrying `version`.
    ///
    /// A Device Added or Removed Notification's names are written as they
    /// are: the hub holds a display name to no U+0000 and a channel name to
    /// ASCII before it builds one, since a U+0000 in either ends it early.
    pub(crate) fn to_bytes(&self, version: u8) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_LEN.saturating_add(self.body_len()));
        out.extend_from_slice(&[version, self.id()]);
        match self {
            Self::SelectVersionRequest | Self::SuccessResponse => {}
            Self::DeviceAddedNotification { name, channel } => {
                for unit in name.encode_utf16().chain(std::iter::once(0)) {
                    out.extend_from_slice(&unit.to_le_bytes());
                }
                out.extend_from_slice(channel.as_bytes());
                out.push(0);
            }
            Self::DeviceRemovedNotification { channel } => {
                out.extend_from_slice(channel.as_bytes());
                out.push(0);
            }
            Self::ErrorResponse { code } => out.extend_from_slice(&code.wire().to_le_bytes()),
            Self::StreamListResponse { streams } => {
                for s in streams {
                    out.extend_from_slice(&s.frame_source_types.to_le_bytes());
                    out.extend_from_slice(&[s.category, s.selected, s.can_be_shared]);
                }
            }
            Self::MediaTypeListResponse { media_types } => {
                for m in media_types.iter() {
                    RawMediaType::from(m).write(&mut out);
                }
            }
            Self::CurrentMediaTypeResponse { media_type } => {
                RawMediaType::from(media_type).write(&mut out);
            }
            Self::SampleResponse { stream, sample } => {
                out.push(*stream);
                out.extend_from_slice(sample);
            }
            Self::SampleErrorResponse { stream, code } => {
                out.push(*stream);
                out.extend_from_slice(&code.wire().to_le_bytes());
            }
            Self::PropertyListResponse { properties } => {
                for p in properties {
                    out.extend_from_slice(&[p.set, p.id, p.capabilities]);
                    for field in [p.min, p.max, p.step, p.default] {
                        out.extend_from_slice(&field.to_le_bytes());
                    }
                }
            }
            Self::PropertyValueResponse { value } => value.write(&mut out),
        }
        out
    }
}

#[cfg(test)]
impl<'a> ClientMessage<'a> {
    /// Read one message of the client's, for the tests: its header's
    /// version and the message.
    pub(crate) fn read(data: &'a [u8]) -> Result<(u8, Self), Unread> {
        let (version, id, body) = split(data).ok_or(Unread::NoHeader)?;
        let malformed = Unread::Malformed(id);
        let message = match id {
            SELECT_VERSION_REQUEST => empty(body, Self::SelectVersionRequest, malformed)?,
            SUCCESS_RESPONSE => empty(body, Self::SuccessResponse, malformed)?,
            DEVICE_ADDED_NOTIFICATION => {
                let (name, rest) = unicode_string(body).ok_or(malformed)?;
                let (channel, rest) = ansi_string(rest).ok_or(malformed)?;
                if !rest.is_empty() {
                    return Err(malformed);
                }
                Self::DeviceAddedNotification {
                    name: Cow::Owned(name),
                    channel: Cow::Borrowed(channel),
                }
            }
            DEVICE_REMOVED_NOTIFICATION => match ansi_string(body) {
                Some((channel, [])) => Self::DeviceRemovedNotification {
                    channel: Cow::Borrowed(channel),
                },
                _ => return Err(malformed),
            },
            ERROR_RESPONSE => Self::ErrorResponse {
                code: error_code(body).ok_or(malformed)?,
            },
            STREAM_LIST_RESPONSE => {
                let (streams, rest) = body.as_chunks::<STREAM_DESCRIPTION_LEN>();
                if !rest.is_empty() || streams.is_empty() || streams.len() > MAX_STREAMS {
                    return Err(malformed);
                }
                let streams = streams
                    .iter()
                    .map(
                        |&[lo, hi, category, selected, can_be_shared]| StreamDescription {
                            frame_source_types: u16::from_le_bytes([lo, hi]),
                            category,
                            selected,
                            can_be_shared,
                        },
                    )
                    .collect();
                Self::StreamListResponse { streams }
            }
            MEDIA_TYPE_LIST_RESPONSE => {
                let (media_types, rest) = body.as_chunks::<MEDIA_TYPE_LEN>();
                if !rest.is_empty() || media_types.is_empty() {
                    return Err(malformed);
                }
                let media_types = media_types
                    .iter()
                    .map(|m| RawMediaType::read(m).and_then(|raw| raw.media_type()))
                    .collect::<Option<Vec<_>>>()
                    .ok_or(malformed)?;
                Self::MediaTypeListResponse {
                    media_types: Cow::Owned(media_types),
                }
            }
            CURRENT_MEDIA_TYPE_RESPONSE => Self::CurrentMediaTypeResponse {
                media_type: RawMediaType::read(body)
                    .and_then(|raw| raw.media_type())
                    .ok_or(malformed)?,
            },
            SAMPLE_RESPONSE => match body.split_first() {
                Some((&stream, sample)) => Self::SampleResponse {
                    stream,
                    sample: Cow::Borrowed(sample),
                },
                None => return Err(malformed),
            },
            SAMPLE_ERROR_RESPONSE => match body.split_first() {
                Some((&stream, code)) => Self::SampleErrorResponse {
                    stream,
                    code: error_code(code).ok_or(malformed)?,
                },
                None => return Err(malformed),
            },
            PROPERTY_LIST_RESPONSE => {
                let (properties, rest) = body.as_chunks::<PROPERTY_DESCRIPTION_LEN>();
                if !rest.is_empty() {
                    return Err(malformed);
                }
                let properties = properties
                    .iter()
                    .map(|p| {
                        Some(PropertyDescription {
                            set: p[0],
                            id: p[1],
                            capabilities: p[2],
                            min: i32_at(p, 3)?,
                            max: i32_at(p, 7)?,
                            step: i32_at(p, 11)?,
                            default: i32_at(p, 15)?,
                        })
                    })
                    .collect::<Option<Vec<_>>>()
                    .ok_or(malformed)?;
                Self::PropertyListResponse { properties }
            }
            PROPERTY_VALUE_RESPONSE => Self::PropertyValueResponse {
                value: PropertyValue::read(body).ok_or(malformed)?,
            },
            SELECT_VERSION_RESPONSE
            | ACTIVATE_DEVICE_REQUEST
            | DEACTIVATE_DEVICE_REQUEST
            | STREAM_LIST_REQUEST
            | MEDIA_TYPE_LIST_REQUEST
            | CURRENT_MEDIA_TYPE_REQUEST
            | START_STREAMS_REQUEST
            | STOP_STREAMS_REQUEST
            | SAMPLE_REQUEST
            | PROPERTY_LIST_REQUEST
            | PROPERTY_VALUE_REQUEST
            | SET_PROPERTY_VALUE_REQUEST => return Err(Unread::WrongSide(id)),
            other => return Err(Unread::UnknownId(other)),
        };
        Ok((version, message))
    }
}

/// A message's header and body: its Version, its MessageId, and the rest.
pub(crate) fn split(data: &[u8]) -> Option<(u8, u8, &[u8])> {
    match data {
        [version, id, body @ ..] => Some((*version, *id, body)),
        _ => None,
    }
}

/// `message`, for a body that is to be empty.
fn empty<T>(body: &[u8], message: T, malformed: Unread) -> Result<T, Unread> {
    if body.is_empty() {
        Ok(message)
    } else {
        Err(malformed)
    }
}

/// The one byte a body of one byte is.
fn one_byte(body: &[u8]) -> Option<u8> {
    match *body {
        [byte] => Some(byte),
        _ => None,
    }
}

/// The START_STREAM_INFO array of a Start Streams Request: the body's
/// length over 27, which is to be whole and 1 to 255 (2.2.3.11, 3.2.5.12).
fn start_stream_infos(body: &[u8]) -> Option<Vec<StartStreamInfo>> {
    let (infos, rest) = body.as_chunks::<START_STREAM_INFO_LEN>();
    if !rest.is_empty() || infos.is_empty() || infos.len() > MAX_STREAMS {
        return None;
    }
    infos
        .iter()
        .map(|info| {
            let (&stream, media_type) = info.split_first()?;
            Some(StartStreamInfo {
                stream,
                media_type: RawMediaType::read(media_type)?,
            })
        })
        .collect()
}

#[cfg(test)]
fn error_code(body: &[u8]) -> Option<ErrorCode> {
    if body.len() != 4 {
        return None;
    }
    ErrorCode::from_wire(u32_at(body, 0)?)
}

/// A null-terminated string of UTF-16 code units at the start of `bytes`,
/// and what follows its terminator.
#[cfg(test)]
fn unicode_string(bytes: &[u8]) -> Option<(String, &[u8])> {
    let mut units = Vec::new();
    let mut rest = bytes;
    loop {
        let (unit, after) = match rest {
            [lo, hi, after @ ..] => (u16::from_le_bytes([*lo, *hi]), after),
            _ => return None,
        };
        rest = after;
        if unit == 0 {
            return Some((String::from_utf16(&units).ok()?, rest));
        }
        units.push(unit);
    }
}

/// A null-terminated string of ASCII characters at the start of `bytes`, and
/// what follows its terminator: every channel name this client writes is
/// ASCII, which ANSI's code pages all spell alike.
#[cfg(test)]
fn ansi_string(bytes: &[u8]) -> Option<(&str, &[u8])> {
    let end = bytes.iter().position(|&b| b == 0)?;
    let (text, rest) = bytes.split_at(end);
    if !text.is_ascii() {
        return None;
    }
    Some((std::str::from_utf8(text).ok()?, rest.get(1..)?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let b = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(b.try_into().ok()?))
}

fn i32_at(bytes: &[u8], at: usize) -> Option<i32> {
    let b = bytes.get(at..at.checked_add(4)?)?;
    Some(i32::from_le_bytes(b.try_into().ok()?))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use proptest::prelude::*;

    // The annotated dumps of MS-RDPECAM section 4, byte for byte.

    /// 4.1.1, Select Version Request.
    pub(crate) const SELECT_VERSION_REQUEST_4_1_1: [u8; 2] = [0x02, 0x03];
    /// 4.1.2, Select Version Response.
    pub(crate) const SELECT_VERSION_RESPONSE_4_1_2: [u8; 2] = [0x02, 0x04];
    /// 4.2.1, Device Added Notification: "Mock Camera 1" on
    /// "RDCamera_Device_0". The annotation names the channel
    /// "Camera_Device_0"; the bytes say "RDCamera_Device_0", and the bytes
    /// are taken.
    #[rustfmt::skip]
    pub(crate) const DEVICE_ADDED_4_2_1: [u8; 48] = [
        0x02, 0x05, 0x4d, 0x00, 0x6f, 0x00, 0x63, 0x00, 0x6b, 0x00, 0x20, 0x00, 0x43, 0x00, 0x61, 0x00,
        0x6d, 0x00, 0x65, 0x00, 0x72, 0x00, 0x61, 0x00, 0x20, 0x00, 0x31, 0x00, 0x00, 0x00, 0x52, 0x44,
        0x43, 0x61, 0x6d, 0x65, 0x72, 0x61, 0x5f, 0x44, 0x65, 0x76, 0x69, 0x63, 0x65, 0x5f, 0x30, 0x00,
    ];
    /// 4.3.1, Device Removed Notification of "RDCamera_Device_1".
    #[rustfmt::skip]
    pub(crate) const DEVICE_REMOVED_4_3_1: [u8; 20] = [
        0x02, 0x06, 0x52, 0x44, 0x43, 0x61, 0x6d, 0x65, 0x72, 0x61, 0x5f, 0x44, 0x65, 0x76, 0x69, 0x63,
        0x65, 0x5f, 0x31, 0x00,
    ];
    /// 4.4.1, Activate Device Request.
    pub(crate) const ACTIVATE_4_4_1: [u8; 2] = [0x02, 0x07];
    /// 4.4.2, Success Response.
    pub(crate) const SUCCESS_4_4_2: [u8; 2] = [0x02, 0x01];
    /// 4.4.3, Stream List Request.
    pub(crate) const STREAM_LIST_REQUEST_4_4_3: [u8; 2] = [0x02, 0x09];
    /// 4.4.4, Stream List Response: two colour capture streams, the first
    /// selected, both shareable.
    pub(crate) const STREAM_LIST_RESPONSE_4_4_4: [u8; 12] = [
        0x02, 0x0a, 0x01, 0x00, 0x01, 0x01, 0x01, 0x01, 0x00, 0x01, 0x00, 0x01,
    ];
    /// 4.4.5, Media Type List Request for stream 0.
    pub(crate) const MEDIA_TYPE_LIST_REQUEST_4_4_5: [u8; 3] = [0x02, 0x0b, 0x00];
    /// 4.4.6, Media Type List Response: H.264 at 640 x 480, 800 x 600,
    /// 1280 x 720 and 1920 x 1080, 30 frames a second, square pixels,
    /// DecodingRequired.
    #[rustfmt::skip]
    pub(crate) const MEDIA_TYPE_LIST_RESPONSE_4_4_6: [u8; 106] = [
        0x02, 0x0c, 0x01, 0x80, 0x02, 0x00, 0x00, 0xe0, 0x01, 0x00, 0x00, 0x1e, 0x00, 0x00, 0x00, 0x01,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x01, 0x20, 0x03, 0x00,
        0x00, 0x58, 0x02, 0x00, 0x00, 0x1e, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
        0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x05, 0x00, 0x00, 0xd0, 0x02, 0x00, 0x00, 0x1e,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
        0x01, 0x80, 0x07, 0x00, 0x00, 0x38, 0x04, 0x00, 0x00, 0x1e, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
        0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
    ];
    /// 4.4.7, Current Media Type Request for stream 0.
    pub(crate) const CURRENT_MEDIA_TYPE_REQUEST_4_4_7: [u8; 3] = [0x02, 0x0d, 0x00];
    /// 4.4.8, Current Media Type Response: 4.4.6's last media type.
    #[rustfmt::skip]
    pub(crate) const CURRENT_MEDIA_TYPE_RESPONSE_4_4_8: [u8; 28] = [
        0x02, 0x0e, 0x01, 0x80, 0x07, 0x00, 0x00, 0x38, 0x04, 0x00, 0x00, 0x1e, 0x00, 0x00, 0x00, 0x01,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
    ];
    /// 4.4.9, Deactivate Device Request.
    pub(crate) const DEACTIVATE_4_4_9: [u8; 2] = [0x02, 0x08];
    /// 4.5.1, Start Streams Request: stream 0 in 4.4.6's last media type.
    #[rustfmt::skip]
    pub(crate) const START_STREAMS_4_5_1: [u8; 29] = [
        0x02, 0x0f, 0x00, 0x01, 0x80, 0x07, 0x00, 0x00, 0x38, 0x04, 0x00, 0x00, 0x1e, 0x00, 0x00, 0x00,
        0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
    ];
    /// 4.5.2, Sample Request for stream 0.
    pub(crate) const SAMPLE_REQUEST_4_5_2: [u8; 3] = [0x02, 0x11, 0x00];
    /// 4.5.3, Sample Response of stream 0: the specification's own H.264
    /// sample, an access unit delimiter and a slice.
    #[rustfmt::skip]
    pub(crate) const SAMPLE_RESPONSE_4_5_3: [u8; 272] = [
        0x02, 0x12, 0x00, 0x00, 0x00, 0x00, 0x01, 0x09, 0x30, 0x00, 0x00, 0x00, 0x01, 0x61, 0xe0, 0x42,
        0x2f, 0xff, 0x47, 0x0f, 0x5e, 0x50, 0x09, 0x95, 0xe0, 0x06, 0xe4, 0xd1, 0x78, 0x7c, 0x3c, 0xc1,
        0x67, 0xe4, 0x99, 0x90, 0x2f, 0x8a, 0x62, 0xb9, 0xca, 0x08, 0xb4, 0x9f, 0xdb, 0x91, 0xb7, 0x01,
        0xe1, 0x78, 0x71, 0x2b, 0xf6, 0xf2, 0x77, 0x6d, 0x4f, 0x08, 0x05, 0xbc, 0xf6, 0x0e, 0x59, 0x5d,
        0xf7, 0xdb, 0x7d, 0x91, 0x93, 0xd3, 0x94, 0x03, 0x5d, 0x73, 0x13, 0xbb, 0x8e, 0xd2, 0xdd, 0xb3,
        0x04, 0x65, 0x6d, 0xaa, 0x65, 0x80, 0x77, 0x39, 0x95, 0x6a, 0xc7, 0xf9, 0x46, 0x0e, 0xe0, 0x78,
        0xc4, 0x44, 0xe0, 0x25, 0xf3, 0xe7, 0x74, 0x21, 0x3a, 0xb3, 0x26, 0x6d, 0x52, 0xa8, 0x02, 0x4d,
        0xda, 0x8d, 0xfa, 0xd7, 0xc9, 0x69, 0x32, 0x4b, 0x95, 0x46, 0x3d, 0x1a, 0xa2, 0x74, 0xf0, 0x98,
        0x11, 0x2c, 0x08, 0x96, 0xd4, 0xf0, 0x80, 0x45, 0xba, 0x8d, 0xb4, 0xd5, 0x50, 0x69, 0x33, 0x95,
        0x46, 0x3d, 0x1a, 0xa2, 0x74, 0xf0, 0x98, 0x11, 0x2c, 0x08, 0x96, 0xd4, 0xf0, 0x80, 0x45, 0xba,
        0x0a, 0x1f, 0xad, 0x45, 0x65, 0x4c, 0x62, 0xf8, 0x7f, 0x6e, 0x82, 0x78, 0xd8, 0x78, 0xe1, 0x08,
        0x4e, 0xac, 0xc9, 0x9b, 0x54, 0xaa, 0x00, 0x93, 0x74, 0x08, 0x6e, 0x11, 0x33, 0xa3, 0x18, 0xbe,
        0x1f, 0xdb, 0xa0, 0x9e, 0x36, 0x1e, 0x38, 0x42, 0x13, 0xab, 0x31, 0xd1, 0x81, 0x7b, 0x03, 0x1e,
        0x6d, 0xaa, 0x65, 0x80, 0x5b, 0x1c, 0x6e, 0x33, 0x0c, 0x9a, 0xce, 0xb5, 0x4f, 0x78, 0x14, 0x96,
        0xb4, 0xb4, 0xb4, 0x69, 0x6a, 0x8c, 0xce, 0xc5, 0xa7, 0x53, 0x54, 0xa3, 0xed, 0xa9, 0xe1, 0x00,
        0x8b, 0x6e, 0xda, 0x34, 0xaf, 0xff, 0xfc, 0x2c, 0xdf, 0x5c, 0x88, 0x2b, 0xbe, 0xa1, 0xdf, 0x97,
        0xe8, 0x4e, 0xac, 0xc7, 0x2d, 0x51, 0x6d, 0xc8, 0xb0, 0x7c, 0xdb, 0x6a, 0x99, 0x60, 0x15, 0xb0,
    ];
    /// 4.5.4, Stop Streams Request.
    pub(crate) const STOP_STREAMS_4_5_4: [u8; 2] = [0x02, 0x10];
    /// 4.6.1, Property List Request.
    pub(crate) const PROPERTY_LIST_REQUEST_4_6_1: [u8; 2] = [0x02, 0x14];
    /// 4.6.2, Property List Response: CameraControl's Focus, manual and
    /// automatic, 0 to 250 in steps of 5; VideoProcAmp's Brightness, manual,
    /// 0 to 255, default 128.
    #[rustfmt::skip]
    pub(crate) const PROPERTY_LIST_RESPONSE_4_6_2: [u8; 40] = [
        0x02, 0x15, 0x01, 0x02, 0x03, 0x00, 0x00, 0x00, 0x00, 0xfa, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0xff, 0x00, 0x00, 0x00,
        0x01, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00,
    ];
    /// 4.6.3, Property Value Request for VideoProcAmp's Brightness.
    pub(crate) const PROPERTY_VALUE_REQUEST_4_6_3: [u8; 4] = [0x02, 0x16, 0x02, 0x02];
    /// 4.6.4, Property Value Response: manual, 100.
    pub(crate) const PROPERTY_VALUE_RESPONSE_4_6_4: [u8; 7] =
        [0x02, 0x17, 0x01, 0x64, 0x00, 0x00, 0x00];
    /// 4.7.1, Set Property Value Request: Brightness, manual, 100.
    pub(crate) const SET_PROPERTY_VALUE_4_7_1: [u8; 9] =
        [0x02, 0x18, 0x02, 0x02, 0x01, 0x64, 0x00, 0x00, 0x00];
    /// 4.8, Error Response: NotInitialized.
    pub(crate) const ERROR_RESPONSE_4_8: [u8; 6] = [0x02, 0x02, 0x03, 0x00, 0x00, 0x00];

    /// 4.4.6's media types, the last of which 4.4.8 and 4.5.1 name.
    pub(crate) fn spec_media_types() -> Vec<MediaType> {
        [(640, 480), (800, 600), (1280, 720), (1920, 1080)]
            .into_iter()
            .map(|(width, height)| MediaType {
                format: VideoFormat::H264,
                width,
                height,
                frame_rate_numerator: 30,
                frame_rate_denominator: 1,
                pixel_aspect_ratio_numerator: 1,
                pixel_aspect_ratio_denominator: 1,
                flags: 0x01,
            })
            .collect()
    }

    fn read_server(bytes: &[u8]) -> ServerMessage {
        let (version, message) = ServerMessage::read(bytes).expect("a message the server sends");
        assert_eq!(version, 2, "every dump is of version 2");
        assert_eq!(
            message.to_bytes(version),
            bytes,
            "written back byte for byte"
        );
        message
    }

    fn written(message: &ClientMessage<'_>, bytes: &[u8]) {
        assert_eq!(message.to_bytes(2), bytes, "{message:?}");
        assert_eq!(
            ClientMessage::read(bytes),
            Ok((2, message.clone())),
            "read back to the same message"
        );
    }

    #[test]
    fn the_servers_messages_of_section_4_are_read_and_written_back() {
        let last = RawMediaType::from(&spec_media_types()[3]);
        for (bytes, expected) in [
            (
                &SELECT_VERSION_RESPONSE_4_1_2[..],
                ServerMessage::SelectVersionResponse,
            ),
            (&ACTIVATE_4_4_1[..], ServerMessage::ActivateDeviceRequest),
            (
                &STREAM_LIST_REQUEST_4_4_3[..],
                ServerMessage::StreamListRequest,
            ),
            (
                &MEDIA_TYPE_LIST_REQUEST_4_4_5[..],
                ServerMessage::MediaTypeListRequest { stream: 0 },
            ),
            (
                &CURRENT_MEDIA_TYPE_REQUEST_4_4_7[..],
                ServerMessage::CurrentMediaTypeRequest { stream: 0 },
            ),
            (
                &DEACTIVATE_4_4_9[..],
                ServerMessage::DeactivateDeviceRequest,
            ),
            (
                &START_STREAMS_4_5_1[..],
                ServerMessage::StartStreamsRequest {
                    infos: vec![StartStreamInfo {
                        stream: 0,
                        media_type: last,
                    }],
                },
            ),
            (
                &SAMPLE_REQUEST_4_5_2[..],
                ServerMessage::SampleRequest { stream: 0 },
            ),
            (&STOP_STREAMS_4_5_4[..], ServerMessage::StopStreamsRequest),
            (
                &PROPERTY_LIST_REQUEST_4_6_1[..],
                ServerMessage::PropertyListRequest,
            ),
            (
                &PROPERTY_VALUE_REQUEST_4_6_3[..],
                ServerMessage::PropertyValueRequest { set: 2, id: 2 },
            ),
            (
                &SET_PROPERTY_VALUE_4_7_1[..],
                ServerMessage::SetPropertyValueRequest {
                    set: 2,
                    id: 2,
                    value: PropertyValue {
                        mode: 1,
                        value: 100,
                    },
                },
            ),
        ] {
            assert_eq!(read_server(bytes), expected, "{bytes:02x?}");
        }
    }

    #[test]
    fn the_clients_messages_of_section_4_are_written_and_read_back() {
        written(
            &ClientMessage::SelectVersionRequest,
            &SELECT_VERSION_REQUEST_4_1_1,
        );
        written(
            &ClientMessage::DeviceAddedNotification {
                name: "Mock Camera 1".into(),
                channel: "RDCamera_Device_0".into(),
            },
            &DEVICE_ADDED_4_2_1,
        );
        written(
            &ClientMessage::DeviceRemovedNotification {
                channel: "RDCamera_Device_1".into(),
            },
            &DEVICE_REMOVED_4_3_1,
        );
        written(&ClientMessage::SuccessResponse, &SUCCESS_4_4_2);
        let colour = StreamDescription {
            frame_source_types: FRAME_SOURCE_COLOR,
            category: CATEGORY_CAPTURE,
            selected: 1,
            can_be_shared: 1,
        };
        written(
            &ClientMessage::StreamListResponse {
                streams: vec![
                    colour,
                    StreamDescription {
                        selected: 0,
                        ..colour
                    },
                ],
            },
            &STREAM_LIST_RESPONSE_4_4_4,
        );
        written(
            &ClientMessage::MediaTypeListResponse {
                media_types: spec_media_types().into(),
            },
            &MEDIA_TYPE_LIST_RESPONSE_4_4_6,
        );
        written(
            &ClientMessage::CurrentMediaTypeResponse {
                media_type: spec_media_types()[3],
            },
            &CURRENT_MEDIA_TYPE_RESPONSE_4_4_8,
        );
        written(
            &ClientMessage::SampleResponse {
                stream: 0,
                sample: SAMPLE_RESPONSE_4_5_3[3..].into(),
            },
            &SAMPLE_RESPONSE_4_5_3,
        );
        written(
            &ClientMessage::PropertyListResponse {
                properties: vec![
                    PropertyDescription {
                        set: PROPERTY_SET_CAMERA_CONTROL,
                        id: 2,
                        capabilities: 3,
                        min: 0,
                        max: 250,
                        step: 5,
                        default: 0,
                    },
                    PropertyDescription {
                        set: PROPERTY_SET_VIDEO_PROC_AMP,
                        id: 2,
                        capabilities: 1,
                        min: 0,
                        max: 255,
                        step: 1,
                        default: 128,
                    },
                ],
            },
            &PROPERTY_LIST_RESPONSE_4_6_2,
        );
        written(
            &ClientMessage::PropertyValueResponse {
                value: PropertyValue {
                    mode: 1,
                    value: 100,
                },
            },
            &PROPERTY_VALUE_RESPONSE_4_6_4,
        );
        written(
            &ClientMessage::ErrorResponse {
                code: ErrorCode::NotInitialized,
            },
            &ERROR_RESPONSE_4_8,
        );
    }

    /// Section 4 shows no Sample Error Response; 2.2.3.15's layout is the
    /// header, StreamIndex and a four-byte ErrorCode.
    #[test]
    fn a_sample_error_response_is_its_layout() {
        written(
            &ClientMessage::SampleErrorResponse {
                stream: 7,
                code: ErrorCode::InvalidStreamNumber,
            },
            &[0x02, 0x13, 0x07, 0x05, 0x00, 0x00, 0x00],
        );
        // An empty property list is the header alone.
        written(
            &ClientMessage::PropertyListResponse {
                properties: Vec::new(),
            },
            &[0x02, 0x15],
        );
    }

    #[test]
    fn every_error_code_has_its_value() {
        for value in 1..=10u32 {
            let code = ErrorCode::from_wire(value).expect("2.2.3.2 defines 1 to 10");
            assert_eq!(code.wire(), value);
            assert_eq!(code.version_2_only(), value >= 8, "{code:?}");
        }
        assert_eq!(ErrorCode::from_wire(0), None);
        assert_eq!(ErrorCode::from_wire(11), None);
    }

    #[test]
    fn every_video_format_has_its_byte() {
        for value in 1..=7u8 {
            let format = VideoFormat::from_wire(value).expect("2.2.3.8.1 defines 1 to 7");
            assert_eq!(format.wire(), value);
        }
        assert_eq!(VideoFormat::from_wire(0), None);
        assert_eq!(VideoFormat::from_wire(8), None);
    }

    #[test]
    fn a_message_whose_length_its_layout_does_not_give_is_malformed() {
        assert_eq!(ServerMessage::read(&[]), Err(Unread::NoHeader));
        assert_eq!(ServerMessage::read(&[0x02]), Err(Unread::NoHeader));
        // Each fixed-size message a byte long and a byte short.
        for fixture in [
            &SELECT_VERSION_RESPONSE_4_1_2[..],
            &ACTIVATE_4_4_1[..],
            &STREAM_LIST_REQUEST_4_4_3[..],
            &MEDIA_TYPE_LIST_REQUEST_4_4_5[..],
            &CURRENT_MEDIA_TYPE_REQUEST_4_4_7[..],
            &DEACTIVATE_4_4_9[..],
            &SAMPLE_REQUEST_4_5_2[..],
            &STOP_STREAMS_4_5_4[..],
            &PROPERTY_LIST_REQUEST_4_6_1[..],
            &PROPERTY_VALUE_REQUEST_4_6_3[..],
            &SET_PROPERTY_VALUE_4_7_1[..],
        ] {
            let id = fixture[1];
            let mut long = fixture.to_vec();
            long.push(0);
            assert_eq!(ServerMessage::read(&long), Err(Unread::Malformed(id)));
            if fixture.len() > HEADER_LEN {
                let short = &fixture[..fixture.len() - 1];
                assert_eq!(ServerMessage::read(short), Err(Unread::Malformed(id)));
            }
        }
        // A Start Streams Request of no stream, of a stream and a part, and
        // of 256 streams.
        assert_eq!(
            ServerMessage::read(&[0x02, START_STREAMS_REQUEST]),
            Err(Unread::Malformed(START_STREAMS_REQUEST))
        );
        let mut and_a_part = START_STREAMS_4_5_1.to_vec();
        and_a_part.extend_from_slice(&START_STREAMS_4_5_1[2..10]);
        assert_eq!(
            ServerMessage::read(&and_a_part),
            Err(Unread::Malformed(START_STREAMS_REQUEST))
        );
        let mut many = vec![0x02, START_STREAMS_REQUEST];
        for _ in 0..=MAX_STREAMS {
            many.extend_from_slice(&START_STREAMS_4_5_1[2..]);
        }
        assert_eq!(
            ServerMessage::read(&many),
            Err(Unread::Malformed(START_STREAMS_REQUEST))
        );
        many.truncate(HEADER_LEN + MAX_STREAMS * START_STREAM_INFO_LEN);
        assert!(
            ServerMessage::read(&many).is_ok(),
            "255 streams are allowed"
        );
    }

    #[test]
    fn the_clients_ids_and_undefined_ids_are_not_the_servers_messages() {
        for id in [
            SUCCESS_RESPONSE,
            ERROR_RESPONSE,
            SELECT_VERSION_REQUEST,
            DEVICE_ADDED_NOTIFICATION,
            DEVICE_REMOVED_NOTIFICATION,
            STREAM_LIST_RESPONSE,
            MEDIA_TYPE_LIST_RESPONSE,
            CURRENT_MEDIA_TYPE_RESPONSE,
            SAMPLE_RESPONSE,
            SAMPLE_ERROR_RESPONSE,
            PROPERTY_LIST_RESPONSE,
            PROPERTY_VALUE_RESPONSE,
        ] {
            assert_eq!(ServerMessage::read(&[0x02, id]), Err(Unread::WrongSide(id)));
        }
        for id in [0x00, 0x19, 0x7f, 0xff] {
            assert_eq!(ServerMessage::read(&[0x02, id]), Err(Unread::UnknownId(id)));
            assert_eq!(ClientMessage::read(&[0x02, id]), Err(Unread::UnknownId(id)));
        }
        assert_eq!(
            ClientMessage::read(&SAMPLE_REQUEST_4_5_2),
            Err(Unread::WrongSide(SAMPLE_REQUEST))
        );
    }

    /// A media type of a format 2.2.3.8.1 does not define is read as it
    /// came, so the hub can answer it as one the camera does not offer.
    #[test]
    fn a_start_streams_request_of_an_undefined_format_is_read() {
        let mut bytes = START_STREAMS_4_5_1;
        bytes[3] = 0x09;
        let (_, message) = ServerMessage::read(&bytes).unwrap();
        let ServerMessage::StartStreamsRequest { infos } = message else {
            panic!("{message:?}");
        };
        assert_eq!(infos[0].media_type.format, 0x09);
        assert_eq!(infos[0].media_type.media_type(), None);
    }

    #[test]
    fn a_sample_is_printed_by_its_length() {
        let message = ClientMessage::SampleResponse {
            stream: 0,
            sample: b"MARKERsample".as_slice().into(),
        };
        let printed = format!("{message:?}");
        assert!(printed.contains("sample_len: 12"), "{printed}");
        for form in crate::testing::marker_forms("MARKERsample") {
            assert!(!printed.contains(&form), "{printed} holds {form:?}");
        }
        let named = ClientMessage::DeviceAddedNotification {
            name: "MARKERcamera".into(),
            channel: "RDCamera_Device_1".into(),
        };
        assert!(!format!("{named:?}").contains("MARKERcamera"));
    }

    // ── strategies ───────────────────────────────────────────────────────

    pub(crate) fn video_format() -> impl Strategy<Value = VideoFormat> {
        (1u8..=7).prop_map(|b| VideoFormat::from_wire(b).unwrap())
    }

    pub(crate) fn media_type() -> impl Strategy<Value = MediaType> {
        (video_format(), any::<[u32; 6]>(), any::<u8>()).prop_map(|(format, f, flags)| MediaType {
            format,
            width: f[0],
            height: f[1],
            frame_rate_numerator: f[2],
            frame_rate_denominator: f[3],
            pixel_aspect_ratio_numerator: f[4],
            pixel_aspect_ratio_denominator: f[5],
            flags,
        })
    }

    fn raw_media_type() -> impl Strategy<Value = RawMediaType> {
        (any::<u8>(), any::<[u32; 6]>(), any::<u8>()).prop_map(|(format, f, flags)| RawMediaType {
            format,
            width: f[0],
            height: f[1],
            frame_rate_numerator: f[2],
            frame_rate_denominator: f[3],
            pixel_aspect_ratio_numerator: f[4],
            pixel_aspect_ratio_denominator: f[5],
            flags,
        })
    }

    fn property_value() -> impl Strategy<Value = PropertyValue> {
        (any::<u8>(), any::<i32>()).prop_map(|(mode, value)| PropertyValue { mode, value })
    }

    pub(crate) fn server_message() -> impl Strategy<Value = ServerMessage> {
        prop_oneof![
            Just(ServerMessage::SelectVersionResponse),
            Just(ServerMessage::ActivateDeviceRequest),
            Just(ServerMessage::DeactivateDeviceRequest),
            Just(ServerMessage::StreamListRequest),
            any::<u8>().prop_map(|stream| ServerMessage::MediaTypeListRequest { stream }),
            any::<u8>().prop_map(|stream| ServerMessage::CurrentMediaTypeRequest { stream }),
            proptest::collection::vec(
                (any::<u8>(), raw_media_type())
                    .prop_map(|(stream, media_type)| StartStreamInfo { stream, media_type }),
                1..=4
            )
            .prop_map(|infos| ServerMessage::StartStreamsRequest { infos }),
            Just(ServerMessage::StopStreamsRequest),
            any::<u8>().prop_map(|stream| ServerMessage::SampleRequest { stream }),
            Just(ServerMessage::PropertyListRequest),
            (any::<u8>(), any::<u8>())
                .prop_map(|(set, id)| ServerMessage::PropertyValueRequest { set, id }),
            (any::<u8>(), any::<u8>(), property_value()).prop_map(|(set, id, value)| {
                ServerMessage::SetPropertyValueRequest { set, id, value }
            }),
        ]
    }

    fn error_code_strategy() -> impl Strategy<Value = ErrorCode> {
        (1u32..=10).prop_map(|v| ErrorCode::from_wire(v).unwrap())
    }

    fn client_message() -> impl Strategy<Value = ClientMessage<'static>> {
        let stream_description = (any::<u16>(), any::<u8>(), any::<u8>(), any::<u8>()).prop_map(
            |(frame_source_types, category, selected, can_be_shared)| StreamDescription {
                frame_source_types,
                category,
                selected,
                can_be_shared,
            },
        );
        let property =
            (any::<[u8; 3]>(), any::<[i32; 4]>()).prop_map(|(b, v)| PropertyDescription {
                set: b[0],
                id: b[1],
                capabilities: b[2],
                min: v[0],
                max: v[1],
                step: v[2],
                default: v[3],
            });
        prop_oneof![
            Just(ClientMessage::SelectVersionRequest),
            ("[^\u{0}]{0,40}", "[!-~]{1,40}").prop_map(|(name, channel)| {
                ClientMessage::DeviceAddedNotification {
                    name: name.into(),
                    channel: channel.into(),
                }
            }),
            "[!-~]{0,40}".prop_map(|channel| ClientMessage::DeviceRemovedNotification {
                channel: channel.into()
            }),
            Just(ClientMessage::SuccessResponse),
            error_code_strategy().prop_map(|code| ClientMessage::ErrorResponse { code }),
            proptest::collection::vec(stream_description, 1..=8)
                .prop_map(|streams| ClientMessage::StreamListResponse { streams }),
            proptest::collection::vec(media_type(), 1..=8).prop_map(|m| {
                ClientMessage::MediaTypeListResponse {
                    media_types: m.into(),
                }
            }),
            media_type()
                .prop_map(|media_type| ClientMessage::CurrentMediaTypeResponse { media_type }),
            (any::<u8>(), proptest::collection::vec(any::<u8>(), 0..64)).prop_map(
                |(stream, sample)| ClientMessage::SampleResponse {
                    stream,
                    sample: sample.into(),
                }
            ),
            (any::<u8>(), error_code_strategy())
                .prop_map(|(stream, code)| ClientMessage::SampleErrorResponse { stream, code }),
            proptest::collection::vec(property, 0..=4)
                .prop_map(|properties| ClientMessage::PropertyListResponse { properties }),
            property_value().prop_map(|value| ClientMessage::PropertyValueResponse { value }),
        ]
    }

    proptest! {
        /// Arbitrary bytes are read as a message or refused, never a
        /// panic; a message read holds no more than its bytes can say.
        #[test]
        fn any_bytes_are_read_or_refused_by_both_readers(
            bytes in proptest::collection::vec(any::<u8>(), 0..2048),
            id in 0u8..0x1a,
            version in any::<u8>(),
            defined in any::<bool>(),
        ) {
            let mut bytes = bytes;
            if defined && bytes.len() >= HEADER_LEN {
                bytes[0] = version;
                bytes[1] = id;
            }
            if let Ok((read_version, message)) = ServerMessage::read(&bytes) {
                prop_assert_eq!(read_version, bytes[0]);
                prop_assert_eq!(message.to_bytes(read_version), bytes.clone());
                if let ServerMessage::StartStreamsRequest { infos } = &message {
                    prop_assert!(!infos.is_empty() && infos.len() <= MAX_STREAMS);
                }
            }
            if let Ok((read_version, message)) = ClientMessage::read(&bytes) {
                prop_assert_eq!(read_version, bytes[0]);
                prop_assert_eq!(message.to_bytes(read_version), bytes.clone());
            }
        }

        /// Every message of the server's is read back to itself.
        #[test]
        fn the_servers_messages_round_trip(message in server_message(), version in any::<u8>()) {
            let bytes = message.to_bytes(version);
            prop_assert_eq!(ServerMessage::read(&bytes), Ok((version, message)));
        }

        /// Every message of the client's is read back to itself.
        #[test]
        fn the_clients_messages_round_trip(message in client_message(), version in any::<u8>()) {
            let bytes = message.to_bytes(version);
            prop_assert_eq!(ClientMessage::read(&bytes), Ok((version, message)));
        }
    }
}
