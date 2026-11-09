//! The NAL units of an H.264 Annex B byte stream (ITU-T H.264 Annex B), the
//! form RDPGFX carries an AVC420 picture's bitstream in (MS-RDPEGFX 2.2.4.4).
//!
//! This is the one walker of that stream in the workspace. Core's keyframe
//! test and the wasm's rewrite into AVCC take their NAL units from here.
//! Each user used to scan the bytes itself, and the copies put the end of a
//! NAL unit in different places.

use core::ops::Range;

/// `nal_unit_type` of a coded slice of an IDR picture (ITU-T H.264 Table
/// 7-1).
pub const IDR_SLICE: u8 = 5;

/// Where each NAL unit of `stream` lies in it, in order, from its header
/// byte.
///
/// A unit starts after each three-byte start code prefix `00 00 01`
/// (`start_code_prefix_one_3bytes`, ITU-T H.264 B.1.1); the four-byte form a
/// server puts in front of its parameter sets and the first slice of a
/// picture is that prefix behind a `zero_byte`. A unit ends where the zeros
/// in front of the next prefix begin. B.2 ends it before the next
/// `00 00 00` or `00 00 01`, and in a stream whose units are emulation
/// prevented as 7.4.1 requires that is the same place, since neither
/// sequence can occur inside a unit there. The last unit runs to the end of
/// `stream`, zeros included, since nothing follows them for them to belong
/// to.
///
/// Bytes before the first prefix are no unit's. A unit that would be empty,
/// behind two prefixes in a row or one at the very end, is left out, so
/// every range holds at least the header byte.
pub fn nal_unit_ranges(stream: &[u8]) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut next = prefix_at(stream, 0).map(|at| at + 3);
    core::iter::from_fn(move || {
        while let Some(start) = next {
            let prefix = prefix_at(stream, start);
            next = prefix.map(|at| at + 3);
            let end = prefix.map_or(stream.len(), |at| without_trailing_zeros(stream, start, at));
            if end > start {
                return Some(start..end);
            }
        }
        None
    })
}

/// The NAL units of `stream`, as [`nal_unit_ranges`] finds them: in order,
/// each from its header byte, and never empty.
pub fn nal_units(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    nal_unit_ranges(stream).filter_map(|range| stream.get(range))
}

/// The `nal_unit_type` of `nal`: the low five bits of its header byte, below
/// `forbidden_zero_bit` and the two of `nal_ref_idc` (ITU-T H.264 7.3.1).
/// `None` for an empty slice, which [`nal_units`] never yields.
pub fn nal_unit_type(nal: &[u8]) -> Option<u8> {
    nal.first().map(|header| header & 0x1F)
}

/// Where the first `00 00 01` at or after `from` begins.
///
/// It reads eight bytes at a time. A prefix begins with a zero byte, so
/// eight bytes with no zero among them begin none, and the search moves
/// eight on; only a word with a zero in it is looked at a position at a
/// time. Entropy-coded slice data has a zero in about one word in thirty,
/// and `benches/annexb.rs` measured this at 10 to 12 GiB/s on an M-series
/// Mac, where a search a byte at a time managed 1 to 4 depending on how the
/// compiler laid its loop out.
fn prefix_at(stream: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    while let Some(rest) = stream.get(at..) {
        if let Some(word) = rest.first_chunk::<8>() {
            if !has_zero_byte(u64::from_le_bytes(*word)) {
                at += 8;
                continue;
            }
        }
        for _ in 0..8 {
            match stream.get(at..at + 3) {
                Some([0, 0, 1]) => return Some(at),
                Some(_) => at += 1,
                None => return None,
            }
        }
    }
    None
}

/// Whether any byte of `word` is zero. Subtracting one from every byte
/// borrows into the top bit of a byte only through a zero byte, and `!word`
/// keeps the top bits of the bytes that did not have it set already; the
/// lowest zero byte always shows, which is all a yes or no needs.
fn has_zero_byte(word: u64) -> bool {
    word.wrapping_sub(0x0101_0101_0101_0101) & !word & 0x8080_8080_8080_8080 != 0
}

/// The end of the unit at `start` whose next prefix begins at `prefix`: the
/// zeros in front of the prefix are the stream's, not the unit's.
fn without_trailing_zeros(stream: &[u8], start: usize, prefix: usize) -> usize {
    stream
        .get(start..prefix)
        .and_then(|unit| unit.iter().rposition(|&byte| byte != 0))
        .map_or(start, |last| start + last + 1)
}

