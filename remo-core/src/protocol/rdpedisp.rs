//! Display control (MS-RDPEDISP), the `Microsoft::Windows::RDS::DisplayControl`
//! dynamic virtual channel.
//!
//! One PDU each way. The server opens the channel and sends
//! DISPLAYCONTROL_CAPS_PDU (2.2.2.1), which bounds what the client may ask
//! for; the client sends DISPLAYCONTROL_MONITOR_LAYOUT_PDU (2.2.2.2) to
//! request a new desktop size, or a new layout of several monitors. There is
//! no acknowledgement: the answer, when there is one, arrives as an RDPGFX
//! ResetGraphics on the graphics channel and comes out of `recv_event` as
//! `RdpEvent::Resize`.
//!
//! The PDU carries the whole layout, one entry per monitor, since "the entire
//! monitor layout MUST be included in the Monitors field even if the
//! configuration of only a single monitor is updated" (2.2.2.2). A frontend
//! with one canvas or one window sends one, the primary at (0, 0)
//! ([`RdpSession::request_desktop_size`]); one that shows several monitors
//! sends every one of them ([`RdpSession::request_monitor_layout`]).
//!
//! [`RdpSession::request_desktop_size`]: crate::RdpSession::request_desktop_size
//! [`RdpSession::request_monitor_layout`]: crate::RdpSession::request_monitor_layout
//!
//! Design: `docs/design/2026-09-22-display-control.md`.

use crate::error::RdpError;

/// DISPLAYCONTROL_HEADER (MS-RDPEDISP 2.2.1.1): `Type` then `Length`, and
/// `Length` counts these eight bytes too.
const HEADER_LEN: usize = 8;

/// DISPLAYCONTROL_PDU_TYPE_MONITOR_LAYOUT (2.2.1.1), client to server.
const PDU_TYPE_MONITOR_LAYOUT: u32 = 0x0000_0002;

/// DISPLAYCONTROL_PDU_TYPE_CAPS (2.2.1.1), server to client.
const PDU_TYPE_CAPS: u32 = 0x0000_0005;

/// The size of one DISPLAYCONTROL_MONITOR_LAYOUT (2.2.2.2.1). The PDU carries
/// it in `MonitorLayoutSize`, which "MUST be set to 40 bytes".
const MONITOR_LAYOUT_LEN: u32 = 40;

/// DISPLAYCONTROL_MONITOR_PRIMARY (2.2.2.2.1 `Flags`).
const MONITOR_PRIMARY: u32 = 0x0000_0001;

/// 2.2.2.2.1: `Width` and `Height` MUST both be >= 200 and <= 8192.
///
/// The page clamps harder than this -- `displaySize` in `static/store.mjs`
/// has a 640x480 floor -- because 200x200 is a legal desktop and an unusable
/// one. These are the limits the wire imposes; the page's are what it offers.
///
/// They are also the sides a monitor may have at login: gnome-remote-desktop
/// ends the connection on a layout with a monitor outside them either way,
/// at login and over MS-RDPEDISP alike (`write_sanitized_monitor_data` in
/// `src/grd-rdp-monitor-config.c`, read 2026-09-26; the caller in
/// `grd-session-rdp.c` logs "closing connection"), so `display::monitors`
/// holds every monitor to them too. Client Monitor Data (MS-RDPBCGR
/// 2.2.1.3.6) bounds only the union, which
/// [`MonitorLayout::new`](crate::MonitorLayout::new) checks.
pub(crate) const MIN_DIMENSION: u32 = 200;
pub(crate) const MAX_DIMENSION: u32 = 8192;

/// Where a session stands with display control: whether a desktop-size
/// request can go out now, may be able to later, or never will.
///
/// It exists so a frontend can decide without reading error text. MS-RDPEDISP
/// has no acknowledgement, and a request refused before it is sent is
/// otherwise indistinguishable from one the server ignores; but "not yet" and
/// "never" deserve different answers -- retry, or fall back to reconnecting
/// at the new size at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayControl {
    /// The session has no channel for dynamic channels at all (the server
    /// assigned no drdynvc), so display control can never arrive.
    NoDynamicChannels,
    /// The server has not opened the display control channel. It may still:
    /// servers open their dynamic channels after activation, some without it
    /// at all -- gnome-remote-desktop's system session never does, and
    /// redirects to one that does.
    NotOpened,
    /// The channel is open and the server has not sent its
    /// DISPLAYCONTROL_CAPS_PDU (2.2.2.1) yet, without which no layout may be
    /// built.
    CapsPending,
    /// A request can go out, within these caps.
    Ready(DisplayCaps),
}

/// What the server will accept, from DISPLAYCONTROL_CAPS_PDU (2.2.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayCaps {
    /// `MaxNumMonitors`: the most monitor definitions one layout may carry.
    pub max_monitors: u32,
    /// `MaxMonitorAreaFactorA`, one of the two factors below.
    pub max_area_a: u32,
    /// `MaxMonitorAreaFactorB`, the other.
    pub max_area_b: u32,
}

impl DisplayCaps {
    /// The largest layout area the server supports, in square pixels.
    ///
    /// 2.2.2.1 defines it as a product rather than a number: "The maximum
    /// supported monitor area (in square pixels) is given by `MaxNumMonitors`
    /// \* `MaxMonitorAreaFactorA` \* `MaxMonitorAreaFactorB`."
    ///
    /// Saturating, and in `u64`: three 32-bit factors multiply to far more
    /// than either can hold, and a wrap would turn a server with no real
    /// limit into one that refuses every size the page offers.
    pub(crate) fn max_area(&self) -> u64 {
        u64::from(self.max_monitors)
            .saturating_mul(u64::from(self.max_area_a))
            .saturating_mul(u64::from(self.max_area_b))
    }
}

/// 2.2.2.2.1: `DesktopScaleFactor` is ignored outside this range.
const MIN_DESKTOP_SCALE: u32 = 100;
const MAX_DESKTOP_SCALE: u32 = 500;

/// MS-RDPBCGR 2.2.1.3.2 and 2.2.1.3.10.1: a physical width or height "MUST
/// be ignored if it is less than 10 mm or greater than 10,000 mm".
const PHYSICAL_MM: std::ops::RangeInclusive<u32> = 10..=10_000;

/// 2.2.2.2.1: the only three values `DeviceScaleFactor` may take.
const DEVICE_SCALES: [u32; 3] = [100, 140, 180];

