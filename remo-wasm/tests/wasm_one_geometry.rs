// Native-only: it reads the crate's own sources. The browser tests are the
// `*_browser.rs` files, run by `wasm-pack test`.
#![cfg(not(target_arch = "wasm32"))]

//! Guard: the browser's display geometry is core's, and this crate keeps no
//! copy of it.
//!
//! "Use all screens" takes its layout, its pointer mapping, the view a
//! picture belongs to and each view's cursor from `remo_core::display`,
//! through `desk.rs` and the cursor step it shares, `cursors.rs` (item 5 of
//! `docs/design/2026-09-25-browser-multi-monitor.md`); one monitor and A
//! are to take theirs through `canvas.rs`
//! (`docs/design/2026-10-02-page-geometry-onto-core.md`). A second
//! copy drifts: the X.509 walker (SEC-11), the pointer AND/XOR converter and
//! the GCC Connect Response parser each did, and each time the tests pointed
//! at the copy the live path did not use. This keeps them out of the wasm,
//! scanning the way `mod one_walker` in
//! `remo-proxy/src/tests.rs` does.
//!
//! It keys on each item's declaration in code, not in comments: a type by
//! `struct`, `enum` or `impl` and its name, a function by its name, and
//! where that name is common enough to mean something else, by a type from
//! core its signature takes as well. A method of core's cannot be copied
//! onto core's own type from here (Rust allows no inherent impl of a foreign
//! type), so a copy of one would be a free function, and the distinctive
//! method names are listed as those. The ones left out are names too common
//! to key on: `measure`, `from_f64`, `ONE` and `shrinks` of `PixelRatio`,
//! and `pad`, the cursor pair's padding; `new`, `desktop`, `clamp`, `shift`
//! and `point` of `Viewport` and `DesktopPart`; `right`, `bottom` and `size`
//! of `LocalDisplay`; and `insert`, `contains` and `show` of
//! `PointerCache`. A copy under another name passes; what this stops is the
//! geometry coming back as it is written in core.
//!
//! The page keeps no copy either since the page geometry design
//! (`docs/design/2026-10-02-page-geometry-onto-core.md`): one monitor and A
//! take their sizes, CSS size, pointer, cursor and clip from core through
//! `canvas.rs` and the `onH264` clip, as C does through `desk.rs`. The page
//! is JavaScript, which this does not read; its counterpart is the page
//! geometry guard in `static/input.test.mjs`, which fails if one of the
//! retired names is declared there again.

use std::fs;
use std::path::{Path, PathBuf};

/// Every `.rs` file under `src/`, with its text.
fn crate_sources() -> Vec<(PathBuf, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut pending = vec![root];
    let mut out = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).expect("readable source dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&path).expect("readable source file");
                out.push((path, text));
            }
        }
    }
    assert!(!out.is_empty(), "no sources found to scan");
    out
}

/// Core's display items, as a copy would declare them: the words that open
/// the declaration, and for a function whose name alone is too common, a
/// type its signature has to name as well.
const CORES: &[(&str, Option<&str>)] = &[
    // display::dpi. Every method is in `impl PixelRatio`, whose fields are
    // private to core; the distinctive ones are listed for a free-function
    // copy.
    ("struct PixelRatio", None),
    ("impl PixelRatio", None),
    ("const MAX_DENOMINATOR", None),
    ("fn device_size(", None),
    ("fn device_offset(", None),
    ("fn pointer_pixel(", None),
    ("fn window_size(", Some("u16")),
    ("fn window_extent(", None),
    ("fn device_extent(", None),
    ("fn desktop_scale(", None),
    ("fn scale_to_ask(", None),
    ("fn window_length(", None),
    ("fn window_cursor(", None),
    ("fn hot_within(", None),
    ("fn cursor_pair(", None),
    ("struct CursorPair", None),
    ("struct CursorPixels", None),
    ("fn gcd(", None),
    // protocol::rdpedisp's, which every layout display control asks for
    // passes through before it is placed, and the sides a monitor may have,
    // which `LocalDisplay` holds a window to as well.
    ("fn nearest_legal_size(", None),
    ("const MIN_DIMENSION", None),
    ("const MAX_DIMENSION", None),
    // display::monitors
    ("struct LocalDisplay", None),
    ("fn display_control_monitors(", None),
    ("fn place_monitors(", None),
    ("enum Away", None),
    ("fn clear_of(", None),
    ("struct DesktopPart", None),
    ("impl DesktopPart", None),
    ("fn holds(", Some("DesktopPart")),
    ("fn clip(", Some("DesktopPart")),
    ("struct PictureClip", None),
    ("fn picture_clip(", None),
    ("fn window_at(", Some("DesktopPart")),
    ("fn served_parts(", None),
    ("struct WindowGeometry", None),
    ("fn retarget_pointer(", None),
    ("struct Viewport", None),
    ("impl Viewport", None),
    ("fn unscaled(", None),
    ("fn to_desktop(", None),
    ("fn scale_axis(", None),
    ("fn desktop_point(", None),
    // The letterbox, the Desk's own `fit` until one window on a touch screen
    // needed it too (docs/design/2026-10-20-phone-step-1.md).
    ("fn letterbox(", None),
    // How many of the display's pixels a desktop shown whole and zoomed has
    // to each of its own (docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md).
    ("fn shown_density(", None),
    // display::pointer
    ("const CLASSIC_WIDTH", None),
    ("struct PointerImage", None),
    ("fn ratio_for(", Some("PixelRatio")),
    ("struct PointerCache", None),
    ("impl PointerCache", None),
    ("fn usual_width(", None),
];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `text` without its comment lines, so that a comment naming an item is
/// not taken for the item.
fn code(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The declarations in `text` that would be a copy of one of core's, by the
/// words that open them.
fn copies(text: &str) -> Vec<&'static str> {
    let code = code(text);
    CORES
        .iter()
        .filter(|(opens, taking)| {
            code.match_indices(opens).any(|(at, _)| {
                let rest = &code[at + opens.len()..];
                let whole_word = !code[..at].chars().next_back().is_some_and(is_word)
                    && !(opens.ends_with(is_word) && rest.chars().next().is_some_and(is_word));
                // The signature, up to the body or the end of the item.
                let signature = rest.split(['{', ';']).next().unwrap_or(rest);
                whole_word && taking.is_none_or(|t| signature.contains(t))
            })
        })
        .map(|(opens, _)| *opens)
        .collect()
}

