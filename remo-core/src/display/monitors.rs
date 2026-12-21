//! Multiple monitors: the remote layout the local displays ask for, and
//! which part of the server's desktop each window then draws.
//!
//! The local system places displays in window coordinates (points on macOS,
//! CSS pixels in a browser's `getScreenDetails()`), and each display has a
//! pixel ratio of its own: a Retina panel beside an ordinary external display
//! is 2 beside 1. The remote monitors are in device pixels, so a layout
//! copied from the window coordinates would leave the Retina monitor at half
//! its width with the external one overlapping it. Instead each display is
//! placed against a neighbour it touches, starting from the primary, so
//! displays that meet on the desk meet on the server too. Design:
//! `docs/design/2026-09-23-multi-monitor.md`.

use super::dpi::PixelRatio;
use crate::protocol::rdpedisp::{nearest_legal_size, MAX_DIMENSION, MIN_DIMENSION};
use crate::{Monitor, MonitorArea};

/// One local display as the client found it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalDisplay {
    /// Its bounds in window coordinates: x, y, width, height.
    pub bounds: (i32, i32, u32, u32),
    /// The bounds of the window on it that shows the monitor, which need not
    /// be the display's: below a laptop's notch a native full-screen window
    /// starts 39 points lower (measured 2026-09-24, "The notch" in the
    /// design), and for the browser's "Use all screens" it is the view, the
    /// canvas that shows the monitor, which in an ordinary window is below
    /// the browser's toolbar and may not reach the display's edges.
    pub window: (i32, i32, u32, u32),
    /// Device pixels per window coordinate on it, measured from a window
    /// placed there.
    pub ratio: PixelRatio,
}

impl LocalDisplay {
    fn right(&self) -> i64 {
        i64::from(self.bounds.0) + i64::from(self.bounds.2)
    }

    fn bottom(&self) -> i64 {
        i64::from(self.bounds.1) + i64::from(self.bounds.3)
    }

    /// Its window's size in the pixels the monitor is asked for: device
    /// pixels at its ratio with High-DPI, window coordinates without, and
    /// either way held to the sides a monitor may have (rdpedisp's
    /// `MIN_DIMENSION` and `MAX_DIMENSION`, one copy; audit 2026-10-22,
    /// REF-001), which is what the frontend then draws over the window
    /// rather than a connection the server ends.
    fn size(&self, high_dpi: bool) -> (u32, u32) {
        let (w, h) = (self.window.2, self.window.3);
        let axis = |v: u32| {
            let pixels = if high_dpi {
                u32::try_from(
                    self.ratio
                        .device_offset(i32::try_from(v).unwrap_or(i32::MAX)),
                )
                .unwrap_or(u32::MAX)
            } else {
                v
            };
            pixels.clamp(MIN_DIMENSION, MAX_DIMENSION)
        };
        (axis(w), axis(h))
    }
}

/// The monitors to ask the server for, one per display and in the same
/// order, with `displays[primary]` as the primary at (0, 0), every width
/// even, which is what MS-RDPEDISP 2.2.2.2.1 asks of a layout sent
/// mid-session: `Width` "MUST NOT be an odd value", and both sides "MUST be
/// greater than or equal to 200 pixels and less than or equal to 8192
/// pixels".
///
/// Each display is placed against one already placed that it shares an edge
/// with, beside it or above or below, and offset along that edge by the
/// distance between their windows' corners in the placed display's pixels.
/// The edges are the displays' own, which meet on the desk, and the monitors
/// are their windows, which below a notch do not reach the display's top: an
/// external display above a Mac laptop is flush against the monitor below it
/// rather than 39 points apart and so touching nothing. A display
/// that touches none of the others is put to the right of all of them rather
/// than guessed at. With `high_dpi` every monitor is its display's device
/// pixels at that display's own scale; without, window coordinates and no
/// scale. Either way each side is held to 200..=8192, the range
/// gnome-remote-desktop takes.
///
/// A display past 8192 device pixels on a side is clamped at its own ratio,
/// not asked at a lower one: the browser's views letterbox, so a part clamped
/// on one axis is shown at its own size with black beside it, sharp and at
/// the scale its pixels are drawn at, which a lowered ratio would give up
/// (review, 2026-10-02).
///
/// Each monitor's size is made legal with [`nearest_legal_size`], its width
/// rounded down, before any monitor is placed, so every neighbour is placed
/// against the narrowed edge: monitors that touch still touch. Rounding a
/// layout after placing it would leave a pixel's gap beside every narrowed
/// monitor instead.
///
/// Whatever the displays, even ones that overlap on the desk, every side is
/// in 200..=8192, the primary is at (0, 0), and in any layout
/// [`MonitorLayout::new`] (MS-RDPBCGR 2.2.1.3.6) accepts no two monitors
/// overlap (a display that would land on one is moved further from its
/// neighbour, see `clear_of`), which is what gnome-remote-desktop checks
/// before it takes a layout as Client Monitor Data
/// (`write_sanitized_monitor_data` and `verify_monitor_config` in
/// `grd-rdp-monitor-config.c`). `MonitorLayout::new` refuses it only for
/// more than 16 displays or a union wider or taller than 32,766. A position
/// past what TS_MONITOR_DEF's i32 holds is clamped to it, and that can put
/// two monitors on each other, but only billions of pixels from the primary,
/// in a layout `MonitorLayout::new` refuses for its union.
///
/// That makes it a layout a server takes where it reads the monitors, as grd
/// does in its system, headless and handover modes, up to 16 of them. It is
/// not one every server takes. Sharing a user's own session in its `extend`
/// screen-share mode, grd reads one monitor (`MAX_MONITOR_COUNT_SCREEN_SHARE`
/// in `grd-session-rdp.c`); a layout of more falls back to Client Core Data
/// (`grd_rdp_monitor_config_new_from_client_data`), and a desktop size there
/// over 8192 either way closes the connection
/// (`create_monitor_config_from_client_core_data`, then
/// `rdp_peer_capabilities`; GNOME GitLab main at 8ef46be7, read 2026-09-26:
/// <https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/commit/8ef46be7>).
/// So core's login makes Core Data's size the union only while it fits
/// within 8192 each way, and the primary's size otherwise (decided
/// 2026-10-03, MS-RDPBCGR 3.3.5.3.3): grd then serves one monitor, the
/// union's size or the primary's, which a frontend takes as fewer monitors
/// served than asked, and no frontend asks for one monitor itself.
///
/// For a frontend that sends a layout mid-session
/// ([`RdpSession::request_monitor_layout`]), and at its login too, so that a
/// window left at its size never asks for a layout that differs from the
/// login's by a width's parity alone: gnome-remote-desktop answers every
/// layout by re-creating the surfaces of every monitor, one that changes
/// nothing included (measured 2026-09-29,
/// `docs/design/2026-09-29-use-all-screens-follow.md`). Neither grd nor
/// MS-RDPBCGR asks for an even width at login; asking for one there anyway
/// is what keeps the two layouts the same.
///
/// `primary` past the end is taken as 0; no displays gives no monitors.
///
/// [`MonitorLayout::new`]: crate::MonitorLayout::new
/// [`RdpSession::request_monitor_layout`]: crate::RdpSession::request_monitor_layout
pub fn display_control_monitors(
    displays: &[LocalDisplay],
    primary: usize,
    high_dpi: bool,
) -> Vec<Monitor> {
    place_monitors(displays, primary, high_dpi, |d| {
        let (width, height) = d.size(high_dpi);
        nearest_legal_size(width, height)
    })
}

/// The placement [`display_control_monitors`] describes, of a monitor per
/// display at its own ratio, whose size is `size` of it and whose neighbours
/// are offset in that ratio's pixels, every size decided before any monitor
/// is placed. The size is a parameter so the tests can place a desk unrounded
/// and show what the rounding changes.
fn place_monitors(
    displays: &[LocalDisplay],
    primary: usize,
    high_dpi: bool,
    size: impl Fn(&LocalDisplay) -> (u32, u32),
) -> Vec<Monitor> {
    if displays.is_empty() {
        return Vec::new();
    }
    let primary = if primary < displays.len() { primary } else { 0 };
    let ratios: Vec<PixelRatio> = displays.iter().map(|d| d.ratio).collect();
    let sizes: Vec<(u32, u32)> = displays.iter().map(size).collect();
    // Held to what TS_MONITOR_DEF's i32 can say, so a chain of displays at
    // an absurd ratio adds up without overflowing; a layout that far out is
    // past the 32,766 MonitorLayout::new takes anyway.
    let offset = |j: usize, v: i64| -> i64 {
        let v = i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX });
        if high_dpi {
            ratios[j]
                .device_offset(v)
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX))
        } else {
            i64::from(v)
        }
    };

    let mut placed: Vec<Option<(i64, i64)>> = vec![None; displays.len()];
    placed[primary] = Some((0, 0));
    // Breadth-first from the primary: every pass places each display that
    // touches one placed before it, so a chain of three is placed in order.
    let mut progress = true;
    while progress {
        progress = false;
        for i in 0..displays.len() {
            if placed[i].is_some() {
                continue;
            }
            let d = &displays[i];
            let (dw, dh) = (i64::from(sizes[i].0), i64::from(sizes[i].1));
            let found = (0..displays.len()).find_map(|j| {
                let (left, top) = placed[j]?;
                let n = &displays[j];
                let (nw, nh) = (i64::from(sizes[j].0), i64::from(sizes[j].1));
                let (dx, dy) = (
                    i64::from(d.window.0) - i64::from(n.window.0),
                    i64::from(d.window.1) - i64::from(n.window.1),
                );
                if i64::from(d.bounds.0) == n.right() {
                    Some(((left + nw, top + offset(j, dy)), Away::Right))
                } else if d.right() == i64::from(n.bounds.0) {
                    Some(((left - dw, top + offset(j, dy)), Away::Left))
                } else if i64::from(d.bounds.1) == n.bottom() {
                    Some(((left + offset(j, dx), top + nh), Away::Down))
                } else if d.bottom() == i64::from(n.bounds.1) {
                    Some(((left + offset(j, dx), top - dh), Away::Up))
                } else {
                    None
                }
            });
            if let Some((at, away)) = found {
                placed[i] = Some(clear_of(at, sizes[i], away, &placed, &sizes));
                progress = true;
            }
        }
    }
    // Whatever touches nothing goes to the right of everything, top-aligned,
    // which overlaps nothing placed so far.
    for i in 0..displays.len() {
        if placed[i].is_none() {
            let right = (0..displays.len())
                .filter_map(|j| placed[j].map(|(l, _)| l + i64::from(sizes[j].0)))
                .max()
                .unwrap_or(0);
            placed[i] = Some((right, 0));
        }
    }

    let clamp = |v: i64| i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX });
    placed
        .into_iter()
        .zip(sizes)
        .enumerate()
        .map(|(i, (at, (width, height)))| {
            let (left, top) = at.unwrap_or((0, 0));
            Monitor {
                left: clamp(left),
                top: clamp(top),
                width,
                height,
                primary: i == primary,
                scale: if high_dpi {
                    ratios[i].desktop_scale()
                } else {
                    None
                },
            }
        })
        .collect()
}

/// The way a display was placed from the neighbour it touches.
#[derive(Clone, Copy)]
enum Away {
    Right,
    Left,
    Down,
    Up,
}

/// `at`, moved `away` from the neighbour it was placed against until a
/// monitor of `size` there overlaps none of those `placed` so far: past the
/// far edge of each one in its way, in turn.
///
/// Placing against one neighbour can land on another, because a display is
/// its own pixels tall while its offset along the edge is in the
/// neighbour's: a 200% panel beside a 1x primary reaches below the primary
/// by twice what it does on the desk, into a display under the primary.
/// gnome-remote-desktop ends the connection on an overlap
/// (`verify_monitor_config`, `grd-rdp-monitor-config.c`). Moving on the same
/// side of the neighbour keeps the display where the desk has it relative
/// to that one. It moves one way only, so no monitor it has passed can be in
/// its way again, and it stops after at most one step per monitor placed.
fn clear_of(
    mut at: (i64, i64),
    size: (u32, u32),
    away: Away,
    placed: &[Option<(i64, i64)>],
    sizes: &[(u32, u32)],
) -> (i64, i64) {
    let (w, h) = (i64::from(size.0), i64::from(size.1));
    loop {
        let in_the_way = placed.iter().zip(sizes).find_map(|(p, &(ow, oh))| {
            let (ox, oy) = (*p)?;
            let (ow, oh) = (i64::from(ow), i64::from(oh));
            (at.0 < ox + ow && ox < at.0 + w && at.1 < oy + oh && oy < at.1 + h)
                .then_some((ox, oy, ow, oh))
        });
        let Some((ox, oy, ow, oh)) = in_the_way else {
            return at;
        };
        match away {
            Away::Right => at.0 = ox + ow,
            Away::Left => at.0 = ox - w,
            Away::Down => at.1 = oy + oh,
            Away::Up => at.1 = oy - h,
        }
    }
}

/// A window's part of the server's desktop: its origin in the desktop's
/// coordinates and its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesktopPart {
    /// The desktop position of the window's top-left pixel.
    pub origin: (i32, i32),
    /// The part's size in desktop pixels.
    pub size: (u16, u16),
}

impl DesktopPart {
    /// A position in the part's own pixels held to the part, `[0, size - 1]`
    /// on each axis, rather than wrapped: the pointer can be past a window's
    /// edge while a button is held, and `-1` as a `u16` is the far column. An
    /// empty part has only its origin.
    pub fn clamp(self, x: i32, y: i32) -> (u16, u16) {
        let axis = |v: i32, size: u16| {
            // The clamp holds the value in `0..=u16::MAX`, so the conversion
            // cannot fail, and 0 is the clamp's own floor.
            u16::try_from(v.clamp(0, i32::from(size.saturating_sub(1)))).unwrap_or(0)
        };
        (axis(x, self.size.0), axis(y, self.size.1))
    }

    /// A position in the part's own pixels as a position on the whole
    /// desktop: the origin added, and the sum held to the `u16` range of
    /// `xPos` and `yPos`, which count from the desktop's top-left corner
    /// (MS-RDPBCGR 2.2.8.1.1.3.1.1.3), rather than wrapped. The part's size
    /// plays no part.
    pub fn shift(self, local: (u16, u16)) -> (u16, u16) {
        let axis = |v: u16, by: i32| {
            let moved = i64::from(v) + i64::from(by);
            u16::try_from(moved.clamp(0, i64::from(u16::MAX))).unwrap_or(u16::MAX)
        };
        (axis(local.0, self.origin.0), axis(local.1, self.origin.1))
    }

    /// A position in the part's own pixels, anywhere, as the desktop pixel
    /// of the part nearest it: [`shift`](Self::shift) after
    /// [`clamp`](Self::clamp).
    pub fn point(self, x: i32, y: i32) -> (u16, u16) {
        self.shift(self.clamp(x, y))
    }

