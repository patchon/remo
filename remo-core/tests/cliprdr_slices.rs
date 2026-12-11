//! The clipboard's large messages leave in slices when the frontend asks for
//! that (`LoginOptions::clipboard_in_slices`,
//! docs/design/2026-11-23-a-paste-in-slices.md, 6): a message past one slice
//! waits in the session and leaves a slice a call of
//! `RdpSession::send_clipboard_slice`, each one send, so a frontend's other
//! work runs between them. What crosses is what crosses without the option,
//! byte for byte and in the same order on the channel.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use remo_core::testing::{
    block_on, options, poll_once, sent_on_channel, static_channel, Harness, Script, Scripted,
    SentChunk, CLIPRDR_CHANNEL, GRD_CLIPRDR_CAPS, RDPECLIP_4_1_2, RDPECLIP_4_1_6,
};
use remo_core::{
    unicode_text_len, ClipboardDirection, ClipboardEvent, ClipboardOffer, ClipboardText,
    ClipboardTextPieces, RdpEvent, RdpSession, CLIPBOARD_SLICE_BYTES, DEFAULT_CLIPBOARD_TEXT_BYTES,
};
use std::task::Poll;

/// A session that shares the clipboard, gnome-remote-desktop's
/// initialisation done, with or without its large messages in slices.
fn ready(in_slices: bool) -> (RdpSession<Scripted>, Harness) {
    let (server, transport) = Harness::new(&Script::with_clipboard(true).complete());
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::Both);
    o.clipboard_in_slices = in_slices;
    let mut rdp = block_on(RdpSession::login(transport, &o)).expect("the scripted login");
    for pdu in [&GRD_CLIPRDR_CAPS[..], &RDPECLIP_4_1_2, &RDPECLIP_4_1_6] {
        server.push(&static_channel(CLIPRDR_CHANNEL, pdu));
    }
    until_it_waits(&mut rdp);
    server.drain_sent();
    (rdp, server)
}

/// Drive the session until it waits for the server.
fn until_it_waits(rdp: &mut RdpSession<Scripted>) {
    loop {
        let mut event = Box::pin(rdp.recv_event());
        match poll_once(&mut event) {
            Poll::Ready(Ok(_)) => {}
            Poll::Ready(Err(e)) => panic!("recv_event failed: {e}"),
            Poll::Pending => return,
        }
    }
}

/// CLIPRDR_HEADER (MS-RDPECLIP 2.2.1) and `body`.
fn pdu(msg_type: u16, msg_flags: u16, body: &[u8]) -> Vec<u8> {
    let mut p = msg_type.to_le_bytes().to_vec();
    p.extend_from_slice(&msg_flags.to_le_bytes());
    p.extend_from_slice(&(body.len() as u32).to_le_bytes());
    p.extend_from_slice(body);
    p
}

/// The server's Format Data Request for CF_UNICODETEXT (2.2.5.1).
fn request_for_text() -> Vec<u8> {
    static_channel(CLIPRDR_CHANNEL, &pdu(0x0004, 0, &13u32.to_le_bytes()))
}

/// A server Format List of CF_UNICODETEXT alone, long names (2.2.3.1.2).
fn list_of_text() -> Vec<u8> {
    static_channel(CLIPRDR_CHANNEL, &pdu(0x0002, 0, &[13, 0, 0, 0, 0, 0]))
}

/// A text of lines whose CF_UNICODETEXT is `wire` bytes or a line under.
fn text_of(wire: usize) -> ClipboardText {
    let mut text = String::new();
    // The closing NUL, then each line as it is added.
    let mut bytes = 2;
    for line in 0usize.. {
        let next = format!("{line:06} a line of the pasted text, räksmörgås\n");
        let cost = unicode_text_len(&next) - 2;
        if bytes + cost > wire {
            break;
        }
        text.push_str(&next);
        bytes += cost;
    }
    assert_eq!(unicode_text_len(&text), bytes);
    ClipboardText::from(text)
}

/// Offer `text` and have the server ask for it: the session then owes the
/// text's Format Data Response. The record of what was sent is emptied
/// after the offer, so what is left is the answer alone.
fn offered_and_asked(rdp: &mut RdpSession<Scripted>, server: &Harness, text: &ClipboardText) {
    let outcome = block_on(rdp.share_clipboard_text(text)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    server.drain_sent();
    server.push(&request_for_text());
    until_it_waits(rdp);
}

/// The clipboard's chunks among what the client sent, the record emptied.
fn clipboard_chunks(server: &Harness) -> Vec<SentChunk> {
    sent_on_channel(&server.drain_sent(), CLIPRDR_CHANNEL)
}

/// The messages `chunks` carry, each put back together, held to MS-RDPBCGR
/// 3.1.5.2.1 on the way: FIRST opens a message, LAST closes it, every chunk
/// says the message's length, and no chunk of another message comes between.
fn messages(chunks: &[SentChunk]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut open: Option<Vec<u8>> = None;
    for chunk in chunks {
        if chunk.flags & 0x01 != 0 {
            assert!(open.is_none(), "a FIRST chunk inside another message");
            open = Some(Vec::new());
        }
        let message = open.as_mut().expect("a chunk outside any message");
        message.extend_from_slice(&chunk.data);
        if chunk.flags & 0x02 != 0 {
            let whole = open.take().expect("the message is open");
            assert_eq!(whole.len(), chunk.length as usize, "the announced length");
            out.push(whole);
        }
    }
    assert!(open.is_none(), "a message left open");
    out
}

#[test]
fn a_slice_is_forty_chunks() {
    // 40 chunks of 1,600 bytes, framed, are one send of at most 65,535
    // bytes, which in the browser is one websocket message.
    assert_eq!(CLIPBOARD_SLICE_BYTES, 64_000);
}

#[test]
fn without_the_option_an_answer_leaves_whole_as_it_did() {
    let (mut rdp, server) = ready(false);
    let text = text_of(DEFAULT_CLIPBOARD_TEXT_BYTES);
    offered_and_asked(&mut rdp, &server, &text);
    assert_eq!(rdp.clipboard_slices_waiting(), 0);
    let sent = messages(&clipboard_chunks(&server));
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].len(), 8 + unicode_text_len(text.as_str()));
    // And a slice asked for with nothing waiting sends nothing.
    block_on(rdp.send_clipboard_slice()).expect("nothing to send");
    assert!(server.sent().is_empty());
}

