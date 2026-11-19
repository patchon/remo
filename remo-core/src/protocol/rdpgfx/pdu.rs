//! RDPGFX wire constants and the PDUs the client sends back.
//!
//! Moved out of `rdpgfx/mod.rs` unchanged (SPLIT-RDPGFX): the command ids of
//! the MS-RDPEGFX 2.2.1.5 cmdId table, the codec ids, the capability set
//! versions and flags, the client-to-server PDU builders and the field
//! parser shared by the two surface-to-window mappings.

// ── RDPGFX command IDs ────────────────────────────────────────────────────────
pub(super) const CMDID_WIRE_TO_SURFACE_1: u16 = 0x0001;
pub(super) const CMDID_WIRE_TO_SURFACE_2: u16 = 0x0002;
pub(super) const CMDID_DELETE_ENCODING_CONTEXT: u16 = 0x0003; // 2.2.2.3
pub(super) const CMDID_SOLID_FILL: u16 = 0x0004;
pub(super) const CMDID_SURFACE_TO_SURFACE: u16 = 0x0005;
pub(super) const CMDID_SURFACE_TO_CACHE: u16 = 0x0006;
pub(super) const CMDID_CACHE_TO_SURFACE: u16 = 0x0007;
pub(super) const CMDID_EVICT_CACHE_ENTRY: u16 = 0x0008;
pub(super) const CMDID_CREATE_SURFACE: u16 = 0x0009;
pub(super) const CMDID_DELETE_SURFACE: u16 = 0x000A;
pub(super) const CMDID_START_FRAME: u16 = 0x000B;
pub(super) const CMDID_END_FRAME: u16 = 0x000C;
pub(super) const CMDID_FRAME_ACKNOWLEDGE: u16 = 0x000D;
pub(super) const CMDID_RESET_GRAPHICS: u16 = 0x000E;
pub(super) const CMDID_MAP_SURFACE_TO_OUTPUT: u16 = 0x000F;
pub(super) const CMDID_CACHE_IMPORT_OFFER: u16 = 0x0010;
// Named so the table is whole and the dispatcher's tests can send it: a reply
// answers an offer (2.2.2.17), and this client sends none, so nothing outside
// the tests names it.
#[allow(dead_code)]
pub(super) const CMDID_CACHE_IMPORT_REPLY: u16 = 0x0011;
pub(super) const CMDID_CAPS_ADVERTISE: u16 = 0x0012;
pub(super) const CMDID_CAPS_CONFIRM: u16 = 0x0013;
// 0x0014 is not assigned by the cmdId table (MS-RDPEGFX 2.2.1.5).
pub(super) const CMDID_MAP_SURFACE_TO_WINDOW: u16 = 0x0015; // 2.2.2.20
pub(super) const CMDID_QOE_FRAME_ACKNOWLEDGE: u16 = 0x0016; // 2.2.2.21, client to server
pub(super) const CMDID_MAP_SURFACE_TO_SCALED_OUTPUT: u16 = 0x0017; // 2.2.2.22
pub(super) const CMDID_MAP_SURFACE_TO_SCALED_WINDOW: u16 = 0x0018; // 2.2.2.23

// ── Codec IDs ─────────────────────────────────────────────────────────────────
pub(super) const CODEC_UNCOMPRESSED: u16 = 0x0000;
pub(super) const CODEC_CLEARCODEC: u16 = 0x0008; // 2.2.4.1
pub(super) const CODEC_CAPROGRESSIVE: u16 = 0x0009; // WTS2's only codec (2.2.2.2)
pub(super) const CODEC_PLANAR: u16 = 0x000A; // 2.2.4.3
pub(super) const CODEC_AVC420: u16 = 0x000B;
pub(super) const CODEC_AVC444: u16 = 0x000E;
pub(super) const CODEC_AVC444V2: u16 = 0x000F;

