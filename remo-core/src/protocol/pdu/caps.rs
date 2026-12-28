//! The capability sets exchanged during activation (MS-RDPBCGR 2.2.7).
//!
//! The server lists what it supports in its Demand Active PDU and the client
//! answers with its own list in Confirm Active; a feature is only usable if
//! both named it. This module builds the client's side —
//! [`build_all_capabilities`] emits the twenty-one sets this client sends, all
//! from constants, with only the desktop size and keyboard layout varying.
//!
//! The `CAPSTYPE_*`/`CAPSETTYPE_*` constants below are the
//! `capabilitySetType` values of TS_CAPS_SET (2.2.1.13.1.1.1) of the sets
//! this client sends.

use crate::core::io::*;
use crate::protocol::redirection::REDIRECT_CREDENTIALS;

/// TS_GENERAL_CAPABILITYSET (MS-RDPBCGR 2.2.7.1.1): OS type, protocol
/// version, bulk compression and the `extraFlags` that switch fast-path
/// output on. The osMajorType/osMinorType this client sends follow
/// [`REDIRECT_CREDENTIALS`], because gnome-remote-desktop picks which
/// credentials a redirected reconnect must use from them.
pub(crate) const CAPSTYPE_GENERAL: u16 = 0x0001;
/// TS_BITMAP_CAPABILITYSET: colour depth and the desktop size the client is
/// asking for, plus whether it accepts RLE-compressed bitmap updates.
pub(crate) const CAPSTYPE_BITMAP: u16 = 0x0002;
/// TS_ORDER_CAPABILITYSET: which drawing orders (MS-RDPEGDI) the client can
/// execute. This client claims none and gets its pixels from bitmap and
/// surface updates instead.
pub(crate) const CAPSTYPE_ORDER: u16 = 0x0003;
/// TS_CONTROL_CAPABILITYSET: who may take control of the share. Fixed values;
/// it exists because the protocol requires the set, not because anything is
/// negotiated.
pub(crate) const CAPSTYPE_CONTROL: u16 = 0x0005;
/// TS_WINDOWACTIVATION_CAPABILITYSET, another set of fixed values required by
/// the protocol. Note the gap: 0x0006 is not assigned.
pub(crate) const CAPSTYPE_ACTIVATION: u16 = 0x0007;
/// TS_POINTER_CAPABILITYSET: whether colour pointers are supported and how
/// many cache slots the client keeps — the cache
/// [`PointerEvent::Cached`](crate::client::PointerEvent::Cached) refers into.
pub(crate) const CAPSTYPE_POINTER: u16 = 0x0008;
/// TS_SHARE_CAPABILITYSET, carrying the share id. Fixed on the client side.
pub(crate) const CAPSTYPE_SHARE: u16 = 0x0009;
/// TS_COLORCACHE_CAPABILITYSET, for the palette cache of the indexed-colour
/// drawing orders. Sent with its required fixed values; unused in practice at
/// the colour depths this client asks for.
pub(crate) const CAPSTYPE_COLORCACHE: u16 = 0x000A;
/// TS_SOUND_CAPABILITYSET: whether the client plays the server's beeps,
/// which this one does not (no Play Sound PDU handler, so the flag is 0).
/// Note that this is not the audio redirection of `rdpsnd`, which negotiates
/// over its own channel.
pub(crate) const CAPSTYPE_SOUND: u16 = 0x000C;
/// TS_INPUT_CAPABILITYSET: the input methods the client uses (fast-path
/// input, Unicode events) and the keyboard layout the server maps scancodes
/// through.
pub(crate) const CAPSTYPE_INPUT: u16 = 0x000D;
/// TS_FONT_CAPABILITYSET, which says the client handles the font list
/// exchange that ends activation.
pub(crate) const CAPSTYPE_FONT: u16 = 0x000E;
/// TS_BRUSH_CAPABILITYSET: brush support for the drawing orders.
pub(crate) const CAPSTYPE_BRUSH: u16 = 0x000F;
/// TS_GLYPHCACHE_CAPABILITYSET: the glyph and fragment cache geometry for
/// text drawing orders, and which glyph support level the client offers.
pub(crate) const CAPSTYPE_GLYPHCACHE: u16 = 0x0010;
/// TS_BITMAPCACHE_CAPABILITYSET_REV2, the revision 2 bitmap cache: cell
/// counts and sizes, and whether the cache persists across connections. This
/// is the one the client sends.
pub(crate) const CAPSTYPE_BITMAPCACHE_REV2: u16 = 0x0013;
/// TS_VIRTUALCHANNEL_CAPABILITYSET: virtual channel compression and the
/// largest chunk the client accepts on a static channel.
pub(crate) const CAPSTYPE_VIRTUAL_CHANNEL: u16 = 0x0014;
/// TS_COMPDESK_CAPABILITYSET: whether the client can display a composited
/// (Aero-style) desktop.
pub(crate) const CAPSETTYPE_COMPDESK: u16 = 0x0019;
/// Remote Programs (MS-RDPERP 2.2.1.1.1): one program in place of a desktop.
pub(crate) const CAPSTYPE_RAIL: u16 = 0x0017;
/// The Window List (MS-RDPERP 2.2.1.1.2), which goes with it.
pub(crate) const CAPSTYPE_WINDOW: u16 = 0x0018;
/// TS_MULTIFRAGMENTUPDATE_CAPABILITYSET (MS-RDPBCGR 2.2.7.2.6): the
/// reassembly buffer a fast-path update may be split across. Its value is
/// [`MAX_REQUEST_SIZE`].
pub(crate) const CAPSETTYPE_MULTIFRAGMENTUPDATE: u16 = 0x001A;
/// TS_LARGE_POINTER_CAPABILITYSET: whether pointers larger than 32x32 are
/// accepted, up to 96x96 or up to 384x384 with the Fast-Path Large Pointer
/// Update. Modern desktops send them, so this client asks for both.
pub(crate) const CAPSETTYPE_LARGE_POINTER: u16 = 0x001B;
/// TS_SURFCMDS_CAPABILITYSET: the Surface Commands (Set Surface Bits, Frame
/// Marker) that carry the codec-compressed display path.
pub(crate) const CAPSETTYPE_SURFACE_COMMANDS: u16 = 0x001C;
/// TS_BITMAPCODECS_CAPABILITYSET: the codec list, each entry a GUID and its
/// properties. This client offers exactly one, NSCodec; RemoteFX is
/// deliberately not offered, and H.264 is negotiated over the graphics
/// channel rather than here.
pub(crate) const CAPSETTYPE_BITMAP_CODECS: u16 = 0x001D;
/// TS_FRAME_ACKNOWLEDGE_CAPABILITYSET (MS-RDPRFX 2.2.1.3): how many frames
/// marked by surface command frame markers the server may leave
/// unacknowledged, which commits the client to MS-RDPRFX's Frame
/// Acknowledge PDU for them. RDPGFX's own acknowledgements (MS-RDPEGFX
/// 2.2.2.13) are a different PDU on the graphics channel, not governed by
/// this set.
pub(crate) const CAPSSETTYPE_FRAME_ACKNOWLEDGE: u16 = 0x001E;