#[test]
fn with_the_option_an_answer_waits_and_leaves_a_slice_a_call() {
    let (mut whole, whole_server) = ready(false);
    let (mut rdp, server) = ready(true);
    let text = text_of(DEFAULT_CLIPBOARD_TEXT_BYTES);
    offered_and_asked(&mut whole, &whole_server, &text);
    let expected = clipboard_chunks(&whole_server);

    offered_and_asked(&mut rdp, &server, &text);
    // Nothing of the answer left with the request's read.
    assert!(clipboard_chunks(&server).is_empty());
    let message = 8 + unicode_text_len(text.as_str());
    let slices = message.div_ceil(CLIPBOARD_SLICE_BYTES);
    assert!(slices > 10, "a text at the cap is many slices");
    assert_eq!(rdp.clipboard_slices_waiting(), slices);

    let mut sent = Vec::new();
    for left in (0..slices).rev() {
        let sends = server.sends();
        block_on(rdp.send_clipboard_slice()).expect("the slice goes");
        assert_eq!(server.sends(), sends + 1, "a slice is one send");
        let chunks = clipboard_chunks(&server);
        assert!(chunks.len() <= 40, "{} chunks in a slice", chunks.len());
        assert!(
            chunks.iter().map(|c| c.data.len()).sum::<usize>() <= CLIPBOARD_SLICE_BYTES,
            "a slice past its bytes"
        );
        sent.extend(chunks);
        assert_eq!(rdp.clipboard_slices_waiting(), left);
    }
    // What crossed is what crosses without the option, chunk for chunk.
    assert_eq!(sent, expected);
    assert_eq!(messages(&sent).len(), 1);
}

/// Every clipboard event `recv_event` has until it waits for the server.
fn clipboard_events(rdp: &mut RdpSession<Scripted>) -> Vec<ClipboardEvent> {
    let mut out = Vec::new();
    loop {
        let mut event = Box::pin(rdp.recv_event());
        match poll_once(&mut event) {
            Poll::Ready(Ok(RdpEvent::Clipboard(e))) => out.push(e),
            Poll::Ready(Ok(_)) => {}
            Poll::Ready(Err(e)) => panic!("recv_event failed: {e}"),
            Poll::Pending => return out,
        }
    }
}

