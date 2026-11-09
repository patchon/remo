//! Whether an audio format is agreed with the server, as a frontend hears it
//! through the crate's public API: `RdpEvent::AudioAgreed(true)` once a
//! Client Audio Formats and Version PDU listing a format has gone out on
//! `rdpsnd` or an audio dynamic channel (MS-RDPEA 1.3.2.1, 2.2.2.2), and
//! `AudioAgreed(false)` when no channel holds one any more. The page drew
//! the speaker on from what Connect asked for, whether or not a server ever
//! agreed a format (R3-11, RD-14 of docs/audit/2026-11-06-release-review/).

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use remo_core::testing::{
    options, rdpsnd_formats, rdpsnd_wave, sent_on_channel, static_channel, Harness, Script,
    Scripted, DRDYNVC_CHANNEL, RDPSND_CHANNEL,
};
use remo_core::{FollowRedirect, LoginOptions, RdpEvent, RdpSession, RedirectBudget};
use std::future::Future;
use std::task::{Context, Poll, Waker};

const SNDC_CLOSE: u8 = 0x01;
const SNDC_FORMATS: u8 = 0x07;
const WAVE_FORMAT_PCM: u16 = 0x0001;
const WAVE_FORMAT_ADPCM: u16 = 0x0002;
const AUDIO_DVC: &str = "AUDIO_PLAYBACK_DVC";
const AUDIO_LOSSY_DVC: &str = "AUDIO_PLAYBACK_LOSSY_DVC";
/// The dynamic channel id the scripted server opens audio on, in the
/// one-byte form of the DVC header's cbChId (MS-RDPEDYC 2.2.1).
const AUDIO_DVC_ID: u8 = 7;

fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = std::pin::pin!(fut);
    match fut.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("the scripted session waited"),
    }
}

/// A ready session over `script`, its `Ready` taken, and its server.
fn login(script: &Script, options: &LoginOptions) -> (Harness, RdpSession<Scripted>) {
    let (server, transport) = Harness::new(&script.complete());
    let mut rdp = block_on(RdpSession::login(transport, options)).expect("the scripted login");
    assert!(matches!(next(&mut rdp), Some(RdpEvent::Ready)));
    (server, rdp)
}

/// The session's next event, or `None` once it waits for the server.
fn next(rdp: &mut RdpSession<Scripted>) -> Option<RdpEvent> {
    let mut fut = Box::pin(rdp.recv_event());
    match fut.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(event) => Some(event.expect("recv_event")),
        Poll::Pending => None,
    }
}

/// What `next` said of the agreement: `Some(agreed)` for an
/// `AudioAgreed`, a panic naming anything else, `None` for a wait.
fn agreement(rdp: &mut RdpSession<Scripted>) -> Option<bool> {
    match next(rdp) {
        None => None,
        Some(RdpEvent::AudioAgreed(agreed)) => Some(agreed),
        Some(_) => panic!("an event other than AudioAgreed"),
    }
}

/// An RDPSND PDU (MS-RDPEA 2.2.1): SNDPROLOG then `body`.
fn rdpsnd_pdu(msg_type: u8, body: &[u8]) -> Vec<u8> {
    let mut p = vec![msg_type, 0];
    p.extend_from_slice(&(body.len() as u16).to_le_bytes());
    p.extend_from_slice(body);
    p
}

/// A Server Audio Formats PDU (MS-RDPEA 2.2.2.1), version 8, offering one
/// 16-bit stereo format at 44.1 kHz tagged `tag`: PCM is one this client
/// takes, ADPCM one it does not.
fn server_formats(tag: u16) -> Vec<u8> {
    let mut body = vec![0u8; 14]; // dwFlags, dwVolume, dwPitch, wDGramPort
    body.extend_from_slice(&1u16.to_le_bytes()); // wNumberOfFormats
    body.push(0); // cLastBlockConfirmed
    body.extend_from_slice(&8u16.to_le_bytes()); // wVersion
    body.push(0); // bPad
    body.extend_from_slice(&tag.to_le_bytes());
    body.extend_from_slice(&2u16.to_le_bytes()); // nChannels
    body.extend_from_slice(&44_100u32.to_le_bytes());
    body.extend_from_slice(&176_400u32.to_le_bytes());
    body.extend_from_slice(&4u16.to_le_bytes()); // nBlockAlign
    body.extend_from_slice(&16u16.to_le_bytes()); // wBitsPerSample
    body.extend_from_slice(&0u16.to_le_bytes()); // cbSize
    rdpsnd_pdu(SNDC_FORMATS, &body)
}