/// maxRequestSize of TS_MULTIFRAGMENTUPDATE_CAPABILITYSET (MS-RDPBCGR
/// 2.2.7.2.6): the size of the buffer used to reassemble a multi-fragment
/// FastPath update, which the server must not exceed (2.2.9.1.2.1).
pub(crate) const MAX_REQUEST_SIZE: u32 = 4_128_768;

/// A capability set length as the UINT16 of MS-RDPBCGR 2.2.1.13.1.1.1.
///
/// Every set is assembled in this file out of fixed fields, so the
/// saturation is unreachable; it is here so that a set which grew past the
/// field could not wrap into a short one and leave the server reading the
/// next set from inside this one.
fn cap_len(len: usize) -> u16 {
    u16::try_from(len).unwrap_or(u16::MAX)
}

fn build_capability(cap_type: u16, data: &[u8]) -> Vec<u8> {
    let mut buf = Vec::new();
    write_u16_le(&mut buf, cap_type);
    write_u16_le(&mut buf, cap_len(data.len() + 4));
    buf.extend_from_slice(data);
    buf
}

// CAPSTYPE_GENERAL (0x0001, MS-RDPBCGR 2.2.7.1.1): 24 bytes
fn build_general_capability() -> Vec<u8> {
    // osMajorType/osMinorType follow the redirect credential toggle: gnome-remote-desktop
    // treats 1/3 (Windows NT, mstsc) as a client that must reconnect with the system
    // credentials after a Server Redirection instead of the one-time credentials it sent;
    // 4/7 (Unix / native X server) is what FreeRDP advertises.
    let (os_major, os_minor) = REDIRECT_CREDENTIALS.os_type();
    let mut inner = Vec::new();
    write_u16_le(&mut inner, os_major); // osMajorType
    write_u16_le(&mut inner, os_minor); // osMinorType
    write_u16_le(&mut inner, 0x0200); // protocolVersion
    write_u16_le(&mut inner, 0); // pad2octetsA
    write_u16_le(&mut inner, 0); // generalCompressionTypes
                                 // extraFlags (2.2.7.1.1): FASTPATH_OUTPUT_SUPPORTED,
                                 // LONG_CREDENTIALS_SUPPORTED, NO_BITMAP_COMPRESSION_HDR. Not
                                 // AUTORECONNECT_SUPPORTED: nothing here reads the Save Session Info
                                 // cookie or reconnects with it, so claiming it promised what is not done.
    write_u16_le(&mut inner, 0x0405);
    write_u16_le(&mut inner, 0); // updateCapabilityFlag
    write_u16_le(&mut inner, 0); // remoteUnshareFlag
    write_u16_le(&mut inner, 0); // generalCompressionLevel
    write_u8(&mut inner, 1); // refreshRectSupport
    write_u8(&mut inner, 1); // suppressOutputSupport
    build_capability(CAPSTYPE_GENERAL, &inner)
}

// CAPSTYPE_BITMAP (0x0002, MS-RDPBCGR 2.2.7.1.2): 28 bytes
fn build_bitmap_capability(width: u16, height: u16) -> Vec<u8> {
    let mut inner = Vec::new();
    write_u16_le(&mut inner, 32); // preferredBitsPerPixel
    write_u16_le(&mut inner, 1); // receive1BitPerPixel
    write_u16_le(&mut inner, 1); // receive4BitsPerPixel
    write_u16_le(&mut inner, 1); // receive8BitsPerPixel
    write_u16_le(&mut inner, width);
    write_u16_le(&mut inner, height);
    write_u16_le(&mut inner, 0); // pad2octets
    write_u16_le(&mut inner, 1); // desktopResizeFlag
    write_u16_le(&mut inner, 1); // bitmapCompressionFlag
    write_u8(&mut inner, 0); // highColorFlags
    write_u8(&mut inner, 0); // drawingFlags
    write_u16_le(&mut inner, 1); // multipleRectangleSupport
    write_u16_le(&mut inner, 0); // pad2octetsB
    build_capability(CAPSTYPE_BITMAP, &inner)
}

// CAPSTYPE_ORDER (0x0003, MS-RDPBCGR 2.2.7.1.3): 88 bytes (84 inner)
fn build_order_capability() -> Vec<u8> {
    let mut inner = vec![0u8; 16]; // terminalDescriptor[16]
    write_u32_le(&mut inner, 0); // pad4octetsA
    write_u16_le(&mut inner, 1); // desktopSaveXGranularity
    write_u16_le(&mut inner, 20); // desktopSaveYGranularity
    write_u16_le(&mut inner, 0); // pad2octetsA
    write_u16_le(&mut inner, 1); // maximumOrderLevel
    write_u16_le(&mut inner, 0); // numberFonts
    write_u16_le(&mut inner, 0x00AA); // orderFlags
                                      // orderSupport[32]: none. Nothing here parses or draws a drawing order
                                      // (MS-RDPEGDI), so claiming one would leave its pixels undrawn; the
                                      // pixels come from bitmap updates and RDPGFX instead (CL-8).
    inner.extend_from_slice(&[0u8; 32]);
    write_u16_le(&mut inner, 0); // textFlags
    write_u16_le(&mut inner, 0); // orderSupportExFlags: no alternate secondary orders
    write_u32_le(&mut inner, 0); // pad4octetsB
    write_u32_le(&mut inner, 480 * 480); // desktopSaveSize
    write_u16_le(&mut inner, 0); // pad2octetsC
    write_u16_le(&mut inner, 0); // pad2octetsD
    write_u16_le(&mut inner, 1252); // textANSICodePage
    write_u16_le(&mut inner, 0); // pad2octetsE
    build_capability(CAPSTYPE_ORDER, &inner)
}

// CAPSTYPE_BITMAPCACHE_REV2 (0x0013, MS-RDPBCGR 2.2.7.1.4.2): 40 bytes
fn build_bitmapcache_rev2_capability() -> Vec<u8> {
    let mut inner = Vec::new();
    write_u16_le(&mut inner, 2); // cacheFlags (ALLOW_CACHE_WAITING_LIST_FLAG)
    write_u8(&mut inner, 0); // pad2
    write_u8(&mut inner, 5); // numCellCaches
    write_u32_le(&mut inner, 600); // bitmapCache0CellInfo
    write_u32_le(&mut inner, 600); // bitmapCache1CellInfo
    write_u32_le(&mut inner, 2048); // bitmapCache2CellInfo
    write_u32_le(&mut inner, 4096); // bitmapCache3CellInfo
    write_u32_le(&mut inner, 2048); // bitmapCache4CellInfo
    inner.extend_from_slice(&[0u8; 12]); // pad3
    build_capability(CAPSTYPE_BITMAPCACHE_REV2, &inner)
}

// CAPSTYPE_CONTROL (0x0005, MS-RDPBCGR 2.2.7.2.2): 12 bytes
fn build_control_capability() -> Vec<u8> {
    let mut inner = Vec::new();
    write_u16_le(&mut inner, 0); // controlFlags
    write_u16_le(&mut inner, 0); // remoteDetachFlag
    write_u16_le(&mut inner, 2); // controlInterest
    write_u16_le(&mut inner, 2); // detachInterest
    build_capability(CAPSTYPE_CONTROL, &inner)
}

