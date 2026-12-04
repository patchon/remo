//! The camera hub's tests: each request and its answer, gnome-remote-desktop's
//! whole sequence, the bounds, what a camera carries kept out of every line,
//! and any sequence of the server's and the frontend's.

use super::pdu::tests::*;
use super::pdu::{PropertyValue, StartStreamInfo};
use super::*;
use proptest::prelude::*;

const ENUM: u32 = 3;
const DEV: u32 = 7;
const CAMERA: CameraId = 1;

/// What `out` sends, each read back as the client's message with the
/// version its header carries.
fn sent(out: &CameraOutput) -> Vec<(u32, u8, ClientMessage<'_>)> {
    out.sends
        .iter()
        .map(|(channel, bytes)| {
            let (version, message) =
                ClientMessage::read(bytes).unwrap_or_else(|e| panic!("{e}: {bytes:02x?}"));
            (*channel, version, message)
        })
        .collect()
}

/// The one message `out` sends, on `channel`, in `version`.
fn one(out: &CameraOutput, channel: u32, version: u8) -> ClientMessage<'_> {
    let mut sent = sent(out);
    assert_eq!(sent.len(), 1, "{out:?}");
    let (on, carried, message) = sent.remove(0);
    assert_eq!((on, carried), (channel, version), "{message:?}");
    message
}

fn error(code: ErrorCode) -> ClientMessage<'static> {
    ClientMessage::ErrorResponse { code }
}

fn sample_error(stream: u8, code: ErrorCode) -> ClientMessage<'static> {
    ClientMessage::SampleErrorResponse { stream, code }
}

/// A server message as bytes of `version`.
fn msg(message: &ServerMessage, version: u8) -> Vec<u8> {
    message.to_bytes(version)
}

fn start_streams(media_type: &MediaType) -> ServerMessage {
    ServerMessage::StartStreamsRequest {
        infos: vec![StartStreamInfo {
            stream: 0,
            media_type: RawMediaType::from(media_type),
        }],
    }
}

/// A hub whose enumerator is open on `ENUM` and agreed on `version`.
fn agreed(version: u8) -> CameraHub {
    let mut hub = CameraHub::new();
    let out = hub.opened(ENUM, ENUMERATOR_CHANNEL);
    assert_eq!(
        one(&out, ENUM, 2),
        ClientMessage::SelectVersionRequest,
        "the client's first message"
    );
    assert!(!hub.ready());
    let out = hub.process(ENUM, &msg(&ServerMessage::SelectVersionResponse, version));
    assert_eq!(out.events, [CameraEvent::Ready]);
    assert!(out.sends.is_empty());
    assert!(hub.ready());
    assert_eq!(hub.version(), Some(version));
    hub
}

/// `agreed(version)` with `CAMERA` shared in 4.4.6's media types, its
/// channel open on `DEV`.
fn with_device(version: u8) -> CameraHub {
    let mut hub = agreed(version);
    hub.add_camera(CAMERA, "Front", &spec_media_types())
        .unwrap();
    let out = hub.opened(DEV, &device_channel_name(CAMERA));
    assert!(out.sends.is_empty() && out.events.is_empty(), "{out:?}");
    hub
}

fn activated(version: u8) -> CameraHub {
    let mut hub = with_device(version);
    let out = hub.process(DEV, &msg(&ServerMessage::ActivateDeviceRequest, version));
    assert_eq!(one(&out, DEV, version), ClientMessage::SuccessResponse);
    assert_eq!(out.events, [CameraEvent::Activated { camera: CAMERA }]);
    hub
}

fn streaming() -> CameraHub {
    let mut hub = activated(2);
    let out = hub.process(DEV, &msg(&start_streams(&spec_media_types()[2]), 2));
    assert_eq!(one(&out, DEV, 2), ClientMessage::SuccessResponse);
    hub
}

fn sample_request(hub: &mut CameraHub) -> CameraOutput {
    hub.process(DEV, &SAMPLE_REQUEST_4_5_2)
}

// ── the enumerator ───────────────────────────────────────────────────

#[test]
fn the_enumerator_is_asked_for_version_2_and_ready_at_the_answer() {
    let mut hub = CameraHub::new();
    assert!(hub.wants(ENUMERATOR_CHANNEL));
    assert!(!hub.wants("RDCamera_Device_1"));
    assert!(!hub.wants("ECHO"));
    let out = hub.opened(ENUM, ENUMERATOR_CHANNEL);
    assert_eq!(out.sends, [(ENUM, SELECT_VERSION_REQUEST_4_1_1.to_vec())]);
    let out = hub.process(ENUM, &SELECT_VERSION_RESPONSE_4_1_2);
    assert_eq!(out.events, [CameraEvent::Ready]);
    assert_eq!(hub.version(), Some(2));
}

/// Version 1 is spoken too, and carried by every message after it.
#[test]
fn version_1_is_carried_by_every_later_message() {
    let mut hub = activated(1);
    let out = hub.process(DEV, &msg(&ServerMessage::StreamListRequest, 1));
    assert!(matches!(
        one(&out, DEV, 1),
        ClientMessage::StreamListResponse { .. }
    ));
    let out = hub.add_camera(2, "Back", &spec_media_types()).unwrap();
    assert_eq!(one(&out, ENUM, 1).id(), pdu::DEVICE_ADDED_NOTIFICATION);
    // Version 1 has no property messages (2.2.1).
    let out = hub.process(DEV, &msg(&ServerMessage::PropertyListRequest, 1));
    assert_eq!(one(&out, DEV, 1), error(ErrorCode::InvalidMessage));
}

/// 3.2.5.2: a version the client does not speak ends the protocol.
#[test]
fn a_version_the_client_does_not_speak_closes_the_enumerator() {
    for version in [0, 3, 0xff] {
        let mut hub = CameraHub::new();
        hub.opened(ENUM, ENUMERATOR_CHANNEL);
        let out = hub.process(ENUM, &msg(&ServerMessage::SelectVersionResponse, version));
        assert_eq!(out.closes, [ENUM], "version {version}");
        assert!(out.events.is_empty());
        assert!(!hub.ready());
        assert!(hub
            .add_camera(CAMERA, "Front", &spec_media_types())
            .is_err());
        assert!(hub
            .process(ENUM, &SELECT_VERSION_RESPONSE_4_1_2)
            .events
            .is_empty());
    }
}

/// Only a Select Version Response belongs on the enumerator, once: the
/// rest is dropped (3.1.5), and nothing is answered there.
#[test]
fn the_enumerator_drops_what_is_out_of_place() {
    crate::test_log::install();
    let mut hub = agreed(2);
    for message in [
        &SELECT_VERSION_RESPONSE_4_1_2[..],
        &ACTIVATE_4_4_1[..],
        &SAMPLE_REQUEST_4_5_2[..],
        &[0x02][..],
        &[0x02, 0x04, 0x00][..],
        &SUCCESS_4_4_2[..],
    ] {
        let out = hub.process(ENUM, message);
        assert!(
            out.sends.is_empty() && out.events.is_empty() && out.closes.is_empty(),
            "{message:02x?}: {out:?}"
        );
    }
    assert_eq!(
        hub.version(),
        Some(2),
        "the second response changed nothing"
    );
    let warned = crate::test_log::records()
        .into_iter()
        .filter(|(level, line)| *level == log::Level::Warn && line.starts_with("[rdpecam]"))
        .count();
    assert_eq!(warned, 6);
    // A response cut short before any was agreed is dropped too, and
    // the hub still waits for one.
    let mut hub = CameraHub::new();
    hub.opened(ENUM, ENUMERATOR_CHANNEL);
    assert!(hub.process(ENUM, &[0x02, 0x04, 0x00]).events.is_empty());
    assert!(!hub.ready());
    assert_eq!(
        hub.process(ENUM, &SELECT_VERSION_RESPONSE_4_1_2).events,
        [CameraEvent::Ready]
    );
}

