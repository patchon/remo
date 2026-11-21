//! The audio output channel: `RdpsndHandler::process_data` (MS-RDPEA 2.2),
//! the parser of every reassembled `rdpsnd` PDU, as `docs/audit/inventory.md` section 4's
//! `fuzz_rdpsnd` specifies it.
//!
//! The handler keeps state between PDUs: the formats the server offered,
//! the ones this side kept, and a WaveInfo (2.2.3.3) that makes the next PDU
//! its Wave body (2.2.3.4) whatever that PDU's first byte says. One PDU at a
//! time would never reach a wave in a negotiated format, so the input is a
//! sequence of PDUs, each prefixed by a little-endian u16 length (the last
//! one taking whatever is left); the seeds are framed the same way.
//!
//! Each PDU is fed to two handlers, one that offers Opus back
//! (`set_announce_opus(true)`) and one that does not, so the Opus selection
//! and codec tagging are fuzzed over the same corpus as the PCM path without
//! a second framing. The Opus path parses the same WAVEFORMATEX and wave
//! bytes; only which formats it keeps and the codec it tags differ.

use remo_core::protocol::rdpsnd::RdpsndHandler;

/// The largest answer one PDU can draw: a Client Audio Formats PDU of at
/// most 32 formats (`MAX_CLIENT_FORMATS`, private to the crate and restated
/// here), each a WAVEFORMATEX of 18 bytes plus at most 65,535 of extra data
/// (2.2.2.1.1), behind its 4-byte header and 20-byte fixed body, and the
/// 8-byte Quality Mode PDU sent with it.
const MAX_ANSWER: usize = 4 + 20 + 32 * (18 + 65_535) + 8;

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    let mut pcm_only = RdpsndHandler::new();
    let mut with_opus = RdpsndHandler::new();
    with_opus.set_announce_opus(true);
    let mut rest = data;
    while !rest.is_empty() {
        let (pdu, next) = match rest.split_first_chunk::<2>() {
            Some((len, tail)) => {
                tail.split_at(usize::from(u16::from_le_bytes(*len)).min(tail.len()))
            }
            None => (rest, &[][..]),
        };
        rest = next;
        for handler in [&mut pcm_only, &mut with_opus] {
            let (answer, audio) = handler.process_data(pdu);
            assert!(
                answer.len() <= MAX_ANSWER,
                "answer of {} bytes",
                answer.len()
            );
            // A Wave body's samples are the WaveInfo's last four bytes and the
            // body past its own first four; a Wave2's are its body past twelve.
            if let Some(audio) = audio {
                assert!(
                    audio.data.len() <= pdu.len() + 4,
                    "{} bytes of audio from a {}-byte PDU",
                    audio.data.len(),
                    pdu.len()
                );
            }
        }
    }
}