/// The `DesktopScaleFactor`/`DeviceScaleFactor` pair (2.2.2.2.1).
///
/// They are one value because the spec makes them mutually dependent -- each
/// "MUST be ignored" unless the *other* is in range -- so half a valid pair
/// is worth exactly as much as no pair at all. Building one through
/// [`DisplayScale::new`] is the only way to get one, which makes an invalid
/// pair unrepresentable rather than merely discouraged.
///
/// What they do: the desktop factor scales the server's UI, so a client with
/// four times the pixels can ask for a desktop that is twice as wide and
/// twice as tall *and still legible*, rather than one with everything half
/// the apparent size. Verified against gnome-remote-desktop on 2026-09-22 --
/// at 1920x1080 a user tile is 333 px wide with the pair declined and 666 px
/// with `DesktopScaleFactor` 200.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayScale {
    desktop: u32,
    device: u32,
}

impl DisplayScale {
    /// A pair, or `None` unless **both** halves are in range: `desktop` in
    /// 100..=500 and `device` exactly 100, 140 or 180.
    pub fn new(desktop: u32, device: u32) -> Option<Self> {
        if !(MIN_DESKTOP_SCALE..=MAX_DESKTOP_SCALE).contains(&desktop) {
            return None;
        }
        if !DEVICE_SCALES.contains(&device) {
            return None;
        }
        Some(DisplayScale { desktop, device })
    }

    /// The scale for a display whose CSS pixels are `ratio` device pixels
    /// across -- the browser's `devicePixelRatio`, where a Retina screen is
    /// 2.0 and a 150% desktop is 1.5.
    ///
    /// Clamped into the legal range rather than refused: a ratio outside it
    /// is still a display someone is looking at, and the nearest legal scale
    /// serves them better than none. `None` only for a number that is not a
    /// ratio at all, which is what a page that could not measure gives.
    ///
    /// The device half is always 100. It scales Windows Store Apps, which
    /// this client has no say in and no server it talks to has any of.
    pub fn from_ratio(ratio: f64) -> Option<Self> {
        if !ratio.is_finite() || ratio <= 0.0 {
            return None;
        }
        let percent = (ratio * 100.0)
            .round()
            .clamp(f64::from(MIN_DESKTOP_SCALE), f64::from(MAX_DESKTOP_SCALE));
        // The clamp is on the float and runs before the cast, so `percent` is
        // a whole number in 100..=500 by the time it gets here: it cannot
        // truncate and it cannot be negative. The three cast lints stay on for
        // this crate because the 2026-09 audit found five real defects behind
        // them, so the exception is named rather than the lints relaxed.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped into 100..=500 on the line above"
        )]
        let percent = percent as u32;
        Self::new(percent, DEVICE_SCALES[0])
    }

    /// The desktop scale factor, in percent.
    pub fn desktop(&self) -> u32 {
        self.desktop
    }

    /// The device scale factor, in percent.
    pub fn device(&self) -> u32 {
        self.device
    }

    /// The physical size, in millimetres, of `width` x `height` pixels asked
    /// for at this scale, or `None` when a server would ignore it.
    ///
    /// 100 % is 96 pixels to the inch, the reference both ends share: the
    /// desktop scale factor is the browser's device pixel ratio in percent,
    /// and CSS's inch is 96 CSS pixels (CSS Values and Units 4, 6.2). So
    /// this is the size the window has by CSS's inch, which is what the
    /// person looks at. It is not the monitor's own size, which a page
    /// cannot know.
    ///
    /// Why it is sent at all: xrdp draws its sign-in window for a DPI it
    /// divides out of the millimetres alone, and drew it for 96 on a 200 %
    /// desktop while both were 0 (SC-12 of
    /// docs/audit/2026-11-16-server-compatibility.md). Rounded down, so the
    /// DPI a server divides out is never under the scale's own.
    ///
    /// `None` when either side is outside 10 to 10,000 mm: each "MUST be
    /// ignored" then, and so must the other with it (MS-RDPBCGR 2.2.1.3.2,
    /// 2.2.1.3.10.1), so half a pair is worth what no pair is.
    pub fn physical_size(&self, width: u32, height: u32) -> Option<(u32, u32)> {
        let mm = |pixels: u32| {
            // In u64: a u32 of pixels times 2,540 does not fit in a u32.
            let mm = u64::from(pixels) * 2540 / (96 * u64::from(self.desktop));
            u32::try_from(mm).ok().filter(|mm| PHYSICAL_MM.contains(mm))
        };
        Some((mm(width)?, mm(height)?))
    }
}

/// The two PDUs a server can send us on this channel. Anything else is a
/// `Type` this client does not know, which is not an error: the channel is
/// versioned by what each side chooses to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ServerPdu {
    /// DISPLAYCONTROL_CAPS_PDU (2.2.2.1).
    Caps(DisplayCaps),
    /// A well-formed PDU whose `Type` this client has no use for.
    Other(u32),
}

/// Parse one server PDU off the channel.
///
/// # Errors
///
/// [`RdpError::Protocol`] for a buffer too short for the header, a `Length`
/// past the buffer or below the header it counts, or a caps PDU too short for
/// its own three fields. Untrusted bytes: nothing here indexes without
/// checking first.
pub(crate) fn parse_server_pdu(data: &[u8]) -> Result<ServerPdu, RdpError> {
    if data.len() < HEADER_LEN {
        return Err(RdpError::Protocol(format!(
            "rdpedisp PDU of {} bytes is shorter than the 8-byte header",
            data.len()
        )));
    }
    let pdu_type = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let length = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);

    // `Length` includes the header, so it can never be smaller than one, and
    // a PDU that claims more than arrived is a truncated read, not a short
    // PDU we could still use.
    if (length as usize) < HEADER_LEN || length as usize > data.len() {
        return Err(RdpError::Protocol(format!(
            "rdpedisp Length={length} does not fit {} bytes",
            data.len()
        )));
    }

    if pdu_type != PDU_TYPE_CAPS {
        return Ok(ServerPdu::Other(pdu_type));
    }
    if (length as usize) < HEADER_LEN + 12 {
        return Err(RdpError::Protocol(format!(
            "rdpedisp caps PDU Length={length} is too short for its three fields"
        )));
    }
    Ok(ServerPdu::Caps(DisplayCaps {
        max_monitors: u32::from_le_bytes([data[8], data[9], data[10], data[11]]),
        max_area_a: u32::from_le_bytes([data[12], data[13], data[14], data[15]]),
        max_area_b: u32::from_le_bytes([data[16], data[17], data[18], data[19]]),
    }))
}