#[test]
fn the_enumerators_close_is_gone_and_closes_the_cameras_channels() {
    let mut hub = with_device(2);
    hub.add_camera(2, "Back", &spec_media_types()).unwrap();
    let out = hub.closed(ENUM);
    assert_eq!(out.events, [CameraEvent::Gone]);
    assert_eq!(
        out.closes,
        [DEV],
        "the one camera channel the server opened"
    );
    assert!(!hub.ready());
    assert!(!hub.wants(&device_channel_name(CAMERA)));
    assert!(
        hub.process(DEV, &ACTIVATE_4_4_1).sends.is_empty(),
        "forgotten"
    );
    // An enumerator that closes before a version is agreed was never
    // ready, and is not said to go.
    let mut hub = CameraHub::new();
    hub.opened(ENUM, ENUMERATOR_CHANNEL);
    assert!(hub.closed(ENUM).events.is_empty());
}

/// The enumerator opened again on another id replaces the first, which
/// the client closes, and is asked for its version again.
#[test]
fn the_enumerator_opened_again_replaces_the_one_before() {
    let mut hub = with_device(2);
    let out = hub.opened(9, ENUMERATOR_CHANNEL);
    assert_eq!(out.events, [CameraEvent::Gone]);
    assert_eq!(out.closes, [ENUM, DEV]);
    assert_eq!(out.sends, [(9, SELECT_VERSION_REQUEST_4_1_1.to_vec())]);
    assert!(!hub.ready());
    assert!(hub
        .process(ENUM, &SELECT_VERSION_RESPONSE_4_1_2)
        .events
        .is_empty());
    assert_eq!(
        hub.process(9, &SELECT_VERSION_RESPONSE_4_1_2).events,
        [CameraEvent::Ready]
    );
    // Opened again in place, it starts over with nothing to close.
    let out = hub.opened(9, ENUMERATOR_CHANNEL);
    assert_eq!(out.events, [CameraEvent::Gone]);
    assert!(out.closes.is_empty());
    assert_eq!(out.sends.len(), 1);
}

// ── announcing a camera ──────────────────────────────────────────────

#[test]
fn a_camera_is_announced_on_its_own_channel_name() {
    let mut hub = agreed(2);
    assert!(!hub.wants("RDCamera_Device_0"));
    let out = hub
        .add_camera(0, "Mock Camera 1", &spec_media_types())
        .unwrap();
    assert_eq!(
        out.sends,
        [(ENUM, DEVICE_ADDED_4_2_1.to_vec())],
        "4.2.1's bytes"
    );
    assert!(hub.wants("RDCamera_Device_0"));
    assert!(!hub.wants("RDCamera_Device_1"));
    assert_eq!(device_channel_name(u32::MAX), "RDCamera_Device_4294967295");
}

#[test]
fn a_camera_is_refused_what_cannot_be_carried() {
    let media = spec_media_types();
    assert!(CameraHub::new()
        .add_camera(CAMERA, "Front", &media)
        .is_err());
    let mut waiting = CameraHub::new();
    waiting.opened(ENUM, ENUMERATOR_CHANNEL);
    assert!(waiting.add_camera(CAMERA, "Front", &media).is_err());

    let mut hub = agreed(2);
    assert!(hub.add_camera(CAMERA, "Front", &[]).is_err());
    let many = vec![media[0]; MAX_MEDIA_TYPES + 1];
    assert!(hub.add_camera(CAMERA, "Front", &many).is_err());
    assert!(hub
        .add_camera(CAMERA, "Front", &vec![media[0]; MAX_MEDIA_TYPES])
        .is_ok());
    assert!(
        hub.add_camera(CAMERA, "Front", &media).is_err(),
        "an id already shared"
    );
    for faulty in [
        MediaType {
            width: 0,
            ..media[0]
        },
        MediaType {
            height: 0,
            ..media[0]
        },
        MediaType {
            frame_rate_numerator: 0,
            ..media[0]
        },
        MediaType {
            frame_rate_denominator: 0,
            ..media[0]
        },
        MediaType {
            pixel_aspect_ratio_numerator: 0,
            ..media[0]
        },
        MediaType {
            pixel_aspect_ratio_denominator: 0,
            ..media[0]
        },
        MediaType {
            flags: 0x04,
            ..media[0]
        },
    ] {
        assert!(
            hub.add_camera(2, "Front", &[media[1], faulty]).is_err(),
            "{faulty:?}"
        );
    }
    assert!(hub.add_camera(2, "Fr\0nt", &media).is_err());
    let long: String = "é".repeat(MAX_NAME_UNITS + 1);
    assert!(hub.add_camera(2, &long, &media).is_err());
    // A name of the most units, astral characters counted as two, and
    // the flags 2.2.3.8.1 defines, are carried.
    let longest: String = "🦀".repeat(MAX_NAME_UNITS / 2);
    let flagged = MediaType {
        flags: 0x03,
        ..media[0]
    };
    assert!(hub.add_camera(2, &longest, &[flagged]).is_ok());
    for id in 3..=MAX_CAMERAS as u32 {
        assert!(hub.add_camera(id, "", &media).is_ok(), "camera {id}");
    }
    assert!(hub.add_camera(100, "One too many", &media).is_err());
    // Nothing refused was announced.
    assert_eq!(hub.cameras.len(), MAX_CAMERAS);
}

#[test]
fn a_camera_removed_is_said_on_the_enumerator_and_forgotten() {
    let mut hub = streaming();
    sample_request(&mut hub);
    let out = hub.remove_camera(CAMERA);
    assert_eq!(
        one(&out, ENUM, 2),
        ClientMessage::DeviceRemovedNotification {
            channel: "RDCamera_Device_1".into()
        }
    );
    assert!(out.events.is_empty(), "the frontend asked");
    assert!(out.closes.is_empty(), "closing the channel is the server's");
    assert!(!hub.wants(&device_channel_name(CAMERA)));
    assert!(hub.process(DEV, &SAMPLE_REQUEST_4_5_2).sends.is_empty());
    assert!(hub.sample(CAMERA, 0, b"late").sends.is_empty());
    assert!(hub.remove_camera(CAMERA).sends.is_empty(), "once");
    // 4.3.1's bytes, for a camera of id 1.
    let mut hub = agreed(2);
    hub.add_camera(1, "Front", &spec_media_types()).unwrap();
    assert_eq!(
        hub.remove_camera(1).sends,
        [(ENUM, DEVICE_REMOVED_4_3_1.to_vec())]
    );
    // The same id shared again is announced again, on the same name.
    assert!(hub.add_camera(1, "Front", &spec_media_types()).is_ok());
}

// ── a camera's requests ──────────────────────────────────────────────

