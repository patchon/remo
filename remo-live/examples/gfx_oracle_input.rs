//! A graphics capture as the records `tools/gfx_oracle` reads: `cargo run -p
//! remo-live --example gfx_oracle_input -- FILE > commands`, for a file
//! `make live_capture` wrote (`make gfx_oracle` runs both).
//!
//! The capture is replayed into core's own graphics handler, and each
//! ClearCodec, Planar and Progressive bitmap stream it reads is written out
//! with what the other decoder needs to know of the surfaces behind it. The
//! format is `tools/gfx_oracle/oracle.c`'s to describe.

use remo_core::gfx_capture;
use remo_core::protocol::rdpgfx::{RdpgfxHandler, WireEvent};
use std::cell::RefCell;
use std::io::Write as _;
use std::rc::Rc;

/// MS-RDPEGFX 2.2.2.1's codecId for the three codecs the oracle decodes.
const CLEARCODEC: u16 = 0x0008;
const PROGRESSIVE: u16 = 0x0009;
const PLANAR: u16 = 0x000A;

/// One event as its record.
fn record(event: WireEvent<'_>, out: &mut Vec<u8>) {
    match event {
        WireEvent::Surface { id, width, height } => {
            out.extend_from_slice(format!("surface {id} {width} {height}\n").as_bytes());
        }
        WireEvent::DeleteSurface { id } => {
            out.extend_from_slice(format!("delete-surface {id}\n").as_bytes());
        }
        WireEvent::Reset => out.extend_from_slice(b"reset\n"),
        WireEvent::Frame { id } => out.extend_from_slice(format!("frame {id}\n").as_bytes()),
        WireEvent::Stream {
            surface,
            codec,
            width,
            height,
            stream,
            ..
        } => {
            let line = match codec {
                CLEARCODEC => format!("clear {surface} {width} {height} {}\n", stream.len()),
                PLANAR => format!("planar {surface} {width} {height} {}\n", stream.len()),
                PROGRESSIVE => format!("progressive {surface} {}\n", stream.len()),
                _ => return,
            };
            out.extend_from_slice(line.as_bytes());
            out.extend_from_slice(stream);
        }
        // FreeRDP keeps a Progressive context a surface and takes no notice of
        // this command, so its oracle is told nothing of it.
        WireEvent::DeleteContext { .. } => {}
    }
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("usage: gfx_oracle_input FILE");
    let file = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let messages = gfx_capture::messages(&file).unwrap_or_else(|e| panic!("{path}: {e}"));
    let records = Rc::new(RefCell::new(Vec::new()));
    let into = Rc::clone(&records);
    let mut gfx = RdpgfxHandler::new();
    gfx.set_wire_tap(Box::new(move |event| record(event, &mut into.borrow_mut())));
    for message in messages {
        gfx.process(message)
            .unwrap_or_else(|e| panic!("{path}: the capture does not replay: {e}"));
    }
    std::io::stdout()
        .lock()
        .write_all(&records.borrow())
        .expect("standard output");
}
