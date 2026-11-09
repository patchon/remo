//! Characterization of network auto-detection (MS-RDPBCGR 2.2.14) through the
//! crate's public API: the request/response exchange a frontend never sees but
//! `RdpSession::login` depends on.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use proptest::prelude::*;
use remo_core::protocol::autodetect::{
    build_bw_results, build_rtt_response, is_request, parse_request, AutoDetect,
    NetworkCharacteristics, Request, SEC_AUTODETECT_REQ, SEC_AUTODETECT_RSP,
};
use remo_core::testing::{
    autodetect_request, fastpath_pointer_hide, mcs_indication, options, sent_on_channel,
    static_channel, Harness, Script, DRDYNVC_CHANNEL, MSG_CHANNEL,
};
use remo_core::{RdpError, RdpEvent, RdpSession};
use std::future::Future;
use std::task::{Context, Poll, Waker};
use std::time::Duration;
use web_time::Instant;

fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = std::pin::pin!(fut);
    match fut.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("the scripted session waited"),
    }
}

const RTT_CONNECT_TIME: u16 = 0x1001;
const BW_START_CONNECT_TIME: u16 = 0x1014;
const BW_PAYLOAD: u16 = 0x0002;
const BW_STOP_CONNECT_TIME: u16 = 0x002B;
const RTT_CONTINUOUS: u16 = 0x0001;
const BW_START_CONTINUOUS: u16 = 0x0014;
const BW_STOP_CONTINUOUS: u16 = 0x0429;

#[test]
fn constants_are_the_security_header_flags() {
    assert_eq!(SEC_AUTODETECT_REQ, 0x1000);
    assert_eq!(SEC_AUTODETECT_RSP, 0x2000);
    assert!(is_request(&autodetect_request(0, RTT_CONNECT_TIME, None)));
    assert!(!is_request(&build_rtt_response(0)));
}

#[test]
fn a_connect_time_measurement_from_start_to_finish() {
    let mut ad = AutoDetect::new();
    let t0 = Instant::now();

    let rtt = ad
        .handle_at(&autodetect_request(1, RTT_CONNECT_TIME, None), t0)
        .unwrap();
    assert_eq!(rtt, Some(build_rtt_response(1)));

    assert_eq!(
        ad.handle_at(&autodetect_request(2, BW_START_CONNECT_TIME, None), t0)
            .unwrap(),
        None
    );
    for seq in 3..6 {
        assert_eq!(
            ad.handle_at(
                &autodetect_request(seq, BW_PAYLOAD, Some(1000)),
                t0 + Duration::from_millis(u64::from(seq))
            )
            .unwrap(),
            None
        );
    }
    let results = ad
        .handle_at(
            &autodetect_request(6, BW_STOP_CONNECT_TIME, Some(500)),
            t0 + Duration::from_millis(25),
        )
        .unwrap();
    // MS-RDPBCGR 3.2.5.14, "Network Characteristics Detection": a payload, and
    // the connect-time stop, count their payloadLength plus their 8 bytes of
    // header fields.
    assert_eq!(
        results,
        Some(build_bw_results(6, true, 25, 3 * (1000 + 8) + (500 + 8)))
    );
}