#[test]
fn the_device_initialization_is_answered_from_the_media_types() {
    let mut hub = activated(2);
    let out = hub.process(DEV, &STREAM_LIST_REQUEST_4_4_3);
    assert_eq!(
        one(&out, DEV, 2),
        ClientMessage::StreamListResponse {
            streams: vec![STREAM_DESCRIPTION]
        }
    );
    assert_eq!(
        out.sends[0].1,
        [0x02, 0x0a, 0x01, 0x00, 0x01, 0x01, 0x00],
        "one colour capture stream, selected and not shareable, as FreeRDP's client says"
    );
    let out = hub.process(DEV, &MEDIA_TYPE_LIST_REQUEST_4_4_5);
    assert_eq!(out.sends, [(DEV, MEDIA_TYPE_LIST_RESPONSE_4_4_6.to_vec())]);
    // Before any start, the current media type is the first.
    let out = hub.process(DEV, &CURRENT_MEDIA_TYPE_REQUEST_4_4_7);
    assert_eq!(
        one(&out, DEV, 2),
        ClientMessage::CurrentMediaTypeResponse {
            media_type: spec_media_types()[0]
        }
    );
    // Another stream is no stream of this camera's.
    for request in [
        ServerMessage::MediaTypeListRequest { stream: 1 },
        ServerMessage::CurrentMediaTypeRequest { stream: 255 },
    ] {
        let out = hub.process(DEV, &msg(&request, 2));
        assert_eq!(one(&out, DEV, 2), error(ErrorCode::InvalidStreamNumber));
    }
    // The camera's controls are not offered.
    let out = hub.process(DEV, &PROPERTY_LIST_REQUEST_4_6_1);
    assert_eq!(out.sends, [(DEV, vec![0x02, 0x15])]);
    let out = hub.process(DEV, &PROPERTY_VALUE_REQUEST_4_6_3);
    assert_eq!(one(&out, DEV, 2), error(ErrorCode::ItemNotFound));
    let out = hub.process(DEV, &SET_PROPERTY_VALUE_4_7_1);
    assert_eq!(one(&out, DEV, 2), error(ErrorCode::ItemNotFound));
    let out = hub.process(
        DEV,
        &msg(&ServerMessage::PropertyValueRequest { set: 9, id: 1 }, 2),
    );
    assert_eq!(one(&out, DEV, 2), error(ErrorCode::SetNotFound));
    let out = hub.process(DEV, &DEACTIVATE_4_4_9);
    assert_eq!(out.sends, [(DEV, SUCCESS_4_4_2.to_vec())]);
    assert_eq!(out.events, [CameraEvent::Deactivated { camera: CAMERA }]);
}

/// 3.1.1: a Deactivated device fails every request but Activate with
/// NotInitialized, a Sample Request's in a Sample Error Response.
#[test]
fn a_deactivated_device_refuses_all_but_activate() {
    let mut hub = with_device(2);
    for request in [
        ServerMessage::DeactivateDeviceRequest,
        ServerMessage::StreamListRequest,
        ServerMessage::MediaTypeListRequest { stream: 0 },
        ServerMessage::CurrentMediaTypeRequest { stream: 0 },
        start_streams(&spec_media_types()[0]),
        ServerMessage::StopStreamsRequest,
        ServerMessage::PropertyListRequest,
        ServerMessage::PropertyValueRequest { set: 2, id: 2 },
        ServerMessage::SetPropertyValueRequest {
            set: 2,
            id: 2,
            value: PropertyValue { mode: 2, value: 0 },
        },
    ] {
        let out = hub.process(DEV, &msg(&request, 2));
        assert_eq!(
            one(&out, DEV, 2),
            error(ErrorCode::NotInitialized),
            "{request:?}"
        );
        assert!(out.events.is_empty());
    }
    let out = sample_request(&mut hub);
    assert_eq!(
        one(&out, DEV, 2),
        sample_error(0, ErrorCode::NotInitialized)
    );
    assert!(out.events.is_empty());
}

/// Each Activate is matched by a Deactivate before the device is
/// Deactivated (3.1.1).
#[test]
fn activations_are_counted() {
    let mut hub = activated(2);
    let out = hub.process(DEV, &ACTIVATE_4_4_1);
    assert_eq!(one(&out, DEV, 2), ClientMessage::SuccessResponse);
    assert!(out.events.is_empty(), "activated already");
    let out = hub.process(DEV, &DEACTIVATE_4_4_9);
    assert!(out.events.is_empty(), "one activation is left");
    assert!(matches!(
        one(&hub.process(DEV, &STREAM_LIST_REQUEST_4_4_3), DEV, 2),
        ClientMessage::StreamListResponse { .. }
    ));
    let out = hub.process(DEV, &DEACTIVATE_4_4_9);
    assert_eq!(out.events, [CameraEvent::Deactivated { camera: CAMERA }]);
    let out = hub.process(DEV, &STREAM_LIST_REQUEST_4_4_3);
    assert_eq!(one(&out, DEV, 2), error(ErrorCode::NotInitialized));
}

#[test]
fn a_start_in_an_offered_media_type_starts_the_stream() {
    let mut hub = activated(2);
    let out = hub.process(DEV, &START_STREAMS_4_5_1);
    assert_eq!(out.sends, [(DEV, SUCCESS_4_4_2.to_vec())]);
    assert_eq!(
        out.events,
        [CameraEvent::Started {
            camera: CAMERA,
            stream: 0,
            media_type: spec_media_types()[3],
        }]
    );
    // The current media type is the one started, and stays so once
    // the streams stop.
    let current = ClientMessage::CurrentMediaTypeResponse {
        media_type: spec_media_types()[3],
    };
    let out = hub.process(DEV, &CURRENT_MEDIA_TYPE_REQUEST_4_4_7);
    assert_eq!(
        out.sends,
        [(DEV, CURRENT_MEDIA_TYPE_RESPONSE_4_4_8.to_vec())]
    );
    hub.process(DEV, &STOP_STREAMS_4_5_4);
    let out = hub.process(DEV, &CURRENT_MEDIA_TYPE_REQUEST_4_4_7);
    assert_eq!(one(&out, DEV, 2), current);
    // A start while streaming starts the stream again, in its new type.
    hub.process(DEV, &START_STREAMS_4_5_1);
    let out = hub.process(DEV, &msg(&start_streams(&spec_media_types()[0]), 2));
    assert_eq!(one(&out, DEV, 2), ClientMessage::SuccessResponse);
    assert_eq!(
        out.events,
        [CameraEvent::Started {
            camera: CAMERA,
            stream: 0,
            media_type: spec_media_types()[0],
        }]
    );
}

/// A start refused starts nothing: a media type not offered, field for
/// field, an undefined format, another stream or the one stream twice.
#[test]
fn a_start_the_camera_cannot_make_is_refused_whole() {
    let mut hub = activated(2);
    let offered = RawMediaType::from(&spec_media_types()[0]);
    let not_offered = [
        RawMediaType {
            width: 641,
            ..offered
        },
        RawMediaType {
            frame_rate_numerator: 60,
            ..offered
        },
        RawMediaType {
            flags: 0,
            ..offered
        },
        RawMediaType {
            format: 0x02,
            ..offered
        },
        RawMediaType {
            format: 0x09,
            ..offered
        },
    ];
    for media_type in not_offered {
        let request = ServerMessage::StartStreamsRequest {
            infos: vec![StartStreamInfo {
                stream: 0,
                media_type,
            }],
        };
        let out = hub.process(DEV, &msg(&request, 2));
        assert_eq!(one(&out, DEV, 2), error(ErrorCode::InvalidMediaType));
        assert!(out.events.is_empty());
    }
    let info = StartStreamInfo {
        stream: 0,
        media_type: offered,
    };
    for infos in [
        vec![StartStreamInfo { stream: 1, ..info }],
        vec![info, info],
        vec![info, StartStreamInfo { stream: 1, ..info }],
    ] {
        let out = hub.process(DEV, &msg(&ServerMessage::StartStreamsRequest { infos }, 2));
        assert_eq!(one(&out, DEV, 2), error(ErrorCode::InvalidStreamNumber));
        assert!(out.events.is_empty());
    }
    let out = sample_request(&mut hub);
    assert_eq!(
        one(&out, DEV, 2),
        sample_error(0, ErrorCode::InvalidRequest),
        "nothing was started"
    );
}