/// A frontend waiting in `recv_event` is brought out of it when a message
/// starts to wait: without that the slices would wait for the server's next
/// word, and the server for the slices.
#[test]
fn the_first_message_to_wait_is_said_and_no_other() {
    let (mut rdp, server) = ready(true);
    let text = text_of(4 * CLIPBOARD_SLICE_BYTES);
    let outcome = block_on(rdp.share_clipboard_text(&text)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    server.push(&request_for_text());
    assert_eq!(clipboard_events(&mut rdp), [ClipboardEvent::SlicesWaiting]);
    // A second message behind it says nothing more.
    server.push(&list_of_text());
    assert!(!clipboard_events(&mut rdp).contains(&ClipboardEvent::SlicesWaiting));
    while rdp.clipboard_slices_waiting() > 0 {
        block_on(rdp.send_clipboard_slice()).expect("the slice goes");
    }
    // The next to wait, with nothing waiting before it, is said again: a
    // newer text's answer, since the list above crossed the offer and left
    // it held, so the same text would be still offered and send nothing.
    let newer = text_of(3 * CLIPBOARD_SLICE_BYTES);
    let outcome = block_on(rdp.share_clipboard_text(&newer)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    server.push(&request_for_text());
    assert_eq!(clipboard_events(&mut rdp), [ClipboardEvent::SlicesWaiting]);

    // And never to a frontend that did not ask for slices.
    let (mut whole, whole_server) = ready(false);
    let outcome = block_on(whole.share_clipboard_text(&text)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    whole_server.push(&request_for_text());
    assert!(clipboard_events(&mut whole).is_empty());
}

#[test]
fn a_message_within_a_slice_goes_at_once_when_nothing_waits() {
    let (mut rdp, server) = ready(true);
    // The offer's Format List, and a short text's answer.
    let text = ClipboardText::from("a short text".to_string());
    let outcome = block_on(rdp.share_clipboard_text(&text)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    assert_eq!(messages(&clipboard_chunks(&server)).len(), 1, "the list");
    server.push(&request_for_text());
    until_it_waits(&mut rdp);
    assert_eq!(rdp.clipboard_slices_waiting(), 0);
    let sent = messages(&clipboard_chunks(&server));
    assert_eq!(sent.len(), 1, "the answer");
    assert_eq!(sent[0].len(), 8 + unicode_text_len(text.as_str()));
}

#[test]
fn a_message_that_comes_while_one_is_leaving_waits_behind_it() {
    let (mut rdp, server) = ready(true);
    let text = text_of(4 * CLIPBOARD_SLICE_BYTES);
    offered_and_asked(&mut rdp, &server, &text);
    let waiting = rdp.clipboard_slices_waiting();
    assert!(waiting >= 4);
    block_on(rdp.send_clipboard_slice()).expect("the first slice");
    let mut sent = clipboard_chunks(&server);

    // The server copies meanwhile: its list is answered OK (2.2.3.2), a
    // message of 8 bytes, which may not go among the answer's chunks.
    server.push(&list_of_text());
    until_it_waits(&mut rdp);
    assert!(
        clipboard_chunks(&server).is_empty(),
        "nothing of the channel's goes while a message is leaving"
    );
    assert!(rdp.clipboard_slices_waiting() >= waiting, "it waits behind");

    while rdp.clipboard_slices_waiting() > 0 {
        block_on(rdp.send_clipboard_slice()).expect("the slice goes");
        sent.extend(clipboard_chunks(&server));
    }
    let sent = messages(&sent);
    assert!(sent.len() >= 2, "{} messages", sent.len());
    assert_eq!(sent[0].len(), 8 + unicode_text_len(text.as_str()));
    // The Format List Response, CB_RESPONSE_OK.
    assert_eq!(sent[1], [0x03, 0, 0x01, 0, 0, 0, 0, 0]);
}

#[test]
fn input_goes_between_slices() {
    let (mut rdp, server) = ready(true);
    let text = text_of(4 * CLIPBOARD_SLICE_BYTES);
    offered_and_asked(&mut rdp, &server, &text);
    block_on(rdp.send_clipboard_slice()).expect("the first slice");
    server.drain_sent();
    // A key is sent at once, the answer still leaving.
    block_on(rdp.send_key_down(0, 0x1E)).expect("the key");
    let sent = server.drain_sent();
    assert_eq!(sent.len(), 1, "the key's one frame");
    assert!(sent_on_channel(&sent, CLIPRDR_CHANNEL).is_empty());
    assert!(rdp.clipboard_slices_waiting() > 0);
}

#[test]
fn an_offer_goes_behind_what_is_leaving_and_ahead_of_the_keys_after_it() {
    let (mut rdp, server) = ready(true);
    let first = text_of(4 * CLIPBOARD_SLICE_BYTES);
    offered_and_asked(&mut rdp, &server, &first);
    block_on(rdp.send_clipboard_slice()).expect("the first slice");
    let mut sent = clipboard_chunks(&server);

    // A second paste: its Format List has to reach the server before the
    // paste chord's keys, which the frontend sends straight after, so the
    // rest of what is leaving goes with the offer's call.
    let second = ClipboardText::from("the second paste".to_string());
    let outcome = block_on(rdp.share_clipboard_text(&second)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    assert_eq!(rdp.clipboard_slices_waiting(), 0);
    sent.extend(clipboard_chunks(&server));
    let sent = messages(&sent);
    assert_eq!(sent.len(), 2, "the first answer whole, then the list");
    assert_eq!(sent[0].len(), 8 + unicode_text_len(first.as_str()));
    // A Format List (msgType 2).
    assert_eq!(sent[1][..2], [0x02, 0x00]);
}

#[test]
fn follow_keeps_the_option() {
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::Both);
    o.clipboard_in_slices = true;
    assert!(
        o.follow(&remo_core::ServerRedirection::default())
            .clipboard_in_slices
    );
    assert!(!options().clipboard_in_slices, "off unless asked for");
}

/// A text handed over in pieces crosses as the text whole does: the same
/// Format List, and to the server's request the same answer, byte for byte.
#[test]
fn a_text_offered_in_pieces_crosses_as_the_text_whole() {
    let text = text_of(200_000);
    let (mut whole, whole_server) = ready(false);
    let outcome = block_on(whole.share_clipboard_text(&text)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    whole_server.push(&request_for_text());
    until_it_waits(&mut whole);

    let (mut cut, cut_server) = ready(false);
    let mut pieces = ClipboardTextPieces::new(DEFAULT_CLIPBOARD_TEXT_BYTES, 0);
    let mut rest = text.as_str();
    while !rest.is_empty() {
        // A cut every 4,999 bytes or so, at a character's boundary.
        let mut at = rest.len().min(4_999);
        while !rest.is_char_boundary(at) {
            at += 1;
        }
        let (piece, after) = rest.split_at(at);
        pieces.push(piece);
        rest = after;
    }
    assert_eq!(pieces.wire_len(), unicode_text_len(text.as_str()));
    let outcome = block_on(cut.share_clipboard_pieces(pieces)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    cut_server.push(&request_for_text());
    until_it_waits(&mut cut);

    let whole = messages(&clipboard_chunks(&whole_server));
    let cut = messages(&clipboard_chunks(&cut_server));
    assert_eq!(whole.len(), 2, "the list and the answer");
    assert!(whole == cut, "the pieces crossed as something else");
}

// A text's answer whose last chunk is held back
// (`LoginOptions::clipboard_end_held`): THE WORKAROUND FOR
// GNOME-REMOTE-DESKTOP'S FOUR SECONDS, docs/design/2026-11-24-a-text-that-arrives-late.md.
// gnome-remote-desktop drops an answer that completes more than 4 s after
// its request and asks again when the application pastes; an answer names
// no request (MS-RDPECLIP 2.2.5.2), so with all but the last chunk already
// there, the last chunk completes the answer to that second request.

/// [`ready`] with the large messages in slices and, for `held`, a text's
/// answer's last chunk held back; `clock` is the session's.
fn ready_with(held: bool, clock: Option<remo_core::Clock>) -> (RdpSession<Scripted>, Harness) {
    let (server, transport) = Harness::new(&Script::with_clipboard(true).complete());
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::Both);
    o.clipboard_in_slices = true;
    o.clipboard_end_held = held;
    o.clipboard_images = true;
    o.clock = clock;
    let mut rdp = block_on(RdpSession::login(transport, &o)).expect("the scripted login");
    for pdu in [&GRD_CLIPRDR_CAPS[..], &RDPECLIP_4_1_2, &RDPECLIP_4_1_6] {
        server.push(&static_channel(CLIPRDR_CHANNEL, pdu));
    }
    until_it_waits(&mut rdp);
    server.drain_sent();
    (rdp, server)
}

/// Every slice that may leave, sent: what crossed.
fn slices_sent(rdp: &mut RdpSession<Scripted>, server: &Harness) -> Vec<SentChunk> {
    let mut sent = Vec::new();
    while rdp.clipboard_slices_waiting() > 0 {
        block_on(rdp.send_clipboard_slice()).expect("the slice goes");
        sent.extend(clipboard_chunks(server));
    }
    sent
}

/// The chunks of `text`'s answer as a session without the workaround sends
/// them.
fn answer_chunks(text: &ClipboardText) -> Vec<SentChunk> {
    let (mut rdp, server) = ready_with(false, None);
    offered_and_asked(&mut rdp, &server, text);
    slices_sent(&mut rdp, &server)
}

#[test]
fn a_texts_answer_keeps_its_last_chunk_back_until_the_frontend_lets_it_go() {
    let text = text_of(4 * CLIPBOARD_SLICE_BYTES);
    let expected = answer_chunks(&text);
    let (last, body) = expected.split_last().expect("an answer of many chunks");

    let (mut rdp, server) = ready_with(true, None);
    offered_and_asked(&mut rdp, &server, &text);
    assert!(
        rdp.clipboard_end_held().is_none(),
        "nothing is held while the body leaves"
    );
    let sent = slices_sent(&mut rdp, &server);
    // Every chunk but the last, each as it crosses without the workaround.
    assert_eq!(sent, body);
    assert!(
        sent.iter().all(|c| c.flags & 0x02 == 0),
        "no LAST among them"
    );
    assert!(rdp.clipboard_end_held().is_some());
    // A slice asked for sends nothing: the end is not a slice's to send.
    block_on(rdp.send_clipboard_slice()).expect("nothing to send");
    assert!(server.sent().is_empty());

    let sends = server.sends();
    block_on(rdp.send_clipboard_end()).expect("the end goes");
    assert_eq!(server.sends(), sends + 1, "the end is one send");
    assert_eq!(clipboard_chunks(&server), std::slice::from_ref(last));
    assert!(rdp.clipboard_end_held().is_none());
    // And asked for again, nothing more.
    block_on(rdp.send_clipboard_end()).expect("nothing to send");
    assert!(server.sent().is_empty());
}

#[test]
fn the_held_end_says_when_its_request_was_read() {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;
    let now = Rc::new(Cell::new(Duration::from_millis(1_000)));
    let read = Rc::clone(&now);
    let (mut rdp, server) = ready_with(true, Some(Rc::new(move || read.get())));
    let text = text_of(4 * CLIPBOARD_SLICE_BYTES);
    let outcome = block_on(rdp.share_clipboard_text(&text)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    now.set(Duration::from_millis(1_500));
    server.push(&request_for_text());
    until_it_waits(&mut rdp);
    // The slices leave later; the answer's age is counted from the request.
    now.set(Duration::from_millis(9_000));
    slices_sent(&mut rdp, &server);
    let held = rdp.clipboard_end_held().expect("the end is held");
    assert_eq!(held.asked, Some(Duration::from_millis(1_500)));

    // A session with no clock holds the end and says no time.
    let (mut rdp, server) = ready_with(true, None);
    offered_and_asked(&mut rdp, &server, &text);
    slices_sent(&mut rdp, &server);
    assert_eq!(rdp.clipboard_end_held().expect("held").asked, None);
}

/// The departure the workaround states: gnome-remote-desktop asks again
/// only once it has stopped waiting for its first request, so the held end
/// is that second request's answer, and the text is not sent again.
#[test]
fn a_request_for_the_text_while_its_end_is_held_gets_the_end_and_no_second_answer() {
    let text = text_of(4 * CLIPBOARD_SLICE_BYTES);
    let expected = answer_chunks(&text);
    let (mut rdp, server) = ready_with(true, None);
    offered_and_asked(&mut rdp, &server, &text);
    let mut sent = slices_sent(&mut rdp, &server);
    assert!(rdp.clipboard_end_held().is_some());

    server.push(&request_for_text());
    until_it_waits(&mut rdp);
    let after = clipboard_chunks(&server);
    assert_eq!(after.len(), 1, "the end alone, at the request's read");
    sent.extend(after);
    assert_eq!(
        sent, expected,
        "one answer, as it crosses without the workaround"
    );
    assert!(rdp.clipboard_end_held().is_none());
    assert_eq!(rdp.clipboard_slices_waiting(), 0, "no second answer waits");

    // The request after that finds no answer under way and is answered whole,
    // its own end held as the first's was.
    server.push(&request_for_text());
    until_it_waits(&mut rdp);
    let again = slices_sent(&mut rdp, &server);
    assert_eq!(again.len(), expected.len() - 1);
    assert!(rdp.clipboard_end_held().is_some());
}

/// Asked again while the body is still leaving: the server waits now, so the
/// answer under way leaves whole, its end with it, and once.
#[test]
fn a_request_while_the_answer_is_leaving_lets_it_leave_whole_and_once() {
    let text = text_of(4 * CLIPBOARD_SLICE_BYTES);
    let expected = answer_chunks(&text);
    let (mut rdp, server) = ready_with(true, None);
    offered_and_asked(&mut rdp, &server, &text);
    block_on(rdp.send_clipboard_slice()).expect("the first slice");
    let mut sent = clipboard_chunks(&server);

    server.push(&request_for_text());
    until_it_waits(&mut rdp);
    sent.extend(slices_sent(&mut rdp, &server));
    assert_eq!(sent, expected);
    assert!(rdp.clipboard_end_held().is_none());
}

/// A channel's messages may not share their chunks (MS-RDPBCGR 3.1.5.2.1),
/// so whatever else the channel has to send first sends the end.
#[test]
fn anything_else_the_channel_sends_goes_behind_the_end() {
    let text = text_of(4 * CLIPBOARD_SLICE_BYTES);
    let (mut rdp, server) = ready_with(true, None);
    offered_and_asked(&mut rdp, &server, &text);
    let mut sent = slices_sent(&mut rdp, &server);
    assert!(rdp.clipboard_end_held().is_some());

    // The server copies: its list is answered OK (2.2.3.2).
    server.push(&list_of_text());
    until_it_waits(&mut rdp);
    sent.extend(slices_sent(&mut rdp, &server));
    sent.extend(clipboard_chunks(&server));
    let sent = messages(&sent);
    assert_eq!(sent.len(), 2, "the answer whole, then the list's answer");
    assert_eq!(sent[0].len(), 8 + unicode_text_len(text.as_str()));
    assert_eq!(sent[1], [0x03, 0, 0x01, 0, 0, 0, 0, 0]);
    assert!(rdp.clipboard_end_held().is_none());
}

#[test]
fn an_offer_sends_the_held_end_ahead_of_its_list() {
    let first = text_of(4 * CLIPBOARD_SLICE_BYTES);
    let (mut rdp, server) = ready_with(true, None);
    offered_and_asked(&mut rdp, &server, &first);
    let mut sent = slices_sent(&mut rdp, &server);
    assert!(rdp.clipboard_end_held().is_some());

    let second = ClipboardText::from("the second paste".to_string());
    let outcome = block_on(rdp.share_clipboard_text(&second)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    sent.extend(clipboard_chunks(&server));
    let sent = messages(&sent);
    assert_eq!(sent.len(), 2, "the first answer whole, then the list");
    assert_eq!(sent[0].len(), 8 + unicode_text_len(first.as_str()));
    assert_eq!(sent[1][..2], [0x02, 0x00]);
    assert!(rdp.clipboard_end_held().is_none());
}

/// An end is held only while nothing waits behind it: a message that came
/// while the body was leaving would be kept from the server with it.
#[test]
fn an_answer_with_a_message_behind_it_leaves_whole() {
    let text = text_of(4 * CLIPBOARD_SLICE_BYTES);
    let (mut rdp, server) = ready_with(true, None);
    offered_and_asked(&mut rdp, &server, &text);
    block_on(rdp.send_clipboard_slice()).expect("the first slice");
    let mut sent = clipboard_chunks(&server);
    server.push(&list_of_text());
    until_it_waits(&mut rdp);
    sent.extend(slices_sent(&mut rdp, &server));
    assert!(rdp.clipboard_end_held().is_none());
    assert_eq!(messages(&sent).len(), 2);
}

#[test]
fn a_text_within_a_slice_and_a_session_without_slices_hold_nothing() {
    // Within a slice the answer goes at once, whole.
    let (mut rdp, server) = ready_with(true, None);
    let short = ClipboardText::from("a short text".to_string());
    offered_and_asked(&mut rdp, &server, &short);
    assert_eq!(messages(&clipboard_chunks(&server)).len(), 1);
    assert!(rdp.clipboard_end_held().is_none());

    // The option means nothing to a session that sends every message whole.
    let (server, transport) = Harness::new(&Script::with_clipboard(true).complete());
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::Both);
    o.clipboard_end_held = true;
    let mut rdp = block_on(RdpSession::login(transport, &o)).expect("the scripted login");
    for pdu in [&GRD_CLIPRDR_CAPS[..], &RDPECLIP_4_1_2, &RDPECLIP_4_1_6] {
        server.push(&static_channel(CLIPRDR_CHANNEL, pdu));
    }
    until_it_waits(&mut rdp);
    server.drain_sent();
    let text = text_of(4 * CLIPBOARD_SLICE_BYTES);
    offered_and_asked(&mut rdp, &server, &text);
    assert_eq!(messages(&clipboard_chunks(&server)).len(), 1);
    assert!(rdp.clipboard_end_held().is_none());
}

#[test]
fn follow_keeps_the_held_end_and_it_is_off_unless_asked_for() {
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::Both);
    o.clipboard_in_slices = true;
    o.clipboard_end_held = true;
    assert!(
        o.follow(&remo_core::ServerRedirection::default())
            .clipboard_end_held
    );
    assert!(!options().clipboard_end_held);
}

// The same workaround for an image, and for an answer no paste follows
// (docs/design/2026-11-24-a-text-that-arrives-late.md, 10 and 11).

/// The id this client lists `image/png` under, and CF_DIB's.
const PNG_MIME_ID: u32 = 0xD011;
const CF_DIB: u32 = 8;

/// The server's Format Data Request for `format`.
fn request_for(format: u32) -> Vec<u8> {
    static_channel(CLIPRDR_CHANNEL, &pdu(0x0004, 0, &format.to_le_bytes()))
}

/// An offer of a picture of one pixel whose PNG is `bytes` long: the start
/// of a PNG (PNG 5.2, 11.2.1) and filler, which core passes through as it is.
fn image_of(bytes: usize) -> remo_core::ClipboardImageOffer {
    let mut png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&1u32.to_be_bytes());
    png.extend_from_slice(&1u32.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    png.resize(bytes, 0x5A);
    remo_core::ClipboardImageOffer::new(png, 1, 1, vec![0; 4]).expect("one pixel")
}

/// gnome-remote-desktop asks for an offered picture's PNG as it is offered
/// and serves the paste from that (measured on 51.0), so a picture that
/// takes over its four seconds dies as a text does, and is kept the same
/// way: its last chunk for the request the paste makes.
#[test]
fn an_images_answer_keeps_its_last_chunk_as_a_texts_does() {
    let bytes = 4 * CLIPBOARD_SLICE_BYTES;
    let (mut rdp, server) = ready_with(true, None);
    let outcome = block_on(rdp.share_clipboard_image(image_of(bytes))).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    server.drain_sent();
    server.push(&request_for(PNG_MIME_ID));
    until_it_waits(&mut rdp);
    let mut sent = slices_sent(&mut rdp, &server);
    assert!(
        sent.iter().all(|c| c.flags & 0x02 == 0),
        "no LAST among them"
    );
    assert!(rdp.clipboard_end_held().is_some());

    // Asked for again, as the paste asks: the end, and no second answer.
    server.push(&request_for(PNG_MIME_ID));
    until_it_waits(&mut rdp);
    let after = clipboard_chunks(&server);
    assert_eq!(after.len(), 1, "the end alone");
    sent.extend(after);
    let sent = messages(&sent);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].len(), 8 + bytes);
    assert_eq!(rdp.clipboard_slices_waiting(), 0);
    assert!(rdp.clipboard_end_held().is_none());
}

/// An answer names no request, so a held end taken for a request for
/// another format would be read as that format: asked for another, the end
/// goes first, as for anything else the channel sends, and the request gets
/// its own answer.
#[test]
fn a_request_for_another_format_sends_the_held_end_and_gets_its_own_answer() {
    let bytes = 4 * CLIPBOARD_SLICE_BYTES;
    let (mut rdp, server) = ready_with(true, None);
    let outcome = block_on(rdp.share_clipboard_image(image_of(bytes))).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    server.drain_sent();
    server.push(&request_for(PNG_MIME_ID));
    until_it_waits(&mut rdp);
    let mut sent = slices_sent(&mut rdp, &server);
    assert!(rdp.clipboard_end_held().is_some());

    server.push(&request_for(CF_DIB));
    until_it_waits(&mut rdp);
    sent.extend(slices_sent(&mut rdp, &server));
    sent.extend(clipboard_chunks(&server));
    let sent = messages(&sent);
    assert_eq!(sent.len(), 2, "the PNG whole, then the bitmap");
    assert_eq!(sent[0].len(), 8 + bytes);
    // A Format Data Response OK, the DIB of one pixel: a header of 40 bytes
    // and 4 of pixels.
    assert_eq!(sent[1][..4], [0x05, 0, 0x01, 0]);
    assert_eq!(sent[1].len(), 8 + 40 + 4);
    assert!(rdp.clipboard_end_held().is_none());
}

/// A request that comes before any key or button since the offer went is
/// the desktop's own early read: no application the person watches waits on
/// it. One that comes after a key may be a paste's.
#[test]
fn the_held_end_says_whether_its_request_came_before_any_key() {
    let text = text_of(4 * CLIPBOARD_SLICE_BYTES);
    let (mut rdp, server) = ready_with(true, None);
    offered_and_asked(&mut rdp, &server, &text);
    slices_sent(&mut rdp, &server);
    assert!(rdp.clipboard_end_held().expect("held").early);

    let (mut rdp, server) = ready_with(true, None);
    let outcome = block_on(rdp.share_clipboard_text(&text)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    block_on(rdp.send_key_down(0, 0x1D)).expect("the key");
    server.push(&request_for_text());
    until_it_waits(&mut rdp);
    slices_sent(&mut rdp, &server);
    assert!(!rdp.clipboard_end_held().expect("held").early);

    // A key before the offer is no key since it.
    let (mut rdp, server) = ready_with(true, None);
    block_on(rdp.send_key_down(0, 0x1D)).expect("the key");
    offered_and_asked(&mut rdp, &server, &text);
    slices_sent(&mut rdp, &server);
    assert!(rdp.clipboard_end_held().expect("held").early);
}

// An offer core still holds, offered again (docs/design/2026-12-11-an-offer-sent-once.md):
// gnome-remote-desktop drops the copy it holds and aborts its requests at
// every Format List of ours (`grd-clipboard-rdp.c`), so the same text listed
// again is uploaded again, while the paste that offered it waits. Chrome's
// automatic mode offers a copy as the page gets the focus and the paste chord
// offers it again; measured 2026-12-11 in the maintainer's session on
// testhost, a text of 165 KiB crossed twice. Only a paste the frontend
// compared with the text held can find it still offered: a copy made here,
// handed over whole, makes the remote clipboard ours anew.

/// `text` offered again by a paste that may find the remote clipboard
/// holding it from us already: its pieces compared with the text the session
/// holds offered as they come, as the browser offers a paste in Chrome's
/// automatic mode.
fn offered_again(rdp: &mut RdpSession<Scripted>, text: &ClipboardText) -> ClipboardOffer {
    let mut pieces = ClipboardTextPieces::new(DEFAULT_CLIPBOARD_TEXT_BYTES, 0);
    pieces.compare_with(rdp.clipboard_text_offered());
    pieces.push(text.as_str());
    block_on(rdp.share_clipboard_pieces(pieces)).expect("the offer")
}

/// Offered again while its answer is leaving, the text sends nothing: the
/// answer goes on leaving a slice a call, its end is kept for the paste's
/// request as before, and what crosses is one answer.
#[test]
fn the_text_held_offered_again_sends_nothing_and_leaves_its_answer_leaving() {
    let text = text_of(4 * CLIPBOARD_SLICE_BYTES);
    let expected = answer_chunks(&text);
    let (mut rdp, server) = ready_with(true, None);
    offered_and_asked(&mut rdp, &server, &text);
    block_on(rdp.send_clipboard_slice()).expect("the first slice");
    let mut sent = clipboard_chunks(&server);
    let waiting = rdp.clipboard_slices_waiting();
    assert!(waiting > 0);

    assert_eq!(offered_again(&mut rdp, &text), ClipboardOffer::StillOffered);
    assert!(
        server.sent().is_empty(),
        "no Format List, and nothing of the answer sent at once"
    );
    assert_eq!(rdp.clipboard_slices_waiting(), waiting);

    sent.extend(slices_sent(&mut rdp, &server));
    assert!(rdp.clipboard_end_held().is_some(), "its end kept as before");
    // The paste's request gets the end, and the text crossed once.
    server.push(&request_for_text());
    until_it_waits(&mut rdp);
    sent.extend(clipboard_chunks(&server));
    assert_eq!(sent, expected);
    assert_eq!(rdp.clipboard_slices_waiting(), 0, "no second answer waits");
}

/// Offered again once its answer has left, all but the end held: nothing is
/// sent and the end stays held, for the request the paste makes, which the
/// workaround answers with it.
#[test]
fn the_text_held_offered_again_keeps_its_held_end_for_the_paste() {
    let text = text_of(4 * CLIPBOARD_SLICE_BYTES);
    let expected = answer_chunks(&text);
    let (mut rdp, server) = ready_with(true, None);
    offered_and_asked(&mut rdp, &server, &text);
    let mut sent = slices_sent(&mut rdp, &server);
    assert!(rdp.clipboard_end_held().is_some());

    assert_eq!(offered_again(&mut rdp, &text), ClipboardOffer::StillOffered);
    assert!(server.sent().is_empty());
    assert!(rdp.clipboard_end_held().is_some(), "the end is still held");

    server.push(&request_for_text());
    until_it_waits(&mut rdp);
    sent.extend(clipboard_chunks(&server));
    assert_eq!(sent, expected, "one answer");
    assert!(rdp.clipboard_end_held().is_none());
}

/// Two pastes of one text in a row: the first offers it and the server's
/// request gets it, the second sends nothing, and the second paste's request
/// is answered from the offer held, as a Windows server's paste is. The same
/// text handed over whole, as a copy made here is, is a new offer, its Format
/// List sent, so the server takes the remote clipboard back from whatever it
/// may hold that it never announced.
#[test]
fn two_pastes_of_one_text_offer_it_once() {
    let text = ClipboardText::from("pasted twice".to_string());
    let (mut rdp, server) = ready(true);
    offered_and_asked(&mut rdp, &server, &text);
    let first = messages(&clipboard_chunks(&server));
    assert_eq!(first.len(), 1, "the answer");

    assert_eq!(offered_again(&mut rdp, &text), ClipboardOffer::StillOffered);
    assert!(server.sent().is_empty(), "no second Format List");
    server.push(&request_for_text());
    until_it_waits(&mut rdp);
    assert_eq!(
        messages(&clipboard_chunks(&server)),
        first,
        "the same answer"
    );

    let outcome = block_on(rdp.share_clipboard_text(&text)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    assert_eq!(
        messages(&clipboard_chunks(&server)).len(),
        1,
        "a Format List"
    );
}

/// An answer the frontend's watch found late, and let go behind the paste's
/// keys (the workaround for gnome-remote-desktop's four seconds,
/// docs/design/2026-11-24-a-text-that-arrives-late.md), may have reached a
/// server that had stopped waiting for it and holds no copy, though the
/// remote clipboard is still ours. The same text pasted again is then a new
/// offer: its Format List has the server read it anew, where an offer still
/// offered would let the next paste's keys overtake a text the server has to
/// ask for again.
#[test]
fn an_answer_found_late_makes_the_same_text_a_new_offer() {
    let text = text_of(4 * CLIPBOARD_SLICE_BYTES);
    let (mut rdp, server) = ready_with(true, None);
    offered_and_asked(&mut rdp, &server, &text);
    slices_sent(&mut rdp, &server);
    assert!(rdp.clipboard_end_held().is_some());
    block_on(rdp.send_clipboard_end()).expect("the end");
    assert!(rdp.clipboard_end_held().is_none());
    server.drain_sent();
    assert_eq!(offered_again(&mut rdp, &text), ClipboardOffer::StillOffered);

    rdp.clipboard_answer_late();
    assert_eq!(offered_again(&mut rdp, &text), ClipboardOffer::Sent);
    assert_eq!(
        messages(&clipboard_chunks(&server)).len(),
        1,
        "a Format List"
    );
    // The offer sent anew is held, and the late answer was the old one's.
    assert_eq!(offered_again(&mut rdp, &text), ClipboardOffer::StillOffered);
    // With no offer held, nothing to mark: the server answers both offers'
    // lists (the helper's request came with no answer to the first), then a
    // copy of its own takes the offer away.
    server.push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    server.push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    server.push(&list_of_text());
    until_it_waits(&mut rdp);
    rdp.clipboard_answer_late();
    assert!(rdp.clipboard_text_offered().is_none());
}

/// Whether the server has asked for the offer held since it was offered,
/// by which a frontend times the keys of a paste still offered:
/// gnome-remote-desktop asks for an offered text within milliseconds of its
/// answer to the list, so a paste in between waits for that request as after
/// an offer sent, and a Windows server asks only at the paste
/// (docs/design/2026-12-11-an-offer-sent-once.md).
#[test]
fn the_offer_held_says_whether_the_server_has_asked_for_it() {
    let text = ClipboardText::from("asked for at the paste".to_string());
    let (mut rdp, server) = ready(true);
    assert!(!rdp.clipboard_offer_asked(), "nothing offered");
    let outcome = block_on(rdp.share_clipboard_text(&text)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    server.push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    until_it_waits(&mut rdp);
    assert!(!rdp.clipboard_offer_awaits_answer());
    assert!(!rdp.clipboard_offer_asked(), "answered, not yet asked for");
    assert_eq!(offered_again(&mut rdp, &text), ClipboardOffer::StillOffered);
    assert!(
        !rdp.clipboard_offer_asked(),
        "an offer still offered is no request"
    );
    server.drain_sent();
    server.push(&request_for_text());
    until_it_waits(&mut rdp);
    assert!(rdp.clipboard_offer_asked(), "asked for, and answered");
    assert_eq!(offered_again(&mut rdp, &text), ClipboardOffer::StillOffered);
    assert!(rdp.clipboard_offer_asked(), "still the offer asked for");

    // Another text is a new offer, not yet asked for.
    let other = ClipboardText::from("another text".to_string());
    let outcome = block_on(rdp.share_clipboard_text(&other)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    assert!(
        !rdp.clipboard_offer_asked(),
        "the new offer is not asked for yet"
    );
    server.push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    server.push(&request_for_text());
    until_it_waits(&mut rdp);
    assert!(rdp.clipboard_offer_asked());
    // A list of the server's takes the offer away, and with it the request.
    server.push(&list_of_text());
    until_it_waits(&mut rdp);
    assert!(
        !rdp.clipboard_offer_asked(),
        "no offer held, none asked for"
    );
}

/// What the session holds is what a frontend compares a text in pieces with
/// as they come (`ClipboardTextPieces::compare_with`), so a large text is
/// never walked again at the offer: the offer held, by its size alone, and
/// whether its Format List still awaits the server's answer.
#[test]
fn a_text_in_pieces_compared_with_the_offer_held_is_still_offered() {
    let text = text_of(200_000);
    let (mut rdp, server) = ready(true);
    assert!(
        rdp.clipboard_text_offered().is_none(),
        "nothing offered yet"
    );
    assert!(!rdp.clipboard_offer_awaits_answer());
    let outcome = block_on(rdp.share_clipboard_text(&text)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    let held = rdp.clipboard_text_offered().expect("the text is held");
    assert_eq!(
        format!("{held:?}"),
        format!(
            "ClipboardTextOffered({} bytes on the wire)",
            unicode_text_len(text.as_str())
        )
    );
    assert!(
        rdp.clipboard_offer_awaits_answer(),
        "its list is unanswered"
    );
    server.push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    until_it_waits(&mut rdp);
    assert!(!rdp.clipboard_offer_awaits_answer(), "answered OK");
    server.drain_sent();

    let mut pieces = ClipboardTextPieces::new(DEFAULT_CLIPBOARD_TEXT_BYTES, 0);
    pieces.compare_with(rdp.clipboard_text_offered());
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let mut at = rest.len().min(4_999);
        while !rest.is_char_boundary(at) {
            at += 1;
        }
        let (piece, after) = rest.split_at(at);
        pieces.push(piece);
        rest = after;
    }
    let outcome = block_on(rdp.share_clipboard_pieces(pieces)).expect("the offer");
    assert_eq!(outcome, ClipboardOffer::StillOffered);
    assert!(server.sent().is_empty());

    // A server's own copy takes the offer away, and the text is offered
    // again as new.
    server.push(&list_of_text());
    until_it_waits(&mut rdp);
    assert!(rdp.clipboard_text_offered().is_none());
    let outcome = block_on(rdp.share_clipboard_text(&text)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
}