// CAPSTYPE_ACTIVATION (0x0007, MS-RDPBCGR 2.2.7.2.3): 12 bytes
fn build_activation_capability() -> Vec<u8> {
    let mut inner = Vec::new();
    write_u16_le(&mut inner, 0); // helpKeyFlag
    write_u16_le(&mut inner, 0); // helpKeyIndexFlag
    write_u16_le(&mut inner, 0); // helpExtendedKeyFlag
    write_u16_le(&mut inner, 0); // windowManagerKeyFlag
    build_capability(CAPSTYPE_ACTIVATION, &inner)
}

// CAPSTYPE_POINTER (0x0008, MS-RDPBCGR 2.2.7.1.5): 10 bytes
fn build_pointer_capability() -> Vec<u8> {
    let mut inner = Vec::new();
    write_u16_le(&mut inner, 1); // colorPointerFlag
    write_u16_le(&mut inner, crate::display::pointer::POINTER_CACHE_SIZE); // colorPointerCacheSize
    write_u16_le(&mut inner, crate::display::pointer::POINTER_CACHE_SIZE); // pointerCacheSize
    build_capability(CAPSTYPE_POINTER, &inner)
}

// CAPSTYPE_SHARE (0x0009, MS-RDPBCGR 2.2.7.2.4): 8 bytes
fn build_share_capability() -> Vec<u8> {
    let mut inner = Vec::new();
    write_u16_le(&mut inner, 0); // nodeId
    write_u16_le(&mut inner, 0); // pad2octets
    build_capability(CAPSTYPE_SHARE, &inner)
}

// CAPSTYPE_COLORCACHE (0x000A): 8 bytes
fn build_colorcache_capability() -> Vec<u8> {
    let mut inner = Vec::new();
    write_u16_le(&mut inner, 6); // cacheSize
    write_u16_le(&mut inner, 0); // pad2octets
    build_capability(CAPSTYPE_COLORCACHE, &inner)
}

// CAPSTYPE_SOUND (0x000C, MS-RDPBCGR 2.2.7.1.11): 8 bytes
fn build_sound_capability() -> Vec<u8> {
    let mut inner = Vec::new();
    // soundFlags: no SOUND_BEEPS_FLAG, since nothing here plays the Play
    // Sound PDU (2.2.9.1.1.5.1) a server sends a client that sets it; it
    // fell into the unhandled-PDU debug line.
    write_u16_le(&mut inner, 0);
    write_u16_le(&mut inner, 0); // pad2octets
    build_capability(CAPSTYPE_SOUND, &inner)
}

/// TS_INPUT_CAPABILITYSET inputFlags (MS-RDPBCGR 2.2.7.1.6): the server
/// supports fast-path input (2.2.8.1.2).
///
/// Not 0x0008 -- that is `INPUT_FLAG_FASTPATH_INPUT`, which only RDP 5.0 and
/// 5.1 servers advertise. Every server since says 0x0020, and a client that
/// checks the wrong bit sends slow-path to all of them.
pub(crate) const INPUT_FLAG_FASTPATH_INPUT2: u16 = 0x0020;

/// TS_INPUT_CAPABILITYSET inputFlags (MS-RDPBCGR 2.2.7.1.6): the server takes
/// Unicode keyboard events (2.2.8.1.1.3.1.1.2, 2.2.8.1.2.2.2). This client
/// advertises it too, as the flag also says it may send them.
pub const INPUT_FLAG_UNICODE: u16 = 0x0010;
/// TS_INPUT_FLAG_MOUSE_HWHEEL (2.2.7.1.6): the horizontal wheel, whose
/// PTRFLAGS_HWHEEL "MUST NOT be sent to a server that does not indicate
/// support" (2.2.8.1.1.3.1.1.3).
pub(crate) const INPUT_FLAG_MOUSE_HWHEEL: u16 = 0x0100;

/// The server's `inputFlags` from the Input Capability Set of a Demand
/// Active, or `None` when it sent none this client could read.
///
/// `pos` is the offset just past `shareId`, which is where both `login` and
/// `recv_event` leave their cursor after reading it. From there the layout is
/// MS-RDPBCGR 2.2.1.13.1: `lengthSourceDescriptor`,
/// `lengthCombinedCapabilities`, the source descriptor, `numberCapabilities`,
/// `pad2Octets`, then that many `TS_CAPS_SET`s of `capabilitySetType` and
/// `lengthCapability` -- a length that counts its own four-byte header.
///
/// Untrusted bytes, and the walk is bounded three ways: by
/// `numberCapabilities`, by the end of the buffer, and by a floor on
/// `lengthCapability`. The floor is not hypothetical -- the spec's own
/// annotated Demand Active carries a Font capability set whose length is 4
/// where the structure is 8, "due to a bug" -- and a length below the header
/// would not advance the cursor at all, so 65535 sets would be walked in
/// place.
///
/// The walk is also bounded by `lengthCombinedCapabilities`, which covers
/// `numberCapabilities`, `pad2Octets` and the sets (2.2.1.13.1.1): a set past
/// it is not this PDU's (CL-49). A length running past the buffer is held to
/// the buffer.
pub(crate) fn server_input_flags(data: &[u8], pos: usize) -> Option<u16> {
    walk_capability_sets(data, pos, |data, cap_type, set_start, cap_len| {
        if cap_type != CAPSTYPE_INPUT {
            return None;
        }
        // inputFlags is the first field after the header -- but only if
        // the set says it is that long. Reading two bytes because the
        // *buffer* has two would be reading the next field's bytes as
        // this one's, and answering with them.
        if cap_len < 6 {
            return Some(None);
        }
        let mut at = set_start + 4;
        Some(read_u16(data, &mut at))
    })
}

/// The server's `desktopWidth` and `desktopHeight` from the Bitmap
/// Capability Set (MS-RDPBCGR 2.2.7.1.2) of a Demand Active whose
/// `lengthSourceDescriptor` starts at `pos`: "the width of the desktop in
/// the session", which the Confirm Active echoes (D-12). `None` without the
/// set, or for one too short to hold both fields (`lengthCapability` under
/// 16); the walk is [`server_input_flags`]'s.
pub(crate) fn server_desktop_size(data: &[u8], pos: usize) -> Option<(u16, u16)> {
    walk_capability_sets(data, pos, |data, cap_type, set_start, cap_len| {
        if cap_type != CAPSTYPE_BITMAP {
            return None;
        }
        if cap_len < 16 {
            return Some(None);
        }
        // preferredBitsPerPixel and the three receive flags come first.
        let mut at = set_start + 12;
        let width = read_u16(data, &mut at);
        let height = read_u16(data, &mut at);
        Some(width.zip(height))
    })
}

/// What a server says of single programs in its Demand Active (MS-RDPERP
/// 2.2.1.1.1, 2.2.1.1.2): it "MUST specify" both sets to a client that asked
/// (3.3.5.1.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProgramSupport {
    /// RailSupportLevel.
    rail: u32,
    /// WndSupportLevel.
    window: u32,
    /// NumIconCaches and NumIconCacheEntries.
    icons: (u8, u16),
}

const TS_RAIL_LEVEL_SUPPORTED: u32 = 0x0000_0001;
const TS_RAIL_LEVEL_HANDSHAKE_EX_SUPPORTED: u32 = 0x0000_0080;
const TS_WINDOW_LEVEL_SUPPORTED_EX: u32 = 0x0000_0002;

