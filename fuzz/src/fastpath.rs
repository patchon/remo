//! The fast-path update parsers (MS-RDPBCGR 2.2.9.1.2): bitmap updates and
//! their RLE, planar and NSCodec data, the pointer updates (Color, New,
//! Large, cached, position, hidden), surface commands and frame markers, as
//! a ready session reads them through `RdpSession::recv_event`
//! (TEST-003's `fuzz_fastpath`; D-9 in docs/audit/2026-10-30-full-review/).
//!
//! The input is a sequence of chunks, each behind a little-endian u16 length
//! (the last taking whatever is left), and each chunk is sent as the body of
//! one fast-path update PDU whose header and length the target writes
//! (2.2.9.1.2: fpOutputHeader with action FASTPATH_OUTPUT_ACTION_FASTPATH,
//! then length1, or length1 and length2 from 128 bytes), so the fuzzer
//! spends its mutations on the updates inside, their updateHeader,
//! fragmentation and compression bits included, and not on finding the
//! frame. The `session` target reads the same bytes unframed.

use crate::session_support::{chunks, push, ready_session, settle};

/// Most a fast-path PDU's body may be: the two-byte length says up to
/// 32,767 for the whole PDU, which the one-byte header and the length's own
/// two bytes are part of.
const MAX_BODY: usize = 0x7FFF - 3;

/// `body` behind a fast-path update PDU header, as `testing::fastpath_update`
/// frames the fixtures (its length1/length2 rule).
pub(crate) fn frame(body: &[u8]) -> Vec<u8> {
    let body = &body[..body.len().min(MAX_BODY)];
    let mut pdu = vec![0x00];
    match u8::try_from(body.len() + 2) {
        Ok(short) if short < 0x80 => pdu.push(short),
        _ => {
            let long = u16::try_from(body.len() + 3).expect("a body held to MAX_BODY");
            pdu.extend_from_slice(&(long | 0x8000).to_be_bytes());
        }
    }
    pdu.extend_from_slice(body);
    pdu
}

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    let (mut rdp, inbox) = ready_session();
    for chunk in chunks(data) {
        push(&inbox, &frame(chunk));
        if !settle(&mut rdp) {
            return;
        }
    }
}