/// One monitor in a DISPLAYCONTROL_MONITOR_LAYOUT (2.2.2.2.1), and in a
/// layout sent at login as Client Monitor Data (MS-RDPBCGR 2.2.1.3.6.1,
/// through [`MonitorLayout`](crate::MonitorLayout)).
///
/// `left` and `top` are "relative to the upper-left corner of the monitor
/// designated as the primary display monitor", whose own corner "is always
/// (0, 0)" -- so exactly one monitor in a layout carries `primary`, and that
/// one sits at the origin. `build_monitor_layout` refuses a layout that
/// says otherwise rather than picking an origin for the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Monitor {
    /// `Left`: x of the upper-left corner, relative to the primary.
    pub left: i32,
    /// `Top`: y of the upper-left corner, relative to the primary.
    pub top: i32,
    /// `Width`. In a layout sent mid-session it MUST be 200..=8192 and MUST
    /// NOT be odd (2.2.2.2.1), which `build_monitor_layout` checks. Client
    /// Monitor Data at login has neither rule in MS-RDPBCGR, and
    /// [`MonitorLayout::new`](crate::MonitorLayout::new) lets such a monitor
    /// be odd; gnome-remote-desktop still ends a connection over a side
    /// outside 200..=8192 at login (`write_sanitized_monitor_data` in
    /// `grd-rdp-monitor-config.c`), which
    /// [`display_control_monitors`](crate::display::monitors::display_control_monitors)
    /// holds every monitor to, the login's included.
    pub width: u32,
    /// `Height`. In a layout sent mid-session it MUST be 200..=8192
    /// (2.2.2.2.1), with no parity rule: the spec puts one on `Width` alone.
    /// Client Monitor Data at login has no range in MS-RDPBCGR either, though
    /// gnome-remote-desktop has the same one there as for `width`.
    pub height: u32,
    /// `DISPLAYCONTROL_MONITOR_PRIMARY` in `Flags`.
    pub primary: bool,
    /// `DesktopScaleFactor`/`DeviceScaleFactor`, per monitor: a laptop beside
    /// an external display need not share a pixel ratio with it.
    pub scale: Option<DisplayScale>,
}

impl Monitor {
    /// The primary monitor at the origin, which is the whole layout for a
    /// frontend with one canvas or one window.
    #[must_use]
    pub fn primary(width: u32, height: u32, scale: Option<DisplayScale>) -> Self {
        Self {
            left: 0,
            top: 0,
            width,
            height,
            primary: true,
            scale,
        }
    }
}

/// The desktop size closest to `width` x `height` that 2.2.2.2.1 lets a
/// monitor be: each dimension clamped to 200..=8192, and the width rounded
/// down to even, because `Width` "MUST NOT be an odd value" and `Height` has
/// no such rule.
///
/// For a frontend whose size comes from somewhere it does not choose, like a
/// window the user drags: asking for this instead of the raw size means
/// `build_monitor_layout` never refuses on those grounds, so a refusal left
/// is about the server (no channel, no caps yet, an area over them). The
/// frontend still draws whatever size the server answers with.
///
/// [`display_control_monitors`](crate::display::monitors::display_control_monitors)
/// passes each monitor of a layout through it before placing them.
#[must_use]
pub fn nearest_legal_size(width: u32, height: u32) -> (u32, u32) {
    let width = width.clamp(MIN_DIMENSION, MAX_DIMENSION) & !1;
    (width, height.clamp(MIN_DIMENSION, MAX_DIMENSION))
}

/// Build a DISPLAYCONTROL_MONITOR_LAYOUT_PDU (2.2.2.2) for `monitors`, checked
/// against the spec's limits and against what `caps` says this server will
/// take.
///
/// `PhysicalWidth` and `PhysicalHeight` are sent as 0 ("MUST be ignored if it
/// is less than 10 mm"), which a browser tab has no way to know. `scale` is
/// the one declinable pair a client can usefully fill in: see
/// [`DisplayScale`].
///
/// # Errors
///
/// [`RdpError::Protocol`] naming the rule, for a layout the spec forbids or
/// the server will not take: no monitors or more than `MaxNumMonitors`, not
/// exactly one primary, a primary away from the origin, either side of a
/// monitor outside 200..=8192, an odd `Width` (2.2.2.2.1 says `Width` "MUST
/// NOT be an odd value" -- note it says nothing of the sort about `Height`),
/// or a total area over what `caps` allows. Refusing here rather than
/// sending is deliberate: a PDU the server drops for being out of range looks
/// exactly like a server that does not implement this at all.
pub(crate) fn build_monitor_layout(
    monitors: &[Monitor],
    caps: &DisplayCaps,
) -> Result<Vec<u8>, RdpError> {
    let count = u32::try_from(monitors.len()).unwrap_or(u32::MAX);
    if monitors.is_empty() {
        return Err(RdpError::Protocol(
            "rdpedisp layout has no monitors in it".into(),
        ));
    }
    if count > caps.max_monitors {
        return Err(RdpError::Protocol(format!(
            "rdpedisp layout has {count} monitors, over the server's MaxNumMonitors={}",
            caps.max_monitors
        )));
    }
    // 2.2.2.2.1 positions every monitor relative to the primary, so a layout
    // with none or several has no origin to be relative to.
    let primaries = monitors.iter().filter(|m| m.primary).count();
    if primaries != 1 {
        return Err(RdpError::Protocol(format!(
            "rdpedisp layout has {primaries} primary monitors, which MS-RDPEDISP 2.2.2.2.1 \
             makes exactly one"
        )));
    }

    let mut area: u64 = 0;
    for m in monitors {
        if !m.width.is_multiple_of(2) {
            return Err(RdpError::Protocol(format!(
                "rdpedisp width {} is odd, which MS-RDPEDISP 2.2.2.2.1 forbids",
                m.width
            )));
        }
        for (name, value) in [("width", m.width), ("height", m.height)] {
            if !(MIN_DIMENSION..=MAX_DIMENSION).contains(&value) {
                return Err(RdpError::Protocol(format!(
                    "rdpedisp {name} {value} is outside {MIN_DIMENSION}..={MAX_DIMENSION}"
                )));
            }
        }
        if m.primary && (m.left, m.top) != (0, 0) {
            return Err(RdpError::Protocol(format!(
                "rdpedisp primary monitor is at ({}, {}); 2.2.2.2.1 puts it at (0, 0)",
                m.left, m.top
            )));
        }
        area = area.saturating_add(u64::from(m.width) * u64::from(m.height));
    }
    // "The maximum area of the monitor layout MUST NOT exceed product of the
    // Maximum Monitor Count, Maximum Monitor Area Factor A, and Maximum
    // Monitor Area Factor B" (3.3.5.2; the factors are the Caps PDU's,
    // 2.2.2.1) -- the layout's area, so every monitor counts.
    if area > caps.max_area() {
        return Err(RdpError::Protocol(format!(
            "rdpedisp layout is {area} square pixels, over the server's {}",
            caps.max_area()
        )));
    }

    let mut pdu = Vec::with_capacity(HEADER_LEN + 8 + monitors.len() * MONITOR_LAYOUT_LEN as usize);
    // Header, with Length filled in once the rest is written.
    pdu.extend_from_slice(&PDU_TYPE_MONITOR_LAYOUT.to_le_bytes());
    pdu.extend_from_slice(&0u32.to_le_bytes());
    // MonitorLayoutSize is the size of *one* entry, not of the array.
    pdu.extend_from_slice(&MONITOR_LAYOUT_LEN.to_le_bytes());
    pdu.extend_from_slice(&count.to_le_bytes()); // NumMonitors

    for m in monitors {
        // One DISPLAYCONTROL_MONITOR_LAYOUT (2.2.2.2.1).
        let flags = if m.primary { MONITOR_PRIMARY } else { 0 };
        pdu.extend_from_slice(&flags.to_le_bytes());
        pdu.extend_from_slice(&m.left.to_le_bytes());
        pdu.extend_from_slice(&m.top.to_le_bytes());
        pdu.extend_from_slice(&m.width.to_le_bytes());
        pdu.extend_from_slice(&m.height.to_le_bytes());
        pdu.extend_from_slice(&0u32.to_le_bytes()); // PhysicalWidth: declined
        pdu.extend_from_slice(&0u32.to_le_bytes()); // PhysicalHeight: declined
        pdu.extend_from_slice(&0u32.to_le_bytes()); // Orientation: ORIENTATION_LANDSCAPE

        // Both halves or neither: 0 is outside both ranges, which is how a
        // client with nothing to say declines (2.2.2.2.1).
        let (desktop_scale, device_scale) = match m.scale {
            Some(s) => (s.desktop(), s.device()),
            None => (0, 0),
        };
        pdu.extend_from_slice(&desktop_scale.to_le_bytes()); // DesktopScaleFactor
        pdu.extend_from_slice(&device_scale.to_le_bytes()); // DeviceScaleFactor
    }

    // "This value MUST include the length of the DISPLAYCONTROL_HEADER".
    // It is 16 bytes and 40 per monitor, 56 for one and 96 for two. It is
    // written as a fallible conversion rather than a cast so that a future
    // field added above turns into a compile-time obligation, not a
    // truncation, and so that the hundred million monitors a Length could not
    // hold, which only a server's MaxNumMonitors would let through, are an
    // error rather than a wrapped Length.
    let length = u32::try_from(pdu.len()).map_err(|_| {
        RdpError::Protocol("rdpedisp layout PDU is too long for its Length field".into())
    })?;
    pdu[4..8].copy_from_slice(&length.to_le_bytes());
    Ok(pdu)
}

