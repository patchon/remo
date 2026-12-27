//! Device redirection with a printer shared: `RdpdrHandler::process`
//! (MS-RDPEFS 2.2.1.4, 2.2.2; MS-RDPEPC 2.2.2), the initialization, the
//! server's word on the printer and its jobs' requests
//! (docs/design/2026-12-27-printing-to-this-computer.md).
//!
//! The input is a sequence of messages, each prefixed by a little-endian
//! u16 length, as `drdynvc`'s are. A message of length 0 is the person's
//! switch: the printer taken away, or shared again under the next id. What
//! is held: a job's events come in order (a start, its parts, one end),
//! never more jobs open than the limit, every reply short, and a request
//! with a whole header always answered, but where no printer was ever
//! shared.

use remo_core::protocol::rdpdr::RdpdrHandler;
use remo_core::protocol::rdpepc::{PrinterEvent, MAX_OPEN_JOBS};

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    let mut handler = RdpdrHandler::new();
    let mut id = 1u32;
    let mut shared = handler.share_printer(id, "remo").is_some();
    let mut open: Vec<u32> = Vec::new();
    let mut newest = 0u32;
    let mut rest = data;
    while let Some((len, tail)) = rest.split_first_chunk::<2>() {
        let (message, next) = tail.split_at(usize::from(u16::from_le_bytes(*len)).min(tail.len()));
        rest = next;
        let replies = if message.is_empty() {
            shared = !shared;
            if shared {
                id += 1;
                handler
                    .share_printer(id, "remo")
                    .expect("no printer is shared")
            } else {
                handler.unshare_printer()
            }
        } else {
            let request = message.len() >= 24 && message.starts_with(&[0x72, 0x44, 0x52, 0x49]);
            let replies = handler.process(message);
            assert!(!request || replies.len() == 1, "a request unanswered");
            replies
        };
        assert!(replies.len() <= 2 && replies.iter().all(|r| r.len() <= 128));
        for event in handler.take_events() {
            // What the wasm does with each: its Debug never prints a byte.
            log::trace!("{event:?}");
            match event {
                PrinterEvent::Started { job } => {
                    assert!(job > newest, "a job's id given twice");
                    newest = job;
                    open.push(job);
                    assert!(open.len() <= MAX_OPEN_JOBS);
                }
                PrinterEvent::Data { job, .. } => assert!(open.contains(&job)),
                PrinterEvent::Ended { job } | PrinterEvent::Failed { job, .. } => {
                    let at = open.iter().position(|j| *j == job);
                    open.remove(at.expect("the end of a job not open"));
                }
                PrinterEvent::Accepted
                | PrinterEvent::Refused { .. }
                | PrinterEvent::TooManyJobs => {}
            }
        }
        assert!(shared || open.is_empty(), "a job outlived its printer");
    }
}