/// Both sets of the Demand Active whose `lengthSourceDescriptor` starts at
/// `pos`, or `None` for a server that does not open single programs, whose
/// connection "the client MUST drop" (3.2.5.1.5): a set missing or short, or
/// one that says not supported.
pub(crate) fn server_program_support(data: &[u8], pos: usize) -> Option<ProgramSupport> {
    let field = |wanted: u16, len: usize| {
        walk_capability_sets(data, pos, |data, cap_type, set_start, cap_len| {
            (cap_type == wanted).then(|| {
                let body = data.get(set_start.checked_add(4)?..set_start.checked_add(cap_len)?)?;
                body.get(..len).map(<[u8]>::to_vec)
            })
        })
    };
    let rail = field(CAPSTYPE_RAIL, 4)?;
    let window = field(CAPSTYPE_WINDOW, 7)?;
    let support = ProgramSupport {
        rail: u32::from_le_bytes([rail[0], rail[1], rail[2], rail[3]]),
        window: u32::from_le_bytes([window[0], window[1], window[2], window[3]]),
        icons: (window[4], u16::from_le_bytes([window[5], window[6]])),
    };
    (support.rail & TS_RAIL_LEVEL_SUPPORTED != 0 && support.window != 0).then_some(support)
}

/// The two sets as the Confirm Active of a login that opens one program
/// carries them (MS-RDPERP 3.2.5.1.6), and how many they are. No level, and
/// no icon cache, past the server's: more of those than it has is what it
/// checks for (3.3.5.1.5).
pub(crate) fn build_program_capabilities(server: &ProgramSupport) -> (Vec<u8>, u16) {
    let level = TS_RAIL_LEVEL_SUPPORTED | (server.rail & TS_RAIL_LEVEL_HANDSHAKE_EX_SUPPORTED);
    let mut window = server
        .window
        .min(TS_WINDOW_LEVEL_SUPPORTED_EX)
        .to_le_bytes()
        .to_vec();
    window.push(server.icons.0);
    window.extend_from_slice(&server.icons.1.to_le_bytes());
    let mut caps = build_capability(CAPSTYPE_RAIL, &level.to_le_bytes());
    caps.extend_from_slice(&build_capability(CAPSTYPE_WINDOW, &window));
    (caps, 2)
}

/// The one walk of a Demand Active's capability sets, from the
/// `lengthSourceDescriptor` at `pos`: `read` sees each set's type, where it
/// starts and its `lengthCapability`, over `data` cut at
/// `lengthCombinedCapabilities`, and answers `None` to go on, `Some(None)`
/// to stop with nothing, or `Some(Some(found))`. A set that does not cover
/// its own header, or runs past the data, ends the walk with nothing.
fn walk_capability_sets<T>(
    data: &[u8],
    pos: usize,
    mut read: impl FnMut(&[u8], u16, usize, usize) -> Option<Option<T>>,
) -> Option<T> {
    let mut at = pos;
    let length_source = read_u16(data, &mut at)?;
    let combined = read_u16(data, &mut at)?;
    at = at.checked_add(usize::from(length_source))?;
    let end = at.saturating_add(usize::from(combined)).min(data.len());
    let data = data.get(..end)?;
    let count = read_u16(data, &mut at)?;
    let _pad = read_u16(data, &mut at)?;

    for _ in 0..count {
        let set_start = at;
        let cap_type = read_u16(data, &mut at)?;
        let cap_len = usize::from(read_u16(data, &mut at)?);
        // A set that does not cover its own header cannot be stepped over.
        if cap_len < 4 {
            return None;
        }
        if let Some(answer) = read(data, cap_type, set_start, cap_len) {
            return answer;
        }
        at = set_start.checked_add(cap_len)?;
        if at > data.len() {
            return None;
        }
    }
    None
}

/// What this client takes from a Demand Active PDU (MS-RDPBCGR 2.2.1.13.1),
/// read in one place for the login and for every reactivation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DemandActive {
    /// `shareId`, which every PDU the client sends afterwards echoes.
    pub(crate) share_id: u32,
    /// The Input Capability Set's `inputFlags`, as [`server_input_flags`].
    pub(crate) input_flags: Option<u16>,
    /// The Bitmap Capability Set's desktop size, as [`server_desktop_size`].
    pub(crate) desktop: Option<(u16, u16)>,
    /// What it says of single programs, as [`server_program_support`].
    pub(crate) programs: Option<ProgramSupport>,
}

/// The Demand Active whose `shareId` starts at `pos` (just past its Share
/// Control Header), or `None` when the PDU is too short to hold one.
pub(crate) fn parse_demand_active(data: &[u8], pos: usize) -> Option<DemandActive> {
    let mut at = pos;
    let id = data.get(at..at.checked_add(4)?)?;
    let share_id = u32::from_le_bytes([id[0], id[1], id[2], id[3]]);
    at += 4;
    Some(DemandActive {
        share_id,
        input_flags: server_input_flags(data, at),
        desktop: server_desktop_size(data, at),
        programs: server_program_support(data, at),
    })
}

