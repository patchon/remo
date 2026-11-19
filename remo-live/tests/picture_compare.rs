//! The test suite's comparison of two pictures
//! (`examples/support/pictures.rs`): equality where there is no H.264, and
//! where there is, a bound that lets pass what two correct clients differ
//! by and nothing a person would call a fault
//! (`docs/design/2026-11-17-the-test-suite.md`, 5).

// The pictures here are made from loop counters and literals the tests own,
// so a cast cannot truncate or lose the sign of anything a peer chose.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test pictures built from the tests' own small numbers"
)]

#[path = "../examples/support/pictures.rs"]
mod pictures;

use pictures::{
    compare, compare_to_screen, rgb_first, Bound, Fault, Picture, Verdict, CODEC_REACH, EQUAL,
    FAILED, SCREEN_BLOCK, SCREEN_TILE, WITHIN,
};
use proptest::prelude::*;

const BOUND: Bound = Bound { luma: 3, chroma: 3 };

/// A picture of `width` x `height`, each pixel `rgb(x, y)`.
fn picture(width: usize, height: usize, rgb: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            pixels.extend_from_slice(&rgb(x, y));
            pixels.push(0xFF);
        }
    }
    pixels
}

fn of(pixels: &[u8], width: usize) -> Picture<'_> {
    Picture {
        width,
        height: pixels.len() / 4 / width,
        pixels,
    }
}

#[test]
fn equal_pictures_pass_and_the_fourth_byte_is_not_looked_at() {
    let ours = picture(8, 6, |x, y| [x as u8 * 30, y as u8 * 40, 7]);
    let mut theirs = ours.clone();
    for pixel in theirs.as_chunks_mut::<4>().0 {
        pixel[3] = 0;
    }
    let mut marks = Vec::new();
    let verdict = compare(of(&ours, 8), of(&theirs, 8), None, Some(&mut marks)).unwrap();
    assert_eq!(verdict, Verdict::default());
    assert!(verdict.passed());
    assert_eq!(marks, [EQUAL; 48]);
}

#[test]
fn without_a_bound_one_level_of_one_pixel_fails_and_is_found() {
    let theirs = picture(8, 6, |_, _| [100, 100, 100]);
    let mut ours = theirs.clone();
    ours[(4 * 8 + 5) * 4 + 1] = 101;
    let mut marks = Vec::new();
    let verdict = compare(of(&ours, 8), of(&theirs, 8), None, Some(&mut marks)).unwrap();
    assert_eq!((verdict.differ, verdict.failed), (1, 1));
    assert_eq!(verdict.differ_in, Some((5, 4, 6, 5)));
    assert_eq!(verdict.failed_in, Some((5, 4, 6, 5)));
    assert!(!verdict.passed());
    assert_eq!(marks[4 * 8 + 5], FAILED);
    assert_eq!(marks.iter().filter(|&&m| m != EQUAL).count(), 1);
}

/// What two correct clients differ by: the conversion's rounding, a level
/// or two of luma on a flat colour.
#[test]
fn a_roundings_worth_of_luma_is_within_the_bound_and_more_is_not() {
    let theirs = picture(8, 6, |_, _| [100, 100, 100]);
    let near = picture(8, 6, |_, _| [102, 102, 102]);
    let verdict = compare(of(&near, 8), of(&theirs, 8), Some(BOUND), None).unwrap();
    assert_eq!(
        (verdict.differ, verdict.failed, verdict.worst_luma),
        (48, 0, 2)
    );
    let far = picture(8, 6, |_, _| [110, 110, 110]);
    let mut marks = Vec::new();
    let verdict = compare(of(&far, 8), of(&theirs, 8), Some(BOUND), Some(&mut marks)).unwrap();
    assert_eq!(
        (verdict.differ, verdict.failed, verdict.worst_luma),
        (48, 48, 10)
    );
    assert_eq!(marks, [FAILED; 48]);
}

/// A colour from its luma and its two chroma values, MS-RDPEGFX
/// 3.3.8.3.1's reverse transformation.
fn colour(y: f64, cb: f64, cr: f64) -> [u8; 3] {
    let level = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    [
        level(y + 1.5748 * cr),
        level(y - 0.1873 * cb - 0.4681 * cr),
        level(y + 1.8556 * cb),
    ]
}