#[test]
fn each_sample_request_is_owed_one_sample() {
    let mut hub = streaming();
    let out = sample_request(&mut hub);
    assert!(out.sends.is_empty(), "the answer is the frontend's sample");
    assert_eq!(
        out.events,
        [CameraEvent::SampleWanted {
            camera: CAMERA,
            stream: 0
        }]
    );
    let out = hub.sample(CAMERA, 0, &SAMPLE_RESPONSE_4_5_3[3..]);
    assert_eq!(
        out.sends,
        [(DEV, SAMPLE_RESPONSE_4_5_3.to_vec())],
        "4.5.3's bytes"
    );
    // Nothing is owed now: nothing goes.
    assert!(hub.sample(CAMERA, 0, b"extra").sends.is_empty());
    assert!(hub.sample_failed(CAMERA, 0).sends.is_empty());
    // Several owed, answered one each, a failure among them.
    for _ in 0..3 {
        assert_eq!(sample_request(&mut hub).events.len(), 1);
    }
    assert!(matches!(
        one(&hub.sample(CAMERA, 0, b"one"), DEV, 2),
        ClientMessage::SampleResponse { .. }
    ));
    assert_eq!(
        one(&hub.sample_failed(CAMERA, 0), DEV, 2),
        sample_error(0, ErrorCode::UnexpectedError)
    );
    assert!(!hub.sample(CAMERA, 0, b"three").sends.is_empty());
    assert!(hub.sample(CAMERA, 0, b"four").sends.is_empty());
    // Another stream, or another camera, is owed nothing.
    sample_request(&mut hub);
    assert!(hub.sample(CAMERA, 1, b"x").sends.is_empty());
    assert!(hub.sample(2, 0, b"x").sends.is_empty());
    assert_eq!(hub.sample(CAMERA, 0, b"x").sends.len(), 1);
}

#[test]
fn a_sample_that_cannot_go_is_a_sample_error() {
    let mut hub = streaming();
    sample_request(&mut hub);
    assert_eq!(
        one(&hub.sample(CAMERA, 0, &[]), DEV, 2),
        sample_error(0, ErrorCode::UnexpectedError)
    );
    sample_request(&mut hub);
    let huge = vec![0u8; MAX_SAMPLE_BYTES + 1];
    assert_eq!(
        one(&hub.sample(CAMERA, 0, &huge), DEV, 2),
        sample_error(0, ErrorCode::UnexpectedError)
    );
    sample_request(&mut hub);
    let largest = vec![0u8; MAX_SAMPLE_BYTES];
    let out = hub.sample(CAMERA, 0, &largest);
    assert_eq!(out.sends[0].1.len(), 3 + MAX_SAMPLE_BYTES);
}

#[test]
fn a_sample_request_the_stream_cannot_take_is_refused() {
    let mut hub = activated(2);
    let out = sample_request(&mut hub);
    assert_eq!(
        one(&out, DEV, 2),
        sample_error(0, ErrorCode::InvalidRequest)
    );
    let mut hub = streaming();
    let out = hub.process(DEV, &msg(&ServerMessage::SampleRequest { stream: 3 }, 2));
    assert_eq!(
        one(&out, DEV, 2),
        sample_error(3, ErrorCode::InvalidStreamNumber)
    );
    // The most owed, then the room is spent.
    for _ in 0..MAX_OWED_SAMPLES {
        assert!(sample_request(&mut hub).sends.is_empty());
    }
    let out = sample_request(&mut hub);
    assert_eq!(one(&out, DEV, 2), sample_error(0, ErrorCode::OutOfMemory));
    assert!(out.events.is_empty());
    hub.sample(CAMERA, 0, b"one");
    assert!(sample_request(&mut hub).sends.is_empty(), "room again");
}

#[test]
fn a_stop_ends_the_stream_and_forgets_what_was_owed() {
    let mut hub = streaming();
    sample_request(&mut hub);
    sample_request(&mut hub);
    let out = hub.process(DEV, &STOP_STREAMS_4_5_4);
    assert_eq!(out.sends, [(DEV, SUCCESS_4_4_2.to_vec())]);
    assert_eq!(out.events, [CameraEvent::Stopped { camera: CAMERA }]);
    assert!(hub.sample(CAMERA, 0, b"late").sends.is_empty());
    // A stop with nothing running is a success that says nothing.
    let out = hub.process(DEV, &STOP_STREAMS_4_5_4);
    assert_eq!(one(&out, DEV, 2), ClientMessage::SuccessResponse);
    assert!(out.events.is_empty());
    // A deactivate while streaming stops the stream too (3.1.1).
    let mut hub = streaming();
    let out = hub.process(DEV, &DEACTIVATE_4_4_9);
    assert_eq!(one(&out, DEV, 2), ClientMessage::SuccessResponse);
    assert_eq!(
        out.events,
        [
            CameraEvent::Stopped { camera: CAMERA },
            CameraEvent::Deactivated { camera: CAMERA }
        ]
    );
}

/// 3.2.5: a malformed or out-of-sequence request is answered with an
/// Error Response saying InvalidMessage, a Sample Request that names its
/// stream with a Sample Error Response.
#[test]
fn what_cannot_be_read_on_a_device_channel_is_answered_as_invalid() {
    crate::test_log::install();
    let mut hub = streaming();
    let mut long_activate = ACTIVATE_4_4_1.to_vec();
    long_activate.push(0);
    for message in [
        &[][..],
        &[0x02][..],
        &long_activate[..],
        &[0x02, 0x0b][..],
        &[0x02, 0x11][..],
        // A version other than the one agreed.
        &[0x01, 0x09][..],
        // The enumerator's message, the client's own, an undefined id.
        &SELECT_VERSION_RESPONSE_4_1_2[..],
        &SUCCESS_4_4_2[..],
        &[0x02, 0x12, 0x00, 0x01][..],
        &[0x02, 0x7f][..],
    ] {
        let out = hub.process(DEV, message);
        assert_eq!(
            one(&out, DEV, 2),
            error(ErrorCode::InvalidMessage),
            "{message:02x?}"
        );
        assert!(out.events.is_empty());
    }
    for message in [&[0x02, 0x11, 0x00, 0x00][..], &[0x01, 0x11, 0x00][..]] {
        let out = hub.process(DEV, message);
        assert_eq!(
            one(&out, DEV, 2),
            sample_error(0, ErrorCode::InvalidMessage)
        );
        assert!(out.events.is_empty());
    }
    let warned = crate::test_log::records()
        .into_iter()
        .filter(|(level, line)| *level == log::Level::Warn && line.starts_with("[rdpecam]"))
        .count();
    assert_eq!(warned, 12, "one line a message");
}

#[test]
fn a_message_on_no_camera_channel_is_dropped() {
    let mut hub = with_device(2);
    for channel in [0, 1, 99] {
        let out = hub.process(channel, &ACTIVATE_4_4_1);
        assert!(out.sends.is_empty() && out.events.is_empty());
    }
    let out = hub.opened(12, "SOMETHING_ELSE");
    assert!(out.sends.is_empty() && out.events.is_empty() && out.closes.is_empty());
    assert!(hub.closed(99).events.is_empty());
}

// ── a camera's channel ───────────────────────────────────────────────

/// A camera's channel closing stops and deactivates it; it stays
/// announced, and its channel opened again starts afresh.
#[test]
fn a_camera_channels_close_deactivates_it_and_keeps_it_announced() {
    let mut hub = streaming();
    sample_request(&mut hub);
    let out = hub.closed(DEV);
    assert_eq!(
        out.events,
        [
            CameraEvent::Stopped { camera: CAMERA },
            CameraEvent::Deactivated { camera: CAMERA }
        ]
    );
    assert!(out.sends.is_empty() && out.closes.is_empty());
    assert!(hub.wants(&device_channel_name(CAMERA)));
    assert!(hub.sample(CAMERA, 0, b"late").sends.is_empty());
    hub.opened(DEV + 1, &device_channel_name(CAMERA));
    let out = hub.process(DEV + 1, &STREAM_LIST_REQUEST_4_4_3);
    assert_eq!(one(&out, DEV + 1, 2), error(ErrorCode::NotInitialized));
    // A channel that never activated is closed without a word.
    assert!(hub.closed(DEV + 1).events.is_empty());
}

