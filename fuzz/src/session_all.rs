//! A ready session with every channel this client names, in the mode the
//! browser runs it: the server's bytes after the login, as `session` reads
//! them, to a session that also has a message channel (the auto-detect
//! requests and Heartbeat PDUs on it, MS-RDPBCGR 2.2.14 and 2.2.16.1), the
//! clipboard with images and files (MS-RDPECLIP), `rdpdr` for sound
//! (MS-RDPEFS 3.2.5.1), which the default login's two channel ids leave the
//! `session` target without, and frames acknowledged once the frontend has
//! decoded them, so that its pictures are kept and read back as the
//! browser's are (`RdpEvent::PictureRead`).
//!
//! The first byte picks: bit 0, frames acknowledged once decoded; bit 1, a
//! read answered with pixels rather than none; bit 2, clipboard images; bit
//! 3, clipboard files; bit 4, the clipboard's clock given. Then the server's
//! stream in pieces, each behind a little-endian u16 length (the last taking
//! what is left), the session run until it waits after each, as a socket
//! hands a stream over. The frontend's side is answered as the browser's
//! is: each H.264 event reported decoded, each read answered.

use crate::session_support::{chunks, push, EVENT_CAP};
use remo_core::testing::{
    block_on, options, poll_once, Inbox, Script, Scripted, Sent, CLIPRDR_CHANNEL, DRDYNVC_CHANNEL,
    MSG_CHANNEL, RDPSND_CHANNEL,
};
use remo_core::{ClipboardDirection, Clock, RdpEvent, RdpSession};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::OnceLock;
use std::task::Poll;
use std::time::Duration;

/// The id the scripted server gives `rdpdr`, which a login names last.
const RDPDR_CHANNEL: u16 = 1008;

/// The scripted server's login, with every channel: the same for every
/// input, so only what follows it is fuzzed.
fn login_script() -> &'static [u8] {
    static SCRIPT: OnceLock<Vec<u8>> = OnceLock::new();
    SCRIPT.get_or_init(|| {
        Script {
            fastpath_input: true,
            unicode_input: true,
            msg_channel: Some(MSG_CHANNEL),
            channels: vec![
                RDPSND_CHANNEL,
                DRDYNVC_CHANNEL,
                CLIPRDR_CHANNEL,
                RDPDR_CHANNEL,
            ],
            ..Script::default()
        }
        .complete()
    })
}

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    let Some((&first, rest)) = data.split_first() else {
        return;
    };
    crate::logging::none();
    let inbox: Inbox = Rc::new(RefCell::new(login_script().iter().copied().collect()));
    let sent: Sent = Rc::default();
    let transport = Scripted::over(inbox.clone(), sent);
    let mut o = options();
    o.audio = true;
    o.ack_frames_when_decoded = first & 0x01 != 0;
    o.clipboard = Some(ClipboardDirection::Both);
    o.clipboard_images = first & 0x04 != 0;
    o.clipboard_files = first & 0x08 != 0;
    if first & 0x10 != 0 {
        o.clock = Some(Rc::new(|| Duration::from_secs(1_000)) as Clock);
    }
    let mut rdp = block_on(RdpSession::login(transport, &o)).expect("the scripted login");
    crate::logging::all();
    let pixels = first & 0x02 != 0;
    if !settle(&mut rdp, pixels) {
        return;
    }
    for piece in chunks(rest) {
        push(&inbox, piece);
        if !settle(&mut rdp, pixels) {
            return;
        }
    }
}

/// Every event until the session waits for the server again, the frontend's
/// part of each done; `false` once the session has ended.
fn settle(rdp: &mut RdpSession<Scripted>, pixels: bool) -> bool {
    for _ in 0..EVENT_CAP {
        let polled = {
            let mut next = Box::pin(rdp.recv_event());
            poll_once(&mut next)
        };
        match polled {
            Poll::Ready(Ok(event)) => answer(rdp, event, pixels),
            Poll::Ready(Err(_)) => return false,
            Poll::Pending => return true,
        }
    }
    panic!("recv_event answered {EVENT_CAP} times without waiting for the server");
}

/// What the browser does with an event that asks something of it.
fn answer(rdp: &mut RdpSession<Scripted>, event: RdpEvent, pixels: bool) {
    crate::frontend::deliver(&event);
    match event {
        RdpEvent::H264Nal(nals) => {
            for nal in &nals {
                rdp.frame_decoded(nal.frame_id);
            }
        }
        RdpEvent::PictureRead(read) => {
            let len = usize::from(read.width) * usize::from(read.height) * 4;
            let bytes = vec![0x5A; len];
            rdp.picture_pixels(read.ticket, pixels.then_some(bytes.as_slice()));
        }
        _ => {}
    }
}