#[cfg(test)]
mod tests {
    use super::{has_zero_byte, nal_unit_ranges, nal_unit_type, nal_units, prefix_at, IDR_SLICE};
    use proptest::prelude::*;

    fn units(stream: &[u8]) -> Vec<&[u8]> {
        nal_units(stream).collect()
    }

    #[test]
    fn each_unit_runs_from_its_header_to_the_next_start_code() {
        let stream = [
            0, 0, 0, 1, 0x67, 0x64, 0x0A, // SPS, 4-byte start code
            0, 0, 1, 0x68, 0xCE, // PPS, 3-byte start code
            0, 0, 0, 1, 0x65, 0x88, 0x84, // IDR slice
        ];
        assert_eq!(
            units(&stream),
            [&[0x67, 0x64, 0x0A][..], &[0x68, 0xCE], &[0x65, 0x88, 0x84]]
        );
        assert_eq!(
            nal_unit_ranges(&stream).collect::<Vec<_>>(),
            [4..7, 10..12, 16..19]
        );
    }

    #[test]
    fn the_zeros_in_front_of_a_start_code_are_not_the_unit_before_it() {
        // B.2 ends a unit before the next 00 00 00 or 00 00 01, so however
        // many zeros lead up to the prefix, they are the stream's and not
        // the slice's.
        assert_eq!(
            units(&[0, 0, 1, 0x41, 7, 0, 0, 0, 0, 0, 1, 0x41, 8]),
            [&[0x41, 7][..], &[0x41, 8]]
        );
    }

    #[test]
    fn a_start_code_with_nothing_after_it_ends_the_unit_before_it() {
        // B.2 ends the IDR slice before the start code behind it, though
        // nothing follows that code: the four bytes are the stream's, as the
        // wasm's AVCC rewrite always had them.
        assert_eq!(
            units(&[0, 0, 0, 1, 0x65, 0x88, 0, 0, 0, 1]),
            [&[0x65, 0x88][..]]
        );
        assert_eq!(units(&[0, 0, 1]), Vec::<&[u8]>::new());
        assert_eq!(units(&[0, 0, 0, 1]), Vec::<&[u8]>::new());
    }

    #[test]
    fn the_last_unit_runs_to_the_end_of_the_stream() {
        // Nothing follows its zeros for them to belong to, and the wasm's
        // AVCC rewrite has always kept them (`annexb_to_avcc`'s tests).
        assert_eq!(units(&[0, 0, 0, 1, 0x67, 0, 0]), [&[0x67, 0, 0][..]]);
    }

    #[test]
    fn two_start_codes_in_a_row_hold_no_unit() {
        assert_eq!(units(&[0, 0, 1, 0, 0, 1, 0x65]), [&[0x65][..]]);
        assert_eq!(units(&[0, 0, 1, 0, 0, 0, 1, 0x65]), [&[0x65][..]]);
    }

    #[test]
    fn bytes_before_the_first_start_code_are_no_unit() {
        assert_eq!(units(&[0xAA, 0xBB, 0, 0, 1, 0x41]), [&[0x41][..]]);
        assert_eq!(units(&[0, 0, 0, 0, 0, 1, 0x41]), [&[0x41][..]]);
    }

    #[test]
    fn a_stream_without_a_start_code_holds_no_unit() {
        for stream in [
            &[][..],
            &[0x65, 1, 2],
            &[0, 0, 2, 0x65],
            &[0, 0, 0, 0, 5],
            &[0, 1, 0x65],
        ] {
            assert_eq!(units(stream), Vec::<&[u8]>::new(), "{stream:?}");
        }
    }

    #[test]
    fn the_type_is_the_low_five_bits_of_the_header() {
        assert_eq!(nal_unit_type(&[0x65, 0x88]), Some(IDR_SLICE));
        // nal_ref_idc, the two bits above it, is not part of the type.
        assert_eq!(nal_unit_type(&[0x25]), Some(IDR_SLICE));
        // A sequence parameter set's header (ITU-T H.264 Table 7-1).
        assert_eq!(nal_unit_type(&[0x67]), Some(7));
        assert_eq!(nal_unit_type(&[0x41]), Some(1));
        assert_eq!(nal_unit_type(&[]), None);
    }

