//! WASM-15: the AND/XOR pointer rules belong in core.
//!
//! MS-RDPBCGR 2.2.9.1.1.4.4 hands a pointer over as two bottom-up masks: an
//! AND mask of one bit per pixel and an XOR mask at `xor_bpp`. Turning that
//! into premultiplied-free top-down RGBA is core's, in one place,
//! `PointerEvent::to_rgba`, where the page once kept a copy of its own in
//! `static/index.html`.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use remo_core::PointerEvent;

const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

fn update(xor_bpp: u16, width: u16, height: u16, and_mask: &[u8], xor_data: &[u8]) -> PointerEvent {
    PointerEvent::Update {
        idx: 0,
        xor_bpp,
        hot_x: 0,
        hot_y: 0,
        width,
        height,
        and_mask: and_mask.to_vec(),
        xor_data: xor_data.to_vec(),
    }
}

fn px(rgba: &[u8], w: usize, x: usize, y: usize) -> [u8; 4] {
    let o = (y * w + x) * 4;
    [rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]]
}

#[test]
fn pointer_update_to_rgba_matches_frontends() {
    // 1 bpp: the AND/XOR truth table. 4x1, one mask row (2 bytes, 16-bit
    // aligned); a single row, so the bottom-up storage is not visible. The
    // inverting pixel stands beside opaque ones alone, so no outline of its
    // own falls on another (that is the next test's).
    // x:   0  1  2  3
    // and: 1  0  0  1
    // xor: 0  0  1  1
    let mono = update(1, 4, 1, &[0b1001_0000, 0], &[0b0011_0000, 0])
        .to_rgba()
        .expect("a 4x1 monochrome pointer converts");
    assert_eq!(mono.len(), 16);
    assert_eq!(px(&mono, 4, 0, 0), CLEAR, "and=1 xor=0");
    assert_eq!(px(&mono, 4, 1, 0), BLACK, "and=0 xor=0");
    assert_eq!(px(&mono, 4, 2, 0), WHITE, "and=0 xor=1");
    assert_eq!(px(&mono, 4, 3, 0), BLACK, "and=1 xor=1 (inverted -> black)");

    // 32 bpp with an alpha channel: BGRA source, each pixel's alpha its
    // own whatever the AND mask says. px0: alpha 200 -> kept, channels
    // swapped; px1: alpha 0 and=0 -> transparent; px2: alpha 0 and=1 ->
    // transparent.
    let colour = update(
        32,
        3,
        1,
        &[0b0010_0000, 0],
        &[1, 2, 3, 200, 4, 5, 6, 0, 7, 8, 9, 0],
    )
    .to_rgba()
    .expect("a 3x1 32-bpp pointer converts");
    assert_eq!(px(&colour, 3, 0, 0), [3, 2, 1, 200]);
    assert_eq!(px(&colour, 3, 1, 0), CLEAR);
    assert_eq!(px(&colour, 3, 2, 0), CLEAR);

    // 24 bpp: BGR source with rows padded to an even byte count. 1x2, so
    // stride ((1*3 + 1) >> 1) << 1 = 4 and the top row starts at byte 4.
    let bgr = update(24, 1, 2, &[0; 4], &[10, 20, 30, 0, 40, 50, 60, 0])
        .to_rgba()
        .expect("a 1x2 24-bpp pointer converts");
    assert_eq!(px(&bgr, 1, 0, 0), [60, 50, 40, 255], "rows are bottom-up");
    assert_eq!(px(&bgr, 1, 0, 1), [30, 20, 10, 255]);
}