/// The other thing they differ by: colour is coded at half resolution, and
/// one client repeats a sample where another blends it with the next. At an
/// edge between a red and a blue of one luma, the pixel beside the edge is
/// then the one colour, the other, or anything between, at that same luma.
#[test]
fn a_colour_blended_from_its_neighbours_is_within_the_bound() {
    let (red, blue) = (colour(90.0, -16.0, 70.0), colour(90.0, 60.0, -20.0));
    let edge = |x: usize| if x < 4 { red } else { blue };
    let theirs = picture(8, 6, |x, _| edge(x));
    // The column left of the edge takes a third of the next sample.
    let blend = colour(90.0, -16.0 + 76.0 / 3.0, 70.0 - 90.0 / 3.0);
    let ours = picture(8, 6, |x, _| if x == 3 { blend } else { edge(x) });
    let mut marks = Vec::new();
    let verdict = compare(of(&ours, 8), of(&theirs, 8), Some(BOUND), Some(&mut marks)).unwrap();
    assert_eq!((verdict.differ, verdict.failed), (6, 0), "{verdict:?}");
    assert_eq!(marks[3], WITHIN);
    assert_eq!(verdict.differ_in, Some((3, 0, 4, 6)));

    // The same colour in the middle of the red, with no blue beside it, is
    // a fault: nothing around it spans it.
    let ours = picture(8, 6, |x, _| if x == 1 { blend } else { edge(x) });
    let verdict = compare(of(&ours, 8), of(&theirs, 8), Some(BOUND), None).unwrap();
    assert_eq!((verdict.differ, verdict.failed), (6, 6));
    assert_eq!(verdict.failed_in, Some((1, 0, 2, 6)));
}

/// What the maintainer asked the suite for above all: a picture one pixel
/// out of place is a fault, bound or no bound. Luma is coded at every
/// pixel, so black text on white moved by one fails at each of its edges,
/// however much its neighbours span.
#[test]
fn a_picture_one_pixel_out_of_place_fails_under_the_bound() {
    let text = |x: usize, _: usize| {
        if x.is_multiple_of(4) {
            [0u8, 0, 0]
        } else {
            [255u8, 255, 255]
        }
    };
    let theirs = picture(16, 4, text);
    let ours = picture(16, 4, |x, y| text(x + 1, y));
    let verdict = compare(of(&ours, 16), of(&theirs, 16), Some(BOUND), None).unwrap();
    assert_eq!(
        verdict.differ, 32,
        "each stroke's old place and its new one"
    );
    assert_eq!(verdict.failed, 32);
    assert_eq!(verdict.worst_luma, 255);
}

/// What the suite was built to catch: a block of an earlier picture left
/// where a newer one belongs.
#[test]
fn a_block_of_another_picture_fails_whatever_the_bound() {
    let theirs = picture(64, 48, |x, y| [(x * 3) as u8, (y * 5) as u8, 90]);
    let ours = picture(64, 48, |x, y| {
        if (16..32).contains(&x) && (16..32).contains(&y) {
            // The same picture from 16 rows further down.
            [(x * 3) as u8, ((y + 16) * 5) as u8, 90]
        } else {
            [(x * 3) as u8, (y * 5) as u8, 90]
        }
    });
    let verdict = compare(of(&ours, 64), of(&theirs, 64), Some(BOUND), None).unwrap();
    assert_eq!(verdict.differ, 256);
    assert_eq!(verdict.failed, 256, "every pixel of the block");
    assert_eq!(verdict.failed_in, Some((16, 16, 32, 32)));
}

#[test]
fn pictures_of_two_sizes_or_the_wrong_bytes_are_refused() {
    let small = picture(4, 4, |_, _| [0, 0, 0]);
    let large = picture(8, 4, |_, _| [0, 0, 0]);
    assert!(compare(of(&small, 4), of(&large, 8), None, None)
        .unwrap_err()
        .contains("4x4 against one of 8x4"));
    let short = Picture {
        width: 4,
        height: 4,
        pixels: &small[..60],
    };
    assert!(compare(short, of(&small, 4), None, None)
        .unwrap_err()
        .contains("which take 64"));
}

#[test]
fn freerdps_blue_first_pixels_are_turned_red_first() {
    assert_eq!(
        rgb_first(&[1, 2, 3, 4, 5, 6, 7, 8]),
        [3, 2, 1, 4, 7, 6, 5, 8]
    );
}

