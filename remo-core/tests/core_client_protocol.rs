//! The public protocol building blocks a frontend or a proxy can reach
//! directly: TPKT framing, the X.224 request builder, share headers, input
//! events, capability sets, licensing and the security header. Round trips
//! and fuzz-style inputs go through the crate's public API only.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use async_trait::async_trait;
use proptest::prelude::*;
use remo_core::protocol::lic::{Licensing, Step, STATUS_VALID_CLIENT};
use remo_core::protocol::pdu::caps::build_all_capabilities;
use remo_core::protocol::pdu::input::{
    build_keyboard_event, build_mouse_event, build_sync_event, hwheel_flags, wheel_flags,
    wrap_input_pdu, INPUT_EVENT_MOUSE, INPUT_EVENT_SCANCODE, KBDFLAGS_KEYUP, PTRFLAGS_HWHEEL,
    PTRFLAGS_WHEEL, WHEEL_ROTATION_MASK,
};
use remo_core::protocol::pdu::{
    ShareControlHeader, ShareDataHeader, PDUTYPE2_INPUT, PDUTYPE_DATAPDU,
};
use remo_core::protocol::sec::SEC_INFO_PKT;
use remo_core::protocol::tpkt::Tpkt;
use remo_core::protocol::x224::{
    build_connection_request, requested_protocols, PROTOCOL_HYBRID, PROTOCOL_RDP, PROTOCOL_SSL,
    X224,
};
use remo_core::protocol::Transport;
use remo_core::RdpError;
use std::collections::VecDeque;
use std::future::Future;
use std::task::{Context, Poll, Waker};

struct Scripted {
    inbox: VecDeque<u8>,
    sent: Vec<Vec<u8>>,
}

impl Scripted {
    fn new(inbox: &[u8]) -> Self {
        Scripted {
            inbox: inbox.iter().copied().collect(),
            sent: Vec::new(),
        }
    }
}

#[async_trait(?Send)]
impl Transport for Scripted {
    async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
        self.sent.push(data.to_vec());
        Ok(())
    }

    async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
        if self.inbox.len() < n {
            return Err(RdpError::Closed);
        }
        Ok(self.inbox.drain(..n).collect())
    }

    async fn close(&mut self) {}

    async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
        Ok(Vec::new())
    }
}

fn block_on<F: Future>(fut: F) -> F::Output {
    match Box::pin(fut)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("scripted transport never pends"),
    }
}

fn tpkt(payload: &[u8]) -> Vec<u8> {
    let len = (payload.len() + 4) as u16;
    let mut frame = vec![0x03, 0x00, (len >> 8) as u8, len as u8];
    frame.extend_from_slice(payload);
    frame
}

#[test]
fn tpkt_send_and_recv_are_inverse() {
    let mut sender = Tpkt::new(Scripted::new(&[]));
    block_on(sender.send(&[0xDE, 0xAD])).unwrap();
    let frame = sender.into_transport().sent.remove(0);
    assert_eq!(frame, [0x03, 0x00, 0x00, 0x06, 0xDE, 0xAD]);
    let mut receiver = Tpkt::new(Scripted::new(&frame));
    assert_eq!(
        block_on(receiver.recv()).unwrap(),
        (false, vec![0xDE, 0xAD])
    );
    assert!(matches!(block_on(receiver.recv()), Err(RdpError::Closed)));
}

#[test]
fn tpkt_recv_distinguishes_fastpath_frames() {
    let mut receiver = Tpkt::new(Scripted::new(&[0x00, 0x04, 0xAA, 0xBB]));
    assert_eq!(block_on(receiver.recv()).unwrap(), (true, vec![0xAA, 0xBB]));
}

#[test]
fn x224_negotiates_the_protocol_the_server_selects() {
    for protocol in [PROTOCOL_SSL, PROTOCOL_HYBRID] {
        let mut cc = vec![
            0x0E, 0xD0, 0x00, 0x00, 0x12, 0x34, 0x00, 0x02, 0x00, 0x08, 0x00,
        ];
        cc.extend_from_slice(&protocol.to_le_bytes());
        let mut x = X224::new(Tpkt::new(Scripted::new(&tpkt(&cc))));
        assert_eq!(x.selected_protocol(), PROTOCOL_RDP);
        block_on(x.connect("alice", None, requested_protocols(false))).unwrap();
        assert_eq!(block_on(x.recv_confirm()).unwrap(), protocol);
        assert_eq!(x.selected_protocol(), protocol);
        let sent = x.into_tpkt().into_transport().sent;
        assert_eq!(
            sent[0],
            tpkt(&build_connection_request("alice", None, requested_protocols(false)).unwrap())
        );
    }
}

