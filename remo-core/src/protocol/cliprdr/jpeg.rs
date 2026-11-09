//! A JPEG's size, read from its frame header and nothing else
//! (docs/design/2026-10-25-clipboard-image-formats.md, 2), as `png.rs` reads
//! a PNG's IHDR: core passes a remote JPEG through undecoded, so its cap
//! bounds the bytes and not the pixels, and the frame header's width and
//! height let the handler hold `width × height × 4` to the image cap and
//! give the frontend the dimensions to show.
//!
//! Untrusted bytes: nothing here indexes or slices without checking first,
//! and nothing is allocated. Each step of the walk consumes at least two
//! bytes, so it ends.

/// SOI, the marker a JPEG starts with (ITU-T T.81, B.2.1).
const SOI: [u8; 2] = [0xFF, 0xD8];

/// The width and height the first frame header declares (T.81, B.2.2: a
/// SOF marker's segment holds the sample precision, then the number of
/// lines and the number of samples per line), or `None` when the bytes do
/// not start as a JPEG, no frame header comes before the scan or the end,
/// or a side is 0: a height of 0 is one a DNL marker defines later
/// (B.2.5), which this reader does not follow.
///
/// The segments before the frame header (B.1.1.2: a marker, optionally
/// preceded by fill bytes, then for most markers a two-byte length that
/// counts itself) are stepped over by their lengths; the standalone
/// markers (SOI, TEM, RSTn) have none.
pub(crate) fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut rest = bytes.strip_prefix(&SOI)?;
    loop {
        // Fill bytes before a marker: any number of 0xFF (B.1.1.2).
        let (&first, after) = rest.split_first()?;
        if first != 0xFF {
            return None;
        }
        let mut at = after;
        while let Some((&0xFF, more)) = at.split_first() {
            at = more;
        }
        let (&marker, after) = at.split_first()?;
        match marker {
            // Standalone: another SOI, TEM, a restart marker.
            0xD8 | 0x01 | 0xD0..=0xD7 => {
                rest = after;
                continue;
            }
            // SOS or EOI before any frame header: no size to read.
            0xDA | 0xD9 => return None,
            _ => {}
        }
        let (length, after) = after.split_first_chunk::<2>()?;
        let length = usize::from(u16::from_be_bytes(*length));
        let (body, after) = after.split_at_checked(length.checked_sub(2)?)?;
        // SOF0 to SOF15 but DHT (C4), JPG (C8) and DAC (CC), which share the
        // range (B.1.1.3).
        if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let (_precision, dimensions) = body.split_first()?;
            let (lines, dimensions) = dimensions.split_first_chunk::<2>()?;
            let (samples, _) = dimensions.split_first_chunk::<2>()?;
            let height = u32::from(u16::from_be_bytes(*lines));
            let width = u32::from(u16::from_be_bytes(*samples));
            return (width > 0 && height > 0).then_some((width, height));
        }
        rest = after;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// A segment: its marker, its length counting the two length bytes, its
    /// body.
    fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
        let mut s = vec![0xFF, marker];
        s.extend_from_slice(
            &(u16::try_from(body.len() + 2).unwrap())
                .to_le_bytes()
                .map(|_| 0)[..0],
        );
        s.extend_from_slice(&(u16::try_from(body.len() + 2).unwrap()).to_be_bytes());
        s.extend_from_slice(body);
        s
    }

    /// A frame header for `w × h`: 8-bit precision, one component.
    fn sof(marker: u8, w: u16, h: u16) -> Vec<u8> {
        let mut body = vec![8];
        body.extend_from_slice(&h.to_be_bytes());
        body.extend_from_slice(&w.to_be_bytes());
        body.extend_from_slice(&[1, 1, 0x11, 0]);
        segment(marker, &body)
    }

    /// The start of a JFIF file: SOI, APP0, a quantisation table, the frame
    /// header, then whatever follows.
    fn jpeg(w: u16, h: u16) -> Vec<u8> {
        let mut j = SOI.to_vec();
        j.extend(segment(0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0"));
        j.extend(segment(0xDB, &[0; 65]));
        j.extend(sof(0xC0, w, h));
        j.extend(segment(0xDA, &[1, 1, 0, 0, 0x3F, 0]));
        j.extend_from_slice(&[0x12, 0x34, 0xFF, 0xD9]);
        j
    }

    #[test]
    fn the_frame_header_gives_the_size_past_the_segments_before_it() {
        assert_eq!(jpeg_size(&jpeg(640, 480)), Some((640, 480)));
        assert_eq!(jpeg_size(&jpeg(1, 1)), Some((1, 1)));
        assert_eq!(jpeg_size(&jpeg(65535, 65535)), Some((65535, 65535)));
        // Progressive (SOF2), and a frame header first thing after SOI.
        let mut progressive = SOI.to_vec();
        progressive.extend(sof(0xC2, 20, 10));
        assert_eq!(jpeg_size(&progressive), Some((20, 10)));
        // Fill bytes before a marker, and restart markers, are stepped over.
        let mut filled = SOI.to_vec();
        filled.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xD0]);
        filled.extend_from_slice(&[0xFF]);
        filled.extend(sof(0xC1, 3, 4));
        assert_eq!(jpeg_size(&filled), Some((3, 4)));
    }

    #[test]
    fn what_is_not_a_jpeg_with_a_frame_header_has_no_size() {
        assert_eq!(jpeg_size(b""), None);
        assert_eq!(jpeg_size(&[0xFF]), None);
        assert_eq!(jpeg_size(b"GIF89a"), None);
        assert_eq!(jpeg_size(&[0x89, 0x50, 0x4E, 0x47]), None, "a PNG");
        // SOI alone, or SOI then EOI, or the scan before any frame header.
        assert_eq!(jpeg_size(&SOI), None);
        assert_eq!(jpeg_size(&[0xFF, 0xD8, 0xFF, 0xD9]), None);
        let mut scan_first = SOI.to_vec();
        scan_first.extend(segment(0xDA, &[1]));
        scan_first.extend(sof(0xC0, 4, 4));
        assert_eq!(jpeg_size(&scan_first), None);
        // DHT, JPG and DAC share the SOF range and are not frame headers.
        for marker in [0xC4, 0xC8, 0xCC] {
            let mut j = SOI.to_vec();
            j.extend(sof(marker, 5, 6));
            j.extend_from_slice(&[0xFF, 0xD9]);
            assert_eq!(jpeg_size(&j), None, "marker {marker:#x}");
        }
        // A height of 0 is defined later by DNL: not read.
        let mut dnl = SOI.to_vec();
        dnl.extend(sof(0xC0, 7, 0));
        assert_eq!(jpeg_size(&dnl), None);
        // Cut short: in a length, in a body, in the frame header.
        let whole = jpeg(640, 480);
        for cut in [3, 4, 10, whole.len() - 20] {
            let short = &whole[..cut];
            if jpeg_size(short).is_some() {
                assert!(cut >= 4 + 20 + 69 + 11, "cut at {cut} gave a size");
            }
        }
        // A segment length under 2 is malformed.
        assert_eq!(jpeg_size(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x01]), None);
        // A byte where a marker should start.
        assert_eq!(jpeg_size(&[0xFF, 0xD8, 0x00, 0xC0]), None);
    }

    proptest! {
        /// Any bytes: a size or none, never a panic.
        #[test]
        fn any_bytes_give_a_size_or_none(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
            let _ = jpeg_size(&bytes);
        }

        /// A frame header's dimensions read back, past any run of other
        /// segments before it.
        #[test]
        fn a_built_header_reads_back(
            w in 1u16..=u16::MAX,
            h in 1u16..=u16::MAX,
            marker in proptest::sample::select(vec![0xC0u8, 0xC1, 0xC2, 0xC3, 0xC9, 0xCA, 0xCF]),
            before in proptest::collection::vec((0xE0u8..=0xEF, proptest::collection::vec(any::<u8>(), 0..40)), 0..4),
        ) {
            let mut j = SOI.to_vec();
            for (m, body) in &before {
                j.extend(segment(*m, body));
            }
            j.extend(sof(marker, w, h));
            prop_assert_eq!(jpeg_size(&j), Some((u32::from(w), u32::from(h))));
        }
    }
}
