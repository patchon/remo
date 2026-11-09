//! Fuzz-style properties for the login-path parsers through the public
//! API: BER, GCC, MCS Connect Response, NTLM CHALLENGE and the CredSSP
//! TSRequest reader. Each property asserts the function returns (Ok or
//! Err) instead of panicking on arbitrary and structurally mutated input.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod nla_support;

use nla_support::*;
use proptest::prelude::*;
use proptest::test_runner::TestRunner;
use remo_core::error::RdpError;
use remo_core::protocol::nla::cssp::Cssp;
use remo_core::protocol::nla::ntlm::Ntlm;
use remo_core::protocol::t125::ber;
use remo_core::protocol::t125::gcc::parse_gcc_response;
use remo_core::protocol::t125::mcs::McsClient;
use remo_core::protocol::tpkt::Tpkt;
use remo_core::protocol::x224::X224;

fn runner() -> TestRunner {
    TestRunner::new(ProptestConfig {
        cases: 512,
        ..ProptestConfig::default()
    })
}

/// TPKT + X.224 data header around an MCS PDU.
fn framed(mcs: &[u8]) -> Vec<u8> {
    let mut frame = vec![0x03, 0x00, 0, 0, 0x02, 0xF0, 0x80];
    frame.extend_from_slice(mcs);
    let len = frame.len() as u16;
    frame[2..4].copy_from_slice(&len.to_be_bytes());
    frame
}

fn mcs_client() -> (McsClient<Scripted>, Inbox) {
    let (transport, inbox, _) = Scripted::new();
    (McsClient::new(X224::new(Tpkt::new(transport))), inbox)
}

// ── BER

#[test]
fn ber_decoders_never_panic_on_arbitrary_bytes() {
    runner()
        .run(&prop::collection::vec(any::<u8>(), 0..32), |data| {
            for decoder in [
                (|d: &[u8], p: &mut usize| ber::decode_integer(d, p).map(|_| ()))
                    as fn(&[u8], &mut usize) -> Result<(), RdpError>,
                |d, p| ber::decode_octet_string(d, p).map(|_| ()),
            ] {
                let mut pos = 0;
                if decoder(&data, &mut pos).is_ok() {
                    prop_assert!(pos <= data.len());
                }
            }
            Ok(())
        })
        .unwrap();
}

#[test]
fn ber_truncated_sequence_at_every_offset_never_panics() {
    let mut seq = Vec::new();
    for v in [0, 1, 0x80, 0x8000, 0x80_0000, -1] {
        seq.extend_from_slice(&ber::encode_integer(v));
    }
    seq.extend_from_slice(&ber::encode_bool(true));
    seq.extend_from_slice(&ber::encode_octet_string(&[9; 5]));
    let full = ber::encode_sequence(&seq);
    for cut in 0..full.len() {
        let data = &full[..cut];
        let mut pos = 0;
        if pos < data.len() {
            pos += 1;
            if ber::decode_length(data, &mut pos).is_err() {
                continue;
            }
        }
        let _ = ber::decode_integer(data, &mut pos);
        let _ = ber::decode_octet_string(data, &mut pos);
    }
}

// `ber::decode_length`'s no-panic property is `decode_length_never_panics`
// in `ber.rs`, the one copy.

// ── GCC

#[test]
fn gcc_response_parser_never_panics_on_arbitrary_bytes() {
    runner()
        .run(&prop::collection::vec(any::<u8>(), 0..96), |data| {
            if let Ok(sd) = parse_gcc_response(&data) {
                // A parsed response always names its I/O channel, which takes
                // a Server Network Data block of at least eight bytes.
                prop_assert!(data.len() >= 8);
                prop_assert!(sd.channels.len() <= data.len() / 2);
            }
            Ok(())
        })
        .unwrap();
}

// ── MCS