/// SC-14 (docs/audit/2026-11-16-server-compatibility.md): xorgxrdp sends an
/// X cursor that has an alpha channel as 32 bpp with an AND mask of zeros
/// (rdpCursor.c: `memset(cur_mask, 0, ...)`), its transparency the alpha
/// alone. Read pixel by pixel against the AND mask, every transparent pixel
/// came out opaque black: a black square the pointer's whole size on an
/// xrdp desktop.
#[test]
fn a_32_bpp_pointer_with_alpha_ignores_its_and_mask() {
    // 4x2, stored bottom-up: an arrow's two opaque pixels, one half
    // transparent, the rest alpha 0 and colour 0, under an AND mask of
    // zeros, which read alone says opaque everywhere.
    #[rustfmt::skip]
    let xor = [
        0, 0, 0, 0,   0, 0, 0, 0,         0, 0, 0, 0,   0, 0, 0, 0,          // bottom row
        10, 20, 30, 255,   40, 50, 60, 255,   70, 80, 90, 128,   0, 0, 0, 0, // top row
    ];
    let rgba = update(32, 4, 2, &[0; 4], &xor).to_rgba().unwrap();
    assert_eq!(px(&rgba, 4, 0, 0), [30, 20, 10, 255]);
    assert_eq!(px(&rgba, 4, 1, 0), [60, 50, 40, 255]);
    assert_eq!(px(&rgba, 4, 2, 0), [90, 80, 70, 128]);
    assert_eq!(
        px(&rgba, 4, 3, 0),
        CLEAR,
        "alpha 0 under and=0 is transparent"
    );
    for x in 0..4 {
        assert_eq!(px(&rgba, 4, x, 1), CLEAR, "the bottom row, x={x}");
    }

    // What Windows and gnome-remote-desktop send, measured 2026-11-16: every
    // transparent pixel alpha 0 with its AND bit 1, or no AND mask at all;
    // and Windows sets the AND bit under some pixels that have alpha, which
    // keep it. Both read the same with and without the mask.
    let xor = [1, 2, 3, 77, 0, 0, 0, 0];
    for and_mask in [&[0b1100_0000u8, 0][..], &[0b0100_0000, 0], &[]] {
        let rgba = update(32, 2, 1, and_mask, &xor).to_rgba().unwrap();
        assert_eq!(px(&rgba, 2, 0, 0), [3, 2, 1, 77], "{and_mask:?}");
        assert_eq!(px(&rgba, 2, 1, 0), CLEAR, "{and_mask:?}");
    }
}

/// A 32 bpp pointer with no alpha anywhere has no alpha channel: its
/// transparency is the AND mask's, as at 24 bpp. No server of the 2026-11-16
/// round sends one, and reading its zeros as alpha would make it invisible.
#[test]
fn a_32_bpp_pointer_without_alpha_is_read_by_its_and_mask() {
    let rgba = update(
        32,
        3,
        1,
        &[0b0010_0000, 0],
        &[1, 2, 3, 0, 4, 5, 6, 0, 7, 8, 9, 0],
    )
    .to_rgba()
    .unwrap();
    assert_eq!(px(&rgba, 3, 0, 0), [3, 2, 1, 255], "and=0: opaque");
    assert_eq!(px(&rgba, 3, 1, 0), [6, 5, 4, 255]);
    assert_eq!(px(&rgba, 3, 2, 0), CLEAR, "and=1: transparent");

    // A black shape cut by the mask is a pointer too.
    let rgba = update(32, 2, 1, &[0b0100_0000, 0], &[0; 8])
        .to_rgba()
        .unwrap();
    assert_eq!(px(&rgba, 2, 0, 0), BLACK);
    assert_eq!(px(&rgba, 2, 1, 0), CLEAR);
}

/// A hidden X cursor with an alpha channel reaches xorgxrdp as all zeros,
/// which it sends as 32 bpp zeros under an AND mask of zeros: by the masks
/// alone an opaque black rectangle the pointer's whole size, which no
/// server means. It is drawn as nothing.
#[test]
fn a_32_bpp_pointer_of_zeros_alone_is_drawn_as_nothing() {
    let rgba = update(32, 32, 32, &[0; 128], &[0; 32 * 32 * 4])
        .to_rgba()
        .unwrap();
    assert!(
        rgba.iter().all(|b| *b == 0),
        "a hidden cursor, not a black square"
    );
    // One pixel the mask leaves transparent, and it is a shape again.
    let rgba = update(32, 2, 1, &[0b0100_0000, 0], &[0; 8])
        .to_rgba()
        .unwrap();
    assert_eq!(px(&rgba, 2, 0, 0), BLACK);
    // One coloured pixel, and it is a picture again.
    let rgba = update(32, 2, 1, &[0; 2], &[0, 0, 0, 0, 9, 0, 0, 0])
        .to_rgba()
        .unwrap();
    assert_eq!(px(&rgba, 2, 0, 0), BLACK);
    assert_eq!(px(&rgba, 2, 1, 0), [0, 0, 9, 255]);
}