#[test]
fn a_camera_holds_every_channel_the_server_opens_for_it() {
    // Windows 11's own order (measured 2026-12-04): a second channel opened
    // while the first streams, activated, deactivated and closed, the first
    // streaming on all the while. The camera stays activated and streaming
    // for the frontend, and the second channel's end says nothing.
    let mut hub = streaming();
    let out = hub.opened(DEV + 1, &device_channel_name(CAMERA));
    assert!(out.closes.is_empty(), "both held");
    assert!(out.events.is_empty());
    let out = hub.process(DEV + 1, &ACTIVATE_4_4_1);
    assert_eq!(
        out.sends.len(),
        1,
        "the second channel is answered on its own"
    );
    assert!(out.events.is_empty(), "the camera was activated already");
    let out = hub.process(DEV + 1, &msg(&ServerMessage::DeactivateDeviceRequest, 2));
    assert_eq!(out.sends.len(), 1);
    assert!(
        out.events.is_empty(),
        "the first channel keeps it activated"
    );
    assert!(hub.closed(DEV + 1).events.is_empty());
    // The first channel still streams: its sample request is answered on it.
    let out = hub.process(DEV, &msg(&ServerMessage::SampleRequest { stream: 0 }, 2));
    assert_eq!(
        out.events,
        [CameraEvent::SampleWanted {
            camera: CAMERA,
            stream: 0
        }]
    );
    let out = hub.sample(CAMERA, 0, b"frame");
    assert_eq!(out.sends.len(), 1);
    assert_eq!(out.sends[0].0, DEV);
    // Its close is the camera's stop and deactivation.
    assert_eq!(
        hub.closed(DEV).events,
        [
            CameraEvent::Stopped { camera: CAMERA },
            CameraEvent::Deactivated { camera: CAMERA }
        ]
    );
}

#[test]
fn a_camera_past_its_channels_closes_the_oldest() {
    let mut hub = streaming();
    for k in 1..MAX_CHANNELS_PER_CAMERA as u32 {
        assert!(hub
            .opened(DEV + k, &device_channel_name(CAMERA))
            .closes
            .is_empty());
    }
    let out = hub.opened(DEV + 100, &device_channel_name(CAMERA));
    assert_eq!(out.closes, [DEV]);
}

/// Samples owed on two channels are answered oldest first, each on the
/// channel that asked.
#[test]
fn samples_owed_on_two_channels_are_answered_in_the_order_asked() {
    let mut hub = streaming();
    hub.opened(DEV + 1, &device_channel_name(CAMERA));
    hub.process(
        DEV + 1,
        &msg(&ServerMessage::SampleRequest { stream: 0 }, 2),
    );
    hub.process(DEV, &msg(&ServerMessage::SampleRequest { stream: 0 }, 2));
    assert_eq!(hub.sample(CAMERA, 0, b"a").sends[0].0, DEV + 1);
    assert_eq!(hub.sample(CAMERA, 0, b"b").sends[0].0, DEV);
    assert!(hub.sample(CAMERA, 0, b"c").sends.is_empty());
}

/// Windows 11's own sequence, in its order (measured 2026-12-04 on build
/// 26300, Edge opening the camera): two channels that look at the device, a
/// third that starts the stream, and a fourth, never activated, on which
/// every Sample Request comes. The device's state is the camera's whatever
/// channel a request comes on (3.1.1 gives the states to the device, and
/// FreeRDP's client keeps them so), so the fourth channel's requests are
/// owed samples, each answered on that channel. Answered as a deactivated
/// device's, as the hub once did, Windows waited five seconds for a first
/// picture and started over, for as long as an application asked.
#[test]
fn windows_starts_a_stream_on_one_channel_and_asks_for_its_samples_on_another() {
    let mut hub = agreed(2);
    hub.add_camera(CAMERA, "Front", &spec_media_types())
        .unwrap();
    let name = device_channel_name(CAMERA);
    let (looks, properties, starts, samples) = (14, 15, 16, 17);
    let media_type = spec_media_types()[2];
    let lists = [
        ServerMessage::StreamListRequest,
        ServerMessage::MediaTypeListRequest { stream: 0 },
        ServerMessage::CurrentMediaTypeRequest { stream: 0 },
    ];
    let no_error = |out: &CameraOutput, channel: u32| {
        assert!(
            !matches!(
                one(out, channel, 2),
                ClientMessage::ErrorResponse { .. } | ClientMessage::SampleErrorResponse { .. }
            ),
            "{out:?}"
        );
    };

    hub.opened(looks, &name);
    let out = hub.process(looks, &ACTIVATE_4_4_1);
    assert_eq!(out.events, [CameraEvent::Activated { camera: CAMERA }]);
    for request in &lists {
        no_error(&hub.process(looks, &msg(request, 2)), looks);
    }
    hub.opened(properties, &name);
    let out = hub.process(properties, &ACTIVATE_4_4_1);
    assert_eq!(one(&out, properties, 2), ClientMessage::SuccessResponse);
    assert!(out.events.is_empty(), "activated already");
    let out = hub.process(properties, &msg(&ServerMessage::PropertyListRequest, 2));
    no_error(&out, properties);

    hub.opened(starts, &name);
    hub.process(starts, &ACTIVATE_4_4_1);
    for request in &lists {
        no_error(&hub.process(starts, &msg(request, 2)), starts);
    }
    let out = hub.process(starts, &msg(&start_streams(&media_type), 2));
    assert_eq!(one(&out, starts, 2), ClientMessage::SuccessResponse);
    assert_eq!(
        out.events,
        [CameraEvent::Started {
            camera: CAMERA,
            stream: 0,
            media_type
        }]
    );

    // The channel of the samples: no Activate ever comes on it.
    hub.opened(samples, &name);
    for picture in [&b"first"[..], b"second"] {
        let out = hub.process(samples, &SAMPLE_REQUEST_4_5_2);
        assert!(out.sends.is_empty(), "the sample is its answer: {out:?}");
        assert_eq!(
            out.events,
            [CameraEvent::SampleWanted {
                camera: CAMERA,
                stream: 0
            }]
        );
        let out = hub.sample(CAMERA, 0, picture);
        assert_eq!(
            one(&out, samples, 2),
            ClientMessage::SampleResponse {
                stream: 0,
                sample: Cow::Borrowed(picture)
            }
        );
    }

    // Its end, as measured: the channel that started the stream is
    // deactivated, the stream's two closed, then the two that looked.
    hub.process(samples, &SAMPLE_REQUEST_4_5_2);
    let out = hub.process(starts, &DEACTIVATE_4_4_9);
    assert_eq!(one(&out, starts, 2), ClientMessage::SuccessResponse);
    assert_eq!(
        out.events,
        [CameraEvent::Stopped { camera: CAMERA }],
        "two channels still hold the camera activated"
    );
    assert!(
        hub.sample(CAMERA, 0, b"late").sends.is_empty(),
        "what was owed went with the stream"
    );
    assert!(hub.closed(samples).events.is_empty());
    assert!(hub.closed(starts).events.is_empty());
    assert!(hub.process(looks, &DEACTIVATE_4_4_9).events.is_empty());
    let out = hub.process(properties, &DEACTIVATE_4_4_9);
    assert_eq!(out.events, [CameraEvent::Deactivated { camera: CAMERA }]);
    assert!(hub.closed(looks).events.is_empty());
    assert!(hub.closed(properties).events.is_empty());
}

