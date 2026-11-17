//! The colour a sequence parameter set says its pictures are in, made to say
//! what the graphics channel's are.
//!
//! MS-RDPEGFX 3.3.8.3.1: the transformation from RGB to the YUV a server
//! codes "is based on full-range BT.709". Whether a stream says so is the
//! server's choice, in its sequence parameter set's VUI (ITU-T H.264 E.1.1,
//! E.2.1): gnome-remote-desktop names BT.709 there, and a Windows server
//! says full range and names no matrix (`colour_description_present_flag`
//! 0), which leaves it "unspecified": for the application to know. A
//! decoder that is not told guesses, and Chrome's guess for a full-range
//! stream is JPEG's, BT.601: every colour of a Windows video came out
//! wrong, a pink of (252, 125, 238) as (243, 105, 235), found 2026-11-17 by
//! the test suite holding the page to FreeRDP on a recording of Windows
//! Server 2025. WebCodecs lets a configuration name the colour space, and
//! Chrome's software decoder does not take it over what it guessed.
//!
//! So core, which knows what the stream is, says it in the stream:
//! [`with_rdp_colour`] gives a sequence parameter set a VUI with
//! `video_full_range_flag` 1 and a colour description of BT.709 primaries,
//! the sRGB transfer function, which a desktop's pixels are in, and BT.709
//! matrix coefficients (E.2.1, Tables E-3 to E-5: 1, 13, 1). One that says
//! so already is left alone, and so is one this cannot read.

/// `nal_unit_type` of a sequence parameter set (ITU-T H.264 Table 7-1).
pub const SEQUENCE_PARAMETER_SET: u8 = 7;

/// Table E-3: BT.709 primaries. Table E-5: BT.709 matrix coefficients.
const BT709: u32 = 1;
/// Table E-4: IEC 61966-2-1, sRGB.
const SRGB: u32 = 13;
/// Table E-2: `video_format` unspecified.
const VIDEO_FORMAT_UNSPECIFIED: u32 = 5;
/// The profiles whose sequence parameter set carries the chroma format and
/// scaling matrices (7.3.2.1.1).
const HIGH_PROFILES: [u32; 13] = [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135];

/// Bits of an RBSP, read from its start.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn bit(&mut self) -> Option<u32> {
        let byte = *self.bytes.get(self.at / 8)?;
        let bit = (byte >> (7 - self.at % 8)) & 1;
        self.at += 1;
        Some(u32::from(bit))
    }

    /// `u(n)`, `n` at most 32.
    fn u(&mut self, n: u32) -> Option<u32> {
        let mut value = 0u32;
        for _ in 0..n {
            value = (value << 1) | self.bit()?;
        }
        Some(value)
    }

    /// `ue(v)` (9.1): Exp-Golomb, at most 32 leading zeros.
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0u32;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        ((1u32 << zeros) - 1).checked_add(self.u(zeros)?)
    }

    /// `se(v)` (9.1.1), its value not needed: read past.
    fn se(&mut self) -> Option<()> {
        self.ue().map(|_| ())
    }
}

/// Bits written from the start of an RBSP.
#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    bits: usize,
}

impl Writer {
    fn put(&mut self, value: u32, n: u32) {
        for i in (0..n).rev() {
            if self.bits.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if (value >> i) & 1 == 1 {
                if let Some(last) = self.bytes.last_mut() {
                    *last |= 1 << (7 - self.bits % 8);
                }
            }
            self.bits += 1;
        }
    }

    /// The bits `from..to` of `bytes`.
    fn copy(&mut self, bytes: &[u8], from: usize, to: usize) {
        for at in from..to {
            let bit = bytes.get(at / 8).map_or(0, |b| (b >> (7 - at % 8)) & 1);
            self.put(u32::from(bit), 1);
        }
    }
}

