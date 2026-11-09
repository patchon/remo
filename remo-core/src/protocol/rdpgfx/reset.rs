//! The monitor list a ResetGraphics carries (MS-RDPEGFX 2.2.2.14).
//!
//! A server that honours a multi-monitor layout answers with one
//! ResetGraphics whose `width` x `height` is the bounding box of every monitor
//! and whose `monitorDefArray` says where each one is; a frontend with one
//! window per monitor needs that list to know which part of the desktop each
//! window draws. It is the server's answer, so a frontend draws it rather than
//! the layout it asked for.

use crate::error::RdpError;

/// The most monitors a ResetGraphics may describe: `monitorCount` "MUST NOT
/// be greater than 16" (MS-RDPEGFX 2.2.2.14).
const MAX_MONITORS: u32 = 16;

/// One TS_MONITOR_DEF (MS-RDPBCGR 2.2.1.3.6.1): four signed 32-bit bounds
/// and a flags word.
const MONITOR_DEF_LEN: usize = 20;

/// `TS_MONITOR_PRIMARY` in a TS_MONITOR_DEF's `flags`.
const TS_MONITOR_PRIMARY: u32 = 0x0000_0001;

/// What a ResetGraphics said the desktop now is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphicsReset {
    /// The graphics output buffer's width: with several monitors, the width
    /// of the box around all of them.
    pub width: u16,
    /// The graphics output buffer's height.
    pub height: u16,
    /// Where each monitor is, in the order the server listed them. Empty when
    /// the server described none (`monitorCount` 0) or described them in a
    /// way the spec does not allow, which is logged.
    pub monitors: Vec<MonitorArea>,
}

/// One monitor in a server's layout, from a TS_MONITOR_DEF.
///
/// The spec gives inclusive bounds; this carries a size instead, so a
/// one-pixel-wide monitor is `width` 1 rather than `right == left`.
/// Coordinates are the server's virtual-desktop coordinates, in which the
/// primary monitor's corner is the origin and a monitor to its left or above
/// it has a negative `left` or `top` (MS-RDPBCGR 2.2.1.3.6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorArea {
    /// x of the upper-left corner.
    pub left: i32,
    /// y of the upper-left corner.
    pub top: i32,
    /// Width in pixels, at least 1.
    pub width: u32,
    /// Height in pixels, at least 1.
    pub height: u32,
    /// `TS_MONITOR_PRIMARY` was set.
    pub primary: bool,
}

/// The `monitorCount` and `monitorDefArray` of a ResetGraphics, given the
/// bytes from `monitorCount` on (the PDU after its `width` and `height`).
///
/// Trailing bytes are the PDU's `pad`, which fills it out to 340 bytes, and
/// are not read.
///
/// # Errors
///
/// [`RdpError::Protocol`] naming what was wrong: no `monitorCount`, a count
/// over 16, fewer definitions than the count says, or a monitor whose right
/// or bottom bound is before its left or top.
pub(super) fn monitor_defs(data: &[u8]) -> Result<Vec<MonitorArea>, RdpError> {
    let count = read_u32(data, 0)
        .ok_or_else(|| RdpError::Protocol("ResetGraphics has no monitorCount".into()))?;
    if count > MAX_MONITORS {
        return Err(RdpError::Protocol(format!(
            "ResetGraphics monitorCount={count} is over MS-RDPEGFX 2.2.2.14's {MAX_MONITORS}"
        )));
    }
    // At most 16, checked above, so the allocation is bounded.
    let count = count as usize;
    let mut monitors = Vec::with_capacity(count);
    for i in 0..count {
        let at = 4 + i * MONITOR_DEF_LEN;
        // Two's complement, as MS-RDPBCGR 2.2.1.3.6.1 writes the bounds.
        let bound =
            |n: usize| read_u32(data, at + 4 * n).map(|v| i32::from_le_bytes(v.to_le_bytes()));
        let (Some(left), Some(top), Some(right), Some(bottom), Some(flags)) = (
            bound(0),
            bound(1),
            bound(2),
            bound(3),
            read_u32(data, at + 16),
        ) else {
            return Err(RdpError::Protocol(format!(
                "ResetGraphics monitorCount={count} but only {i} TS_MONITOR_DEF fit"
            )));
        };
        let (Some(width), Some(height)) = (span(left, right), span(top, bottom)) else {
            return Err(RdpError::Protocol(format!(
                "ResetGraphics monitor {i} runs from ({left}, {top}) back to ({right}, {bottom})"
            )));
        };
        monitors.push(MonitorArea {
            left,
            top,
            width,
            height,
            primary: flags & TS_MONITOR_PRIMARY != 0,
        });
    }
    Ok(monitors)
}

/// The size of an inclusive range, or `None` when it ends before it starts.
fn span(first: i32, last: i32) -> Option<u32> {
    let len = i64::from(last) - i64::from(first) + 1;
    u32::try_from(len).ok().filter(|&n| n > 0)
}