    #[test]
    fn a_start_code_is_found_wherever_it_falls_against_the_eight_byte_steps() {
        // Random bytes rarely put a prefix just past a word with no zero in
        // it, which is the one place a search that skipped too far would
        // miss one.
        for offset in 0..24 {
            for from in 0..=offset {
                let mut stream = vec![0xFF; offset];
                stream.extend([0, 0, 1]);
                stream.extend([0xFF; 9]);
                assert_eq!(
                    prefix_at(&stream, from),
                    Some(offset),
                    "{offset} from {from}"
                );
            }
        }
    }

    /// `rbsp` with an emulation prevention byte after every two zeros that a
    /// byte of 3 or less follows (ITU-T H.264 7.4.1), so that no start code
    /// prefix appears inside the unit, as in any stream a server sends.
    fn emulation_prevented(rbsp: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(rbsp.len());
        let mut zeros = 0;
        for &byte in rbsp {
            if zeros >= 2 && byte <= 3 {
                out.push(3);
                zeros = 0;
            }
            out.push(byte);
            zeros = if byte == 0 { zeros + 1 } else { 0 };
        }
        out
    }

    /// A NAL unit as a server writes one: its header and payload emulation
    /// prevented, then `rbsp_trailing_bits`' stop bit, so that its last
    /// byte is not zero (7.4.1).
    fn unit() -> impl Strategy<Value = Vec<u8>> {
        (any::<u8>(), proptest::collection::vec(any::<u8>(), 0..64)).prop_map(
            |(header, payload)| {
                let mut rbsp = vec![header];
                rbsp.extend(payload);
                rbsp.push(0x80);
                emulation_prevented(&rbsp)
            },
        )
    }

    /// Bytes with zeros and ones often enough to make start codes, and runs
    /// without a zero long enough for the search's eight-byte skip: about
    /// four words in ten hold no zero.
    fn bytes() -> impl Strategy<Value = Vec<u8>> {
        proptest::collection::vec(
            prop_oneof![8 => 2u8..=255, 1 => Just(0u8), 1 => Just(1u8)],
            0..256,
        )
    }

    proptest! {
        #[test]
        fn units_read_back_from_the_stream_they_were_written_to(
            leading_zeros in 0usize..4,
            written in proptest::collection::vec((unit(), any::<bool>()), 0..8),
        ) {
            // B.1.1: leading_zero_8bits, then each unit behind a start code
            // prefix, with a zero_byte in front of it or not.
            let mut stream = vec![0; leading_zeros];
            for (unit, zero_byte) in &written {
                if *zero_byte {
                    stream.push(0);
                }
                stream.extend([0, 0, 1]);
                stream.extend(unit);
            }
            let read: Vec<&[u8]> = nal_units(&stream).collect();
            let written: Vec<&[u8]> = written.iter().map(|(unit, _)| unit.as_slice()).collect();
            prop_assert_eq!(read, written);
        }

        #[test]
        fn the_skipping_search_finds_what_a_plain_search_finds(
            stream in bytes(),
            from in 0usize..260,
        ) {
            let plain = stream
                .get(from..)
                .and_then(|rest| rest.windows(3).position(|w| w == [0, 0, 1]))
                .map(|at| from + at);
            prop_assert_eq!(prefix_at(&stream, from), plain);
        }

        #[test]
        fn a_word_has_a_zero_byte_when_one_of_its_bytes_is_zero(
            bytes in proptest::array::uniform8(prop_oneof![
                Just(0u8), Just(1), Just(0x80), Just(0x81), Just(0xFF), any::<u8>(),
            ]),
        ) {
            prop_assert_eq!(has_zero_byte(u64::from_le_bytes(bytes)), bytes.contains(&0));
        }

        #[test]
        fn any_bytes_give_ordered_non_empty_units_behind_a_start_code(
            stream in bytes(),
        ) {
            let mut after = 0;
            for range in nal_unit_ranges(&stream) {
                prop_assert!(range.start >= after.max(3), "{range:?} after {after}");
                prop_assert!(range.start < range.end && range.end <= stream.len());
                prop_assert_eq!(&stream[range.start - 3..range.start], &[0, 0, 1]);
                after = range.end;
            }
        }
    }
}