    /// Whether the part holds the desktop position `at`: from its origin up
    /// to, not including, its far edges, so that the border of two parts
    /// that touch is the second's, and a part with no size holds nothing.
    ///
    /// The one test of which part holds a position, so that the part the
    /// pointer is over ([`window_at`]) and the part a picture belongs to
    /// ([`picture_clip`]) answer alike. In `i64`, where a position left of
    /// or above the desktop's corner or past the `u16` range, as a picture's
    /// origin can be, and an origin plus a size all fit.
    fn holds(self, at: (i64, i64)) -> bool {
        let axis = |v: i64, origin: i32, size: u16| {
            let start = i64::from(origin);
            (start..start + i64::from(size)).contains(&v)
        };
        axis(at.0, self.origin.0, self.size.0) && axis(at.1, self.origin.1, self.size.1)
    }

    /// What of a picture placed at `origin`, `visible` of it surface rather
    /// than codec padding, falls in this part, in desktop pixels; `None`
    /// when nothing does.
    ///
    /// The two rectangles' intersection, so a picture placed left of or
    /// above the part keeps the share that lies in it, and a visible side of
    /// 0 is nothing. It lies inside the part, so its origin is an `i32` and
    /// its size a `u16` as the part's are, whatever the picture's are.
    pub fn clip(self, origin: (i32, i32), visible: (u32, u32)) -> Option<DesktopPart> {
        let axis = |at: i32, length: u32, start: i32, size: u16| -> Option<(i32, u16)> {
            let first = i64::from(at).max(i64::from(start));
            let end = (i64::from(at) + i64::from(length)).min(i64::from(start) + i64::from(size));
            let length = u16::try_from(end - first).ok().filter(|&n| n > 0)?;
            Some((i32::try_from(first).ok()?, length))
        };
        let (x, width) = axis(origin.0, visible.0, self.origin.0, self.size.0)?;
        let (y, height) = axis(origin.1, visible.1, self.origin.1, self.size.1)?;
        Some(DesktopPart {
            origin: (x, y),
            size: (width, height),
        })
    }
}

/// Where a picture belongs and what of it is painted: [`picture_clip`]'s
/// answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureClip {
    /// The index in the parts of the one holding the picture's origin, the
    /// window or view that draws it; `None` when no part holds it.
    pub part: Option<usize>,
    /// What the picture paints, in desktop pixels: its visible rectangle
    /// cut to that part, or with none to the whole desktop. Never empty.
    pub area: DesktopPart,
}

impl PictureClip {
    /// What of the picture is painted when its stream names the rectangles
    /// to paint (MS-RDPEGFX 2.2.4.4's regionRects, `H264NalEvent::regions`):
    /// each rectangle, `(left, top, right, bottom)` in the picture's own
    /// pixels with the right and bottom exclusive, placed at the picture's
    /// `origin` on the desktop and cut to this clip's area. One that holds
    /// no pixel, or none in the area, is left out, so the answer can be
    /// empty: a picture that paints nothing.
    pub fn painted(
        &self,
        origin: (i32, i32),
        regions: impl IntoIterator<Item = (u16, u16, u16, u16)>,
    ) -> Vec<DesktopPart> {
        regions
            .into_iter()
            .filter_map(|(left, top, right, bottom)| {
                let at = (
                    origin.0.checked_add(i32::from(left))?,
                    origin.1.checked_add(i32::from(top))?,
                );
                let size = (
                    u32::from(right.checked_sub(left)?),
                    u32::from(bottom.checked_sub(top)?),
                );
                self.area.clip(at, size)
            })
            .collect()
    }
}

/// The first served part whose half-open rectangle holds the picture's
/// origin (MS-RDPEGFX 2.2.2.15 places a surface's output there, 2.2.2.5 an
/// unmapped one's copy), and the picture's [`clip`](DesktopPart::clip) to
/// it; with no part holding the origin, `part` is `None` and the area is
/// the picture's clip to the whole `desktop`. `None` when it paints nothing.
///
/// `parts` are the windows' or views' parts of the served desktop, `None`
/// for one the server gave no monitor, as [`served_parts`] gives them, and
/// `desktop` is the desktop they are measured on, from its top-left corner.
/// A picture is placed at its surface's origin and `visible` is the
/// surface's size, of which the decoded picture can be more: H.264 codes
/// whole macroblocks, and grd decodes a monitor whose height is no multiple
/// of 64 into an unmapped surface padded to one, so the visible size counts
/// rows past the monitor that would paint over the one below it (and on
/// grd's NVENC path columns over the one beside it). The part its origin
/// falls in keeps them off. That takes one surface per monitor, which is
/// what grd sends: a surface a server mapped across two monitors would be
/// cut at the first.
///
/// Three cases are decided here (R10 of
/// `docs/design/2026-10-02-page-geometry-onto-core.md`):
/// - an origin left of or above the bound answers what lies in it, the
///   intersection;
/// - a visible side of 0 paints nothing, since in core it means that none
///   of the picture lies on its surface;
/// - a picture whose origin no part holds is cut to `desktop`: a frontend
///   with one canvas for the desktop draws it there, and one with a window
///   per part draws it nowhere.
///
/// The desktop bounds only a picture no part holds. A part is the bound of
/// what it holds as it is, since a window per part shows it whole, and a
/// canvas the size of the desktop cuts whatever of a part lies past it.
pub fn picture_clip(
    parts: &[Option<DesktopPart>],
    desktop: (u16, u16),
    origin: (i32, i32),
    visible: (u32, u32),
) -> Option<PictureClip> {
    let at = (i64::from(origin.0), i64::from(origin.1));
    let home = parts
        .iter()
        .enumerate()
        .find_map(|(i, p)| p.filter(|p| p.holds(at)).map(|p| (i, p)));
    let (part, bound) = match home {
        Some((i, p)) => (Some(i), p),
        None => (
            None,
            DesktopPart {
                origin: (0, 0),
                size: desktop,
            },
        ),
    };
    Some(PictureClip {
        part,
        area: bound.clip(origin, visible)?,
    })
}

/// Which window's part of the desktop holds the desktop position `at`, if
/// any: the monitor the server's pointer is on, when `at` is where the
/// client last put it.
pub fn window_at(parts: &[DesktopPart], at: (u16, u16)) -> Option<usize> {
    let at = (i64::from(at.0), i64::from(at.1));
    parts.iter().position(|p| p.holds(at))
}

/// Which of the monitors the server `served` each `requested` monitor
/// became, as the part of the desktop that window draws.
///
/// The server's monitors are in its virtual-desktop coordinates, with the
/// primary at (0, 0) and others possibly left of or above it
/// (MS-RDPBCGR 2.2.1.3.6.1); the desktop the pictures and the pointer use
/// starts at the top-left corner of their union, so each origin is taken
/// from that corner. A requested monitor is matched to the served one at the
/// same position, which is what a server that honours the layout answers,
/// and then by order. `None` for a window the server gave no monitor.
pub fn served_parts(requested: &[Monitor], served: &[MonitorArea]) -> Vec<Option<DesktopPart>> {
    let min_left = served.iter().map(|m| m.left).min().unwrap_or(0);
    let min_top = served.iter().map(|m| m.top).min().unwrap_or(0);
    let part = |m: &MonitorArea| DesktopPart {
        origin: (
            i32::try_from(i64::from(m.left) - i64::from(min_left)).unwrap_or(i32::MAX),
            i32::try_from(i64::from(m.top) - i64::from(min_top)).unwrap_or(i32::MAX),
        ),
        size: (
            u16::try_from(m.width).unwrap_or(u16::MAX),
            u16::try_from(m.height).unwrap_or(u16::MAX),
        ),
    };
    let mut taken = vec![false; served.len()];
    let mut out: Vec<Option<DesktopPart>> = requested
        .iter()
        .map(|r| {
            let k = served
                .iter()
                .enumerate()
                .position(|(k, m)| !taken[k] && (m.left, m.top) == (r.left, r.top))?;
            taken[k] = true;
            Some(part(&served[k]))
        })
        .collect();
    for slot in out.iter_mut().filter(|s| s.is_none()) {
        if let Some(k) = taken.iter().position(|t| !t) {
            taken[k] = true;
            *slot = Some(part(&served[k]));
        }
    }
    out
}

/// Where one window is on the local screens and what its pointer events are
/// measured in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowGeometry {
    /// Position and size in window coordinates (CSS pixels in a browser,
    /// points on macOS).
    pub bounds: (i32, i32, u32, u32),
    /// The size its pointer events are measured in, which need not be the
    /// window's: the browser's views count them in device pixels
    /// ([`PixelRatio::pointer_pixel`]), more of them than CSS pixels on a
    /// High-DPI display.
    pub pointer_space: (u32, u32),
}

/// The window a pointer event is really over, and its position in that
/// window's pointer space: `(window, x, y)`.
///
/// While a button is held the system keeps sending pointer events to the
/// window the press started in, with positions past its edge, which is what
/// dragging something from one monitor to the next looks like. Clamped to
/// that window's monitor, the remote pointer stopped at the border. Taken back
/// to screen coordinates instead, the position is found in the window it is
/// over and measured in that window's pixels, which is not the first
/// window's scale when one is a Retina panel and the other is not. A position
/// inside the window that reported it is left exactly as it is, since window
/// coordinates are coarser than a Retina window's pixels; one over no window
/// stays with the window that reported it, to be clamped there.
pub fn retarget_pointer(
    windows: &[WindowGeometry],
    from: usize,
    x: i32,
    y: i32,
) -> (usize, i32, i32) {
    let Some(src) = windows.get(from) else {
        return (from, x, y);
    };
    let within = |v: i32, space: u32| u32::try_from(v).is_ok_and(|v| v < space);
    if within(x, src.pointer_space.0) && within(y, src.pointer_space.1) {
        return (from, x, y);
    }
    // Pointer pixels to window coordinates, rounded toward minus infinity so
    // a position just left of the edge stays outside.
    let to_points = |v: i32, origin: i32, size: u32, space: u32| -> i64 {
        if space == 0 {
            return i64::from(origin) + i64::from(v);
        }
        i64::from(origin) + (i64::from(v) * i64::from(size)).div_euclid(i64::from(space))
    };
    let (sx, sy, sw, sh) = src.bounds;
    let gx = to_points(x, sx, sw, src.pointer_space.0);
    let gy = to_points(y, sy, sh, src.pointer_space.1);
    let inside = |w: &WindowGeometry| {
        let (wx, wy, ww, wh) = w.bounds;
        (i64::from(wx)..i64::from(wx) + i64::from(ww)).contains(&gx)
            && (i64::from(wy)..i64::from(wy) + i64::from(wh)).contains(&gy)
    };
    let Some(to) = windows.iter().position(inside) else {
        return (from, x, y);
    };
    let dst = &windows[to];
    let (dx, dy, dw, dh) = dst.bounds;
    let to_pixels = |v: i64, origin: i32, size: u32, space: u32| -> i32 {
        let local = i128::from(v - i64::from(origin));
        // In an i128: `local` is below `size` and `space` is a u32, so each
        // is under 2^32, and their product can pass i64::MAX.
        let px = if size == 0 {
            local
        } else {
            local * i128::from(space) / i128::from(size)
        };
        i32::try_from(px).unwrap_or(i32::MAX)
    };
    (
        to,
        to_pixels(gx, dx, dw, dst.pointer_space.0),
        to_pixels(gy, dy, dh, dst.pointer_space.1),
    )
}

/// How the space a window's pointer positions are measured in relates to
/// the desktop, or the part of it, drawn there.
///
/// That space need not be the window's coordinates: in the browser it is
/// the view's device pixels ([`PixelRatio::pointer_pixel`]), on a High-DPI
/// display twice the CSS pixels the page measures in. The desktop fills that
/// space whatever the two sizes are, so a position is a share of the space
/// that becomes the same share of the desktop. They differ while a resize
/// waits for the server's answer, when the old desktop is stretched over the
/// new window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pointer_space: (u32, u32),
    desktop: (u16, u16),
}

impl Viewport {
    /// Pointer positions measured in `pointer_space` over a `desktop` in its
    /// own pixels.
    pub fn new(pointer_space: (u32, u32), desktop: (u16, u16)) -> Self {
        Self {
            pointer_space,
            desktop,
        }
    }

    /// A pointer space exactly the desktop's size, where a pointer position
    /// is a desktop pixel. The tests' alone (audit 2026-10-22, DEAD-003).
    #[cfg(test)]
    pub(crate) fn unscaled(desktop: (u16, u16)) -> Self {
        Self::new((u32::from(desktop.0), u32::from(desktop.1)), desktop)
    }

    /// The desktop's size, which a position from
    /// [`to_desktop`](Self::to_desktop) is to be clamped to. The tests'
    /// alone, as [`unscaled`](Self::unscaled) is.
    #[cfg(test)]
    pub(crate) fn desktop(self) -> (u16, u16) {
        self.desktop
    }

    /// The desktop position under pointer position `(x, y)`, rounded toward
    /// zero and not yet clamped: the pointer can be outside the window while
    /// a button is held.
    pub fn to_desktop(self, x: i32, y: i32) -> (i32, i32) {
        (
            scale_axis(x, self.pointer_space.0, self.desktop.0),
            scale_axis(y, self.pointer_space.1, self.desktop.1),
        )
    }
}

/// `v` out of `space` as the same share of `desktop`, rounded toward zero.
fn scale_axis(v: i32, space: u32, desktop: u16) -> i32 {
    if space == 0 || space == u32::from(desktop) {
        return v;
    }
    let scaled = i64::from(v) * i64::from(desktop) / i64::from(space);
    // Only the clamp that follows cares where it lands, so saturating at the
    // i32 range is as good as the exact value.
    i32::try_from(scaled.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0)
}

/// Where a pointer event from window `from`, at `(x, y)` in that window's
/// pointer space, lands on the whole desktop: `(window, x, y)`, the window
/// the pointer is over and a desktop pixel of its part, `parts[window]`.
///
/// It is the pointer's whole mapping with several monitors, in this order:
/// [`retarget_pointer`] moves a position past the window's edge to the
/// window it is over, a [`Viewport`] takes it
/// from that window's pointer space onto its part as the same share of it,
/// and [`DesktopPart::point`] holds it to the part and adds the part's
/// origin. `None` for an event from a window with no part, which the server
/// gave no monitor, wherever the position is, past its edge over a window
/// that has one included: the event comes from a window that shows nothing.
/// `None` too from one missing from `windows`, whose pointer space is not
/// known.
///
/// A window with no part is no target either: a position over one stays
/// with the window that reported it, as one over no window does, and is
/// held to that window's part. Nothing is drawn there, and a drag that
/// ends on it still has a pixel for its release, as a drag onto a window
/// that is gone does once its geometry is emptied.
pub fn desktop_point(
    windows: &[WindowGeometry],
    parts: &[Option<DesktopPart>],
    from: usize,
    x: i32,
    y: i32,
) -> Option<(usize, u16, u16)> {
    let served = |i: usize| parts.get(i).is_some_and(Option::is_some);
    if !served(from) {
        return None;
    }
    let (to, x, y) = match retarget_pointer(windows, from, x, y) {
        (to, ..) if !served(to) => (from, x, y),
        moved => moved,
    };
    let window = windows.get(to)?;
    let part = (*parts.get(to)?)?;
    let (x, y) = Viewport::new(window.pointer_space, part.size).to_desktop(x, y);
    let (x, y) = part.point(x, y);
    Some((to, x, y))
}