/// Another look at the camera while it streams, as Windows makes at each
/// application that lists the cameras (two channels opened, activated,
/// asked, deactivated and closed), leaves the stream alone: it is ended by
/// the channel that started it, by a Stop Streams Request, or by the last
/// activation going.
#[test]
fn a_look_at_a_streaming_camera_leaves_its_stream_alone() {
    let mut hub = streaming();
    let name = device_channel_name(CAMERA);
    for look in [DEV + 1, DEV + 2] {
        hub.opened(look, &name);
        assert!(hub.process(look, &ACTIVATE_4_4_1).events.is_empty());
        let out = hub.process(look, &STREAM_LIST_REQUEST_4_4_3);
        assert!(matches!(
            one(&out, look, 2),
            ClientMessage::StreamListResponse { .. }
        ));
    }
    for look in [DEV + 1, DEV + 2] {
        let out = hub.process(look, &DEACTIVATE_4_4_9);
        assert_eq!(one(&out, look, 2), ClientMessage::SuccessResponse);
        assert!(out.events.is_empty(), "{out:?}");
        assert!(hub.closed(look).events.is_empty());
    }
    assert_eq!(sample_request(&mut hub).events.len(), 1, "still streaming");
    assert_eq!(hub.sample(CAMERA, 0, b"picture").sends[0].0, DEV);
}

/// What ends a stream another channel started: a Stop Streams Request on
/// any channel, the starting channel's close, and the camera's last
/// activation going, whichever channel held it.
#[test]
fn a_stream_ends_at_a_stop_its_channels_close_or_the_last_deactivation() {
    let name = device_channel_name(CAMERA);
    let stopped = [CameraEvent::Stopped { camera: CAMERA }];

    // A stop from a channel that did not start it.
    let mut hub = streaming();
    hub.opened(DEV + 1, &name);
    let out = hub.process(DEV + 1, &STOP_STREAMS_4_5_4);
    assert_eq!(one(&out, DEV + 1, 2), ClientMessage::SuccessResponse);
    assert_eq!(out.events, stopped);

    // The starting channel closed while another holds the camera activated:
    // stopped, and still activated.
    let mut hub = streaming();
    hub.opened(DEV + 1, &name);
    hub.process(DEV + 1, &ACTIVATE_4_4_1);
    assert_eq!(hub.closed(DEV).events, stopped);
    let out = hub.process(DEV + 1, &STREAM_LIST_REQUEST_4_4_3);
    assert!(matches!(
        one(&out, DEV + 1, 2),
        ClientMessage::StreamListResponse { .. }
    ));

    // A stream started on a channel that holds no activation of its own
    // ends when the one that does lets go.
    let mut hub = activated(2);
    hub.opened(DEV + 1, &name);
    let out = hub.process(DEV + 1, &msg(&start_streams(&spec_media_types()[2]), 2));
    assert_eq!(one(&out, DEV + 1, 2), ClientMessage::SuccessResponse);
    let out = hub.process(DEV, &DEACTIVATE_4_4_9);
    assert_eq!(
        out.events,
        [
            CameraEvent::Stopped { camera: CAMERA },
            CameraEvent::Deactivated { camera: CAMERA }
        ]
    );
}

/// A Deactivate on a channel that holds no activation, while another keeps
/// the camera activated, takes nothing from the other's count.
#[test]
fn a_deactivate_takes_only_its_own_channels_activation() {
    let mut hub = activated(2);
    hub.opened(DEV + 1, &device_channel_name(CAMERA));
    let out = hub.process(DEV + 1, &DEACTIVATE_4_4_9);
    assert_eq!(one(&out, DEV + 1, 2), ClientMessage::SuccessResponse);
    assert!(out.events.is_empty());
    let out = hub.process(DEV, &STREAM_LIST_REQUEST_4_4_3);
    assert!(matches!(
        one(&out, DEV, 2),
        ClientMessage::StreamListResponse { .. }
    ));
}

/// The stream's media type is the camera's current one on every channel
/// (2.2.3.10), and the room for Sample Requests is the camera's, not each
/// channel's.
#[test]
fn the_current_media_type_and_the_room_for_requests_are_the_cameras() {
    let mut hub = streaming();
    let name = device_channel_name(CAMERA);
    hub.opened(DEV + 1, &name);
    let out = hub.process(
        DEV + 1,
        &msg(&ServerMessage::CurrentMediaTypeRequest { stream: 0 }, 2),
    );
    assert_eq!(
        one(&out, DEV + 1, 2),
        ClientMessage::CurrentMediaTypeResponse {
            media_type: spec_media_types()[2]
        }
    );
    for k in 0..MAX_OWED_SAMPLES {
        let on = if k % 2 == 0 { DEV } else { DEV + 1 };
        let out = hub.process(on, &SAMPLE_REQUEST_4_5_2);
        assert!(out.sends.is_empty(), "{out:?}");
    }
    let out = hub.process(DEV + 1, &SAMPLE_REQUEST_4_5_2);
    assert_eq!(
        one(&out, DEV + 1, 2),
        sample_error(0, ErrorCode::OutOfMemory)
    );
}

// ── gnome-remote-desktop ─────────────────────────────────────────────

/// What gnome-remote-desktop 51.0 sends, in its order, with the answers
/// it waits for (`grd-rdp-dvc-camera-enumerator.c`,
/// `grd-rdp-dvc-camera-device.c`): it removes the device at any Error
/// Response, so none may come.
#[test]
fn gnome_remote_desktops_whole_sequence_is_answered() {
    let mut hub = CameraHub::new();
    let out = hub.opened(ENUM, ENUMERATOR_CHANNEL);
    assert_eq!(one(&out, ENUM, 2), ClientMessage::SelectVersionRequest);
    // MIN(2, the client's 2).
    assert_eq!(
        hub.process(ENUM, &SELECT_VERSION_RESPONSE_4_1_2).events,
        [CameraEvent::Ready]
    );
    let media = spec_media_types();
    let out = hub.add_camera(CAMERA, "Integrated Camera", &media).unwrap();
    assert_eq!(
        one(&out, ENUM, 2),
        ClientMessage::DeviceAddedNotification {
            name: "Integrated Camera".into(),
            channel: "RDCamera_Device_1".into(),
        }
    );
    assert!(hub.wants("RDCamera_Device_1"));
    hub.opened(DEV, "RDCamera_Device_1");
    let mut events = Vec::new();
    let ask = |hub: &mut CameraHub, events: &mut Vec<CameraEvent>, request: ServerMessage| {
        let out = hub.process(DEV, &msg(&request, 2));
        events.extend(out.events.clone());
        let (channel, version, answer) = sent(&out).remove(0);
        assert_eq!((channel, version, out.sends.len()), (DEV, 2, 1));
        assert!(
            !matches!(answer, ClientMessage::ErrorResponse { .. }),
            "{answer:?}"
        );
        answer.id()
    };
    assert_eq!(
        ask(&mut hub, &mut events, ServerMessage::ActivateDeviceRequest),
        pdu::SUCCESS_RESPONSE
    );
    assert_eq!(
        ask(&mut hub, &mut events, ServerMessage::StreamListRequest),
        pdu::STREAM_LIST_RESPONSE
    );
    assert_eq!(
        ask(
            &mut hub,
            &mut events,
            ServerMessage::MediaTypeListRequest { stream: 0 }
        ),
        pdu::MEDIA_TYPE_LIST_RESPONSE
    );
    assert_eq!(
        ask(&mut hub, &mut events, ServerMessage::PropertyListRequest),
        pdu::PROPERTY_LIST_RESPONSE
    );
    // An application opens the camera: grd starts the stream in the
    // media type its PipeWire consumer chose, one of the list.
    assert_eq!(
        ask(&mut hub, &mut events, start_streams(&media[1])),
        pdu::SUCCESS_RESPONSE
    );
    // Its frame clock asks while buffers are free; each is answered.
    for _ in 0..8 {
        let out = sample_request(&mut hub);
        events.extend(out.events.clone());
        assert!(out.sends.is_empty());
    }
    for n in 0..8u8 {
        let out = hub.sample(CAMERA, 0, &[0, 0, 0, 1, 0x65, n]);
        assert!(matches!(
            one(&out, DEV, 2),
            ClientMessage::SampleResponse { stream: 0, .. }
        ));
    }
    // The application closes the camera: grd waits for the owed
    // samples, then stops; it never deactivates.
    assert_eq!(
        ask(&mut hub, &mut events, ServerMessage::StopStreamsRequest),
        pdu::SUCCESS_RESPONSE
    );
    assert_eq!(
        events.first(),
        Some(&CameraEvent::Activated { camera: CAMERA })
    );
    assert_eq!(
        events[1],
        CameraEvent::Started {
            camera: CAMERA,
            stream: 0,
            media_type: media[1]
        }
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, CameraEvent::SampleWanted { .. }))
            .count(),
        8
    );
    assert_eq!(
        events.last(),
        Some(&CameraEvent::Stopped { camera: CAMERA })
    );
    // Share camera off.
    let out = hub.remove_camera(CAMERA);
    assert_eq!(one(&out, ENUM, 2).id(), pdu::DEVICE_REMOVED_NOTIFICATION);
}

