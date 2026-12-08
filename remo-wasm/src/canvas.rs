//! One monitor and "Two monitors in this window" (A): the one canvas a
//! window shows its desktop in, as core's geometry, the pure half of the
//! page's `desktop_pixels`, `layout_desktop` and `OneCanvas`
//! (`docs/design/2026-10-02-page-geometry-onto-core.md`, R1, R2, R6, R7
//! and R9).
//!
//! A sibling of the `Desk` and not the `Desk` with one view (R1): one
//! window has no screens to measure, a box with a fraction of a CSS px, no
//! 200 CSS px floor, a pointer that maps over the whole canvas whichever
//! monitors were served, a box that stretches (and on a touch screen is
//! letterboxed by [`OneCanvas::fitted`]), and a ratio that changes
//! mid-session. Its cursors are made by the step the
//! `Desk` makes its own by, `cursors.rs`.
//!
//! The page measures its own numbers, the stage in CSS px, its
//! `devicePixelRatio`, the canvas's box and a pointer event's position, and
//! keeps its own policy on top of what comes back (the 640 x 480 floor, the
//! 8192 ceiling, even sides, A's split of the window: R4 and R5). Every rule
//! that turns those numbers into a desktop, a scale, the parts a layout
//! makes, a CSS size, a desktop pixel or a cursor is a call into core's
//! [`remo_core::display`] from here, and nothing is worked out a second
//! time. Pure, like `desk.rs`, so `cargo test` sees it; `lib.rs` holds the
//! functions and the class around it, which build their answers with
//! `deliver.rs`.

use crate::cursors::{self, Cursor};
use crate::events::JsScalar;
use crate::login::MonitorRequest;
use crate::options::whole_in;
use remo_core::display::dpi::PixelRatio;
use remo_core::display::monitors::{
    desktop_point, letterbox, served_parts, shown_density, DesktopPart, WindowGeometry,
};
use remo_core::display::pointer::PointerCache;
use remo_core::{Monitor, MonitorArea, MonitorLayout, RdpError};

/// A desktop in device pixels and the scale to ask it at: what
/// [`desktop_pixels`] answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesktopPixels {
    /// Width in device pixels.
    pub width: u16,
    /// Height in device pixels.
    pub height: u16,
    /// The scale as the percent `connect()`'s `scale` and
    /// `request_desktop_size`'s third argument take, 100 for none.
    pub scale: u32,
}

/// The desktop a layout makes and the parts it is served as when it is
/// honoured as asked: what [`layout_desktop`] answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutDesktop {
    /// The union's width in device pixels.
    pub width: u16,
    /// The union's height in device pixels.
    pub height: u16,
    /// Each monitor's part of the union, in the order asked, as `onResize`
    /// hands them over.
    pub parts: Vec<Option<DesktopPart>>,
}

/// The desktop, in device pixels, that a `width` x `height` desktop in CSS
/// px is at the display's `ratio` (R2): core's [`PixelRatio::from_f64`] of
/// the ratio, then [`PixelRatio::device_size`], rounded to the nearest
/// device pixel (D1) and held to nothing but a session size's `u16`, since
/// the floor, the ceiling and the even sides are the page's policy (R4).
/// The scale is [`PixelRatio::desktop_scale`]'s percent, or 100 for none,
/// which `login_scale` and a mid-session resize both read as none.
///
/// A ratio that is no display's (NaN, an infinity, 0 or a negative number)
/// is 1, as the page has always read one.
///
/// # Errors
///
/// `width` or `height` is not a whole number of CSS px a `u32` holds, and
/// the message names it.
pub fn desktop_pixels(width: f64, height: f64, ratio: f64) -> Result<DesktopPixels, String> {
    let who = "desktop_pixels";
    let window = (css_px(who, "width", width)?, css_px(who, "height", height)?);
    let ratio = ratio_of(ratio);
    let (width, height) = ratio.device_size(window);
    Ok(DesktopPixels {
        width,
        height,
        scale: ratio.desktop_scale().map_or(100, |s| s.desktop()),
    })
}

/// How many of the display's pixels there are to each pixel of a desktop
/// that looks `width` x `height` when it is shown whole in a `room_width` x
/// `room_height` CSS px room and enlarged `zoom` times, `ratio` the window's
/// `devicePixelRatio`: core's [`shown_density`], the measure a touch screen
/// asks its desktop's density by
/// (docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md). The room's
/// sides are read as [`OneCanvas::fitted`] reads them ([`room_side`]), so the
/// box measured is the box shown. A ratio that is no display's is 1, and
/// where nothing is shown the answer is 0.
///
/// # Errors
///
/// `width` or `height` is not a whole number of pixels a `u32` holds, or a
/// side of the room is negative or not a finite number; the message names
/// it.
pub fn desktop_density(
    width: f64,
    height: f64,
    room_width: f64,
    room_height: f64,
    ratio: f64,
    zoom: f64,
) -> Result<f64, String> {
    let who = "desktop_density";
    let size = (css_px(who, "width", width)?, css_px(who, "height", height)?);
    let room = (
        room_side(who, "room_width", room_width)?,
        room_side(who, "room_height", room_height)?,
    );
    Ok(shown_density(size, room, ratio_of(ratio), zoom))
}