#[test]
fn mcs_recv_data_never_panics_on_arbitrary_pdus() {
    runner()
        .run(&prop::collection::vec(any::<u8>(), 0..24), |pdu| {
            let (mut mcs, inbox) = mcs_client();
            feed(&inbox, &framed(&pdu));
            let _ = block_on(mcs.recv_data());
            Ok(())
        })
        .unwrap();
}

#[test]
fn mcs_connect_response_never_panics_on_arbitrary_bytes() {
    runner()
        .run(&prop::collection::vec(any::<u8>(), 0..48), |data| {
            let mut pdu = vec![0x7F, 0x66];
            pdu.extend_from_slice(&data);
            let (mut mcs, inbox) = mcs_client();
            feed(&inbox, &framed(&pdu));
            let _ = block_on(mcs.recv_connect_response());
            Ok(())
        })
        .unwrap();
}

// ── NTLM CHALLENGE

#[test]
fn ntlm_challenge_never_panics_on_arbitrary_bytes() {
    runner()
        .run(&prop::collection::vec(any::<u8>(), 0..160), |challenge| {
            let mut ntlm = Ntlm::with_rng_and_clock(
                "d",
                "u",
                "p",
                Box::new(FixedRng(vec![0; 24])),
                Box::new(|| [0; 8]),
            );
            // The order a login runs in: a CHALLENGE answers this client's
            // NEGOTIATE, which a MIC covers (MS-NLMP 3.1.5.1.2).
            let _ = ntlm.get_negotiate_message();
            // MS-NLMP 2.2.1.2: 48 fixed bytes, 8 more when the Version flag
            // is set, and the TargetInfo inside the message (SEC-06). On top
            // of that the flags the client cannot do without: UNICODE, SEAL,
            // EXTENDED_SESSIONSECURITY, 128 and KEY_EXCH (SEC-12).
            let well_formed = challenge.len() >= 48 && {
                let flags = u32::from_le_bytes([
                    challenge[20],
                    challenge[21],
                    challenge[22],
                    challenge[23],
                ]);
                let len = u64::from(u16::from_le_bytes([challenge[40], challenge[41]]));
                let offset = u64::from(u32::from_le_bytes([
                    challenge[44],
                    challenge[45],
                    challenge[46],
                    challenge[47],
                ]));
                (flags & 0x0200_0000 == 0 || challenge.len() >= 56)
                    && offset + len <= challenge.len() as u64
                    && flags & 0x6008_0021 == 0x6008_0021
            };
            match ntlm.get_authenticate_message(&challenge) {
                Ok(_) => prop_assert!(well_formed),
                Err(RdpError::Auth(_)) => prop_assert!(!well_formed),
                Err(e) => prop_assert!(false, "unexpected error {e}"),
            }
            Ok(())
        })
        .unwrap();
}

// ── CredSSP TSRequest reader (SEC-03: every DER length is bounds-checked)

#[test]
fn credssp_authenticate_never_panics_on_an_arbitrary_server_reply() {
    runner()
        .run(&prop::collection::vec(any::<u8>(), 0..48), |body| {
            let (transport, inbox, _) = Scripted::new();
            let mut cssp = Cssp::new(transport, "d", "u", "p");
            let mut reply = vec![0x30, body.len() as u8];
            reply.extend_from_slice(&body);
            feed(&inbox, &reply);
            let mut fut = Box::pin(cssp.authenticate(&[1; 8]));
            let _ = poll_once(&mut fut);
            Ok(())
        })
        .unwrap();
}

#[test]
fn credssp_challenge_ts_request_survives_truncation_at_every_offset() {
    let full = server_ts_request(6, &challenge_4_2_4_3(), &[]);
    for cut in 2..full.len() {
        let (transport, inbox, _) = Scripted::new();
        let mut cssp = Cssp::new(transport, "d", "u", "p");
        let mut reply = vec![0x30, (cut - 2) as u8];
        reply.extend_from_slice(&full[2..cut]);
        feed(&inbox, &reply);
        let mut fut = Box::pin(cssp.authenticate(&[1; 8]));
        let _ = poll_once(&mut fut);
    }
}
