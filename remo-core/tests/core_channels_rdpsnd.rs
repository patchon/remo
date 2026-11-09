//! Characterization of `RdpsndHandler` through the crate's public API
//! (MS-RDPEA 2.2): the server-to-client audio exchange as a frontend drives it.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use proptest::prelude::*;
use remo_core::protocol::rdpsnd::RdpsndHandler;

const SNDC_WAVE: u8 = 0x02;
const SNDC_WAVECONFIRM: u8 = 0x05;
const SNDC_TRAINING: u8 = 0x06;
const SNDC_FORMATS: u8 = 0x07;
const SNDC_QUALITYMODE: u8 = 0x0C;
const SNDC_WAVE2: u8 = 0x0D;

/// SNDPROLOG (2.2.1) around a body.
fn pdu(msg_type: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![msg_type, 0];
    out.extend_from_slice(&(body.len() as u16).to_le_bytes());
    out.extend_from_slice(body);
    out
}

/// AUDIO_FORMAT (2.2.2.1.1) for PCM without extra data.
fn pcm_format(channels: u16, rate: u32, bits: u16) -> Vec<u8> {
    let mut f = Vec::new();
    f.extend_from_slice(&1u16.to_le_bytes()); // WAVE_FORMAT_PCM
    f.extend_from_slice(&channels.to_le_bytes());
    f.extend_from_slice(&rate.to_le_bytes());
    f.extend_from_slice(&(rate * u32::from(channels) * u32::from(bits) / 8).to_le_bytes());
    f.extend_from_slice(&(channels * bits / 8).to_le_bytes());
    f.extend_from_slice(&bits.to_le_bytes());
    f.extend_from_slice(&0u16.to_le_bytes()); // cbSize
    f
}

/// Server Audio Formats PDU (2.2.2.1).
fn server_formats(formats: &[Vec<u8>], version: u16) -> Vec<u8> {
    let mut body = vec![0u8; 14];
    body.extend_from_slice(&(formats.len() as u16).to_le_bytes());
    body.push(0);
    body.extend_from_slice(&version.to_le_bytes());
    body.push(0);
    for f in formats {
        body.extend_from_slice(f);
    }
    pdu(SNDC_FORMATS, &body)
}

fn wave_confirm(ts: u16, block: u8) -> Vec<u8> {
    let mut out = vec![SNDC_WAVECONFIRM, 0, 4, 0];
    out.extend_from_slice(&ts.to_le_bytes());
    out.push(block);
    out.push(0);
    out
}

fn negotiated() -> RdpsndHandler {
    let mut h = RdpsndHandler::new();
    h.process_data(&server_formats(&[pcm_format(2, 44100, 16)], 6));
    h
}

#[test]
fn format_negotiation_answers_with_client_formats_and_quality_mode() {
    let mut h = RdpsndHandler::new();
    let (resp, ev) = h.process_data(&server_formats(&[pcm_format(1, 22050, 8)], 6));
    assert!(ev.is_none());

    // Client Audio Formats (2.2.2.2)
    assert_eq!(resp[0], SNDC_FORMATS);
    let body_len = u16::from_le_bytes([resp[2], resp[3]]) as usize;
    assert_eq!(body_len, 20 + 18);
    let body = &resp[4..4 + body_len];
    assert_eq!(&body[0..4], &1u32.to_le_bytes(), "TSSNDCAPS_ALIVE");
    assert_eq!(
        u16::from_le_bytes([body[14], body[15]]),
        1,
        "wNumberOfFormats"
    );
    assert_eq!(u16::from_le_bytes([body[17], body[18]]), 6, "wVersion");
    assert_eq!(&body[20..], &pcm_format(1, 22050, 8)[..]);

    // Quality Mode (2.2.2.3), dynamic quality
    assert_eq!(
        &resp[4 + body_len..],
        &[SNDC_QUALITYMODE, 0, 4, 0, 0, 0, 0, 0]
    );
}

#[test]
fn training_is_echoed_back_as_a_confirm() {
    let mut h = negotiated();
    let (resp, ev) = h.process_data(&pdu(SNDC_TRAINING, &[0x10, 0x00, 0x00, 0x04]));
    assert_eq!(resp, [SNDC_TRAINING, 0, 4, 0, 0x10, 0x00, 0x00, 0x04]);
    assert!(ev.is_none());
}

#[test]
fn wave_info_plus_body_delivers_pcm_audio_in_the_negotiated_format() {
    let mut h = negotiated();
    let mut info = vec![0x01, 0x00, 0x00, 0x00, 0x05, 0, 0, 0];
    info.extend_from_slice(&[1, 2, 3, 4]);
    let (resp, ev) = h.process_data(&pdu(SNDC_WAVE, &info));
    assert!(resp.is_empty());
    assert!(ev.is_none());

    let (resp, ev) = h.process_data(&[0, 0, 0, 0, 5, 6, 7, 8]);
    assert_eq!(resp, wave_confirm(1, 5));
    let ev = ev.expect("audio");
    assert_eq!(ev.data, [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(ev.format.channels, 2);
    assert_eq!(ev.format.sample_rate, 44100);
    assert_eq!(ev.format.bits_per_sample, 16);
}

#[test]
fn wave2_delivers_audio_in_one_pdu() {
    let mut h = negotiated();
    let mut body = vec![0x02, 0x00, 0x00, 0x00, 0x09, 0, 0, 0, 0, 0, 0, 0];
    body.extend_from_slice(&[9, 9, 9]);
    let (resp, ev) = h.process_data(&pdu(SNDC_WAVE2, &body));
    assert_eq!(resp, wave_confirm(2, 9));
    assert_eq!(ev.expect("audio").data, [9, 9, 9]);
}

#[test]
fn audio_before_negotiation_is_confirmed_but_not_delivered() {
    let mut h = RdpsndHandler::new();
    let body = vec![0x02, 0x00, 0x00, 0x00, 0x09, 0, 0, 0, 0, 0, 0, 0, 1];
    let (resp, ev) = h.process_data(&pdu(SNDC_WAVE2, &body));
    assert_eq!(resp, wave_confirm(2, 9));
    assert!(ev.is_none());
}

proptest! {
    #[test]
    fn arbitrary_pdu_sequences_never_panic_and_replies_stay_bounded(
        pdus in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..96), 0..12),
    ) {
        let mut h = negotiated();
        for p in &pdus {
            let (resp, ev) = h.process_data(p);
            // The largest reply echoes every offered format, never more than the input.
            prop_assert!(resp.len() <= p.len() + 32);
            if let Some(ev) = ev {
                prop_assert!(ev.data.len() <= p.len() + 4);
            }
        }
    }
}
