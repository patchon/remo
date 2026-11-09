//! A GIF's size, read from its header, logical screen descriptor and first
//! image descriptor (docs/design/2026-10-25-clipboard-image-formats.md, 2),
//! as `png.rs` reads a PNG's IHDR: core passes a remote GIF through
//! undecoded, so its cap must bound the pixels the frontend decodes, and a
//! browser sizes a GIF by the union of its logical screen and its first
//! frame. A frame placed past the screen is therefore the picture's size
//! (measured: Chrome takes the union, Firefox the first frame), and reading
//! the screen alone let a 1x1 screen with a 16000x16000 frame past the cap
//! (R3-01, docs/audit/2026-11-06-release-review). `width × height × 4` of the
//! union is what the handler holds to the image cap.
//!
//! Untrusted bytes: nothing here indexes without checking first, and nothing
//! is allocated. Every step consumes at least one byte and the extension
//! walk's sub-blocks are each at least one, so it ends.

/// The two signatures a GIF starts with (GIF89a specification, 17: the
/// signature `GIF` and the version `87a` or `89a`).
const SIGNATURES: [&[u8; 6]; 2] = [b"GIF87a", b"GIF89a"];

/// The picture's size: the union of the logical screen descriptor (GIF89a,
/// 18) and the first image descriptor (20), `(max(screen_w, left + width),
/// max(screen_h, top + height))`, which bounds what either engine decodes;
/// the logical screen alone when a well-formed stream reaches its trailer
/// (27) with no image before it, since the browser then renders no frame; or
/// `None` when the bytes do not start as a GIF, the union is empty, or the
/// stream is malformed before the reader reaches an image or the trailer, so
/// the reader never bounds less than the browser decodes.
pub(crate) fn gif_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let (header, rest) = bytes.split_first_chunk::<6>()?;
    if !SIGNATURES.contains(&header) {
        return None;
    }
    // Logical Screen Descriptor (GIF89a, 18): width, height, a packed field,
    // the background colour index and the pixel aspect ratio.
    let (screen_w, rest) = rest.split_first_chunk::<2>()?;
    let (screen_h, rest) = rest.split_first_chunk::<2>()?;
    let (&packed, rest) = rest.split_first()?;
    let (_bg_and_aspect, mut rest) = rest.split_first_chunk::<2>()?;
    let (screen_w, screen_h) = (
        u32::from(u16::from_le_bytes(*screen_w)),
        u32::from(u16::from_le_bytes(*screen_h)),
    );
    // The Global Colour Table, when the packed field's flag (bit 7) is set:
    // 3 × 2^(n+1) bytes, n the low three bits (GIF89a, 18 and 19).
    if packed & 0x80 != 0 {
        let entries = 1usize << ((packed & 0x07) + 1);
        rest = rest.get(3 * entries..)?;
    }
    // The blocks up to the first Image Descriptor (GIF89a, 20): every
    // extension is stepped over, the trailer leaves the logical screen
    // alone, and any byte this reader cannot place refuses the whole GIF.
    loop {
        let (&block, after) = rest.split_first()?;
        match block {
            // Image Descriptor (20): the separator, then left, top, width and
            // height, each a 16-bit little-endian field; left + width reaches
            // at most 131,070, inside a u32.
            0x2C => {
                let (left, after) = after.split_first_chunk::<2>()?;
                let (top, after) = after.split_first_chunk::<2>()?;
                let (width, after) = after.split_first_chunk::<2>()?;
                let (height, _) = after.split_first_chunk::<2>()?;
                let right =
                    u32::from(u16::from_le_bytes(*left)) + u32::from(u16::from_le_bytes(*width));
                let bottom =
                    u32::from(u16::from_le_bytes(*top)) + u32::from(u16::from_le_bytes(*height));
                let (w, h) = (screen_w.max(right), screen_h.max(bottom));
                return (w > 0 && h > 0).then_some((w, h));
            }
            // An extension (23 to 26): the introducer, a label byte, then
            // data sub-blocks (15) up to the zero-length Block Terminator
            // (16); the Graphic Control, Comment, Plain Text and Application
            // extensions all take this form.
            0x21 => {
                let (_label, mut blocks) = after.split_first()?;
                loop {
                    let (&len, more) = blocks.split_first()?;
                    if len == 0 {
                        rest = more;
                        break;
                    }
                    blocks = more.get(usize::from(len)..)?;
                }
            }
            // The Trailer (27): a well-formed GIF with no image before it, so
            // the browser renders no frame and the logical screen bounds it.
            0x3B => return (screen_w > 0 && screen_h > 0).then_some((screen_w, screen_h)),
            // Any other byte where a block should start: refuse rather than
            // guess, so the reader never bounds less than the browser decodes.
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// A GIF of `signature`: a logical screen of `screen`, no global colour
    /// table, an optional Graphic Control Extension, then a first image
    /// descriptor of `frame` (left, top, width, height), and the trailer.
    fn gif(
        signature: &[u8; 6],
        screen: (u16, u16),
        gce: bool,
        frame: Option<(u16, u16, u16, u16)>,
    ) -> Vec<u8> {
        let mut g = signature.to_vec();
        g.extend_from_slice(&screen.0.to_le_bytes());
        g.extend_from_slice(&screen.1.to_le_bytes());
        g.extend_from_slice(&[0x00, 0x00, 0x00]); // no GCT, background, aspect
        if gce {
            g.extend_from_slice(&[0x21, 0xF9, 0x04, 0, 0, 0, 0, 0x00]);
        }
        if let Some((left, top, w, h)) = frame {
            g.push(0x2C);
            g.extend_from_slice(&left.to_le_bytes());
            g.extend_from_slice(&top.to_le_bytes());
            g.extend_from_slice(&w.to_le_bytes());
            g.extend_from_slice(&h.to_le_bytes());
            g.push(0x00); // the frame's packed field
        } else {
            g.push(0x3B); // trailer
        }
        g
    }

    #[test]
    fn a_frame_at_the_origin_is_the_screen_size_when_they_match() {
        let g = gif(b"GIF89a", (320, 200), true, Some((0, 0, 320, 200)));
        assert_eq!(gif_size(&g), Some((320, 200)));
        let g = gif(b"GIF87a", (1, 65535), false, Some((0, 0, 1, 65535)));
        assert_eq!(gif_size(&g), Some((1, 65535)));
    }

    #[test]
    fn a_first_frame_larger_than_the_screen_is_the_union() {
        // The screen says 1x1; the frame at (50, 40) is 300x200, so the
        // picture the browser decodes is 350x240 (R3-01).
        let g = gif(b"GIF89a", (1, 1), true, Some((50, 40, 300, 200)));
        assert_eq!(gif_size(&g), Some((350, 240)));
        // A 0x0 screen, which browsers show at the frame's size, is taken.
        let g = gif(b"GIF89a", (0, 0), false, Some((0, 0, 48, 48)));
        assert_eq!(gif_size(&g), Some((48, 48)));
        // The larger of the screen and the frame on each axis.
        let g = gif(b"GIF89a", (400, 10), false, Some((0, 0, 20, 300)));
        assert_eq!(gif_size(&g), Some((400, 300)));
    }

    #[test]
    fn a_global_colour_table_is_stepped_over() {
        // GCT flag with the maximum size (768 bytes), then the frame.
        let mut g = b"GIF89a".to_vec();
        g.extend_from_slice(&2u16.to_le_bytes());
        g.extend_from_slice(&2u16.to_le_bytes());
        g.push(0xF7); // GCT flag, size 7 -> 256 entries, 768 bytes
        g.extend_from_slice(&[0, 0]);
        g.extend_from_slice(&[0; 768]);
        g.extend_from_slice(&[0x2C]);
        g.extend_from_slice(&0u16.to_le_bytes()); // left
        g.extend_from_slice(&0u16.to_le_bytes()); // top
        g.extend_from_slice(&64u16.to_le_bytes()); // width
        g.extend_from_slice(&48u16.to_le_bytes()); // height
        g.push(0x00);
        assert_eq!(gif_size(&g), Some((64, 48)));
    }

    #[test]
    fn a_well_formed_gif_with_no_image_is_the_screen() {
        // The reader reaches the trailer having placed every block: the
        // browser renders no frame, so the logical screen bounds it.
        let g = gif(b"GIF89a", (320, 200), true, None);
        assert_eq!(gif_size(&g), Some((320, 200)));
    }

    #[test]
    fn what_is_not_a_readable_gif_has_no_size() {
        assert_eq!(gif_size(b""), None);
        assert_eq!(gif_size(b"GIF89"), None);
        assert_eq!(gif_size(b"GIF90a\x01\0\x01\0\0\0\0"), None, "bad version");
        assert_eq!(gif_size(b"GIF89a\x01\0\x01"), None, "cut in the height");
        // A GCT the bytes do not hold: refused, not guessed.
        assert_eq!(gif_size(b"GIF89a\x01\0\x01\0\x81\0\0"), None);
        // A first image whose fields are cut short.
        let mut cut = gif(b"GIF89a", (1, 1), false, Some((0, 0, 10, 10)));
        cut.truncate(cut.len() - 3);
        assert_eq!(gif_size(&cut), None, "cut in the image descriptor");
        // Empty: a 0x0 screen with a 0x0 frame.
        assert_eq!(
            gif_size(&gif(b"GIF89a", (0, 0), false, Some((0, 0, 0, 0)))),
            None
        );
        assert_eq!(
            gif_size(&[0x89, 0x50, 0x4E, 0x47, 0, 0, 0, 0, 0, 0]),
            None,
            "a PNG"
        );
    }

    proptest! {
        #[test]
        fn any_bytes_give_a_size_or_none(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
            let _ = gif_size(&bytes);
        }

        /// Whatever the screen and the first frame, the size is at least the
        /// frame's right and bottom edges, so the handler's `w × h × 4` can
        /// never undercount what the browser decodes.
        #[test]
        fn the_size_is_never_less_than_the_first_frame(
            sw in 0u16..=u16::MAX,
            sh in 0u16..=u16::MAX,
            left in 0u16..2000,
            top in 0u16..2000,
            w in 0u16..2000,
            h in 0u16..2000,
            gce in any::<bool>(),
            old in any::<bool>(),
        ) {
            let sig = if old { b"GIF87a" } else { b"GIF89a" };
            let g = gif(sig, (sw, sh), gce, Some((left, top, w, h)));
            if let Some((rw, rh)) = gif_size(&g) {
                prop_assert!(rw >= u32::from(left) + u32::from(w));
                prop_assert!(rh >= u32::from(top) + u32::from(h));
                prop_assert!(rw >= u32::from(sw) && rh >= u32::from(sh));
            } else {
                // Only an empty union has no size.
                prop_assert!(u32::from(sw).max(u32::from(left) + u32::from(w)) == 0
                    || u32::from(sh).max(u32::from(top) + u32::from(h)) == 0);
            }
        }
    }
}