// ── Capability versions ───────────────────────────────────────────────────────
pub(super) const CAP_VERSION_8: u32 = 0x00080004;
pub(super) const CAP_VERSION_81: u32 = 0x00080105;
pub(super) const CAP_VERSION_10: u32 = 0x000A0002;
pub(super) const CAP_VERSION_101: u32 = 0x000A0100;
pub(super) const CAP_VERSION_102: u32 = 0x000A0200;
pub(super) const CAP_VERSION_103: u32 = 0x000A0301;
pub(super) const CAP_VERSION_104: u32 = 0x000A0400;
pub(super) const CAP_VERSION_105: u32 = 0x000A0502;
pub(super) const CAP_VERSION_106: u32 = 0x000A0600;
/// FreeRDP's `RDPGFX_CAPVERSION_106_ERR`: the value an earlier revision of
/// MS-RDPEGFX gave RDPGFX_CAPSET_VERSION106, which FreeRDP advertises beside
/// the corrected one. It is the 10.6 set under another number, so it is
/// advertised and bounded as 10.6.
pub(super) const CAP_VERSION_106_ERR: u32 = 0x000A0601;
pub(super) const CAP_VERSION_107: u32 = 0x000A0701;

// Capability flags (2.2.3.1, 2.2.3.2, 2.2.3.3): the ones this client
// advertises or bounds its cache by. RDPGFX_CAPS_FLAG_AVC_THINCLIENT
// (0x00000040, 2.2.3.6) is left out on purpose: the specification says it
// "indicates that the client prefers the MPEG-4 AVC/H.264 Codec in YUV444
// mode", which is the view this client drops (CH-13), so setting it would
// ask for more of what is thrown away. D-15 of
// docs/audit/2026-10-30-full-review/decisions.md asked for the flag under
// the opposite reading (a preference for AVC420) and was not done for that
// reason.
pub(super) const CAP_FLAG_THIN_CLIENT: u32 = 0x00000001;
pub(super) const CAP_FLAG_SMALL_CACHE: u32 = 0x00000002;
pub(super) const CAP_FLAG_AVC420_ENABLED: u32 = 0x00000010;
/// RDPGFX_CAPS_FLAG_AVC_DISABLED (2.2.3.3 and the later sets with flags):
/// the server may send neither AVC420 nor AVC444. Read only to say so.
pub(super) const CAP_FLAG_AVC_DISABLED: u32 = 0x00000020;
/// RDPGFX_CAPS_FLAG_SCALEDMAP_DISABLE, which only the 10.7 set carries
/// (2.2.3.10): the client does not support RDPGFX_MAP_SURFACE_TO_SCALED_OUTPUT_PDU
/// (2.2.2.22) and RDPGFX_MAP_SURFACE_TO_SCALED_WINDOW_PDU (2.2.2.23). This
/// client keeps only a scaled mapping's origin, so it says so where it can;
/// the sets before 10.7 have no such flag (COR-010, D-13).
pub(super) const CAP_FLAG_SCALEDMAP_DISABLE: u32 = 0x00000080;

/// The capability set a CAPS_CONFIRM carries, as its log line says it: the
/// set's name in MS-RDPEGFX 2.2.3, its flags, and which H.264 the set lets
/// the server send. Only what the set allows: whether the server sends
/// H.264 at all is its choice, frame by frame (2.2.2.1's codecId).
pub(super) fn confirmed_caps(version: u32, flags: Option<u32>) -> String {
    const BOTH: &str = "H.264 allowed (AVC420 and AVC444)";
    const NONE: &str = "no H.264";
    let (name, h264) = match version {
        // 2.2.3.1: 8.0 knows no AVC codec.
        CAP_VERSION_8 => ("8", NONE),
        // 2.2.3.2: AVC420 only, and only with AVC420_ENABLED.
        CAP_VERSION_81 => (
            "8.1",
            if flags.is_some_and(|f| f & CAP_FLAG_AVC420_ENABLED != 0) {
                "H.264 allowed (AVC420)"
            } else {
                NONE
            },
        ),
        // 2.2.3.4: sixteen reserved bytes, no AVC_DISABLED to set.
        CAP_VERSION_101 => ("10.1", BOTH),
        CAP_VERSION_10 | CAP_VERSION_102 | CAP_VERSION_103 | CAP_VERSION_104 | CAP_VERSION_105
        | CAP_VERSION_106 | CAP_VERSION_106_ERR | CAP_VERSION_107 => {
            let name = match version {
                CAP_VERSION_10 => "10",
                CAP_VERSION_102 => "10.2",
                CAP_VERSION_103 => "10.3",
                CAP_VERSION_104 => "10.4",
                CAP_VERSION_105 => "10.5",
                CAP_VERSION_106 | CAP_VERSION_106_ERR => "10.6",
                _ => "10.7",
            };
            match flags {
                Some(f) if f & CAP_FLAG_AVC_DISABLED != 0 => (name, NONE),
                Some(_) => (name, BOTH),
                None => (name, "its flags missing"),
            }
        }
        _ => {
            return format!("capability set 0x{version:08X}, which MS-RDPEGFX 2.2.3 does not name");
        }
    };
    match flags {
        Some(f) if version != CAP_VERSION_101 => {
            format!("capability set {name}, flags 0x{f:08X}: {h264}")
        }
        _ => format!("capability set {name}: {h264}"),
    }
}

