//! "Use all screens" (C): the windows on the desk as core's geometry, the
//! pure half of the page's `Desk` class.
//!
//! In C the session's tab shows one monitor of the session on its screen and
//! a companion window it opened, fullscreen, shows another on the other
//! screen, each in a canvas, its **view**
//! (`docs/design/2026-09-25-browser-multi-monitor.md`, item 5). The tab is
//! fullscreen too, or, in item 6's window mode, the default on macOS, an
//! ordinary window, whose view follows the window when it is moved or
//! resized ([`Desk::view_measured`],
//! `docs/design/2026-09-28-use-all-screens-window.md`), and whose monitor
//! follows it once it has stopped changing ([`Desk::follow`], item 7,
//! `docs/design/2026-09-29-use-all-screens-follow.md`). The page measures
//! where each view sits on its screen and hands the numbers over;
//! everything geometric from there on is a call into core's
//! [`remo_core::display`], and nothing is worked out here a second time.
//! Pure, like `login.rs`, so `cargo test` sees it; `lib.rs` holds the
//! JavaScript class around it, which reads its arguments with `options.rs`
//! and builds its results with `deliver.rs`.

use crate::cursors::{self, Cursor};
use crate::events::JsScalar;
use crate::login::MonitorRequest;
use crate::options::whole_in;
use remo_core::display::dpi::PixelRatio;
use remo_core::display::monitors::{
    desktop_point, display_control_monitors, letterbox, window_at, DesktopPart, LocalDisplay,
    WindowGeometry,
};
use remo_core::display::pointer::PointerCache;
use remo_core::{Monitor, MonitorLayout, RdpError};

/// What every refusal starts with: the class the page constructed, as
/// `connect`'s errors start with `connect`.
const WHO: &str = "Desk";

/// The fewest CSS px a screen or a view may measure either way.
///
/// Not core's range for a monitor, which is in the pixels the monitor is
/// asked for and which core's placement holds each side to by clamping it:
/// a view measured before it was laid out is 0x0, and the clamp would make
/// that a 200x200 monitor without a word. No screen and no window a session
/// is shown in at login is this small, so a smaller measurement is one gone
/// wrong, refused. A room is another matter: a window made small
/// mid-session is something a user does, so a room under this is an
/// answer, no view, from [`Desk::view_measured`], not a refusal. It is the
/// room that is held to this, not the view fitted into it, since the view
/// becomes its room once the layout the room asks for lands.
const MIN_SIDE: u32 = 200;

/// A rectangle as the page measured it, in CSS px on the screens' shared
/// coordinate space (Window Management's `ScreenDetailed`, and a window's
/// `screenX`/`screenY`). Numbers as JavaScript gave them, so that
/// [`Desk::new`] is the one place they are checked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// x of the top-left corner.
    pub left: f64,
    /// y of the top-left corner.
    pub top: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl Rect {
    /// The rectangle in whole CSS px as [`Desk::new`] holds a measurement,
    /// every side at least [`MIN_SIDE`].
    fn whole(&self, at: &str) -> Result<(i32, i32, u32, u32), String> {
        self.whole_as(WHO, at, MIN_SIDE)
    }

    /// The rectangle in whole CSS px, `(left, top, width, height)`, or a
    /// message starting with `who` and naming the key of the first value
    /// that is not one: `at` is where the rectangle is, such as
    /// `displays[0].view`, and a side under `min_side` is refused.
    fn whole_as(&self, who: &str, at: &str, min_side: u32) -> Result<(i32, i32, u32, u32), String> {
        let position = |key: &str, v: f64| {
            if !whole_in(v, f64::from(i32::MIN), f64::from(i32::MAX)) {
                return Err(format!(
                    "{who}: `{at}.{key}` must be a whole number of CSS px in {}..={}, got {v}",
                    i32::MIN,
                    i32::MAX
                ));
            }
            #[allow(
                clippy::cast_possible_truncation,
                reason = "whole and inside i32's range, checked above"
            )]
            let v = v as i32;
            Ok(v)
        };
        let side = |key: &str, v: f64| {
            if !whole_in(v, f64::MIN, f64::MAX) {
                return Err(format!(
                    "{who}: `{at}.{key}` must be a whole number of CSS px, got {v}"
                ));
            }
            if v < f64::from(min_side) {
                return Err(if min_side > 0 {
                    format!(
                        "{who}: `{at}.{key}` is {v} CSS px, under the {min_side} a screen or a \
                         view has; one measured before it was laid out is 0"
                    )
                } else {
                    format!("{who}: `{at}.{key}` is {v} CSS px, and no side is negative")
                });
            }
            if v > f64::from(u32::MAX) {
                return Err(format!(
                    "{who}: `{at}.{key}` is {v} CSS px, more than 32 bits hold"
                ));
            }
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "whole and in min_side..=u32::MAX, checked above, and min_side is a \
                          u32, so never negative"
            )]
            let v = v as u32;
            Ok(v)
        };
        Ok((
            position("left", self.left)?,
            position("top", self.top)?,
            side("width", self.width)?,
            side("height", self.height)?,
        ))
    }
}

/// One window of the desk as the page measured it once it had settled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayRequest {
    /// The screen the window is on: its `left`, `top`, `width` and `height`
    /// from `getScreenDetails()`.
    pub screen: Rect,
    /// Where the canvas showing this window's monitor sits on that screen:
    /// the window's viewport's corner plus the canvas's
    /// `getBoundingClientRect()`. In a fullscreen window the corner is
    /// `screenX`/`screenY`; in an ordinary one, item 6's window mode, it is
    /// below the browser's toolbar, which `screenX`/`screenY` are above
    /// (CSSOM View 4 has them give the browser's frame), so the page finds
    /// it (`viewportCorner` in `static/input.mjs`). The Desk cannot tell the
    /// two apart, since both lie inside the screen.
    pub view: Rect,
    /// The window's `devicePixelRatio`, which the page has checked equals
    /// its screen's (no page zoom).
    pub ratio: f64,
}

/// Everything `new Desk({ displays, primary, matchDensity })` is given.
#[derive(Clone, Debug, PartialEq)]
pub struct DeskRequest {
    /// One per window, in the order the page numbers its views: the tab's
    /// first.
    pub displays: Vec<DisplayRequest>,
    /// Which display's monitor is the primary, at (0, 0) on the remote
    /// desktop.
    pub primary: f64,
    /// "Match display density": each monitor in its screen's device pixels
    /// at that screen's scale, rather than in CSS px with no scale.
    pub match_density: bool,
}

/// What a view that is gone is to the pointer: a window with no area, which
/// [`retarget_pointer`](remo_core::display::monitors::retarget_pointer)
/// finds no position in.
const GONE: WindowGeometry = WindowGeometry {
    bounds: (0, 0, 0, 0),
    pointer_space: (0, 0),
};

/// A part that holds no point, which [`window_at`] never picks: what a view
/// the server gave no monitor draws.
const NOWHERE: DesktopPart = DesktopPart {
    origin: (0, 0),
    size: (0, 0),
};

/// The desk: the layout a C session logs in with, and the layout its tab's
/// window asks for after that; once the server has answered, which view
/// shows which part of the desktop, where on it a pointer event lands, and
/// each view's cursor.
///
/// Views are numbered as the page's `displays` were, the tab's first.
pub struct Desk {
    /// The layout last asked for, one monitor per display in the page's
    /// order: the login's, as core's `display_control_monitors` placed it
    /// and `MonitorLayout::new` accepted it, then each layout
    /// [`follow`](Self::follow) has answered.
    monitors: Vec<Monitor>,
    /// Each view where the Desk last placed it: as it was measured at
    /// login, or where [`view_measured`](Self::view_measured) fitted it into
    /// its window's room since. Where it sits on the screens, and its size
    /// in device pixels, which is what its pointer positions are counted in
    /// once [`PixelRatio::pointer_pixel`] has turned a CSS position into
    /// one.
    measured: Vec<WindowGeometry>,
    /// What the pointer is mapped over: `measured`, less the views that are
    /// gone, whose entries are [`GONE`].
    windows: Vec<WindowGeometry>,
    /// Each view's screen as the page gave it at login, which
    /// [`view_measured`](Self::view_measured) holds a view's room to: the
    /// layout was built from a view on that screen, and a window moved onto
    /// another shows the wrong monitor there.
    screens: Vec<(i32, i32, u32, u32)>,
    /// Each view's room: the view as measured at login, then the room
    /// [`view_measured`](Self::view_measured) was given each time it placed
    /// the view. What a monitor would be asked for to fill its window now,
    /// where `measured` is the view fitted into it with the proportions of
    /// what it shows. The companion's never changes, since its fullscreen
    /// window is never measured again.
    rooms: Vec<(i32, i32, u32, u32)>,
    /// The display whose monitor is the primary, at (0, 0), as the page gave
    /// it, so that a layout asked for later has the login's primary.
    primary: usize,
    /// "Match display density", as the page gave it, so that a layout asked
    /// for later is in the login's pixels and at its scales.
    match_density: bool,
    /// Each view's `devicePixelRatio`, which its CSS positions are turned
    /// into pointer pixels by.
    ratios: Vec<PixelRatio>,
    /// Each view's part of the desktop, from the last `onResize`: `None`
    /// for a view the server gave no monitor, and none at all until the
    /// first.
    parts: Vec<Option<DesktopPart>>,
    /// The ratio each view's monitor was asked at, which the server draws
    /// its pointer images for: the view's own with "Match display density",
    /// one without, where every monitor is in CSS px.
    asked: Vec<PixelRatio>,
    /// The server's pointer images, one cache per view: each view shows its
    /// own cursor, and one cache alternating between the two ratios would
    /// make the cursor again at every switch.
    cursors: Vec<PointerCache<Cursor>>,
    /// How many cursors have been made, the next one's `key`
    /// ([`cursors::maker`]).
    made: u32,
}

impl Desk {
    /// The desk the page measured, or a message for the page that names the
    /// key at fault or the rule the layout breaks.
    ///
    /// The layout is core's [`display_control_monitors`], one
    /// [`LocalDisplay`] per window: its screen as `bounds`, its view as
    /// `window` (what the monitor shows is the canvas, not the whole
    /// screen), and its ratio; with `primary` as the primary and
    /// `match_density` as `high_dpi`. It is the placement
    /// [`follow`](Self::follow) asks by, every width even as MS-RDPEDISP
    /// 2.2.2.2.1 asks of a layout sent mid-session, at the login too: a
    /// window left at its size then never asks for a layout that differs
    /// from the login's by a width's parity alone, which gnome-remote-desktop
    /// would answer by
    /// re-creating the surfaces of every monitor
    /// (`docs/design/2026-09-29-use-all-screens-follow.md`, "Every width
    /// even"). So a view an odd number of CSS px wide at a ratio of 1 logs
    /// in with a monitor a pixel narrower, drawn over the view's box.
    /// What a wrong measurement looks like is refused rather than guessed
    /// around, since a guess puts a monitor somewhere the user's screen is
    /// not.
    ///
    /// # Errors
    ///
    /// A value that is not a whole number of CSS px; a screen or a view with
    /// a side under 200 CSS px; a ratio that is no display's; a view that
    /// does not lie inside its own screen (a window read before it settled,
    /// or on Wayland, where `screenX` is 0); two views that overlap; a
    /// `primary` that is not the index of a display; and a layout
    /// [`MonitorLayout::new`] refuses (MS-RDPBCGR 2.2.1.3.6), with its
    /// message.
    pub fn new(request: &DeskRequest) -> Result<Self, String> {
        let mut displays = Vec::with_capacity(request.displays.len());
        for (i, d) in request.displays.iter().enumerate() {
            let screen = d.screen.whole(&format!("displays[{i}].screen"))?;
            let view = d.view.whole(&format!("displays[{i}].view"))?;
            let ratio = PixelRatio::from_f64(d.ratio).ok_or_else(|| {
                format!(
                    "{WHO}: `displays[{i}].ratio` must be a display's devicePixelRatio, got {}",
                    d.ratio
                )
            })?;
            if !contains(screen, view) {
                return Err(format!(
                    "{WHO}: `displays[{i}].view` {} does not lie inside `displays[{i}].screen` {}",
                    described(view),
                    described(screen)
                ));
            }
            displays.push(LocalDisplay {
                bounds: screen,
                window: view,
                ratio,
            });
        }
        for (i, a) in displays.iter().enumerate() {
            for (j, b) in displays.iter().enumerate().skip(i + 1) {
                if overlap(a.window, b.window) {
                    return Err(format!(
                        "{WHO}: `displays[{i}].view` and `displays[{j}].view` overlap"
                    ));
                }
            }
        }
        let count = displays.len();
        let primary = match index(request.primary) {
            Some(p) if p < count => p,
            // No displays at all: `MonitorLayout::new` refuses that below,
            // in MS-RDPBCGR's own words.
            _ if count == 0 => 0,
            _ => {
                return Err(format!(
                    "{WHO}: `primary` must be the index of one of the {count} displays, got {}",
                    request.primary
                ))
            }
        };
        let monitors = display_control_monitors(&displays, primary, request.match_density);
        MonitorLayout::new(&monitors).map_err(|e| match e {
            RdpError::Protocol(why) => format!("{WHO}: {why}"),
            other => format!("{WHO}: {other}"),
        })?;
        let measured: Vec<WindowGeometry> = displays
            .iter()
            .map(|d| geometry(d.window, d.ratio))
            .collect();
        Ok(Self {
            monitors,
            windows: measured.clone(),
            measured,
            screens: displays.iter().map(|d| d.bounds).collect(),
            rooms: displays.iter().map(|d| d.window).collect(),
            primary,
            match_density: request.match_density,
            ratios: displays.iter().map(|d| d.ratio).collect(),
            parts: Vec::new(),
            asked: displays
                .iter()
                .map(|d| {
                    if request.match_density {
                        d.ratio
                    } else {
                        PixelRatio::ONE
                    }
                })
                .collect(),
            cursors: displays.iter().map(|_| PointerCache::default()).collect(),
            made: 0,
        })
    }

    /// The layout last asked for, in the page's numbers: the login's, which
    /// the page hands `connect` as its `monitors`, until
    /// [`follow`](Self::follow) answers another, which the page hands the
    /// controller's `request_monitor_layout`. Each scale is the percent
    /// both read ([`DisplayScale::desktop`](remo_core::DisplayScale::desktop)),
    /// 0 for none, which `login.rs` turns back into the same scale.
    pub fn monitors(&self) -> Vec<MonitorRequest> {
        self.monitors
            .iter()
            .map(|m| MonitorRequest {
                left: m.left,
                top: m.top,
                width: m.width,
                height: m.height,
                primary: m.primary,
                scale: m.scale.map_or(0, |s| s.desktop()),
            })
            .collect()
    }