/// Where a sequence parameter set's colour is said, in bits of its RBSP.
struct Layout {
    /// `vui_parameters_present_flag`.
    vui_flag: usize,
    /// `video_signal_type_present_flag`, where there is a VUI.
    signal_flag: Option<usize>,
    /// `video_full_range_flag` and `colour_description_present_flag`,
    /// where there is a video signal type, and what the first says.
    range_flag: Option<(usize, bool)>,
    /// The three bytes of the colour description, where there is one, and
    /// what they say.
    description: Option<(usize, [u32; 3])>,
}

/// `seq_parameter_set_data()` (7.3.2.1.1) read as far as its colour.
fn layout(rbsp: &[u8]) -> Option<Layout> {
    let mut r = Reader { bytes: rbsp, at: 0 };
    let profile = r.u(8)?;
    r.u(16)?; // constraint flags, level_idc
    r.ue()?; // seq_parameter_set_id
    if HIGH_PROFILES.contains(&profile) {
        let chroma_format = r.ue()?;
        if chroma_format == 3 {
            r.bit()?; // separate_colour_plane_flag
        }
        r.ue()?; // bit_depth_luma_minus8
        r.ue()?; // bit_depth_chroma_minus8
        r.bit()?; // qpprime_y_zero_transform_bypass_flag
        if r.bit()? == 1 {
            // seq_scaling_matrix_present_flag: scaling_list() (7.3.2.1.1.1).
            for list in 0..if chroma_format == 3 { 12 } else { 8 } {
                if r.bit()? == 0 {
                    continue;
                }
                let (mut last, mut next) = (8i64, 8i64);
                for _ in 0..if list < 6 { 16 } else { 64 } {
                    if next != 0 {
                        let code = i64::from(r.ue()?);
                        // se(v): codes 1, 2, 3, 4 are 1, -1, 2, -2.
                        let delta = if code % 2 == 1 {
                            (code + 1) / 2
                        } else {
                            -(code / 2)
                        };
                        next = (last + delta).rem_euclid(256);
                    }
                    if next != 0 {
                        last = next;
                    }
                }
            }
        }
    }
    r.ue()?; // log2_max_frame_num_minus4
    match r.ue()? {
        0 => {
            r.ue()?; // log2_max_pic_order_cnt_lsb_minus4
        }
        1 => {
            r.bit()?; // delta_pic_order_always_zero_flag
            r.se()?; // offset_for_non_ref_pic
            r.se()?; // offset_for_top_to_bottom_field
            let cycle = r.ue()?;
            if cycle > 255 {
                return None;
            }
            for _ in 0..cycle {
                r.se()?; // offset_for_ref_frame
            }
        }
        _ => {}
    }
    r.ue()?; // max_num_ref_frames
    r.bit()?; // gaps_in_frame_num_value_allowed_flag
    r.ue()?; // pic_width_in_mbs_minus1
    r.ue()?; // pic_height_in_map_units_minus1
    if r.bit()? == 0 {
        r.bit()?; // mb_adaptive_frame_field_flag
    }
    r.bit()?; // direct_8x8_inference_flag
    if r.bit()? == 1 {
        for _ in 0..4 {
            r.ue()?; // frame_crop offsets
        }
    }
    let mut found = Layout {
        vui_flag: r.at,
        signal_flag: None,
        range_flag: None,
        description: None,
    };
    if r.bit()? == 0 {
        return Some(found);
    }
    // vui_parameters() (E.1.1).
    if r.bit()? == 1 {
        // aspect_ratio_idc, and Extended_SAR's sar_width and sar_height.
        if r.u(8)? == 255 {
            r.u(32)?;
        }
    }
    if r.bit()? == 1 {
        r.bit()?; // overscan_appropriate_flag
    }
    found.signal_flag = Some(r.at);
    if r.bit()? == 0 {
        return Some(found);
    }
    r.u(3)?; // video_format
    found.range_flag = Some((r.at, r.bit()? == 1));
    if r.bit()? == 1 {
        found.description = Some((r.at, [r.u(8)?, r.u(8)?, r.u(8)?]));
    }
    Some(found)
}