/// The specification's own sequences, request for request in the bytes of
/// section 4, each answered in the bytes section 4 shows: Device
/// Initialization (1.3.4), Video Capture (1.3.5) and Device Control
/// Initialization (1.3.6), each opened by an Activate and closed by a
/// Deactivate. gnome-remote-desktop sends no Current Media Type Request and
/// no Deactivate; Windows' sequence is the specification's.
#[test]
fn the_specifications_sequences_are_answered_in_section_4s_bytes() {
    let mut hub = agreed(2);
    hub.add_camera(CAMERA, "Front", &spec_media_types())
        .unwrap();
    hub.opened(DEV, &device_channel_name(CAMERA));
    let mut answer = |request: &[u8]| {
        let out = hub.process(DEV, request);
        assert_eq!(out.sends.len(), 1, "{request:02x?}");
        out.sends[0].1.clone()
    };
    // 1.3.4.
    assert_eq!(answer(&ACTIVATE_4_4_1), SUCCESS_4_4_2);
    let mut first = STREAM_LIST_RESPONSE_4_4_4[..7].to_vec();
    // The example's first stream says it is shareable; this camera says it
    // is not, as FreeRDP's client does (STREAM_DESCRIPTION's reasons).
    first[6] = 0;
    assert_eq!(
        answer(&STREAM_LIST_REQUEST_4_4_3),
        first,
        "4.4.4's first stream, the one this camera has, not shareable"
    );
    assert_eq!(
        answer(&MEDIA_TYPE_LIST_REQUEST_4_4_5),
        MEDIA_TYPE_LIST_RESPONSE_4_4_6
    );
    let first = {
        let mut bytes = CURRENT_MEDIA_TYPE_RESPONSE_4_4_8;
        bytes[2..].copy_from_slice(&MEDIA_TYPE_LIST_RESPONSE_4_4_6[2..28]);
        bytes
    };
    assert_eq!(
        answer(&CURRENT_MEDIA_TYPE_REQUEST_4_4_7),
        first,
        "the first media type, none being started yet"
    );
    assert_eq!(answer(&DEACTIVATE_4_4_9), SUCCESS_4_4_2);
    // 1.3.5: the sample is the frontend's, sent once it is made.
    assert_eq!(answer(&ACTIVATE_4_4_1), SUCCESS_4_4_2);
    assert_eq!(answer(&START_STREAMS_4_5_1), SUCCESS_4_4_2);
    let out = hub.process(DEV, &SAMPLE_REQUEST_4_5_2);
    assert!(out.sends.is_empty());
    let out = hub.sample(CAMERA, 0, &SAMPLE_RESPONSE_4_5_3[3..]);
    assert_eq!(out.sends, [(DEV, SAMPLE_RESPONSE_4_5_3.to_vec())]);
    let mut answer = |request: &[u8]| {
        let out = hub.process(DEV, request);
        assert_eq!(out.sends.len(), 1, "{request:02x?}");
        out.sends[0].1.clone()
    };
    assert_eq!(
        answer(&CURRENT_MEDIA_TYPE_REQUEST_4_4_7),
        CURRENT_MEDIA_TYPE_RESPONSE_4_4_8,
        "4.5.1's media type, started"
    );
    assert_eq!(answer(&STOP_STREAMS_4_5_4), SUCCESS_4_4_2);
    assert_eq!(answer(&DEACTIVATE_4_4_9), SUCCESS_4_4_2);
    // 1.3.6, with no property to list: section 4.6.2's list is a camera's
    // with Focus and Brightness, and this one has none (the design's 8).
    assert_eq!(answer(&ACTIVATE_4_4_1), SUCCESS_4_4_2);
    assert_eq!(answer(&PROPERTY_LIST_REQUEST_4_6_1), [0x02, 0x15]);
    assert_eq!(answer(&DEACTIVATE_4_4_9), SUCCESS_4_4_2);
    // 1.3.7: a property set on a camera that lists none is one it does not
    // support. 4.8's bytes are an Error Response of NotInitialized: the
    // device, deactivated, refuses the request before it is read.
    assert_eq!(answer(&SET_PROPERTY_VALUE_4_7_1), ERROR_RESPONSE_4_8);
    assert_eq!(answer(&ACTIVATE_4_4_1), SUCCESS_4_4_2);
    assert_eq!(
        answer(&SET_PROPERTY_VALUE_4_7_1),
        [0x02, 0x02, 0x08, 0x00, 0x00, 0x00],
        "ItemNotFound"
    );
}

// ── what a camera carries ────────────────────────────────────────────

/// No log line and no `Debug` carries a byte of a sample, nor the
/// camera's name, in any form a dump or `{:?}` prints them.
#[test]
fn no_log_line_or_debug_carries_a_sample_or_a_name() {
    crate::test_log::install();
    let marker = "MARKERcamera7f3a";
    let name = "MARKERname5c2e";
    let mut outputs = Vec::new();
    let mut hub = CameraHub::new();
    outputs.push(hub.opened(ENUM, ENUMERATOR_CHANNEL));
    outputs.push(hub.process(ENUM, &SELECT_VERSION_RESPONSE_4_1_2));
    outputs.push(hub.add_camera(CAMERA, name, &spec_media_types()).unwrap());
    outputs.push(hub.opened(DEV, &device_channel_name(CAMERA)));
    outputs.push(hub.process(DEV, &ACTIVATE_4_4_1));
    outputs.push(hub.process(DEV, &START_STREAMS_4_5_1));
    for _ in 0..3 {
        outputs.push(hub.process(DEV, &SAMPLE_REQUEST_4_5_2));
    }
    outputs.push(hub.sample(CAMERA, 0, marker.as_bytes()));
    outputs.push(hub.sample(CAMERA, 0, &[]));
    outputs.push(hub.sample(CAMERA, 0, marker.as_bytes()));
    // Nothing owed: dropped, with a line.
    outputs.push(hub.sample(CAMERA, 0, marker.as_bytes()));
    outputs.push(hub.process(DEV, &STOP_STREAMS_4_5_4));
    outputs.push(hub.remove_camera(CAMERA));
    let records = crate::test_log::records();
    assert!(
        records
            .iter()
            .any(|(_, line)| line.contains("a sample of 16 bytes sent")),
        "the capture is live at trace: {records:?}"
    );
    let printed: Vec<String> = outputs
        .iter()
        .map(|out| format!("{out:?}"))
        .chain(std::iter::once(format!("{hub:?}")))
        .collect();
    assert!(printed.iter().any(|p| p.contains("19")), "{printed:?}");
    for form in crate::testing::marker_forms(marker)
        .into_iter()
        .chain(crate::testing::marker_forms(name))
    {
        for (_, line) in &records {
            assert!(!line.contains(&form), "{line:?} holds {form:?}");
        }
        for text in &printed {
            assert!(!text.contains(&form), "{text:?} holds {form:?}");
        }
    }
}

