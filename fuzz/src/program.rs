//! One program in place of the desktop (MS-RDPERP;
//! docs/design/2026-12-28-one-program-in-the-tab.md): the `rail` channel's
//! messages and the window orders of an Orders update, as a session whose
//! login asked for a program reads them through `RdpSession::recv_event`.
//!
//! The input is a sequence of chunks, each behind a little-endian u16 length
//! (the last taking whatever is left), whose first byte says what the rest
//! is: 0, a message of the channel, which the target frames; 1, the body of
//! a fast-path Orders update (MS-RDPEGDI 2.2.2.2: numberOrders, then the
//! orders), framed too; 2, the person's Start again; 3, a second passed.
//!
//! What is held: the program is said to be there and gone in turn, there
//! first, whatever the windows do.

use crate::fastpath::frame;
use crate::session_support::{chunks, push, EVENT_CAP};
use remo_core::testing::{
    block_on, options, poll_once, static_channel, Inbox, Script, Scripted, Sent, DRDYNVC_CHANNEL,
    RAIL_CHANNEL,
};
use remo_core::{Clock, Program, ProgramEvent, RdpEvent, RdpSession};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;
use std::task::Poll;
use std::time::Duration;

/// The scripted server's login, one that opens single programs: the same
/// for every input.
fn login_script() -> &'static [u8] {
    static SCRIPT: OnceLock<Vec<u8>> = OnceLock::new();
    SCRIPT.get_or_init(|| {
        Script {
            channels: vec![DRDYNVC_CHANNEL, RAIL_CHANNEL],
            programs: Some(0x81),
            ..Script::default()
        }
        .complete()
    })
}

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::none();
    let inbox: Inbox = Rc::new(RefCell::new(login_script().iter().copied().collect()));
    let sent: Sent = Rc::default();
    let transport = Scripted::over(inbox.clone(), sent);
    let seconds = Rc::new(Cell::new(1_000));
    let mut o = options();
    o.audio = false;
    o.program = Some(Program::new("notepad", "notes.txt").expect("a program"));
    let clock = seconds.clone();
    o.clock = Some(Rc::new(move || Duration::from_secs(clock.get())) as Clock);
    let mut rdp = block_on(RdpSession::login(transport, &o)).expect("the scripted login");
    crate::logging::all();
    let mut there = false;
    if !settle(&mut rdp, &mut there) {
        return;
    }
    for chunk in chunks(data) {
        match chunk.split_first() {
            Some((0, message)) => push(&inbox, &static_channel(RAIL_CHANNEL, message)),
            Some((1, orders)) => push(&inbox, &frame(&update(orders))),
            Some((2, _)) => block_on(rdp.start_program()).expect("a session with a program"),
            _ => seconds.set(seconds.get() + 1),
        }
        if !settle(&mut rdp, &mut there) {
            return;
        }
    }
}

/// `body` as one whole fast-path Orders update (MS-RDPBCGR 2.2.9.1.2.1:
/// FASTPATH_UPDATETYPE_ORDERS, a single fragment).
fn update(body: &[u8]) -> Vec<u8> {
    /// What leaves room for the update's and the PDU's own headers.
    const MOST: usize = 0x7000;
    let body = &body[..body.len().min(MOST)];
    let mut update = vec![0x00];
    let size = u16::try_from(body.len()).expect("a body held to MOST");
    update.extend_from_slice(&size.to_le_bytes());
    update.extend_from_slice(body);
    update
}

/// Every event until the session waits for the server again; `false` once
/// it has ended.
fn settle(rdp: &mut RdpSession<Scripted>, there: &mut bool) -> bool {
    for _ in 0..EVENT_CAP {
        let polled = {
            let mut next = Box::pin(rdp.recv_event());
            poll_once(&mut next)
        };
        match polled {
            Poll::Ready(Ok(event)) => {
                crate::frontend::deliver(&event);
                if let RdpEvent::Program(said) = event {
                    log::trace!("{said:?}");
                    match said {
                        ProgramEvent::Shown => assert!(!std::mem::replace(there, true)),
                        ProgramEvent::Closed => assert!(std::mem::replace(there, false)),
                        _ => {}
                    }
                }
            }
            Poll::Ready(Err(_)) => return false,
            Poll::Pending => return true,
        }
    }
    panic!("recv_event answered {EVENT_CAP} times without waiting for the server");
}