/// A little-endian `u16` at `*at`, advancing it, or `None` if the buffer
/// does not hold one there.
fn read_u16(data: &[u8], at: &mut usize) -> Option<u16> {
    let end = at.checked_add(2)?;
    let bytes = data.get(*at..end)?;
    *at = end;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

// CAPSTYPE_INPUT (0x000D, MS-RDPBCGR 2.2.7.1.6): 88 bytes
fn build_input_capability(kbd_layout: u32) -> Vec<u8> {
    let mut inner = Vec::new();
    // INPUT_FLAG_SCANCODES|MOUSEX|FASTPATH_INPUT|UNICODE|FASTPATH_INPUT2
    // |MOUSE_HWHEEL: what grd advertises too (0x013D); the horizontal
    // wheel is sent only to a server whose own set has the flag (COR-005).
    write_u16_le(&mut inner, 0x013D);
    write_u16_le(&mut inner, 0);
    write_u32_le(&mut inner, kbd_layout);
    write_u32_le(&mut inner, 4); // keyboardType (IBM enhanced)
    write_u32_le(&mut inner, 0); // keyboardSubType
    write_u32_le(&mut inner, 12); // keyboardFunctionKey
    inner.extend_from_slice(&[0u8; 64]); // imeFileName
    build_capability(CAPSTYPE_INPUT, &inner)
}

// CAPSTYPE_FONT (0x000E, MS-RDPBCGR 2.2.7.2.5): 8 bytes
fn build_font_capability() -> Vec<u8> {
    let mut inner = Vec::new();
    write_u16_le(&mut inner, 1); // fontSupportFlags
    write_u16_le(&mut inner, 0); // pad2octets
    build_capability(CAPSTYPE_FONT, &inner)
}

// CAPSTYPE_BRUSH (0x000F, MS-RDPBCGR 2.2.7.1.7): 8 bytes
fn build_brush_capability() -> Vec<u8> {
    let mut inner = Vec::new();
    write_u32_le(&mut inner, 1); // brushSupportLevel (COLOR_8x8)
    build_capability(CAPSTYPE_BRUSH, &inner)
}

// CAPSTYPE_GLYPHCACHE (0x0010, MS-RDPBCGR 2.2.7.1.8): 52 bytes
fn build_glyph_capability() -> Vec<u8> {
    let mut inner = vec![0u8; 40]; // glyphCache[10] x 4 bytes each
    write_u32_le(&mut inner, 0); // fragCache
    write_u16_le(&mut inner, 0); // glyphSupportLevel
    write_u16_le(&mut inner, 0); // pad2octets
    build_capability(CAPSTYPE_GLYPHCACHE, &inner)
}

// CAPSTYPE_VIRTUAL_CHANNEL (0x0014, MS-RDPBCGR 2.2.7.1.10): 12 bytes
fn build_virtual_channel_capability() -> Vec<u8> {
    let mut inner = Vec::new();
    write_u32_le(&mut inner, 0); // flags
    write_u32_le(&mut inner, 1600); // vcChunkSize
    build_capability(CAPSTYPE_VIRTUAL_CHANNEL, &inner)
}

// CAPSETTYPE_COMPDESK (0x0019, MS-RDPBCGR 2.2.7.2.8): 6 bytes
fn build_compdesk_capability() -> Vec<u8> {
    let mut inner = Vec::new();
    write_u16_le(&mut inner, 1); // compDeskSupportLevel
    build_capability(CAPSETTYPE_COMPDESK, &inner)
}

// CAPSETTYPE_MULTIFRAGMENTUPDATE (0x001A, MS-RDPBCGR 2.2.7.2.6): 8 bytes
fn build_multifragment_capability() -> Vec<u8> {
    let mut inner = Vec::new();
    write_u32_le(&mut inner, MAX_REQUEST_SIZE);
    build_capability(CAPSETTYPE_MULTIFRAGMENTUPDATE, &inner)
}

/// LARGE_POINTER_FLAG_96x96 (MS-RDPBCGR 2.2.7.2.7): pointers of up to
/// 96x96 in the Color and New Pointer updates.
const LARGE_POINTER_FLAG_96X96: u16 = 0x0001;
/// LARGE_POINTER_FLAG_384x384 (2.2.7.2.7): pointers of up to 384x384 and
/// the Fast-Path Large Pointer Update (2.2.9.1.2.1.11) that carries them.
/// It asks maxRequestSize to be at least 608,299 bytes, which
/// [`MAX_REQUEST_SIZE`] is (held below at build time). grd sends a cursor
/// over 96 px that way whatever this flag says (PROTO-012); advertising it
/// says what core reads.
const LARGE_POINTER_FLAG_384X384: u16 = 0x0002;
const _: () = assert!(MAX_REQUEST_SIZE >= 608_299);

// CAPSETTYPE_LARGE_POINTER (0x001B, MS-RDPBCGR 2.2.7.2.7): 6 bytes
fn build_large_pointer_capability() -> Vec<u8> {
    let mut inner = Vec::new();
    // largePointerSupportFlags
    write_u16_le(
        &mut inner,
        LARGE_POINTER_FLAG_96X96 | LARGE_POINTER_FLAG_384X384,
    );
    build_capability(CAPSETTYPE_LARGE_POINTER, &inner)
}

// CAPSETTYPE_SURFACE_COMMANDS (0x001C, MS-RDPBCGR 2.2.7.2.9): 12 bytes
fn build_surface_commands_capability() -> Vec<u8> {
    let mut inner = Vec::new();
    // cmdFlags: SURFCMDS_SETSURFACEBITS, SURFCMDS_FRAMEMARKER and
    // SURFCMDS_STREAMSURFACEBITS, the surface bitmap commands and frame
    // markers this client reads.
    write_u32_le(&mut inner, 0x0002 | 0x0010 | 0x0040);
    write_u32_le(&mut inner, 0); // reserved
    build_capability(CAPSETTYPE_SURFACE_COMMANDS, &inner)
}

// CAPSETTYPE_BITMAP_CODECS (0x001D, MS-RDPBCGR 2.2.7.2.10): NSCodec support for surface commands.
fn build_bitmap_codecs_capability() -> Vec<u8> {
    // NSCodec GUID
    let nscodec_guid: [u8; 16] = [
        0xB9, 0x1B, 0x8D, 0xCA, 0x0F, 0x00, 0x4F, 0x15, 0x58, 0x9F, 0xAE, 0x2D, 0x1A, 0x87, 0xE2,
        0xD6,
    ];
    // NSCodec properties: fAllowDynamicFidelity=1, fAllowSubsampling=1, colorLossLevel=3
    let nscodec_props: [u8; 3] = [1, 1, 3];

    let mut inner = Vec::new();
    inner.push(1u8); // bitmapCodecCount
    inner.extend_from_slice(&nscodec_guid);
    inner.push(1u8); // codecID
    write_u16_le(&mut inner, cap_len(nscodec_props.len()));
    inner.extend_from_slice(&nscodec_props);
    build_capability(CAPSETTYPE_BITMAP_CODECS, &inner)
}

// CAPSSETTYPE_FRAME_ACKNOWLEDGE (0x001E, MS-RDPRFX 2.2.1.3): 8 bytes
fn build_frame_acknowledge_capability() -> Vec<u8> {
    let mut inner = Vec::new();
    write_u32_le(&mut inner, 2); // maxUnacknowledgedFrameCount
    build_capability(CAPSSETTYPE_FRAME_ACKNOWLEDGE, &inner)
}

/// Build the client's whole capability list for a Confirm Active PDU.
///
/// Returns the concatenated TS_CAPS_SET array and the number of sets in it,
/// which the PDU carries separately in `numberCapabilities`. `width` and
/// `height` go into the Bitmap set and `kbd_layout` into the Input set;
/// everything else is fixed, so the result is the same length for any
/// session.
pub fn build_all_capabilities(width: u16, height: u16, kbd_layout: u32) -> (Vec<u8>, u16) {
    let mut caps = Vec::new();
    caps.extend_from_slice(&build_general_capability());
    caps.extend_from_slice(&build_bitmap_capability(width, height));
    caps.extend_from_slice(&build_order_capability());
    caps.extend_from_slice(&build_bitmapcache_rev2_capability());
    caps.extend_from_slice(&build_control_capability());
    caps.extend_from_slice(&build_activation_capability());
    caps.extend_from_slice(&build_pointer_capability());
    caps.extend_from_slice(&build_share_capability());
    caps.extend_from_slice(&build_colorcache_capability());
    caps.extend_from_slice(&build_sound_capability());
    caps.extend_from_slice(&build_input_capability(kbd_layout));
    caps.extend_from_slice(&build_font_capability());
    caps.extend_from_slice(&build_brush_capability());
    caps.extend_from_slice(&build_glyph_capability());
    caps.extend_from_slice(&build_virtual_channel_capability());
    caps.extend_from_slice(&build_compdesk_capability());
    caps.extend_from_slice(&build_multifragment_capability());
    caps.extend_from_slice(&build_large_pointer_capability());
    caps.extend_from_slice(&build_bitmap_codecs_capability());
    caps.extend_from_slice(&build_surface_commands_capability());
    caps.extend_from_slice(&build_frame_acknowledge_capability());
    let num = 21u16;
    (caps, num)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::redirection::REDIRECT_CREDENTIALS;
    use proptest::prelude::*;

    /// Walk the TS_CAPS_SET array (MS-RDPBCGR 2.2.1.13.1.1.1): every set is
    /// capabilitySetType(2) + lengthCapability(2) + data.
    fn sets(caps: &[u8]) -> Vec<(u16, Vec<u8>)> {
        let mut out = Vec::new();
        let mut pos = 0;
        while pos < caps.len() {
            let ty = u16::from_le_bytes([caps[pos], caps[pos + 1]]);
            let len = u16::from_le_bytes([caps[pos + 2], caps[pos + 3]]) as usize;
            assert!(
                len >= 4 && pos + len <= caps.len(),
                "set {ty:#06x} len {len} at {pos}"
            );
            out.push((ty, caps[pos + 4..pos + len].to_vec()));
            pos += len;
        }
        out
    }

    /// (type, total length) of the sets in the order they are sent, with the
    /// sizes MS-RDPBCGR 2.2.7 gives for each.
    const EXPECTED: [(u16, usize); 21] = [
        (CAPSTYPE_GENERAL, 24),
        (CAPSTYPE_BITMAP, 28),
        (CAPSTYPE_ORDER, 88),
        (CAPSTYPE_BITMAPCACHE_REV2, 40),
        (CAPSTYPE_CONTROL, 12),
        (CAPSTYPE_ACTIVATION, 12),
        (CAPSTYPE_POINTER, 10),
        (CAPSTYPE_SHARE, 8),
        (CAPSTYPE_COLORCACHE, 8),
        (CAPSTYPE_SOUND, 8),
        (CAPSTYPE_INPUT, 88),
        (CAPSTYPE_FONT, 8),
        (CAPSTYPE_BRUSH, 8),
        (CAPSTYPE_GLYPHCACHE, 52),
        (CAPSTYPE_VIRTUAL_CHANNEL, 12),
        (CAPSETTYPE_COMPDESK, 6),
        (CAPSETTYPE_MULTIFRAGMENTUPDATE, 8),
        (CAPSETTYPE_LARGE_POINTER, 6),
        (CAPSETTYPE_BITMAP_CODECS, 27),
        (CAPSETTYPE_SURFACE_COMMANDS, 12),
        (CAPSSETTYPE_FRAME_ACKNOWLEDGE, 8),
    ];

    #[test]
    fn build_all_capabilities_sends_twenty_one_sets_in_a_fixed_order() {
        let (caps, num) = build_all_capabilities(1280, 800, 0x0409);
        assert_eq!(num, 21);
        let sets = sets(&caps);
        let shape: Vec<(u16, usize)> = sets.iter().map(|(t, d)| (*t, d.len() + 4)).collect();
        assert_eq!(shape, EXPECTED);
        assert_eq!(caps.len(), EXPECTED.iter().map(|(_, l)| l).sum::<usize>());
    }

    #[test]
    fn bitmap_capability_carries_the_desktop_size_at_32bpp() {
        let (caps, _) = build_all_capabilities(1920, 1080, 0);
        let (_, bitmap) = &sets(&caps)[1];
        assert_eq!(&bitmap[..2], &32u16.to_le_bytes());
        assert_eq!(&bitmap[8..10], &1920u16.to_le_bytes());
        assert_eq!(&bitmap[10..12], &1080u16.to_le_bytes());
        assert_eq!(&bitmap[14..16], &1u16.to_le_bytes(), "desktopResizeFlag");
    }

    #[test]
    fn input_capability_carries_the_keyboard_layout_and_fastpath_flags() {
        let (caps, _) = build_all_capabilities(1, 1, 0x041D);
        let (_, input) = &sets(&caps)[10];
        assert_eq!(&input[..2], &0x013Du16.to_le_bytes());
        assert_eq!(&input[4..8], &0x041Du32.to_le_bytes());
        assert_eq!(&input[8..12], &4u32.to_le_bytes(), "keyboardType");
        assert_eq!(&input[16..20], &12u32.to_le_bytes(), "keyboardFunctionKey");
        assert_eq!(input[20..], [0u8; 64], "imeFileName");
    }

    #[test]
    fn general_capability_extra_flags_enable_fastpath_and_long_credentials() {
        let cap = build_general_capability();
        assert_eq!(&cap[8..10], &0x0200u16.to_le_bytes(), "protocolVersion");
        // FASTPATH_OUTPUT_SUPPORTED, LONG_CREDENTIALS_SUPPORTED and
        // NO_BITMAP_COMPRESSION_HDR; not AUTORECONNECT_SUPPORTED (CL-58).
        assert_eq!(&cap[14..16], &0x0405u16.to_le_bytes(), "extraFlags");
        assert_eq!(&cap[22..24], &[1, 1], "refreshRect, suppressOutput");
    }

    /// CL-8 (inventory 2026-10-17): nothing in the tree parses or draws a
    /// drawing order (fast-path ORDERS updates are dropped), so none is
    /// claimed; a server that honoured DstBlt, PatBlt or ScrBlt left stale
    /// pixels. An all-zero orderSupport is allowed (MS-RDPBCGR 2.2.7.1.3).
    /// desktopSaveSize is 480 × 480, the 230,400 pixels MS-RDPBCGR 2.2.7.1.3
    /// has every client assume; a product no test read as a number
    /// (cargo-mutants, 2026-10-30: `*` read as `+` and as `/` lived).
    #[test]
    fn order_capability_names_the_specs_desktop_save_size() {
        let cap = build_order_capability();
        assert_eq!(&cap[4 + 72..][..4], &230_400u32.to_le_bytes());
    }

    #[test]
    fn order_capability_claims_no_order() {
        let cap = build_order_capability();
        let order_support = &cap[4 + 16 + 4 + 2 + 2 + 2 + 2 + 2 + 2..][..32];
        assert_eq!(order_support, &[0u8; 32]);
        // orderSupportExFlags: no alternate secondary orders either
        assert_eq!(&cap[4 + 16 + 4 + 12 + 32 + 2..][..2], &[0, 0]);
        assert_eq!(
            &cap[4 + 16 + 4 + 2 + 2 + 2 + 2 + 2..][..2],
            &0x00AAu16.to_le_bytes()
        );
    }

    #[test]
    fn bitmap_codecs_capability_advertises_nscodec_only() {
        let cap = build_bitmap_codecs_capability();
        assert_eq!(cap[4], 1, "bitmapCodecCount");
        assert_eq!(cap[5], 0xB9, "NSCodec GUID starts CA8D1BB9 in LE");
        assert_eq!(cap[21], 1, "codecID");
        assert_eq!(&cap[22..24], &3u16.to_le_bytes(), "codecPropertiesLength");
        assert_eq!(&cap[24..], &[1, 1, 3]);
    }

    #[test]
    fn fixed_capabilities_carry_the_values_the_server_relies_on() {
        assert_eq!(
            &build_multifragment_capability()[4..],
            &4_128_768u32.to_le_bytes()
        );
        assert_eq!(MAX_REQUEST_SIZE, 4_128_768);
        assert_eq!(
            &build_frame_acknowledge_capability()[4..],
            &2u32.to_le_bytes()
        );
        assert_eq!(
            &build_virtual_channel_capability()[8..],
            &1600u32.to_le_bytes()
        );
        assert_eq!(
            &build_surface_commands_capability()[4..8],
            &0x52u32.to_le_bytes()
        );
        assert_eq!(build_bitmapcache_rev2_capability()[7], 5, "numCellCaches");
        assert_eq!(&build_pointer_capability()[4..], &[1, 0, 20, 0, 20, 0]);
        assert_eq!(&build_control_capability()[4..], &[0, 0, 0, 0, 2, 0, 2, 0]);
        assert_eq!(&build_activation_capability()[4..], &[0u8; 8]);
        assert_eq!(&build_share_capability()[4..], &[0u8; 4]);
        assert_eq!(&build_colorcache_capability()[4..], &[6, 0, 0, 0]);
        // No SOUND_BEEPS_FLAG: nothing here plays the Play Sound PDU a server
        // then sends (MS-RDPBCGR 2.2.7.1.11, 2.2.9.1.1.5.1; DEAD-012).
        assert_eq!(&build_sound_capability()[4..], &[0, 0, 0, 0]);
        assert_eq!(&build_font_capability()[4..], &[1, 0, 0, 0]);
        assert_eq!(&build_brush_capability()[4..], &[1, 0, 0, 0]);
        assert_eq!(&build_glyph_capability()[4..], &[0u8; 48]);
        assert_eq!(&build_compdesk_capability()[4..], &[1, 0]);
        // LARGE_POINTER_FLAG_96x96 | LARGE_POINTER_FLAG_384x384 (2.2.7.2.7).
        assert_eq!(&build_large_pointer_capability()[4..], &[3, 0]);
    }

    proptest! {
        #[test]
        fn build_capability_frames_any_payload(
            ty in any::<u16>(),
            data in proptest::collection::vec(any::<u8>(), 0..256),
        ) {
            let cap = build_capability(ty, &data);
            prop_assert_eq!(&cap[..2], &ty.to_le_bytes());
            prop_assert_eq!(u16::from_le_bytes([cap[2], cap[3]]) as usize, data.len() + 4);
            prop_assert_eq!(&cap[4..], &data[..]);
        }

        #[test]
        fn build_all_capabilities_is_walkable_for_any_size_and_layout(
            width in any::<u16>(),
            height in any::<u16>(),
            kbd_layout in any::<u32>(),
        ) {
            let (caps, num) = build_all_capabilities(width, height, kbd_layout);
            let sets = sets(&caps);
            prop_assert_eq!(sets.len(), num as usize);
            // Every set is fixed-width, so the list is the same 473 bytes for
            // any input. ShareControlHeader::build's doc comment sizes the
            // Confirm Active from this.
            prop_assert_eq!(caps.len(), 473);
            let (_, bitmap) = &sets[1];
            prop_assert_eq!(&bitmap[8..10], &width.to_le_bytes());
            prop_assert_eq!(&bitmap[10..12], &height.to_le_bytes());
            let (_, input) = &sets[10];
            prop_assert_eq!(&input[4..8], &kbd_layout.to_le_bytes());
        }
    }

    #[test]
    fn general_capability_advertises_the_os_type_of_the_redirect_toggle() {
        let cap = build_general_capability();
        assert_eq!(&cap[..4], &[0x01, 0x00, 0x18, 0x00]); // type 1, 24 bytes (2.2.7.1.1)
        let (major, minor) = REDIRECT_CREDENTIALS.os_type();
        assert_eq!(&cap[4..6], &major.to_le_bytes());
        assert_eq!(&cap[6..8], &minor.to_le_bytes());
    }
    // ── Reading the server's input capability set ─────────────────────────

    /// A Demand Active body (everything after the Share Control Header), with
    /// `sets` as its capability sets. The layout is MS-RDPBCGR 2.2.1.13.1.
    fn demand_active_body(number: u16, sets: &[u8]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&0x0003_0003u32.to_le_bytes()); // shareId
        body.extend_from_slice(&4u16.to_le_bytes()); // lengthSourceDescriptor
        let combined = u16::try_from(4 + sets.len()).unwrap();
        body.extend_from_slice(&combined.to_le_bytes()); // lengthCombinedCapabilities
        body.extend_from_slice(b"RDP\0");
        body.extend_from_slice(&number.to_le_bytes()); // numberCapabilities
        body.extend_from_slice(&0u16.to_le_bytes()); // pad2Octets
        body.extend_from_slice(sets);
        body.extend_from_slice(&0u32.to_le_bytes()); // sessionId
        body
    }

    /// One capability set: type, length (which counts these four bytes), body.
    fn cap_set(cap_type: u16, body: &[u8]) -> Vec<u8> {
        let mut set = cap_type.to_le_bytes().to_vec();
        set.extend_from_slice(&u16::try_from(4 + body.len()).unwrap().to_le_bytes());
        set.extend_from_slice(body);
        set
    }

    /// The Input Capability Set a server really sends, taken from the
    /// annotated Demand Active in MS-RDPBCGR 2.2.1.13.1: 88 bytes whose
    /// first field is inputFlags, and whose tail the server leaves
    /// uninitialised.
    fn input_caps(flags: u16) -> Vec<u8> {
        let mut body = flags.to_le_bytes().to_vec();
        body.extend_from_slice(&[0u8; 82]); // pad, layout, type, ime, all ignored
        cap_set(CAPSTYPE_INPUT, &body)
    }

    /// Where `server_input_flags` starts reading: just past the shareId, the
    /// same place `login` and `recv_event` leave their cursor.
    const AFTER_SHARE_ID: usize = 4;

    #[test]
    fn the_servers_input_flags_are_found_among_the_capability_sets() {
        // 0x0035 is what the spec's own annotated dump carries:
        // FASTPATH_INPUT2 | UNICODE | MOUSEX | SCANCODES.
        let body = demand_active_body(1, &input_caps(0x0035));
        let flags = server_input_flags(&body, AFTER_SHARE_ID).expect("the set is there");
        assert_eq!(flags, 0x0035);
        assert!(
            flags & INPUT_FLAG_FASTPATH_INPUT2 != 0,
            "and it says fast-path"
        );
    }

    /// inputFlags is read only from an Input set long enough to hold it:
    /// lengthCapability 6 is the header and the flags; 5, or the header
    /// alone, is a set with no flags to read, whatever set follows it
    /// (cargo-mutants, 2026-10-30: `< 6` read as `<= 6` and as `== 6`
    /// lived, the latter reading the next set's header as the flags).
    #[test]
    fn the_input_set_is_read_only_when_it_holds_its_flags() {
        let flags = 0x0035u16.to_le_bytes();
        let body = demand_active_body(1, &cap_set(CAPSTYPE_INPUT, &flags));
        assert_eq!(server_input_flags(&body, AFTER_SHARE_ID), Some(0x0035));
        for length in [5u16, 4] {
            let mut sets = CAPSTYPE_INPUT.to_le_bytes().to_vec();
            sets.extend_from_slice(&length.to_le_bytes());
            sets.extend_from_slice(&flags[..usize::from(length) - 4]);
            sets.extend(cap_set(CAPSTYPE_SHARE, &[0xEA, 0x03, 0, 0]));
            let body = demand_active_body(2, &sets);
            assert_eq!(
                server_input_flags(&body, AFTER_SHARE_ID),
                None,
                "lengthCapability {length}"
            );
        }
    }

    /// A Bitmap Capability Set (2.2.7.1.2) of `width` by `height`, the 28
    /// bytes a server sends.
    fn bitmap_caps(width: u16, height: u16) -> Vec<u8> {
        let mut body = vec![32, 0, 1, 0, 1, 0, 1, 0];
        body.extend_from_slice(&width.to_le_bytes());
        body.extend_from_slice(&height.to_le_bytes());
        body.extend_from_slice(&[0, 0, 1, 0, 1, 0, 0, 0, 1, 0, 0, 0]);
        cap_set(CAPSTYPE_BITMAP, &body)
    }

    /// The server's desktop size comes from its Bitmap set, wherever it is
    /// among the sets, by the walk `server_input_flags` uses; without the
    /// set, or with one that ends before `desktopHeight`, there is none.
    #[test]
    fn the_servers_desktop_size_is_read_from_its_bitmap_set() {
        let mut sets = cap_set(CAPSTYPE_SHARE, &[0xEA, 0x03, 0, 0]);
        sets.extend(bitmap_caps(1024, 768));
        sets.extend(input_caps(0x0035));
        let body = demand_active_body(3, &sets);
        assert_eq!(
            server_desktop_size(&body, AFTER_SHARE_ID),
            Some((1024, 768))
        );
        assert_eq!(
            server_input_flags(&body, AFTER_SHARE_ID),
            Some(0x0035),
            "the one walk serves both readers"
        );
        let body = demand_active_body(1, &input_caps(0x0035));
        assert_eq!(
            server_desktop_size(&body, AFTER_SHARE_ID),
            None,
            "no Bitmap set"
        );
        let short = cap_set(CAPSTYPE_BITMAP, &[32, 0, 1, 0, 1, 0, 1, 0, 0, 4]);
        let body = demand_active_body(1, &short);
        assert_eq!(
            server_desktop_size(&body, AFTER_SHARE_ID),
            None,
            "lengthCapability 14 ends before desktopHeight"
        );
        let parsed =
            parse_demand_active(&demand_active_body(1, &bitmap_caps(640, 480)), 0).unwrap();
        assert_eq!(parsed.desktop, Some((640, 480)));
    }

    #[test]
    fn the_input_set_is_found_after_other_sets() {
        let mut sets = cap_set(CAPSTYPE_SHARE, &[0xEA, 0x03, 0, 0]);
        sets.extend(cap_set(CAPSTYPE_POINTER, &[1, 0, 25, 0, 25, 0]));
        sets.extend(input_caps(0x0021));
        let body = demand_active_body(3, &sets);
        assert_eq!(server_input_flags(&body, AFTER_SHARE_ID), Some(0x0021));
    }

    #[test]
    fn a_server_that_sends_no_input_set_says_nothing() {
        let sets = cap_set(CAPSTYPE_SHARE, &[0xEA, 0x03, 0, 0]);
        let body = demand_active_body(1, &sets);
        assert_eq!(server_input_flags(&body, AFTER_SHARE_ID), None);
    }

    #[test]
    fn the_walk_survives_the_font_capability_sets_own_bug() {
        // MS-RDPBCGR 2.2.1.13.1's annotated dump: "Due to a bug, the
        // TS_FONT_CAPABILITYSET capability set size is incorrectly set to 4
        // bytes (it has to be 8 bytes)." A set whose length is just its
        // header is legal to walk past; one shorter than its header is not,
        // and would leave the cursor where it was.
        let mut sets = cap_set(CAPSTYPE_FONT, &[]); // the 4-byte bug itself
        assert_eq!(sets.len(), 4);
        sets.extend(input_caps(0x0025));
        let body = demand_active_body(2, &sets);
        assert_eq!(server_input_flags(&body, AFTER_SHARE_ID), Some(0x0025));
    }

    #[test]
    fn a_capability_set_too_short_to_advance_stops_the_walk() {
        // Length 0 or 3 cannot be stepped over. Without a floor the walk
        // would read the same four bytes until numberCapabilities ran out,
        // and a numberCapabilities of 65535 would make that a long wait.
        for bad in [0u16, 1, 3] {
            let mut sets = CAPSTYPE_SHARE.to_le_bytes().to_vec();
            sets.extend_from_slice(&bad.to_le_bytes());
            sets.extend(input_caps(0x0021));
            let body = demand_active_body(2, &sets);
            assert_eq!(server_input_flags(&body, AFTER_SHARE_ID), None, "{bad}");
        }
    }

    #[test]
    fn a_truncated_demand_active_is_not_a_panic() {
        let body = demand_active_body(1, &input_caps(0x0035));
        for len in 0..body.len() {
            let _ = server_input_flags(&body[..len], AFTER_SHARE_ID);
        }
        // And a cursor past the end of what arrived.
        assert_eq!(server_input_flags(&body, body.len() + 9), None);
    }

    #[test]
    fn an_input_set_too_short_for_its_flags_says_nothing() {
        let body = demand_active_body(1, &cap_set(CAPSTYPE_INPUT, &[0x35]));
        assert_eq!(server_input_flags(&body, AFTER_SHARE_ID), None);
    }

    /// CL-49: a set past `lengthCombinedCapabilities` is not this PDU's, so
    /// an Input set the length does not cover is not read.
    #[test]
    fn the_walk_stops_at_length_combined_capabilities() {
        let mut body = demand_active_body(1, &input_caps(0x0035));
        // cover numberCapabilities and pad2Octets only
        body[6..8].copy_from_slice(&4u16.to_le_bytes());
        assert_eq!(server_input_flags(&body, AFTER_SHARE_ID), None);
    }

    /// Any non-input sets on either side.
    fn other_sets() -> impl Strategy<Value = Vec<u8>> {
        proptest::collection::vec(
            (
                (1u16..0x30).prop_filter("not input", |t| *t != CAPSTYPE_INPUT),
                proptest::collection::vec(any::<u8>(), 0..24),
            ),
            0..5,
        )
        .prop_map(|sets| sets.iter().flat_map(|(t, b)| cap_set(*t, b)).collect())
    }

    proptest! {
        /// CL-49: the flags are found in a built Demand Active wherever the
        /// Input set sits among the others, and the share id with them.
        #[test]
        fn the_input_flags_are_found_at_any_position(
            before in other_sets(),
            after in other_sets(),
            flags in any::<u16>(),
        ) {
            let count = |sets: &[u8]| {
                let mut n = 0u16;
                let mut at = 0;
                while at < sets.len() {
                    at += usize::from(u16::from_le_bytes([sets[at + 2], sets[at + 3]]));
                    n += 1;
                }
                n
            };
            let sets = [before.clone(), input_caps(flags), after.clone()].concat();
            let body = demand_active_body(count(&before) + 1 + count(&after), &sets);
            prop_assert_eq!(server_input_flags(&body, AFTER_SHARE_ID), Some(flags));
            // A random neighbour may be a Bitmap set, so `desktop` is its own
            // reader's to assert (`the_servers_desktop_size_is_read_from_its_bitmap_set`).
            let parsed = parse_demand_active(&body, 0).map(|d| (d.share_id, d.input_flags));
            prop_assert_eq!(parsed, Some((0x0003_0003, Some(flags))));
        }

        /// Untrusted: this is the server's own PDU.
        #[test]
        fn server_input_flags_never_panics(
            data in proptest::collection::vec(any::<u8>(), 0..512),
            pos in 0usize..600,
        ) {
            let _ = server_input_flags(&data, pos);
        }
    }
}