/// The desktop the layout `monitors` makes, and its parts as a server that
/// honours it serves them (R2): [`MonitorLayout::new`]'s size, the union,
/// and core's [`served_parts`] of the layout against itself, measured from
/// the union's corner as `onResize` measures them. `monitors` is in the
/// numbers `connect()` reads, and so is checked as it would be there.
///
/// # Errors
///
/// A layout MS-RDPBCGR 2.2.1.3.6 forbids, naming `monitors` and the rule it
/// breaks.
pub fn layout_desktop(monitors: &[MonitorRequest]) -> Result<LayoutDesktop, String> {
    let layout = MonitorLayout::new(&cores(monitors)).map_err(|e| {
        let why = match e {
            RdpError::Protocol(why) => why,
            other => other.to_string(),
        };
        format!("layout_desktop: `monitors`: {why}")
    })?;
    let (width, height) = layout.size();
    // Served as asked: every monitor where it was asked for and its size,
    // which `served_parts` finds each at its own position.
    let as_asked: Vec<MonitorArea> = layout
        .monitors()
        .iter()
        .map(|m| MonitorArea {
            left: m.left,
            top: m.top,
            width: m.width,
            height: m.height,
            primary: m.primary,
        })
        .collect();
    Ok(LayoutDesktop {
        width,
        height,
        parts: served_parts(layout.monitors(), &as_asked),
    })
}

/// One window's canvas: the desktop on it, the ratio that desktop was asked
/// at, and the cursors shown over it, for one monitor and for A, where the
/// canvas is the served union whichever monitors were served.
#[derive(Debug)]
pub struct OneCanvas {
    /// The desktop on the canvas, its store, in device pixels, from the
    /// last [`desktop_shown`](Self::desktop_shown); `None` before the first.
    desktop: Option<(u16, u16)>,
    /// The ratio that desktop was asked at, which its pointer images are
    /// drawn for (D2); one before the first `desktop_shown`.
    asked: PixelRatio,
    /// Every ratio the desktop has been asked at, the current one included,
    /// each once, in the order first asked: grd does not send its pointers
    /// again after a scale change (R9, measured in wave 0), so an image
    /// cached at one ratio goes on being shown by its index at the next,
    /// and core's `ratio_for` needs the ratio it was drawn for among these.
    ratios: Vec<PixelRatio>,
    /// The server's pointer images, as sent.
    cursors: PointerCache<Cursor>,
    /// How many cursors have been made, the next one's `key`
    /// ([`cursors::maker`]).
    made: u32,
}

impl Default for OneCanvas {
    fn default() -> Self {
        Self {
            desktop: None,
            asked: PixelRatio::ONE,
            ratios: Vec::new(),
            cursors: PointerCache::default(),
            made: 0,
        }
    }
}

impl OneCanvas {
    /// A canvas with no desktop on it yet, made at Connect.
    pub fn new() -> Self {
        Self::default()
    }

    /// The canvas holds a `width` x `height` desktop asked at `ratio`, the
    /// page's `devicePixelRatio` as it was when that desktop was asked for
    /// (R6): the CSS size to show it at, `(width, height)` in CSS px with
    /// their fractions, [`PixelRatio::window_extent`] at the ratio
    /// [`PixelRatio::from_f64`] makes of `ratio`, one for a ratio that is no
    /// display's. Shown at that size, one device pixel of the desktop is one
    /// of the display's at any ratio, where a size rounded to whole CSS px
    /// would resample the picture across its whole width.
    ///
    /// The ratio becomes the one the cursor follows (D2) and joins the
    /// ratios asked this session (R9). A call at the size the canvas has and
    /// another ratio changes the ratio (R15): density toggled with the
    /// device size unchanged is such a call.
    pub fn desktop_shown(&mut self, width: u16, height: u16, ratio: f64) -> (f64, f64) {
        let ratio = ratio_of(ratio);
        self.desktop = Some((width, height));
        self.asked = ratio;
        if !self.ratios.contains(&ratio) {
            self.ratios.push(ratio);
        }
        (
            ratio.window_extent(u32::from(width)),
            ratio.window_extent(u32::from(height)),
        )
    }

    /// The desktop pixel a pointer event at CSS position `(x, y)` from the
    /// canvas box's corner lands on, `box_width` x `box_height` the box's
    /// `getBoundingClientRect()` and `ratio` the window's
    /// `devicePixelRatio` (R7); `None` before [`desktop_shown`](Self::desktop_shown)
    /// has put a desktop on the canvas.
    ///
    /// Core's chain, the one the `Desk` maps by too: the
    /// position floored into the pointer pixel it falls in
    /// ([`PixelRatio::pointer_pixel`]), on the finest grid the event gives,
    /// at the window's ratio and not the desktop's; the box as a pointer
    /// space in device pixels ([`PixelRatio::device_extent`]); and
    /// [`desktop_point`] over the one window and the one part, the whole
    /// store, which takes the space onto the store as the same share of it
    /// and holds a position past the box to the store's edge. A box of no
    /// size maps a pointer pixel to the same desktop pixel. The ratio is
    /// made into a fraction on every call (R14 is withdrawn).
    pub fn pointer(
        &self,
        x: f64,
        y: f64,
        box_width: f64,
        box_height: f64,
        ratio: f64,
    ) -> Option<(u16, u16)> {
        let (width, height) = self.desktop?;
        let ratio = ratio_of(ratio);
        let space = (
            ratio.device_extent(box_width),
            ratio.device_extent(box_height),
        );
        // One window and nothing beside it: `retarget_pointer` has nowhere
        // else to take a position past its edge, so where the window sits
        // plays no part, and its bounds are its pointer space at the origin.
        let window = WindowGeometry {
            bounds: (0, 0, space.0, space.1),
            pointer_space: space,
        };
        let store = DesktopPart {
            origin: (0, 0),
            size: (width, height),
        };
        desktop_point(
            &[window],
            &[Some(store)],
            0,
            ratio.pointer_pixel(x),
            ratio.pointer_pixel(y),
        )
        .map(|(_, x, y)| (x, y))
    }