/// The masks of a 24 bpp pointer of `width` x `height` that inverts the
/// screen at `inverting` (top-down) and leaves every other pixel out, as
/// Windows sends its text cursor: an AND mask of ones and a white XOR at
/// those pixels, both stored bottom-up.
fn inverting_24(width: usize, height: usize, inverting: &[(usize, usize)]) -> PointerEvent {
    let and_stride = width.div_ceil(16) * 2;
    let xor_stride = (width * 3).div_ceil(2) * 2;
    let mut xor = vec![0u8; xor_stride * height];
    for &(x, y) in inverting {
        let at = (height - 1 - y) * xor_stride + x * 3;
        xor[at..at + 3].copy_from_slice(&[255, 255, 255]);
    }
    update(
        24,
        width as u16,
        height as u16,
        &vec![0xFF; and_stride * height],
        &xor,
    )
}

/// What a pointer of inverting pixels must come out as: each of `inverting`
/// black, each other pixel touching one at a side or a corner white, the
/// rest clear.
fn assert_outlined(rgba: &[u8], width: usize, height: usize, inverting: &[(usize, usize)]) {
    let touches = |x: usize, y: usize| {
        inverting
            .iter()
            .any(|&(ix, iy)| ix.abs_diff(x) <= 1 && iy.abs_diff(y) <= 1)
    };
    for y in 0..height {
        for x in 0..width {
            let want = if inverting.contains(&(x, y)) {
                BLACK
            } else if touches(x, y) {
                WHITE
            } else {
                CLEAR
            };
            assert_eq!(px(rgba, width, x, y), want, "({x}, {y})");
        }
    }
}

/// SC-33 (docs/audit/2026-11-16-server-compatibility.md): Windows' text
/// cursor, as Windows Server 2025 sent it on 2026-11-19 over a Notepad: 24
/// bpp, 32 x 32, an AND mask of ones and 26 white XOR pixels, a stem of one
/// pixel and its two serifs, nothing opaque. Each pixel inverts the screen
/// (Win32's CreateCursor), which a browser cursor cannot; read by the AND
/// bit alone the whole cursor was transparent, and the pointer vanished
/// over every text field.
#[test]
fn windows_text_cursor_is_drawn_black_inside_a_white_outline() {
    let mut beam = Vec::new();
    for y in [2, 17] {
        beam.extend([7, 8, 9, 11, 12, 13].map(|x| (x, y)));
    }
    beam.extend((3..=16).map(|y| (10, y)));
    assert_eq!(beam.len(), 26, "the pixels Windows sent");
    let rgba = inverting_24(32, 32, &beam).to_rgba().unwrap();
    assert_outlined(&rgba, 32, 32, &beam);
}

/// The same rule at every depth that can say "invert": 1 bpp's AND 1 with
/// XOR 1, and 32 bpp with no alpha anywhere and a white XOR, where until
/// 2026-11-19 1 bpp drew it black alone, which vanished on a dark field,
/// and 32 bpp drew it as nothing.
#[test]
fn an_inverting_pixel_is_outlined_at_every_depth() {
    let centre = [(1, 1)];
    // 1 bpp, 3 x 3: every AND bit 1, the middle XOR bit 1.
    let rgba = update(
        1,
        3,
        3,
        &[0xE0, 0, 0xE0, 0, 0xE0, 0],
        &[0, 0, 0x40, 0, 0, 0],
    )
    .to_rgba()
    .unwrap();
    assert_outlined(&rgba, 3, 3, &centre);
    // 32 bpp with no alpha, 3 x 3, the middle white.
    let mut xor = vec![0u8; 3 * 3 * 4];
    xor[16..19].copy_from_slice(&[255, 255, 255]);
    let rgba = update(32, 3, 3, &[0xE0, 0, 0xE0, 0, 0xE0, 0], &xor)
        .to_rgba()
        .unwrap();
    assert_outlined(&rgba, 3, 3, &centre);
    // With an alpha channel the alpha alone decides, as SC-14 has it: a
    // white pixel of alpha 0 is transparent, and nothing is outlined. The
    // XOR data's first pixel is the bottom row's first, (0, 2).
    xor[3] = 255;
    let rgba = update(32, 3, 3, &[0xE0, 0, 0xE0, 0, 0xE0, 0], &xor)
        .to_rgba()
        .unwrap();
    assert_eq!(px(&rgba, 3, 0, 2), BLACK, "the one pixel with alpha");
    assert_eq!(px(&rgba, 3, 1, 1), CLEAR);
    assert_eq!(px(&rgba, 3, 2, 2), CLEAR);
}

