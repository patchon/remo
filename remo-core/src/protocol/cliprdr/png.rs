//! A PNG's size, read from its IHDR chunk and nothing else
//! (docs/design/2026-10-17-clipboard-images.md, open question 1, built as
//! the design's default).
//!
//! Core passes a remote PNG through undecoded, so its cap bounds the bytes
//! and not the pixels: a PNG of a few hundred kilobytes can declare 20,000 ×
//! 20,000 pixels, which the browser's decoder would expand to 1.6 GB while
//! writing it to the clipboard. Reading the declared width and height lets
//! the handler hold `width × height × 4` to the image cap, and gives the
//! frontend the dimensions to show. The CRC and every other chunk are left
//! to the decoder that reads the image.
//!
//! Untrusted bytes: nothing here indexes or slices without checking first,
//! and nothing is allocated.

/// The PNG signature (PNG Specification, Third Edition, 5.2).
const SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
/// IHDR's chunk type (5.6, 11.2.1).
const IHDR: [u8; 4] = *b"IHDR";
/// IHDR's data length: width, height and five one-byte fields (11.2.1).
const IHDR_LEN: u32 = 13;
/// The largest width or height 11.2.1 allows, 2³¹ − 1.
const MAX_SIDE: u32 = (1 << 31) - 1;

/// The width and height a PNG's IHDR declares, or `None` when the bytes do
/// not start as a PNG: the signature (5.2), then a first chunk (5.3, 5.6)
/// of type IHDR whose length is 13, then a width and height that are each
/// at least 1 and at most 2³¹ − 1 (11.2.1).
pub(crate) fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let (signature, rest) = bytes.split_first_chunk::<8>()?;
    if *signature != SIGNATURE {
        return None;
    }
    // Chunk layout (5.3): length, type, data, CRC; integers big-endian (7.1).
    let (length, rest) = rest.split_first_chunk::<4>()?;
    let (kind, rest) = rest.split_first_chunk::<4>()?;
    let (width, rest) = rest.split_first_chunk::<4>()?;
    let (height, _) = rest.split_first_chunk::<4>()?;
    if u32::from_be_bytes(*length) != IHDR_LEN || *kind != IHDR {
        return None;
    }
    let (width, height) = (u32::from_be_bytes(*width), u32::from_be_bytes(*height));
    let side = 1..=MAX_SIDE;
    (side.contains(&width) && side.contains(&height)).then_some((width, height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// The start of a PNG: signature, then IHDR declaring `w × h`, 8-bit RGBA,
    /// with a CRC this reader does not check.
    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut p = SIGNATURE.to_vec();
        p.extend_from_slice(&13u32.to_be_bytes());
        p.extend_from_slice(b"IHDR");
        p.extend_from_slice(&w.to_be_bytes());
        p.extend_from_slice(&h.to_be_bytes());
        p.extend_from_slice(&[8, 6, 0, 0, 0]);
        p.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        p
    }

    #[test]
    fn a_pngs_ihdr_gives_its_size() {
        assert_eq!(png_size(&png(48, 48)), Some((48, 48)));
        assert_eq!(png_size(&png(20_000, 1)), Some((20_000, 1)));
        assert_eq!(
            png_size(&png(MAX_SIDE, MAX_SIDE)),
            Some((MAX_SIDE, MAX_SIDE))
        );
        // Up to the height is all it reads.
        assert_eq!(png_size(&png(3, 4)[..24]), Some((3, 4)));
    }

    #[test]
    fn what_does_not_start_as_a_png_has_no_size() {
        assert_eq!(png_size(&[]), None);
        assert_eq!(png_size(&png(3, 4)[..23]), None);
        let mut bmp = png(3, 4);
        bmp[..2].copy_from_slice(b"BM");
        assert_eq!(png_size(&bmp), None);
        let mut other = png(3, 4);
        other[12..16].copy_from_slice(b"IDAT");
        assert_eq!(png_size(&other), None, "IHDR comes first");
        let mut long = png(3, 4);
        long[8..12].copy_from_slice(&14u32.to_be_bytes());
        assert_eq!(png_size(&long), None);
        for (w, h) in [(0, 1), (1, 0), (MAX_SIDE + 1, 1), (1, u32::MAX)] {
            assert_eq!(png_size(&png(w, h)), None, "{w} x {h}");
        }
    }

    proptest! {
        /// Untrusted bytes: any input, never a panic, and a size only when
        /// the signature is there.
        #[test]
        fn reading_arbitrary_bytes_never_panics(
            data in proptest::collection::vec(any::<u8>(), 0..64),
        ) {
            if png_size(&data).is_some() {
                prop_assert!(data.starts_with(&SIGNATURE));
            }
        }

        #[test]
        fn any_legal_size_is_read_back(w in 1..=MAX_SIDE, h in 1..=MAX_SIDE) {
            prop_assert_eq!(png_size(&png(w, h)), Some((w, h)));
        }
    }
}