pub(super) const GFX_HEADER_SIZE: usize = 8;

/// Build RDPGFX_CAPS_ADVERTISE_PDU (MS-RDPEGFX 2.2.2.18, client→server).
/// Advertises multiple capability sets so the server can pick the highest it supports.
/// Crate-private: frontends get these bytes from `RdpgfxHandler::on_channel_created`,
/// so the encoding stays an internal choice (finding CP-13).
pub(crate) fn build_caps_advertise() -> Vec<u8> {
    let mut caps = Vec::new();

    // capsSetCount
    caps.extend_from_slice(&11u16.to_le_bytes());

    let push_cap = |caps: &mut Vec<u8>, version: u32, flags: u32| {
        caps.extend_from_slice(&version.to_le_bytes());
        caps.extend_from_slice(&4u32.to_le_bytes()); // capsDataLength
        caps.extend_from_slice(&flags.to_le_bytes());
    };
    // SMALL_CACHE and not THINCLIENT, which besides the cache's 16 MB says
    // the RemoteFX Codec MUST be used in place of the RemoteFX Progressive
    // Codec (2.2.3.1), and core does not decode RemoteFX: a server that
    // confirms this set alone, given THINCLIENT, sends the screen in it
    // (Windows Server 2025, measured 2026-11-19) and the page shows nothing.
    // FreeRDP's client advertises the same (`rdpgfx_main.c`).
    push_cap(&mut caps, CAP_VERSION_8, CAP_FLAG_SMALL_CACHE);
    push_cap(
        &mut caps,
        CAP_VERSION_81,
        CAP_FLAG_SMALL_CACHE | CAP_FLAG_AVC420_ENABLED,
    );
    push_cap(&mut caps, CAP_VERSION_10, CAP_FLAG_SMALL_CACHE);
    caps.extend_from_slice(&CAP_VERSION_101.to_le_bytes());
    caps.extend_from_slice(&16u32.to_le_bytes());
    caps.extend_from_slice(&[0u8; 16]);
    push_cap(&mut caps, CAP_VERSION_102, CAP_FLAG_SMALL_CACHE);
    push_cap(&mut caps, CAP_VERSION_103, 0);
    push_cap(&mut caps, CAP_VERSION_104, CAP_FLAG_SMALL_CACHE);
    push_cap(&mut caps, CAP_VERSION_105, CAP_FLAG_SMALL_CACHE);
    push_cap(&mut caps, CAP_VERSION_106, CAP_FLAG_SMALL_CACHE);
    push_cap(&mut caps, CAP_VERSION_106_ERR, CAP_FLAG_SMALL_CACHE);
    // 10.7's set is the one with a word for scaled mappings (2.2.3.10); the
    // sets before it have none, so a server on one of them may still send
    // RDPGFX_MAP_SURFACE_TO_SCALED_OUTPUT_PDU, whose origin alone is kept.
    push_cap(
        &mut caps,
        CAP_VERSION_107,
        CAP_FLAG_SMALL_CACHE | CAP_FLAG_SCALEDMAP_DISABLE,
    );

    // pduLength (MS-RDPEGFX 2.2.1.5) is a UINT32 over a capability list
    // built here out of fixed entries, so the saturation cannot be reached;
    // it is there so a wrapped length could never describe this PDU.
    let total = GFX_HEADER_SIZE + caps.len();
    let pdu_len = u32::try_from(total).unwrap_or(u32::MAX);
    let mut pdu = Vec::with_capacity(total);
    pdu.extend_from_slice(&CMDID_CAPS_ADVERTISE.to_le_bytes());
    pdu.extend_from_slice(&0u16.to_le_bytes()); // flags
    pdu.extend_from_slice(&pdu_len.to_le_bytes());
    pdu.extend_from_slice(&caps);
    pdu
}

/// Length of the surface-to-window mapping fields shared by MS-RDPEGFX
/// 2.2.2.20 and 2.2.2.23: surfaceId (2) + windowId (8) + mappedWidth (4) +
/// mappedHeight (4).
pub(super) const WINDOW_MAPPING_LEN: usize = 18;