proptest! {
    /// Whatever two pictures hold: equal pixels never fail, a bound never
    /// fails more than no bound does, and the marks say what the counts do.
    #[test]
    fn the_counts_and_the_marks_agree(
        a in proptest::collection::vec(any::<u8>(), 5 * 4 * 4),
        b in proptest::collection::vec(any::<u8>(), 5 * 4 * 4),
        same in proptest::collection::vec(any::<bool>(), 20),
    ) {
        let mut b = b;
        for (i, same) in same.iter().enumerate() {
            if *same {
                b[i * 4..i * 4 + 3].copy_from_slice(&a[i * 4..i * 4 + 3]);
            }
        }
        let mut exact = Vec::new();
        let strict = compare(of(&a, 5), of(&b, 5), None, Some(&mut exact)).unwrap();
        let mut marks = Vec::new();
        let bounded = compare(of(&a, 5), of(&b, 5), Some(BOUND), Some(&mut marks)).unwrap();
        prop_assert_eq!(strict.differ, strict.failed);
        prop_assert_eq!(bounded.differ, strict.differ);
        prop_assert!(bounded.failed <= strict.failed);
        prop_assert_eq!(marks.iter().filter(|&&m| m == FAILED).count(), bounded.failed);
        prop_assert_eq!(marks.iter().filter(|&&m| m != EQUAL).count(), bounded.differ);
        for (i, same) in same.iter().enumerate() {
            if *same {
                prop_assert_eq!(marks[i], EQUAL);
            }
        }
        prop_assert_eq!(strict.differ == 0, strict.differ_in.is_none());
    }
}

// The screen check (the design, 29): a canvas held to the guest's own
// screenshot by what a lossy codec does and a fault does not.

/// Colours that differ from every neighbour, as a photograph's or noise's
/// do: detail everywhere, so a move of a pixel shows.
fn texture(x: usize, y: usize) -> [u8; 3] {
    let h = (x as u32).wrapping_mul(73_856_093) ^ (y as u32).wrapping_mul(19_349_663);
    [h as u8, (h >> 8) as u8, (h >> 16) as u8]
}

/// `rgb` with `by` added to each channel, held to 0..=255.
fn nudged(rgb: [u8; 3], by: [i32; 3]) -> [u8; 3] {
    [0, 1, 2].map(|k| (i32::from(rgb[k]) + by[k]).clamp(0, 255) as u8)
}

#[test]
fn a_screen_the_canvas_has_pixel_for_pixel_passes_every_tile_exact() {
    let screen = picture(130, 70, texture);
    let mut marks = Vec::new();
    let verdict = compare_to_screen(
        of(&screen, 130),
        of(&screen, 130),
        CODEC_REACH,
        Some(&mut marks),
    )
    .unwrap();
    assert!(verdict.passed(), "{verdict:?}");
    // 130 x 70 in tiles of 64: three across, two down, the last of each cut.
    assert_eq!((verdict.tiles, verdict.exact_tiles), (6, 6));
    assert!(marks.iter().all(|&m| m == EQUAL));
    assert_eq!((SCREEN_TILE, SCREEN_BLOCK), (64, 16));
}

#[test]
fn a_codecs_small_errors_either_side_of_the_truth_pass() {
    let screen = picture(128, 128, texture);
    let noise =
        |x: usize, y: usize, k: usize| [-3, -2, -1, 0, 1, 2, 3][(x * 31 + y * 17 + k * 7) % 7];
    let ours = picture(128, 128, |x, y| {
        nudged(texture(x, y), [0, 1, 2].map(|k| noise(x, y, k)))
    });
    let mut marks = Vec::new();
    let verdict = compare_to_screen(
        of(&ours, 128),
        of(&screen, 128),
        CODEC_REACH,
        Some(&mut marks),
    )
    .unwrap();
    assert!(verdict.passed(), "{verdict:?}");
    assert_eq!(verdict.exact_tiles, 0);
    assert!(verdict.worst_pixel <= 3);
    assert!(marks.iter().all(|&m| m != FAILED) && marks.contains(&WITHIN));
}

#[test]
fn a_ramp_half_a_level_dark_is_no_move() {
    // Ramps of a level every two pixels between white gaps, which give the
    // tile detail down it, and the canvas a level dark at two pixels in
    // three: moved a pixel along the ramp, the canvas fits a little better,
    // as Windows Server 2025's ramps did, and that is no move.
    let ramp = |x: usize, y: usize| {
        if y % 16 < 2 {
            [255; 3]
        } else {
            [(x / 2) as u8; 3]
        }
    };
    let screen = picture(128, 64, ramp);
    let ours = picture(128, 64, |x, y| {
        let dark = i32::from((x + y) % 3 != 0 && y % 16 >= 2);
        nudged(ramp(x, y), [-dark; 3])
    });
    let verdict = compare_to_screen(of(&ours, 128), of(&screen, 128), CODEC_REACH, None).unwrap();
    assert!(verdict.passed(), "{verdict:?}");
}