    /// Item 7: the layout the views' rooms ask for, which the page hands
    /// the controller's `request_monitor_layout`, or `None` for nothing to
    /// ask (`docs/design/2026-09-29-use-all-screens-follow.md`).
    ///
    /// It is core's [`display_control_monitors`] over one [`LocalDisplay`]
    /// per view, as [`new`](Self::new) builds the login's layout: each
    /// view's screen at login as `bounds`, its ratio, and as `window` its
    /// room, where [`view_measured`](Self::view_measured) last placed it
    /// (the view at login, until then); with the login's primary and
    /// density. Every width is even, which MS-RDPEDISP 2.2.2.2.1 asks of a
    /// layout sent mid-session, and the placement keeps its no-overlap
    /// guarantee through the rounding. A layout answered becomes the layout
    /// last asked for, which [`monitors`](Self::monitors) answers.
    ///
    /// `None`, and nothing changes, while `view` is gone or is no view, for
    /// rooms whose layout [`MonitorLayout::new`] (MS-RDPBCGR 2.2.1.3.6)
    /// refuses, and when no monitor's size would change from both the
    /// layout last asked for and the parts last served, all of them served:
    /// each monitor is the size of the same monitor in one or the other.
    /// gnome-remote-desktop answers every layout by re-creating the surfaces
    /// of every monitor, an unchanged one included (measured 2026-09-29),
    /// so a server that answered with another size, or did not answer, is
    /// not asked the same thing again, and a window put back to the size
    /// that is running asks for nothing; and a move alone, which changes
    /// only where the monitors meet, asks for nothing either.
    pub fn follow(&mut self, view: usize) -> Option<Vec<MonitorRequest>> {
        // Gone as `pointer` reads it: a view taken away has no room the
        // page can see it in, and its window may be anywhere.
        if self.windows.get(view)? != self.measured.get(view)? {
            return None;
        }
        let displays: Vec<LocalDisplay> = self
            .screens
            .iter()
            .zip(&self.rooms)
            .zip(&self.ratios)
            .map(|((&bounds, &window), &ratio)| LocalDisplay {
                bounds,
                window,
                ratio,
            })
            .collect();
        let monitors = display_control_monitors(&displays, self.primary, self.match_density);
        if let Err(e) = MonitorLayout::new(&monitors) {
            log::debug!("[desk] the views' rooms make no layout to ask for: {e}");
            return None;
        }
        let size = |m: &Monitor| (m.width, m.height);
        // The parts say what is running only when the server served every
        // monitor: one it left out has no size running to go back to.
        let served: Option<Vec<(u32, u32)>> = if self.parts.len() == monitors.len() {
            self.parts
                .iter()
                .map(|p| p.map(|p| (u32::from(p.size.0), u32::from(p.size.1))))
                .collect()
        } else {
            None
        };
        // Monitor by monitor, as the design has it: a monitor the size it was
        // asked for is not asked for again, whatever the server made of it,
        // and one the size it runs at needs nothing.
        let unchanged = monitors.iter().enumerate().all(|(i, m)| {
            self.monitors.get(i).is_some_and(|a| size(a) == size(m))
                || served
                    .as_ref()
                    .and_then(|s| s.get(i))
                    .is_some_and(|&s| s == size(m))
        });
        if unchanged {
            return None;
        }
        self.monitors = monitors;
        Some(self.monitors())
    }

    /// Whether view `view`, where the Desk last placed it, shows its part at
    /// another size than the part's own: the part in window coordinates at
    /// the ratio its monitor was asked at ([`PixelRatio::window_size`]),
    /// which is how many CSS px one device pixel of it is meant to fill.
    /// The page's scaled line asks this, so that a view letterboxed in its
    /// window's new room says so and one the server gave a monitor its size
    /// does not.
    ///
    /// False for a view with no part, one that is gone, and one that never
    /// was: nothing is shown there to call scaled.
    pub fn view_scaled(&self, view: usize) -> bool {
        let (Some(Some(part)), Some(window), Some(measured), Some(asked)) = (
            self.parts.get(view),
            self.windows.get(view),
            self.measured.get(view),
            self.asked.get(view),
        ) else {
            return false;
        };
        let (_, _, width, height) = measured.bounds;
        window == measured && (width, height) != asked.window_size(part.size)
    }

    /// Where a picture of `width` x `height` goes in view `view`'s store once
    /// the store is its part, `(left, top, width, height)` in the part's
    /// pixels: the picture fitted into the part with its proportions kept,
    /// centred, which is `fit`, the one rule the Desk has that core does
    /// not, so this adds no rule. The page draws a view's old picture there
    /// when an `onResize` gives its store another size, the stage's black
    /// around it, so that nothing moves or squashes until the new surface's
    /// first frame: once the box fills its room, that is where the
    /// letterboxed view showed the picture, to within a device pixel.
    ///
    /// `None` for a view with no part, one that never was, and a picture
    /// with a side of 0, which a store at login is. A view that is gone
    /// still has its answer, since it still draws.
    pub fn carry(&self, view: usize, width: u32, height: u32) -> Option<(i32, i32, u32, u32)> {
        let part = (*self.parts.get(view)?)?;
        if width == 0 || height == 0 {
            return None;
        }
        let whole = (0, 0, u32::from(part.size.0), u32::from(part.size.1));
        let (left, top, w, h) = letterbox((width, height), whole);
        // Each offset is at most half a u16 part's side.
        Some((i32::try_from(left).ok()?, i32::try_from(top).ok()?, w, h))
    }

    /// The view the page's `view` argument to `method` names, where `n` is
    /// that argument if it was a JS number.
    ///
    /// Read before each method that takes a view, rather than taking the
    /// view as a `u32`: the WebAssembly JS API converts an `i32` argument
    /// with ToInt32 (ToWebAssemblyValue), which makes `undefined`, `null`
    /// and NaN 0, and 0 is the tab. A slip such as
    /// `desk.view_gone(view.index)` with no `index` would mark the tab gone
    /// and leave every later event from it mapping to nothing, with no error
    /// to point at why.
    ///
    /// # Errors
    ///
    /// `n` is not a number, or not the index of one of the views; the
    /// message names the method and the key, as in
    /// ``Desk.view_gone: `view` must be a number``.
    pub fn view_index(&self, method: &str, n: Option<f64>) -> Result<usize, String> {
        let count = self.measured.len();
        let Some(n) = n else {
            return Err(format!("{WHO}.{method}: `view` must be a number"));
        };
        match index(n) {
            Some(i) if i < count => Ok(i),
            _ => Err(no_such_view(method, count, n)),
        }
    }

    /// Each view's part of the desktop, as `onResize` hands them over: one
    /// per monitor asked for, in the views' order, `None` for one the server
    /// gave no monitor (core's `served_parts`, through `resize_parts`).
    pub fn set_parts(&mut self, parts: Vec<Option<DesktopPart>>) {
        self.parts = parts;
    }

    /// Where a pointer event at CSS position `(x, y)` from `view`'s edge
    /// lands: `(view, x, y)`, the view it is over and a pixel of that view's
    /// part of the whole desktop. `None` for an event from a view the server
    /// has not served a part, wherever the position is, and from a view that
    /// is gone or never was.
    ///
    /// The position becomes the view's device pixel it falls in
    /// ([`PixelRatio::pointer_pixel`]), and from there it is core's
    /// [`desktop_point`], the chain one canvas maps its pointer by too:
    /// a position past the view's edge moves to the view it is over, is
    /// scaled onto that view's part, held to it, and shifted by its origin.
    /// A view that is gone, or that the server gave no monitor, is no
    /// target, so a drag toward one stops at the edge of the view it left.
    pub fn pointer(&self, view: usize, x: f64, y: f64) -> Option<(usize, u16, u16)> {
        // A view is gone when what the pointer is mapped over no longer
        // holds where the Desk last placed it, which is the Desk's own state:
        // its emptied geometry is still a window to core, which could move
        // its positions onto another view. `view_measured` writes both, so a
        // view it places, stretched or not, is not taken for gone.
        // A view the server gave no part is core's rule alone
        // (`desktop_point` gives None for an event from a window with no
        // part, wherever it is; the Desk's own copy went in the audit of
        // 2026-10-22). The page drops every event this answers None to, so
        // a point there would be a move from a blank view, or a release of
        // a press that never went out.
        if self.windows.get(view) != self.measured.get(view) {
            return None;
        }
        let ratio = *self.ratios.get(view)?;
        desktop_point(
            &self.windows,
            &self.parts,
            view,
            ratio.pointer_pixel(x),
            ratio.pointer_pixel(y),
        )
    }

    /// The view that draws a picture whose top-left corner is at `(x, y)` on
    /// the desktop: the one whose part holds it, by core's [`window_at`].
    /// `None` for a position that is no desktop pixel (a whole number in the
    /// `u16` range `xPos` and `yPos` carry, MS-RDPBCGR 2.2.8.1.1.3.1.1.3),
    /// before the server has served any part, and where no part is.
    ///
    /// A view that is gone still draws: going is about the pointer, and a
    /// view taken away is current when it comes back.
    pub fn view_at(&self, x: f64, y: f64) -> Option<usize> {
        let pixel = |v: f64| -> Option<u16> {
            if !whole_in(v, 0.0, f64::from(u16::MAX)) {
                return None;
            }
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "whole and in the u16 range, checked above"
            )]
            let v = v as u16;
            Some(v)
        };
        let at = (pixel(x)?, pixel(y)?);
        let parts: Vec<DesktopPart> = self.parts.iter().map(|p| p.unwrap_or(NOWHERE)).collect();
        window_at(&parts, at)
    }

    /// View `i` is gone: its window closed or left fullscreen, or in the
    /// window mode changed so that its view cannot be shown in it, so where
    /// the Desk last placed it no longer holds. It is no target for the
    /// pointer until [`view_back`](Self::view_back), or until
    /// [`view_measured`](Self::view_measured) places it again. A view that
    /// never was is ignored.
    pub fn view_gone(&mut self, i: usize) {
        if let Some(window) = self.windows.get_mut(i) {
            *window = GONE;
        }
    }

    /// View `i` is back where the Desk last placed it, at login or by
    /// [`view_measured`](Self::view_measured): the page has seen it settle
    /// there again, and it is a target for the pointer once more.
    pub fn view_back(&mut self, i: usize) {
        if let (Some(window), Some(measured)) = (self.windows.get_mut(i), self.measured.get(i)) {
            *window = *measured;
        }
    }

    /// Keep the server's pointer image `idx` as it was sent, for every view,
    /// replacing whatever that index held: `rgba` is the `width` x `height`
    /// image `onPointerUpdate` was handed, in pixels of the monitor the
    /// server drew it for, which it does not say (MS-RDPBCGR 2.2.9.1.1.4).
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
        let image = cursors::pointer_image("Desk.pointer_update", hot, width, height, rgba)?;
        for cache in &mut self.cursors {
            cache.insert(idx, image.clone());
        }
        Ok(())
    }

    /// View `view`'s cursor for the server's pointer image `idx`, or `None`
    /// for an image never sent (or cleared) and a view that never was.
    ///
    /// Core's rule for which ratio a pointer image was drawn at, over the
    /// ratios both views' monitors were asked at, taken together
    /// ([`PointerCache::show`]): an image drawn for the other monitor is not
    /// shrunk twice. The image is then shrunk by that ratio
    /// ([`cursors::maker`]), since a CSS cursor shows one image pixel per
    /// CSS px: grd's 64x64 pointer at 200% is 32 CSS px on both screens.
    /// Made once per view and ratio, and kept until a new image comes for
    /// `idx`.
    pub fn cursor(&mut self, view: usize, idx: u16) -> Option<&Cursor> {
        let at = *self.asked.get(view)?;
        self.cursors
            .get_mut(view)?
            .show(idx, at, &self.asked, cursors::maker(&mut self.made))
    }

    /// Item 6's window mode: view `view`'s window was moved, resized or
    /// changed inside, and the page measured `room`, where the view's box
    /// can go now, in CSS px on the screens. The answer is the view placed
    /// there, `(left, top, width, height)`: the part it shows fitted into
    /// the room with its proportions kept, centred (`fit`), which the page
    /// sizes the box by. While it has no part, before the first `onResize`
    /// or when the server served it no monitor, its monitor in the layout
    /// last asked for is fitted instead. So while a change is pending the
    /// view shows the old part stretched, and once the server has served
    /// the layout a room asked for, the same room fits the new part exactly
    /// (item 7, "Meanwhile, item 6's stretch"). The pointer is mapped
    /// through the view where it now is, and the view is a target again if
    /// it was gone.
    ///
    /// The layout stays as it is, and so do the parts, the ratios and the
    /// cursors: a view stretched over another size is still its part, which
    /// core's `Viewport` maps a pointer space of any size onto. The layout
    /// changes only through [`follow`](Self::follow), which item 7 asks
    /// once the window has stopped changing (decision 2 of
    /// `docs/design/2026-09-25-browser-multi-monitor.md`, reopened for the
    /// window mode). Only where the view is, and its pointer space,
    /// change, in `measured` as well as `windows`, since
    /// [`pointer`](Self::pointer) takes a view whose two differ as gone;
    /// and the room is kept as the view's, the room it was placed in last.
    ///
    /// `Ok(None)` when a side of the room is under the 200 CSS px the
    /// constructor holds a measurement to: a window made small is something
    /// a user does, not a measurement gone wrong, so it is an answer, and a
    /// room of 0x0 (a stage not laid out) is one too. The view is gone
    /// then, as after [`view_gone`](Self::view_gone). The view fitted into
    /// a room of 200 or more may be smaller while a change is pending
    /// (`place` says why).
    ///
    /// # Errors
    ///
    /// Starting `Desk.view_measured: `: `view` is not the index of one of
    /// the views, and nothing changes; or a `room` value is not a whole
    /// number of CSS px or is a negative side, naming it as `room.width`,
    /// or the room does not lie inside the screen its view was on at login
    /// or overlaps another view where the Desk last placed that one, or the
    /// view fitted into it starts past a position's 32 bits. The view is
    /// gone after those, since where it was no longer holds and a page
    /// that kept it would go on mapping the pointer by it.
    pub fn view_measured(
        &mut self,
        view: usize,
        room: &Rect,
    ) -> Result<Option<(i32, i32, u32, u32)>, String> {
        let (Some(size), Some(&screen), Some(&ratio)) = (
            self.shown(view),
            self.screens.get(view),
            self.ratios.get(view),
        ) else {
            return Err(no_such_view("view_measured", self.measured.len(), view));
        };
        // Held against where the Desk last placed the others, never their
        // `windows`: a gone view's there is (0, 0, 0, 0), which a room
        // across the origin would overlap.
        let others = self
            .measured
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != view)
            .map(|(i, other)| (i, other.bounds));
        // No floor on the room: a small one is answered, in `place`.
        let placed = room
            .whole_as("Desk.view_measured", "room", 0)
            .and_then(|room| Ok(place(size, screen, room, others)?.map(|at| (at, room))));
        match placed {
            Ok(Some((placed, room))) => {
                let now = geometry(placed, ratio);
                if let (Some(measured), Some(window), Some(kept)) = (
                    self.measured.get_mut(view),
                    self.windows.get_mut(view),
                    self.rooms.get_mut(view),
                ) {
                    *measured = now;
                    *window = now;
                    *kept = room;
                }
                Ok(Some(placed))
            }
            Ok(None) => {
                self.view_gone(view);
                Ok(None)
            }
            Err(e) => {
                self.view_gone(view);
                Err(e)
            }
        }
    }

    /// The size whose proportions view `view` is fitted by: its part, or
    /// while it has none its monitor in the layout last asked for. Desktop
    /// pixels, of which `fit` takes only the proportions, which for a
    /// monitor asked for a room, and a part served as asked, are the room's
    /// at any ratio, but for a width rounded to even. `None` for no view.
    fn shown(&self, view: usize) -> Option<(u32, u32)> {
        match self.parts.get(view) {
            Some(Some(part)) => Some((u32::from(part.size.0), u32::from(part.size.1))),
            _ => self.monitors.get(view).map(|m| (m.width, m.height)),
        }
    }

    /// Forget every pointer image: a redirected login starts a new session
    /// on the server, whose images are its own (`onStatus('redirecting')`).
    /// Keys go on counting, so a data URL the page kept for an old key is
    /// never taken for a new cursor.
    pub fn clear_pointers(&mut self) {
        for cache in &mut self.cursors {
            *cache = PointerCache::default();
        }
    }
}

