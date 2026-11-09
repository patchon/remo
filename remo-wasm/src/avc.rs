//! H.264 bitstream shaping for the page's WebCodecs decoder: the Annex B
//! frames core delivers, rewritten into the length-delimited (AVCC) form a
//! decoder configured with an `avcC` description takes.
//!
//! Plain Rust, so it is tested natively. It used to be `annexBToAvcc` and
//! `h264Nals` in `static/input.mjs`, which scanned and copied every frame in
//! JS after it had already crossed the boundary once (WASM-07).
//!
//! The NAL units are core's walker's (`remo_core::avc::annexb`). What is
//! left here is AVCC's alone: which frames can
//! be rewritten in their own buffer, and the length a 4-byte prefix can
//! carry.

use remo_core::avc::annexb;
use std::ops::Range;

/// A NAL unit as AVCC carries it: where it starts in the frame, and its
/// length.
///
/// The length is `u32` because that is the width of the field it becomes: an
/// AVCC prefix is four bytes (ISO/IEC 14496-15, `lengthSizeMinusOne` = 3), so
/// a longer NAL has no representation there and is dropped rather than
/// written with a wrapped length the decoder would read past. It takes a
/// single 4 GiB frame to reach that, which the 32-bit heap this runs in
/// cannot hold.
fn avcc_nal(nal: Range<usize>) -> Option<(usize, u32)> {
    match u32::try_from(nal.len()) {
        Ok(len) => Some((nal.start, len)),
        Err(_) => {
            log::warn!(
                "dropping a nal of {} bytes: too long for an AVCC length prefix",
                nal.len()
            );
            None
        }
    }
}

/// Rewrite an Annex B frame into AVCC: every start code replaced by the
/// 4-byte big-endian length of the NAL behind it, which is the byte layout
/// a `VideoDecoder` configured with an `avcC` description decodes.
///
/// A frame whose start codes are all the 4-byte form is rewritten in its own
/// buffer, because a length is exactly as long as the code it replaces; that
/// is the common shape and it costs no allocation and no copy. Anything else
/// (a 3-byte code, bytes before the first code) is built into a new buffer of
/// exactly the right size.
pub fn annexb_to_avcc(mut frame: Vec<u8>) -> Vec<u8> {
    let nals: Vec<(usize, u32)> = annexb::nal_unit_ranges(&frame)
        .filter_map(avcc_nal)
        .collect();
    let end_of = |&(start, len): &(usize, u32)| start + len as usize;
    let in_place = match (nals.first(), nals.last()) {
        (Some(&(first, _)), Some(last)) => {
            first == 4
                && end_of(last) == frame.len()
                && nals
                    .windows(2)
                    .all(|pair| end_of(&pair[0]) + 4 == pair[1].0)
        }
        _ => false,
    };
    if in_place {
        for &(start, len) in &nals {
            frame[start - 4..start].copy_from_slice(&len.to_be_bytes());
        }
        return frame;
    }
    let total = nals.iter().map(|&(_, len)| 4 + len as usize).sum();
    let mut out = Vec::with_capacity(total);
    for nal in &nals {
        out.extend_from_slice(&nal.1.to_be_bytes());
        out.extend_from_slice(&frame[nal.0..end_of(nal)]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::annexb_to_avcc;

    /// The fixture `static/input.test.mjs` pinned `annexBToAvcc` with: a
    /// keyframe of SPS, PPS and IDR slice, mixing 4- and 3-byte start codes
    /// as a server does. The JS conversion is gone, so this is its oracle.
    const KEYFRAME: &[u8] = &[
        0, 0, 0, 1, 0x67, 0x64, 0x00, 0x0A, // SPS, 4 bytes
        0, 0, 0, 1, 0x68, 0xCE, 0x3C, 0x80, // PPS, 4 bytes
        0, 0, 1, 0x65, 0x88, 0x84, 0x21, 0x00, // IDR slice, 5 bytes (3-byte start code)
    ];

    #[test]
    fn annexb_to_avcc_rewrites_start_codes() {
        assert_eq!(
            annexb_to_avcc(KEYFRAME.to_vec()),
            vec![
                0, 0, 0, 4, 0x67, 0x64, 0x00, 0x0A, 0, 0, 0, 4, 0x68, 0xCE, 0x3C, 0x80, 0, 0, 0, 5,
                0x65, 0x88, 0x84, 0x21, 0x00,
            ]
        );
    }

    #[test]
    fn annexb_to_avcc_rewrites_four_byte_start_codes_in_the_frame_it_was_given() {
        // Only the start codes change, so the frame's own buffer carries the
        // result: no allocation and no copy per frame.
        let mut frame = Vec::with_capacity(4096);
        frame.extend_from_slice(&[0, 0, 0, 1, 0x67, 0x64, 0, 0, 0, 1, 0x65, 0x88]);
        let arrived_at = frame.as_ptr();
        let avcc = annexb_to_avcc(frame);
        assert_eq!(avcc, [0, 0, 0, 2, 0x67, 0x64, 0, 0, 0, 2, 0x65, 0x88]);
        assert!(std::ptr::eq(avcc.as_ptr(), arrived_at));
    }

    #[test]
    fn annexb_to_avcc_keeps_the_payload_of_an_odd_frame() {
        // A 3-byte start code first, so the lengths do not fit where the
        // codes were and the frame is rebuilt.
        assert_eq!(
            annexb_to_avcc(vec![0, 0, 1, 0x67, 0x64, 0, 0, 0, 1, 0x65, 0x88, 0x00]),
            vec![0, 0, 0, 2, 0x67, 0x64, 0, 0, 0, 3, 0x65, 0x88, 0x00]
        );
        // Trailing zeros of the last NAL are its own; the zeros in front of
        // a start code are not.
        assert_eq!(
            annexb_to_avcc(vec![0, 0, 0, 1, 0x67, 0x00, 0x00]),
            vec![0, 0, 0, 3, 0x67, 0x00, 0x00]
        );
    }

    #[test]
    fn annexb_to_avcc_has_nothing_to_say_about_bytes_that_are_not_a_frame() {
        // Whatever the stream turns out to hold, the conversion neither
        // panics nor invents a NAL: no start code, no output.
        assert!(annexb_to_avcc(Vec::new()).is_empty());
        assert!(annexb_to_avcc(vec![0, 0, 1]).is_empty());
        assert!(annexb_to_avcc(vec![0xFF, 0xFF, 0xFF, 0xFF]).is_empty());
        assert!(annexb_to_avcc(vec![0, 0, 1, 0, 0, 1]).is_empty());
    }
}
