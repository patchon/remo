//! The dynamic virtual channel multiplexer: `DrdynvcHandler::process`
//! (MS-RDPEDYC 2.2), the one reader of DVC headers, channel ids of every
//! width, DATA_FIRST/DATA reassembly with its caps, CREATE and CLOSE, and the
//! dispatch into the graphics, display control and audio channels behind
//! them, as inventory.md section 4's `fuzz_drdynvc` specifies it (added by the
//! audit of 2026-10-22: the specified target did not exist).
//!
//! The handler keeps its channels and fragments between PDUs, so the input
//! is a sequence of PDUs, each prefixed by a little-endian u16 length (the
//! last one taking whatever is left), the way `rdpsnd`'s is; the first
//! byte's low bit turns the audio channel on, which a session that asked for
//! no audio refuses.

use remo_core::protocol::drdynvc::DrdynvcHandler;

/// The largest single PDU an answer can be: an audio channel's Client Audio
/// Formats reply (32 formats of at most 18 + 65,535 bytes behind 24 bytes of
/// header and body, and the 8-byte Quality Mode PDU, as the `rdpsnd`
/// target's bound has it) inside a DYNVC_DATA header of at most 5 bytes.
const MAX_OUTGOING: usize = 5 + 4 + 20 + 32 * (18 + 65_535) + 8;

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    let Some((&first, mut rest)) = data.split_first() else {
        return;
    };
    let mut handler = DrdynvcHandler::new();
    handler.set_audio(first & 1 != 0);
    while !rest.is_empty() {
        let (pdu, next) = match rest.split_first_chunk::<2>() {
            Some((len, tail)) => {
                tail.split_at(usize::from(u16::from_le_bytes(*len)).min(tail.len()))
            }
            None => (rest, &[][..]),
        };
        rest = next;
        // A graphics channel's lost ZGFX stream ends a session (DEC-REQ-004,
        // audit 2026-10-22); the handler refuses that channel's later
        // payloads, and the rest of the input still reaches the others.
        let Ok(out) = handler.process(pdu) else {
            continue;
        };
        for answer in &out.outgoing {
            assert!(
                answer.len() <= MAX_OUTGOING,
                "an answer of {} bytes",
                answer.len()
            );
        }
    }
}