#[test]
fn x224_data_tpdus_wrap_and_unwrap_mcs_payloads() {
    let mut x = X224::new(Tpkt::new(Scripted::new(&tpkt(&[0x02, 0xF0, 0x80, 0x99]))));
    block_on(x.send(&[0x7F, 0x65])).unwrap();
    assert_eq!(block_on(x.recv()).unwrap(), (false, vec![0x99]));
    let sent = x.into_tpkt().into_transport().sent;
    assert_eq!(
        sent[0],
        [0x03, 0x00, 0x00, 0x09, 0x02, 0xF0, 0x80, 0x7F, 0x65]
    );
}

#[test]
fn an_input_pdu_assembles_from_the_public_builders() {
    let events = [
        build_keyboard_event(0, 0x1E),
        build_keyboard_event(KBDFLAGS_KEYUP, 0x1E),
        build_mouse_event(wheel_flags(120), 0, 0),
        build_mouse_event(hwheel_flags(-120), 0, 0),
        build_sync_event(0x04),
    ];
    let body = wrap_input_pdu(&events);
    let inner = [
        ShareDataHeader::build(1, PDUTYPE2_INPUT, body.len()),
        body.clone(),
    ]
    .concat();
    let pdu = [
        ShareControlHeader::build(PDUTYPE_DATAPDU, 1004, inner.len()),
        inner,
    ]
    .concat();
    let mut pos = 0;
    let sch = ShareControlHeader::parse(&pdu, &mut pos).unwrap();
    assert_eq!(sch.total_length as usize, pdu.len());
    let sdh = ShareDataHeader::parse(&pdu, &mut pos).unwrap();
    assert_eq!(sdh.pdu_type2, PDUTYPE2_INPUT);
    assert_eq!(&pdu[pos..], &body[..]);
    assert_eq!(&body[..2], &5u16.to_le_bytes());
    let types: Vec<u16> = events
        .iter()
        .map(|e| u16::from_le_bytes([e[4], e[5]]))
        .collect();
    assert_eq!(
        types,
        [
            INPUT_EVENT_SCANCODE,
            INPUT_EVENT_SCANCODE,
            INPUT_EVENT_MOUSE,
            INPUT_EVENT_MOUSE,
            0
        ]
    );
    assert_eq!(wheel_flags(120) & !WHEEL_ROTATION_MASK, PTRFLAGS_WHEEL);
    assert_eq!(hwheel_flags(-120) & !WHEEL_ROTATION_MASK, PTRFLAGS_HWHEEL);
}

#[test]
fn capability_sets_licensing_and_security_header_are_reachable() {
    let (caps, num) = build_all_capabilities(800, 600, 0x0409);
    assert_eq!(num, 21);
    assert!(!caps.is_empty());
    let valid = [0xFF, 0x03, 0x10, 0x00, 0x07, 0, 0, 0];
    let step = Licensing::new(None, &[], "alice").receive(&valid);
    assert!(matches!(step, Ok(Step::Done(None))));
    assert_eq!(STATUS_VALID_CLIENT, 7);
    assert_eq!(SEC_INFO_PKT.to_le_bytes(), [0x40, 0]);
}

proptest! {
    #[test]
    fn tpkt_round_trips_any_payload_through_the_public_types(
        payload in proptest::collection::vec(any::<u8>(), 0..1024),
    ) {
        let mut sender = Tpkt::new(Scripted::new(&[]));
        block_on(sender.send(&payload)).unwrap();
        let frame = sender.into_transport().sent.remove(0);
        let mut receiver = Tpkt::new(Scripted::new(&frame));
        prop_assert_eq!(block_on(receiver.recv()).unwrap(), (false, payload));
    }

    #[test]
    fn x224_recv_confirm_never_panics_on_arbitrary_frames(
        payload in proptest::collection::vec(any::<u8>(), 0..32),
    ) {
        let mut x = X224::new(Tpkt::new(Scripted::new(&tpkt(&payload))));
        let _ = block_on(x.recv_confirm());
    }

    #[test]
    fn share_headers_round_trip(
        pdu_type in 0u16..16,
        source in any::<u16>(),
        share_id in any::<u32>(),
        pdu_type2 in any::<u8>(),
        len in 0usize..1000,
    ) {
        let sch = ShareControlHeader::build(pdu_type, source, len);
        let sdh = ShareDataHeader::build(share_id, pdu_type2, len);
        let mut pos = 0;
        let a = ShareControlHeader::parse(&sch, &mut pos).unwrap();
        prop_assert_eq!((a.pdu_type, a.pdu_source, a.total_length as usize), (pdu_type, source, len + 6));
        let mut pos = 0;
        let b = ShareDataHeader::parse(&sdh, &mut pos).unwrap();
        prop_assert_eq!((b.share_id, b.pdu_type2, b.uncompressed_length as usize), (share_id, pdu_type2, len + 4));
    }

    #[test]
    fn license_and_share_parsers_never_panic(data in proptest::collection::vec(any::<u8>(), 0..24)) {
        let _ = Licensing::new(None, &[], "alice").receive(&data);
        let _ = ShareControlHeader::parse(&data, &mut 0);
        let _ = ShareDataHeader::parse(&data, &mut 0);
    }
}
