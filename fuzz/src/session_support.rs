//! What the targets that drive a ready session share: the login over the
//! scripted server, the inbox the target feeds, and the poll that runs the
//! session until it waits for the server again.

use remo_core::testing::{block_on, options, poll_once, Inbox, Script, Scripted, Sent};
use remo_core::RdpSession;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::OnceLock;
use std::task::Poll;

/// The scripted server's whole login, once: TLS without CredSSP (nothing
/// before the session is fuzzed), fast-path input as every real server
/// advertises it, and the default channels (rdpsnd and drdynvc).
fn login_script() -> &'static [u8] {
    static SCRIPT: OnceLock<Vec<u8>> = OnceLock::new();
    SCRIPT.get_or_init(|| {
        Script {
            fastpath_input: true,
            ..Script::default()
        }
        .complete()
    })
}

/// A session the login has made ready, and the inbox its server bytes go
/// into. A read past what the server has sent parks (the session waiting
/// for the server), never fails: every frame the targets push is whole.
pub(crate) fn ready_session() -> (RdpSession<Scripted>, Inbox) {
    // The login is the same for every input: its records are not worth
    // formatting, and every record after it is.
    crate::logging::none();
    let inbox: Inbox = Rc::new(RefCell::new(login_script().iter().copied().collect()));
    let sent: Sent = Rc::default();
    let transport = Scripted::over(inbox.clone(), sent);
    let rdp = block_on(RdpSession::login(transport, &options())).expect("the scripted login");
    crate::logging::all();
    (rdp, inbox)
}

/// Queue `bytes` behind what the session has not read.
pub(crate) fn push(inbox: &Inbox, bytes: &[u8]) {
    inbox.borrow_mut().extend(bytes.iter().copied());
}

/// How many events a session may answer in one settle before the target
/// calls it a spin: a server stream of tens of kilobytes is a few hundred
/// PDUs, and a session that answers for ever on an empty inbox is a
/// finding.
pub(crate) const EVENT_CAP: usize = 100_000;

/// Every event the session has until it waits for the server again, each
/// converted as the browser converts it (`crate::frontend`). `false` once
/// the session has ended with an error, which a malformed stream may bring
/// (a lost ZGFX stream, an ultimatum, a PDU it refuses) and which is no
/// finding; a panic is.
pub(crate) fn settle(rdp: &mut RdpSession<Scripted>) -> bool {
    for _ in 0..EVENT_CAP {
        let mut next = Box::pin(rdp.recv_event());
        match poll_once(&mut next) {
            Poll::Ready(Ok(event)) => crate::frontend::deliver(&event),
            Poll::Ready(Err(_)) => return false,
            Poll::Pending => return true,
        }
    }
    panic!("recv_event answered {EVENT_CAP} times without waiting for the server");
}

/// `data` as the sequence of chunks the sequence targets read: each behind
/// a little-endian u16 length, the last taking whatever is left.
pub(crate) fn chunks(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = data;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let (chunk, next) = match rest.split_first_chunk::<2>() {
            Some((len, tail)) => {
                tail.split_at(usize::from(u16::from_le_bytes(*len)).min(tail.len()))
            }
            None => (rest, &[][..]),
        };
        rest = next;
        Some(chunk)
    })
}