/// The keys of one entry of `desk.monitors()`, `{ left, top, width, height,
/// primary, scale }`: the keys `connect` reads off each of its `monitors`
/// (`options.rs`), since the page hands the one to the other unchanged.
/// Listed here rather than spelled in the class for the reason
/// [`h264_fields`](crate::events::h264_fields) gives: `cargo test` pins
/// what the page reads.
pub fn monitor_fields(m: &MonitorRequest) -> [(&'static str, JsScalar); 6] {
    [
        ("left", JsScalar::Number(f64::from(m.left))),
        ("top", JsScalar::Number(f64::from(m.top))),
        ("width", JsScalar::Number(f64::from(m.width))),
        ("height", JsScalar::Number(f64::from(m.height))),
        ("primary", JsScalar::Bool(m.primary)),
        ("scale", JsScalar::Number(f64::from(m.scale))),
    ]
}

/// The keys of `desk.pointer`'s answer, `{ view, x, y }`: the view the
/// pointer is over and the desktop pixel, which is what the page's
/// `mouse_move` and `mouse_button` take.
pub fn point_fields((view, x, y): (usize, u16, u16)) -> [(&'static str, JsScalar); 3] {
    [
        ("view", JsScalar::Number(view_number(view))),
        ("x", JsScalar::Number(f64::from(x))),
        ("y", JsScalar::Number(f64::from(y))),
    ]
}

/// The keys of `desk.view_measured`'s answer, `{ left, top, width, height }`:
/// the view on the screens in CSS px, which the page sizes the view's box by
/// and makes the box's margins from, less the room's corner.
pub fn rect_fields(
    (left, top, width, height): (i32, i32, u32, u32),
) -> [(&'static str, JsScalar); 4] {
    [
        ("left", JsScalar::Number(f64::from(left))),
        ("top", JsScalar::Number(f64::from(top))),
        ("width", JsScalar::Number(f64::from(width))),
        ("height", JsScalar::Number(f64::from(height))),
    ]
}

/// Where [`Desk::view_measured`] places a view that shows a picture of
/// `size` (its part, or the monitor last asked for), on the `screen` it was
/// on at login, given the `room` the page measured, in whole CSS px, and
/// where the `others` are: see there for the answers.
///
/// The room is held to what a view is held to at login, at least
/// [`MIN_SIDE`] either way, inside its screen and clear of the others, and
/// the view fitted into it is not: the view becomes its room once the
/// layout the room asks for lands ([`Desk::follow`] asks by the room), and
/// the fitted view lies inside the room. So the fitted view may be under
/// 200 CSS px while the change is pending. Held to 200 itself, a tall,
/// narrow window after a wide, short one would fit the old part's
/// proportions under it and take the view away, and with it the request
/// that would give the view a monitor of its own shape.
fn place(
    size: (u32, u32),
    screen: (i32, i32, u32, u32),
    room: (i32, i32, u32, u32),
    mut others: impl Iterator<Item = (usize, (i32, i32, u32, u32))>,
) -> Result<Option<(i32, i32, u32, u32)>, String> {
    let who = "Desk.view_measured";
    if room.2 < MIN_SIDE || room.3 < MIN_SIDE {
        return Ok(None);
    }
    if !contains(screen, room) {
        return Err(format!(
            "{who}: the room {} does not lie inside the screen its view was on at login, {}",
            described(room),
            described(screen)
        ));
    }
    if let Some((i, _)) = others.find(|&(_, other)| overlap(room, other)) {
        return Err(format!(
            "{who}: the room {} overlaps view {i}",
            described(room)
        ));
    }
    let (left, top, width, height) = letterbox(size, room);
    let (Ok(x), Ok(y)) = (i32::try_from(left), i32::try_from(top)) else {
        return Err(format!(
            "{who}: the view fitted into `room` is at ({left}, {top}), more than a position's 32 \
             bits hold"
        ));
    };
    Ok(Some((x, y, width, height)))
}

/// A view where it sits on the screens, with the size in device pixels its
/// pointer positions are counted in once [`PixelRatio::pointer_pixel`] has
/// turned a CSS position into one.
fn geometry(bounds: (i32, i32, u32, u32), ratio: PixelRatio) -> WindowGeometry {
    let (width, height) = ratio.device_size((bounds.2, bounds.3));
    WindowGeometry {
        bounds,
        pointer_space: (u32::from(width), u32::from(height)),
    }
}

/// What a method taking a view says of a `view` that is none of the `count`.
fn no_such_view(method: &str, count: usize, n: impl std::fmt::Display) -> String {
    format!("{WHO}.{method}: `view` must be the index of one of the {count} views, got {n}")
}

/// A view's index as a JS number. There are as many views as displays, so
/// never past a `u32`; were one, it would read as no view the page has.
fn view_number(view: usize) -> f64 {
    u32::try_from(view).map_or(f64::from(u32::MAX), f64::from)
}

/// `n` as an index, if it is a whole number a `u32` holds.
fn index(n: f64) -> Option<usize> {
    if !whole_in(n, 0.0, f64::from(u32::MAX)) {
        return None;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "whole and in 0..=u32::MAX, checked above"
    )]
    let n = n as u32;
    usize::try_from(n).ok()
}

/// `(left, top, right, bottom)` of a rectangle, in an `i64` so no sum
/// overflows.
fn edges((left, top, width, height): (i32, i32, u32, u32)) -> (i64, i64, i64, i64) {
    let (left, top) = (i64::from(left), i64::from(top));
    (left, top, left + i64::from(width), top + i64::from(height))
}

/// Whether `inner` lies inside `outer`, edges included.
fn contains(outer: (i32, i32, u32, u32), inner: (i32, i32, u32, u32)) -> bool {
    let (ol, ot, or, ob) = edges(outer);
    let (il, it, ir, ib) = edges(inner);
    ol <= il && ot <= it && ir <= or && ib <= ob
}

/// Whether two rectangles share an area; two that only touch do not.
fn overlap(a: (i32, i32, u32, u32), b: (i32, i32, u32, u32)) -> bool {
    let (al, at, ar, ab) = edges(a);
    let (bl, bt, br, bb) = edges(b);
    al < br && bl < ar && at < bb && bt < ab
}

/// A rectangle as a message names it: `(left, top) widthxheight`.
fn described((left, top, width, height): (i32, i32, u32, u32)) -> String {
    format!("({left}, {top}) {width}x{height}")
}

// Native only, like `tests/session_loop.rs`: the properties below need
// proptest, which is a native dev-dependency (it pulls `wait-timeout`, which
// has no wasm32 backend), and `make check_wasm` compiles this crate's tests
// for wasm32. Nothing here needs a browser.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::{
        monitor_fields, point_fields, rect_fields, Cursor, Desk, DeskRequest, DisplayRequest, Rect,
    };
    use crate::events::resize_parts;
    use crate::events::JsScalar::{Bool, Number};
    use crate::login::{login_scale, LoginRequest, MonitorRequest};
    use proptest::prelude::*;
    use remo_core::display::dpi::PixelRatio;
    use remo_core::display::monitors::{display_control_monitors, DesktopPart, LocalDisplay};
    use remo_core::{ClipboardControls, DisplayScale, MonitorArea, MonitorLayout};

    fn rect(left: f64, top: f64, width: f64, height: f64) -> Rect {
        Rect {
            left,
            top,
            width,
            height,
        }
    }

    /// The two-display setup, as spike 2 measured it: the tab fullscreen on the laptop,
    /// whose 1800x1169 screen is at 200%, with its monitor in `view0`; the
    /// companion fullscreen on the external display, 3840x1600 at 100%, right of it.
    fn this_desk(view0: Rect) -> DeskRequest {
        DeskRequest {
            displays: vec![
                DisplayRequest {
                    screen: rect(0.0, 0.0, 1800.0, 1169.0),
                    view: view0,
                    ratio: 2.0,
                },
                DisplayRequest {
                    screen: rect(1800.0, 0.0, 3840.0, 1600.0),
                    view: rect(1800.0, 0.0, 3840.0, 1600.0),
                    ratio: 1.0,
                },
            ],
            primary: 0.0,
            match_density: true,
        }
    }

    /// The tab's monitor is the stage under the session bar: the window is
    /// (0, 39) and 1800x1130 below the notch, and the bar takes 44 of it.
    fn with_the_bar() -> DeskRequest {
        this_desk(rect(0.0, 83.0, 1800.0, 1086.0))
    }

    /// Item 6's window mode on the two-display setup
    /// (`docs/design/2026-09-28-use-all-screens-window.md`): the tab an
    /// ordinary window maximised on the laptop, (0, 39) and 1800x1130 below
    /// the menu bar, whose viewport starts under Chrome's 87 CSS px of tab
    /// strip and toolbar, at (0, 126); the bar takes 44 of it. The 999 is
    /// odd, which check 3 found grd takes as asked.
    fn windowed() -> DeskRequest {
        this_desk(rect(0.0, 170.0, 1800.0, 999.0))
    }

    /// The window mode the other way round: the tab maximised on the external display,
    /// whose usable area is (1800, 30) and 3840x1570, so its viewport's
    /// corner is (1800, 117) and its view (1800, 161) and 3840x1439, odd at
    /// any density; the companion fullscreen on the laptop below the notch.
    fn windowed_on_lg() -> DeskRequest {
        DeskRequest {
            displays: vec![
                DisplayRequest {
                    screen: rect(1800.0, 0.0, 3840.0, 1600.0),
                    view: rect(1800.0, 161.0, 3840.0, 1439.0),
                    ratio: 1.0,
                },
                DisplayRequest {
                    screen: rect(0.0, 0.0, 1800.0, 1169.0),
                    view: rect(0.0, 39.0, 1800.0, 1130.0),
                    ratio: 2.0,
                },
            ],
            primary: 0.0,
            match_density: true,
        }
    }

    fn monitor(
        left: i32,
        top: i32,
        width: u32,
        height: u32,
        primary: bool,
        scale: u32,
    ) -> MonitorRequest {
        MonitorRequest {
            left,
            top,
            width,
            height,
            primary,
            scale,
        }
    }

    fn refused(request: &DeskRequest) -> String {
        match Desk::new(request) {
            Ok(_) => panic!("{request:?} is refused"),
            Err(e) => e,
        }
    }

    // ---- the layout ------------------------------------------------------

    #[test]
    fn this_desk_asks_for_the_laptop_at_200_and_the_lg_above_its_top() {
        let desk = Desk::new(&with_the_bar()).expect("the two-display setup");
        assert_eq!(
            desk.monitors(),
            [
                monitor(0, 0, 3600, 2172, true, 200),
                monitor(3600, -166, 3840, 1600, false, 0),
            ]
        );
    }

    #[test]
    fn with_density_off_every_monitor_is_its_view_in_css_px_with_no_scale() {
        let mut request = with_the_bar();
        request.match_density = false;
        let desk = Desk::new(&request).expect("the two-display setup");
        assert_eq!(
            desk.monitors(),
            [
                monitor(0, 0, 1800, 1086, true, 0),
                monitor(1800, -83, 3840, 1600, false, 0),
            ]
        );
    }

    /// Without the bar the tab's view is its whole window below the notch,
    /// which is core's own fixture, and the layout grd honoured on
    /// 2026-09-24.
    #[test]
    fn without_the_bar_the_layout_is_the_one_grd_honoured() {
        let desk =
            Desk::new(&this_desk(rect(0.0, 39.0, 1800.0, 1130.0))).expect("the two-display setup");
        assert_eq!(
            desk.monitors(),
            [
                monitor(0, 0, 3600, 2260, true, 200),
                monitor(3600, -78, 3840, 1600, false, 0),
            ]
        );
    }

    /// The layout is core's: `display_control_monitors` over the displays,
    /// held to MS-RDPBCGR 2.2.1.3.6 by `MonitorLayout::new`, is exactly what
    /// the login asks for once `connect` is handed `monitors()`.
    #[test]
    fn the_login_asks_for_cores_layout_of_this_desk() {
        let desk = Desk::new(&with_the_bar()).expect("the two-display setup");
        let login = LoginRequest {
            camera: false,
            microphone: false,
            usb: false,
            printer: false,
            drive: false,
            program: None,
            license_device: None,
            licenses: Vec::new(),
            domain: String::new(),
            user: "alice".into(),
            password: "hunter2".into(),
            width: 640,
            height: 480,
            audio: false,
            audio_opus: false,
            scale: 0,
            monitors: Some(desk.monitors()),
            clipboard: None,
            clipboard_controls: ClipboardControls::Strip,
            clipboard_text_limit: remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES,
            rejoin: None,
        }
        .session_login()
        .expect("a layout the spec allows");

        let ratio = |r: f64| PixelRatio::from_f64(r).expect("a ratio");
        let displays = [
            LocalDisplay {
                bounds: (0, 0, 1800, 1169),
                window: (0, 83, 1800, 1086),
                ratio: ratio(2.0),
            },
            LocalDisplay {
                bounds: (1800, 0, 3840, 1600),
                window: (1800, 0, 3840, 1600),
                ratio: ratio(1.0),
            },
        ];
        let expected =
            MonitorLayout::new(&display_control_monitors(&displays, 0, true)).expect("allowed");
        let options = login.options();
        assert_eq!(options.monitors.as_ref(), Some(&expected));
        assert_eq!((options.width, options.height), (7440, 2338));
        assert_eq!(options.scale, DisplayScale::new(200, 100));
    }

    proptest! {
        /// `monitors()` hands `connect` each scale as a percent, which
        /// `login.rs` turns back into a scale: nothing core makes from a
        /// display's ratio is lost on the way.
        #[test]
        fn every_scale_core_makes_from_a_ratio_survives_the_percent(
            ratio in prop_oneof![0.0001f64..20.0, 0.99f64..1.01, 1.99f64..2.01, 4.9f64..5.1],
        ) {
            if let Some(scale) = PixelRatio::from_f64(ratio).and_then(PixelRatio::desktop_scale) {
                prop_assert_eq!(login_scale(scale.desktop()), Some(scale));
            }
        }
    }

    // ---- refusals ----------------------------------------------------------

    #[test]
    fn a_ratio_that_is_no_display_names_its_key() {
        for bad in [f64::NAN, 0.0, -1.0, f64::INFINITY, f64::NEG_INFINITY] {
            for i in 0..2 {
                let mut request = with_the_bar();
                request.displays[i].ratio = bad;
                let err = refused(&request);
                assert!(
                    err.contains(&format!("`displays[{i}].ratio`")),
                    "{bad}: {err}"
                );
            }
        }
    }

    /// A stage measured while hidden is 0x0, which core's placement would
    /// have turned into a 200x200 monitor without a word.
    #[test]
    fn a_view_never_laid_out_names_its_width() {
        let err = refused(&this_desk(rect(0.0, 0.0, 0.0, 0.0)));
        assert!(err.contains("`displays[0].view.width`"), "{err}");
    }

    #[test]
    fn a_side_under_200_css_px_is_refused() {
        let mut narrow = with_the_bar();
        narrow.displays[0].view.width = 199.0;
        assert!(refused(&narrow).contains("`displays[0].view.width`"));

        let mut short = with_the_bar();
        short.displays[1].screen.height = 150.0;
        short.displays[1].view.height = 150.0;
        assert!(refused(&short).contains("`displays[1].screen.height`"));

        let mut exactly = with_the_bar();
        exactly.displays[0].view.width = 200.0;
        assert!(Desk::new(&exactly).is_ok(), "200 is a side");
    }

    #[test]
    fn a_value_that_is_not_a_whole_number_names_its_key() {
        let mut request = with_the_bar();
        request.displays[0].view.height = 1086.5;
        let err = refused(&request);
        assert!(err.contains("`displays[0].view.height`"), "{err}");

        for (i, bad) in [(0, f64::NAN), (1, f64::INFINITY), (1, -3e10)] {
            let mut request = with_the_bar();
            request.displays[i].screen.left = bad;
            let err = refused(&request);
            assert!(
                err.contains(&format!("`displays[{i}].screen.left`")),
                "{err}"
            );
        }
    }

    /// On Wayland `screenX` is 0, so a companion fullscreen on the external display reads
    /// as a view at the left of the desk, outside its own screen.
    #[test]
    fn a_view_outside_its_own_screen_is_refused() {
        let mut request = with_the_bar();
        request.displays[1].view = rect(0.0, 0.0, 3840.0, 1600.0);
        let err = refused(&request);
        assert!(err.contains("`displays[1].view`"), "{err}");
        assert!(err.contains("inside"), "{err}");
    }

    /// Two views that each lie inside their own screen can still overlap,
    /// on mirrored screens; touching is not overlapping.
    #[test]
    fn two_views_that_overlap_are_refused() {
        let mut request = with_the_bar();
        request.displays[1] = DisplayRequest {
            screen: rect(0.0, 0.0, 1800.0, 1169.0),
            view: rect(0.0, 0.0, 1800.0, 1169.0),
            ratio: 1.0,
        };
        let err = refused(&request);
        assert!(
            err.contains("`displays[0].view`") && err.contains("`displays[1].view`"),
            "{err}"
        );
        assert!(err.contains("overlap"), "{err}");
    }

    #[test]
    fn what_ms_rdpbcgr_forbids_is_refused_with_monitor_layouts_message() {
        let row = |n: usize, side: f64| DeskRequest {
            displays: (0..n)
                .map(|i| {
                    let r = rect(i as f64 * side, 0.0, side, 1000.0);
                    DisplayRequest {
                        screen: r,
                        view: r,
                        ratio: 1.0,
                    }
                })
                .collect(),
            primary: 0.0,
            match_density: true,
        };
        assert!(
            Desk::new(&row(16, 300.0)).is_ok(),
            "16 monitors are allowed"
        );
        let err = refused(&row(17, 300.0));
        assert!(err.contains("17 monitors"), "{err}");
        assert!(err.contains("MS-RDPBCGR 2.2.1.3.6"), "{err}");

        let err = refused(&row(4, 8192.0));
        assert!(err.contains("32768x1000"), "{err}");
    }

    #[test]
    fn a_primary_that_is_no_display_is_refused() {
        for bad in [2.0, -1.0, 0.5, f64::NAN] {
            let mut request = with_the_bar();
            request.primary = bad;
            let err = refused(&request);
            assert!(err.contains("`primary`"), "{bad}: {err}");
        }
        let mut lg = with_the_bar();
        lg.primary = 1.0;
        let desk = Desk::new(&lg).expect("either display may be the primary");
        assert!(desk.monitors()[1].primary);
    }

    // ---- the pointer -------------------------------------------------------

    fn part(x: i32, y: i32, width: u16, height: u16) -> Option<DesktopPart> {
        Some(DesktopPart {
            origin: (x, y),
            size: (width, height),
        })
    }

    /// The parts grd serves for the two-display setup's layout: the laptop's monitor
    /// 166 pixels below the union's top, where the external display's starts.
    fn served() -> Vec<Option<DesktopPart>> {
        vec![part(0, 166, 3600, 2172), part(3600, 0, 3840, 1600)]
    }

    fn served_desk() -> Desk {
        let mut desk = Desk::new(&with_the_bar()).expect("the two-display setup");
        desk.set_parts(served());
        desk
    }

    #[test]
    fn a_position_past_the_tabs_right_edge_is_on_the_lg() {
        // 1900 CSS px is 3800 of the laptop's pixels, past its 3600: on the
        // screen that is (1900, 183), 100 points into the external display's view.
        assert_eq!(
            served_desk().pointer(0, 1900.0, 100.0),
            Some((1, 3700, 183))
        );
    }

    #[test]
    fn a_position_past_the_lgs_left_edge_is_on_the_laptop() {
        assert_eq!(
            served_desk().pointer(1, -100.0, 183.0),
            Some((0, 3400, 366))
        );
    }

    /// A CSS position is floored to the pixel it falls in at the view's
    /// ratio, so the laptop's odd pixels are reachable.
    #[test]
    fn a_fractional_position_is_the_device_pixel_it_falls_in() {
        assert_eq!(served_desk().pointer(0, 10.5, 20.5), Some((0, 21, 207)));
    }

    #[test]
    fn a_position_over_no_view_is_held_to_its_own_monitor() {
        assert_eq!(
            served_desk().pointer(0, 100.0, 1200.0),
            Some((0, 200, 2337))
        );
    }

    /// A view that is gone (closed, or out of fullscreen) is no target: a
    /// drag that leaves the live view stops at its edge rather than landing
    /// on a monitor nobody can see, until the view is back.
    #[test]
    fn a_drag_onto_a_view_that_is_gone_stops_at_the_edge_until_it_is_back() {
        let mut desk = served_desk();
        desk.view_gone(1);
        assert_eq!(desk.pointer(0, 1900.0, 100.0), Some((0, 3599, 366)));
        desk.view_back(1);
        assert_eq!(desk.pointer(0, 1900.0, 100.0), Some((1, 3700, 183)));
    }

    /// The page drops a gone view's input; one that reaches the desk anyway
    /// has no geometry to be mapped by, and goes nowhere.
    #[test]
    fn a_view_that_is_gone_points_nowhere_itself() {
        let mut desk = served_desk();
        desk.view_gone(1);
        assert_eq!(desk.pointer(1, 100.0, 100.0), None);
        desk.view_back(1);
        assert_eq!(desk.pointer(1, 100.0, 100.0), Some((1, 3700, 100)));
    }

    #[test]
    fn a_view_the_server_gave_no_monitor_is_no_target_and_points_nowhere() {
        let mut desk = served_desk();
        desk.set_parts(vec![part(0, 166, 3600, 2172), None]);
        assert_eq!(desk.pointer(0, 1900.0, 100.0), Some((0, 3599, 366)));
        assert_eq!(desk.pointer(1, 100.0, 100.0), None);
    }

    /// Past its edge as well as inside it: the page sends nothing from a
    /// view it is told points nowhere, so a move from the blank view onto
    /// the other monitor, or the release of a press that never went out,
    /// must not come back as a point.
    #[test]
    fn a_view_the_server_gave_no_monitor_points_nowhere_past_its_edge_either() {
        let mut desk = served_desk();
        desk.set_parts(vec![None, part(3600, 0, 3840, 1600)]);
        assert_eq!(
            desk.pointer(0, 1900.0, 100.0),
            None,
            "onto the external display"
        );
        assert_eq!(desk.pointer(0, -100.0, 100.0), None, "over no view");
        desk.set_parts(vec![part(0, 166, 3600, 2172), None]);
        assert_eq!(desk.pointer(1, -100.0, 183.0), None, "onto the laptop");
    }

    /// The page's `view` argument, read before any method that takes one:
    /// `undefined` from a view object with no `index` is refused naming
    /// `view`, not read as 0, which would mark the tab gone or map a
    /// companion's event as the tab's without a word.
    #[test]
    fn a_view_argument_that_is_no_view_is_refused_naming_view() {
        let desk = served_desk();
        assert_eq!(desk.view_index("pointer", Some(0.0)), Ok(0));
        assert_eq!(desk.view_index("view_gone", Some(1.0)), Ok(1));
        let err = desk.view_index("pointer", None).expect_err("not a number");
        assert!(err.starts_with("Desk.pointer: `view`"), "{err}");
        for bad in [f64::NAN, -1.0, 0.5, 2.0, 1e10, f64::INFINITY] {
            let err = desk
                .view_index("view_gone", Some(bad))
                .expect_err("no view");
            assert!(err.starts_with("Desk.view_gone: `view`"), "{bad}: {err}");
            assert!(err.contains("2 views"), "{bad}: {err}");
        }
    }

    #[test]
    fn before_the_server_serves_any_part_nothing_is_pointed_at() {
        let desk = Desk::new(&with_the_bar()).expect("the two-display setup");
        assert_eq!(desk.pointer(0, 100.0, 100.0), None);
        assert_eq!(desk.pointer(2, 100.0, 100.0), None, "no such view");
    }

    /// With density off each monitor is its view in CSS px, and a position
    /// is the CSS px it falls in.
    #[test]
    fn with_density_off_a_position_is_the_css_px_it_falls_in() {
        let mut request = with_the_bar();
        request.match_density = false;
        let mut desk = Desk::new(&request).expect("the two-display setup");
        desk.set_parts(vec![part(0, 83, 1800, 1086), part(1800, 0, 3840, 1600)]);
        assert_eq!(desk.pointer(0, 10.5, 20.5), Some((0, 10, 103)));
        assert_eq!(desk.pointer(0, 1900.0, 100.0), Some((1, 1900, 183)));
    }

    // ---- which view draws a picture ----------------------------------------

    #[test]
    fn a_picture_is_drawn_by_the_view_whose_part_holds_its_origin() {
        let desk = served_desk();
        assert_eq!(desk.view_at(3600.0, 0.0), Some(1));
        assert_eq!(desk.view_at(3599.0, 2337.0), Some(0));
        for (x, y) in [
            (100.0, 20.0),
            (-1.0, 0.0),
            (70_000.0, 0.0),
            (0.0, 70_000.0),
            (10.5, 200.0),
            (f64::NAN, 200.0),
        ] {
            assert_eq!(desk.view_at(x, y), None, "({x}, {y})");
        }
    }

    #[test]
    fn a_view_with_no_part_draws_nothing() {
        let mut desk = Desk::new(&with_the_bar()).expect("the two-display setup");
        assert_eq!(desk.view_at(10.0, 200.0), None, "no parts yet");
        desk.set_parts(vec![None, part(3600, 0, 3840, 1600)]);
        assert_eq!(desk.view_at(10.0, 200.0), None);
        assert_eq!(desk.view_at(3600.0, 0.0), Some(1));
    }

    /// Going is about the pointer: a view out of fullscreen still draws, so
    /// that it is current when it comes back.
    #[test]
    fn a_view_that_is_gone_still_draws() {
        let mut desk = served_desk();
        desk.view_gone(1);
        assert_eq!(desk.view_at(3600.0, 0.0), Some(1));
    }

    fn parts_strategy() -> impl Strategy<Value = Vec<Option<DesktopPart>>> {
        let any_part = (any::<i32>(), any::<i32>(), any::<u16>(), any::<u16>())
            .prop_map(|(x, y, w, h)| part(x, y, w, h));
        prop_oneof![
            Just(served()),
            Just(vec![part(0, 166, 3600, 2172), None]),
            Just(vec![None, part(3600, 0, 3840, 1600)]),
            Just(Vec::new()),
            prop::collection::vec(prop_oneof![Just(None), any_part], 0..4),
        ]
    }

    proptest! {
        /// Whatever the page hands over, a pointer event maps without a
        /// panic, and a position it maps lies on the part of a live view.
        #[test]
        fn any_position_from_any_view_maps_onto_a_live_views_part(
            parts in parts_strategy(),
            gone in prop::collection::vec(any::<bool>(), 2),
            view in prop_oneof![0usize..3, Just(usize::MAX)],
            x in prop_oneof![any::<f64>(), -5000.0f64..10_000.0],
            y in prop_oneof![any::<f64>(), -5000.0f64..10_000.0],
        ) {
            let mut desk = Desk::new(&with_the_bar()).expect("the two-display setup");
            desk.set_parts(parts.clone());
            for (i, &g) in gone.iter().enumerate() {
                if g {
                    desk.view_gone(i);
                }
            }
            let _ = desk.view_at(x, y);
            if let Some((to, px, py)) = desk.pointer(view, x, y) {
                prop_assert!(!gone[view], "from {view}, which is gone");
                prop_assert!(parts.get(view).is_some_and(Option::is_some), "from {view}, unserved");
                prop_assert!(!gone[to], "{to} is gone");
                let part = parts[to].expect("a view with a part");
                let axis = |v: u16, origin: i32, size: u16| {
                    let lo = i64::from(origin).clamp(0, 65_535);
                    let hi = (i64::from(origin) + i64::from(size.max(1)) - 1).clamp(0, 65_535);
                    (lo..=hi).contains(&i64::from(v))
                };
                prop_assert!(axis(px, part.origin.0, part.size.0), "{px} in {part:?}");
                prop_assert!(axis(py, part.origin.1, part.size.1), "{py} in {part:?}");
            }
        }
    }

    // ---- the window mode (item 6) ------------------------------------------
    //
    // Pins, not failing tests: the constructor takes a view below Chrome's
    // toolbar as it takes one below the bar, so these pass at once. What they
    // hold is the design's numbers for the two-display setup, the ones the desk harness
    // reads back from the overlay.

    /// The parts a server that honours the layout serves, as `onResize`
    /// hands them over: its monitors where they were asked for, through
    /// core's `served_parts`.
    fn honoured(desk: &Desk) -> Vec<Option<DesktopPart>> {
        let served: Vec<MonitorArea> = desk
            .monitors
            .iter()
            .map(|m| MonitorArea {
                left: m.left,
                top: m.top,
                width: m.width,
                height: m.height,
                primary: m.primary,
            })
            .collect();
        resize_parts(Some(&desk.monitors), &served)
    }

    fn density_off(mut request: DeskRequest) -> DeskRequest {
        request.match_density = false;
        request
    }

    /// Both views end at their screens' bottom edges, as item 5's did, so
    /// the union is item 5's 7440 x 2338; the external display sits 340 device px above
    /// the laptop's top, twice the 170 CSS px the view starts below the
    /// screen's.
    #[test]
    fn in_the_window_mode_the_lg_is_twice_the_tabs_view_top_above_it() {
        let desk = Desk::new(&windowed()).expect("the two-display setup");
        assert_eq!(
            desk.monitors(),
            [
                monitor(0, 0, 3600, 1998, true, 200),
                monitor(3600, -340, 3840, 1600, false, 0),
            ]
        );
        assert_eq!(
            honoured(&desk),
            [part(0, 340, 3600, 1998), part(3600, 0, 3840, 1600)]
        );
    }

    #[test]
    fn in_the_window_mode_with_density_off_the_tabs_monitor_is_odd() {
        let desk = Desk::new(&density_off(windowed())).expect("the two-display setup");
        assert_eq!(
            desk.monitors(),
            [
                monitor(0, 0, 1800, 999, true, 0),
                monitor(1800, -170, 3840, 1600, false, 0),
            ]
        );
        assert_eq!(
            honoured(&desk),
            [part(0, 170, 1800, 999), part(1800, 0, 3840, 1600)]
        );
    }

    #[test]
    fn with_the_tab_maximised_on_the_lg_the_laptop_is_left_of_it() {
        let desk = Desk::new(&windowed_on_lg()).expect("the two-display setup");
        assert_eq!(
            desk.monitors(),
            [
                monitor(0, 0, 3840, 1439, true, 0),
                monitor(-3600, -122, 3600, 2260, false, 200),
            ]
        );
        assert_eq!(
            honoured(&desk),
            [part(3600, 122, 3840, 1439), part(0, 0, 3600, 2260)]
        );

        let desk = Desk::new(&density_off(windowed_on_lg())).expect("the two-display setup");
        assert_eq!(
            desk.monitors(),
            [
                monitor(0, 0, 3840, 1439, true, 0),
                monitor(-1800, -122, 1800, 1130, false, 0),
            ]
        );
        assert_eq!(
            honoured(&desk),
            [part(1800, 122, 3840, 1439), part(0, 0, 1800, 1130)]
        );
    }

    fn windowed_desk() -> Desk {
        let mut desk = Desk::new(&windowed()).expect("the two-display setup");
        desk.set_parts(vec![part(0, 340, 3600, 1998), part(3600, 0, 3840, 1600)]);
        desk
    }

    /// Item 5's measure took the tab's corner from `screenY`, 87 CSS px too
    /// high, and landed this drag at (1, 3700, 183).
    #[test]
    fn in_the_window_mode_a_drag_off_the_tab_lands_level_on_the_lg() {
        assert_eq!(
            windowed_desk().pointer(0, 1900.0, 100.0),
            Some((1, 3700, 270))
        );
        assert_eq!(
            windowed_desk().pointer(1, -100.0, 183.0),
            Some((0, 3400, 366))
        );
    }

    /// Screen row 100 is above the tab's view, which starts at 170: no view
    /// is there, so the drag is held at the external display's edge.
    #[test]
    fn in_the_window_mode_a_drag_above_the_tabs_view_stays_on_the_lg() {
        assert_eq!(
            windowed_desk().pointer(1, -100.0, 100.0),
            Some((1, 3600, 100))
        );
    }

    #[test]
    fn in_the_window_mode_a_fractional_position_is_its_device_pixel() {
        assert_eq!(windowed_desk().pointer(0, 10.5, 20.5), Some((0, 21, 381)));
    }

    #[test]
    fn in_the_window_mode_a_drag_onto_the_tab_gone_stops_at_the_lgs_edge() {
        let mut desk = windowed_desk();
        desk.view_gone(0);
        assert_eq!(desk.pointer(1, -100.0, 183.0), Some((1, 3600, 183)));
    }

    // ---- the tab's window changed (item 6) ---------------------------------

    /// The page's room for a view: `stageEl`'s rectangle from the viewport's
    /// corner, in CSS px on the screens.
    fn room(left: f64, top: f64, width: f64, height: f64) -> Rect {
        rect(left, top, width, height)
    }

    fn fitted(desk: &mut Desk, view: usize, r: Rect) -> Option<(i32, i32, u32, u32)> {
        desk.view_measured(view, &r)
            .unwrap_or_else(|e| panic!("{r:?} is an answer, not a refusal: {e}"))
    }

    fn refused_room(desk: &mut Desk, view: usize, r: Rect) -> String {
        match desk.view_measured(view, &r) {
            Ok(answer) => panic!("{r:?} is refused, not answered {answer:?}"),
            Err(e) => e,
        }
    }

    /// Back at its size and place at login, the window gives the login's
    /// view exactly, so the page's box is what item 5 made it.
    #[test]
    fn the_logins_room_gives_the_logins_view_and_its_pointer() {
        let mut desk = windowed_desk();
        assert_eq!(
            fitted(&mut desk, 0, room(0.0, 170.0, 1800.0, 999.0)),
            Some((0, 170, 1800, 999))
        );
        for ((view, x, y), expected) in [
            ((0, 1900.0, 100.0), (1, 3700, 270)),
            ((1, -100.0, 183.0), (0, 3400, 366)),
            ((1, -100.0, 100.0), (1, 3600, 100)),
            ((0, 10.5, 20.5), (0, 21, 381)),
        ] {
            assert_eq!(
                desk.pointer(view, x, y),
                Some(expected),
                "({view}, {x}, {y})"
            );
        }
        desk.view_gone(0);
        assert_eq!(desk.pointer(1, -100.0, 183.0), Some((1, 3600, 183)));
    }

    /// Spike 2's window, (22, 61) and 1200x1086: its room is two thirds as
    /// wide as the login's, so the view is 1200x666, centred with 144 CSS px
    /// of black above it, and its pointer space 2400x1332 is mapped onto the
    /// whole of its part, as core's `Viewport` maps a window stretched while
    /// a resize waits.
    #[test]
    fn a_smaller_window_shows_the_monitor_scaled_into_it_and_maps_through_it() {
        let mut desk = windowed_desk();
        assert_eq!(
            fitted(&mut desk, 0, room(22.0, 192.0, 1200.0, 955.0)),
            Some((22, 336, 1200, 666))
        );
        assert_eq!(
            desk.pointer(0, 600.0, 333.0),
            Some((0, 1800, 1339)),
            "the view's centre is the monitor's"
        );
        assert_eq!(
            desk.pointer(0, 1199.5, 665.5),
            Some((0, 3598, 2336)),
            "the last CSS px is a pixel short, the Viewport rounding to zero"
        );
        assert_eq!(
            desk.pointer(1, -100.0, 400.0),
            Some((1, 3600, 400)),
            "the view no longer reaches the external display: held at its edge"
        );
        assert_eq!(
            desk.pointer(0, 1250.0, 300.0),
            Some((0, 3599, 1240)),
            "past the view, over no view: held at the tab's monitor's edge"
        );
    }

    /// 40 CSS px more of Chrome above the page, an infobar: the room is
    /// shorter than the view's proportions, so the view is 1727 wide with
    /// black at its sides.
    #[test]
    fn a_shorter_window_puts_black_at_the_views_sides() {
        let mut desk = windowed_desk();
        assert_eq!(
            fitted(&mut desk, 0, room(0.0, 210.0, 1800.0, 959.0)),
            Some((36, 210, 1727, 959))
        );
        assert_eq!(desk.pointer(0, 863.5, 479.5), Some((0, 1800, 1339)));
        assert_eq!(
            desk.pointer(1, -50.0, 400.0),
            Some((0, 3572, 735)),
            "a drag from the external display past the bar onto the view"
        );
        assert_eq!(
            desk.pointer(1, -1.0, 400.0),
            Some((1, 3600, 400)),
            "a bar is no view"
        );
        assert_eq!(desk.pointer(0, 1800.0, 100.0), Some((1, 3636, 310)));
    }

    /// The tab maximised on the external display, whose view is not even: the fit rounds
    /// the 719.5 its proportions give down.
    #[test]
    fn on_the_lg_the_odd_side_rounds_down() {
        let mut desk = Desk::new(&windowed_on_lg()).expect("the two-display setup");
        desk.set_parts(vec![part(3600, 122, 3840, 1439), part(0, 0, 3600, 2260)]);
        assert_eq!(
            fitted(&mut desk, 0, room(2000.0, 200.0, 1920.0, 1000.0)),
            Some((2000, 340, 1920, 719))
        );
        assert_eq!(desk.pointer(0, 960.0, 359.5), Some((0, 5520, 840)));
    }

    /// A small window is something a user does, not a measurement gone
    /// wrong: a room under 200 CSS px either way is answered no view, and
    /// the view is gone until a room it fits is measured. It is the room
    /// that is held to 200, since the view becomes its room once a change
    /// lands (item 7); meanwhile the part fitted into it may be smaller, as
    /// the login's is in a room 300 wide.
    #[test]
    fn a_room_under_200_css_px_gives_no_view() {
        // floor(300 * 999 / 1800) is 166, centred in 955.
        assert_eq!(
            fitted(&mut windowed_desk(), 0, room(0.0, 192.0, 300.0, 955.0)),
            Some((0, 586, 300, 166))
        );
        for small in [
            room(0.0, 192.0, 199.0, 955.0),
            room(0.0, 192.0, 1800.0, 150.0),
        ] {
            let mut desk = windowed_desk();
            assert_eq!(fitted(&mut desk, 0, small), None, "{small:?}");
            assert_eq!(desk.pointer(0, 100.0, 100.0), None, "{small:?}: gone");
            assert_eq!(
                desk.pointer(1, -100.0, 400.0),
                Some((1, 3600, 400)),
                "{small:?}: no target"
            );
            assert_eq!(
                fitted(&mut desk, 0, room(22.0, 192.0, 1200.0, 955.0)),
                Some((22, 336, 1200, 666))
            );
            assert_eq!(
                desk.pointer(0, 600.0, 333.0),
                Some((0, 1800, 1339)),
                "{small:?}: a target again"
            );
        }
    }

    /// A room of 200 CSS px either way is a view, as 200 is to the
    /// constructor, and one of 199 is none; the view fitted into it may be
    /// smaller, since it is the room the view becomes. The two-display setup's views
    /// are wider than high, so a room 360 wide fits the login's part 199
    /// high, and a narrow tab, 500x1130, fits it 452 high in a room 200
    /// wide.
    #[test]
    fn a_room_of_exactly_200_css_px_is_a_view_and_of_199_is_none() {
        // floor(361 * 999 / 1800) is 200, floor(360 * 999 / 1800) 199.
        assert_eq!(
            fitted(&mut windowed_desk(), 0, room(0.0, 192.0, 361.0, 955.0)),
            Some((0, 569, 361, 200))
        );
        assert_eq!(
            fitted(&mut windowed_desk(), 0, room(0.0, 192.0, 360.0, 955.0)),
            Some((0, 570, 360, 199))
        );
        // floor(200 * 1800 / 999) is 360.
        assert_eq!(
            fitted(&mut windowed_desk(), 0, room(0.0, 192.0, 1800.0, 200.0)),
            Some((720, 192, 360, 200))
        );
        assert_eq!(
            fitted(&mut windowed_desk(), 0, room(0.0, 192.0, 1800.0, 199.0)),
            None
        );
        let narrow = || Desk::new(&this_desk(rect(0.0, 39.0, 500.0, 1130.0))).expect("narrow");
        // A room 200 wide gives floor(200 * 1130 / 500), 452, of height.
        assert_eq!(
            fitted(&mut narrow(), 0, room(0.0, 192.0, 200.0, 955.0)),
            Some((0, 443, 200, 452))
        );
        assert_eq!(
            fitted(&mut narrow(), 0, room(0.0, 192.0, 199.0, 955.0)),
            None
        );
    }

    /// A stage not laid out measures 0x0; the stage is never hidden while
    /// the session shows, so this is the too-small answer, not a refusal.
    /// The floor comes before the refusals, so wherever a room too small
    /// lies, off its view's screen (the tab on the external display, the room at the
    /// laptop's corner) or over another view, it is that answer too, as
    /// the page's order has it: the room under 200 CSS px before a refusal
    /// from the Desk.
    #[test]
    fn a_room_of_nothing_gives_no_view_rather_than_a_refusal() {
        let mut desk = windowed_desk();
        assert_eq!(fitted(&mut desk, 0, room(0.0, 0.0, 0.0, 0.0)), None);

        for small in [room(0.0, 0.0, 0.0, 0.0), room(0.0, 0.0, 150.0, 30.0)] {
            let mut desk = Desk::new(&windowed_on_lg()).expect("the two-display setup");
            assert_eq!(
                fitted(&mut desk, 0, small),
                None,
                "{small:?}: off its screen"
            );
        }

        let mut desk = Desk::new(&side_by_side()).expect("two views side by side");
        let small = room(800.0, 0.0, 150.0, 150.0);
        assert_eq!(fitted(&mut desk, 0, small), None, "over view 1");
    }

    #[test]
    fn a_room_no_longer_inside_its_screen_is_refused_and_gone() {
        let mut desk = windowed_desk();
        let err = refused_room(&mut desk, 0, room(1000.0, 170.0, 1200.0, 900.0));
        assert!(err.starts_with("Desk.view_measured: "), "{err}");
        assert!(err.contains("inside"), "{err}");
        assert_eq!(desk.pointer(0, 100.0, 100.0), None, "gone");
        assert_eq!(desk.pointer(1, -100.0, 400.0), Some((1, 3600, 400)));
    }

    #[test]
    fn a_room_that_is_not_whole_css_px_is_refused_naming_its_key() {
        for (r, key) in [
            (room(22.0, 192.0, 1200.5, 955.0), "`room.width`"),
            (room(22.0, 192.0, 1200.0, -1.0), "`room.height`"),
            (room(f64::NAN, 192.0, 1200.0, 955.0), "`room.left`"),
            (room(22.0, f64::INFINITY, 1200.0, 955.0), "`room.top`"),
        ] {
            let mut desk = windowed_desk();
            let err = refused_room(&mut desk, 0, r);
            assert!(err.starts_with("Desk.view_measured: "), "{err}");
            assert!(err.contains(key), "{key}: {err}");
            assert_eq!(desk.pointer(0, 100.0, 100.0), None, "{key}: gone");
        }
    }

    /// A room at the far edge of the positions a screen can have: centred in
    /// it, the view would start past `i32`, which no view can, so it is
    /// refused rather than wrapped onto the other end of the desk.
    #[test]
    fn a_view_fitted_past_what_a_position_holds_is_refused() {
        let edge = f64::from(i32::MAX);
        let mut desk = Desk::new(&DeskRequest {
            displays: vec![DisplayRequest {
                screen: rect(edge - 1000.0, 0.0, 5000.0, 5000.0),
                view: rect(edge - 1000.0, 0.0, 1000.0, 1000.0),
                ratio: 1.0,
            }],
            primary: 0.0,
            match_density: true,
        })
        .expect("one screen at the edge");
        let err = refused_room(&mut desk, 0, room(edge - 500.0, 0.0, 4000.0, 1000.0));
        assert!(err.starts_with("Desk.view_measured: "), "{err}");
        assert!(err.contains("32 bits"), "{err}");
    }

    /// As for every method: a view that is not one is refused, naming
    /// `view`, and nothing about the desk changes.
    #[test]
    fn a_view_that_is_no_view_is_refused_and_changes_nothing() {
        let mut desk = windowed_desk();
        let (windows, measured) = (desk.windows.clone(), desk.measured.clone());
        let err = refused_room(&mut desk, 2, room(0.0, 170.0, 1800.0, 999.0));
        assert!(err.starts_with("Desk.view_measured: `view`"), "{err}");
        assert!(err.contains("2 views"), "{err}");
        assert_eq!((desk.windows, desk.measured), (windows, measured));
    }

    /// Two displays on one mirrored screen, each view half of it.
    fn side_by_side() -> DeskRequest {
        let screen = rect(0.0, 0.0, 1800.0, 1169.0);
        DeskRequest {
            displays: vec![
                DisplayRequest {
                    screen,
                    view: rect(0.0, 0.0, 900.0, 1169.0),
                    ratio: 1.0,
                },
                DisplayRequest {
                    screen,
                    view: rect(900.0, 0.0, 900.0, 1169.0),
                    ratio: 1.0,
                },
            ],
            primary: 0.0,
            match_density: true,
        }
    }

    /// On a mirrored screen, a room of the whole screen lies across the
    /// other view.
    #[test]
    fn a_room_across_another_view_is_refused_and_gone() {
        let mut desk = Desk::new(&side_by_side()).expect("two views side by side");
        desk.set_parts(vec![part(0, 0, 900, 1169), part(900, 0, 900, 1169)]);
        let err = refused_room(&mut desk, 0, room(0.0, 0.0, 1800.0, 1169.0));
        assert!(err.starts_with("Desk.view_measured: "), "{err}");
        assert!(err.contains("overlap"), "{err}");
        assert_eq!(desk.pointer(0, 100.0, 100.0), None, "gone");
    }

    /// It is the room that must lie inside the view's screen, as a view
    /// must at login, since the view becomes it once the change lands (item
    /// 7): a room hanging below the laptop's screen is refused, though the
    /// view fitted into it would lie inside.
    #[test]
    fn a_room_off_its_screen_is_refused_whatever_its_fit() {
        let mut desk = windowed_desk();
        // The fit would be (0, 372, 1000, 555), inside the screen.
        let err = refused_room(&mut desk, 0, room(0.0, 100.0, 1000.0, 1100.0));
        assert!(err.contains("the room (0, 100) 1000x1100"), "{err}");
        assert!(err.contains("inside"), "{err}");
        assert_eq!(desk.pointer(0, 100.0, 100.0), None, "gone");
    }

    /// And the room that must be clear of the other views: one reaching
    /// over the other view on a mirrored screen is refused, though the view
    /// fitted into it would stop short of it.
    #[test]
    fn a_room_over_another_view_is_refused_whatever_its_fit() {
        let mut desk = Desk::new(&side_by_side()).expect("two views side by side");
        desk.set_parts(vec![part(0, 0, 900, 1169), part(900, 0, 900, 1169)]);
        // The fit would be (269, 0, 461, 600), clear of view 1.
        let err = refused_room(&mut desk, 0, room(0.0, 0.0, 1000.0, 600.0));
        assert!(err.contains("the room (0, 0) 1000x600"), "{err}");
        assert!(err.contains("overlaps view 1"), "{err}");
        assert_eq!(desk.pointer(0, 100.0, 100.0), None, "gone");
    }

    /// A gone view's place for the pointer is (0, 0) and no size, which a
    /// room across the origin would overlap: the other views are held
    /// where the Desk last placed them instead.
    #[test]
    fn a_view_gone_elsewhere_is_no_overlap_where_its_empty_place_is() {
        let mut desk = Desk::new(&DeskRequest {
            displays: vec![
                DisplayRequest {
                    screen: rect(-900.0, -100.0, 1800.0, 1169.0),
                    view: rect(-900.0, -100.0, 1800.0, 1169.0),
                    ratio: 1.0,
                },
                DisplayRequest {
                    screen: rect(900.0, -100.0, 3840.0, 1600.0),
                    view: rect(900.0, -100.0, 3840.0, 1600.0),
                    ratio: 1.0,
                },
            ],
            primary: 0.0,
            match_density: true,
        })
        .expect("a desk across the origin");
        desk.view_gone(1);
        assert_eq!(
            fitted(&mut desk, 0, room(-900.0, -100.0, 1800.0, 1169.0)),
            Some((-900, -100, 1800, 1169))
        );
    }

    /// The layout was sent at login and stays (decision 2), and the cursor
    /// follows the ratio the monitor was asked at, which a stretch does not
    /// change.
    #[test]
    fn a_stretch_changes_neither_the_layout_nor_the_cursor() {
        let mut desk = windowed_desk();
        update(&mut desk, 6, 64);
        let cursor = |desk: &mut Desk| desk.cursor(0, 6).map(|c| (c.key, c.width, c.height));
        let (monitors, before) = (desk.monitors(), cursor(&mut desk));
        for r in [
            room(22.0, 192.0, 1200.0, 955.0),
            room(0.0, 192.0, 199.0, 955.0),
            room(1000.0, 170.0, 1200.0, 900.0),
            room(0.0, 210.0, 1800.0, 959.0),
        ] {
            let _ = desk.view_measured(0, &r);
            assert_eq!(desk.monitors(), monitors, "{r:?}");
            assert_eq!(cursor(&mut desk), before, "{r:?}");
        }
        let _ = desk.view_measured(2, &room(0.0, 170.0, 1800.0, 999.0));
        assert_eq!(desk.monitors(), monitors);
    }

    /// What item 7's `follow` places the monitors by, kept from the start:
    /// the primary and the density the page gave, and each view's room, the
    /// view at login until `view_measured` places it in another. A room that
    /// places no view is not kept, since the view is gone until one does.
    #[test]
    fn the_desk_keeps_its_primary_its_density_and_each_views_room() {
        let mut desk = windowed_desk();
        assert_eq!((desk.primary, desk.match_density), (0, true));
        assert_eq!(desk.rooms, [(0, 170, 1800, 999), (1800, 0, 3840, 1600)]);

        fitted(&mut desk, 0, room(22.0, 192.0, 1200.0, 955.0)).expect("a view");
        assert_eq!(desk.rooms, [(22, 192, 1200, 955), (1800, 0, 3840, 1600)]);

        assert_eq!(fitted(&mut desk, 0, room(0.0, 192.0, 199.0, 955.0)), None);
        refused_room(&mut desk, 0, room(1000.0, 170.0, 1200.0, 900.0));
        refused_room(&mut desk, 0, room(22.0, 192.0, 1200.5, 955.0));
        assert_eq!(desk.rooms[0], (22, 192, 1200, 955), "the last room placed");

        let desk = Desk::new(&density_off(windowed_on_lg())).expect("the two-display setup");
        assert!(!desk.match_density);
        assert_eq!(desk.rooms[0], (1800, 161, 3840, 1439));
        let mut lg = with_the_bar();
        lg.primary = 1.0;
        assert_eq!(Desk::new(&lg).expect("the two-display setup").primary, 1);
    }

    /// `view_back` restores where the Desk last placed the view, which after
    /// a stretch is the stretched view.
    #[test]
    fn a_stretched_view_gone_and_back_is_the_stretched_view() {
        let mut desk = windowed_desk();
        fitted(&mut desk, 0, room(22.0, 192.0, 1200.0, 955.0)).expect("a view");
        desk.view_gone(0);
        assert_eq!(desk.pointer(0, 600.0, 333.0), None);
        desk.view_back(0);
        assert_eq!(desk.pointer(0, 600.0, 333.0), Some((0, 1800, 1339)));
    }

    fn a_room() -> impl Strategy<Value = Rect> {
        let near = |lo: i32, hi: i32| (lo..hi).prop_map(f64::from);
        let any_rect = (any::<f64>(), any::<f64>(), any::<f64>(), any::<f64>())
            .prop_map(|(l, t, w, h)| rect(l, t, w, h));
        let on_this_desk = (
            near(-200, 6000),
            near(-200, 1800),
            near(0, 4500),
            near(0, 1800),
        )
            .prop_map(|(l, t, w, h)| rect(l, t, w, h));
        prop_oneof![on_this_desk, any_rect]
    }

    proptest! {
        /// Whatever the page measures, `view_measured` answers without a
        /// panic, and a view it answers is the part the view shows scaled
        /// into the room: inside it, across it one way, proportions kept to
        /// within a CSS px, centred on its own part. The layout never
        /// changes. The parts are the login's, so their proportions are the
        /// login views'.
        #[test]
        fn a_room_gives_the_part_scaled_into_it_or_no_view(
            view in prop_oneof![0usize..3, Just(usize::MAX)],
            r in a_room(),
        ) {
            let mut desk = windowed_desk();
            let parts = [(0, 340, 3600, 1998), (3600, 0, 3840, 1600)];
            let login = [(1800_i64, 999_i64), (3840, 1600)];
            let monitors = desk.monitors();
            let (windows, measured) = (desk.windows.clone(), desk.measured.clone());
            let answer = desk.view_measured(view, &r);
            prop_assert_eq!(desk.monitors(), monitors);
            if view >= 2 {
                prop_assert!(answer.is_err());
                prop_assert_eq!((&desk.windows, &desk.measured), (&windows, &measured));
                return Ok(());
            }
            let Ok(Some((left, top, width, height))) = answer else {
                prop_assert_eq!(desk.pointer(view, 1.0, 1.0), None, "gone");
                return Ok(());
            };
            let (rl, rt, rw, rh) = (r.left, r.top, r.width, r.height);
            let (l, t, w, h) = (f64::from(left), f64::from(top), f64::from(width), f64::from(height));
            prop_assert!(rl <= l && rt <= t && l + w <= rl + rw && t + h <= rt + rh, "inside");
            // The letterbox fills one side of the room exactly, in whole
            // pixels: an epsilon would hide a side a pixel short.
            #[expect(clippy::float_cmp, reason = "exact: the side the letterbox fills")]
            let fills_a_side = w == rw || h == rh;
            prop_assert!(fills_a_side, "across the room one way");
            let (w0, h0) = login[view];
            let skew = (i64::from(width) * h0 - i64::from(height) * w0).abs();
            prop_assert!(skew < w0.max(h0), "proportions, skewed by {skew}");
            let (x, y, pw, ph) = parts[view];
            let at = desk.pointer(view, w / 2.0, h / 2.0);
            let Some((to, px, py)) = at else {
                return Err(TestCaseError::fail(format!("the centre maps nowhere: {at:?}")));
            };
            prop_assert_eq!(to, view);
            prop_assert!((x..x + pw).contains(&i32::from(px)), "{px}");
            prop_assert!((y..y + ph).contains(&i32::from(py)), "{py}");
        }
    }

    // ---- the tab's monitor follows its window (item 7) ---------------------
    //
    // `docs/design/2026-09-29-use-all-screens-follow.md`, "The layout asked
    // for": the numbers are the design's, worked with item 6's Desk and held
    // here against this one.

    /// Spike 2's window as the layout its room asks for: the laptop's
    /// monitor the room's 1200 x 955 CSS px at 200%, and the external display against it,
    /// 384 device px above its top, twice the room's 192 CSS px.
    fn spike_2() -> Vec<MonitorRequest> {
        vec![
            monitor(0, 0, 2400, 1910, true, 200),
            monitor(2400, -384, 3840, 1600, false, 0),
        ]
    }

    fn spike_2_room() -> Rect {
        room(22.0, 192.0, 1200.0, 955.0)
    }

    fn login_room() -> Rect {
        room(0.0, 170.0, 1800.0, 999.0)
    }

    #[test]
    fn a_resized_window_asks_once_for_a_monitor_its_rooms_size() {
        let mut desk = windowed_desk();
        assert_eq!(desk.follow(0), None, "the login's rooms ask for its layout");
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        assert_eq!(desk.follow(0), Some(spike_2()));
        assert_eq!(desk.monitors(), spike_2(), "the layout last asked for");
        assert_eq!(
            honoured(&desk),
            [part(0, 384, 2400, 1910), part(2400, 0, 3840, 1600)],
            "spike 2's parts, from the union's corner"
        );
        assert_eq!(desk.follow(0), None, "asked for already");
    }

    /// A move changes where the monitors meet and no monitor's size, so it
    /// asks for nothing, and the layout keeps the external display where it was asked
    /// for: "A move alone asks for nothing".
    #[test]
    fn a_window_moved_without_changing_its_size_asks_for_nothing() {
        let mut desk = windowed_desk();
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        desk.follow(0).expect("spike 2's layout");
        desk.set_parts(honoured(&desk));
        fitted(&mut desk, 0, room(22.0, 212.0, 1200.0, 955.0)).expect("a view");
        assert_eq!(desk.follow(0), None);
        assert_eq!(desk.monitors(), spike_2());
    }

    /// The window 20 CSS px lower as the first change of its size: the
    /// sizes are spike 2's, and the external display goes 40 device px higher, where the
    /// placement puts it against a room lower down.
    #[test]
    fn a_first_change_places_the_lg_by_where_the_room_is() {
        let mut desk = windowed_desk();
        fitted(&mut desk, 0, room(22.0, 212.0, 1200.0, 955.0)).expect("a view");
        assert_eq!(
            desk.follow(0),
            Some(vec![
                monitor(0, 0, 2400, 1910, true, 200),
                monitor(2400, -424, 3840, 1600, false, 0),
            ])
        );
    }

    /// An infobar, 40 CSS px more of Chrome above the page: the view was
    /// letterboxed at (36, 210, 1727, 959) in item 6; its room asks for a
    /// monitor 80 device px shorter, and the external display 80 higher.
    #[test]
    fn a_shorter_room_asks_for_a_shorter_monitor() {
        let mut desk = windowed_desk();
        fitted(&mut desk, 0, room(0.0, 210.0, 1800.0, 959.0)).expect("a view");
        assert_eq!(
            desk.follow(0),
            Some(vec![
                monitor(0, 0, 3600, 1918, true, 200),
                monitor(3600, -420, 3840, 1600, false, 0),
            ])
        );
    }

    /// "Never an unchanged layout": a request the server has not answered,
    /// and then the window put back to the size served, asks for nothing,
    /// since the parts served have those sizes; and the unanswered layout is
    /// not asked for a second time.
    #[test]
    fn a_window_put_back_to_the_size_served_asks_for_nothing() {
        let mut desk = windowed_desk();
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        desk.follow(0).expect("spike 2's layout, never answered");
        fitted(&mut desk, 0, login_room()).expect("a view");
        assert_eq!(desk.follow(0), None, "the size served");
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        assert_eq!(desk.follow(0), None, "the size last asked for");
    }

    /// "Never an unchanged layout" is monitor by monitor: nothing is asked
    /// unless a monitor has another size than the same monitor in both the
    /// layout last asked for and the parts last served. Here the server kept
    /// the tab's monitor when asked for spike 2's and gave the external display's another
    /// height; with the window put back, the tab's monitor is the size
    /// served and the external display's the size asked, so asking again would only ask
    /// the external display for what the server already answered otherwise, and reset both
    /// monitors for it.
    #[test]
    fn each_monitor_as_asked_or_as_served_asks_for_nothing() {
        let mut desk = windowed_desk();
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        desk.follow(0).expect("spike 2's layout");
        desk.set_parts(vec![part(0, 340, 3600, 1998), part(3600, 0, 3840, 1500)]);
        fitted(&mut desk, 0, login_room()).expect("a view");
        assert_eq!(desk.follow(0), None);
        assert_eq!(desk.monitors(), spike_2(), "the layout last asked for");
    }

    /// "All of them served": a server that left a monitor out is running no
    /// layout to put the window back to, so the tab's monitor at the size
    /// served still asks, and the external display's is asked for with it.
    #[test]
    fn a_monitor_the_server_left_out_leaves_no_size_served_to_go_back_to() {
        // Left out as `onResize` says it, and as a list that stops short.
        for parts in [
            vec![part(0, 0, 3600, 1998), None],
            vec![part(0, 0, 3600, 1998)],
        ] {
            let mut desk = windowed_desk();
            fitted(&mut desk, 0, spike_2_room()).expect("a view");
            desk.follow(0).expect("spike 2's layout");
            desk.set_parts(parts.clone());
            fitted(&mut desk, 0, login_room()).expect("a view");
            assert_eq!(
                desk.follow(0),
                Some(vec![
                    monitor(0, 0, 3600, 1998, true, 200),
                    monitor(3600, -340, 3840, 1600, false, 0),
                ]),
                "{parts:?}"
            );
        }
    }

    /// A tab the server served no monitor is not taken for one as asked:
    /// its window changed, and it asks, the external display's served part
    /// notwithstanding.
    #[test]
    fn a_tab_the_server_did_not_serve_still_asks() {
        let mut desk = windowed_desk();
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        desk.follow(0).expect("spike 2's layout");
        desk.set_parts(vec![None, part(2400, 0, 3840, 1600)]);
        fitted(&mut desk, 0, room(0.0, 210.0, 1800.0, 959.0)).expect("a view");
        assert_eq!(
            desk.follow(0),
            Some(vec![
                monitor(0, 0, 3600, 1918, true, 200),
                monitor(3600, -420, 3840, 1600, false, 0),
            ])
        );
    }

    /// "A move alone asks for nothing" whatever became of the request: left
    /// unanswered, or answered with the external display at another size, the monitors are
    /// the sizes asked for, and a move changes only where they meet.
    #[test]
    fn a_move_after_a_request_asks_for_nothing_whatever_its_answer() {
        let moved = room(22.0, 212.0, 1200.0, 955.0);

        let mut desk = windowed_desk();
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        desk.follow(0).expect("spike 2's layout, never answered");
        fitted(&mut desk, 0, moved).expect("a view");
        assert_eq!(desk.follow(0), None, "unanswered");

        let mut desk = windowed_desk();
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        desk.follow(0).expect("spike 2's layout");
        desk.set_parts(vec![part(0, 384, 2400, 1910), part(2400, 0, 3840, 1500)]);
        fitted(&mut desk, 0, moved).expect("a view");
        assert_eq!(
            desk.follow(0),
            None,
            "the external display served at another size"
        );
        assert_eq!(desk.monitors(), spike_2());
    }

    /// Maximised again once spike 2's layout was served: the login's layout
    /// is asked for again, the external display where it was at login.
    #[test]
    fn maximised_again_after_a_change_asks_for_the_logins_layout() {
        let mut desk = windowed_desk();
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        desk.follow(0).expect("spike 2's layout");
        desk.set_parts(honoured(&desk));
        fitted(&mut desk, 0, login_room()).expect("a view");
        assert_eq!(
            desk.follow(0),
            Some(vec![
                monitor(0, 0, 3600, 1998, true, 200),
                monitor(3600, -340, 3840, 1600, false, 0),
            ])
        );
    }

    /// A tab that is gone asks for nothing, whether taken away by the page
    /// or by a room it did not fit; the companion gone is no reason not to
    /// ask, since it comes back only where it was measured, which is its
    /// room.
    #[test]
    fn the_tab_gone_asks_for_nothing_and_the_companion_gone_changes_nothing() {
        let mut desk = windowed_desk();
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        desk.view_gone(0);
        assert_eq!(desk.follow(0), None);
        desk.view_back(0);
        desk.view_gone(1);
        assert_eq!(desk.follow(0), Some(spike_2()));

        let mut desk = windowed_desk();
        assert_eq!(fitted(&mut desk, 0, room(0.0, 192.0, 199.0, 955.0)), None);
        assert_eq!(desk.follow(0), None, "too small");
        refused_room(&mut desk, 0, room(1000.0, 170.0, 1200.0, 900.0));
        assert_eq!(desk.follow(0), None, "refused");
        assert_eq!(desk.follow(2), None, "no such view");
        assert_eq!(
            desk.monitors(),
            Desk::new(&windowed()).expect("x").monitors()
        );
    }

    /// The tab maximised on the external display and made smaller: its monitor is the
    /// room's CSS px, and the laptop's stays left of it, placed against
    /// the tab's left edge.
    #[test]
    fn with_the_tab_on_the_lg_made_smaller_the_laptop_stays_left_of_it() {
        let mut desk = Desk::new(&windowed_on_lg()).expect("the two-display setup");
        desk.set_parts(vec![part(3600, 122, 3840, 1439), part(0, 0, 3600, 2260)]);
        fitted(&mut desk, 0, room(2000.0, 200.0, 1920.0, 1000.0)).expect("a view");
        assert_eq!(
            desk.follow(0),
            Some(vec![
                monitor(0, 0, 1920, 1000, true, 0),
                monitor(-3600, -161, 3600, 2260, false, 200),
            ])
        );
    }

    /// MS-RDPEDISP 2.2.2.2.1: a width "MUST NOT be an odd value". With
    /// density off a room 1201 CSS px wide asks for 1200, and the external display is
    /// placed against the narrowed edge, touching it.
    #[test]
    fn with_density_off_an_odd_room_asks_for_an_even_monitor_the_lg_touches() {
        let mut desk = Desk::new(&density_off(windowed())).expect("the two-display setup");
        fitted(&mut desk, 0, room(22.0, 192.0, 1201.0, 955.0)).expect("a view");
        assert_eq!(
            desk.follow(0),
            Some(vec![
                monitor(0, 0, 1200, 955, true, 0),
                monitor(1200, -192, 3840, 1600, false, 0),
            ])
        );
    }

    /// "Every width even" holds at login too: a view an odd number of CSS
    /// px wide at a ratio of 1 logs in with a monitor a pixel narrower, so
    /// the window left at its size asks for nothing. A login of 1201 would
    /// have its first placement ask for 1200, and grd reset both monitors
    /// for a width's parity.
    #[test]
    fn a_login_view_an_odd_number_of_css_px_wide_asks_for_an_even_monitor() {
        let mut request = density_off(windowed());
        request.displays[0].view = rect(22.0, 192.0, 1201.0, 955.0);
        let mut desk = Desk::new(&request).expect("the two-display setup");
        assert_eq!(
            desk.monitors(),
            [
                monitor(0, 0, 1200, 955, true, 0),
                monitor(1200, -192, 3840, 1600, false, 0),
            ]
        );
        assert_eq!(desk.follow(0), None, "the login's room");
    }

    /// The tab on the external display, where the ratio is 1 at any density: its monitor
    /// is a pixel narrower, and the laptop's stays at -3600, placed against
    /// the tab's left edge, which the rounding does not move.
    #[test]
    fn on_the_lg_a_login_view_an_odd_number_of_css_px_wide_asks_for_an_even_monitor() {
        let mut request = windowed_on_lg();
        request.displays[0].view = rect(2000.0, 200.0, 1921.0, 1000.0);
        let mut desk = Desk::new(&request).expect("the two-display setup");
        assert_eq!(
            desk.monitors(),
            [
                monitor(0, 0, 1920, 1000, true, 0),
                monitor(-3600, -161, 3600, 2260, false, 200),
            ]
        );
        assert_eq!(desk.follow(0), None, "the login's room");
    }

    /// The primary the page gave at login is the primary of every layout
    /// asked for after it, as MS-RDPEDISP 2.2.2.2.1 and grd both want one at
    /// (0, 0): with the external display the primary, the tab's smaller monitor is placed
    /// left of it, 83 px down, where its room's top is on the external display's pixels.
    #[test]
    fn a_layout_asked_keeps_the_logins_primary() {
        let mut request = with_the_bar();
        request.primary = 1.0;
        let mut desk = Desk::new(&request).expect("either display may be the primary");
        assert_eq!(
            desk.monitors(),
            [
                monitor(-3600, 83, 3600, 2172, false, 200),
                monitor(0, 0, 3840, 1600, true, 0),
            ]
        );
        fitted(&mut desk, 0, room(0.0, 83.0, 1200.0, 955.0)).expect("a view");
        assert_eq!(
            desk.follow(0),
            Some(vec![
                monitor(-2400, 83, 2400, 1910, false, 200),
                monitor(0, 0, 3840, 1600, true, 0),
            ])
        );
    }

    /// Rooms whose layout MS-RDPBCGR 2.2.1.3.6 forbids ask for nothing, and
    /// the layout last asked for stays. A room far down a very tall screen
    /// puts the monitor beside it 26,000 px above the tab's, a union 33,000
    /// tall.
    #[test]
    fn rooms_that_make_no_layout_ask_for_nothing() {
        let mut desk = Desk::new(&DeskRequest {
            displays: vec![
                DisplayRequest {
                    screen: rect(0.0, 0.0, 1000.0, 33_000.0),
                    view: rect(0.0, 0.0, 1000.0, 8000.0),
                    ratio: 1.0,
                },
                DisplayRequest {
                    screen: rect(1000.0, 0.0, 1000.0, 8000.0),
                    view: rect(1000.0, 0.0, 1000.0, 8000.0),
                    ratio: 1.0,
                },
            ],
            primary: 0.0,
            match_density: true,
        })
        .expect("a tall desk");
        let login = desk.monitors();
        fitted(&mut desk, 0, room(0.0, 26_000.0, 1000.0, 7000.0)).expect("a view");
        assert_eq!(desk.follow(0), None);
        assert_eq!(desk.monitors(), login);
    }

    /// `follow` is a method on the same Desk, never a new one, so the
    /// cursors and their keys stay: a data URL the page kept for a key is
    /// still the cursor for it.
    #[test]
    fn a_follow_keeps_every_cursor_and_its_key() {
        let mut desk = windowed_desk();
        update(&mut desk, 6, 64);
        let cursor =
            |desk: &mut Desk, view| desk.cursor(view, 6).map(|c| (c.key, c.width, c.height));
        let before = (cursor(&mut desk, 0), cursor(&mut desk, 1));
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        desk.follow(0).expect("spike 2's layout");
        assert_eq!((cursor(&mut desk, 0), cursor(&mut desk, 1)), before);
    }

    /// `monitors` as core's, to hold an answer to MS-RDPBCGR 2.2.1.3.6.
    fn cores(monitors: &[MonitorRequest]) -> Vec<remo_core::Monitor> {
        monitors
            .iter()
            .map(|m| remo_core::Monitor {
                left: m.left,
                top: m.top,
                width: m.width,
                height: m.height,
                primary: m.primary,
                scale: login_scale(m.scale),
            })
            .collect()
    }

    proptest! {
        /// Whatever the rooms and the parts, `follow` answers without a
        /// panic; a layout it answers is one MS-RDPBCGR 2.2.1.3.6 takes with
        /// every width even, as MS-RDPEDISP 2.2.2.2.1 asks, becomes the
        /// layout last asked for, and is not asked for twice. Nothing else
        /// changes the layout.
        #[test]
        fn whatever_follow_answers_is_a_layout_with_even_widths_asked_once(
            steps in prop::collection::vec((0usize..3, a_room()), 0..4),
            parts in parts_strategy(),
            gone in prop::collection::vec(any::<bool>(), 2),
            view in prop_oneof![0usize..3, Just(usize::MAX)],
            density in any::<bool>(),
            on_lg in any::<bool>(),
        ) {
            let request = if on_lg { windowed_on_lg() } else { windowed() };
            let request = if density { request } else { density_off(request) };
            let mut desk = Desk::new(&request).expect("the two-display setup");
            desk.set_parts(parts);
            for (v, r) in steps {
                let _ = desk.view_measured(v, &r);
            }
            for (i, &g) in gone.iter().enumerate() {
                if g {
                    desk.view_gone(i);
                }
            }
            let before = desk.monitors();
            match desk.follow(view) {
                None => prop_assert_eq!(desk.monitors(), before),
                Some(layout) => {
                    prop_assert!(layout.iter().all(|m| m.width % 2 == 0), "{layout:?}");
                    let checked = MonitorLayout::new(&cores(&layout));
                    prop_assert!(checked.is_ok(), "{layout:?}: {checked:?}");
                    prop_assert_eq!(desk.monitors(), layout);
                    prop_assert_eq!(desk.follow(view), None);
                }
            }
        }
    }

    /// The scaled line's question, the Desk's to answer: whether the view
    /// shows its part at another size than the part's own at the ratio its
    /// monitor was asked at. Not at login, where the view is what the part
    /// was asked for; yes in item 6's stretch into spike 2's room, where the
    /// view is 1200 x 666 and the part 1800 x 999 CSS px.
    #[test]
    fn a_view_is_scaled_while_it_shows_its_part_at_another_size() {
        let mut desk = windowed_desk();
        assert!(!desk.view_scaled(0), "the login's view");
        assert!(!desk.view_scaled(1), "the companion");
        assert_eq!(
            fitted(&mut desk, 0, spike_2_room()),
            Some((22, 336, 1200, 666))
        );
        assert!(desk.view_scaled(0));
        fitted(&mut desk, 0, login_room()).expect("a view");
        assert!(!desk.view_scaled(0), "back at the login's size");

        let mut desk = Desk::new(&density_off(windowed())).expect("the two-display setup");
        desk.set_parts(honoured(&desk));
        assert!(!desk.view_scaled(0), "a part in CSS px at a ratio of 1");
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        assert!(desk.view_scaled(0));

        let mut desk = Desk::new(&windowed_on_lg()).expect("the two-display setup");
        desk.set_parts(vec![part(3600, 122, 3840, 1439), part(0, 0, 3600, 2260)]);
        assert!(!desk.view_scaled(0) && !desk.view_scaled(1));
        fitted(&mut desk, 0, room(2000.0, 200.0, 1920.0, 1000.0)).expect("a view");
        assert!(desk.view_scaled(0), "(2000, 340, 1920, 719)");
    }

    /// A part the page is shown at its own size is not scaled, whatever the
    /// view was at login: a monitor core clamped to 8192 is all the server
    /// may give, and the part it served is shown as it is.
    #[test]
    fn a_view_the_size_of_its_part_is_not_scaled() {
        let big = |view: Rect| {
            let mut desk = Desk::new(&DeskRequest {
                displays: vec![DisplayRequest {
                    screen: rect(0.0, 0.0, 5000.0, 3000.0),
                    view,
                    ratio: 2.0,
                }],
                primary: 0.0,
                match_density: true,
            })
            .expect("a big screen");
            desk.set_parts(vec![part(0, 0, 8192, 4000)]);
            desk
        };
        assert!(!big(rect(0.0, 0.0, 4096.0, 2000.0)).view_scaled(0));
        assert!(
            big(rect(0.0, 0.0, 4200.0, 2000.0)).view_scaled(0),
            "4096 CSS px of part shown 4200 wide"
        );
    }

    /// Where the old picture goes in a view's store once the store is its
    /// new part: the Desk's fit of the old store's size into the part,
    /// proportions kept and centred, the stage's black around it. At spike
    /// 2's numbers the old 3600 x 1998 picture goes 289 px down the new
    /// 2400 x 1910 store, which in a box of 1200 x 955 CSS px is where the
    /// letterboxed view showed it, 144 CSS px down.
    #[test]
    fn an_old_picture_is_carried_into_the_new_part_where_the_view_showed_it() {
        let mut desk = windowed_desk();
        assert_eq!(
            desk.carry(0, 3600, 1998),
            Some((0, 0, 3600, 1998)),
            "a store its part's size is the whole store"
        );
        assert_eq!(
            fitted(&mut desk, 0, spike_2_room()),
            Some((22, 336, 1200, 666))
        );
        desk.follow(0).expect("spike 2's layout");
        desk.set_parts(honoured(&desk));
        assert_eq!(desk.carry(0, 3600, 1998), Some((0, 289, 2400, 1332)));
        assert_eq!(
            desk.carry(1, 3840, 1600),
            Some((0, 0, 3840, 1600)),
            "the companion's part keeps its size"
        );
        desk.view_gone(0);
        assert_eq!(
            desk.carry(0, 3600, 1998),
            Some((0, 289, 2400, 1332)),
            "a view taken away still draws"
        );
    }

    /// A store of 0 x 0 carries nothing, which is every store at login, and
    /// a view the server served no monitor has no store to carry into.
    #[test]
    fn nothing_is_carried_from_an_empty_store_or_into_no_part() {
        let mut desk = Desk::new(&windowed()).expect("the two-display setup");
        assert_eq!(desk.carry(0, 3600, 1998), None, "no parts yet");
        desk.set_parts(vec![None, part(3600, 0, 3840, 1600)]);
        assert_eq!(desk.carry(0, 3600, 1998), None, "not served");
        assert_eq!(desk.carry(1, 0, 0), None, "a store of 0 x 0");
        assert_eq!(desk.carry(1, 3840, 0), None);
        assert_eq!(desk.carry(1, 0, 1600), None);
        assert_eq!(desk.carry(2, 3840, 1600), None, "no such view");
    }

    proptest! {
        /// Whatever the sizes, a carried picture lies inside its part,
        /// reaches across it one way, and keeps its proportions to within a
        /// pixel.
        #[test]
        fn a_carried_picture_fits_its_part_with_its_proportions(
            width in 1u32..=u32::MAX,
            height in 1u32..=u32::MAX,
            pw in 1u16..=u16::MAX,
            ph in 1u16..=u16::MAX,
        ) {
            let mut desk = windowed_desk();
            desk.set_parts(vec![part(0, 0, pw, ph), None]);
            let at = desk.carry(0, width, height);
            let Some((left, top, w, h)) = at else {
                return Err(TestCaseError::fail("a part and a picture carry"));
            };
            let (pw, ph) = (u64::from(pw), u64::from(ph));
            let (l, t, w, h) = (u64::try_from(left).unwrap(), u64::try_from(top).unwrap(), u64::from(w), u64::from(h));
            prop_assert!(l + w <= pw && t + h <= ph, "{at:?} in {pw}x{ph}");
            prop_assert!(w == pw || h == ph, "{at:?} across {pw}x{ph}");
            let skew = (u128::from(w) * u128::from(height)).abs_diff(u128::from(h) * u128::from(width));
            prop_assert!(skew < u128::from(width.max(height)), "{at:?} skewed by {skew}");
        }
    }

    /// No part to show, a view that is gone, and no view at all are not
    /// scaled: there is nothing shown to say so of.
    #[test]
    fn a_view_with_no_part_or_gone_is_not_scaled() {
        let mut desk = Desk::new(&windowed()).expect("the two-display setup");
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        assert!(!desk.view_scaled(0), "no parts yet");
        desk.set_parts(vec![None, part(3600, 0, 3840, 1600)]);
        assert!(!desk.view_scaled(0), "not served");
        desk.set_parts(vec![part(0, 340, 3600, 1998), part(3600, 0, 3840, 1600)]);
        assert!(desk.view_scaled(0));
        desk.view_gone(0);
        assert!(!desk.view_scaled(0), "gone");
        desk.view_back(0);
        assert!(desk.view_scaled(0), "back");
        assert!(!desk.view_scaled(2), "no such view");
        assert!(!desk.view_scaled(usize::MAX), "no such view");
    }

    /// A part served at the width asked and another height is scaled too:
    /// the login's view, 1800 x 999 CSS px, shows a part of 3600 x 1800,
    /// which at 200% is 1800 x 900.
    #[test]
    fn a_part_served_at_another_height_is_scaled() {
        let mut desk = Desk::new(&windowed()).expect("the two-display setup");
        desk.set_parts(vec![part(0, 340, 3600, 1800), part(3600, 0, 3840, 1600)]);
        assert!(desk.view_scaled(0));
        assert!(!desk.view_scaled(1), "the companion's part is its size");
    }

    // ---- the view becomes its room once the change lands (item 7) ----------
    //
    // `view_measured` fits the part the view shows, so the stretch lasts only
    // while a change is pending: the design's "Meanwhile, item 6's stretch".

    /// Spike 2's room asked for and served: the Desk as the page has it once
    /// the answer's `onResize` has set the parts.
    fn followed_desk() -> Desk {
        let mut desk = windowed_desk();
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        assert_eq!(desk.follow(0), Some(spike_2()));
        desk.set_parts(honoured(&desk));
        desk
    }

    /// While the change is pending the view shows the old part stretched,
    /// item 6's (22, 336, 1200, 666); once the new part is served, the same
    /// room fits it exactly, and nothing is scaled.
    #[test]
    fn once_the_rooms_layout_is_served_the_view_fills_its_room() {
        let mut desk = windowed_desk();
        assert_eq!(
            fitted(&mut desk, 0, spike_2_room()),
            Some((22, 336, 1200, 666))
        );
        assert!(desk.view_scaled(0), "pending");
        let mut desk = followed_desk();
        assert_eq!(
            fitted(&mut desk, 0, spike_2_room()),
            Some((22, 192, 1200, 955))
        );
        assert!(!desk.view_scaled(0), "served");
    }

    /// Between `follow` and the `onResize` that answers it, the view still
    /// shows its old part, so a placement meanwhile (a second resize, an
    /// input event that measures the window again) fits that part, not the
    /// monitor just asked for. Fitted by the monitor, the old picture would
    /// be drawn squashed into a box of the new monitor's shape, with the
    /// pointer mapped through the squash.
    #[test]
    fn while_the_change_is_pending_the_view_is_fitted_by_the_part_it_shows() {
        let mut desk = windowed_desk();
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        assert_eq!(desk.follow(0), Some(spike_2()));
        assert_eq!(
            fitted(&mut desk, 0, spike_2_room()),
            Some((22, 336, 1200, 666)),
            "the login's part, stretched"
        );
        assert!(desk.view_scaled(0), "pending");
        assert_eq!(desk.pointer(0, 600.0, 333.0), Some((0, 1800, 1339)));
    }

    /// A server that keeps another size than the one asked, 2000 x 1600 for
    /// spike 2's 2400 x 1910: the view is fitted by the part it was served,
    /// scaled, and stays so, since `follow` does not ask again for the
    /// layout it asked for last.
    #[test]
    fn a_part_served_at_another_size_than_asked_is_what_the_view_is_fitted_by() {
        let mut desk = windowed_desk();
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        assert_eq!(desk.follow(0), Some(spike_2()));
        let kept = [
            MonitorArea {
                left: 0,
                top: 0,
                width: 2000,
                height: 1600,
                primary: true,
            },
            MonitorArea {
                left: 2400,
                top: -384,
                width: 3840,
                height: 1600,
                primary: false,
            },
        ];
        desk.set_parts(resize_parts(Some(&desk.monitors), &kept));
        // floor(955 * 2000 / 1600) is 1193, centred in 1200.
        assert_eq!(
            fitted(&mut desk, 0, spike_2_room()),
            Some((25, 192, 1193, 955))
        );
        assert!(desk.view_scaled(0));
        assert_eq!(desk.follow(0), None, "asked for already");
        assert_eq!(
            fitted(&mut desk, 0, spike_2_room()),
            Some((25, 192, 1193, 955)),
            "for good"
        );
    }

    /// The followed view is 2400 x 1910 pointer pixels over a part of the
    /// same size, 384 below the union's top; the external display's view, at screen x
    /// 1700, is over no view, the tab's now ending at 1222, so a drag from
    /// it is held at its own edge.
    #[test]
    fn the_pointer_maps_through_the_followed_view() {
        let mut desk = followed_desk();
        fitted(&mut desk, 0, spike_2_room()).expect("a view");
        assert_eq!(desk.pointer(0, 600.0, 477.5), Some((0, 1200, 1339)));
        assert_eq!(desk.pointer(0, 1199.5, 954.5), Some((0, 2399, 2293)));
        assert_eq!(desk.pointer(1, -100.0, 400.0), Some((1, 2400, 400)));
    }

    /// With no part of its own, the view is fitted by its monitor in the
    /// layout last asked for: before the first `onResize` (which the page's
    /// follower waits for, so this is the rule, not a path the page takes),
    /// and when the server served no monitor for it, as `onResize` says it
    /// or with a list that stops short. Not by the room the view was placed
    /// in last, which a second placement before any `follow` would take for
    /// the monitor: the go-live placement can come before the first
    /// `onResize`.
    #[test]
    fn a_view_with_no_part_is_fitted_by_the_monitor_last_asked_for() {
        let mut desk = Desk::new(&windowed()).expect("the two-display setup");
        for placement in ["first", "second"] {
            assert_eq!(
                fitted(&mut desk, 0, spike_2_room()),
                Some((22, 336, 1200, 666)),
                "the login's monitor, {placement} placement"
            );
        }
        assert_eq!(desk.follow(0), Some(spike_2()));
        assert_eq!(
            fitted(&mut desk, 0, spike_2_room()),
            Some((22, 192, 1200, 955)),
            "spike 2's monitor, before any onResize"
        );

        for parts in [vec![None, part(2400, 0, 3840, 1600)], Vec::new()] {
            let mut desk = followed_desk();
            desk.set_parts(parts.clone());
            assert_eq!(
                fitted(&mut desk, 0, spike_2_room()),
                Some((22, 192, 1200, 955)),
                "{parts:?}"
            );
        }
    }

    /// Density off, a room 1201 CSS px wide asks for 1200; served, the part
    /// is shown at its own size with a CSS px of the stage's black beside
    /// it, which is not scaled.
    #[test]
    fn with_density_off_the_odd_room_once_served_shows_its_part_unscaled() {
        let odd = room(22.0, 192.0, 1201.0, 955.0);
        let mut desk = Desk::new(&density_off(windowed())).expect("the two-display setup");
        desk.set_parts(honoured(&desk));
        fitted(&mut desk, 0, odd).expect("a view");
        assert_eq!(
            desk.follow(0),
            Some(vec![
                monitor(0, 0, 1200, 955, true, 0),
                monitor(1200, -192, 3840, 1600, false, 0),
            ])
        );
        desk.set_parts(honoured(&desk));
        assert_eq!(fitted(&mut desk, 0, odd), Some((22, 192, 1200, 955)));
        assert!(!desk.view_scaled(0));
    }

    /// A room core clamps: 4200 CSS px at a ratio of 2 is 8400 device px,
    /// past the 8192 a monitor may have, so 8192 x 4000 is all the server
    /// may give, and the view shows it at its own size, 4096 CSS px wide
    /// with black beside it, not scaled.
    #[test]
    fn a_room_core_clamps_shows_its_part_at_its_own_size() {
        let mut desk = Desk::new(&DeskRequest {
            displays: vec![DisplayRequest {
                screen: rect(0.0, 0.0, 5000.0, 3000.0),
                view: rect(0.0, 0.0, 2000.0, 1500.0),
                ratio: 2.0,
            }],
            primary: 0.0,
            match_density: true,
        })
        .expect("a big screen");
        let wide = room(0.0, 0.0, 4200.0, 2000.0);
        fitted(&mut desk, 0, wide).expect("a view");
        assert_eq!(
            desk.follow(0),
            Some(vec![monitor(0, 0, 8192, 4000, true, 200)])
        );
        desk.set_parts(honoured(&desk));
        assert_eq!(fitted(&mut desk, 0, wide), Some((52, 0, 4096, 2000)));
        assert!(!desk.view_scaled(0));
    }

    /// A part that fits the room with a side of 0: one far wider than high,
    /// 65535 x 1, which only a server gone wrong serves, or one of no width,
    /// which the page's `set_parts` takes. The view is still placed, not
    /// taken away as for a room too small: the room is what is held to 200
    /// CSS px, and a view taken away would take with it the request that
    /// gives it a monitor of the room's shape, which `follow` makes here.
    /// The page shows a box with no area until that lands, and a pointer
    /// event it still gets, under a capture, maps onto the part.
    #[test]
    fn a_part_that_fits_its_room_with_a_side_of_0_is_placed_and_asks_for_the_room() {
        for (shown, placed, pointed) in [
            // floor(1200 * 1 / 65535) is 0, centred in 955.
            ((65535, 1), (22, 669, 1200, 0), (0, 32767, 340)),
            ((0, 1998), (622, 192, 0, 955), (0, 0, 340)),
        ] {
            let mut desk = Desk::new(&windowed()).expect("the two-display setup");
            desk.set_parts(vec![
                part(0, 340, shown.0, shown.1),
                part(3600, 0, 3840, 1600),
            ]);
            assert_eq!(
                fitted(&mut desk, 0, spike_2_room()),
                Some(placed),
                "{shown:?}"
            );
            assert!(desk.view_scaled(0), "{shown:?}");
            assert_eq!(desk.pointer(0, 600.0, 0.0), Some(pointed), "{shown:?}");
            assert_eq!(desk.follow(0), Some(spike_2()), "{shown:?}");
        }
    }

    /// A room on `screen`, `(left, top, width, height)` in CSS px, with
    /// every side at least 200.
    fn a_room_on(screen: (i32, i32, u32, u32)) -> impl Strategy<Value = Rect> {
        let (left, top, width, height) = screen;
        (200..=width, 200..=height)
            .prop_flat_map(move |(w, h)| {
                let free = |side: u32, of: u32| i32::try_from(side - of).expect("a screen's side");
                (
                    left..=left + free(width, w),
                    top..=top + free(height, h),
                    Just(w),
                    Just(h),
                )
            })
            .prop_map(|(l, t, w, h)| rect(l.into(), t.into(), w.into(), h.into()))
    }

    proptest! {
        /// The view becomes its room once the change lands: after the
        /// layout a room asks for is served, the same room places the view
        /// within a CSS px of it, the one an odd width leaves at a ratio of
        /// 1, for rooms whose device sides lie in 200..=8192, which every
        /// room of these screens has at a ratio of 1 or 2. Before the
        /// change, every such room places a view at all, the old part
        /// fitted into it however small, since the room is what is held to
        /// 200 CSS px.
        #[test]
        fn once_its_layout_is_served_a_room_places_the_view_within_a_css_px_of_it(
            on_lg in any::<bool>(),
            density in any::<bool>(),
            on_laptop in a_room_on((0, 0, 1800, 1169)),
            on_the_lg in a_room_on((1800, 0, 3840, 1600)),
        ) {
            let (request, r) = if on_lg {
                (windowed_on_lg(), on_the_lg)
            } else {
                (windowed(), on_laptop)
            };
            let request = if density { request } else { density_off(request) };
            let mut desk = Desk::new(&request).expect("the two-display setup");
            let before = desk.view_measured(0, &r);
            prop_assert!(
                matches!(before, Ok(Some(_))),
                "a room of 200 CSS px or more places a view before any change: {r:?} placed \
                 {before:?}"
            );
            let _ = desk.follow(0);
            desk.set_parts(honoured(&desk));
            let placed = desk.view_measured(0, &r);
            let Ok(Some((left, top, width, height))) = placed else {
                return Err(TestCaseError::fail(format!("{r:?} placed {placed:?}")));
            };
            let near = |a: f64, b: f64| (a - b).abs() <= 1.0;
            prop_assert!(
                near(f64::from(left), r.left)
                    && near(f64::from(top), r.top)
                    && near(f64::from(width), r.width)
                    && near(f64::from(height), r.height),
                "{r:?} placed {placed:?}"
            );
        }
    }

    // ---- cursors -----------------------------------------------------------

    /// An image of `side` x `side` whose pixels say where they are, so a
    /// test can tell a resampled image from the one sent.
    fn image(side: u32) -> Vec<u8> {
        (0..side * side)
            .flat_map(|i| [(i % 251) as u8, (i / 251) as u8, 7, 255])
            .collect()
    }

    fn update(desk: &mut Desk, idx: u16, side: u32) {
        desk.pointer_update(idx, (0, 0), side, side, image(side))
            .expect("an image of the size it claims");
    }

    fn size(cursor: Option<&Cursor>) -> Option<(u32, u32)> {
        cursor.map(|c| (c.width, c.height))
    }

    /// Measured on 2026-09-25: grd's first pointer of a session was 32x32
    /// with the pointer on the 200% monitor. Shrunk by that monitor's 2 it
    /// was a 16 px speck; core takes it as drawn for the 100% one.
    #[test]
    fn a_sessions_first_32_pixel_pointer_is_not_a_speck_on_the_laptop() {
        let mut desk = served_desk();
        update(&mut desk, 0, 32);
        assert_eq!(size(desk.cursor(0, 0)), Some((32, 32)));
    }

    /// grd draws a pointer for the 200% monitor at 64x64: 32 CSS px on the
    /// laptop, and on the external display too, where it is not shrunk twice.
    #[test]
    fn a_64_pixel_pointer_is_32_css_px_on_both_screens() {
        let mut desk = served_desk();
        update(&mut desk, 1, 64);
        assert_eq!(size(desk.cursor(0, 1)), Some((32, 32)));
        assert_eq!(size(desk.cursor(1, 1)), Some((32, 32)));
    }

    /// With density off every monitor is asked for at 100%, so the server's
    /// pointer is drawn for a CSS px and shown as it came.
    #[test]
    fn with_density_off_a_pointer_is_shown_as_sent() {
        let mut request = with_the_bar();
        request.match_density = false;
        let mut desk = Desk::new(&request).expect("the two-display setup");
        update(&mut desk, 0, 32);
        assert_eq!(size(desk.cursor(0, 0)), Some((32, 32)));
        update(&mut desk, 1, 64);
        assert_eq!(size(desk.cursor(0, 1)), Some((64, 64)));
    }

    /// The cursor is core's: the image shrunk by `window_cursor` at the
    /// ratio `PointerCache::show` picks, hotspot and all.
    #[test]
    fn a_cursor_is_the_image_as_core_shrinks_it() {
        let mut desk = served_desk();
        desk.pointer_update(2, (10, 21), 64, 64, image(64))
            .expect("an image of the size it claims");
        let retina = PixelRatio::from_f64(2.0).expect("a ratio");
        let (rgba, width, height, hot) = retina.window_cursor(&image(64), 64, 64, (10, 21));
        let cursor = desk.cursor(0, 2).expect("a cursor");
        assert_eq!(
            (&cursor.rgba, cursor.width, cursor.height, cursor.hot),
            (&rgba, width, height, hot)
        );
        assert_eq!(hot, (5, 10));
    }

    /// `key` changes only when a cursor is made, so the page makes one data
    /// URL per key: once per view and ratio, and again for a new image.
    #[test]
    fn a_cursor_is_made_once_per_view_and_ratio() {
        let mut desk = served_desk();
        update(&mut desk, 3, 64);
        let key = |desk: &mut Desk, view| desk.cursor(view, 3).map(|c| c.key);
        let first = key(&mut desk, 0).expect("a cursor");
        assert_eq!(key(&mut desk, 0), Some(first), "made once");
        let other = key(&mut desk, 1).expect("a cursor on the external display");
        assert_ne!(other, first, "made for the other view");
        assert_eq!(key(&mut desk, 1), Some(other));

        update(&mut desk, 3, 64);
        let remade = key(&mut desk, 0).expect("a cursor");
        assert!(
            remade != first && remade != other,
            "a new image is a new cursor"
        );
    }

    #[test]
    fn a_pointer_never_sent_or_cleared_has_no_cursor() {
        let mut desk = served_desk();
        assert!(desk.cursor(0, 4).is_none());
        update(&mut desk, 4, 32);
        assert!(desk.cursor(1, 4).is_some());
        desk.clear_pointers();
        assert!(desk.cursor(0, 4).is_none());
        assert!(desk.cursor(1, 4).is_none());
        assert!(desk.cursor(2, 4).is_none(), "no such view");
    }

    /// A redirect clears the images, and the new session's first one comes
    /// under an index the old session used. The page keeps one data URL per
    /// key, so a key counted from the start again would show the old
    /// session's cursor for the new image.
    #[test]
    fn keys_go_on_counting_after_the_images_are_cleared() {
        let mut desk = served_desk();
        update(&mut desk, 0, 32);
        let before = desk.cursor(0, 0).expect("a cursor").key;
        desk.clear_pointers();
        update(&mut desk, 0, 32);
        let after = desk.cursor(0, 0).expect("a cursor").key;
        assert_ne!(after, before, "a key the page may hold a data URL for");
    }

    #[test]
    fn pixels_that_are_not_the_image_they_claim_are_refused() {
        let mut desk = served_desk();
        for (width, height, bytes) in [(32, 32, 32 * 32 * 4 - 1), (32, 32, 0), (0, 0, 0)] {
            let err = desk
                .pointer_update(5, (0, 0), width, height, vec![0; bytes])
                .expect_err("refused");
            assert!(err.contains("`rgba`"), "{err}");
        }
        assert!(desk.cursor(0, 5).is_none(), "and nothing kept");
    }

    // ---- what the page is handed -------------------------------------------

    /// `monitors()` goes to `connect` as its `monitors`, so each entry has
    /// the keys `options.rs` reads there, scale a percent.
    #[test]
    fn monitors_go_to_the_page_under_the_keys_connect_reads() {
        let desk = Desk::new(&with_the_bar()).expect("the two-display setup");
        let monitors = desk.monitors();
        assert_eq!(
            monitor_fields(&monitors[0]),
            [
                ("left", Number(0.0)),
                ("top", Number(0.0)),
                ("width", Number(3600.0)),
                ("height", Number(2172.0)),
                ("primary", Bool(true)),
                ("scale", Number(200.0)),
            ]
        );
        assert_eq!(
            monitor_fields(&monitors[1]),
            [
                ("left", Number(3600.0)),
                ("top", Number(-166.0)),
                ("width", Number(3840.0)),
                ("height", Number(1600.0)),
                ("primary", Bool(false)),
                ("scale", Number(0.0)),
            ]
        );
    }

    #[test]
    fn a_point_goes_to_the_page_as_its_view_and_desktop_pixel() {
        assert_eq!(
            point_fields((1, 3700, 183)),
            [
                ("view", Number(1.0)),
                ("x", Number(3700.0)),
                ("y", Number(183.0))
            ]
        );
    }

    /// The page sizes the view's box by it and makes the box's margins from
    /// it less the room's corner.
    #[test]
    fn a_view_measured_goes_to_the_page_as_its_rectangle_on_the_screens() {
        assert_eq!(
            rect_fields((22, 336, 1200, 666)),
            [
                ("left", Number(22.0)),
                ("top", Number(336.0)),
                ("width", Number(1200.0)),
                ("height", Number(666.0)),
            ]
        );
        assert_eq!(
            rect_fields((-3600, -122, 3600, 2260))[..2],
            [("left", Number(-3600.0)), ("top", Number(-122.0))]
        );
    }
}