/// PROTO-010 (audit 2026-10-22): grd measures the link all session long with
/// continuous measurements (start 0x0014, stop 0x0429), and the session
/// answered every one with 0 bytes, since only payload PDUs were counted and
/// a continuous measurement sends none. Every byte the server sends between
/// the start and the stop counts (MS-RDPBCGR "Network Characteristics
/// Detection"), on any channel or fast-path, after any RDP security header:
/// the 4 bytes of a message-channel PDU's are left out.
#[test]
fn a_continuous_measurement_counts_what_the_session_received() {
    let script = Script {
        msg_channel: Some(MSG_CHANNEL),
        ..Script::default()
    };
    let (server, transport) = Harness::new(&script.complete());
    let mut rdp = block_on(RdpSession::login(transport, &options())).expect("the scripted login");
    let mut next = || match block_on(std::future::poll_fn(|cx| {
        let mut fut = std::pin::pin!(rdp.recv_event());
        Poll::Ready(fut.as_mut().poll(cx))
    })) {
        Poll::Ready(event) => Some(event.expect("recv_event")),
        Poll::Pending => None,
    };
    assert!(matches!(next(), Some(RdpEvent::Ready)));
    while next().is_some() {}
    server.drain_sent();

    server.push(&mcs_indication(
        MSG_CHANNEL,
        &autodetect_request(1, BW_START_CONTINUOUS, None),
    ));
    let dvc = [0x50, 9, 1, 2, 3, 4, 5, 6, 7, 8];
    server.push(&static_channel(DRDYNVC_CHANNEL, &dvc));
    server.push(&fastpath_pointer_hide());
    let rtt = autodetect_request(2, RTT_CONTINUOUS, None);
    server.push(&mcs_indication(MSG_CHANNEL, &rtt));
    server.push(&mcs_indication(
        MSG_CHANNEL,
        &autodetect_request(3, BW_STOP_CONTINUOUS, None),
    ));
    while next().is_some() {}

    let answers = sent_on_message_channel(&server.sent());
    // The drdynvc PDU is its CHANNEL_PDU_HEADER and data, the fast-path
    // pointer update its updateHeader and size (3 bytes), and the RTT
    // request its fields behind the security header.
    let counted = (8 + dvc.len()) + 3 + (rtt.len() - 4);
    assert_eq!(answers.len(), 2, "the RTT answer and the results");
    let results = &answers[1];
    assert_eq!(
        &results[8..10],
        &0x000Bu16.to_le_bytes(),
        "continuous results"
    );
    let byte_count = u32::from_le_bytes([results[14], results[15], results[16], results[17]]);
    assert_eq!(byte_count as usize, counted);
    // The next measurement starts from nothing.
    server.drain_sent();
    server.push(&mcs_indication(
        MSG_CHANNEL,
        &autodetect_request(4, BW_START_CONTINUOUS, None),
    ));
    server.push(&mcs_indication(
        MSG_CHANNEL,
        &autodetect_request(5, BW_STOP_CONTINUOUS, None),
    ));
    while next().is_some() {}
    let results = sent_on_message_channel(&server.sent());
    assert_eq!(&results[0][14..18], &0u32.to_le_bytes());
}

/// What the client sent on the message channel, each Send Data Request's
/// user data.
fn sent_on_message_channel(frames: &[Vec<u8>]) -> Vec<Vec<u8>> {
    // `sent_on_channel` reads a static channel's CHANNEL_PDU_HEADER, which a
    // message-channel PDU does not have: its 8 bytes come back as the
    // header and the rest as data.
    sent_on_channel(frames, MSG_CHANNEL)
        .into_iter()
        .map(|chunk| {
            let mut pdu = chunk.length.to_le_bytes().to_vec();
            pdu.extend_from_slice(&chunk.flags.to_le_bytes());
            pdu.extend_from_slice(&chunk.data);
            pdu
        })
        .collect()
}

#[test]
fn parse_request_classifies_every_defined_type() {
    assert_eq!(
        parse_request(&autodetect_request(1, 0x0001, None)).unwrap(),
        Request::RttMeasure {
            seq: 1,
            connect_time: false
        }
    );
    assert_eq!(
        parse_request(&autodetect_request(2, 0x0114, None)).unwrap(),
        Request::BwStart {
            seq: 2,
            continuous: false
        }
    );
    assert_eq!(
        parse_request(&autodetect_request(3, 0x0629, None)).unwrap(),
        Request::BwStop {
            seq: 3,
            connect_time: false,
            payload_len: 0
        }
    );
    // A Network Characteristics Result carries its type's fields
    // (2.2.14.1.5): 0x0880 the bandwidth and the average round trip.
    let mut netchar = autodetect_request(4, 0x0880, None);
    for field in [121_320u32, 41] {
        netchar.extend_from_slice(&field.to_le_bytes());
    }
    assert_eq!(
        parse_request(&netchar).unwrap(),
        Request::NetCharResult {
            seq: 4,
            network: NetworkCharacteristics {
                base_rtt_ms: None,
                bandwidth_kbps: Some(121_320),
                average_rtt_ms: 41,
            },
        }
    );
    assert_eq!(
        parse_request(&autodetect_request(5, 0x0777, None)).unwrap(),
        Request::Unknown {
            seq: 5,
            request_type: 0x0777
        }
    );
}

#[test]
fn malformed_requests_are_protocol_errors() {
    let mut ad = AutoDetect::default();
    let mut response_typed = autodetect_request(1, RTT_CONNECT_TIME, None);
    response_typed[5] = 1;
    for bad in [
        vec![],
        autodetect_request(1, RTT_CONNECT_TIME, None)[..9].to_vec(),
        build_rtt_response(1),
        response_typed,
        autodetect_request(1, BW_PAYLOAD, None),
        // A Network Characteristics Result without its fields.
        autodetect_request(4, 0x0880, None),
    ] {
        assert!(matches!(ad.handle(&bad), Err(RdpError::Protocol(_))));
    }
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..48)) {
        let mut ad = AutoDetect::new();
        let _ = is_request(&data);
        let parsed = parse_request(&data);
        let handled = ad.handle(&data);
        prop_assert_eq!(parsed.is_ok(), handled.is_ok());
    }
}
