//! The network auto-detect requests (MS-RDPBCGR 2.2.14.1): `parse_request`
//! and `AutoDetect::handle_at`, the reader of every request a server sends
//! on the message channel and the state the bandwidth measurement keeps
//! between them (TEST-003's `fuzz_autodetect`; D-9 in
//! docs/audit/2026-10-30-full-review/).
//!
//! The input is a sequence of PDUs, each behind a little-endian u16 length
//! (the last taking whatever is left), handed to one handler in turn under a
//! clock that moves a millisecond a PDU from a fixed start, so the same
//! input takes the same path. The handler answers what `parse_request`
//! reads: the two agree on whether a PDU is a request, and an answer is at
//! most the RDP_BW_RESULTS the handler builds (2.2.14.2.2: 10 bytes of
//! security and response header and 8 of results).

use crate::session_support::chunks;
use remo_core::protocol::autodetect::{parse_request, AutoDetect};
use std::time::{Duration, Instant};

/// The longest answer: RDP_BW_RESULTS behind its security header.
const MAX_ANSWER: usize = 10 + 8;

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    let mut autodetect = AutoDetect::new();
    let start = Instant::now();
    for (i, pdu) in chunks(data).enumerate() {
        let now = start + Duration::from_millis(u64::try_from(i).expect("a count"));
        let parsed = parse_request(pdu);
        let answered = autodetect.handle_at(pdu, now);
        assert_eq!(
            parsed.is_ok(),
            answered.is_ok(),
            "parse_request and handle_at disagree on {pdu:02x?}"
        );
        if let Ok(Some(answer)) = answered {
            assert!(
                answer.len() <= MAX_ANSWER,
                "an answer of {} bytes",
                answer.len()
            );
        }
    }
}