/// The outline is drawn on transparent pixels alone: a pixel the pointer
/// paints keeps its colour, and a pixel the AND mask leaves out under a
/// colour other than white stays transparent and unoutlined.
#[test]
fn the_outline_takes_only_transparent_pixels() {
    // 24 bpp, 3 x 1, top row = the only row: an opaque red, an inverting
    // pixel, and a blue under the AND bit 1.
    let and = [0b0110_0000, 0];
    let xor = [0, 0, 255, 255, 255, 255, 255, 0, 0, 0];
    let rgba = update(24, 3, 1, &and, &xor).to_rgba().unwrap();
    assert_eq!(
        px(&rgba, 3, 0, 0),
        [255, 0, 0, 255],
        "the opaque red keeps its colour"
    );
    assert_eq!(px(&rgba, 3, 1, 0), BLACK, "the inverting pixel");
    assert_eq!(px(&rgba, 3, 2, 0), WHITE, "a transparent pixel beside it");
    let rgba = update(24, 1, 1, &[0x80, 0], &[255, 0, 0, 0])
        .to_rgba()
        .unwrap();
    assert_eq!(px(&rgba, 1, 0, 0), CLEAR, "blue under the AND bit 1");
}

#[test]
fn rows_are_stored_bottom_up() {
    // 1x2 monochrome: mask row 0 (the bottom) is transparent, row 1 (the
    // top) is opaque black; output row 0 is the top.
    let rgba = update(1, 1, 2, &[0b1000_0000, 0, 0b0000_0000, 0], &[0, 0, 0, 0])
        .to_rgba()
        .unwrap();
    assert_eq!(px(&rgba, 1, 0, 0), BLACK, "top row from the last mask row");
    assert_eq!(px(&rgba, 1, 0, 1), CLEAR, "bottom row from the first");

    let mut xor_data = vec![0u8; 8];
    xor_data[..4].copy_from_slice(&[1, 1, 1, 255]); // stored first = bottom
    xor_data[4..].copy_from_slice(&[9, 9, 9, 255]);
    let rgba = update(32, 1, 2, &[0; 4], &xor_data).to_rgba().unwrap();
    assert_eq!(px(&rgba, 1, 0, 0), [9, 9, 9, 255]);
    assert_eq!(px(&rgba, 1, 0, 1), [1, 1, 1, 255]);
}

#[test]
fn short_masks_read_as_transparent_or_zero() {
    // A server is free to send less than the geometry implies. Missing AND
    // bytes count as 1 (transparent); missing XOR bits as 0.
    let rgba = update(1, 2, 1, &[], &[]).to_rgba().unwrap();
    assert_eq!(px(&rgba, 2, 0, 0), CLEAR);
    assert_eq!(px(&rgba, 2, 1, 0), CLEAR);
    // AND byte present, XOR missing: black.
    let rgba = update(1, 2, 1, &[0, 0], &[]).to_rgba().unwrap();
    assert_eq!(px(&rgba, 2, 0, 0), BLACK);
    // 32 bpp: a pixel past the end of the XOR data stays clear.
    let rgba = update(32, 3, 1, &[0b0010_0000, 0], &[1, 2, 3, 200, 4, 5, 6, 0])
        .to_rgba()
        .unwrap();
    assert_eq!(px(&rgba, 3, 0, 0), [3, 2, 1, 200]);
    assert_eq!(px(&rgba, 3, 2, 0), CLEAR);
    // 24 bpp: likewise, and the AND mask still makes a present pixel clear.
    let bgr = [10, 20, 30, 0, 40, 50, 60, 0];
    let rgba = update(24, 1, 2, &[0b1000_0000, 0, 0, 0], &bgr)
        .to_rgba()
        .unwrap();
    assert_eq!(px(&rgba, 1, 0, 1), CLEAR);
    let rgba = update(24, 1, 2, &[0; 4], &bgr[..5]).to_rgba().unwrap();
    assert_eq!(px(&rgba, 1, 0, 0), CLEAR);
    assert_eq!(px(&rgba, 1, 0, 1), [30, 20, 10, 255]);
}