/// `size` fitted into `room` with its proportions kept, `(left, top, width,
/// height)`: as wide as the room and as high as that makes it, or as high as
/// the room and as wide as that makes it, whichever fits, centred in it.
/// Whole CSS px, each division rounding down, so the view never spills out
/// of the room; the offsets as well, since the page places the view's box by
/// them and a half CSS px is no position the Desk could map from.
///
/// The browser's views letterbox by it: the wasm's `Desk` places a Use all
/// screens view in its room and carries an old picture into a part (in the
/// part's pixels, where a picture drawn at a half pixel would blur), and one
/// window on a touch screen fits the whole desktop into the window
/// (docs/design/2026-10-20-phone-step-1.md). It was the `Desk`'s alone
/// until that window needed it.
pub fn letterbox(size: (u32, u32), room: (i32, i32, u32, u32)) -> (i64, i64, u32, u32) {
    // In 64 bits, where the product of two u32s cannot overflow.
    let (w0, h0) = (u64::from(size.0), u64::from(size.1));
    let (room_w, room_h) = (u64::from(room.2), u64::from(room.3));
    // A picture with a side of 0, or one far wider or higher than the
    // room, fits with a side of 0 rather than dividing by zero; what that
    // means is the caller's (the Desk places it as any fit under 200 CSS px).
    let (w, h) = if room_w * h0 <= room_h * w0 {
        (room_w, (room_w * h0).checked_div(w0).unwrap_or(0))
    } else {
        ((room_h * w0).checked_div(h0).unwrap_or(0), room_h)
    };
    // Each side is at most the room's, so it fits the room's u32, and half
    // of what is left over fits an i64.
    let offset = |free: u64| i64::try_from(free / 2).unwrap_or(i64::MAX);
    (
        i64::from(room.0) + offset(room_w.saturating_sub(w)),
        i64::from(room.1) + offset(room_h.saturating_sub(h)),
        u32::try_from(w).unwrap_or(room.2),
        u32::try_from(h).unwrap_or(room.3),
    )
}

