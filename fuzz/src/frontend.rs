//! What the browser does with each event a session hands it, before it
//! reaches the page (`remo-wasm/src/deliver.rs`, `cursors.rs`): a bitmap
//! converted to RGBA, a pointer shape converted and made into the cursor
//! pair every pixel ratio the page draws at takes. The targets that drive a
//! session run these too, since the bytes they convert are the server's,
//! and hold them to their contracts:
//!
//! - `Bitmap::to_rgba` is empty or exactly `width * height * 4` bytes;
//! - an `Update` that `recv_event` returned always converts
//!   (`PointerEvent::to_rgba`: a session drops every one it refuses when it
//!   reads the PDU), to its `width * height * 4` bytes;
//! - each image of a cursor pair holds its own `width * height * 4` bytes,
//!   and the sharp one is there exactly when a ratio above one shrank the
//!   base (`PixelRatio::cursor_pair`).

use remo_core::display::dpi::PixelRatio;
use remo_core::{PointerEvent, RdpEvent};

/// The ratios a page draws at: whole, the fractions the test suite checks,
/// and two above.
const RATIOS: [f64; 5] = [1.0, 1.25, 1.5, 2.0, 3.0];

/// One event, as the browser's delivery takes it.
pub(crate) fn deliver(event: &RdpEvent) {
    match event {
        RdpEvent::Bitmap(bitmaps) => {
            for b in bitmaps {
                let rgba = b.to_rgba();
                let pixels =
                    usize::try_from(b.width).unwrap_or(0) * usize::try_from(b.height).unwrap_or(0);
                assert!(
                    rgba.is_empty() || rgba.len() == pixels * 4,
                    "a {}x{} bitmap at {} bpp converted to {} bytes",
                    b.width,
                    b.height,
                    b.bits_per_pixel,
                    rgba.len()
                );
            }
        }
        RdpEvent::Pointer(pointer) => cursor(pointer),
        _ => {}
    }
}

fn cursor(pointer: &PointerEvent) {
    let PointerEvent::Update {
        width,
        height,
        hot_x,
        hot_y,
        xor_bpp,
        ..
    } = pointer
    else {
        return;
    };
    let rgba = pointer.to_rgba().unwrap_or_else(|| {
        panic!("a {width}x{height} pointer at {xor_bpp} bpp the session handed on does not convert")
    });
    let (w, h) = (u32::from(*width), u32::from(*height));
    assert_eq!(
        rgba.len(),
        usize::from(*width) * usize::from(*height) * 4,
        "a {w}x{h} pointer converted to {} bytes",
        rgba.len()
    );
    for ratio in RATIOS {
        let r = PixelRatio::from_f64(ratio).expect("a ratio above zero");
        let pair = r.cursor_pair(&rgba, w, h, (u32::from(*hot_x), u32::from(*hot_y)));
        let whole = |p: &remo_core::display::dpi::CursorPixels| {
            u64::try_from(p.rgba.len()).ok() == Some(u64::from(p.width) * u64::from(p.height) * 4)
        };
        assert!(
            whole(&pair.base),
            "a {w}x{h} pointer at {ratio}: a base of {}x{} with {} bytes",
            pair.base.width,
            pair.base.height,
            pair.base.rgba.len()
        );
        if let Some(sharp) = &pair.sharp {
            assert!(
                ratio > 1.0 && whole(sharp),
                "a {w}x{h} pointer at {ratio}: a sharp image of {}x{} with {} bytes",
                sharp.width,
                sharp.height,
                sharp.rgba.len()
            );
        }
    }
}