#[test]
fn nothing_to_draw_converts_to_nothing() {
    assert_eq!(update(32, 0, 4, &[], &[]).to_rgba(), None);
    assert_eq!(update(32, 4, 0, &[], &[]).to_rgba(), None);
    // Depths outside 1, 24 and 32: core decodes none of them.
    for bpp in [0u16, 4, 8, 15, 16, 31, 33] {
        assert_eq!(
            update(bpp, 4, 4, &[0; 8], &[0; 64]).to_rgba(),
            None,
            "{bpp}"
        );
    }
    // A pointer that is not a bitmap has no pixels of its own.
    assert_eq!(PointerEvent::Hide.to_rgba(), None);
    assert_eq!(PointerEvent::Cached(3).to_rgba(), None);
}

#[test]
fn a_pointer_too_large_to_hold_is_refused_rather_than_aborting() {
    // width and height come straight off the wire as u16
    // (`parse_pointer_update`) and nothing in the PDU bounds them, so a
    // 16-byte update can ask for 65535 * 65535 * 4 bytes, and on a machine
    // that overcommits the zeroing that follows such an allocation is what
    // kills the process.
    assert_eq!(
        update(32, u16::MAX, u16::MAX, &[], &[]).to_rgba(),
        None,
        "a 17 GB pointer is not converted"
    );
    // The bound is MS-RDPBCGR's largest pointer, 384 x 384
    // (LARGE_POINTER_FLAG_384x384, 2.2.7.2.7), which this client
    // advertises and a Large Pointer update (2.2.9.1.2.1.11) may carry, so
    // no conforming server goes past it. Until 2026-10-23 it was 16 MiB of
    // RGBA, 2048 x 2048, which the wasm then held up to four times a cache
    // slot for each view (audit 2026-10-22, BUG-009).
    assert_eq!(
        update(32, 384, 384, &[], &[]).to_rgba().map(|p| p.len()),
        Some(384 * 384 * 4)
    );
    assert_eq!(update(32, 385, 384, &[], &[]).to_rgba(), None);
    assert_eq!(update(32, 384, 385, &[], &[]).to_rgba(), None);
    assert_eq!(update(32, 2048, 2048, &[], &[]).to_rgba(), None);
}

proptest::proptest! {
    #[test]
    fn any_mask_lengths_never_panic_and_the_size_is_w_h_4(
        bpp in proptest::prop_oneof![
            proptest::prelude::Just(1u16),
            proptest::prelude::Just(24),
            proptest::prelude::Just(32),
            proptest::prelude::Just(8),
        ],
        w in 1u16..40,
        h in 1u16..40,
        and_mask in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..400),
        xor_data in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..6400),
    ) {
        match update(bpp, w, h, &and_mask, &xor_data).to_rgba() {
            Some(rgba) => {
                proptest::prop_assert_ne!(bpp, 8);
                proptest::prop_assert_eq!(rgba.len(), w as usize * h as usize * 4);
                if bpp != 32 {
                    // Every pixel is either fully clear or fully opaque.
                    proptest::prop_assert!(rgba.chunks(4).all(|p| p[3] == 0 || p[3] == 255));
                }
            }
            None => proptest::prop_assert_eq!(bpp, 8),
        }
    }
}