#[test]
fn the_display_geometry_is_not_defined_here() {
    let mut found = Vec::new();
    for (path, text) in crate_sources() {
        for opens in copies(&text) {
            found.push(format!("{} declares {opens}", path.display()));
        }
    }
    assert!(
        found.is_empty(),
        "the display geometry lives in remo_core::display: {}",
        found.join(", ")
    );
}

/// The calls of core's rules each file makes, outside its unit tests: the
/// other half of the scan above, so that it looks at a crate that uses the
/// geometry and not at one that has none. Each list is the file's own, so
/// that a call moved from one file to another moves its entry too.
const CALLS: &[(&str, &[&str])] = &[
    (
        "desk.rs",
        &[
            // Every layout Use all screens asks for, the login's included,
            // is core's, with MS-RDPEDISP 2.2.2.2.1's even widths.
            "display_control_monitors(",
            "desktop_point(",
            "window_at(",
            "pointer_pixel(",
            ".show(",
            // A view's measure against what it asked for, and a screen's
            // bounds in device pixels.
            "window_size(",
            "device_size(",
            // A view letterboxed into its room, and a picture carried into
            // a part.
            "letterbox(",
        ],
    ),
    // A login's scale from the page's ratio, and the scale a mid-session
    // resize asks for.
    ("login.rs", &["desktop_scale", "scale_to_ask("]),
    // The cursor step the Desk shares (R9 of
    // `docs/design/2026-10-02-page-geometry-onto-core.md`).
    ("cursors.rs", &["cursor_pair("]),
    // One monitor and A: a desktop in device pixels and its scale, and a
    // layout's parts as served (R2); and `OneCanvas`, the one canvas's CSS
    // size (R6), its pointer over one view whose part is the whole store
    // (R7) and its cursors (R9).
    (
        "canvas.rs",
        &[
            "device_size(",
            "desktop_scale(",
            "served_parts(",
            "desktop_point(",
            "pointer_pixel(",
            "device_extent(",
            "window_extent(",
            ".show(",
            // The whole desktop fitted into a touch screen's window, and
            // the density it is shown at there.
            "letterbox(",
            "shown_density(",
        ],
    ),
    // Where each H.264 picture is painted, worked out by the session task
    // for every frontend's `onH264` (R11).
    ("session.rs", &["picture_clip("]),
];