/// How many of the display's pixels there are to each pixel of a desktop of
/// `size` when it is shown whole in a `room` of CSS px, its proportions kept
/// ([`letterbox`]), and then enlarged `zoom` times, by a window of `ratio`
/// device pixels to a CSS px. One window on a touch screen shows its desktop
/// so, and a pinch enlarges it: asked for with this many pixels to each of
/// `size`'s, the desktop has one for each of the display's, so what a zoom
/// shows is the remote desktop's own drawing and not a picture enlarged
/// (docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md). Which
/// density is asked for is the page's policy, its steps and its bounds; this
/// is the measure it goes by.
///
/// Measured on the side that fills the room, which the letterbox does not
/// round, in device pixels as [`PixelRatio::device_extent`] counts a box's.
/// 0 where nothing is shown: a `size` or a room with a side of 0, or a
/// `zoom` that is not a finite number over 0.
pub fn shown_density(size: (u32, u32), room: (u32, u32), ratio: PixelRatio, zoom: f64) -> f64 {
    if size.0 == 0 || size.1 == 0 || !(zoom.is_finite() && zoom > 0.0) {
        return 0.0;
    }
    let (_, _, width, height) = letterbox(size, (0, 0, room.0, room.1));
    let (shown, own) = if width == room.0 {
        (width, size.0)
    } else {
        (height, size.1)
    };
    f64::from(ratio.device_extent(f64::from(shown))) * zoom / f64::from(own)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn retina() -> PixelRatio {
        PixelRatio::measure(1512, 3024)
    }

    fn display(x: i32, y: i32, w: u32, h: u32, ratio: PixelRatio) -> LocalDisplay {
        LocalDisplay {
            bounds: (x, y, w, h),
            window: (x, y, w, h),
            ratio,
        }
    }

    /// The two-display setup, measured 2026-09-24: a Mac laptop with a notch, whose
    /// native full-screen window is 1800x1130 points from y = 39 on a
    /// 1800x1169 display at 200%.
    fn notched() -> LocalDisplay {
        LocalDisplay {
            bounds: (0, 0, 1800, 1169),
            window: (0, 39, 1800, 1130),
            ratio: PixelRatio::measure(1800, 3600),
        }
    }

    /// A picture's named rectangles, placed at its origin and cut to what
    /// the picture may paint: a Windows server's video rectangle on a
    /// desktop it draws the rest of in other codecs (SC-19).
    #[test]
    fn a_pictures_regions_are_placed_at_its_origin_and_cut_to_its_clip() {
        let clip = picture_clip(&[], (1280, 800), (0, 0), (1280, 800)).unwrap();
        let part = |x, y, width, height| DesktopPart {
            origin: (x, y),
            size: (width, height),
        };
        assert_eq!(
            clip.painted((0, 0), [(96, 160, 1056, 736), (0, 0, 64, 16)]),
            [part(96, 160, 960, 576), part(0, 0, 64, 16)]
        );
        // Past the clip's edge it is cut; outside it, or holding no pixel,
        // or turned inside out, it is left out.
        assert_eq!(
            clip.painted(
                (0, 0),
                [
                    (1200, 700, 1400, 900),
                    (1280, 0, 1300, 10),
                    (5, 5, 5, 9),
                    (9, 9, 4, 4)
                ]
            ),
            [part(1200, 700, 80, 100)]
        );
        assert!(clip.painted((0, 0), []).is_empty());
        // A picture of a monitor's surface at 1800 across: the rectangle
        // moves with the picture, and the part bounds it.
        let parts = [
            Some(part(0, 0, 1800, 1000)),
            Some(part(1800, 0, 1800, 1000)),
        ];
        let clip = picture_clip(&parts, (3600, 1000), (1800, 0), (1800, 1024)).unwrap();
        assert_eq!(
            clip.painted((1800, 0), [(10, 990, 30, 1024)]),
            [part(1810, 990, 20, 10)]
        );
    }

    #[test]
    fn a_notched_display_is_the_monitor_its_window_shows() {
        let monitors = display_control_monitors(&[notched()], 0, true);
        assert_eq!(at(&monitors[0]), (0, 0, 3600, 2260, true));
    }

    #[test]
    fn a_display_beside_a_notched_one_is_offset_by_the_notch() {
        // What the server was given and honoured on 2026-09-24: the external display's top
        // is 39 points, 78 Retina pixels, above the laptop window's.
        let lg = display(1800, 0, 3840, 1600, PixelRatio::ONE);
        let monitors = display_control_monitors(&[notched(), lg], 0, true);
        assert_eq!(at(&monitors[1]), (3600, -78, 3840, 1600, false));
    }

    #[test]
    fn a_display_above_a_notched_one_is_still_above_it() {
        // The display's top edge is the one it shares with the display above,
        // though the window on it starts below the notch.
        let lg = display(-1020, -1600, 3840, 1600, PixelRatio::ONE);
        let monitors = display_control_monitors(&[notched(), lg], 0, true);
        assert_eq!(
            at(&monitors[1]),
            (-2040, -1600, 3840, 1600, false),
            "flush against the laptop's monitor, not beside it"
        );
        // And the other way up, with the external display as the primary.
        let lg = display(0, 0, 3840, 1600, PixelRatio::ONE);
        let below = LocalDisplay {
            bounds: (1020, 1600, 1800, 1169),
            window: (1020, 1639, 1800, 1130),
            ratio: notched().ratio,
        };
        let monitors = display_control_monitors(&[lg, below], 0, true);
        assert_eq!(at(&monitors[1]), (1020, 1600, 3600, 2260, false));
    }

    /// A Mac laptop: the built-in 3024x1964 Retina panel, 1512x982 points.
    fn built_in() -> LocalDisplay {
        display(0, 0, 1512, 982, retina())
    }

    fn at(m: &Monitor) -> (i32, i32, u32, u32, bool) {
        (m.left, m.top, m.width, m.height, m.primary)
    }

    #[test]
    fn an_external_display_right_of_a_retina_one_starts_where_it_ends() {
        let external = display(1512, 0, 1920, 1080, PixelRatio::ONE);
        let monitors = display_control_monitors(&[built_in(), external], 0, true);
        assert_eq!(
            monitors.iter().map(at).collect::<Vec<_>>(),
            [(0, 0, 3024, 1964, true), (3024, 0, 1920, 1080, false)],
            "not at 1512, where the points would put it inside the Retina monitor"
        );
        assert_eq!(monitors[0].scale.map(|s| s.desktop()), Some(200));
        assert_eq!(monitors[1].scale, None, "each display at its own density");
    }

    #[test]
    fn a_display_left_of_the_primary_ends_where_the_primary_starts() {
        let external = display(-1920, 0, 1920, 1080, PixelRatio::ONE);
        let monitors = display_control_monitors(&[external, built_in()], 1, true);
        assert_eq!(
            monitors.iter().map(at).collect::<Vec<_>>(),
            [(-1920, 0, 1920, 1080, false), (0, 0, 3024, 1964, true)]
        );
    }

    #[test]
    fn a_display_above_is_offset_along_the_edge_in_the_primarys_pixels() {
        // 204 points left of the Retina panel's corner is 408 of its pixels.
        let external = display(-204, -1080, 1920, 1080, PixelRatio::ONE);
        let monitors = display_control_monitors(&[built_in(), external], 0, true);
        assert_eq!(at(&monitors[1]), (-408, -1080, 1920, 1080, false));
    }

    #[test]
    fn the_display_the_client_started_on_is_the_primary() {
        let external = display(1512, 0, 1920, 1080, PixelRatio::ONE);
        let monitors = display_control_monitors(&[built_in(), external], 1, true);
        assert_eq!(
            monitors.iter().map(at).collect::<Vec<_>>(),
            [(-3024, 0, 3024, 1964, false), (0, 0, 1920, 1080, true)]
        );
    }

    #[test]
    fn a_chain_of_three_is_placed_one_against_the_next() {
        let middle = display(1512, 0, 1920, 1080, PixelRatio::ONE);
        let far = display(3432, 0, 1280, 1024, PixelRatio::ONE);
        // Listed out of order: the far one only touches the middle one.
        let monitors = display_control_monitors(&[far, built_in(), middle], 1, true);
        assert_eq!(at(&monitors[2]), (3024, 0, 1920, 1080, false));
        assert_eq!(at(&monitors[0]), (4944, 0, 1280, 1024, false));
    }

    #[test]
    fn a_display_that_touches_nothing_goes_right_of_the_rest() {
        let apart = display(5000, 300, 1280, 1024, PixelRatio::ONE);
        let monitors = display_control_monitors(&[built_in(), apart], 0, true);
        assert_eq!(at(&monitors[1]), (3024, 0, 1280, 1024, false));
    }

    #[test]
    fn without_high_dpi_the_layout_is_the_points_and_no_scale() {
        let external = display(1512, 0, 1920, 1080, PixelRatio::ONE);
        let monitors = display_control_monitors(&[built_in(), external], 0, false);
        assert_eq!(
            monitors.iter().map(at).collect::<Vec<_>>(),
            [(0, 0, 1512, 982, true), (1512, 0, 1920, 1080, false)]
        );
        assert!(monitors.iter().all(|m| m.scale.is_none()));
    }

    #[test]
    fn every_monitor_is_a_size_grd_takes() {
        // gnome-remote-desktop closes the connection on a monitor outside
        // 200..=8192 either way (write_sanitized_monitor_data in
        // grd-rdp-monitor-config.c). A display 5120 points wide at 200% is
        // a framebuffer 10240 pixels wide: not a 5K panel, which is 5120
        // pixels, but a framebuffer past 8192. It is clamped to 8192 by
        // 5760 at its own ratio and scale, and a 150-point display beside it
        // grows to 200 a side. Its neighbour starts where the monitor asked
        // for ends, not where the window's 10240 pixels would.
        let big = display(0, 0, 5120, 2880, PixelRatio::measure(1, 2));
        let tiny = display(5120, 0, 150, 150, PixelRatio::ONE);
        let monitors = display_control_monitors(&[big, tiny], 0, true);
        assert_eq!(
            monitors.iter().map(at).collect::<Vec<_>>(),
            [(0, 0, 8192, 5760, true), (8192, 0, 200, 200, false)]
        );
        let monitors =
            display_control_monitors(&[display(0, 0, 9000, 100, PixelRatio::ONE)], 0, false);
        assert_eq!(at(&monitors[0]), (0, 0, 8192, 200, true));
    }

    #[test]
    fn a_display_too_large_is_clamped_at_its_own_ratio() {
        // The browser's views letterbox: a part clamped on one axis is shown
        // at its own size with black beside it, sharp and at the scale its
        // pixels are drawn at, which a lowered ratio would give up. So the
        // layout keeps each display's own ratio and clamps (decided in
        // review, 2026-10-02).
        let big = display(0, 0, 5120, 2880, PixelRatio::measure(1, 2));
        let monitors = display_control_monitors(&[big], 0, true);
        assert_eq!(at(&monitors[0]), (0, 0, 8192, 5760, true));
        assert_eq!(monitors[0].scale.map(|s| s.desktop()), Some(200));
    }

    #[test]
    fn a_neighbour_of_a_clamped_display_is_offset_at_its_own_ratio() {
        // The 5120x2880-point display at 200% is clamped, not asked at a
        // lower ratio, so a display below it whose window starts 100 points
        // to the right is offset by 200 of its pixels and sits on its 5760th
        // row, the clamped monitor's last.
        let big = display(0, 0, 5120, 2880, PixelRatio::measure(1, 2));
        let below = display(100, 2880, 1920, 1080, PixelRatio::ONE);
        let monitors = display_control_monitors(&[big, below], 0, true);
        assert_eq!(
            monitors.iter().map(at).collect::<Vec<_>>(),
            [(0, 0, 8192, 5760, true), (200, 5760, 1920, 1080, false)]
        );
    }

    /// The pairs of monitors that share a pixel. Touching edges do not.
    fn overlaps(monitors: &[Monitor]) -> Vec<(usize, usize)> {
        let span = |m: &Monitor| {
            (
                i64::from(m.left),
                i64::from(m.top),
                i64::from(m.left) + i64::from(m.width),
                i64::from(m.top) + i64::from(m.height),
            )
        };
        let mut out = Vec::new();
        for (i, a) in monitors.iter().enumerate() {
            for (j, b) in monitors.iter().enumerate().skip(i + 1) {
                let ((al, at, ar, ab), (bl, bt, br, bb)) = (span(a), span(b));
                if al < br && bl < ar && at < bb && bt < ab {
                    out.push((i, j));
                }
            }
        }
        out
    }

    #[test]
    fn an_l_shaped_desk_with_mixed_ratios_does_not_overlap() {
        // A 1x primary, a Retina panel right of it that is shorter in points
        // and taller in pixels, and a wide 1x display below the primary that
        // reaches under the Retina one. Nothing overlaps on the desk, but the
        // Retina monitor's 1200 pixels reach 120 below the primary's 1080,
        // which is where the display below it went, and grd ends the
        // connection on an overlap (verify_monitor_config).
        let primary = display(0, 0, 1920, 1080, PixelRatio::ONE);
        let retina = display(1920, 0, 1000, 600, PixelRatio::measure(1, 2));
        let below = display(0, 1080, 3000, 500, PixelRatio::ONE);
        let monitors = display_control_monitors(&[primary, retina, below], 0, true);
        assert_eq!(overlaps(&monitors), Vec::<(usize, usize)>::new());
        assert_eq!(
            monitors.iter().map(at).collect::<Vec<_>>(),
            [
                (0, 0, 1920, 1080, true),
                (1920, 0, 2000, 1200, false),
                (0, 1200, 3000, 500, false),
            ],
            "below both, as it is on the desk"
        );
    }

    #[test]
    fn a_chain_of_absurd_ratios_does_not_overflow_the_placement() {
        // The largest ratio a PixelRatio holds, which PixelRatio::from_f64
        // accepts from a page, and each display offset along the shared edge
        // by as far as window coordinates go: device_offset of i32::MAX or
        // i32::MIN at a ratio of u32::MAX is within 2^33 of i64::MAX in
        // size, so a chain that added two of them would overflow an i64.
        let huge = PixelRatio::measure(1, u32::MAX);
        let step = |x: i32, y: i32| display(x, y, 1, 1, huge);
        let desk = [
            step(0, i32::MIN),
            step(1, 0),
            step(2, i32::MAX),
            step(3, i32::MIN),
        ];
        let monitors = display_control_monitors(&desk, 0, true);
        assert_eq!(monitors.len(), 4);
        assert!(crate::MonitorLayout::new(&monitors).is_err());
    }

    #[test]
    fn monitors_clamped_onto_each_other_are_a_layout_monitor_layout_refuses() {
        // Found in review. The last two displays touch nothing placed, so
        // they go right of everything, past a display more than two billion
        // pixels out: the first at 2,147,475,456 and the second at
        // 2,147,483,648, which TS_MONITOR_DEF's i32 cannot hold and which is
        // clamped onto the first. The overlap is real, and so is the refusal,
        // so it never reaches a server.
        let desk = [
            display(-146_510_437, 0, 0, 0, PixelRatio::ONE),
            display(2_000_956_827, 0, 8192, 0, PixelRatio::ONE),
            display(0, -1, 8192, 2, PixelRatio::ONE),
            display(8192, -1, 0, 2, PixelRatio::ONE),
        ];
        let monitors = display_control_monitors(&desk, 0, false);
        assert_eq!(
            monitors.iter().map(at).collect::<Vec<_>>(),
            [
                (0, 0, 200, 200, true),
                (2_147_467_264, 200, 8192, 200, false),
                (2_147_475_456, 0, 8192, 200, false),
                (i32::MAX, 0, 200, 200, false),
            ]
        );
        assert_eq!(overlaps(&monitors), [(2, 3)]);
        assert!(crate::MonitorLayout::new(&monitors).is_err());
    }

    // Seeds the properties below found, pinned so the cases stay covered
    // when the generators change.

    #[test]
    fn a_display_with_no_size_is_a_monitor_grd_takes() {
        // A minimised window can report a zero size.
        let monitors = display_control_monitors(&[display(0, 0, 0, 0, PixelRatio::ONE)], 0, false);
        assert_eq!(at(&monitors[0]), (0, 0, 200, 200, true));
    }

    #[test]
    fn displays_that_land_on_one_another_are_moved_apart() {
        // Found by any_displays_give_a_layout_grd_takes_as_monitor_data: two
        // empty displays at the same place on the primary's right edge,
        // each grown to 200 pixels wide.
        let desk = [
            display(0, 0, 1, 235, PixelRatio::ONE),
            display(0, 0, 0, 0, PixelRatio::ONE),
            display(1, 0, 0, 485, PixelRatio::ONE),
            display(1, 0, 0, 0, PixelRatio::ONE),
        ];
        let monitors = display_control_monitors(&desk, 0, false);
        assert_eq!(
            monitors.iter().map(at).collect::<Vec<_>>(),
            [
                (0, 0, 200, 235, true),
                (-200, 0, 200, 200, false),
                (200, 0, 200, 485, false),
                (400, 0, 200, 200, false),
            ]
        );
    }

    /// Pixel ratios displays have: 100%, 125%, 150%, 200%, 250% and 300%,
    /// as (window, device).
    const RATIOS: [(u32, u32); 6] = [(1, 1), (4, 5), (2, 3), (1, 2), (2, 5), (1, 3)];

    /// A desk grown the way an arrangement panel builds one: each display
    /// put against a side of one already there, anywhere along it, some of
    /// them with a notch, and no two overlapping.
    fn arranged_desk() -> impl Strategy<Value = Vec<LocalDisplay>> {
        grown_desk(1..6, 100..5000).prop_filter("displays on a desk do not overlap", |desk| {
            let apart = |a: (i32, i32, u32, u32), b: (i32, i32, u32, u32)| {
                let (ar, ab) = (a.0 + a.2 as i32, a.1 + a.3 as i32);
                let (br, bb) = (b.0 + b.2 as i32, b.1 + b.3 as i32);
                ar <= b.0 || br <= a.0 || ab <= b.1 || bb <= a.1
            };
            desk.iter()
                .enumerate()
                .all(|(i, a)| desk[i + 1..].iter().all(|b| apart(a.bounds, b.bounds)))
        })
    }

    /// `count` displays of sides in `sides` points, each put against a side
    /// of one already there, anywhere along it: displays that touch, which
    /// is what the placement works from, and that may overlap.
    fn grown_desk(
        count: std::ops::Range<usize>,
        sides: std::ops::Range<u32>,
    ) -> impl Strategy<Value = Vec<LocalDisplay>> {
        let step = (
            any::<proptest::sample::Index>(),
            0u8..4,
            -4000i32..4000,
            sides.clone(),
            sides,
            0..RATIOS.len(),
            0u32..60,
        );
        proptest::collection::vec(step, count).prop_map(|steps| {
            let mut desk: Vec<LocalDisplay> = Vec::new();
            for (against, side, along, w, h, ratio, notch) in steps {
                let (x, y) = if desk.is_empty() {
                    (0, 0)
                } else {
                    let (nx, ny, nw, nh) = desk[against.index(desk.len())].bounds;
                    match side {
                        0 => (nx + nw as i32, ny + along),
                        1 => (nx - w as i32, ny + along),
                        2 => (nx + along, ny + nh as i32),
                        _ => (nx + along, ny - h as i32),
                    }
                };
                let notch = notch.saturating_sub(30).min(h);
                let (window, device) = RATIOS[ratio];
                desk.push(LocalDisplay {
                    bounds: (x, y, w, h),
                    window: (x, y + notch as i32, w, h - notch),
                    ratio: PixelRatio::measure(window, device),
                });
            }
            desk
        })
    }

    /// Up to 19 displays anywhere within 40,000 points of the origin, at the
    /// ratios displays have: touching, overlapping or apart.
    fn scattered_desk() -> impl Strategy<Value = Vec<LocalDisplay>> {
        proptest::collection::vec(
            (
                -40_000i32..40_000,
                -40_000i32..40_000,
                0u32..10_000,
                0u32..10_000,
                0..RATIOS.len(),
            ),
            1..20,
        )
        .prop_map(|scattered| {
            scattered
                .into_iter()
                .map(|(x, y, w, h, r)| {
                    display(x, y, w, h, PixelRatio::measure(RATIOS[r].0, RATIOS[r].1))
                })
                .collect()
        })
    }

    /// Displays of any position, size and ratio a `PixelRatio` can hold,
    /// half of them placed against an edge of an earlier one, so the offsets
    /// along an edge are exercised and not only the scatter.
    fn absurd_desk() -> impl Strategy<Value = Vec<LocalDisplay>> {
        proptest::collection::vec(
            (
                any::<i32>(),
                any::<i32>(),
                any::<u32>(),
                any::<u32>(),
                any::<u32>(),
                any::<u32>(),
                any::<proptest::sample::Index>(),
                0u8..4,
            ),
            1..8,
        )
        .prop_map(|displays| {
            let mut desk: Vec<LocalDisplay> = Vec::new();
            for (x, y, w, h, window, device, against, side) in displays {
                let (x, y) = match (side, desk.is_empty()) {
                    (0, false) => {
                        let n = desk[against.index(desk.len())].bounds;
                        (n.0.wrapping_add(n.2 as i32), y)
                    }
                    (1, false) => {
                        let n = desk[against.index(desk.len())].bounds;
                        (x, n.1.wrapping_add(n.3 as i32))
                    }
                    _ => (x, y),
                };
                desk.push(display(x, y, w, h, PixelRatio::measure(window, device)));
            }
            desk
        })
    }

    #[test]
    fn no_displays_is_no_monitors_and_a_bad_primary_is_the_first() {
        assert!(display_control_monitors(&[], 0, true).is_empty());
        let monitors = display_control_monitors(&[built_in()], 7, true);
        assert!(monitors[0].primary);
    }

    fn area(left: i32, top: i32, width: u32, height: u32, primary: bool) -> MonitorArea {
        MonitorArea {
            left,
            top,
            width,
            height,
            primary,
        }
    }

    #[test]
    fn each_window_draws_the_monitor_the_server_put_where_it_asked() {
        let requested = display_control_monitors(
            &[built_in(), display(1512, 0, 1920, 1080, PixelRatio::ONE)],
            0,
            true,
        );
        // Listed in the other order: matched by position, not by index.
        let served = [
            area(3024, 0, 1920, 1080, false),
            area(0, 0, 3024, 1964, true),
        ];
        assert_eq!(
            served_parts(&requested, &served),
            [
                Some(DesktopPart {
                    origin: (0, 0),
                    size: (3024, 1964)
                }),
                Some(DesktopPart {
                    origin: (3024, 0),
                    size: (1920, 1080)
                }),
            ]
        );
    }

    #[test]
    fn origins_start_at_the_corner_of_the_union() {
        // The pictures and the pointer use the desktop from its top-left
        // corner, so a monitor left of the primary is at x = 0 there.
        let requested = display_control_monitors(
            &[display(-1920, 0, 1920, 1080, PixelRatio::ONE), built_in()],
            1,
            true,
        );
        let served = [
            area(-1920, 0, 1920, 1080, false),
            area(0, 0, 3024, 1964, true),
        ];
        let origins: Vec<_> = served_parts(&requested, &served)
            .into_iter()
            .map(|v| v.map(|v| v.origin))
            .collect();
        assert_eq!(origins, [Some((0, 0)), Some((1920, 0))]);
    }

    #[test]
    fn a_server_that_moved_or_dropped_monitors_is_matched_by_order() {
        let requested = display_control_monitors(
            &[built_in(), display(1512, 0, 1920, 1080, PixelRatio::ONE)],
            0,
            true,
        );
        // Moved: the second monitor is not where it was asked for.
        let served = [
            area(0, 0, 3024, 1964, true),
            area(3100, 0, 1920, 1080, false),
        ];
        let parts = served_parts(&requested, &served);
        assert_eq!(parts[1].map(|v| v.origin), Some((3100, 0)));
        // Dropped: one monitor for two windows.
        let parts = served_parts(&requested, &served[..1]);
        assert_eq!(parts[1], None);
    }

    proptest! {
        #[test]
        fn any_displays_give_one_primary_at_the_origin(
            displays in proptest::collection::vec(
                (-5000i32..5000, -5000i32..5000, 1u32..4000, 1u32..4000, 1u32..4),
                1..6,
            ),
            primary in 0usize..8,
            high_dpi in any::<bool>(),
        ) {
            let displays: Vec<LocalDisplay> = displays
                .into_iter()
                .map(|(x, y, w, h, r)| display(x, y, w, h, PixelRatio::measure(1, r)))
                .collect();
            let monitors = display_control_monitors(&displays, primary, high_dpi);
            prop_assert_eq!(monitors.len(), displays.len());
            let primaries: Vec<_> = monitors.iter().filter(|m| m.primary).collect();
            prop_assert_eq!(primaries.len(), 1);
            prop_assert_eq!((primaries[0].left, primaries[0].top), (0, 0));
        }

        #[test]
        fn any_display_is_a_monitor_of_a_size_grd_takes(
            displays in proptest::collection::vec(
                (-5000i32..5000, -5000i32..5000, 0u32..10_000, 0u32..10_000, 1u32..4),
                1..6,
            ),
            high_dpi in any::<bool>(),
        ) {
            let displays: Vec<LocalDisplay> = displays
                .into_iter()
                .map(|(x, y, w, h, r)| display(x, y, w, h, PixelRatio::measure(1, r)))
                .collect();
            for m in display_control_monitors(&displays, 0, high_dpi) {
                prop_assert!((200..=8192).contains(&m.width), "{m:?}");
                prop_assert!((200..=8192).contains(&m.height), "{m:?}");
            }
        }

        /// A display whose window is past 8192 device pixels on a side is
        /// asked at its own ratio and scale, each side its device pixels
        /// held to 200..=8192 and the width then rounded down to even.
        #[test]
        fn a_display_too_large_is_clamped_at_its_own_scale(
            (w, h) in (1u32..12_000, 1u32..12_000),
            device in 1u32..5,
            window in 1u32..3,
        ) {
            let ratio = PixelRatio::measure(window, device);
            let d = display(0, 0, w, h, ratio);
            let device_side = |v: u32| ratio.device_offset(i32::try_from(v).unwrap());
            prop_assume!(device_side(w.max(h)) > 8192);
            let m = display_control_monitors(&[d], 0, true)[0];
            let clamped = |v: u32| device_side(v).clamp(200, 8192);
            prop_assert_eq!(i64::from(m.width), clamped(w) / 2 * 2, "{:?}", m);
            prop_assert_eq!(i64::from(m.height), clamped(h), "{:?}", m);
            prop_assert_eq!(m.scale, ratio.desktop_scale(), "{:?}", m);
        }

        /// No ratio a `PixelRatio` can hold, and no position, makes the
        /// placement panic, and a layout from them that `MonitorLayout::new`
        /// takes is still one grd takes.
        #[test]
        fn no_ratio_or_position_breaks_the_placement(
            desk in absurd_desk(),
            high_dpi in any::<bool>(),
        ) {
            let monitors = display_control_monitors(&desk, 0, high_dpi);
            if crate::MonitorLayout::new(&monitors).is_ok() {
                prop_assert_eq!(overlaps(&monitors), Vec::<(usize, usize)>::new());
            }
        }

        #[test]
        fn displays_apart_on_the_desk_are_apart_on_the_server(
            desk in arranged_desk(),
            primary in 0usize..6,
            high_dpi in any::<bool>(),
        ) {
            let monitors = display_control_monitors(&desk, primary, high_dpi);
            prop_assert_eq!(
                overlaps(&monitors),
                Vec::<(usize, usize)>::new(),
                "{:?} from {:?}",
                monitors,
                desk
            );
        }

        #[test]
        fn any_served_layout_gives_a_part_per_window_it_has(
            served in proptest::collection::vec(
                (any::<i32>(), any::<i32>(), any::<u32>(), any::<u32>()),
                0..6,
            ),
        ) {
            let requested = display_control_monitors(&[built_in()], 0, true);
            let served: Vec<MonitorArea> = served
                .into_iter()
                .map(|(l, t, w, h)| area(l, t, w, h, false))
                .collect();
            let parts = served_parts(&requested, &served);
            prop_assert_eq!(parts.len(), 1);
            prop_assert_eq!(parts[0].is_some(), !served.is_empty());
        }
    }

    // ---- every width even ---

    /// The external display on the two-display setup: 3840x1600 at 1x, right of the laptop's screen.
    fn lg() -> LocalDisplay {
        display(1800, 0, 3840, 1600, PixelRatio::ONE)
    }

    /// Use all screens with the tab on the laptop, its monitor `view` (a
    /// fullscreen tab's stage, or an ordinary window's room), and the
    /// companion fullscreen on the external display: item 5's and item 6's desk
    /// (`docs/design/2026-09-28-use-all-screens-window.md`).
    fn tab_on_the_laptop(view: (i32, i32, u32, u32)) -> [LocalDisplay; 2] {
        [
            LocalDisplay {
                bounds: (0, 0, 1800, 1169),
                window: view,
                ratio: PixelRatio::measure(1, 2),
            },
            lg(),
        ]
    }

    /// The other way round: the tab on the external display, its monitor `view`, and the
    /// companion fullscreen on the laptop below the notch.
    fn tab_on_the_lg(view: (i32, i32, u32, u32)) -> [LocalDisplay; 2] {
        [
            LocalDisplay {
                window: view,
                ..lg()
            },
            notched(),
        ]
    }

    /// Desks the tests above pin the placement on, and Use all screens'
    /// views on the two-display setup, at login and as item 7 follows them, as
    /// (displays, primary, high_dpi): every width in their layouts is even,
    /// which the test that uses them checks.
    fn even_desks() -> Vec<(Vec<LocalDisplay>, usize, bool)> {
        let external = display(1512, 0, 1920, 1080, PixelRatio::ONE);
        let mut desks = vec![
            (vec![notched()], 0, true),
            (vec![notched(), lg()], 0, true),
            (
                vec![
                    notched(),
                    display(-1020, -1600, 3840, 1600, PixelRatio::ONE),
                ],
                0,
                true,
            ),
            (vec![built_in(), external], 0, true),
            (vec![built_in(), external], 1, true),
            (vec![built_in(), external], 0, false),
            (
                vec![display(-1920, 0, 1920, 1080, PixelRatio::ONE), built_in()],
                1,
                true,
            ),
            (
                vec![
                    display(3432, 0, 1280, 1024, PixelRatio::ONE),
                    built_in(),
                    external,
                ],
                1,
                true,
            ),
            (
                vec![built_in(), display(5000, 300, 1280, 1024, PixelRatio::ONE)],
                0,
                true,
            ),
            (
                vec![
                    display(0, 0, 1920, 1080, PixelRatio::ONE),
                    display(1920, 0, 1000, 600, PixelRatio::measure(1, 2)),
                    display(0, 1080, 3000, 500, PixelRatio::ONE),
                ],
                0,
                true,
            ),
            (
                vec![
                    display(0, 0, 5120, 2880, PixelRatio::measure(1, 2)),
                    display(5120, 0, 150, 150, PixelRatio::ONE),
                ],
                0,
                true,
            ),
        ];
        for high_dpi in [true, false] {
            // Item 5's fullscreen tab under the session bar, item 6's
            // maximised window, spike 2's window and item 6's window under
            // 40 CSS px more of Chrome; then item 6's tab maximised on the external display.
            for view in [
                (0, 83, 1800, 1086),
                (0, 170, 1800, 999),
                (22, 192, 1200, 955),
                (0, 210, 1800, 959),
            ] {
                desks.push((tab_on_the_laptop(view).to_vec(), 0, high_dpi));
            }
            desks.push((tab_on_the_lg((1800, 161, 3840, 1439)).to_vec(), 0, high_dpi));
        }
        desks
    }

    /// The placement with no width rounded: what `display_control_monitors`
    /// makes legal.
    fn unrounded(desk: &[LocalDisplay], primary: usize, high_dpi: bool) -> Vec<Monitor> {
        place_monitors(desk, primary, high_dpi, |d| d.size(high_dpi))
    }

    #[test]
    fn where_every_width_is_even_rounding_changes_nothing() {
        for (desk, primary, high_dpi) in even_desks() {
            let asked = unrounded(&desk, primary, high_dpi);
            assert!(
                asked.iter().all(|m| m.width % 2 == 0),
                "a desk with an odd width: {asked:?}"
            );
            assert_eq!(
                display_control_monitors(&desk, primary, high_dpi),
                asked,
                "{desk:?}"
            );
        }
    }

    #[test]
    fn a_followed_window_asks_for_what_item_7_worked_out() {
        // docs/design/2026-09-29-use-all-screens-follow.md, "From the Desk,
        // by core's placement": spike 2's window, then item 6's window under
        // 40 CSS px more of Chrome, the monitor on the external display placed against the
        // tab's by the distance between the views' corners.
        let monitors = display_control_monitors(&tab_on_the_laptop((22, 192, 1200, 955)), 0, true);
        assert_eq!(
            monitors.iter().map(at).collect::<Vec<_>>(),
            [(0, 0, 2400, 1910, true), (2400, -384, 3840, 1600, false)]
        );
        assert_eq!(monitors[0].scale.map(|s| s.desktop()), Some(200));
        assert_eq!(monitors[1].scale, None);
        let monitors = display_control_monitors(&tab_on_the_laptop((0, 210, 1800, 959)), 0, true);
        assert_eq!(
            monitors.iter().map(at).collect::<Vec<_>>(),
            [(0, 0, 3600, 1918, true), (3600, -420, 3840, 1600, false)]
        );
    }

    #[test]
    fn an_odd_width_is_narrowed_and_its_neighbour_still_touches_it() {
        // With "Match display density" off, spike 2's room one CSS px wider:
        // MS-RDPEDISP 2.2.2.2.1 says Width "MUST NOT be an odd value", so the
        // tab's monitor is 1200, and the external display's is placed against the edge
        // asked for, not the window's. Rounded after placing, it would stay
        // at 1201 with a pixel's gap beside it.
        let desk = tab_on_the_laptop((22, 192, 1201, 955));
        assert_eq!(
            display_control_monitors(&desk, 0, false)
                .iter()
                .map(at)
                .collect::<Vec<_>>(),
            [(0, 0, 1200, 955, true), (1200, -192, 3840, 1600, false)]
        );
    }

    #[test]
    fn a_display_that_touches_nothing_goes_right_of_the_narrowed_edge() {
        // "Right of everything" is measured by the sizes asked for, as a
        // neighbour's place is: from 1200, not the window's 1201. A pixel's
        // gap would not trouble grd, but it would be a column of the desktop
        // that no window shows.
        let desk = [
            display(0, 0, 1201, 800, PixelRatio::ONE),
            display(5000, 300, 1280, 1024, PixelRatio::ONE),
        ];
        assert_eq!(
            display_control_monitors(&desk, 0, false)
                .iter()
                .map(at)
                .collect::<Vec<_>>(),
            [(0, 0, 1200, 800, true), (1200, 0, 1280, 1024, false)]
        );
    }

    #[test]
    fn a_monitor_left_of_a_narrowed_one_stays_where_it_was() {
        // The tab on the external display, its room 1921 wide, with the laptop's monitor
        // to its left: placed against the tab's left edge, which the
        // rounding does not move.
        let monitors = display_control_monitors(&tab_on_the_lg((2000, 200, 1921, 1000)), 0, true);
        assert_eq!(
            monitors.iter().map(at).collect::<Vec<_>>(),
            [(0, 0, 1920, 1000, true), (-3600, -161, 3600, 2260, false)]
        );
        // And a narrowed monitor left of the primary ends where it starts.
        let desk = [
            display(0, 0, 1920, 1080, PixelRatio::ONE),
            display(-1001, 0, 1001, 800, PixelRatio::ONE),
        ];
        assert_eq!(
            at(&display_control_monitors(&desk, 0, false)[1]),
            (-1000, 0, 1000, 800, false)
        );
    }

    #[test]
    fn a_chain_is_placed_against_the_narrowed_edges() {
        // Found by displays_apart_on_the_desk_are_apart_on_the_server: the
        // last display is 463 points and so 1389 pixels tall, 1387 of them
        // above the primary's top, and landed 2 pixels into the fourth. Its
        // primary is 1959 wide: the monitor right of it starts at 1958, and
        // the 300% one that would have landed on that one is moved past it
        // from there.
        let x3 = PixelRatio::measure(1, 3);
        let desk = [
            display(0, 0, 1959, 100, PixelRatio::ONE),
            display(-100, 2691, 100, 100, PixelRatio::ONE),
            display(-100, 0, 100, 100, PixelRatio::ONE),
            display(1959, 0, 100, 100, PixelRatio::ONE),
            display(1959, -1387, 100, 463, x3),
        ];
        let monitors = display_control_monitors(&desk, 0, true);
        assert_eq!(
            monitors.iter().map(at).collect::<Vec<_>>(),
            [
                (0, 0, 1958, 200, true),
                (-200, 2691, 200, 200, false),
                (-200, 0, 200, 200, false),
                (1958, 0, 200, 200, false),
                (2158, -1387, 300, 1389, false),
            ]
        );
    }

    /// What gnome-remote-desktop's display control sends: 16 monitors and
    /// 2^30 square pixels (`docs/testing/test-server.md`).
    fn grd_caps() -> crate::protocol::rdpedisp::DisplayCaps {
        crate::protocol::rdpedisp::DisplayCaps {
            max_monitors: 16,
            max_area_a: 8192,
            max_area_b: 8192,
        }
    }

    proptest! {
        /// Each monitor is the unrounded placement's made legal for
        /// MS-RDPEDISP, and on a desk whose unrounded layout has no odd
        /// width, where that changes no size, it is that monitor in that
        /// place. Small desks are in the mix because they are the ones likely
        /// to have no odd width: with them, about half the cases reach the
        /// equality.
        #[test]
        fn display_control_is_the_unrounded_placement_wherever_no_width_is_odd(
            desk in prop_oneof![
                grown_desk(1..4, 0..10_000),
                grown_desk(1..20, 0..10_000),
                scattered_desk(),
                absurd_desk(),
            ],
            primary in 0usize..20,
            high_dpi in any::<bool>(),
        ) {
            let asked = unrounded(&desk, primary, high_dpi);
            let control = display_control_monitors(&desk, primary, high_dpi);
            prop_assert_eq!(control.len(), asked.len());
            for (c, a) in control.iter().zip(&asked) {
                prop_assert_eq!((c.width, c.height), nearest_legal_size(a.width, a.height));
                prop_assert_eq!((c.primary, c.scale), (a.primary, a.scale));
            }
            if asked.iter().all(|m| m.width % 2 == 0) {
                prop_assert_eq!(&control, &asked);
            }
        }

        /// Two displays that share an edge on the desk, at a ratio of 1, where
        /// the placement has nothing to scale and nothing to clear, share it
        /// on the server however odd their widths and whichever is the
        /// primary. On a crowded desk "touching is kept" is not the rule:
        /// `clear_of` may put a display elsewhere once the sizes shrink, so
        /// the property keeps to the case the rounding is about. `along`
        /// picks an offset at which the edges overlap by a pixel or more,
        /// since displays that meet at a corner touch on two sides at once.
        #[test]
        fn two_displays_that_share_an_edge_still_share_it_when_narrowed(
            (w0, h0, w1, h1) in (1u32..10_000, 1u32..10_000, 1u32..10_000, 1u32..10_000),
            side in 0u8..4,
            along in any::<proptest::sample::Index>(),
            primary in 0usize..2,
            high_dpi in any::<bool>(),
        ) {
            let i = |v: u32| v as i32;
            let (lo, hi) = if side < 2 { (1 - i(h1), i(h0)) } else { (1 - i(w1), i(w0)) };
            let along = lo + along.index((hi - lo) as usize) as i32;
            let (x, y) = match side {
                0 => (i(w0), along),
                1 => (-i(w1), along),
                2 => (along, i(h0)),
                _ => (along, -i(h1)),
            };
            let desk = [
                display(0, 0, w0, h0, PixelRatio::ONE),
                display(x, y, w1, h1, PixelRatio::ONE),
            ];
            let m = display_control_monitors(&desk, primary, high_dpi);
            let right = |m: &Monitor| i64::from(m.left) + i64::from(m.width);
            let bottom = |m: &Monitor| i64::from(m.top) + i64::from(m.height);
            let shared = match side {
                0 => i64::from(m[1].left) == right(&m[0]),
                1 => right(&m[1]) == i64::from(m[0].left),
                2 => i64::from(m[1].top) == bottom(&m[0]),
                _ => bottom(&m[1]) == i64::from(m[0].top),
            };
            prop_assert!(shared, "side {}: {:?}", side, m);
        }

        /// Whatever the displays, the layout is one MS-RDPEDISP 2.2.2.2.1
        /// and gnome-remote-desktop take mid-session: every width even,
        /// every side in 200..=8192, one primary at (0, 0), and, in any
        /// layout `MonitorLayout::new` accepts, no two monitors overlapping
        /// and a PDU `build_monitor_layout` builds under grd's caps.
        /// `MonitorLayout::new` refuses one only for more than 16 monitors or
        /// a union past 32,766 either way.
        #[test]
        fn any_displays_give_a_layout_display_control_takes(
            desk in prop_oneof![grown_desk(1..20, 0..10_000), scattered_desk(), absurd_desk()],
            primary in 0usize..20,
            high_dpi in any::<bool>(),
        ) {
            let monitors = display_control_monitors(&desk, primary, high_dpi);
            prop_assert_eq!(monitors.len(), desk.len());
            let primaries: Vec<_> = monitors.iter().filter(|m| m.primary).collect();
            prop_assert_eq!(primaries.len(), 1);
            prop_assert_eq!((primaries[0].left, primaries[0].top), (0, 0));
            for m in &monitors {
                prop_assert!(m.width % 2 == 0, "{m:?}");
                prop_assert!((200..=8192).contains(&m.width), "{m:?}");
                prop_assert!((200..=8192).contains(&m.height), "{m:?}");
            }
            match crate::MonitorLayout::new(&monitors) {
                Ok(_) => {
                    prop_assert_eq!(overlaps(&monitors), Vec::<(usize, usize)>::new());
                    let built = crate::protocol::rdpedisp::build_monitor_layout(
                        &monitors,
                        &grd_caps(),
                    );
                    prop_assert!(built.is_ok(), "{:?}: {:?}", built, monitors);
                }
                Err(e) => {
                    let edge = |f: fn(&Monitor) -> i64| monitors.iter().map(f);
                    let width = edge(|m| i64::from(m.left) + i64::from(m.width)).max().unwrap_or(0)
                        - edge(|m| i64::from(m.left)).min().unwrap_or(0);
                    let height = edge(|m| i64::from(m.top) + i64::from(m.height)).max().unwrap_or(0)
                        - edge(|m| i64::from(m.top)).min().unwrap_or(0);
                    prop_assert!(
                        monitors.len() > 16 || width > 32_766 || height > 32_766,
                        "{e}: {monitors:?}"
                    );
                }
            }
        }
    }

    /// A Mac laptop with the external display beside it, measured 2026-09-24 with native
    /// full-screen windows: the Retina window below the notch, 1800x1130
    /// points in 3600x2260 pixels, and the external display window at 1x.
    fn desk() -> [WindowGeometry; 2] {
        [
            WindowGeometry {
                bounds: (0, 39, 1800, 1130),
                pointer_space: (3600, 2260),
            },
            WindowGeometry {
                bounds: (1800, 0, 3840, 1600),
                pointer_space: (3840, 1600),
            },
        ]
    }

    #[test]
    fn a_drag_past_the_edge_lands_in_the_window_it_is_over() {
        // Held in the Retina window, the pointer 100 points into the external display: the
        // Retina window reports x = 3800 of its own pixels.
        assert_eq!(retarget_pointer(&desk(), 0, 3800, 200), (1, 100, 139));
    }

    #[test]
    fn and_back_again_at_the_other_windows_scale() {
        // Held in the external display window, the pointer 100 points back into the Retina
        // one: 1700 of its points, 3400 of its pixels.
        assert_eq!(retarget_pointer(&desk(), 1, -100, 139), (0, 3400, 200));
    }

    #[test]
    fn a_position_inside_its_own_window_stays_there() {
        assert_eq!(retarget_pointer(&desk(), 0, 10, 20), (0, 10, 20));
        assert_eq!(retarget_pointer(&desk(), 1, 3839, 1599), (1, 3839, 1599));
        // Untouched, not rounded through points: on the Retina window those
        // are two pixels each, and the odd ones and the last column and row
        // could never be reached.
        assert_eq!(retarget_pointer(&desk(), 0, 11, 21), (0, 11, 21));
        assert_eq!(retarget_pointer(&desk(), 0, 3599, 2259), (0, 3599, 2259));
    }

    #[test]
    fn a_position_over_no_window_stays_with_the_one_that_reported_it() {
        // Below the Retina window, where no window is: clamped there later.
        assert_eq!(retarget_pointer(&desk(), 0, 100, 5000), (0, 100, 5000));
        assert_eq!(retarget_pointer(&desk(), 9, 1, 2), (9, 1, 2));
    }

    #[test]
    fn a_window_taller_than_an_i64_can_scale_is_not_an_overflow() {
        // Found by desktop_point's property. Window 1 has no pointer space,
        // so its (0, 0) is taken as the point (i32::MAX, i32::MAX), which is
        // 2^31 + 2 rows into window 0; 2^31 + 2 rows times window 0's 2^32 - 1
        // pointer rows is past i64::MAX. No real window is 4 billion points
        // tall, but a debug build panicked and a release build wrapped.
        let windows = [
            WindowGeometry {
                bounds: (i32::MAX, -3, 43_855_885, u32::MAX),
                pointer_space: (0, u32::MAX),
            },
            WindowGeometry {
                bounds: (i32::MAX, i32::MAX, 0, 0),
                pointer_space: (0, 1),
            },
        ];
        assert_eq!(retarget_pointer(&windows, 1, 0, 0), (0, 0, i32::MAX));
    }

    proptest! {
        #[test]
        fn any_position_is_retargeted_without_panicking(
            from in 0usize..3, x in any::<i32>(), y in any::<i32>(),
        ) {
            let (to, _, _) = retarget_pointer(&desk(), from, x, y);
            prop_assert!(to < 2 || to == from);
        }
    }

    /// The two-display setup as the server answered it (2026-09-24): the Retina monitor
    /// below the external display's top by the notch's 78 pixels.
    fn served_desk() -> [DesktopPart; 2] {
        [
            DesktopPart {
                origin: (0, 78),
                size: (3600, 2260),
            },
            DesktopPart {
                origin: (3600, 0),
                size: (3840, 1600),
            },
        ]
    }

    #[test]
    fn the_window_under_a_desktop_position_is_the_part_holding_it() {
        let parts = served_desk();
        assert_eq!(window_at(&parts, (100, 100)), Some(0));
        assert_eq!(window_at(&parts, (3599, 2337)), Some(0), "the last pixel");
        assert_eq!(
            window_at(&parts, (3600, 0)),
            Some(1),
            "the first of the next"
        );
        assert_eq!(
            window_at(&parts, (100, 20)),
            None,
            "above the Retina, left of the external display"
        );
        assert_eq!(window_at(&parts, (7440, 0)), None, "past the right edge");
    }

    #[test]
    fn a_part_holds_its_half_open_rectangle_wherever_it_lies() {
        // A picture's origin can be left of or above the desktop's corner,
        // or past the u16 range a desktop position has, as window_at's
        // positions never are.
        let above_left = DesktopPart {
            origin: (-100, -50),
            size: (200, 100),
        };
        assert!(above_left.holds((-100, -50)), "its origin");
        assert!(above_left.holds((99, 49)), "its last pixel");
        assert!(!above_left.holds((100, 0)), "its right edge is the next's");
        assert!(!above_left.holds((0, 50)), "and so is its bottom edge");
        assert!(!above_left.holds((-101, 0)));
        let far = DesktopPart {
            origin: (65_500, 0),
            size: (100, 10),
        };
        assert!(far.holds((65_599, 9)), "past the u16 range");
        let ends = DesktopPart {
            origin: (i32::MAX, i32::MIN),
            size: (u16::MAX, u16::MAX),
        };
        assert!(ends.holds((i64::from(i32::MAX) + 65_534, i64::from(i32::MIN))));
        assert!(!ends.holds((i64::from(i32::MAX) + 65_535, i64::from(i32::MIN))));
        let empty = DesktopPart {
            origin: (5, 5),
            size: (0, 0),
        };
        assert!(!empty.holds((5, 5)), "a part with no size holds nothing");
    }

    // ---- Viewport: a window's pointer space onto the desktop drawn there ---

    #[test]
    fn a_stretched_desktop_takes_the_same_share_of_it() {
        // The window bigger than the desktop while a resize waits for the
        // server, with the old desktop stretched over it.
        let view = Viewport::new((2560, 1600), (1280, 800));
        assert_eq!(view.to_desktop(1000, 600), (500, 300));
        assert_eq!(view.to_desktop(2559, 1599), (1279, 799), "the last pixel");
        assert_eq!(view.desktop(), (1280, 800));
    }

    #[test]
    fn a_scaled_position_rounds_toward_zero() {
        // Toward zero: 2.5 is pixel 2, and -1.5 is -1 where flooring would
        // give -2.
        let view = Viewport::new((2, 2), (5, 5));
        assert_eq!(view.to_desktop(1, 1), (2, 2));
        let view = Viewport::new((2560, 1600), (1280, 800));
        assert_eq!(view.to_desktop(-3, -1), (-1, 0));
    }

    #[test]
    fn a_position_is_not_clamped_yet() {
        // Past the edge while a button is held: the part it goes to clamps.
        let view = Viewport::unscaled((1280, 800));
        assert_eq!(view.to_desktop(-5, 70_000), (-5, 70_000));
        assert_eq!(view.desktop(), (1280, 800));
    }

    #[test]
    fn a_pointer_space_of_nothing_passes_positions_through() {
        // A window that could not say its size: nothing to scale by.
        let view = Viewport::new((0, 0), (1280, 800));
        assert_eq!(view.to_desktop(10, 20), (10, 20));
    }

    #[test]
    fn a_scaled_position_saturates_at_the_i32_range() {
        let view = Viewport::new((1, 1), (u16::MAX, u16::MAX));
        assert_eq!(view.to_desktop(i32::MAX, i32::MIN), (i32::MAX, i32::MIN));
    }

    // ---- DesktopPart: a position in a window's part, on the whole desktop --

    #[test]
    fn a_position_is_held_to_the_part_not_wrapped() {
        // While a button is held the pointer can be past the window's edge,
        // and -1 as a u16 would be the far column.
        let lg = served_desk()[1];
        assert_eq!(lg.clamp(10, 20), (10, 20));
        assert_eq!(lg.clamp(3839, 1599), (3839, 1599), "the last pixel");
        assert_eq!(lg.clamp(3840, 1600), (3839, 1599));
        assert_eq!(lg.clamp(-5, 70_000), (0, 1599));
        assert_eq!(lg.clamp(i32::MIN, i32::MAX), (0, 1599));
    }

    #[test]
    fn an_empty_part_has_only_its_origin() {
        let empty = DesktopPart {
            origin: (5, 5),
            size: (0, 0),
        };
        assert_eq!(empty.clamp(10, -10), (0, 0));
    }

    #[test]
    fn a_shift_adds_the_origin_and_stops_at_the_wires_range() {
        // xPos and yPos are 16-bit unsigned, from the desktop's top-left
        // corner (MS-RDPBCGR 2.2.8.1.1.3.1.1.3).
        assert_eq!(served_desk()[1].shift((100, 139)), (3700, 139));
        assert_eq!(served_desk()[0].shift((21, 41)), (21, 119));
        let far = DesktopPart {
            origin: (65_500, -5),
            size: (100, 100),
        };
        assert_eq!(far.shift((100, 0)), (u16::MAX, 0));
    }

    #[test]
    fn a_point_is_clamped_to_the_part_and_then_shifted() {
        let [retina, lg] = served_desk();
        assert_eq!(retina.point(21, 41), (21, 119));
        assert_eq!(
            lg.point(-10, 5000),
            (3600, 1599),
            "the external display's bottom-left"
        );
        assert_eq!(retina.point(4000, -1), (3599, 78), "the Retina's top-right");
    }

    // ---- desktop_point: a pointer event onto the whole desktop -------------

    /// Any `i32`, and often one at an end of the range or next to zero,
    /// where the arithmetic is tightest and a uniform draw seldom lands.
    fn edgy_i32() -> impl Strategy<Value = i32> {
        prop_oneof![any::<i32>(), Just(i32::MIN), Just(i32::MAX), -2i32..=2]
    }

    /// Likewise for a `u32`.
    fn edgy_u32() -> impl Strategy<Value = u32> {
        prop_oneof![any::<u32>(), Just(u32::MAX), 0u32..=2]
    }

    /// The two-display setup's windows, each served the monitor it asked for.
    fn served() -> [Option<DesktopPart>; 2] {
        served_desk().map(Some)
    }

    #[test]
    fn a_drag_past_the_edge_lands_on_the_monitor_it_is_over() {
        // Held in the Retina window, 100 points into the external display, which starts at
        // x = 3600 on the desktop.
        assert_eq!(
            desktop_point(&desk(), &served(), 0, 3800, 200),
            Some((1, 3700, 139))
        );
    }

    #[test]
    fn and_back_onto_the_first_monitor_below_the_notch() {
        // Held in the external display window, 100 points back into the Retina one, whose
        // monitor is 78 pixels below the desktop's top.
        assert_eq!(
            desktop_point(&desk(), &served(), 1, -100, 139),
            Some((0, 3400, 278))
        );
    }

    #[test]
    fn a_position_in_its_own_window_is_moved_by_the_part_alone() {
        assert_eq!(
            desktop_point(&desk(), &served(), 0, 21, 41),
            Some((0, 21, 119))
        );
    }

    #[test]
    fn a_position_over_no_window_stops_at_the_edge_of_its_own() {
        // Below the Retina window, where no window is: its last row.
        assert_eq!(
            desktop_point(&desk(), &served(), 0, 200, 2400),
            Some((0, 200, 2337))
        );
    }

    #[test]
    fn a_window_the_server_gave_no_monitor_has_no_point() {
        let parts = [served()[0], None];
        assert_eq!(desktop_point(&desk(), &parts, 1, 10, 20), None);
        assert_eq!(
            desktop_point(&desk(), &served(), 2, 10, 20),
            None,
            "nor a window past the list"
        );
    }

    #[test]
    fn a_window_the_server_gave_no_monitor_has_no_point_past_its_edge_either() {
        // Held in a Retina window that shows nothing, 100 points into the
        // served EXT: a point would be a move from a blank screen, or the
        // release of a press that never went out.
        let parts = [None, served()[1]];
        assert_eq!(desktop_point(&desk(), &parts, 0, 3800, 200), None);
        let parts = [served()[0], None];
        assert_eq!(
            desktop_point(&desk(), &parts, 1, -100, 139),
            None,
            "nor from an unserved EXT back over the Retina"
        );
    }

    #[test]
    fn a_drag_onto_a_window_with_no_monitor_stops_at_the_edge_of_its_own() {
        // Held in the Retina window, 100 points into an external display window the
        // server gave no monitor: nothing is drawn there, so the position
        // stays with the Retina window as one over no window does, and a
        // release there still has a pixel to go out at, the Retina
        // monitor's last column.
        let unserved = [served()[0], None];
        assert_eq!(
            desktop_point(&desk(), &unserved, 0, 3800, 200),
            Some((0, 3599, 278))
        );
        assert_eq!(
            desktop_point(&desk(), &served()[..1], 0, 3800, 200),
            Some((0, 3599, 278)),
            "nor onto one past the parts"
        );
    }

    #[test]
    fn a_part_served_at_half_the_pointer_space_halves_the_position() {
        // The external display's window given a monitor half the size of its pointer
        // space: the part is stretched over the window, the pointer with it.
        let half = DesktopPart {
            origin: (3600, 0),
            size: (1920, 800),
        };
        let parts = [served()[0], Some(half)];
        assert_eq!(
            desktop_point(&desk(), &parts, 1, 1000, 600),
            Some((1, 4100, 300))
        );
        assert_eq!(
            desktop_point(&desk(), &parts, 1, 3839, 1599),
            Some((1, 5519, 799)),
            "the last pixel"
        );
    }

    #[test]
    fn a_part_larger_than_the_pointer_space_is_reached_to_its_last_pixel() {
        // The external display's window given a monitor twice its pointer space, as when
        // the server chose a bigger size than was asked or a resize has not
        // been answered yet. The position is scaled onto the part before it
        // is clamped: clamped first, to the window's last pixel, it would
        // scale to one short of the part's, and a drag past the edge could
        // never reach the monitor's last column or row.
        let double = DesktopPart {
            origin: (3600, 0),
            size: (7680, 3200),
        };
        let parts = [served()[0], Some(double)];
        assert_eq!(
            desktop_point(&desk(), &parts, 1, 1920, 800),
            Some((1, 7440, 1600))
        );
        assert_eq!(
            desktop_point(&desk(), &parts, 1, 3900, 1700),
            Some((1, 11_279, 3199)),
            "past the far edge"
        );
    }

    proptest! {
        /// No windows, parts, index or position make the mapping panic, a
        /// position it gives comes from a window that has a part, and it is
        /// on its window's part: in the part's rectangle as far as the
        /// wire's `u16` range reaches, and at the origin of a part with no
        /// size.
        #[test]
        fn any_pointer_event_lands_in_its_part_or_nowhere(
            windows in proptest::collection::vec(
                (edgy_i32(), edgy_i32(), edgy_u32(), edgy_u32(), edgy_u32(), edgy_u32()),
                0..4,
            ),
            parts in proptest::collection::vec(
                proptest::option::of((edgy_i32(), edgy_i32(), any::<u16>(), any::<u16>())),
                0..4,
            ),
            from in 0usize..5,
            x in edgy_i32(),
            y in edgy_i32(),
        ) {
            let windows: Vec<WindowGeometry> = windows
                .into_iter()
                .map(|(wx, wy, ww, wh, sw, sh)| WindowGeometry {
                    bounds: (wx, wy, ww, wh),
                    pointer_space: (sw, sh),
                })
                .collect();
            let parts: Vec<Option<DesktopPart>> = parts
                .into_iter()
                .map(|p| p.map(|(ox, oy, w, h)| DesktopPart { origin: (ox, oy), size: (w, h) }))
                .collect();
            if let Some((to, px, py)) = desktop_point(&windows, &parts, from, x, y) {
                prop_assert!(from < windows.len(), "from {} is no window", from);
                prop_assert!(
                    parts.get(from).copied().flatten().is_some(),
                    "window {} it came from has no part", from
                );
                prop_assert!(to < windows.len());
                let part = parts.get(to).copied().flatten();
                prop_assert!(part.is_some(), "window {} has no part", to);
                let part = part.unwrap_or(DesktopPart { origin: (0, 0), size: (0, 0) });
                let on = |v: u16, origin: i32, size: u16| {
                    let wire = |v: i64| v.clamp(0, i64::from(u16::MAX));
                    let first = i64::from(origin);
                    let last = first + i64::from(size.max(1)) - 1;
                    (wire(first)..=wire(last)).contains(&i64::from(v))
                };
                prop_assert!(on(px, part.origin.0, part.size.0), "{} in {:?}", px, part);
                prop_assert!(on(py, part.origin.1, part.size.1), "{} in {:?}", py, part);
            }
        }
    }

    // ---- picture_clip: what a picture paints, and the part that draws it --
    //
    // The pins began as the page's `surfaceClip` tests, the canvas there
    // being the desktop here, when the page's copy of this rule moved onto
    // it (R10 of `docs/design/2026-10-02-page-geometry-onto-core.md`, whose
    // one change for the page, a visible side of 0, says so where it is
    // pinned).

    fn rect(x: i32, y: i32, width: u16, height: u16) -> DesktopPart {
        DesktopPart {
            origin: (x, y),
            size: (width, height),
        }
    }

    fn painted(part: Option<usize>, area: DesktopPart) -> Option<PictureClip> {
        Some(PictureClip { part, area })
    }

    #[test]
    fn a_part_keeps_what_of_a_picture_falls_in_it() {
        let right = rect(1280, 0, 1280, 800);
        assert_eq!(
            right.clip((1200, -10), (200, 100)),
            Some(rect(1280, 0, 120, 90))
        );
        assert_eq!(
            right.clip((1280, 0), (1280, 832)),
            Some(right),
            "a padded surface's rows past the part"
        );
        assert_eq!(right.clip((2560, 0), (10, 10)), None, "at its far edge");
        assert_eq!(right.clip((1000, 0), (280, 10)), None, "up to its origin");
        assert_eq!(right.clip((1300, 10), (0, 10)), None, "a side of 0");
        assert_eq!(rect(5, 5, 0, 0).clip((0, 0), (10, 10)), None, "no part");
    }

    #[test]
    fn a_clip_at_the_ends_of_the_range_does_not_overflow() {
        assert_eq!(
            rect(0, 0, 10, 10).clip((i32::MIN, i32::MIN), (u32::MAX, u32::MAX)),
            Some(rect(0, 0, 10, 10))
        );
        assert_eq!(
            rect(i32::MAX - 5, 0, 100, 1).clip((i32::MAX, 0), (u32::MAX, 1)),
            Some(rect(i32::MAX, 0, 95, 1))
        );
        assert_eq!(
            rect(i32::MIN, 0, u16::MAX, 1).clip((i32::MIN, 0), (u32::MAX, 1)),
            Some(rect(i32::MIN, 0, u16::MAX, 1))
        );
    }

    #[test]
    fn a_picture_is_kept_to_its_surface_and_to_the_desktop() {
        // One 1280x800 monitor, whose surface grd pads to 832 rows, a
        // multiple of 64.
        assert_eq!(
            picture_clip(&[], (1280, 800), (0, 0), (1280, 832)),
            painted(None, rect(0, 0, 1280, 800))
        );
        // H.264 codes whole macroblocks, so 1800x2098 decodes to 1808x2112;
        // the visible size is the surface's.
        assert_eq!(
            picture_clip(&[], (3600, 2112), (0, 0), (1800, 2098)),
            painted(None, rect(0, 0, 1800, 2098))
        );
        // A second monitor beside the first, whose surface is shorter.
        assert_eq!(
            picture_clip(&[], (2560, 800), (1280, 0), (1280, 720)),
            painted(None, rect(1280, 0, 1280, 720))
        );
        assert_eq!(
            picture_clip(&[], (2560, 800), (2000, 0), (1280, 832)),
            painted(None, rect(2000, 0, 560, 800)),
            "past the right edge"
        );
        // R10's first case: past the top left, the share on the desktop, as
        // the page's clip gave.
        assert_eq!(
            picture_clip(&[], (1280, 800), (-16, -8), (1280, 832)),
            painted(None, rect(0, 0, 1264, 800)),
            "past the top left"
        );
        assert_eq!(
            picture_clip(&[], (2560, 800), (2560, 0), (1280, 832)),
            None,
            "wholly off the desktop"
        );
        assert_eq!(
            picture_clip(&[], (0, 0), (0, 0), (1280, 832)),
            None,
            "a desktop of no size"
        );
    }

    #[test]
    fn a_picture_with_no_visible_size_paints_nothing() {
        // R10's second case, changed on purpose: the page kept a surface of
        // no known size to the decoded picture (1280x800 of it here). In core
        // a visible side of 0 means none of the picture lies on its surface:
        // an access unit has its surface's size.
        for visible in [(0, 0), (1280, 0), (0, 832)] {
            assert_eq!(
                picture_clip(&[], (1280, 800), (0, 0), visible),
                None,
                "{visible:?}"
            );
            let whole = [Some(rect(0, 0, 1280, 800))];
            assert_eq!(picture_clip(&whole, (1280, 800), (0, 0), visible), None);
        }
    }

    #[test]
    fn a_padded_surface_is_kept_to_its_monitor_beside_a_taller_one() {
        // 1280x720 on the left and 1280x800 on the right: grd pads each to a
        // multiple of 64 rows (768 and 832) in an unmapped surface it copies
        // into place, and the visible size is the padded one.
        let parts = [Some(rect(0, 0, 1280, 720)), Some(rect(1280, 0, 1280, 800))];
        assert_eq!(
            picture_clip(&[], (2560, 800), (0, 0), (1280, 768)),
            painted(None, rect(0, 0, 1280, 768)),
            "without the parts its 48 padding rows paint below the monitor"
        );
        assert_eq!(
            picture_clip(&parts, (2560, 800), (0, 0), (1280, 768)),
            painted(Some(0), rect(0, 0, 1280, 720))
        );
        assert_eq!(
            picture_clip(&parts, (2560, 800), (1280, 0), (1280, 832)),
            painted(Some(1), rect(1280, 0, 1280, 800)),
            "the right monitor's picture, at its part's origin and not the left one's edge"
        );
    }

    #[test]
    fn a_padded_surface_is_kept_off_the_monitor_below_it() {
        // Stacked, the top monitor's padding rows are the bottom monitor's
        // top rows, and whichever surface is drawn last would win them.
        let parts = [Some(rect(0, 0, 1280, 720)), Some(rect(0, 720, 1280, 800))];
        assert_eq!(
            picture_clip(&[], (1280, 1520), (0, 0), (1280, 768)),
            painted(None, rect(0, 0, 1280, 768))
        );
        assert_eq!(
            picture_clip(&parts, (1280, 1520), (0, 0), (1280, 768)),
            painted(Some(0), rect(0, 0, 1280, 720))
        );
        assert_eq!(
            picture_clip(&parts, (1280, 1520), (0, 720), (1280, 832)),
            painted(Some(1), rect(0, 720, 1280, 800))
        );
    }

    #[test]
    fn a_monitor_the_server_did_not_serve_is_passed_over() {
        // A monitor asked for and not given: a picture where it would have
        // been is cut to the desktop, as with no parts, and is no part's.
        let parts = [None, Some(rect(1280, 0, 1280, 800))];
        assert_eq!(
            picture_clip(&parts, (2560, 800), (0, 0), (1280, 768)),
            picture_clip(&[], (2560, 800), (0, 0), (1280, 768))
        );
        assert_eq!(
            picture_clip(&parts, (2560, 800), (0, 0), (1280, 768)),
            painted(None, rect(0, 0, 1280, 768))
        );
        assert_eq!(
            picture_clip(&parts, (2560, 800), (1280, 0), (1280, 832)),
            painted(Some(1), rect(1280, 0, 1280, 800))
        );
    }

    #[test]
    fn no_part_holding_the_origin_or_one_that_is_the_whole_desktop_changes_nothing() {
        // Parts that overlap the picture without holding its origin are
        // other monitors', no reason to clip; one monitor whose part is the
        // whole desktop, as grd's is, holds the origin and cuts nothing.
        let alone = picture_clip(&[], (1280, 800), (0, 0), (1280, 832));
        let elsewhere = [
            Some(rect(1, 0, 600, 600)),
            Some(rect(0, 1, 600, 600)),
            Some(rect(100, 100, 2000, 2000)),
        ];
        let with_none = [None, elsewhere[0], elsewhere[1], elsewhere[2]];
        for parts in [&[][..], &[None], &[None, None], &elsewhere, &with_none] {
            assert_eq!(
                picture_clip(parts, (1280, 800), (0, 0), (1280, 832)),
                alone,
                "{parts:?}"
            );
        }
        assert_eq!(
            picture_clip(
                &[Some(rect(0, 0, 1280, 800))],
                (1280, 800),
                (0, 0),
                (1280, 832)
            ),
            painted(Some(0), rect(0, 0, 1280, 800))
        );
    }

    #[test]
    fn a_part_reaching_past_the_desktop_is_the_bound_of_what_it_holds() {
        // The desktop bounds only a picture no part holds; a window per part
        // shows a part whole, and a canvas the size of the desktop cuts
        // what lies past it.
        let parts = [Some(rect(-100, 0, 1380, 800))];
        assert_eq!(
            picture_clip(&parts, (1280, 800), (-50, 0), (1280, 800)),
            painted(Some(0), rect(-50, 0, 1280, 800))
        );
    }

    /// The part a picture belongs to, by the rule written out: the first
    /// served part whose half-open rectangle holds its origin.
    fn home_of(parts: &[Option<DesktopPart>], (x, y): (i32, i32)) -> Option<usize> {
        let (x, y) = (i64::from(x), i64::from(y));
        parts.iter().position(|p| {
            p.is_some_and(|p| {
                let (ox, oy) = (i64::from(p.origin.0), i64::from(p.origin.1));
                ox <= x && x < ox + i64::from(p.size.0) && oy <= y && y < oy + i64::from(p.size.1)
            })
        })
    }

    /// `[start, end)` of what two spans, each `(start, length)`, share; empty
    /// when `end <= start`.
    fn shared(a: (i64, i64), b: (i64, i64)) -> (i64, i64) {
        (a.0.max(b.0), (a.0 + a.1).min(b.0 + b.1))
    }

    /// Mostly near a desktop of a few thousand pixels, now and then at an
    /// end of the range.
    fn near() -> impl Strategy<Value = i32> {
        prop_oneof![4 => -300i32..4400, 1 => edgy_i32()]
    }

    fn side() -> impl Strategy<Value = u16> {
        prop_oneof![4 => 0u16..4400, 1 => any::<u16>()]
    }

    fn length() -> impl Strategy<Value = u32> {
        prop_oneof![4 => 0u32..4400, 1 => edgy_u32()]
    }

    /// A desktop position, mostly where [`near`] puts the parts.
    fn on_or_past() -> impl Strategy<Value = u16> {
        prop_oneof![4 => 0u16..4400, 1 => any::<u16>()]
    }

    /// Parts near a desktop of a few thousand pixels, overlapping or not and
    /// served or not, or as often a served two-monitor layout.
    fn any_parts() -> impl Strategy<Value = Vec<Option<DesktopPart>>> {
        let anywhere = proptest::collection::vec(
            proptest::option::weighted(
                0.8,
                (near(), near(), side(), side()).prop_map(|(x, y, w, h)| rect(x, y, w, h)),
            ),
            0..5,
        );
        prop_oneof![
            anywhere,
            two_monitors().prop_map(|(_, parts)| parts.to_vec())
        ]
    }

    /// An origin from `elsewhere`, or as often one on or beside an edge of
    /// one of the served `parts`: on each axis the pixel before the part, its
    /// first, its last or its far edge. The far edge is the border two
    /// touching parts share, which the half-open rule gives the second, and
    /// a part's first pixel is where grd places every picture; a uniform
    /// draw over a few thousand pixels lands on a given one about once in
    /// 4,500 a side, so without these a far edge taken as held passed every
    /// property in most runs, caught by the pins alone.
    fn origin_or_edge(
        parts: &[Option<DesktopPart>],
        elsewhere: BoxedStrategy<(i32, i32)>,
    ) -> BoxedStrategy<(i32, i32)> {
        fn edges(start: i32, size: u16) -> Vec<i32> {
            let (start, end) = (i64::from(start), i64::from(start) + i64::from(size));
            [start - 1, start, end - 1, end]
                .map(|v| i32::try_from(v.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap())
                .to_vec()
        }
        let served: Vec<DesktopPart> = parts.iter().flatten().copied().collect();
        if served.is_empty() {
            return elsewhere;
        }
        let at_an_edge = proptest::sample::select(served).prop_flat_map(|p| {
            (
                proptest::sample::select(edges(p.origin.0, p.size.0)),
                proptest::sample::select(edges(p.origin.1, p.size.1)),
            )
        });
        prop_oneof![elsewhere, at_an_edge].boxed()
    }

    /// A picture as a surface's chunk or frame places one near a desktop
    /// `cw` x `ch`: its origin past every edge as well as on it, or on or
    /// beside an edge of one of `parts` ([`origin_or_edge`]), and now and
    /// then a visible side of 0.
    fn picture_near(
        (cw, ch): (u16, u16),
        parts: &[Option<DesktopPart>],
    ) -> impl Strategy<Value = ((i32, i32), (u32, u32))> {
        let (cw, ch) = (i32::from(cw), i32::from(ch));
        let visible = || prop_oneof![1 => Just(0u32), 9 => 1u32..=2000];
        let origin = origin_or_edge(parts, (-200..cw + 200, -200..ch + 200).boxed());
        (origin, (visible(), visible()))
    }

    /// Two monitors side by side or stacked on a desktop `cw` x `ch`, split
    /// anywhere: touching, never overlapping, as grd needs them.
    fn two_monitors() -> impl Strategy<Value = ((u16, u16), [Option<DesktopPart>; 2])> {
        (2u16..=4096, 2u16..=4096, any::<bool>())
            .prop_flat_map(|(cw, ch, across)| {
                let split = if across { cw } else { ch };
                (
                    Just((cw, ch, across)),
                    1..split,
                    1..=ch,
                    1..=ch,
                    1..=cw,
                    1..=cw,
                )
            })
            .prop_map(|((cw, ch, across), at, h0, h1, w0, w1)| {
                let parts = if across {
                    [rect(0, 0, at, h0), rect(i32::from(at), 0, cw - at, h1)]
                } else {
                    [rect(0, 0, w0, at), rect(0, i32::from(at), w1, ch - at)]
                };
                ((cw, ch), parts.map(Some))
            })
    }

    proptest! {
        /// The area is all that the picture's visible rectangle and its
        /// bound share, the part holding its origin or with none the
        /// desktop: inside both, and there exactly when they meet.
        #[test]
        fn a_picture_paints_what_its_bound_and_its_visible_rectangle_share(
            (parts, origin) in any_parts().prop_flat_map(|parts| {
                let origin = origin_or_edge(&parts, (near(), near()).boxed());
                (Just(parts), origin)
            }),
            desktop in (side(), side()),
            visible in (length(), length()),
        ) {
            let home = home_of(&parts, origin);
            let bound = home.and_then(|i| parts[i]).unwrap_or(rect(0, 0, desktop.0, desktop.1));
            let span = |start: i32, len: u64| (i64::from(start), i64::try_from(len).unwrap());
            let across = shared(
                span(bound.origin.0, u64::from(bound.size.0)),
                span(origin.0, u64::from(visible.0)),
            );
            let down = shared(
                span(bound.origin.1, u64::from(bound.size.1)),
                span(origin.1, u64::from(visible.1)),
            );
            let meet = across.1 > across.0 && down.1 > down.0;
            match picture_clip(&parts, desktop, origin, visible) {
                Some(PictureClip { part, area }) => {
                    prop_assert!(meet);
                    prop_assert_eq!(part, home);
                    prop_assert_eq!(
                        (i64::from(area.origin.0), i64::from(area.origin.0) + i64::from(area.size.0)),
                        across
                    );
                    prop_assert_eq!(
                        (i64::from(area.origin.1), i64::from(area.origin.1) + i64::from(area.size.1)),
                        down
                    );
                }
                None => prop_assert!(!meet, "{:?} and {:?} meet", across, down),
            }
        }

        /// At a desktop position, the part a picture belongs to is the one
        /// the pointer there is over, by `window_at` over the served parts,
        /// a part the server did not serve holding nothing as in the Desk.
        /// Both answer through `holds`, so this keeps them alike and cannot
        /// see a fault in `holds` itself; the properties that check against
        /// `home_of` or the page's port can.
        #[test]
        fn its_part_is_the_window_at_its_origin(
            parts in any_parts(),
            desktop in (side(), side()),
            at in (on_or_past(), on_or_past()),
            visible in (length(), length()),
        ) {
            let served: Vec<DesktopPart> =
                parts.iter().map(|p| p.unwrap_or(rect(0, 0, 0, 0))).collect();
            let window = window_at(&served, at);
            let origin = (i32::from(at.0), i32::from(at.1));
            match picture_clip(&parts, desktop, origin, visible) {
                Some(clip) => prop_assert_eq!(clip.part, window),
                None => prop_assert!(window.is_none() || visible.0 == 0 || visible.1 == 0),
            }
        }

        /// With two monitors, a picture keeps its part's share of what it
        /// paints with no parts, and with no part holding its origin all of
        /// it (the page's "paints only inside the part holding the picture's
        /// origin, and never more than before").
        #[test]
        fn with_two_monitors_a_picture_keeps_its_parts_share(
            ((desktop, parts), picture) in two_monitors().prop_flat_map(|(desktop, parts)| {
                (Just((desktop, parts)), picture_near(desktop, &parts))
            }),
        ) {
            let (origin, visible) = picture;
            let alone = picture_clip(&[], desktop, origin, visible);
            let got = picture_clip(&parts, desktop, origin, visible);
            match home_of(&parts, origin) {
                None => prop_assert_eq!(got, alone),
                Some(i) => {
                    let home = parts[i].unwrap();
                    let share = alone.and_then(|a| {
                        home.clip(a.area.origin, (u32::from(a.area.size.0), u32::from(a.area.size.1)))
                    });
                    prop_assert_eq!(got, share.map(|area| PictureClip { part: Some(i), area }));
                }
            }
        }

        /// Parts that do not hold a picture's origin change nothing, and one
        /// that is the whole desktop only names itself (the page's "is what
        /// it was with no part holding the picture's origin, or one that is
        /// the whole canvas").
        #[test]
        fn no_part_holding_its_origin_leaves_the_desktops_clip(
            ((desktop, picture), elsewhere) in (1u16..=4096, 1u16..=4096)
                .prop_flat_map(|desktop| {
                    let (cw, ch) = (i32::from(desktop.0), i32::from(desktop.1));
                    let anywhere = (0..cw, 0..ch, 1..=desktop.0, 1..=desktop.1)
                        .prop_map(|(x, y, w, h)| Some(rect(x, y, w, h)));
                    (Just(desktop), proptest::collection::vec(anywhere, 3))
                })
                .prop_flat_map(|(desktop, elsewhere)| {
                    ((Just(desktop), picture_near(desktop, &elsewhere)), Just(elsewhere))
                }),
        ) {
            let (origin, visible) = picture;
            let alone = picture_clip(&[], desktop, origin, visible);
            let elsewhere: Vec<_> =
                elsewhere.into_iter().filter(|p| home_of(&[*p], origin).is_none()).collect();
            let with_none: Vec<_> = [None].into_iter().chain(elsewhere.iter().copied()).collect();
            for parts in [&[][..], &[None], &[None, None], &elsewhere, &with_none] {
                prop_assert_eq!(picture_clip(parts, desktop, origin, visible), alone);
            }
            let whole = [Some(rect(0, 0, desktop.0, desktop.1))];
            let on_desktop = home_of(&whole, origin).is_some();
            prop_assert_eq!(
                picture_clip(&whole, desktop, origin, visible),
                alone.map(|a| PictureClip { part: on_desktop.then_some(0), area: a.area })
            );
        }
    }

    // ── letterbox ─────────────────────────────────────────────────────────
    // The Desk's rule, moved here when one window on a touch screen needed it
    // (docs/design/2026-10-20-phone-step-1.md).

    #[test]
    fn a_picture_wider_than_its_room_fills_the_width_and_is_centred_down_it() {
        // A laptop-sized desktop on a phone held upright: 390 x 844 CSS px.
        assert_eq!(letterbox((1280, 800), (0, 0, 390, 844)), (0, 300, 390, 243));
    }

    #[test]
    fn a_picture_higher_than_its_room_fills_the_height_and_is_centred_across_it() {
        // The same phone turned: 844 x 390.
        assert_eq!(letterbox((1280, 800), (0, 0, 844, 390)), (110, 0, 624, 390));
    }

    #[test]
    fn a_picture_of_the_room_s_proportions_fills_it_whatever_its_own_size() {
        assert_eq!(letterbox((1280, 800), (0, 0, 640, 400)), (0, 0, 640, 400));
        assert_eq!(
            letterbox((640, 400), (0, 0, 1280, 800)),
            (0, 0, 1280, 800),
            "scaled up too"
        );
    }

    #[test]
    fn the_room_s_corner_is_added_to_the_offsets() {
        assert_eq!(
            letterbox((1280, 800), (-50, 20, 844, 390)),
            (60, 20, 624, 390)
        );
    }

    #[test]
    fn a_side_of_0_fits_with_a_side_of_0_and_divides_by_nothing() {
        assert_eq!(letterbox((0, 800), (0, 0, 390, 844)), (195, 0, 0, 844));
        assert_eq!(letterbox((1280, 0), (0, 0, 390, 844)), (0, 422, 390, 0));
        assert_eq!(letterbox((1280, 800), (0, 0, 0, 0)), (0, 0, 0, 0));
    }

    proptest! {
        /// Whatever the sizes, the fit lies inside its room, fills it on one
        /// axis, keeps the picture's proportions to within the pixel each
        /// division rounds away, and is centred to within one.
        #[test]
        fn a_letterbox_fits_its_room_and_keeps_the_picture_s_proportions(
            w in 1u32..20_000, h in 1u32..20_000,
            rx in -5_000i32..5_000, ry in -5_000i32..5_000,
            rw in 1u32..20_000, rh in 1u32..20_000,
        ) {
            let (left, top, fw, fh) = letterbox((w, h), (rx, ry, rw, rh));
            prop_assert!(fw <= rw && fh <= rh);
            prop_assert!(fw == rw || fh == rh);
            prop_assert!(left >= i64::from(rx) && top >= i64::from(ry));
            prop_assert!(left + i64::from(fw) <= i64::from(rx) + i64::from(rw));
            prop_assert!(top + i64::from(fh) <= i64::from(ry) + i64::from(rh));
            // fw / fh against w / h, cross-multiplied: off by less than one
            // pixel of the side that was divided.
            let off = (u64::from(fw) * u64::from(h)).abs_diff(u64::from(fh) * u64::from(w));
            prop_assert!(off < u64::from(w.max(h)));
            let free = |room: u32, side: u32| i64::from((room - side) / 2);
            prop_assert_eq!(left - i64::from(rx), free(rw, fw));
            prop_assert_eq!(top - i64::from(ry), free(rh, fh));
        }
    }

    // ── shown_density ─────────────────────────────────────────────────────
    // docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md.

    /// A phone's window, 448 x 857 CSS px, of 2.625 device pixels to each.
    fn phone() -> PixelRatio {
        PixelRatio::from_f64(2.625).expect("a display's ratio")
    }

    #[test]
    fn a_desktop_fitted_by_its_width_has_the_window_s_device_pixels_across_it() {
        // 640 x 856 in 448 x 857 is 448 CSS px wide: 1176 device pixels over
        // 640 of the desktop's.
        let density = shown_density((640, 856), (448, 857), phone(), 1.0);
        assert!((density - 1176.0 / 640.0).abs() < 1e-9, "{density}");
    }

    #[test]
    fn a_desktop_fitted_by_its_height_is_measured_down_it() {
        // The phone turned: 1280 x 800 in 857 x 448 is 448 CSS px high, 1176
        // device pixels over 800 of the desktop's; its width, 716 CSS px
        // rounded down from 716.8, would say a little less.
        let density = shown_density((1280, 800), (857, 448), phone(), 1.0);
        assert!((density - 1176.0 / 800.0).abs() < 1e-9, "{density}");
    }

    #[test]
    fn a_zoom_multiplies_it() {
        let whole = shown_density((1280, 800), (448, 857), phone(), 1.0);
        let zoomed = shown_density((1280, 800), (448, 857), phone(), 3.0);
        assert!((zoomed - 3.0 * whole).abs() < 1e-9);
        // A laptop-sized desktop on the phone has fewer of the display's
        // pixels than its own until it is zoomed.
        assert!(whole < 1.0 && zoomed > 2.5, "{whole} {zoomed}");
    }

    #[test]
    fn nothing_shown_has_no_density() {
        assert_eq!(
            shown_density((0, 800), (448, 857), phone(), 1.0).to_bits(),
            0
        );
        assert_eq!(
            shown_density((1280, 0), (448, 857), phone(), 1.0).to_bits(),
            0
        );
        assert_eq!(
            shown_density((1280, 800), (0, 0), phone(), 1.0).to_bits(),
            0
        );
        for zoom in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                shown_density((1280, 800), (448, 857), phone(), zoom).to_bits(),
                0,
                "{zoom}"
            );
        }
    }

    proptest! {
        /// Whatever the sizes, the density is a finite number of 0 or more,
        /// and a desktop asked for with that many pixels to each of its own
        /// has, on the side that fills the room, the display's pixels to
        /// within the one the box's rounding gives.
        #[test]
        fn a_desktop_at_its_density_has_the_display_s_pixels(
            w in 1u32..8_192, h in 1u32..8_192,
            rw in 1u32..4_000, rh in 1u32..4_000,
            ratio in 0.5f64..4.0, zoom in 1.0f64..8.0,
        ) {
            let ratio = PixelRatio::from_f64(ratio).expect("a display's ratio");
            let density = shown_density((w, h), (rw, rh), ratio, zoom);
            prop_assert!(density.is_finite() && density >= 0.0);
            let (_, _, fw, fh) = letterbox((w, h), (0, 0, rw, rh));
            let (shown, own) = if fw == rw { (fw, w) } else { (fh, h) };
            let display = f64::from(ratio.device_extent(f64::from(shown))) * zoom;
            prop_assert!((density * f64::from(own) - display).abs() < 1e-6 * display.max(1.0));
        }
    }
}