#[test]
fn a_canvas_one_pixel_to_the_right_is_found_moved() {
    let screen = picture(128, 128, texture);
    let ours = picture(128, 128, |x, y| texture(x.saturating_sub(1), y));
    let verdict = compare_to_screen(of(&ours, 128), of(&screen, 128), CODEC_REACH, None).unwrap();
    assert!(!verdict.passed());
    let moves: Vec<_> = verdict
        .faults
        .iter()
        .filter_map(|f| match f {
            Fault::Shift { dx, dy, .. } => Some((*dx, *dy)),
            _ => None,
        })
        .collect();
    assert_eq!(moves, [(1, 0); 4], "{verdict:?}");
}

/// A colour as a decoder that took BT.709's YCbCr for BT.601's draws it:
/// the colours off by the matrix (CLAUDE.md, H.264 / AVC's colour
/// description).
fn as_601(rgb: [u8; 3]) -> [u8; 3] {
    let [r, g, b] = rgb.map(f64::from);
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let (cb, cr) = ((b - y) / 1.8556, (r - y) / 1.5748);
    let back = [
        y + 1.402 * cr,
        y - 0.344_136 * cb - 0.714_136 * cr,
        y + 1.772 * cb,
    ];
    back.map(|v| v.round().clamp(0.0, 255.0) as u8)
}

#[test]
fn colours_read_through_the_wrong_matrix_are_a_bias() {
    // Patches of saturated colours, flat, a tile's worth each: no detail to
    // place them by, and the colour is what is wrong.
    let patches = [[230, 30, 40], [40, 200, 60], [30, 60, 220], [240, 200, 30]];
    let patch = |x: usize, y: usize| patches[(x / 64 + 2 * (y / 64)) % 4];
    let screen = picture(128, 128, patch);
    let ours = picture(128, 128, |x, y| as_601(patch(x, y)));
    let verdict = compare_to_screen(of(&ours, 128), of(&screen, 128), CODEC_REACH, None).unwrap();
    assert!(
        verdict
            .faults
            .iter()
            .any(|f| matches!(f, Fault::Bias { .. })),
        "{verdict:?}"
    );
    assert!(!verdict
        .faults
        .iter()
        .any(|f| matches!(f, Fault::Shift { .. })));
}

#[test]
fn a_block_left_from_another_picture_is_found() {
    let screen = picture(128, 128, texture);
    let mut ours = screen.clone();
    for y in 32..48 {
        for x in 32..48 {
            let (to, from) = ((y * 128 + x) * 4, ((y + 48) * 128 + x + 48) * 4);
            ours.copy_within(from..from + 4, to);
        }
    }
    let verdict = compare_to_screen(of(&ours, 128), of(&screen, 128), CODEC_REACH, None).unwrap();
    assert!(
        verdict
            .faults
            .iter()
            .any(|f| matches!(f, Fault::Block { x: 32, y: 32, .. })),
        "{verdict:?}"
    );
}

#[test]
fn one_pixel_lost_is_found_where_no_mean_would() {
    // SC-31's corner: a dark pixel at a tile's last place that a canvas
    // drew light. One pixel moves no block's mean far and no tile's bias.
    let screen = picture(
        128,
        128,
        |x, y| if (x, y) == (63, 63) { [0; 3] } else { [255; 3] },
    );
    let ours = picture(128, 128, |_, _| [255; 3]);
    let mut marks = Vec::new();
    let verdict = compare_to_screen(
        of(&ours, 128),
        of(&screen, 128),
        CODEC_REACH,
        Some(&mut marks),
    )
    .unwrap();
    assert_eq!(
        verdict.faults,
        [Fault::Pixel {
            x: 63,
            y: 63,
            levels: 255
        }]
    );
    assert_eq!(marks.iter().filter(|&&m| m == FAILED).count(), 1);
    assert_eq!(marks[63 * 128 + 63], FAILED);
}

#[test]
fn a_screen_of_another_size_is_refused() {
    let (a, b) = (picture(8, 6, texture), picture(6, 8, texture));
    assert!(compare_to_screen(of(&a, 8), of(&b, 6), CODEC_REACH, None).is_err());
}

proptest! {
    /// A codec's error of a few levels either side, anywhere on a picture of
    /// detail, is never a fault.
    #[test]
    fn a_codecs_few_levels_never_fail(
        noise in proptest::collection::vec(-4i32..=4, 64 * 64 * 3),
    ) {
        let screen = picture(64, 64, texture);
        let ours = picture(64, 64, |x, y| {
            let i = (y * 64 + x) * 3;
            nudged(texture(x, y), [noise[i], noise[i + 1], noise[i + 2]])
        });
        let verdict = compare_to_screen(of(&ours, 64), of(&screen, 64), CODEC_REACH, None).unwrap();
        prop_assert!(verdict.passed(), "{:?}", verdict.faults);
    }
}