    /// The CSS size of a box showing the whole desktop on the canvas in a
    /// `room_width` x `room_height` CSS px room, its proportions kept
    /// (core's [`letterbox`]): one window on a touch screen, whose desktop
    /// is laptop-sized and shown whole (docs/design/2026-10-20-phone-step-1.md).
    /// Whole CSS px, rounded down, so the box never spills out of the room;
    /// centring it is the page's layout. `None` before
    /// [`desktop_shown`](Self::desktop_shown) has put a desktop on the canvas.
    pub fn fitted(&self, room_width: u32, room_height: u32) -> Option<(f64, f64)> {
        let (width, height) = self.desktop?;
        let (_, _, w, h) = letterbox(
            (u32::from(width), u32::from(height)),
            (0, 0, room_width, room_height),
        );
        Some((f64::from(w), f64::from(h)))
    }

    /// Keep the server's pointer image `idx` as it was sent, replacing
    /// whatever that index held ([`cursors::pointer_image`]).
    ///
    /// # Errors
    ///
    /// `rgba` is not `width * height * 4` bytes, or the image is empty;
    /// nothing is kept.
    pub fn pointer_update(
        &mut self,
        idx: u16,
        hot: (u32, u32),
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Result<(), String> {
        let image = cursors::pointer_image("OneCanvas.pointer_update", hot, width, height, rgba)?;
        self.cursors.insert(idx, image);
        Ok(())
    }

    /// The cursor for the server's pointer image `idx`, or `None` for an
    /// image never sent (or cleared).
    ///
    /// Core's rule for which ratio an image was drawn at
    /// ([`PointerCache::show`]), at the ratio the desktop on the canvas was
    /// asked at (D2) among every ratio asked this session (R9), so an image
    /// drawn for an earlier one is shown at the size it was drawn for: a
    /// 64-pixel image cached at 200% is 32 CSS px after a change to 100%,
    /// not 64. The image is shrunk by that ratio ([`cursors::maker`]). Made
    /// once per ratio, and kept until a new image comes for `idx`.
    pub fn cursor(&mut self, idx: u16) -> Option<&Cursor> {
        self.cursors.show(
            idx,
            self.asked,
            &self.ratios,
            cursors::maker(&mut self.made),
        )
    }

    /// Forget every pointer image, at `onStatus('redirecting')`: a
    /// redirected login starts a new session on the server, whose images
    /// are its own. Keys go on counting, so a data URL the page kept for an
    /// old key is never taken for a new cursor. The ratios asked stay: a
    /// redirected login asks at Connect's ratio, which need not be the one
    /// shown last, and the history holds it.
    pub fn clear_pointers(&mut self) {
        self.cursors = PointerCache::default();
    }
}

/// The ratio the page's `ratio` stands for, as core takes a browser's
/// `devicePixelRatio` ([`PixelRatio::from_f64`]), or one for a ratio that is
/// no display's.
fn ratio_of(ratio: f64) -> PixelRatio {
    PixelRatio::from_f64(ratio).unwrap_or(PixelRatio::ONE)
}

/// `v`, the page's `key`, as a whole number of CSS px, or a message starting
/// with `who` that names `key`.
fn css_px(who: &str, key: &str, v: f64) -> Result<u32, String> {
    if !whole_in(v, 0.0, f64::from(u32::MAX)) {
        return Err(format!(
            "{who}: `{key}` must be a whole number of CSS px in 0..={}, got {v}",
            u32::MAX
        ));
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "whole and in 0..=u32::MAX, checked above"
    )]
    let v = v as u32;
    Ok(v)
}

/// `monitors` as core's, by the conversion `connect()` makes of its own
/// ([`MonitorRequest::monitor`], which `LoginRequest::requested_monitors`
/// maps over), so that the layout measured here is the one a login asking
/// for it would send.
fn cores(monitors: &[MonitorRequest]) -> Vec<Monitor> {
    monitors.iter().map(MonitorRequest::monitor).collect()
}

/// The keys of `desktop_pixels`'s answer, `{ width, height, scale }`.
/// Listed here rather than spelled in the function for the reason
/// [`h264_fields`](crate::events::h264_fields) gives: `cargo test` pins what
/// the page reads.
pub fn pixels_fields(pixels: &DesktopPixels) -> [(&'static str, JsScalar); 3] {
    [
        ("width", JsScalar::Number(f64::from(pixels.width))),
        ("height", JsScalar::Number(f64::from(pixels.height))),
        ("scale", JsScalar::Number(f64::from(pixels.scale))),
    ]
}

/// The keys of `layout_desktop`'s answer but `parts`, an array in
/// `onResize`'s shape: `{ width, height }`.
pub fn layout_fields(layout: &LayoutDesktop) -> [(&'static str, JsScalar); 2] {
    [
        ("width", JsScalar::Number(f64::from(layout.width))),
        ("height", JsScalar::Number(f64::from(layout.height))),
    ]
}

/// `v`, the page's `key`, as one side of the desktop on the canvas, its
/// store's `width` or `height` in device pixels, which a session's `u16`
/// holds; or a message starting with `who` that names `key`. Read as a JS
/// number and checked here rather than taken as a `u16`, which the
/// WebAssembly JS API would make of 70000 by wrapping it to 4464.
///
/// # Errors
///
/// `v` is not a whole number in `0..=u16::MAX`.
pub fn store_side(who: &str, key: &str, v: f64) -> Result<u16, String> {
    if !whole_in(v, 0.0, f64::from(u16::MAX)) {
        return Err(format!(
            "{who}: `{key}` must be a whole number of device pixels in 0..={}, got {v}",
            u16::MAX
        ));
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "whole and in 0..=u16::MAX, checked above"
    )]
    let v = v as u16;
    Ok(v)
}

/// A side of the room `canvas.fitted` fits the desktop into, `v` CSS px as
/// the page measured it, fraction and all: whole CSS px rounded down, held
/// to what a `u32` holds; or a message starting with `who` that names `key`.
///
/// # Errors
///
/// `v` is negative or not a finite number.
pub fn room_side(who: &str, key: &str, v: f64) -> Result<u32, String> {
    if !(v.is_finite() && v >= 0.0) {
        return Err(format!(
            "{who}: `{key}` must be a size in CSS px, 0 or more, got {v}"
        ));
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite and 0 or more, checked above; `as` saturates at u32::MAX"
    )]
    let v = v.floor() as u32;
    Ok(v)
}