/// `pdu` on the `rdpsnd` static channel.
fn on_rdpsnd(pdu: &[u8]) -> Vec<u8> {
    static_channel(RDPSND_CHANNEL, pdu)
}

/// A DYNVC_CREATE_REQ (MS-RDPEDYC 2.2.2.1) for the audio channel `name` on
/// [`AUDIO_DVC_ID`].
fn open_audio_dvc(name: &str) -> Vec<u8> {
    let mut p = vec![0x10, AUDIO_DVC_ID];
    p.extend_from_slice(name.as_bytes());
    p.push(0);
    static_channel(DRDYNVC_CHANNEL, &p)
}

/// `pdu` in a DYNVC_DATA (2.2.3.2) on the audio dynamic channel.
fn on_audio_dvc(pdu: &[u8]) -> Vec<u8> {
    let mut p = vec![0x30, AUDIO_DVC_ID];
    p.extend_from_slice(pdu);
    static_channel(DRDYNVC_CHANNEL, &p)
}

/// A DYNVC_CLOSE (2.2.4) of the audio dynamic channel.
fn close_audio_dvc() -> Vec<u8> {
    static_channel(DRDYNVC_CHANNEL, &[0x40, AUDIO_DVC_ID])
}

/// The wNumberOfFormats of each Client Audio Formats and Version PDU
/// (2.2.2.2) in `messages`, the static channel's or the dynamic one's
/// with their DVC header taken off.
fn formats_answered(messages: impl IntoIterator<Item = Vec<u8>>) -> Vec<u16> {
    messages
        .into_iter()
        .filter(|m| m.first() == Some(&SNDC_FORMATS))
        .map(|m| u16::from_le_bytes([m[4 + 14], m[4 + 15]]))
        .collect()
}

/// What the session sent on `rdpsnd`, a message a chunk.
fn sent_on_rdpsnd(server: &Harness) -> Vec<Vec<u8>> {
    sent_on_channel(&server.sent(), RDPSND_CHANNEL)
        .into_iter()
        .map(|chunk| chunk.data)
        .collect()
}

/// What the session sent on the audio dynamic channel, DVC header off.
fn sent_on_audio_dvc(server: &Harness) -> Vec<Vec<u8>> {
    sent_on_channel(&server.sent(), DRDYNVC_CHANNEL)
        .into_iter()
        .filter(|chunk| chunk.data.starts_with(&[0x30, AUDIO_DVC_ID]))
        .map(|chunk| chunk.data[2..].to_vec())
        .collect()
}

/// The static channel's agreement is said once, when its answer listing a
/// format has gone out, and before the sound played in it; the same list
/// again, answered again, changes nothing and says nothing.
#[test]
fn the_static_channels_agreement_is_said_once_after_its_answer_and_before_its_sound() {
    let (server, mut rdp) = login(&Script::default(), &options());
    let mut bytes = rdpsnd_formats();
    bytes.extend(rdpsnd_wave(&[1, 2, 3, 4]));
    server.push(&bytes);

    assert!(matches!(next(&mut rdp), Some(RdpEvent::AudioAgreed(true))));
    assert_eq!(
        formats_answered(sent_on_rdpsnd(&server)),
        [1],
        "the answer listing the format went out before it was said"
    );
    assert!(matches!(
        next(&mut rdp),
        Some(RdpEvent::Audio { data, .. }) if data == [1, 2, 3, 4]
    ));
    assert_eq!(agreement(&mut rdp), None);

    server.push(&rdpsnd_formats());
    assert_eq!(agreement(&mut rdp), None, "agreed already: nothing to say");
    assert_eq!(formats_answered(sent_on_rdpsnd(&server)), [1, 1]);
}

/// An answer listing no format leaves none both sides support (2.2.2.2), so
/// nothing is said for one, and a later one ends an agreement: a new Server
/// Audio Formats PDU restarts the protocol (3.2.5.2.1.7).
#[test]
fn an_answer_listing_no_format_agrees_none_and_ends_an_agreement() {
    let (server, mut rdp) = login(&Script::default(), &options());
    server.push(&on_rdpsnd(&server_formats(WAVE_FORMAT_ADPCM)));
    assert_eq!(agreement(&mut rdp), None);
    assert_eq!(
        formats_answered(sent_on_rdpsnd(&server)),
        [0],
        "answered, empty"
    );

    server.push(&on_rdpsnd(&server_formats(WAVE_FORMAT_PCM)));
    assert_eq!(agreement(&mut rdp), Some(true));
    server.push(&on_rdpsnd(&server_formats(WAVE_FORMAT_ADPCM)));
    assert_eq!(agreement(&mut rdp), Some(false));
    assert_eq!(agreement(&mut rdp), None);
    assert_eq!(formats_answered(sent_on_rdpsnd(&server)), [0, 1, 0]);
}