// ── any sequence ─────────────────────────────────────────────────────

#[derive(Clone, Debug)]
enum Op {
    /// The server opens a channel by the enumerator's name (0), a
    /// camera's (1 to 3, for camera 0 to 2), or another (4).
    Opened(u32, u8),
    Closed(u32),
    Bytes(u32, Vec<u8>),
    Message(u32, ServerMessage, u8),
    Add(CameraId, Vec<MediaType>),
    Remove(CameraId),
    Sample(CameraId, u8, Vec<u8>),
    SampleFailed(CameraId, u8),
}

fn op() -> impl Strategy<Value = Op> {
    let channel = 0u32..4;
    let camera = 0u32..3;
    let offered = proptest::collection::vec(
        prop_oneof![
            3 => (0usize..4).prop_map(|i| spec_media_types()[i]),
            1 => media_type(),
        ],
        0..4,
    );
    prop_oneof![
        1 => (channel.clone(), 0u8..5).prop_map(|(c, n)| Op::Opened(c, n)),
        1 => channel.clone().prop_map(Op::Closed),
        1 => (channel.clone(), proptest::collection::vec(any::<u8>(), 0..40))
            .prop_map(|(c, b)| Op::Bytes(c, b)),
        4 => (channel, server_message(), prop_oneof![Just(2u8), Just(1u8), any::<u8>()])
            .prop_map(|(c, m, v)| Op::Message(c, m, v)),
        1 => (camera.clone(), offered).prop_map(|(id, m)| Op::Add(id, m)),
        1 => camera.clone().prop_map(Op::Remove),
        1 => (camera.clone(), 0u8..2, proptest::collection::vec(any::<u8>(), 0..8))
            .prop_map(|(id, s, b)| Op::Sample(id, s, b)),
        1 => (camera, 0u8..2).prop_map(|(id, s)| Op::SampleFailed(id, s)),
    ]
}

/// The channels the hub holds: its enumerator's and its cameras'.
fn held(hub: &CameraHub) -> Vec<u32> {
    hub.enumerator
        .iter()
        .map(|e| e.channel)
        .chain(
            hub.cameras
                .iter()
                .flat_map(|c| c.device.channels.iter().map(|d| d.id)),
        )
        .collect()
}

proptest! {
    /// Whatever the server opens, sends and closes, on whichever
    /// channels, and whatever the frontend asks, the hub never panics,
    /// sends only well-formed messages of the agreed version on a
    /// channel it holds, answers each message on a camera's channel
    /// once, and holds no more than its bounds.
    #[test]
    fn any_sequence_is_answered_within_bounds(
        ops in proptest::collection::vec(op(), 0..60),
    ) {
        let mut hub = CameraHub::new();
        for op in ops {
            let version_before = hub.version();
            let enumerator_before = hub.enumerator.as_ref().map(|e| e.channel);
            let devices_before: Vec<u32> = hub
                .cameras
                .iter()
                .flat_map(|c| c.device.channels.iter().map(|d| d.id))
                .collect();
            let (out, message_on) = match op.clone() {
                Op::Opened(channel, n) => {
                    let name = match n {
                        0 => ENUMERATOR_CHANNEL.to_owned(),
                        1..=3 => device_channel_name(u32::from(n - 1)),
                        _ => "ECHO".to_owned(),
                    };
                    (hub.opened(channel, &name), None)
                }
                Op::Closed(channel) => (hub.closed(channel), None),
                Op::Bytes(channel, bytes) => (hub.process(channel, &bytes), Some(channel)),
                Op::Message(channel, message, version) => {
                    (hub.process(channel, &message.to_bytes(version)), Some(channel))
                }
                Op::Add(id, media) => {
                    (hub.add_camera(id, "Camera", &media).unwrap_or_default(), None)
                }
                Op::Remove(id) => (hub.remove_camera(id), None),
                Op::Sample(id, stream, bytes) => (hub.sample(id, stream, &bytes), None),
                Op::SampleFailed(id, stream) => (hub.sample_failed(id, stream), None),
            };
            let holds = held(&hub);
            for (channel, bytes) in &out.sends {
                let read = ClientMessage::read(bytes);
                prop_assert!(read.is_ok(), "{:?} sent {:02x?}", op, bytes);
                let (version, message) = read.unwrap();
                prop_assert!(holds.contains(channel), "{:?} sent on ch={}", op, channel);
                if message == ClientMessage::SelectVersionRequest {
                    prop_assert_eq!(version, VERSION);
                    prop_assert_eq!(hub.enumerator.as_ref().map(|e| e.channel), Some(*channel));
                } else {
                    prop_assert_eq!(Some(version), version_before, "{:?}", op);
                }
                if let ClientMessage::ErrorResponse { code }
                | ClientMessage::SampleErrorResponse { code, .. } = message
                {
                    prop_assert!(version >= 2 || !code.version_2_only(), "{:?}", op);
                }
            }
            for closed in &out.closes {
                prop_assert!(!holds.contains(closed), "{:?} closed ch={} still held", op, closed);
            }
            if let Some(channel) = message_on {
                let wanted = out
                    .events
                    .iter()
                    .filter(|e| matches!(e, CameraEvent::SampleWanted { .. }))
                    .count();
                if devices_before.contains(&channel) {
                    prop_assert_eq!(out.sends.len() + wanted, 1, "{:?}: {:?}", op, out);
                } else {
                    prop_assert!(out.sends.is_empty(), "{:?}: {:?}", op, out);
                    if enumerator_before != Some(channel) {
                        prop_assert!(out.events.is_empty() && out.closes.is_empty());
                    }
                }
            }
            for event in &out.events {
                if let CameraEvent::Started { camera, media_type, .. } = event {
                    let shared = hub.cameras.iter().find(|c| c.id == *camera);
                    prop_assert!(shared.is_some_and(|c| c.media_types.contains(media_type)));
                }
            }
            prop_assert!(hub.cameras.len() <= MAX_CAMERAS);
            for camera in &hub.cameras {
                prop_assert!(!camera.media_types.is_empty());
                prop_assert!(camera.media_types.len() <= MAX_MEDIA_TYPES);
                let device = &camera.device;
                prop_assert!(device.channels.len() <= MAX_CHANNELS_PER_CAMERA);
                // What is owed is owed on a channel still open, to a stream
                // that runs, within the camera's room for requests.
                prop_assert!(device.owed.len() <= MAX_OWED_SAMPLES as usize);
                prop_assert!(device.owed.is_empty() || device.streaming.is_some());
                for on in &device.owed {
                    prop_assert!(device.channels.iter().any(|c| c.id == *on));
                }
                // A stream runs only while the camera is activated.
                prop_assert!(device.streaming.is_none() || device.activated());
            }
            prop_assert!(hub.cameras.is_empty() || hub.ready());
        }
    }
}