/// The keys of `canvas.desktop_shown`'s answer, `{ width, height }`: the CSS
/// size to show the store at, each with its fraction, which a JS number
/// carries as core computed it.
pub fn shown_fields((width, height): (f64, f64)) -> [(&'static str, JsScalar); 2] {
    [
        ("width", JsScalar::Number(width)),
        ("height", JsScalar::Number(height)),
    ]
}

/// The keys of `canvas.pointer`'s answer, `{ x, y }`: the desktop pixel the
/// page's `mouse_move` and `mouse_button` take.
pub fn pixel_fields((x, y): (u16, u16)) -> [(&'static str, JsScalar); 2] {
    [
        ("x", JsScalar::Number(f64::from(x))),
        ("y", JsScalar::Number(f64::from(y))),
    ]
}

// Native only, like `desk.rs`'s: the properties need proptest, a native
// dev-dependency, and `make check_wasm` compiles this crate's tests for
// wasm32.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::{
        desktop_density, desktop_pixels, layout_desktop, layout_fields, pixel_fields,
        pixels_fields, room_side, shown_fields, store_side, DesktopPixels, LayoutDesktop,
        OneCanvas,
    };
    use crate::cursors::Cursor;
    use crate::events::JsScalar::Number;
    use crate::login::MonitorRequest;
    use proptest::prelude::*;
    use remo_core::display::dpi::PixelRatio;
    use remo_core::display::monitors::DesktopPart;

    fn pixels(width: u16, height: u16, scale: u32) -> DesktopPixels {
        DesktopPixels {
            width,
            height,
            scale,
        }
    }

    fn part(x: i32, y: i32, width: u16, height: u16) -> Option<DesktopPart> {
        Some(DesktopPart {
            origin: (x, y),
            size: (width, height),
        })
    }

    fn monitor(left: i32, top: i32, width: u32, height: u32, scale: u32) -> MonitorRequest {
        MonitorRequest {
            left,
            top,
            width,
            height,
            primary: (left, top) == (0, 0),
            scale,
        }
    }

    // ---- fitted (docs/design/2026-10-20-phone-step-1.md) -----------------

    #[test]
    fn nothing_is_fitted_before_a_desktop_is_on_the_canvas() {
        assert_eq!(OneCanvas::new().fitted(390, 844), None);
    }

    /// A laptop-sized desktop on a phone, upright and turned: the whole
    /// picture, its proportions kept, in whole CSS px, whatever ratio it
    /// was asked at.
    #[test]
    fn a_desktop_is_fitted_whole_into_the_room() {
        let mut canvas = OneCanvas::new();
        canvas.desktop_shown(1280, 800, 1.0);
        assert_eq!(canvas.fitted(390, 844), Some((390.0, 243.0)));
        assert_eq!(canvas.fitted(844, 390), Some((624.0, 390.0)));
        canvas.desktop_shown(2560, 1600, 2.0);
        assert_eq!(
            canvas.fitted(390, 844),
            Some((390.0, 243.0)),
            "the store's proportions, not its ratio"
        );
    }

    // ---- desktop_density (docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md) ----

    /// A phone's window of 448 x 857 CSS px at 2.625 device pixels to each:
    /// what Fit asks there, 640 x 856, is shown 448 CSS px wide, 1176 of the
    /// display's pixels over 640 of its own, and a zoom multiplies that.
    #[test]
    fn a_desktop_s_density_is_the_display_s_pixels_over_its_own() {
        let whole = desktop_density(640.0, 856.0, 448.0, 857.0, 2.625, 1.0).unwrap();
        assert!((whole - 1176.0 / 640.0).abs() < 1e-9, "{whole}");
        let zoomed = desktop_density(640.0, 856.0, 448.0, 857.0, 2.625, 2.0).unwrap();
        assert!((zoomed - 2.0 * whole).abs() < 1e-9, "{zoomed}");
    }

    /// The room as the page measures it, fraction and all, is the room
    /// `fitted` fits the desktop into: rounded down.
    #[test]
    fn a_density_s_room_is_read_as_fitted_reads_it() {
        assert_eq!(
            desktop_density(640.0, 856.0, 448.9, 857.4, 2.0, 1.0),
            desktop_density(640.0, 856.0, 448.0, 857.0, 2.0, 1.0)
        );
    }

    #[test]
    fn a_density_names_what_it_cannot_read() {
        let err = desktop_density(640.5, 856.0, 448.0, 857.0, 2.0, 1.0).unwrap_err();
        assert!(
            err.starts_with("desktop_density") && err.contains("`width`"),
            "{err}"
        );
        let err = desktop_density(640.0, 856.0, 448.0, f64::NAN, 2.0, 1.0).unwrap_err();
        assert!(err.contains("`room_height`"), "{err}");
        // A ratio that is no display's is 1, as everywhere; no zoom shows
        // nothing.
        assert_eq!(
            desktop_density(640.0, 856.0, 448.0, 857.0, f64::NAN, 1.0),
            desktop_density(640.0, 856.0, 448.0, 857.0, 1.0, 1.0)
        );
        assert_eq!(
            desktop_density(640.0, 856.0, 448.0, 857.0, 2.0, 0.0),
            Ok(0.0)
        );
    }

    #[test]
    fn a_room_side_is_whole_css_px_rounded_down_and_never_negative() {
        let who = "OneCanvas.fitted";
        assert_eq!(room_side(who, "room_width", 390.7), Ok(390));
        assert_eq!(room_side(who, "room_width", 0.0), Ok(0));
        for bad in [-1.0, f64::NAN, f64::INFINITY] {
            let err = room_side(who, "room_height", bad).unwrap_err();
            assert!(err.starts_with("OneCanvas.fitted: `room_height`"), "{err}");
        }
        assert_eq!(
            room_side(who, "room_width", 1e12),
            Ok(u32::MAX),
            "held to what a side can be"
        );
    }

    // ---- desktop_pixels --------------------------------------------------

    /// D1: 643.5 device pixels round to the nearest, 644, where the page's
    /// `displaySize` rounded down to 642.
    #[test]
    fn a_scaled_desktop_rounds_to_the_nearest_device_pixel() {
        assert_eq!(desktop_pixels(585.0, 400.0, 1.1), Ok(pixels(644, 440, 110)));
    }

    /// R3: a ratio that is not a whole percent is the fraction it stands
    /// for, so 4/3 (a 2x display at Chrome's 67%) is 1:1 with the display,
    /// where the page's 133% asked for 2552 x 1436.
    #[test]
    fn four_thirds_is_four_thirds_and_not_133_percent() {
        assert_eq!(
            desktop_pixels(1920.0, 1080.0, 4.0 / 3.0),
            Ok(pixels(2560, 1440, 133))
        );
    }

    /// Below a ratio of 1 no scale is asked for, and the desktop is fewer
    /// device pixels than CSS px: 2/3 is 1280 x 720, where the page's 67%
    /// asked for 1286 x 722.
    #[test]
    fn two_thirds_asks_for_fewer_pixels_and_no_scale() {
        assert_eq!(
            desktop_pixels(1920.0, 1080.0, 2.0 / 3.0),
            Ok(pixels(1280, 720, 100))
        );
    }

    #[test]
    fn a_ratio_that_is_no_displays_is_one() {
        for ratio in [f64::NAN, 0.0, -2.0, f64::INFINITY] {
            assert_eq!(
                desktop_pixels(1280.0, 800.0, ratio),
                Ok(pixels(1280, 800, 100)),
                "{ratio}"
            );
        }
    }

    /// The floor and the ceiling are the page's (R4): core holds a side to
    /// a session size and nothing more.
    #[test]
    fn only_a_sessions_u16_holds_a_side() {
        assert_eq!(desktop_pixels(0.0, 1.0, 1.0), Ok(pixels(1, 1, 100)));
        assert_eq!(
            desktop_pixels(40_000.0, 300.0, 2.0),
            Ok(pixels(u16::MAX, 600, 200))
        );
    }

    #[test]
    fn a_side_that_is_not_whole_css_px_is_refused_naming_it() {
        for (width, height, key) in [
            (585.5, 400.0, "`width`"),
            (585.0, 400.25, "`height`"),
            (-1.0, 400.0, "`width`"),
            (f64::NAN, 400.0, "`width`"),
            (585.0, f64::INFINITY, "`height`"),
            (585.0, 4_294_967_296.0, "`height`"),
        ] {
            let err = desktop_pixels(width, height, 1.0).expect_err("refused");
            assert!(err.starts_with("desktop_pixels: "), "{err}");
            assert!(err.contains(key), "{key} in {err}");
        }
    }

    proptest! {
        /// At a ratio of 1 every size is itself, so an ordinary display asks
        /// for what it always did (R5's "at ratio 1").
        #[test]
        fn at_a_ratio_of_one_every_size_is_itself(width in 1..=u16::MAX, height in 1..=u16::MAX) {
            prop_assert_eq!(
                desktop_pixels(f64::from(width), f64::from(height), 1.0),
                Ok(pixels(width, height, 100))
            );
        }
    }

    // ---- layout_desktop --------------------------------------------------

    /// A's two halves of a 2560 CSS px stage at ratio 1, side by side.
    #[test]
    fn as_two_halves_are_their_union_and_both_parts() {
        let a = [monitor(0, 0, 1280, 800, 0), monitor(1280, 0, 1280, 800, 0)];
        assert_eq!(
            layout_desktop(&a),
            Ok(LayoutDesktop {
                width: 2560,
                height: 800,
                parts: vec![part(0, 0, 1280, 800), part(1280, 0, 1280, 800)],
            })
        );
    }

    /// Item 6's window-mode login on the two-display setup: the laptop's 3600 x 1998 at
    /// 200% and the external display 340 px above its top. The union starts at the external display's
    /// top, so every part is measured from there, as `onResize` measures it.
    #[test]
    fn a_monitor_above_the_primary_moves_the_corner_the_parts_start_from() {
        let item_6 = [
            monitor(0, 0, 3600, 1998, 200),
            monitor(3600, -340, 3840, 1600, 0),
        ];
        assert_eq!(
            layout_desktop(&item_6),
            Ok(LayoutDesktop {
                width: 7440,
                height: 2338,
                parts: vec![part(0, 340, 3600, 1998), part(3600, 0, 3840, 1600)],
            })
        );
    }

    #[test]
    fn a_layout_the_spec_forbids_names_monitors() {
        for forbidden in [
            vec![],
            vec![monitor(1280, 0, 1280, 800, 0)],
            vec![monitor(0, 0, 100, 100, 0)],
            vec![monitor(0, 0, 32_767, 800, 0)],
        ] {
            let err = layout_desktop(&forbidden).expect_err("refused");
            assert!(
                err.starts_with("layout_desktop: `monitors`: monitor layout "),
                "{err}"
            );
        }
    }

    // ---- what the page is handed -----------------------------------------

    #[test]
    fn desktop_pixels_go_to_the_page_as_width_height_and_scale() {
        assert_eq!(
            pixels_fields(&pixels(644, 440, 110)),
            [
                ("width", Number(644.0)),
                ("height", Number(440.0)),
                ("scale", Number(110.0)),
            ]
        );
    }

    /// The keys but `parts`, which go as `onResize`'s do.
    #[test]
    fn a_layouts_desktop_goes_to_the_page_as_its_width_and_height() {
        let layout = LayoutDesktop {
            width: 7440,
            height: 2338,
            parts: vec![],
        };
        assert_eq!(
            layout_fields(&layout),
            [("width", Number(7440.0)), ("height", Number(2338.0))]
        );
    }

    /// The CSS size goes as core computed it, its fraction and all.
    #[test]
    fn a_shown_size_goes_to_the_page_with_its_fraction() {
        let mut canvas = OneCanvas::new();
        assert_eq!(
            shown_fields(canvas.desktop_shown(1126, 844, 1.1)),
            [
                ("width", Number(1126.0 * 10.0 / 11.0)),
                ("height", Number(844.0 * 10.0 / 11.0)),
            ]
        );
    }

    #[test]
    fn a_desktop_pixel_goes_to_the_page_as_x_and_y() {
        assert_eq!(
            pixel_fields((241, 7)),
            [("x", Number(241.0)), ("y", Number(7.0))]
        );
    }

    /// A store's side is a session's u16, read from a JS number and refused
    /// rather than wrapped.
    #[test]
    fn a_stores_side_is_a_whole_u16_or_refused_naming_it() {
        let who = "OneCanvas.desktop_shown";
        assert_eq!(store_side(who, "width", 0.0), Ok(0));
        assert_eq!(store_side(who, "width", 65_535.0), Ok(u16::MAX));
        for bad in [65_536.0, 70_000.0, -1.0, 1126.5, f64::NAN, f64::INFINITY] {
            let err = store_side(who, "height", bad).expect_err("refused");
            assert!(
                err.starts_with("OneCanvas.desktop_shown: `height` must be a whole number"),
                "{bad}: {err}"
            );
        }
    }

    // ---- OneCanvas: the CSS size ------------------------------------------

    /// R6: 1126 x 844 device pixels at 110% are 1023.636... x 767.272... CSS
    /// px, the fraction kept, where core's `window_size` gives (1024, 767)
    /// and the picture would be resampled across its whole width.
    // The exact value, the same arithmetic on both sides, is the test.
    // `allow` rather than `expect`: clippy 1.98 (the gate's oldest
    // toolchain, `make ci`) lints a float `assert_eq!` and 1.99 does not,
    // so an `expect` is unfulfilled on one of the two.
    #[allow(clippy::float_cmp)]
    #[test]
    fn a_desktop_is_shown_at_its_exact_css_size() {
        let mut canvas = OneCanvas::new();
        let (width, height) = canvas.desktop_shown(1126, 844, 1.1);
        assert_eq!(width, 1126.0 * 10.0 / 11.0);
        assert_eq!(height, 844.0 * 10.0 / 11.0);
        assert!((width - 1_023.636_363).abs() < 1e-6, "{width}");
        assert!((height - 767.272_727).abs() < 1e-6, "{height}");
    }

    #[test]
    fn at_a_ratio_of_one_the_css_size_is_the_desktops() {
        let mut canvas = OneCanvas::new();
        assert_eq!(canvas.desktop_shown(1280, 800, 1.0), (1280.0, 800.0));
        assert_eq!(canvas.desktop_shown(1281, 801, f64::NAN), (1281.0, 801.0));
    }

    /// R15: a desktop of the same device size asked at another ratio, density
    /// turned off with 1024 x 768 on a 2x display against a Fit stage of
    /// 2048 x 1536 CSS px, is another CSS size and another cursor ratio. The
    /// cursor is a 48-pixel image, the session's usual 32 at no ratio asked,
    /// so `ratio_for` shows it at the ratio asked: 24 at 2, then 48 at 1,
    /// where a ratio kept from before the call would leave it at 24.
    #[test]
    fn the_same_size_at_another_ratio_changes_the_ratio() {
        let mut canvas = OneCanvas::new();
        assert_eq!(canvas.desktop_shown(2048, 1536, 2.0), (1024.0, 768.0));
        update(&mut canvas, 0, 64);
        update(&mut canvas, 1, 64);
        update(&mut canvas, 2, 48);
        assert_eq!(size(canvas.cursor(2)), Some((24, 24)));
        assert_eq!(canvas.desktop_shown(2048, 1536, 1.0), (2048.0, 1536.0));
        assert_eq!(size(canvas.cursor(2)), Some((48, 48)));
    }

    // ---- OneCanvas: the pointer -------------------------------------------

    /// A canvas holding a `width` x `height` desktop asked at `ratio`, and
    /// its box once laid out at the CSS size it was given.
    fn shown(width: u16, height: u16, ratio: f64) -> (OneCanvas, (f64, f64)) {
        let mut canvas = OneCanvas::new();
        let at = canvas.desktop_shown(width, height, ratio);
        (canvas, at)
    }

    /// Core floors a position into the pixel it falls in, where the page's
    /// `canvasCoords` rounded 0.6 to 1, half a pixel right of the hotspot.
    #[test]
    fn a_position_is_the_pixel_it_falls_in() {
        let (canvas, (w, h)) = shown(1000, 800, 1.0);
        assert_eq!(canvas.pointer(0.6, 0.6, w, h, 1.0), Some((0, 0)));
        assert_eq!(canvas.pointer(999.9, 799.9, w, h, 1.0), Some((999, 799)));
    }

    /// At 200% a whole CSS px is an even pixel, and only pointer events'
    /// fractions (R8) reach the odd ones: 120.5 CSS px is pixel 241.
    #[test]
    fn at_200_percent_whole_positions_reach_the_even_pixels_and_halves_the_odd() {
        let (canvas, (w, h)) = shown(2000, 1200, 2.0);
        for x in 0..1000 {
            let (px, _) = canvas
                .pointer(f64::from(x), 0.0, w, h, 2.0)
                .expect("a desktop");
            assert_eq!(px % 2, 0, "{x}");
        }
        assert_eq!(canvas.pointer(120.5, 0.0, w, h, 2.0), Some((241, 0)));
    }

    /// While a resize waits, the old store is stretched over the new box:
    /// 2560 pixels under a 2021 CSS px box at ratio 1 map by their share.
    #[test]
    fn a_store_stretched_over_another_box_maps_by_share() {
        let (canvas, _) = shown(2560, 1600, 1.0);
        let at = |x: f64, y: f64| canvas.pointer(x, y, 2021.0, 1263.0, 1.0);
        assert_eq!(at(0.0, 0.0), Some((0, 0)));
        assert_eq!(
            at(1010.5, 631.5),
            Some((1279, 799)),
            "1010 of 2021 and 631 of 1263"
        );
        assert_eq!(at(2020.9, 1262.9), Some((2558, 1598)));
    }

    /// A button held past the box's edge is held to the store's.
    #[test]
    fn outside_the_box_a_position_is_held_to_the_store() {
        let (canvas, (w, h)) = shown(1000, 800, 1.0);
        assert_eq!(canvas.pointer(-5.0, -0.5, w, h, 1.0), Some((0, 0)));
        assert_eq!(canvas.pointer(1200.0, 900.0, w, h, 1.0), Some((999, 799)));
        assert_eq!(
            canvas.pointer(f64::NEG_INFINITY, f64::NAN, w, h, 1.0),
            Some((0, 0))
        );
    }

    /// A box of no size, laid out before it was measured, is a pointer space
    /// of none (`device_extent` gives 0 where `device_size` gives 1), and
    /// core maps a position over none as it is.
    #[test]
    fn a_box_of_no_size_floors_the_position() {
        let (canvas, _) = shown(2560, 1600, 1.0);
        assert_eq!(canvas.pointer(120.7, 33.2, 0.0, 0.0, 1.0), Some((120, 33)));
    }

    #[test]
    fn before_a_desktop_is_shown_nothing_is_pointed_at() {
        let canvas = OneCanvas::new();
        assert_eq!(canvas.pointer(10.0, 10.0, 1000.0, 800.0, 1.0), None);
    }

    proptest! {
        /// Wherever the pointer is and whatever the box and ratio, a desktop
        /// on the canvas has a pixel for it, and the pixel is on it.
        #[test]
        fn every_position_lands_on_the_desktop(
            store in (1..=u16::MAX, 1..=u16::MAX),
            at in (-1e7..1e7f64, -1e7..1e7f64),
            box_size in (0.0..1e5f64, 0.0..1e5f64),
            ratio in prop_oneof![Just(1.0), Just(2.0), Just(1.1), Just(2.0 / 3.0), 0.01..20.0f64],
        ) {
            let mut canvas = OneCanvas::new();
            canvas.desktop_shown(store.0, store.1, ratio);
            let (x, y) = canvas
                .pointer(at.0, at.1, box_size.0, box_size.1, ratio)
                .expect("a desktop");
            prop_assert!(x < store.0 && y < store.1, "{x}, {y}");
        }
    }

    // ---- OneCanvas: the cursor --------------------------------------------

    /// An image of `side` x `side` whose pixels say where they are, so a
    /// resampled image differs from the one sent.
    fn image(side: u32) -> Vec<u8> {
        (0..side * side)
            .flat_map(|i| [(i % 251) as u8, (i / 251) as u8, 7, 255])
            .collect()
    }

    fn update(canvas: &mut OneCanvas, idx: u16, side: u32) {
        canvas
            .pointer_update(idx, (0, 0), side, side, image(side))
            .expect("an image of the size it claims");
    }

    fn size(cursor: Option<&Cursor>) -> Option<(u32, u32)> {
        cursor.map(|c| (c.width, c.height))
    }

    fn key(canvas: &mut OneCanvas, idx: u16) -> u32 {
        canvas.cursor(idx).expect("a cursor").key
    }

    /// grd's 64x64 pointer for a 200% desktop is 32 CSS px, as the system's
    /// cursor is, and the resampling is core's (R9).
    #[test]
    fn a_64_pixel_pointer_is_32_css_px_at_200_percent() {
        let (mut canvas, _) = shown(3600, 1998, 2.0);
        canvas
            .pointer_update(0, (10, 21), 64, 64, image(64))
            .expect("an image");
        let retina = PixelRatio::from_f64(2.0).expect("a ratio");
        let (rgba, width, height, hot) = retina.window_cursor(&image(64), 64, 64, (10, 21));
        let cursor = canvas.cursor(0).expect("a cursor");
        assert_eq!(
            (&cursor.rgba, cursor.width, cursor.height, cursor.hot),
            (&rgba, width, height, hot)
        );
        assert_eq!((width, hot), (32, (5, 10)));
    }

    /// Beside the shrunk image the cursor carries what core's `cursor_pair`
    /// gives: the server's own pixels for a pointer drawn for 2, and nothing
    /// for one drawn for 1, which is the server's image already. After a
    /// change to 1 the 64-pixel image is still taken as drawn for 2 (R9),
    /// so it keeps its pixels, which a 2x display with density off shows.
    #[test]
    fn a_cursor_drawn_for_2_carries_the_servers_pixels_and_one_drawn_for_1_none() {
        let (mut canvas, _) = shown(3600, 1998, 2.0);
        canvas
            .pointer_update(0, (10, 21), 64, 64, image(64))
            .expect("an image");
        let retina = PixelRatio::from_f64(2.0).expect("a ratio");
        let pair = retina.cursor_pair(&image(64), 64, 64, (10, 21));
        assert!(pair.sharp.is_some(), "core shrinks it");
        assert_eq!(canvas.cursor(0).expect("a cursor").sharp, pair.sharp);

        canvas.desktop_shown(1800, 999, 1.0);
        update(&mut canvas, 1, 32);
        let sharp = |canvas: &mut OneCanvas, idx| {
            let cursor = canvas.cursor(idx).expect("a cursor");
            cursor.sharp.as_ref().map(|s| (s.width, s.height))
        };
        assert_eq!(sharp(&mut canvas, 0), Some((64, 64)));
        assert_eq!(sharp(&mut canvas, 1), None);
    }

    /// D2: the cursor follows the ratio the desktop on the canvas was asked
    /// at. Beside grd's 64-pixel pointers, which make 32 the session's usual
    /// width, an application's own 48-pixel cursor is 32 at no ratio asked,
    /// so `ratio_for` shows it at the desktop's 2, as 24. Shown at the 1 a
    /// canvas starts with, it would be 48, twice the size it was drawn for.
    #[test]
    fn an_image_of_a_size_of_its_own_is_shrunk_by_the_ratio_asked() {
        let (mut canvas, _) = shown(3600, 1998, 2.0);
        update(&mut canvas, 0, 64);
        update(&mut canvas, 1, 64);
        update(&mut canvas, 2, 48);
        assert_eq!(size(canvas.cursor(2)), Some((24, 24)));
    }

    /// A ratio change makes the cursor again, with a new key, since the page
    /// keeps one data URL per key.
    #[test]
    fn a_cursor_is_made_again_after_a_ratio_change() {
        let (mut canvas, _) = shown(1800, 999, 1.0);
        update(&mut canvas, 3, 64);
        assert_eq!(size(canvas.cursor(3)), Some((64, 64)));
        let first = key(&mut canvas, 3);
        assert_eq!(key(&mut canvas, 3), first, "made once");
        canvas.desktop_shown(3600, 1998, 2.0);
        assert_eq!(size(canvas.cursor(3)), Some((32, 32)));
        assert_ne!(key(&mut canvas, 3), first);
    }

    /// R9: grd sends no pointer again after a scale change (wave 0), so the
    /// 64-pixel image a 200% desktop was given goes on being shown by its
    /// index once the desktop is at 100%. With 2 among the ratios asked it
    /// is taken as drawn for 2 and shown at 32, beside a 32-pixel image
    /// drawn for 1; without the history it would be 64.
    #[test]
    fn with_the_history_an_image_from_an_earlier_ratio_keeps_its_size() {
        let (mut canvas, _) = shown(3600, 1998, 2.0);
        update(&mut canvas, 0, 64);
        canvas.desktop_shown(1800, 999, 1.0);
        update(&mut canvas, 1, 32);
        assert_eq!(size(canvas.cursor(0)), Some((32, 32)));
        assert_eq!(size(canvas.cursor(1)), Some((32, 32)));

        let (mut fresh, _) = shown(1800, 999, 1.0);
        update(&mut fresh, 0, 64);
        assert_eq!(size(fresh.cursor(0)), Some((64, 64)), "no 2 in its history");
    }

    /// A redirect clears the images, and the new session's first comes under
    /// an index the old one used: a key counted from the start again would
    /// show the old session's cursor for the new image.
    #[test]
    fn keys_go_on_counting_after_the_images_are_cleared() {
        let (mut canvas, _) = shown(1280, 800, 1.0);
        update(&mut canvas, 0, 32);
        let before = key(&mut canvas, 0);
        canvas.clear_pointers();
        assert!(canvas.cursor(0).is_none(), "cleared");
        update(&mut canvas, 0, 32);
        assert_ne!(key(&mut canvas, 0), before);
    }

    /// Each canvas counts its own keys, as the Desk counts its own
    /// (`cursors::maker`): a canvas made after another starts at 1.
    #[test]
    fn keys_count_per_owner() {
        let (mut first, _) = shown(1280, 800, 1.0);
        update(&mut first, 0, 32);
        update(&mut first, 1, 64);
        assert_eq!((key(&mut first, 0), key(&mut first, 1)), (1, 2));
        let (mut second, _) = shown(1280, 800, 1.0);
        update(&mut second, 0, 32);
        assert_eq!(key(&mut second, 0), 1);
    }

    #[test]
    fn a_pointer_never_sent_has_no_cursor() {
        let (mut canvas, _) = shown(1280, 800, 1.0);
        assert!(canvas.cursor(4).is_none());
    }

    #[test]
    fn pixels_that_are_not_the_image_they_claim_are_refused() {
        let (mut canvas, _) = shown(1280, 800, 1.0);
        for (width, height, bytes) in [(32, 32, 32 * 32 * 4 - 1), (32, 32, 0), (0, 0, 0)] {
            let err = canvas
                .pointer_update(5, (0, 0), width, height, vec![0; bytes])
                .expect_err("refused");
            assert!(err.starts_with("OneCanvas.pointer_update: `rgba`"), "{err}");
        }
        assert!(canvas.cursor(5).is_none(), "and nothing kept");
    }
}
