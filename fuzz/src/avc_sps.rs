//! The H.264 helpers core runs over a server's pictures: the Annex B walk
//! (`remo_core::avc::annexb`, ITU-T H.264 B.2) and the sequence parameter
//! set's colour rewritten (`remo_core::avc::sps`, E.1.1 and E.2.1), which
//! every key frame from a Windows server goes through
//! (`H264NalEvent` before it reaches the browser's decoder).
//!
//! The input is read three ways: as one NAL unit from its header byte, as an
//! access unit in Annex B form, and the same with a start code put in front.
//! Beside a panic the target finds a rewrite that does not hold:
//!
//! - a parameter set rewritten says the graphics channel's colour, so
//!   rewriting it again changes nothing (`with_rdp_colour` is `None` for
//!   one that "says so already"), and it keeps its header byte;
//! - an access unit rewritten keeps its NAL units, as many as before, and
//!   rewriting it again changes nothing;
//! - the walk's units lie inside the stream, in order, without overlapping,
//!   and are the slices `nal_units` hands out.

use remo_core::avc::{annexb, sps};

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    unit(data);
    stream(data);
    let mut framed = vec![0, 0, 0, 1];
    framed.extend_from_slice(data);
    stream(&framed);
}

fn unit(nal: &[u8]) {
    let Some(rewritten) = sps::with_rdp_colour(nal) else {
        return;
    };
    assert_eq!(rewritten.first(), nal.first(), "the header byte changed");
    assert!(
        sps::with_rdp_colour(&rewritten).is_none(),
        "a rewritten parameter set does not say the graphics channel's colour: {nal:02x?} \
         became {rewritten:02x?}"
    );
}

fn stream(bytes: &[u8]) {
    let ranges: Vec<_> = annexb::nal_unit_ranges(bytes).collect();
    let mut end = 0;
    for r in &ranges {
        assert!(
            r.start >= end && r.start < r.end && r.end <= bytes.len(),
            "unit {r:?} after {end} in {} bytes",
            bytes.len()
        );
        end = r.end;
    }
    let units: Vec<&[u8]> = annexb::nal_units(bytes).collect();
    assert_eq!(units.len(), ranges.len(), "two walks, two counts");
    for (unit, r) in units.iter().zip(&ranges) {
        assert_eq!(*unit, &bytes[r.clone()], "a unit is not its range");
        let _ = annexb::nal_unit_type(unit);
    }
    let Some(rewritten) = sps::stream_with_rdp_colour(bytes) else {
        return;
    };
    assert_eq!(
        annexb::nal_unit_ranges(&rewritten).count(),
        ranges.len(),
        "the rewrite changed how many units the access unit holds"
    );
    assert!(
        sps::stream_with_rdp_colour(&rewritten).is_none(),
        "a rewritten access unit changes when rewritten again"
    );
}