/// The channel's state: the caps the server sent, if it has yet.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RdpedispHandler {
    caps: Option<DisplayCaps>,
}

impl RdpedispHandler {
    /// A channel that has been opened and has heard nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Take one PDU off the channel, keeping the caps if that is what it was.
    ///
    /// # Errors
    ///
    /// [`parse_server_pdu`]'s, for bytes that are not a well-formed PDU.
    pub fn process(&mut self, data: &[u8]) -> Result<(), RdpError> {
        match parse_server_pdu(data)? {
            ServerPdu::Caps(caps) => {
                log::debug!(
                    "[rdpedisp] caps: MaxNumMonitors={} area<={} square pixels",
                    caps.max_monitors,
                    caps.max_area()
                );
                self.caps = Some(caps);
            }
            ServerPdu::Other(pdu_type) => {
                log::debug!("[rdpedisp] ignoring PDU Type={pdu_type:#010x}");
            }
        }
        Ok(())
    }

    /// What the server said it will take, or `None` until it says.
    pub fn caps(&self) -> Option<DisplayCaps> {
        self.caps
    }

    /// A layout PDU asking for `monitors`, one per display the client shows
    /// (one desktop is `[Monitor::primary(..)]`).
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] if the caps have not arrived -- the limits are
    /// the server's to state and a request built without them is a guess --
    /// or for any reason [`build_monitor_layout`] refuses, which for several
    /// monitors includes more of them than the server's `MaxNumMonitors`.
    pub(crate) fn request_layout(&self, monitors: &[Monitor]) -> Result<Vec<u8>, RdpError> {
        let caps = self.caps.ok_or_else(|| {
            RdpError::Protocol("rdpedisp server has not sent its caps yet".into())
        })?;
        build_monitor_layout(monitors, &caps)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        build_monitor_layout, nearest_legal_size, parse_server_pdu, DisplayCaps, DisplayScale,
        Monitor, RdpedispHandler, ServerPdu, HEADER_LEN, MAX_DIMENSION, MIN_DIMENSION,
        MONITOR_LAYOUT_LEN, MONITOR_PRIMARY,
    };
    use proptest::prelude::*;

    /// The caps gnome-remote-desktop's 20-byte PDU has the shape of: the
    /// header, then three factors whose product bounds the area.
    fn caps_pdu(max_monitors: u32, a: u32, b: u32) -> Vec<u8> {
        let mut pdu = Vec::new();
        pdu.extend_from_slice(&5u32.to_le_bytes()); // DISPLAYCONTROL_PDU_TYPE_CAPS
        pdu.extend_from_slice(&20u32.to_le_bytes()); // Length, header included
        pdu.extend_from_slice(&max_monitors.to_le_bytes());
        pdu.extend_from_slice(&a.to_le_bytes());
        pdu.extend_from_slice(&b.to_le_bytes());
        pdu
    }

    /// Room for anything the page offers, which is what a real server sends.
    fn roomy() -> DisplayCaps {
        DisplayCaps {
            max_monitors: 16,
            max_area_a: 8192,
            max_area_b: 8192,
        }
    }

    fn le32(data: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
    }

    // ── The caps PDU ──────────────────────────────────────────────────────

    #[test]
    fn caps_are_read_off_the_wire() {
        let pdu = caps_pdu(16, 8192, 8192);
        assert_eq!(pdu.len(), 20, "the size the test server really sends");
        assert_eq!(
            parse_server_pdu(&pdu).unwrap(),
            ServerPdu::Caps(DisplayCaps {
                max_monitors: 16,
                max_area_a: 8192,
                max_area_b: 8192,
            })
        );
    }

    #[test]
    fn the_maximum_area_is_the_product_of_all_three_factors() {
        // 2.2.2.1 states it as a product, not a number, and three 32-bit
        // factors overflow u32 long before a real server's limit is reached.
        let caps = DisplayCaps {
            max_monitors: 16,
            max_area_a: 8192,
            max_area_b: 8192,
        };
        assert_eq!(caps.max_area(), 16 * 8192 * 8192);
        // Three 32-bit factors reach far past u64, so the product
        // saturates. A wrap here would read as a tiny limit and refuse
        // every size the page offers; u64::MAX reads as "no limit", which
        // is what a server sending these would mean.
        let huge = DisplayCaps {
            max_monitors: u32::MAX,
            max_area_a: u32::MAX,
            max_area_b: u32::MAX,
        };
        assert_eq!(huge.max_area(), u64::MAX);
        assert!(build_monitor_layout(
            &[Monitor::primary(MAX_DIMENSION, MAX_DIMENSION, None)],
            &huge
        )
        .is_ok());
    }

    #[test]
    fn a_pdu_shorter_than_its_header_is_an_error() {
        for len in 0..HEADER_LEN {
            assert!(parse_server_pdu(&vec![0u8; len]).is_err(), "{len} bytes");
        }
    }

    #[test]
    fn a_pdu_of_exactly_the_header_is_read_as_its_type() {
        // Eight bytes with Length 8 is a whole PDU of an unknown type
        // (cargo-mutants, 2026-10-30: the two `<` of the header checks read
        // as `<=` lived); Length 7 counts less than the header it includes.
        let mut pdu = 0x99u32.to_le_bytes().to_vec();
        pdu.extend_from_slice(&8u32.to_le_bytes());
        assert_eq!(parse_server_pdu(&pdu).unwrap(), ServerPdu::Other(0x99));
        pdu[4..8].copy_from_slice(&7u32.to_le_bytes());
        assert!(parse_server_pdu(&pdu).is_err());
    }

    #[test]
    fn a_length_that_disagrees_with_the_buffer_is_an_error() {
        let mut pdu = caps_pdu(1, 100, 100);
        pdu[4..8].copy_from_slice(&999u32.to_le_bytes());
        assert!(parse_server_pdu(&pdu).is_err(), "claims more than arrived");

        let mut pdu = caps_pdu(1, 100, 100);
        pdu[4..8].copy_from_slice(&7u32.to_le_bytes());
        assert!(parse_server_pdu(&pdu).is_err(), "Length counts the header");
    }

    #[test]
    fn a_caps_pdu_too_short_for_its_fields_is_an_error() {
        // Well-formed header, honest Length, and nowhere near enough body.
        let mut pdu = caps_pdu(1, 100, 100);
        pdu.truncate(12);
        pdu[4..8].copy_from_slice(&12u32.to_le_bytes());
        assert!(parse_server_pdu(&pdu).is_err());
    }

    #[test]
    fn a_type_this_client_does_not_know_is_not_an_error() {
        // The channel is versioned by what each side sends, so an unknown
        // Type is a PDU to ignore, not a session to fail.
        let mut pdu = caps_pdu(1, 100, 100);
        pdu[0..4].copy_from_slice(&0x99u32.to_le_bytes());
        assert_eq!(parse_server_pdu(&pdu).unwrap(), ServerPdu::Other(0x99));
    }

    // ── Scale factors ─────────────────────────────────────────────────────

    #[test]
    fn a_scale_pair_is_valid_only_when_both_halves_are() {
        // 2.2.2.2.1 makes these mutually dependent: DesktopScaleFactor "MUST
        // be ignored if ... DeviceScaleFactor is not 100, 140 or 180", and
        // DeviceScaleFactor "MUST be ignored if ... DesktopScaleFactor is
        // less than 100 or greater than 500". So half a pair is no pair, and
        // the type makes that unrepresentable.
        assert!(DisplayScale::new(100, 100).is_some());
        assert!(DisplayScale::new(200, 100).is_some());
        assert!(DisplayScale::new(500, 180).is_some());
        assert!(DisplayScale::new(350, 140).is_some());

        assert_eq!(DisplayScale::new(99, 100), None, "desktop below 100");
        assert_eq!(DisplayScale::new(501, 100), None, "desktop above 500");
        assert_eq!(DisplayScale::new(0, 0), None, "what we used to send");
        for device in [0u32, 99, 101, 120, 150, 181, 200] {
            assert_eq!(DisplayScale::new(200, device), None, "device {device}");
        }
    }

    #[test]
    fn a_scale_comes_from_a_pixel_ratio_the_page_measured() {
        // devicePixelRatio is a float and the wire wants a percentage, so
        // the page's 2.0 is 200 and its 1.5 is 150.
        assert_eq!(DisplayScale::from_ratio(1.0).unwrap().desktop(), 100);
        assert_eq!(DisplayScale::from_ratio(2.0).unwrap().desktop(), 200);
        assert_eq!(DisplayScale::from_ratio(1.5).unwrap().desktop(), 150);
        assert_eq!(DisplayScale::from_ratio(1.25).unwrap().desktop(), 125);
        // Clamped rather than refused: a ratio outside the range is still a
        // display someone is looking at, and the nearest legal scale is a
        // better answer than none.
        assert_eq!(DisplayScale::from_ratio(0.5).unwrap().desktop(), 100);
        assert_eq!(DisplayScale::from_ratio(9.0).unwrap().desktop(), 500);
        // Anything that is not a ratio at all is no scale.
        for bad in [f64::NAN, f64::INFINITY, -1.0, 0.0] {
            assert_eq!(DisplayScale::from_ratio(bad), None, "{bad}");
        }
        // The device half is always the identity: it scales Windows Store
        // Apps (2.2.2.2.1 glossary) and this client has no say in those.
        assert_eq!(DisplayScale::from_ratio(2.0).unwrap().device(), 100);
    }

    /// SC-12 (docs/audit/2026-11-16-server-compatibility.md): xrdp draws its
    /// sign-in window for the DPI it divides out of the millimetres, so the
    /// size sent is the pixels at 96 to the inch for 100 %, rounded down.
    #[test]
    fn a_scale_gives_a_desktop_its_physical_size() {
        let double = DisplayScale::new(200, 100).unwrap();
        // 2560 x 1600 at 200 % is 1280 x 800 CSS pixels: 338.67 by 211.67 mm.
        assert_eq!(double.physical_size(2560, 1600), Some((338, 211)));
        let plain = DisplayScale::new(100, 100).unwrap();
        assert_eq!(plain.physical_size(1920, 1080), Some((508, 285)));
        // xrdp's own division (xrdp_login_wnd_get_monitor_dpi): the DPI a
        // server reads back is the one asked for, never one under it.
        assert_eq!((1600 * 127) / (211 * 5), 192);
        assert_eq!((1080 * 127) / (285 * 5), 96);
    }

    /// MS-RDPBCGR 2.2.1.3.2 and 2.2.1.3.10.1: either side outside 10 to
    /// 10,000 mm and the server ignores both, so the pair is not made.
    #[test]
    fn a_physical_size_a_server_would_ignore_is_none() {
        let plain = DisplayScale::new(100, 100).unwrap();
        assert_eq!(plain.physical_size(37, 1080), None, "9 mm wide");
        assert_eq!(plain.physical_size(38, 38), Some((10, 10)));
        assert_eq!(plain.physical_size(1920, 37_796), Some((508, 10_000)));
        assert_eq!(plain.physical_size(1920, 37_800), None, "10,001 mm tall");
        assert_eq!(plain.physical_size(u32::MAX, u32::MAX), None);
    }

    #[test]
    fn a_layout_carries_the_scale_it_was_given() {
        let scale = DisplayScale::new(200, 100);
        let pdu = build_monitor_layout(&[Monitor::primary(1920, 1080, scale)], &roomy()).unwrap();
        assert_eq!(le32(&pdu, 48), 200, "DesktopScaleFactor");
        assert_eq!(le32(&pdu, 52), 100, "DeviceScaleFactor");
    }

    #[test]
    fn no_scale_still_means_the_two_zeros_that_say_ignore_me() {
        // The behaviour before this existed, and still the right one for a
        // client that does not know its pixel ratio: 0 is outside both
        // ranges, so the spec reads the pair as "ignore".
        let pdu = build_monitor_layout(&[Monitor::primary(1280, 800, None)], &roomy()).unwrap();
        assert_eq!(le32(&pdu, 48), 0);
        assert_eq!(le32(&pdu, 52), 0);
    }

    // ── The layout PDU ────────────────────────────────────────────────────

    #[test]
    fn a_layout_pdu_has_the_shape_the_spec_describes() {
        let pdu = build_monitor_layout(&[Monitor::primary(1280, 800, None)], &roomy()).unwrap();
        assert_eq!(pdu.len(), HEADER_LEN + 8 + MONITOR_LAYOUT_LEN as usize);
        assert_eq!(le32(&pdu, 0), 2, "DISPLAYCONTROL_PDU_TYPE_MONITOR_LAYOUT");
        assert_eq!(
            le32(&pdu, 4) as usize,
            pdu.len(),
            "Length counts the header and the whole body"
        );
        assert_eq!(le32(&pdu, 8), 40, "MonitorLayoutSize MUST be 40");
        assert_eq!(le32(&pdu, 12), 1, "NumMonitors");
        assert_eq!(le32(&pdu, 16), 1, "Flags = DISPLAYCONTROL_MONITOR_PRIMARY");
        assert_eq!(le32(&pdu, 20), 0, "Left");
        assert_eq!(le32(&pdu, 24), 0, "Top");
        assert_eq!(le32(&pdu, 28), 1280, "Width");
        assert_eq!(le32(&pdu, 32), 800, "Height");
        // Everything the spec lets a client decline, declined.
        for (at, name) in [
            (36, "PhysicalWidth"),
            (40, "PhysicalHeight"),
            (44, "Orientation"),
            (48, "DesktopScaleFactor"),
            (52, "DeviceScaleFactor"),
        ] {
            assert_eq!(le32(&pdu, at), 0, "{name}");
        }
    }

    #[test]
    fn an_odd_width_is_refused_and_an_odd_height_is_not() {
        // The asymmetry is the spec's: 2.2.2.2.1 says Width "MUST NOT be an
        // odd value" and says nothing of the sort about Height. The
        // page rounds both anyway, for H.264's sake, which is a
        // different rule with a different reason.
        assert!(build_monitor_layout(&[Monitor::primary(1281, 800, None)], &roomy()).is_err());
        assert!(build_monitor_layout(&[Monitor::primary(1280, 801, None)], &roomy()).is_ok());
    }

    #[test]
    fn a_dimension_outside_the_spec_range_is_refused() {
        for (w, h) in [
            (MIN_DIMENSION - 2, 800),
            (1280, MIN_DIMENSION - 1),
            (MAX_DIMENSION + 2, 800),
            (1280, MAX_DIMENSION + 1),
            (0, 0),
        ] {
            assert!(
                build_monitor_layout(&[Monitor::primary(w, h, None)], &roomy()).is_err(),
                "{w}x{h}"
            );
        }
        assert!(build_monitor_layout(
            &[Monitor::primary(MIN_DIMENSION, MIN_DIMENSION, None)],
            &roomy()
        )
        .is_ok());
        assert!(build_monitor_layout(
            &[Monitor::primary(MAX_DIMENSION, MAX_DIMENSION, None)],
            &roomy()
        )
        .is_ok());
    }

    #[test]
    fn an_area_over_what_the_server_allows_is_refused() {
        // A server with a small limit: 1 * 1000 * 1000 square pixels.
        let tight = DisplayCaps {
            max_monitors: 1,
            max_area_a: 1000,
            max_area_b: 1000,
        };
        assert!(
            build_monitor_layout(&[Monitor::primary(1000, 1000, None)], &tight).is_ok(),
            "exactly"
        );
        assert!(
            build_monitor_layout(&[Monitor::primary(1002, 1000, None)], &tight).is_err(),
            "over"
        );
        // Refused here rather than sent: a PDU the server drops for being
        // out of range looks just like a server that ignores us entirely.
        let refusal =
            build_monitor_layout(&[Monitor::primary(1920, 1080, None)], &tight).unwrap_err();
        assert!(
            format!("{refusal}").contains("square pixels"),
            "the error says which rule, got {refusal}"
        );
    }

    #[test]
    fn a_server_that_accepts_no_monitors_is_refused() {
        let none = DisplayCaps {
            max_monitors: 0,
            max_area_a: 8192,
            max_area_b: 8192,
        };
        assert!(build_monitor_layout(&[Monitor::primary(1280, 800, None)], &none).is_err());
    }

    // ── The handler ───────────────────────────────────────────────────────

    #[test]
    fn a_request_before_the_caps_arrive_is_refused_rather_than_guessed() {
        // The limits are the server's to state. Sending before they arrive
        // would be a guess, and a guess that is wrong is indistinguishable
        // from a server that does not implement this.
        let handler = RdpedispHandler::new();
        assert!(handler.caps().is_none());
        let refusal = handler
            .request_layout(&[Monitor::primary(1280, 800, None)])
            .unwrap_err();
        assert!(format!("{refusal}").contains("caps"), "got {refusal}");
    }

    #[test]
    fn the_handler_keeps_the_caps_and_then_builds() {
        let mut handler = RdpedispHandler::new();
        handler.process(&caps_pdu(16, 8192, 8192)).unwrap();
        assert_eq!(handler.caps().unwrap().max_monitors, 16);
        let pdu = handler
            .request_layout(&[Monitor::primary(1920, 1080, None)])
            .unwrap();
        assert_eq!(le32(&pdu, 28), 1920);
        assert_eq!(le32(&pdu, 32), 1080);
    }

    /// The spike's layout: the window as the primary and a second monitor
    /// to its right (docs/design/2026-09-23-multi-monitor.md).
    fn two_monitors() -> [Monitor; 2] {
        [
            Monitor::primary(2600, 1600, None),
            Monitor {
                left: 2600,
                top: 0,
                width: 1920,
                height: 1080,
                primary: false,
                scale: None,
            },
        ]
    }

    #[test]
    fn the_handler_builds_a_layout_of_several_monitors() {
        let mut handler = RdpedispHandler::new();
        assert!(
            handler.request_layout(&two_monitors()).is_err(),
            "no caps yet"
        );
        handler.process(&caps_pdu(16, 8192, 8192)).unwrap();
        let pdu = handler.request_layout(&two_monitors()).unwrap();
        assert_eq!(le32(&pdu, 12), 2, "NumMonitors");
        assert_eq!(
            pdu,
            build_monitor_layout(&two_monitors(), &handler.caps().unwrap()).unwrap()
        );
    }

    #[test]
    fn an_unknown_pdu_leaves_the_caps_alone() {
        let mut handler = RdpedispHandler::new();
        handler.process(&caps_pdu(4, 4096, 4096)).unwrap();
        let mut other = caps_pdu(99, 1, 1);
        other[0..4].copy_from_slice(&0x77u32.to_le_bytes());
        handler.process(&other).unwrap();
        assert_eq!(
            handler.caps().unwrap().max_monitors,
            4,
            "the caps we were told, not the ones in a PDU we ignored"
        );
    }

    #[test]
    fn nearest_legal_size_rounds_an_odd_width_down_and_leaves_the_height() {
        // What a user-dragged window is half the time: 2.2.2.2.1 forbids the
        // odd width and says nothing about the odd height.
        assert_eq!(nearest_legal_size(1301, 777), (1300, 777));
    }

    #[test]
    fn nearest_legal_size_clamps_both_dimensions_into_range() {
        assert_eq!(nearest_legal_size(150, 100), (200, 200));
        assert_eq!(nearest_legal_size(9000, 9000), (8192, 8192));
        assert_eq!(nearest_legal_size(201, 8193), (200, 8192));
        assert_eq!(nearest_legal_size(0, u32::MAX), (200, 8192));
    }

    #[test]
    fn nearest_legal_size_leaves_a_legal_size_alone() {
        assert_eq!(nearest_legal_size(1920, 1080), (1920, 1080));
        assert_eq!(nearest_legal_size(200, 201), (200, 201));
    }

    proptest! {
        /// Whatever a window reports, what the helper makes of it is a layout
        /// the builder takes, and asking twice changes nothing: the helper
        /// and the checks in `build_monitor_layout` are one rule.
        #[test]
        fn nearest_legal_size_is_always_accepted_by_the_builder(
            width in any::<u32>(),
            height in any::<u32>(),
        ) {
            let (w, h) = nearest_legal_size(width, height);
            prop_assert!(build_monitor_layout(&[Monitor::primary(w, h, None)], &roomy()).is_ok());
            prop_assert_eq!(nearest_legal_size(w, h), (w, h));
        }
    }

    proptest! {
        /// Every side a layout may have (200 to 8192) at every scale has a
        /// physical size a server reads, and the DPI it divides out of it
        /// is never under the scale's own.
        #[test]
        fn every_legal_side_has_a_physical_size_at_its_scales_dpi(
            width in 200u32..=8192,
            height in 200u32..=8192,
            percent in 100u32..=500,
        ) {
            let scale = DisplayScale::new(percent, 100).unwrap();
            let (w, h) = scale.physical_size(width, height).unwrap();
            for (pixels, mm) in [(width, w), (height, h)] {
                prop_assert!((10..=10_000).contains(&mm));
                // pixels x 25.4 / mm >= 96 x percent / 100, in whole numbers.
                prop_assert!(u64::from(pixels) * 2540 >= 96 * u64::from(percent) * u64::from(mm));
            }
        }
    }

    proptest! {
        /// Untrusted bytes: this is a server-driven channel.
        #[test]
        fn parsing_arbitrary_bytes_never_panics(
            data in proptest::collection::vec(any::<u8>(), 0..256),
        ) {
            let _ = parse_server_pdu(&data);
        }

        #[test]
        fn a_handler_survives_arbitrary_bytes(
            chunks in proptest::collection::vec(
                proptest::collection::vec(any::<u8>(), 0..64), 0..8),
        ) {
            let mut handler = RdpedispHandler::new();
            for chunk in chunks {
                let _ = handler.process(&chunk);
            }
        }

        /// Every size the builder accepts is a size the parser of the same
        /// wire reads back unchanged, and the PDU is always 56 bytes.
        #[test]
        fn a_built_layout_says_back_the_size_it_was_given(
            width in (MIN_DIMENSION..=MAX_DIMENSION).prop_map(|w| w & !1),
            height in MIN_DIMENSION..=MAX_DIMENSION,
        ) {
            let pdu = build_monitor_layout(&[Monitor::primary(width, height, None)], &roomy()).unwrap();
            prop_assert_eq!(pdu.len(), 56);
            prop_assert_eq!(le32(&pdu, 4) as usize, pdu.len());
            prop_assert_eq!(le32(&pdu, 28), width);
            prop_assert_eq!(le32(&pdu, 32), height);
        }

        /// CL-50 (inventory 2026-10-17): over layouts that straddle every
        /// limit, the builder answers `Ok` exactly when the rules of
        /// 2.2.2.2.1 and the caps of 2.2.2.1 hold, spelled out here apart
        /// from the code, and on `Ok` every 40-byte entry reads back.
        #[test]
        fn a_layout_is_built_exactly_when_the_rules_hold(
            monitors in proptest::collection::vec(
                (
                    prop::sample::select(vec![-1000i32, 0, 0, 0, 640]),
                    prop::sample::select(vec![-480i32, 0, 0, 0, 400]),
                    prop::sample::select(vec![198u32, 199, 200, 201, 1000, 8192, 8193]),
                    prop::sample::select(vec![199u32, 200, 1001, 8192, 8193]),
                    any::<bool>(),
                    prop::option::of((100u32..=500, prop::sample::select(vec![100u32, 140, 180]))),
                ),
                0..5,
            ),
            max_monitors in 0u32..5,
            factor in prop::sample::select(vec![1u32, 4000, 8192]),
        ) {
            let monitors: Vec<Monitor> = monitors
                .into_iter()
                .map(|(left, top, width, height, primary, scale)| Monitor {
                    left,
                    top,
                    width,
                    height,
                    primary,
                    scale: scale.and_then(|(desktop, device)| DisplayScale::new(desktop, device)),
                })
                .collect();
            let caps = DisplayCaps { max_monitors, max_area_a: factor, max_area_b: factor };
            let area: u64 = monitors.iter().map(|m| u64::from(m.width) * u64::from(m.height)).sum();
            let legal = !monitors.is_empty()
                && monitors.len() <= max_monitors as usize
                && monitors.iter().filter(|m| m.primary).count() == 1
                && monitors.iter().all(|m| {
                    m.width % 2 == 0
                        && (200..=8192).contains(&m.width)
                        && (200..=8192).contains(&m.height)
                        && (!m.primary || (m.left, m.top) == (0, 0))
                })
                && area <= u64::from(max_monitors) * u64::from(factor) * u64::from(factor);
            match build_monitor_layout(&monitors, &caps) {
                Ok(pdu) => {
                    prop_assert!(legal);
                    prop_assert_eq!(pdu.len(), 16 + 40 * monitors.len());
                    prop_assert_eq!(le32(&pdu, 4) as usize, pdu.len());
                    prop_assert_eq!(le32(&pdu, 8), 40);
                    prop_assert_eq!(le32(&pdu, 12) as usize, monitors.len());
                    for (i, m) in monitors.iter().enumerate() {
                        let at = 16 + 40 * i;
                        prop_assert_eq!(le32(&pdu, at), u32::from(m.primary));
                        prop_assert_eq!(le32(&pdu, at + 4) as i32, m.left);
                        prop_assert_eq!(le32(&pdu, at + 8) as i32, m.top);
                        prop_assert_eq!((le32(&pdu, at + 12), le32(&pdu, at + 16)), (m.width, m.height));
                        prop_assert_eq!(&pdu[at + 20..at + 32], &[0; 12]);
                        let scale = m.scale.map_or((0, 0), |s| (s.desktop(), s.device()));
                        prop_assert_eq!((le32(&pdu, at + 32), le32(&pdu, at + 36)), scale);
                    }
                }
                Err(crate::error::RdpError::Protocol(_)) => prop_assert!(!legal),
                Err(e) => prop_assert!(false, "unexpected error {e}"),
            }
        }

        /// The caps a server sends survive the trip through the parser.
        #[test]
        fn caps_round_trip(a in any::<u32>(), b in any::<u32>(), c in any::<u32>()) {
            let parsed = parse_server_pdu(&caps_pdu(a, b, c)).unwrap();
            prop_assert_eq!(parsed, ServerPdu::Caps(DisplayCaps {
                max_monitors: a, max_area_a: b, max_area_b: c,
            }));
        }
    }

    // ── More than one monitor ─────────────────────────────────────────────

    /// Two monitors side by side: the array carries both, and the second one's
    /// corner is relative to the primary's, which is always (0, 0).
    #[test]
    fn a_layout_carries_every_monitor_it_was_given() {
        let left = Monitor::primary(1920, 1080, None);
        let right = Monitor {
            left: 1920,
            top: 0,
            width: 1280,
            height: 800,
            primary: false,
            scale: None,
        };
        let pdu = build_monitor_layout(&[left, right], &roomy()).unwrap();
        assert_eq!(
            pdu.len(),
            HEADER_LEN + 8 + 2 * MONITOR_LAYOUT_LEN as usize,
            "one DISPLAYCONTROL_MONITOR_LAYOUT each"
        );
        assert_eq!(le32(&pdu, 12), 2, "NumMonitors");
        assert_eq!(
            le32(&pdu, 8),
            MONITOR_LAYOUT_LEN,
            "MonitorLayoutSize is one"
        );
        // The header's Length counts every monitor (2.2.1.1), 96 for two; the
        // other Length tests build one monitor, where 56 would pass for both.
        assert_eq!(le32(&pdu, 4), 96, "Length counts both monitors");

        let second = HEADER_LEN + 8 + MONITOR_LAYOUT_LEN as usize;
        assert_eq!(
            le32(&pdu, HEADER_LEN + 8),
            MONITOR_PRIMARY,
            "first is primary"
        );
        assert_eq!(le32(&pdu, second), 0, "the second is not");
        assert_eq!(le32(&pdu, second + 4) as i32, 1920, "Left");
        assert_eq!(le32(&pdu, second + 8) as i32, 0, "Top");
        assert_eq!(le32(&pdu, second + 12), 1280, "Width");
    }

    /// 2.2.2.2.1 positions every monitor relative to "the monitor designated
    /// as the primary display monitor", so a layout without exactly one has
    /// no origin to be relative to.
    #[test]
    fn a_layout_needs_exactly_one_primary() {
        let second = Monitor {
            left: 1920,
            ..Monitor::primary(1280, 800, None)
        };
        assert!(
            build_monitor_layout(&[second, Monitor::primary(1920, 1080, None)], &roomy()).is_err(),
            "two primaries name two origins"
        );
        let neither = Monitor {
            primary: false,
            ..Monitor::primary(1920, 1080, None)
        };
        assert!(
            build_monitor_layout(&[neither], &roomy()).is_err(),
            "none names no origin"
        );
        assert!(
            build_monitor_layout(&[], &roomy()).is_err(),
            "nor does empty"
        );
    }

    /// "The upper-left corner of the primary monitor is always (0, 0)."
    #[test]
    fn the_primary_monitor_sits_at_the_origin() {
        let moved = Monitor {
            left: 10,
            ..Monitor::primary(1920, 1080, None)
        };
        assert!(build_monitor_layout(&[moved], &roomy()).is_err());
    }

    /// `MaxNumMonitors` is what the server said it would take.
    #[test]
    fn a_layout_respects_the_servers_monitor_count() {
        let caps = DisplayCaps {
            max_monitors: 2,
            ..roomy()
        };
        let extra = Monitor {
            primary: false,
            ..Monitor::primary(1280, 800, None)
        };
        let two = [Monitor::primary(1280, 800, None), extra];
        assert!(build_monitor_layout(&two, &caps).is_ok());
        assert!(build_monitor_layout(&[two[0], extra, extra], &caps).is_err());
    }

    /// The area limit is the layout's, not one monitor's: "The maximum area of
    /// the monitor layout MUST NOT exceed product of the Maximum Monitor
    /// Count, Maximum Monitor Area Factor A, and Maximum Monitor Area Factor
    /// B" (3.3.5.2).
    #[test]
    fn the_area_limit_counts_every_monitor() {
        // Room for exactly one 1000x1000 monitor.
        let caps = DisplayCaps {
            max_monitors: 4,
            max_area_a: 1000,
            max_area_b: 250,
        };
        assert_eq!(caps.max_area(), 1_000_000);
        let one = Monitor::primary(1000, 1000, None);
        let two = Monitor {
            primary: false,
            left: 1000,
            ..one
        };
        assert!(build_monitor_layout(&[one], &caps).is_ok());
        assert!(
            build_monitor_layout(&[one, two], &caps).is_err(),
            "two of them is twice the area, and over"
        );
    }

    /// Every monitor is checked, not just the first.
    #[test]
    fn every_monitor_is_measured_against_the_spec() {
        let odd = Monitor {
            primary: false,
            left: 1920,
            width: 1281,
            ..Monitor::primary(1281, 800, None)
        };
        assert!(
            build_monitor_layout(&[Monitor::primary(1920, 1080, None), odd], &roomy()).is_err(),
            "2.2.2.2.1: Width MUST NOT be an odd value"
        );
    }
}