/// A Close PDU says audio streaming has stopped (2.2.3.9): the agreement
/// stands, nothing is said, and a wave after it plays.
#[test]
fn a_close_pdu_says_nothing_of_the_agreement() {
    let (server, mut rdp) = login(&Script::default(), &options());
    server.push(&rdpsnd_formats());
    assert_eq!(agreement(&mut rdp), Some(true));
    server.push(&on_rdpsnd(&rdpsnd_pdu(SNDC_CLOSE, &[])));
    assert_eq!(agreement(&mut rdp), None);
    server.push(&rdpsnd_wave(&[9]));
    assert!(matches!(
        next(&mut rdp),
        Some(RdpEvent::Audio { data, .. }) if data == [9]
    ));
}

/// gnome-remote-desktop plays over `AUDIO_PLAYBACK_DVC` alone, and a session
/// whose static `rdpsnd` channel never speaks still has sound there: its
/// agreement is said once its answer has gone out, and its end when the
/// channel closes, which takes the list with it (MS-RDPEDYC 2.2.4).
#[test]
fn an_audio_dynamic_channels_agreement_ends_with_the_channel() {
    for name in [AUDIO_DVC, AUDIO_LOSSY_DVC] {
        let (server, mut rdp) = login(&Script::default(), &options());
        server.push(&open_audio_dvc(name));
        assert_eq!(agreement(&mut rdp), None, "{name}: open, nothing agreed");

        server.push(&on_audio_dvc(&server_formats(WAVE_FORMAT_PCM)));
        assert_eq!(agreement(&mut rdp), Some(true), "{name}");
        assert_eq!(
            formats_answered(sent_on_audio_dvc(&server)),
            [1],
            "{name}: the answer went out before it was said"
        );

        server.push(&close_audio_dvc());
        assert_eq!(agreement(&mut rdp), Some(false), "{name}: closed");
        assert_eq!(agreement(&mut rdp), None, "{name}");
    }
}

/// The session has sound while either channel holds an agreement, so one
/// channel's coming or going says nothing while the other holds one.
#[test]
fn the_session_is_agreed_while_either_channel_holds_a_list() {
    let (server, mut rdp) = login(&Script::default(), &options());
    server.push(&rdpsnd_formats());
    assert_eq!(agreement(&mut rdp), Some(true));

    server.push(&open_audio_dvc(AUDIO_DVC));
    server.push(&on_audio_dvc(&server_formats(WAVE_FORMAT_PCM)));
    server.push(&close_audio_dvc());
    assert_eq!(
        agreement(&mut rdp),
        None,
        "the static channel holds one throughout"
    );

    server.push(&open_audio_dvc(AUDIO_DVC));
    server.push(&on_audio_dvc(&server_formats(WAVE_FORMAT_PCM)));
    server.push(&on_rdpsnd(&server_formats(WAVE_FORMAT_ADPCM)));
    assert_eq!(
        agreement(&mut rdp),
        None,
        "the dynamic channel holds one now"
    );
    server.push(&close_audio_dvc());
    assert_eq!(agreement(&mut rdp), Some(false), "and then neither does");
}

/// A session that asked for no audio names no `rdpsnd` and refuses the
/// audio dynamic channels, so it never agrees a format and never says so.
#[test]
fn a_session_that_asked_for_no_audio_never_says_it() {
    let script = Script {
        channels: vec![DRDYNVC_CHANNEL],
        ..Script::default()
    };
    let mut quiet = options();
    quiet.audio = false;
    let (server, mut rdp) = login(&script, &quiet);
    server.push(&open_audio_dvc(AUDIO_DVC));
    server.push(&on_audio_dvc(&server_formats(WAVE_FORMAT_PCM)));
    assert_eq!(agreement(&mut rdp), None);
    assert!(
        formats_answered(sent_on_audio_dvc(&server)).is_empty(),
        "nothing answered on a refused channel"
    );
}

/// An agreement is a channel set up, which a server can make without
/// serving a desktop, so it does not end a run of redirections
/// (`RdpEvent::is_session_output`); the sound itself does.
#[test]
fn an_agreement_does_not_end_a_run_of_redirections() {
    for agreed in [true, false] {
        let event = RdpEvent::AudioAgreed(agreed);
        assert!(!event.is_session_output());
        let mut budget = RedirectBudget::new();
        assert!(matches!(budget.follow(), FollowRedirect::Follow(1)));
        budget.observe(&event);
        assert_eq!(budget.used(), 1, "the count survives");
    }
}