/// `nal`'s payload without its emulation prevention bytes (7.4.1): each
/// `03` that follows two zeros.
fn rbsp_of(payload: &[u8]) -> Vec<u8> {
    let mut rbsp = Vec::with_capacity(payload.len());
    let mut zeros = 0;
    for &byte in payload {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        rbsp.push(byte);
    }
    rbsp
}

/// `rbsp` with emulation prevention put in (7.4.1): a `03` before any byte
/// of 3 or less that follows two zeros.
fn payload_of(rbsp: &[u8], out: &mut Vec<u8>) {
    let mut zeros = 0;
    for &byte in rbsp {
        if zeros >= 2 && byte <= 3 {
            out.push(3);
            zeros = 0;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
}

/// `sps`, a sequence parameter set NAL unit from its header byte, saying
/// that its pictures are full-range BT.709 of sRGB pixels, as MS-RDPEGFX
/// 3.3.8.3.1 says every picture of the graphics channel is. `None` when it
/// says so already, is no sequence parameter set, or cannot be read: it is
/// then handed on as it came.
///
/// A colour description it has keeps its primaries and transfer function;
/// one it lacks is given BT.709 primaries and the sRGB transfer function.
pub fn with_rdp_colour(sps: &[u8]) -> Option<Vec<u8>> {
    let (&header, payload) = sps.split_first()?;
    if header & 0x1F != SEQUENCE_PARAMETER_SET {
        return None;
    }
    let rbsp = rbsp_of(payload);
    let found = layout(&rbsp)?;
    // The RBSP's data ends before its stop bit, the last bit set (7.3.2.11).
    let last = rbsp.iter().rposition(|&b| b != 0)?;
    let stop = last * 8 + 7 - rbsp[last].trailing_zeros() as usize;

    let mut out = Writer::default();
    let description = |out: &mut Writer| {
        out.put(BT709, 8);
        out.put(SRGB, 8);
        out.put(BT709, 8);
    };
    match (found.signal_flag, found.range_flag, found.description) {
        (_, Some((range, full)), Some((at, [_, _, matrix]))) => {
            if full && matrix == BT709 {
                return None;
            }
            // Said, and said otherwise: the two values in place.
            out.copy(&rbsp, 0, range);
            out.put(1, 1);
            out.copy(&rbsp, range + 1, at + 16);
            out.put(BT709, 8);
            out.copy(&rbsp, at + 24, rbsp.len() * 8);
        }
        (_, Some((range, _)), None) => {
            // A video signal type with no colour description: the range,
            // the flag, and the description after it.
            out.copy(&rbsp, 0, range);
            out.put(0b11, 2);
            description(&mut out);
            out.copy(&rbsp, range + 2, stop);
            out.put(1, 1);
        }
        (Some(signal), None, _) => {
            // A VUI with no video signal type.
            out.copy(&rbsp, 0, signal);
            out.put(1, 1);
            out.put(VIDEO_FORMAT_UNSPECIFIED, 3);
            out.put(0b11, 2);
            description(&mut out);
            out.copy(&rbsp, signal + 1, stop);
            out.put(1, 1);
        }
        (None, _, _) => {
            // No VUI: one that says the colour and nothing else.
            out.copy(&rbsp, 0, found.vui_flag);
            out.put(1, 1);
            out.put(0b001, 3); // no aspect ratio, no overscan, a video signal type
            out.put(VIDEO_FORMAT_UNSPECIFIED, 3);
            out.put(0b11, 2);
            description(&mut out);
            // No chroma location, timing, HRD parameters, picture structure
            // or bitstream restriction.
            out.put(0, 6);
            out.put(1, 1);
        }
    }
    let mut nal = Vec::with_capacity(out.bytes.len() + 4);
    nal.push(header);
    payload_of(&out.bytes, &mut nal);
    Some(nal)
}

/// `stream`, an access unit as an Annex B byte stream, with each sequence
/// parameter set in it saying the graphics channel's colour
/// ([`with_rdp_colour`]). `None` when nothing in it changes, which is every
/// access unit but a key frame's.
pub fn stream_with_rdp_colour(stream: &[u8]) -> Option<Vec<u8>> {
    let mut out: Option<Vec<u8>> = None;
    let mut copied = 0;
    for range in super::annexb::nal_unit_ranges(stream) {
        let Some(sps) = with_rdp_colour(&stream[range.clone()]) else {
            continue;
        };
        let out = out.get_or_insert_with(|| Vec::with_capacity(stream.len() + 8));
        out.extend_from_slice(&stream[copied..range.start]);
        out.extend_from_slice(&sps);
        copied = range.end;
    }
    let mut out = out?;
    out.extend_from_slice(&stream[copied..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// The sequence parameter set Windows Server 2025 sent for a 1280 x 800
    /// desktop (recorded 2026-11-17): Main profile, level 3.2, a VUI whose
    /// video signal type says full range and no colour description, then
    /// timing information and a bitstream restriction.
    const WINDOWS: [u8; 24] = [
        0x67, 0x4D, 0x40, 0x20, 0x95, 0xA0, 0x14, 0x01, 0x96, 0x9B, 0x20, 0x00, 0x00, 0x03, 0x00,
        0x20, 0x00, 0x00, 0x07, 0x81, 0xB4, 0x11, 0x08, 0xD4,
    ];

    /// The same with the colour description put in by hand, from the
    /// syntax of E.1.1: after `9B`, whose last bit is the range flag, the
    /// description's flag and then 01, 0D, 01, which moves what follows by
    /// three whole bytes; the emulation prevention byte moves with the
    /// zeros it stands in.
    const WINDOWS_SAYING_BT709: [u8; 27] = [
        0x67, 0x4D, 0x40, 0x20, 0x95, 0xA0, 0x14, 0x01, 0x96, 0x9B, 0x80, 0x86, 0x80, 0xA0, 0x00,
        0x00, 0x03, 0x00, 0x20, 0x00, 0x00, 0x07, 0x81, 0xB4, 0x11, 0x08, 0xD4,
    ];

    /// Baseline profile, 1280 x 800, written by hand from 7.3.2.1.1 with no
    /// VUI: `vui_parameters_present_flag` is the bit before the stop bit.
    const NO_VUI: [u8; 9] = [0x67, 0x42, 0x00, 0x1E, 0xDA, 0x01, 0x40, 0x19, 0x64];
    /// The same with a VUI that has nothing in it.
    const EMPTY_VUI: [u8; 10] = [0x67, 0x42, 0x00, 0x1E, 0xDA, 0x01, 0x40, 0x19, 0x68, 0x02];
    /// And with a VUI that says the colour and nothing else, by hand.
    const VUI_SAYING_BT709: [u8; 14] = [
        0x67, 0x42, 0x00, 0x1E, 0xDA, 0x01, 0x40, 0x19, 0x69, 0xB8, 0x08, 0x68, 0x08, 0x10,
    ];

    #[test]
    fn a_windows_servers_parameter_set_is_given_its_colour_description() {
        assert_eq!(with_rdp_colour(&WINDOWS).unwrap(), WINDOWS_SAYING_BT709);
        // One that says it is left alone.
        assert_eq!(with_rdp_colour(&WINDOWS_SAYING_BT709), None);
    }

    #[test]
    fn a_parameter_set_without_a_vui_or_a_signal_type_is_given_one() {
        assert_eq!(with_rdp_colour(&NO_VUI).unwrap(), VUI_SAYING_BT709);
        assert_eq!(with_rdp_colour(&EMPTY_VUI).unwrap(), VUI_SAYING_BT709);
        assert_eq!(with_rdp_colour(&VUI_SAYING_BT709), None);
    }

    #[test]
    fn a_description_that_says_otherwise_is_corrected_in_place() {
        // BT.601's matrix (6) and limited range, the description's other
        // two values kept. The range flag is the last bit of 9B. The matrix
        // straddles two bytes: its first seven bits are the last seven of
        // 80 and its last bit the first of A0, and 6 is 0000 0110.
        let mut other = WINDOWS_SAYING_BT709;
        other[9] = 0x9A;
        other[12] = 0x83;
        other[13] = 0x20;
        let layout = layout(&rbsp_of(&other[1..])).unwrap();
        assert_eq!(layout.range_flag.map(|(_, full)| full), Some(false));
        assert_eq!(layout.description.map(|(_, d)| d), Some([1, 13, 6]));
        assert_eq!(with_rdp_colour(&other).unwrap(), WINDOWS_SAYING_BT709);
    }

    #[test]
    fn what_is_no_parameter_set_or_cannot_be_read_is_left_alone() {
        // A picture parameter set, a slice, nothing, and one cut short.
        assert_eq!(with_rdp_colour(&[0x68, 0xCE, 0x3C, 0x80]), None);
        assert_eq!(with_rdp_colour(&[0x65, 0x88, 0x84]), None);
        assert_eq!(with_rdp_colour(&[]), None);
        assert_eq!(with_rdp_colour(&WINDOWS[..6]), None);
        assert_eq!(with_rdp_colour(&[0x67]), None);
    }

    #[test]
    fn emulation_prevention_is_taken_out_and_put_back() {
        let payload = [1, 0, 0, 3, 0, 0, 3, 1, 0, 0, 0, 0, 3, 3];
        let rbsp = rbsp_of(&payload);
        assert_eq!(rbsp, [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 3]);
        let mut back = Vec::new();
        payload_of(&rbsp, &mut back);
        assert_eq!(back, [1, 0, 0, 3, 0, 0, 3, 1, 0, 0, 3, 0, 0, 3, 3]);
        assert_eq!(rbsp_of(&back), rbsp);
    }

    #[test]
    fn a_key_frames_stream_has_its_parameter_set_changed_and_nothing_else() {
        let mut stream = vec![0, 0, 0, 1];
        stream.extend_from_slice(&WINDOWS);
        stream.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xCE, 0x3C, 0x80]);
        stream.extend_from_slice(&[0, 0, 1, 0x65, 0x88, 0x84, 0x21]);
        let mut expected = vec![0, 0, 0, 1];
        expected.extend_from_slice(&WINDOWS_SAYING_BT709);
        expected.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xCE, 0x3C, 0x80]);
        expected.extend_from_slice(&[0, 0, 1, 0x65, 0x88, 0x84, 0x21]);
        assert_eq!(stream_with_rdp_colour(&stream).unwrap(), expected);
        // A picture with no parameter set is not copied at all.
        assert_eq!(stream_with_rdp_colour(&[0, 0, 1, 0x41, 0x9A, 0x02]), None);
        assert_eq!(stream_with_rdp_colour(&expected), None);
    }

    proptest! {
        /// Whatever a server calls a sequence parameter set: no panic, and
        /// what comes out says the colour, so a second pass changes nothing.
        #[test]
        fn arbitrary_bytes_never_panic_and_the_result_is_settled(
            body in proptest::collection::vec(any::<u8>(), 0..80),
        ) {
            let mut nal = vec![0x67];
            nal.extend_from_slice(&body);
            if let Some(said) = with_rdp_colour(&nal) {
                prop_assert_eq!(with_rdp_colour(&said), None);
                let layout = layout(&rbsp_of(&said[1..])).expect("readable");
                prop_assert_eq!(layout.range_flag.map(|(_, full)| full), Some(true));
                prop_assert_eq!(layout.description.map(|(_, d)| d[2]), Some(BT709));
            }
            let _ = stream_with_rdp_colour(&body);
        }

        /// A parameter set this wrote keeps every bit it had before its
        /// colour: the readable fixtures with arbitrary tails after them.
        #[test]
        fn a_tail_after_the_vui_is_kept(tail in proptest::collection::vec(any::<u8>(), 0..12)) {
            let mut nal = WINDOWS.to_vec();
            nal.extend_from_slice(&tail);
            if let Some(said) = with_rdp_colour(&nal) {
                // The first ten bytes, up to the range flag, are the same.
                prop_assert_eq!(&said[..10], &WINDOWS[..10]);
            }
        }
    }
}