/// `text` up to its unit tests: the lines before the first `#[cfg(...)]`
/// that names `test`, which opens `mod tests` in this crate's sources.
fn library(text: &str) -> String {
    text.lines()
        .take_while(|line| {
            let line = line.trim_start();
            !(line.starts_with("#[cfg(") && line.split(|c: char| !is_word(c)).any(|w| w == "test"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The calls in `calls` that `text`'s code does not make outside its unit
/// tests.
fn missing_calls(text: &str, calls: &[&'static str]) -> Vec<&'static str> {
    let code = code(&library(text));
    calls
        .iter()
        .copied()
        .filter(|call| !code.contains(call))
        .collect()
}

/// Each file in [`CALLS`] calls core's rules, so the scan above is looking
/// at a crate that uses the geometry, not one that has none.
#[test]
fn each_file_takes_its_geometry_from_core() {
    let sources = crate_sources();
    let mut found = Vec::new();
    for (file, calls) in CALLS {
        let Some((_, text)) = sources.iter().find(|(path, _)| path.ends_with(file)) else {
            found.push(format!("there is no src/{file}"));
            continue;
        };
        let missing = missing_calls(text, calls);
        if !missing.is_empty() {
            found.push(format!("{file} no longer calls {}", missing.join(", ")));
        }
    }
    assert!(found.is_empty(), "{}", found.join("; "));
}

/// A call its unit tests make is not the Desk's: the test that pins the
/// login's layout calls `display_control_monitors` itself, and a Desk that
/// built its layout some other way would otherwise pass here on that call.
/// An item under a feature named for tests is still the library's.
#[test]
fn a_call_only_the_unit_tests_make_is_missing() {
    let text = "\
#[cfg(feature = \"testing\")]
pub fn fixture() {}

fn new() -> Desk {
    let monitors = layout_of_its_own(&displays, primary, high_dpi);
    desktop_point(&windows, &parts, view, at);
    window_at(&parts, at);
    ratio.pointer_pixel(x);
    cache.show(idx, ratio);
    ratio.window_cursor(&image);
    asked.window_size(part.size);
    ratio.device_size(bounds);
    letterbox(size, room);
}

#[cfg(all(test, not(target_arch = \"wasm32\")))]
mod tests {
    fn the_login_asks_for_cores_layout() {
        let expected = display_control_monitors(&displays, 0, true);
    }
}
";
    let desk = CALLS
        .iter()
        .find(|(file, _)| *file == "desk.rs")
        .map(|(_, calls)| *calls)
        .expect("desk.rs's calls");
    assert_eq!(missing_calls(text, desk), ["display_control_monitors("]);
}

#[test]
fn a_comment_is_not_a_copy() {
    let text = "// fn display_control_monitors( was here\n/// A struct Viewport of our own\n";
    assert_eq!(copies(text), Vec::<&str>::new());
}

#[test]
fn a_copy_is_found_by_its_declaration() {
    for (text, opens) in [
        ("pub struct Viewport {", "struct Viewport"),
        (
            "struct DesktopPart(i32, i32, u16, u16);",
            "struct DesktopPart",
        ),
        (
            "fn desktop_point(windows: &[Window], x: i32) -> Option<(usize, u16, u16)> {",
            "fn desktop_point(",
        ),
        (
            "fn window_at(parts: &[DesktopPart], at: (u16, u16)) -> Option<usize> {",
            "fn window_at(",
        ),
        (
            "pub(crate) fn pointer_pixel(ratio: f64, v: f64) -> i32 {",
            "fn pointer_pixel(",
        ),
        ("pub struct PointerCache<C> {", "struct PointerCache"),
        (
            "pub fn desktop_scale(ratio: f64) -> Option<DisplayScale> {",
            "fn desktop_scale(",
        ),
        (
            "fn window_size(ratio: f64, desktop: (u16, u16)) -> (u32, u32) {",
            "fn window_size(",
        ),
        ("fn gcd(mut a: u32, mut b: u32) -> u32 {", "fn gcd("),
        (
            "fn holds(part: &DesktopPart, at: (i64, i64)) -> bool {",
            "fn holds(",
        ),
        (
            "fn clip(part: DesktopPart, origin: (i32, i32), visible: (u32, u32)) -> Option<DesktopPart> {",
            "fn clip(",
        ),
        ("pub struct PictureClip {", "struct PictureClip"),
        (
            "pub(crate) fn picture_clip(parts: &[Option<Part>], at: (f64, f64)) -> Option<Clip> {",
            "fn picture_clip(",
        ),
        (
            "fn window_extent(ratio: f64, device: u32) -> f64 {",
            "fn window_extent(",
        ),
        (
            "pub(crate) fn device_extent(ratio: f64, css: f64) -> u32 {",
            "fn device_extent(",
        ),
        (
            "fn unscaled(desktop: (u16, u16)) -> (u32, u32) {",
            "fn unscaled(",
        ),
        (
            "pub(crate) struct CursorPair { base: Cursor, sharp: Option<Cursor> }",
            "struct CursorPair",
        ),
    ] {
        assert!(copies(text).contains(&opens), "{opens} in {text}");
    }
}

#[test]
fn a_longer_name_a_call_or_a_page_method_is_not_a_copy() {
    for text in [
        "fn display_control_monitors_for_a_test() {",
        "struct ViewportCache {",
        "impl fmt::Display for Viewport {",
        "let at = window_at(&parts, at);",
        "fn view_at(&self, x: f64, y: f64) -> Option<usize> {",
        "fn window_at(&self, x: i32, y: i32) -> Option<WindowId> {",
        "fn pointer(&self, view: usize, x: f64, y: f64) -> Option<(usize, u16, u16)> {",
        "PixelRatio::from_f64(r).and_then(PixelRatio::desktop_scale)",
        "fn window_size(window: &web_sys::Window) -> (f64, f64) {",
        "let css = ratio.window_extent(u32::from(width));",
        "fn device_extents(&self) -> (u32, u32) {",
        "fn holds(&self, surface: u16) -> bool {",
        "fn clip(&self) -> Option<JsValue> {",
        "let clip = picture_clip(&self.parts, desktop, origin, visible)?;",
        "fn surface_clip(picture: &Picture) -> Option<DesktopPart> {",
    ] {
        assert_eq!(copies(text), Vec::<&str>::new(), "{text}");
    }
}