fn read_u32(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

#[cfg(test)]
mod tests {
    use super::{monitor_defs, MonitorArea, TS_MONITOR_PRIMARY};
    use proptest::prelude::*;

    /// `monitorCount` then one TS_MONITOR_DEF per entry, from inclusive bounds.
    fn defs(monitors: &[(i32, i32, i32, i32, u32)]) -> Vec<u8> {
        let mut b = (monitors.len() as u32).to_le_bytes().to_vec();
        for &(l, t, r, bt, flags) in monitors {
            for v in [l, t, r, bt] {
                b.extend_from_slice(&v.to_le_bytes());
            }
            b.extend_from_slice(&flags.to_le_bytes());
        }
        b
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
    fn grd_answers_a_two_monitor_layout_with_both_monitors() {
        // What gnome-remote-desktop sent on 2026-09-23 for a 2600x1600 primary
        // with a 1920x1080 monitor to its right, in a 4520x1600 reset
        // (docs/design/2026-09-23-multi-monitor.md). The 340-byte PDU's pad
        // follows the array and is not read.
        let mut data = defs(&[
            (0, 0, 2599, 1599, TS_MONITOR_PRIMARY),
            (2600, 0, 4519, 1079, 0),
        ]);
        data.extend_from_slice(&[0; 280]);
        assert_eq!(
            monitor_defs(&data).unwrap(),
            vec![
                area(0, 0, 2600, 1600, true),
                area(2600, 0, 1920, 1080, false)
            ]
        );
    }

    #[test]
    fn a_monitor_left_of_the_primary_has_a_negative_left() {
        let data = defs(&[
            (0, 0, 1919, 1079, TS_MONITOR_PRIMARY),
            (-1280, 0, -1, 1023, 0),
        ]);
        assert_eq!(
            monitor_defs(&data).unwrap()[1],
            area(-1280, 0, 1280, 1024, false)
        );
    }

    #[test]
    fn no_monitors_is_an_empty_list() {
        assert_eq!(monitor_defs(&defs(&[])).unwrap(), vec![]);
    }

    #[test]
    fn a_one_pixel_monitor_is_one_pixel_wide() {
        // Inclusive bounds: right == left is one column, not none.
        let data = defs(&[(5, 5, 5, 5, TS_MONITOR_PRIMARY)]);
        assert_eq!(monitor_defs(&data).unwrap(), vec![area(5, 5, 1, 1, true)]);
    }

    #[test]
    fn what_the_spec_does_not_allow_is_refused() {
        let mut seventeen = 17u32.to_le_bytes().to_vec();
        seventeen.extend_from_slice(&[0; 17 * 20]);
        let mut short = defs(&[(0, 0, 9, 9, 1), (10, 0, 19, 9, 0)]);
        short.truncate(short.len() - 1);
        for (why, data) in [
            ("no monitorCount", vec![0, 0, 0]),
            ("over 16", seventeen),
            ("one def short", short),
            ("right before left", defs(&[(10, 0, 9, 9, 1)])),
            ("bottom before top", defs(&[(0, 10, 9, 9, 1)])),
        ] {
            assert!(monitor_defs(&data).is_err(), "{why}");
        }
    }

    #[test]
    fn the_extremes_of_i32_do_not_overflow() {
        let data = defs(&[(i32::MIN, i32::MIN, i32::MAX, i32::MAX, 1)]);
        // 2^32 pixels does not fit in a u32 width: refused, not wrapped.
        assert!(monitor_defs(&data).is_err());
        let data = defs(&[(i32::MIN, 0, i32::MAX - 1, 0, 1)]);
        assert_eq!(monitor_defs(&data).unwrap()[0].width, u32::MAX);
    }

    proptest! {
        /// Untrusted bytes: what the server sent.
        #[test]
        fn arbitrary_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..400)) {
            let _ = monitor_defs(&data);
        }

        /// A count from the wire never sizes an allocation past the spec's 16.
        #[test]
        fn a_huge_count_allocates_nothing(count in 17u32..) {
            prop_assert!(monitor_defs(&count.to_le_bytes()).is_err());
        }

        #[test]
        fn every_valid_layout_round_trips(
            monitors in proptest::collection::vec(
                (-4096i32..4096, -4096i32..4096, 1u32..8192, 1u32..8192, any::<bool>()),
                0..=16,
            ),
        ) {
            let wire: Vec<_> = monitors
                .iter()
                .map(|&(l, t, w, h, p)| (l, t, l + w as i32 - 1, t + h as i32 - 1, u32::from(p)))
                .collect();
            let expected: Vec<_> = monitors
                .iter()
                .map(|&(l, t, w, h, p)| area(l, t, w, h, p))
                .collect();
            prop_assert_eq!(monitor_defs(&defs(&wire)).unwrap(), expected);
        }
    }
}