/// Parse those shared fields, returning (surfaceId, windowId, mappedWidth,
/// mappedHeight), or `None` if the body is shorter than they are.
pub(super) fn parse_window_mapping(data: &[u8]) -> Option<(u16, u64, u32, u32)> {
    if data.len() < WINDOW_MAPPING_LEN {
        return None;
    }
    let id = u16::from_le_bytes(data[0..2].try_into().ok()?);
    let window_id = u64::from_le_bytes(data[2..10].try_into().ok()?);
    let w = u32::from_le_bytes(data[10..14].try_into().ok()?);
    let h = u32::from_le_bytes(data[14..18].try_into().ok()?);
    Some((id, window_id, w, h))
}

/// Build RDPGFX_FRAME_ACKNOWLEDGE_PDU (MS-RDPEGFX 2.2.2.13, client→server).
/// queue_depth: the queueDepth field, the bytes the client holds unprocessed,
/// with 0 meaning QUEUE_DEPTH_UNAVAILABLE and 0xFFFFFFFF
/// SUSPEND_FRAME_ACKNOWLEDGEMENT.
/// total_decoded: cumulative number of frames decoded since connection start.
pub(super) fn build_frame_ack(frame_id: u32, queue_depth: u32, total_decoded: u32) -> Vec<u8> {
    let mut pdu = vec![0u8; 20];
    pdu[0..2].copy_from_slice(&CMDID_FRAME_ACKNOWLEDGE.to_le_bytes());
    // pdu[2..4] = flags = 0
    pdu[4..8].copy_from_slice(&20u32.to_le_bytes()); // pduLength
    pdu[8..12].copy_from_slice(&queue_depth.to_le_bytes());
    pdu[12..16].copy_from_slice(&frame_id.to_le_bytes());
    pdu[16..20].copy_from_slice(&total_decoded.to_le_bytes()); // totalFramesDecoded
    pdu
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(pdu: &[u8]) -> (u16, u16, u32) {
        (
            u16::from_le_bytes([pdu[0], pdu[1]]),
            u16::from_le_bytes([pdu[2], pdu[3]]),
            u32::from_le_bytes([pdu[4], pdu[5], pdu[6], pdu[7]]),
        )
    }

    // MS-RDPEGFX 2.2.2.18 RDPGFX_CAPS_ADVERTISE_PDU

    #[test]
    fn caps_advertise_announces_eleven_capability_sets_in_ascending_order() {
        let pdu = build_caps_advertise();
        assert_eq!(header(&pdu), (CMDID_CAPS_ADVERTISE, 0, pdu.len() as u32));
        // 8 header + 2 capsSetCount + 10 sets of 12 bytes + one 10.1 set of 24
        assert_eq!(pdu.len(), 8 + 2 + 10 * 12 + 24);
        assert_eq!(u16::from_le_bytes([pdu[8], pdu[9]]), 11);

        let mut off = 10;
        let mut seen = Vec::new();
        while off < pdu.len() {
            let version = u32::from_le_bytes([pdu[off], pdu[off + 1], pdu[off + 2], pdu[off + 3]]);
            let len = u32::from_le_bytes([pdu[off + 4], pdu[off + 5], pdu[off + 6], pdu[off + 7]])
                as usize;
            let data = &pdu[off + 8..off + 8 + len];
            seen.push((version, data.to_vec()));
            off += 8 + len;
        }
        let versions: Vec<u32> = seen.iter().map(|(v, _)| *v).collect();
        assert_eq!(
            versions,
            [
                CAP_VERSION_8,
                CAP_VERSION_81,
                CAP_VERSION_10,
                CAP_VERSION_101,
                CAP_VERSION_102,
                CAP_VERSION_103,
                CAP_VERSION_104,
                CAP_VERSION_105,
                CAP_VERSION_106,
                CAP_VERSION_106_ERR,
                CAP_VERSION_107,
            ]
        );
        let flags = |i: usize| u32::from_le_bytes(seen[i].1[..4].try_into().unwrap());
        // Never THINCLIENT, which makes the RemoteFX Codec the server's
        // (2.2.3.1), and core does not decode it: Windows Server 2025, given
        // the 8.0 set alone, sent its whole screen in RemoteFX under
        // THINCLIENT and ClearCodec and Progressive under SMALL_CACHE.
        assert_eq!(flags(0), CAP_FLAG_SMALL_CACHE);
        assert_eq!(flags(1), CAP_FLAG_SMALL_CACHE | CAP_FLAG_AVC420_ENABLED);
        assert_eq!(flags(2), CAP_FLAG_SMALL_CACHE);
        assert_eq!(seen[3].1, [0u8; 16], "10.1 carries 16 zero bytes");
        assert_eq!(flags(5), 0, "10.3 advertises no flags");
        // 10.7 alone says that scaled mappings are not supported: its set is
        // the one MS-RDPEGFX gives the flag (2.2.3.10); 10.6's (2.2.3.9) has
        // no such flag.
        assert_eq!(
            flags(10),
            CAP_FLAG_SMALL_CACHE | CAP_FLAG_SCALEDMAP_DISABLE,
            "10.7 with SCALEDMAP_DISABLE"
        );
        for i in [4, 6, 7, 8, 9] {
            assert_eq!(flags(i), CAP_FLAG_SMALL_CACHE, "set {i}");
        }
    }

    /// The confirmed set's log line names the set and which H.264 it
    /// allows, by 2.2.3's flags.
    #[test]
    fn a_confirmed_set_is_named_with_the_h264_it_allows() {
        use super::confirmed_caps;
        assert_eq!(
            confirmed_caps(CAP_VERSION_107, Some(CAP_FLAG_SMALL_CACHE)),
            "capability set 10.7, flags 0x00000002: H.264 allowed (AVC420 and AVC444)"
        );
        assert_eq!(
            confirmed_caps(CAP_VERSION_105, Some(0x20)),
            "capability set 10.5, flags 0x00000020: no H.264"
        );
        assert_eq!(
            confirmed_caps(CAP_VERSION_106_ERR, Some(0)),
            "capability set 10.6, flags 0x00000000: H.264 allowed (AVC420 and AVC444)"
        );
        assert_eq!(
            confirmed_caps(CAP_VERSION_101, Some(0)),
            "capability set 10.1: H.264 allowed (AVC420 and AVC444)"
        );
        assert_eq!(
            confirmed_caps(CAP_VERSION_81, Some(CAP_FLAG_AVC420_ENABLED)),
            "capability set 8.1, flags 0x00000010: H.264 allowed (AVC420)"
        );
        // cargo-mutants (2026-10-30): 8.1's `&` read as `|` lived, as did
        // the deletion of the names of 10, 10.2 and 10.3.
        assert_eq!(
            confirmed_caps(CAP_VERSION_81, Some(CAP_FLAG_SMALL_CACHE)),
            "capability set 8.1, flags 0x00000002: no H.264"
        );
        assert_eq!(
            confirmed_caps(CAP_VERSION_10, Some(0)),
            "capability set 10, flags 0x00000000: H.264 allowed (AVC420 and AVC444)"
        );
        assert_eq!(
            confirmed_caps(CAP_VERSION_102, Some(0)),
            "capability set 10.2, flags 0x00000000: H.264 allowed (AVC420 and AVC444)"
        );
        assert_eq!(
            confirmed_caps(CAP_VERSION_103, Some(0)),
            "capability set 10.3, flags 0x00000000: H.264 allowed (AVC420 and AVC444)"
        );
        assert_eq!(
            confirmed_caps(CAP_VERSION_8, Some(CAP_FLAG_THIN_CLIENT)),
            "capability set 8, flags 0x00000001: no H.264"
        );
        assert_eq!(
            confirmed_caps(CAP_VERSION_104, None),
            "capability set 10.4: its flags missing"
        );
        assert_eq!(
            confirmed_caps(0x000B_0000, Some(0)),
            "capability set 0x000B0000, which MS-RDPEGFX 2.2.3 does not name"
        );
    }

    // MS-RDPEGFX 2.2.2.13 RDPGFX_FRAME_ACKNOWLEDGE_PDU

    #[test]
    fn frame_ack_layout_is_queue_depth_frame_id_total_decoded() {
        let ack = build_frame_ack(0x0102_0304, 3, 9);
        assert_eq!(ack.len(), 20);
        assert_eq!(header(&ack), (CMDID_FRAME_ACKNOWLEDGE, 0, 20));
        assert_eq!(&ack[8..12], &3u32.to_le_bytes());
        assert_eq!(&ack[12..16], &0x0102_0304u32.to_le_bytes());
        assert_eq!(&ack[16..20], &9u32.to_le_bytes());
    }
}
