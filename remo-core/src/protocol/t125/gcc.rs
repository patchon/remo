//! GCC Conference Create Request and Response (T.124), the user data inside
//! the MCS connect exchange.
//!
//! This is where the two sides state what the session will look like: the
//! client sends its Core, Security, Network and Cluster data blocks
//! (MS-RDPBCGR 2.2.1.3) and the server answers with its own Core, Security and
//! Network blocks (2.2.1.4), which is how the client learns the MCS channel
//! ids it must join.

use super::per;
use crate::core::io::*;
use crate::error::RdpError;
use crate::protocol::rdpedisp::{DisplayScale, Monitor};

/// One static virtual channel requested in Client Network Data
/// (MS-RDPBCGR 2.2.1.3.4).
pub struct Channel {
    /// Channel name, at most seven ASCII characters plus a NUL — `rdpsnd`,
    /// `drdynvc`, `cliprdr`. Longer names are truncated on the wire, so the
    /// server would join a channel by a different name than the one asked for.
    pub name: String,
    /// `options`: the CHANNEL_OPTION_* bits (MS-RDPBCGR 2.2.1.3.4.1). This
    /// client sets INITIALIZED and ENCRYPT_RDP on each, COMPRESS_RDP on
    /// drdynvc and SHOW_PROTOCOL on cliprdr, the values a Windows client
    /// sends; no priority class. They are advisory: the server decides.
    pub options: u32,
}

// earlyCapabilityFlags of Client Core Data (MS-RDPBCGR 2.2.1.3.2) this client
// sets.
const RNS_UD_CS_SUPPORT_ERRINFO_PDU: u16 = 0x0001;
const RNS_UD_CS_WANT_32BPP_SESSION: u16 = 0x0002;
/// The Server Status Info PDU (2.2.5.2), what a Windows server says while
/// it readies a destination, for the frontend's progress line
/// (docs/design/2026-10-30-connect-progress.md).
const RNS_UD_CS_SUPPORT_STATUSINFO_PDU: u16 = 0x0004;
const RNS_UD_CS_VALID_CONNECTION_TYPE: u16 = 0x0020;
const RNS_UD_CS_SUPPORT_NETCHAR_AUTODETECT: u16 = 0x0080;
const RNS_UD_CS_SUPPORT_DYNVC_GFX_PROTOCOL: u16 = 0x0100;
/// The Heartbeat PDU (2.2.16.1): a server that has it sends one "at a
/// regular cadence when no other data is sent" (1.3.10), which is how a
/// dead connection to a Windows server is told from its still desktop
/// (SC-18 of docs/audit/2026-11-16-server-compatibility.md).
const RNS_UD_CS_SUPPORT_HEARTBEAT_PDU: u16 = 0x0400;

/// The User Data Header type of Client Multitransport Channel Data
/// (MS-RDPBCGR 2.2.1.3.8).
const CS_MULTITRANSPORT: u16 = 0xC00A;

/// What this client puts in the GCC Conference Create Request: the Core,
/// Security, Network and Cluster data blocks of MS-RDPBCGR 2.2.1.3.
pub(crate) struct ClientData {
    /// `desktopWidth` in pixels.
    pub width: u16,
    /// `desktopHeight` in pixels.
    pub height: u16,
    /// `keyboardLayout`: the Windows layout id the server maps scancodes
    /// through, e.g. `0x0409` for en-US.
    pub kbd_layout: u32,
    /// Static virtual channels to request, in the order the server will assign
    /// ids to them. At most 31 are announced; the rest are dropped with a
    /// warning, because `channelCount` and the server's reply both bound the
    /// list.
    pub channels: Vec<Channel>,
    /// `serverSelectedProtocol`: the protocol the server picked in its X.224
    /// Connection Confirm, echoed back here. A mismatch is how a server
    /// detects a downgrade attempt on the negotiation, so it must be the value
    /// that actually arrived.
    pub server_selected_protocol: u32,
    /// SessionID of a Server Redirection PDU being followed, echoed in
    /// Client Cluster Data; 0 on a first connection.
    pub redirected_session_id: u32,
    /// The display scale to ask for at login (MS-RDPBCGR 2.2.1.3.2
    /// `desktopScaleFactor`/`deviceScaleFactor`), or `None` to say nothing.
    ///
    /// `Some` appends five optional fields to Client Core Data. `None`
    /// appends nothing at all, so a client with an ordinary display sends
    /// exactly the block it always has.
    pub scale: Option<DisplayScale>,
    /// The monitors to ask for at login, sent as Client Monitor Data
    /// (MS-RDPBCGR 2.2.1.3.6) and, when any of them has a scale, Client
    /// Monitor Extended Data (2.2.1.3.10). `None` sends neither, which is the
    /// one-monitor block this client has always sent. Both are Extended
    /// Client Data Blocks, so the caller leaves this `None` for a server that
    /// did not advertise them.
    pub monitors: Option<MonitorLayout>,
    /// Whether the server's RDP_NEG_RSP advertised Extended Client Data
    /// Blocks (MS-RDPBCGR 2.2.1.2.1), without which none of them is sent:
    /// Client Message Channel Data (TS_UD_CS_MCS_MSGCHANNEL), Client
    /// Multitransport Channel Data (TS_UD_CS_MULTITRANSPORT) and the monitor
    /// blocks each "MUST NOT be sent to a server which does not advertise" it.
    /// `false` by default, as nothing has been negotiated.
    pub extended_client_data: bool,
}

/// Most monitors Client Monitor Data may carry: "the maximum allowed is 16"
/// (MS-RDPBCGR 2.2.1.3.6).
const MAX_MONITORS: usize = 16;

/// The virtual desktop the monitors make, their union, is at least 200 x 200
/// and "MUST NOT exceed 32,766 pixels" either way (MS-RDPBCGR 2.2.1.3.6).
const MIN_VIRTUAL_DESKTOP: i64 = 200;
const MAX_VIRTUAL_DESKTOP: i64 = 32_766;

/// A monitor layout that Client Monitor Data (MS-RDPBCGR 2.2.1.3.6) can
/// carry: checked when it is made, so one the spec forbids cannot reach the
/// wire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorLayout {
    monitors: Vec<Monitor>,
    size: (u16, u16),
}

impl MonitorLayout {
    /// Check `monitors` against the spec's rules for a client's layout.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] naming the rule: none or more than 16 monitors;
    /// not exactly one primary, or the primary away from (0, 0), where
    /// TS_MONITOR_DEF (2.2.1.3.6.1) puts it; an empty monitor or one whose
    /// inclusive right or bottom edge does not fit in 32 bits; or a union
    /// under 200 x 200 or over 32,766 on either axis.
    pub fn new(monitors: &[Monitor]) -> Result<Self, RdpError> {
        let refuse = |why: String| Err(RdpError::Protocol(format!("monitor layout {why}")));
        if monitors.is_empty() || monitors.len() > MAX_MONITORS {
            return refuse(format!(
                "has {} monitors, MS-RDPBCGR 2.2.1.3.6 takes 1..={MAX_MONITORS}",
                monitors.len()
            ));
        }
        let primaries: Vec<_> = monitors.iter().filter(|m| m.primary).collect();
        match primaries[..] {
            [p] if (p.left, p.top) == (0, 0) => {}
            [p] => {
                return refuse(format!(
                    "puts the primary at ({}, {}); MS-RDPBCGR 2.2.1.3.6.1 puts it at (0, 0)",
                    p.left, p.top
                ))
            }
            _ => return refuse(format!("has {} primary monitors, not one", primaries.len())),
        }
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
        for m in monitors {
            if m.width == 0 || m.height == 0 {
                return refuse(format!("has an empty {}x{} monitor", m.width, m.height));
            }
            // The exclusive edges; the inclusive ones sent are one less.
            let right = i64::from(m.left) + i64::from(m.width);
            let bottom = i64::from(m.top) + i64::from(m.height);
            if right - 1 > i64::from(i32::MAX) || bottom - 1 > i64::from(i32::MAX) {
                return refuse(format!(
                    "has a monitor at ({}, {}) whose far edge does not fit in TS_MONITOR_DEF",
                    m.left, m.top
                ));
            }
            min_x = min_x.min(i64::from(m.left));
            min_y = min_y.min(i64::from(m.top));
            max_x = max_x.max(right);
            max_y = max_y.max(bottom);
        }
        let (width, height) = (max_x - min_x, max_y - min_y);
        let range = MIN_VIRTUAL_DESKTOP..=MAX_VIRTUAL_DESKTOP;
        let (Ok(w), Ok(h)) = (u16::try_from(width), u16::try_from(height)) else {
            return refuse(format!(
                "spans {width}x{height}, over {MAX_VIRTUAL_DESKTOP}"
            ));
        };
        if !range.contains(&width) || !range.contains(&height) {
            return refuse(format!(
                "spans {width}x{height}; MS-RDPBCGR 2.2.1.3.6 takes \
                 {MIN_VIRTUAL_DESKTOP}..={MAX_VIRTUAL_DESKTOP} either way"
            ));
        }
        Ok(Self {
            monitors: monitors.to_vec(),
            size: (w, h),
        })
    }

    /// The monitors, in the order they are sent.
    #[must_use]
    pub fn monitors(&self) -> &[Monitor] {
        &self.monitors
    }

    /// The virtual desktop the monitors make: the size of their union, which
    /// is the session's desktop when a server takes them. Client Core Data's
    /// desktop size alongside them is the union only while it fits within
    /// 8192 each way, and the primary's size otherwise (`login`, after
    /// MS-RDPBCGR 3.3.5.3.3), for a server that reads fewer monitors than it
    /// is sent and falls back to that size.
    #[must_use]
    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    /// The primary monitor's scale, which is Client Core Data's
    /// `DesktopScaleFactor` for a login that asks for this layout
    /// (MS-RDPBCGR 2.2.1.3.2): a server that takes no monitor data is then
    /// asked for the primary at the scale its monitor is asked at. The
    /// browser takes it from here, so the login's scale and the primary
    /// monitor's come from one layout.
    #[must_use]
    pub fn primary_scale(&self) -> Option<DisplayScale> {
        self.monitors
            .iter()
            .find(|m| m.primary)
            .and_then(|m| m.scale)
    }
}

/// Client Monitor Data's body (MS-RDPBCGR 2.2.1.3.6): flags, count, then one
/// TS_MONITOR_DEF (2.2.1.3.6.1) per monitor with inclusive bounds.
fn build_monitor_data(layout: &MonitorLayout) -> Vec<u8> {
    let mut buf = Vec::with_capacity(8 + 20 * layout.monitors.len());
    write_u32_le(&mut buf, 0); // flags: "MUST be set to zero"
    write_monitor_count(&mut buf, layout);
    for m in &layout.monitors {
        // `MonitorLayout::new` checked that both far edges fit in an i32.
        let right = i64::from(m.left) + i64::from(m.width) - 1;
        let bottom = i64::from(m.top) + i64::from(m.height) - 1;
        for v in [i64::from(m.left), i64::from(m.top), right, bottom] {
            buf.extend_from_slice(&i32::try_from(v).unwrap_or(i32::MAX).to_le_bytes());
        }
        write_u32_le(&mut buf, u32::from(m.primary)); // TS_MONITOR_PRIMARY
    }
    buf
}

/// Client Monitor Extended Data's body (MS-RDPBCGR 2.2.1.3.10), or `None`
/// when no monitor has a scale, the one thing this client puts in it.
fn build_monitor_ex_data(layout: &MonitorLayout) -> Option<Vec<u8>> {
    if layout.monitors.iter().all(|m| m.scale.is_none()) {
        return None;
    }
    let mut buf = Vec::with_capacity(12 + 20 * layout.monitors.len());
    write_u32_le(&mut buf, 0); // flags: "MUST be set to zero"
    write_u32_le(&mut buf, 20); // monitorAttributeSize: "MUST be set to 20"
    write_monitor_count(&mut buf, layout);
    for m in &layout.monitors {
        // TS_MONITOR_ATTRIBUTES (2.2.1.3.10.1). Physical sizes under 10 mm
        // and a scale pair of 0 are each ignored, which is how a monitor with
        // nothing to say declines. A monitor with a scale says its physical
        // size with it (`DisplayScale::physical_size`, SC-12).
        let (physical_width, physical_height) = m
            .scale
            .and_then(|s| s.physical_size(m.width, m.height))
            .unwrap_or((0, 0));
        write_u32_le(&mut buf, physical_width);
        write_u32_le(&mut buf, physical_height);
        write_u32_le(&mut buf, 0); // orientation: ORIENTATION_LANDSCAPE
        let (desktop, device) = m.scale.map_or((0, 0), |s| (s.desktop(), s.device()));
        write_u32_le(&mut buf, desktop);
        write_u32_le(&mut buf, device);
    }
    Some(buf)
}

fn write_monitor_count(buf: &mut Vec<u8>, layout: &MonitorLayout) {
    // At most 16, checked by `MonitorLayout::new`.
    write_u32_le(
        buf,
        u32::try_from(layout.monitors.len()).unwrap_or(u32::MAX),
    );
}

/// What the server said in its GCC Conference Create Response
/// (MS-RDPBCGR 2.2.1.4).
pub struct ServerData {
    /// `MCSChannelId` from Server Network Data: the channel every share-level
    /// PDU travels on. Always the server's own value -- a response without
    /// that block is refused rather than answered with the conventional
    /// 1003.
    pub io_channel: u16,
    /// The MCS channel ids the server assigned, positionally matching the
    /// [`Channel`] list that was requested. Each has to be joined before it
    /// can be used, and `ServerData::static_channel_id` is how one is
    /// found by the name it was asked for under.
    pub channels: Vec<u16>,
    /// `clientRequestedProtocols` from Server Core Data (MS-RDPBCGR
    /// 2.2.1.4.2): the requestedProtocols the server saw in the X.224
    /// Connection Request, echoed inside TLS so the client can tell whether
    /// that unprotected request was altered. `None` when the block is too
    /// short to carry it.
    pub client_requested_protocols: Option<u32>,
    /// The optional message channel (Server Message Channel Data), where
    /// network auto-detection runs. `None` when the server did not grant one,
    /// in which case there is nothing extra to join.
    pub msg_channel: Option<u16>,
}

impl ServerData {
    /// The MCS channel id the server assigned to the static virtual channel
    /// the client asked for by `name`, or `None` if it assigned none.
    ///
    /// MS-RDPBCGR 2.2.1.4.4: each id in Server Network Data "corresponds in
    /// position to the channels requested in the Client Network Data
    /// structure", so position is all the wire carries -- but position
    /// within `requested`, the list this client actually sent. Pairing the
    /// two here is what keeps a constant index out of the call sites, where
    /// nothing would notice the day the requested list is reordered or
    /// trimmed: the ids still parse, the session still runs, and audio PDUs
    /// arrive at the graphics handler.
    ///
    /// `name` is matched ignoring ASCII case -- a channel name is seven
    /// ANSI characters (2.2.1.3.4.1) and nothing on the wire settles their
    /// case -- and the first entry that matches wins.
    ///
    /// `None` means the server answered for fewer channels than were asked
    /// for, which a caller has to expect: the reply lists the channels
    /// "which have been allocated" and is not required to be as long as the
    /// request. It is also what a channel past the 31st gets, since only
    /// the first 31 are announced at all (2.2.1.3.4). Ids past the end of
    /// `requested` belong to no channel and are ignored, the mirror of the
    /// same rule.
    pub(crate) fn static_channel_id(&self, requested: &[Channel], name: &str) -> Option<u16> {
        self.named_channels(requested)
            .find(|(channel, _)| channel.eq_ignore_ascii_case(name))
            .map(|(_, id)| id)
    }

    /// Each static channel the server assigned an id to, by the name it was
    /// asked for under, in order: the pairing
    /// [`static_channel_id`](Self::static_channel_id) reads one channel by,
    /// for a caller that names them all (login's channels line).
    pub(crate) fn named_channels<'a>(
        &'a self,
        requested: &'a [Channel],
    ) -> impl Iterator<Item = (&'a str, u16)> + 'a {
        requested
            .iter()
            .take(MAX_STATIC_CHANNELS)
            .zip(&self.channels)
            .map(|(channel, id)| (channel.name.as_str(), *id))
    }

    /// The static channel ids login joins: those that pair with a channel
    /// of `requested` (the first 31, as in
    /// [`static_channel_id`](Self::static_channel_id)), in the order the
    /// server listed them. An id past the request belongs to no channel. A
    /// duplicate is joined as listed, since a second join of one id is
    /// answered like the first, and login refuses a channel read by an id
    /// another already has.
    pub(crate) fn channels_to_join(&self, requested: &[Channel]) -> Vec<u16> {
        self.channels
            .iter()
            .take(requested.len().min(MAX_STATIC_CHANNELS))
            .copied()
            .collect()
    }
}

impl Default for ClientData {
    fn default() -> Self {
        ClientData {
            width: 1280,
            height: 720,
            kbd_layout: 0x0409,
            // Only channels this client can read. Naming one makes the
            // server open it and send on it, and data nobody handles was
            // reaching the share-control parser as `unhandled
            // pdu_type=0x0000` -- 87 times in one session against
            // gnome-remote-desktop. So a channel is named only together
            // with the code in core that reads it: login drops `rdpsnd`
            // when `LoginOptions::audio` is off, adds `cliprdr` when
            // `LoginOptions::clipboard` is set
            // (docs/design/2026-09-28-clipboard.md), and adds `rdpdr` with
            // the sound, whose initialization the session then runs
            // (`protocol::rdpdr`).
            channels: vec![
                Channel {
                    name: "rdpsnd".into(),
                    options: 0xC0000000,
                },
                Channel {
                    name: "drdynvc".into(),
                    options: 0xC0800000,
                },
            ],
            server_selected_protocol: 0,
            redirected_session_id: 0,
            scale: None,
            monitors: None,
            extended_client_data: false,
        }
    }
}

// Client Cluster Data flags (MS-RDPBCGR 2.2.1.3.5)
const REDIRECTION_SUPPORTED: u32 = 0x01;
const REDIRECTED_SESSIONID_FIELD_VALID: u32 = 0x02;
const REDIRECTION_VERSION5: u32 = 0x04;

/// MS-RDPBCGR 2.2.1.3.4.1: at most 31 static virtual channels, which is what
/// the server's Server Network Data can answer with.
const MAX_STATIC_CHANNELS: usize = 31;

/// One block of the Client MCS Connect Initial user data (MS-RDPBCGR
/// 2.2.1.3.1): the block type, then the length of the whole block including
/// this four-byte header, then the block.
///
/// The length saturates: every block is assembled here and the largest, the
/// channel list, is 380 bytes.
fn write_user_data_block(data: &mut Vec<u8>, block_type: u16, block: &[u8]) {
    write_u16_le(data, block_type);
    write_u16_le(data, u16::try_from(block.len() + 4).unwrap_or(u16::MAX));
    data.extend_from_slice(block);
}

/// Build the GCC Conference Create Request user data for the MCS Connect
/// Initial PDU (T.124, wrapping MS-RDPBCGR 2.2.1.3).
///
/// Returns the whole ConferenceCreateRequest, including the fixed T.124
/// header and the `Duca` H.221 key, ready to be placed in the Connect Initial.
/// An over-long channel list is trimmed rather than rejected.
///
/// # Errors
///
/// [`RdpError::Protocol`] if the user data outgrows the PER length
/// determinant ([`per::MAX_LENGTH`]). It cannot from what is built here: the
/// blocks are fixed fields, at most 31 channels and 16 monitors, about
/// 1.3 KB at most.
pub(crate) fn create_gcc_data(client_data: &ClientData) -> Result<Vec<u8>, RdpError> {
    let user_data = build_user_data(client_data);

    // T.124 ConnectGCCPDU conferenceCreateRequest: the fixed choice, name and
    // userData-present bits, then the H.221 non-standard key `Duca` as an
    // OCTET STRING (SIZE (4..255)) and the user data as an OCTET STRING.
    let mut conference = Vec::new();
    conference.extend_from_slice(&[0x00, 0x08, 0x00, 0x10, 0x00, 0x01, 0xc0]);
    per::write_octet_string(&mut conference, b"Duca", 4)?;
    per::write_length(&mut conference, user_data.len())?;
    conference.extend_from_slice(&user_data);

    // ConnectData: the T.124 object identifier (0.0.20.124.0.1), then the
    // connectPDU as a length-prefixed OCTET STRING.
    let mut data = T124_CONNECT_DATA_KEY.to_vec();
    per::write_length(&mut data, conference.len())?;
    data.extend_from_slice(&conference);
    Ok(data)
}

/// ConnectData's `t124Identifier` as PER writes it: CHOICE object (0), then
/// the object identifier 0.0.20.124.0.1 with its length octet (T.124 8.7).
const T124_CONNECT_DATA_KEY: [u8; 7] = [0x00, 0x05, 0x00, 0x14, 0x7c, 0x00, 0x01];

/// The user data blocks of a GCC Conference Create Response (T.124 8.7,
/// MS-RDPBCGR 2.2.1.4): its T.124 header read with the PER readers and the
/// blocks it says follow, held to the bytes that are there. Data that does
/// not start with the T.124 key is taken as the blocks themselves, which is
/// what the tests and the scripted server hand over.
///
/// # Errors
///
/// [`RdpError::Protocol`] for a header that does not read, a ConferenceCreate
/// Response whose result is not success (0), or an H.221 key other than
/// `McDn`.
fn conference_create_response_blocks(data: &[u8]) -> Result<&[u8], RdpError> {
    let Some(rest) = data.strip_prefix(&T124_CONNECT_DATA_KEY) else {
        return Ok(data);
    };
    let malformed =
        |what: &str| RdpError::Protocol(format!("GCC Conference Create Response: {what}"));
    let mut pos = 0;
    let _connect_pdu_len = per::read_length(rest, &mut pos)?;
    // ConnectGCCPDU CHOICE conferenceCreateResponse, with userData present
    if rest.get(pos) != Some(&0x14) {
        return Err(malformed("not a ConferenceCreateResponse"));
    }
    pos += 1;
    let _node_id = per::read_integer_16(rest, &mut pos, 1001)?;
    let _tag = per::read_integer(rest, &mut pos)?;
    let result = per::read_enumerated(rest, &mut pos)?;
    if result != 0 {
        return Err(malformed(&format!(
            "result {result}, the conference was refused"
        )));
    }
    // userData: a SET OF one, whose key is a CHOICE h221NonStandard
    if rest.get(pos..pos.saturating_add(2)) != Some(&[0x01, 0xc0][..]) {
        return Err(malformed("no h221NonStandard user data"));
    }
    pos += 2;
    if per::read_octet_string(rest, &mut pos, 4)? != b"McDn" {
        return Err(malformed("H.221 key is not McDn"));
    }
    let len = per::read_length(rest, &mut pos)?;
    let blocks = rest.get(pos..).unwrap_or_default();
    // A truncated response keeps the blocks that are there, as the walk
    // does for a block that overruns them.
    Ok(&blocks[..len.min(blocks.len())])
}

fn build_user_data(client_data: &ClientData) -> Vec<u8> {
    let mut data = Vec::new();

    write_user_data_block(&mut data, 0xC001, &build_core_data(client_data));
    // CS_NET (always include, even if no channels)
    write_user_data_block(
        &mut data,
        0xC003,
        &build_network_data(&client_data.channels),
    );
    write_user_data_block(&mut data, 0xC002, &build_security_data());
    // CS_CLUSTER (MS-RDPBCGR 2.2.1.3.5): advertise redirection support, echo a redirected session id
    write_user_data_block(&mut data, 0xC004, &build_cluster_data(client_data));
    if !client_data.extended_client_data {
        return data;
    }
    // CS_MCS_MSGCHANNEL: request message channel from server
    write_user_data_block(&mut data, 0xC006, &0u32.to_le_bytes());
    // CS_MULTITRANSPORT (2.2.1.3.8): its flags are the "protocols supported
    // by the client-side multitransport layer", and this client names none,
    // having no UDP transport. It is sent all the same because a Windows
    // server measures the session's round trip (2.2.14's RTT Measure
    // Request and Network Characteristics Result) only for a client that
    // sent the block, which the specification does not say: measured
    // 2026-11-17 on Windows 10, 11, Server 2019 and 2025, which asked a
    // client without it for bandwidth alone and sent one with it, flags 0,
    // no Initiate Multitransport Request (2.2.15.1); FreeRDP sends the same
    // with its multitransport off (SC-18 of
    // docs/audit/2026-11-16-server-compatibility.md).
    write_user_data_block(&mut data, CS_MULTITRANSPORT, &0u32.to_le_bytes());
    if let Some(layout) = &client_data.monitors {
        write_user_data_block(&mut data, 0xC005, &build_monitor_data(layout));
        if let Some(ex) = build_monitor_ex_data(layout) {
            write_user_data_block(&mut data, 0xC008, &ex);
        }
    }

    data
}

fn build_core_data(cd: &ClientData) -> Vec<u8> {
    let mut buf = Vec::new();
    write_u32_le(&mut buf, 0x00080007); // RDP_VERSION_10_2
    write_u16_le(&mut buf, cd.width);
    write_u16_le(&mut buf, cd.height);
    // The three colour fields are constants, not settings (MS-RDPBCGR
    // 2.2.1.3.2): colorDepth "MUST be ignored if the postBeta2ColorDepth
    // field is present" and postBeta2ColorDepth "MUST be ignored if the
    // highColorDepth field is present", and this block always writes all
    // three. highColorDepth is the one a server reads, and 24
    // (HIGH_COLOR_24BPP) is what the spec asks a client to send alongside
    // RNS_UD_CS_WANT_32BPP_SESSION in earlyCapabilityFlags below.
    write_u16_le(&mut buf, 0xca01); // ColorDepth (RNS_UD_COLOR_8BPP)
    write_u16_le(&mut buf, 0xAA03); // SASSequence
    write_u32_le(&mut buf, cd.kbd_layout);
    write_u32_le(&mut buf, 22621); // ClientBuild (Windows 11 22H2)
                                   // clientName: the same for every frontend.
    let name = "remo";
    let mut name_utf16: Vec<u8> = name.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
    name_utf16.resize(32, 0);
    buf.extend_from_slice(&name_utf16);
    write_u32_le(&mut buf, 0x04); // KeyboardType (IBM 101/102)
    write_u32_le(&mut buf, 0x00); // KeyboardSubType
    write_u32_le(&mut buf, 12); // KeyboardFnKeys
    buf.extend_from_slice(&[0u8; 64]); // ImeFileName
    write_u16_le(&mut buf, 0xca01); // PostBeta2ColorDepth
    write_u16_le(&mut buf, 1); // ClientProductId
    write_u32_le(&mut buf, 0); // SerialNumber
    write_u16_le(&mut buf, 24); // HighColorDepth
    write_u16_le(&mut buf, 0x000f); // SupportedColorDepths (all depths)
                                    // earlyCapabilityFlags: SUPPORT_ERRINFO_PDU, WANT_32BPP_SESSION, SUPPORT_STATUSINFO_PDU,
                                    // VALID_CONNECTION_TYPE (connectionType below), SUPPORT_NETCHAR_AUTODETECT,
                                    // SUPPORT_DYNVC_GFX_PROTOCOL and SUPPORT_HEARTBEAT_PDU.
    write_u16_le(
        &mut buf,
        RNS_UD_CS_SUPPORT_ERRINFO_PDU
            | RNS_UD_CS_WANT_32BPP_SESSION
            | RNS_UD_CS_SUPPORT_STATUSINFO_PDU
            | RNS_UD_CS_VALID_CONNECTION_TYPE
            | RNS_UD_CS_SUPPORT_NETCHAR_AUTODETECT
            | RNS_UD_CS_SUPPORT_DYNVC_GFX_PROTOCOL
            | RNS_UD_CS_SUPPORT_HEARTBEAT_PDU,
    );
    buf.extend_from_slice(&[0u8; 64]); // ClientDigProductId
    write_u8(&mut buf, 6); // ConnectionType (LAN)
    write_u8(&mut buf, 0); // pad
    write_u32_le(&mut buf, cd.server_selected_protocol);

    // The optional tail (2.2.1.3.2). The chain of "if this field is present,
    // then ... MUST also be present" runs backwards from desktopScaleFactor
    // through desktopOrientation, desktopPhysicalHeight and
    // desktopPhysicalWidth, so all five go or none do. All five always go
    // (decided 2026-10-30, docs/design/2026-10-30-client-core-data-tail.md):
    // until then an ordinary display sent none, and FreeRDP's reader
    // (gcc_read_client_core_data, gcc.c:1308 in 3.32.2) logged a warning and
    // a 14-line backtrace for every such connection, since its own client
    // and mstsc always send them. A scale of 100 % says what leaving the
    // pair out says: FreeRDP's defaults and gnome-remote-desktop's sanitiser
    // read it the same.
    //
    // Both physical sizes are "ignored if less than 10 mm", which is how a
    // desktop asked for with no scale declines to say one. With a scale it
    // says the size its pixels have at that scale
    // (`DisplayScale::physical_size`): xrdp draws its sign-in window for
    // the DPI it divides out of these two and reads no scale there (SC-12
    // of docs/audit/2026-11-16-server-compatibility.md).
    let (desktop, device) = cd.scale.map_or((100, 100), |s| (s.desktop(), s.device()));
    let (physical_width, physical_height) = cd
        .scale
        .and_then(|s| s.physical_size(u32::from(cd.width), u32::from(cd.height)))
        .unwrap_or((0, 0));
    write_u32_le(&mut buf, physical_width); // desktopPhysicalWidth
    write_u32_le(&mut buf, physical_height); // desktopPhysicalHeight
    write_u16_le(&mut buf, 0); // desktopOrientation: ORIENTATION_LANDSCAPE
    write_u32_le(&mut buf, desktop); // desktopScaleFactor
    write_u32_le(&mut buf, device); // deviceScaleFactor
    buf
}

fn build_cluster_data(cd: &ClientData) -> Vec<u8> {
    let mut flags = REDIRECTION_SUPPORTED | (REDIRECTION_VERSION5 << 2);
    if cd.redirected_session_id != 0 {
        flags |= REDIRECTED_SESSIONID_FIELD_VALID;
    }
    let mut buf = Vec::new();
    write_u32_le(&mut buf, flags);
    write_u32_le(&mut buf, cd.redirected_session_id);
    buf
}

fn build_security_data() -> Vec<u8> {
    let mut buf = Vec::new();
    write_u32_le(&mut buf, 11); // EncryptionMethods: 40bit|128bit|56bit
    write_u32_le(&mut buf, 0);
    buf
}

fn build_network_data(channels: &[Channel]) -> Vec<u8> {
    if channels.len() > MAX_STATIC_CHANNELS {
        log::warn!(
            "[GCC] {} static channels requested, only the first {} are announced",
            channels.len(),
            MAX_STATIC_CHANNELS
        );
    }
    // channelCount is counted as it is written, which keeps it in step with
    // the entries that follow and inside the 31 the protocol allows.
    let mut count = 0u32;
    let mut entries = Vec::new();
    for ch in channels.iter().take(MAX_STATIC_CHANNELS) {
        count += 1;
        let buf = &mut entries;
        let mut name_bytes = [0u8; 8];
        let name = ch.name.as_bytes();
        // CHANNEL_DEF's name is an 8-byte array holding seven ANSI characters
        // and a NUL (MS-RDPBCGR 2.2.1.3.4.1), so seven is the cut, not eight:
        // filling all eight leaves the server reading an unterminated name off
        // the end of the field. `Channel::name` documents the same bound; this
        // is what enforces it.
        let n = name.len().min(7);
        name_bytes[..n].copy_from_slice(&name[..n]);
        buf.extend_from_slice(&name_bytes);
        write_u32_le(buf, ch.options);
    }
    let mut buf = Vec::with_capacity(4 + entries.len());
    write_u32_le(&mut buf, count);
    buf.extend_from_slice(&entries);
    buf
}

/// Parse the GCC Conference Create Response user data from an MCS Connect
/// Response (MS-RDPBCGR 2.2.1.4).
///
/// `data` is the T.124 ConferenceCreateResponse, whose header is read (see
/// `conference_create_response_blocks`), or the user data blocks alone. The
/// blocks are walked from their start, never scanned for: a scan matched
/// header bytes that happened to read as a block type (CL-22). Blocks it
/// does not use are skipped, and a block whose length is nonsense or runs
/// past the end stops the walk, keeping whatever was read before it.
///
/// # Errors
///
/// [`RdpError::Protocol`] when the walk ends without a usable Server
/// Network Data block (MS-RDPBCGR 2.2.1.4.4). That block carries
/// `MCSChannelId` and the ids assigned to the channels the client asked
/// for, so without it there is nothing to join and nothing to send a share
/// PDU on; carrying on would mean guessing the I/O channel, which is what
/// an `Ok` here used to hide. It is also what a truncated response looks
/// like, since the walk stops at the first block that overruns `data`.
///
/// Also [`RdpError::Protocol`] for a Server Security Data block whose
/// `serverRandomLen` or `serverCertLen` runs past the block (2.2.1.4.3):
/// those are lengths the server states, and a block that contradicts them
/// is malformed, not short.
///
/// Everything else is still tolerated: an unknown block is skipped, a
/// Server Security block (which nothing reads under TLS and CredSSP) is
/// skipped once its lengths are checked, and a short Message Channel block
/// leaves the message channel unset. A Server Network Data block that carries fewer channel ids than its
/// `channelCount` names keeps the ids it does carry, with a warning, rather
/// than dropping a session over the tail of a block.
pub fn parse_gcc_response(data: &[u8]) -> Result<ServerData, RdpError> {
    let mut server_data = ServerData {
        io_channel: 1003,
        channels: Vec::new(),
        client_requested_protocols: None,
        msg_channel: None,
    };

    let data = conference_create_response_blocks(data)?;
    let mut saw_net = false;
    let mut pos = 0;
    while pos + 4 <= data.len() {
        let block_type = u16::from_le_bytes([data[pos], data[pos + 1]]);
        let block_len = u16::from_le_bytes([data[pos + 2], data[pos + 3]]) as usize;
        if block_len < 4 || pos + block_len > data.len() {
            break;
        }
        let block = &data[pos + 4..pos + block_len];
        match block_type {
            // TS_UD_SC_CORE: version, then the optional
            // clientRequestedProtocols and earlyCapabilityFlags (2.2.1.4.2).
            0x0C01 => {
                server_data.client_requested_protocols = block
                    .get(4..8)
                    .and_then(|b| b.try_into().ok())
                    .map(u32::from_le_bytes);
            }
            // TS_UD_SC_SEC1: nothing reads it under TLS and CredSSP, where no
            // RDP-level encryption is negotiated, but lengths that overrun
            // the block make it malformed (CL-1).
            0x0C02 => {
                if block.len() >= 8 {
                    let mut p = 0;
                    let encryption_method = read_u32_le(block, &mut p);
                    let _encryption_level = read_u32_le(block, &mut p);
                    if encryption_method != 0 && p + 8 <= block.len() {
                        let random_len = read_u32_le(block, &mut p) as usize;
                        let cert_len = read_u32_le(block, &mut p) as usize;
                        // Checked: on wasm32 `usize` is 32 bits, so an
                        // unchecked `p + random_len` wraps (CL-1).
                        let random = p
                            .checked_add(random_len)
                            .and_then(|end| block.get(p..end))
                            .ok_or_else(|| {
                                RdpError::Protocol(format!(
                                    "Server Security Data: serverRandomLen {random_len} runs past its {}-byte block",
                                    block.len()
                                ))
                            })?;
                        p += random.len();
                        p.checked_add(cert_len)
                            .and_then(|end| block.get(p..end))
                            .ok_or_else(|| {
                                RdpError::Protocol(format!(
                                    "Server Security Data: serverCertLen {cert_len} runs past its {}-byte block",
                                    block.len()
                                ))
                            })?;
                    }
                }
            }
            0x0C03 => {
                // TS_UD_SC_NET: MCSChannelId(2) + channelCount(2) +
                // channelIdArray(2 each) + an optional Pad(2) that squares
                // an odd count up to a 4-byte boundary. The Pad is not a
                // channel id, so the count bounds the read; the words left
                // in the block do not.
                if block.len() >= 4 {
                    let mut p = 0;
                    saw_net = true;
                    server_data.io_channel = read_u16_le(block, &mut p);
                    let count = usize::from(read_u16_le(block, &mut p));
                    // The count is the peer's, so it is read up to rather
                    // than trusted: nothing is reserved ahead of the ids
                    // that are really there.
                    let mut ids = Vec::new();
                    while ids.len() < count && p + 2 <= block.len() {
                        ids.push(read_u16_le(block, &mut p));
                    }
                    if ids.len() < count {
                        log::warn!(
                            "[GCC] Server Network Data names {} channels but carries {}",
                            count,
                            ids.len()
                        );
                    }
                    server_data.channels = ids;
                }
            }
            0x0C04
                // SC_MCS_MSGCHANNEL: store message channel id
                if block.len() >= 2 => {
                    let ch = u16::from_le_bytes([block[0], block[1]]);
                    server_data.msg_channel = Some(ch);
                }
            _ => {}
        }
        pos += block_len;
    }

    if !saw_net {
        return Err(RdpError::Protocol(
            "GCC Conference Create Response carries no Server Network Data, so the server named no I/O channel".into(),
        ));
    }

    Ok(server_data)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Walk the user data blocks: (type, payload without the 4-byte header).
    fn blocks(user_data: &[u8]) -> Vec<(u16, Vec<u8>)> {
        let mut out = Vec::new();
        let mut pos = 0;
        while pos + 4 <= user_data.len() {
            let block_type = u16::from_le_bytes([user_data[pos], user_data[pos + 1]]);
            let block_len = u16::from_le_bytes([user_data[pos + 2], user_data[pos + 3]]) as usize;
            out.push((block_type, user_data[pos + 4..pos + block_len].to_vec()));
            pos += block_len;
        }
        out
    }

    fn cluster_payload(cd: &ClientData) -> Vec<u8> {
        blocks(&build_user_data(cd))
            .into_iter()
            .find(|(t, _)| *t == 0xC004)
            .map(|(_, payload)| payload)
            .expect("CS_CLUSTER block")
    }

    #[test]
    fn client_cluster_data_advertises_redirection_support() {
        let user_data = build_user_data(&ClientData::default());
        let types: Vec<u16> = blocks(&user_data).iter().map(|(t, _)| *t).collect();
        assert_eq!(types, vec![0xC001, 0xC003, 0xC002, 0xC004]);
        let payload = cluster_payload(&ClientData::default());
        assert_eq!(payload.len(), 8);
        assert_eq!(&payload[..4], &0x11u32.to_le_bytes());
        assert_eq!(&payload[4..], &0u32.to_le_bytes());
    }

    /// What login builds for a server that advertised Extended Client Data
    /// Blocks, as gnome-remote-desktop does.
    fn negotiated() -> ClientData {
        ClientData {
            extended_client_data: true,
            ..ClientData::default()
        }
    }

    #[test]
    fn extended_blocks_go_only_to_a_server_that_takes_them() {
        // MS-RDPBCGR 2.2.1.2.1; ECD-01 in
        // docs/audit/2026-09-23-extended-client-data.md.
        let types = |cd: &ClientData| -> Vec<u16> {
            blocks(&build_user_data(cd))
                .iter()
                .map(|(t, _)| *t)
                .collect()
        };
        assert_eq!(
            types(&negotiated()),
            [0xC001, 0xC003, 0xC002, 0xC004, 0xC006, 0xC00A]
        );
        let with_monitors = ClientData {
            monitors: Some(spike_layout()),
            ..ClientData::default()
        };
        assert_eq!(types(&with_monitors), [0xC001, 0xC003, 0xC002, 0xC004]);
    }

    #[test]
    fn client_cluster_data_echoes_the_redirected_session() {
        let cd = ClientData {
            redirected_session_id: 0x1234,
            ..ClientData::default()
        };
        assert_eq!(cluster_payload(&cd), vec![0x13, 0, 0, 0, 0x34, 0x12, 0, 0]);
    }

    // ── Client Monitor Data (2.2.1.3.6) and its extended data (2.2.1.3.10)

    /// Client Monitor Data's flags and count, then each TS_MONITOR_DEF
    /// (MS-RDPBCGR 2.2.1.3.6.1) as the monitor it was made from, with
    /// inclusive far edges.
    fn monitor_defs_read_back(data: &[u8], monitors: &[Monitor]) -> Result<(), TestCaseError> {
        let le32 = |at: usize| i32::from_le_bytes(data[at..at + 4].try_into().unwrap());
        prop_assert_eq!(data.len(), 8 + 20 * monitors.len());
        prop_assert_eq!(le32(0), 0);
        prop_assert_eq!(le32(4), i32::try_from(monitors.len()).unwrap());
        for (i, m) in monitors.iter().enumerate() {
            let at = 8 + 20 * i;
            prop_assert_eq!(le32(at), m.left);
            prop_assert_eq!(le32(at + 4), m.top);
            prop_assert_eq!(
                i64::from(le32(at + 8)),
                i64::from(m.left) + i64::from(m.width) - 1
            );
            prop_assert_eq!(
                i64::from(le32(at + 12)),
                i64::from(m.top) + i64::from(m.height) - 1
            );
            prop_assert_eq!(le32(at + 16), i32::from(m.primary));
        }
        Ok(())
    }

    fn monitor(left: i32, top: i32, width: u32, height: u32, primary: bool) -> Monitor {
        Monitor {
            left,
            top,
            width,
            height,
            primary,
            scale: None,
        }
    }

    /// The spike's layout (docs/design/2026-09-23-multi-monitor.md): a
    /// 1600x1000 primary and a 1280x720 monitor to its right, which
    /// gnome-remote-desktop answered with exactly these two monitors.
    fn spike_layout() -> MonitorLayout {
        MonitorLayout::new(&[
            monitor(0, 0, 1600, 1000, true),
            monitor(1600, 0, 1280, 720, false),
        ])
        .unwrap()
    }

    fn le32s(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn a_layout_is_sent_as_monitor_definitions_with_inclusive_bounds() {
        let cd = ClientData {
            monitors: Some(spike_layout()),
            ..negotiated()
        };
        let user_data = build_user_data(&cd);
        let types: Vec<u16> = blocks(&user_data).iter().map(|(t, _)| *t).collect();
        assert_eq!(
            types,
            vec![0xC001, 0xC003, 0xC002, 0xC004, 0xC006, 0xC00A, 0xC005]
        );
        assert_eq!(
            block(&user_data, 0xC005),
            le32s(&[
                0, // flags
                2, // monitorCount
                0, 0, 1599, 999, 1, // TS_MONITOR_PRIMARY
                1600, 0, 2879, 719, 0,
            ])
        );
    }

    #[test]
    fn a_layout_is_as_big_as_the_union_of_its_monitors() {
        assert_eq!(spike_layout().size(), (2880, 1000));
        // Left of the primary: coordinates are relative to the primary, so
        // the union starts at -1280.
        let left = MonitorLayout::new(&[
            monitor(0, 0, 1920, 1080, true),
            monitor(-1280, 0, 1280, 1024, false),
        ])
        .unwrap();
        assert_eq!(left.size(), (3200, 1080));
    }

    #[test]
    fn a_layouts_primary_scale_is_its_primary_monitors() {
        let lowered = DisplayScale::new(160, 100);
        let layout = MonitorLayout::new(&[
            Monitor {
                left: -1920,
                top: 0,
                width: 1920,
                height: 1080,
                primary: false,
                scale: DisplayScale::new(200, 180),
            },
            Monitor::primary(8192, 4608, lowered),
        ])
        .unwrap();
        assert_eq!(layout.primary_scale(), lowered);
        let plain = MonitorLayout::new(&[Monitor::primary(1280, 800, None)]).unwrap();
        assert_eq!(plain.primary_scale(), None);
    }

    #[test]
    fn extended_monitor_data_goes_only_with_a_scale_to_carry() {
        let user_data = build_user_data(&ClientData {
            monitors: Some(spike_layout()),
            ..negotiated()
        });
        assert!(blocks(&user_data).iter().all(|(t, _)| *t != 0xC008));

        let scale = DisplayScale::from_ratio(2.0).unwrap();
        let layout = MonitorLayout::new(&[
            Monitor {
                scale: Some(scale),
                ..monitor(0, 0, 3024, 1964, true)
            },
            monitor(3024, 0, 1920, 1080, false),
        ])
        .unwrap();
        let user_data = build_user_data(&ClientData {
            monitors: Some(layout),
            ..negotiated()
        });
        let types: Vec<u16> = blocks(&user_data).iter().map(|(t, _)| *t).collect();
        assert_eq!(
            &types[6..],
            &[0xC005, 0xC008],
            "after the monitors it extends"
        );
        assert_eq!(
            block(&user_data, 0xC008),
            le32s(&[
                0,  // flags
                20, // monitorAttributeSize
                2,  // monitorCount, the same as Client Monitor Data's
                // 3024 x 1964 at 200 %, 96 to the inch at 100 % (SC-12).
                400,
                259,
                0,
                scale.desktop(),
                scale.device(),
                // Declined: 0 is outside both ranges (2.2.1.3.10.1).
                0,
                0,
                0,
                0,
                0,
            ])
        );
    }

    #[test]
    fn a_layout_the_spec_forbids_is_refused() {
        let seventeen: Vec<Monitor> = (0..17)
            .map(|i| monitor(i * 200, 0, 200, 200, i == 0))
            .collect();
        for (why, monitors) in [
            ("no monitors", vec![]),
            ("more than 16", seventeen),
            ("no primary", vec![monitor(0, 0, 800, 600, false)]),
            (
                "two primaries",
                vec![
                    monitor(0, 0, 800, 600, true),
                    monitor(800, 0, 800, 600, true),
                ],
            ),
            (
                "primary away from the origin",
                vec![monitor(10, 0, 800, 600, true)],
            ),
            ("an empty monitor", vec![monitor(0, 0, 0, 600, true)]),
            ("union under 200 wide", vec![monitor(0, 0, 199, 600, true)]),
            ("union under 200 high", vec![monitor(0, 0, 800, 199, true)]),
            (
                "union over 32766 wide",
                vec![
                    monitor(0, 0, 8192, 600, true),
                    monitor(24576, 0, 8192, 600, false),
                ],
            ),
            (
                "a right edge past i32",
                vec![
                    monitor(0, 0, 800, 600, true),
                    monitor(i32::MAX, 0, 800, 600, false),
                ],
            ),
        ] {
            assert!(MonitorLayout::new(&monitors).is_err(), "{why}");
        }
    }

    #[test]
    fn no_layout_sends_no_monitor_blocks() {
        let types: Vec<u16> = blocks(&build_user_data(&ClientData::default()))
            .iter()
            .map(|(t, _)| *t)
            .collect();
        assert!(!types.contains(&0xC005) && !types.contains(&0xC008));
    }

    proptest! {
        /// A frontend's layout comes from the displays it finds, so any shape
        /// CL-47 (inventory 2026-10-17): a layout of monitors side by side,
        /// the primary at (0, 0), is built, and each TS_MONITOR_DEF reads
        /// back as the monitor it was made from.
        #[test]
        fn a_row_of_monitors_reads_back(
            sizes in proptest::collection::vec((200u32..4000, 200u32..4000), 1..8),
            primary in 0usize..8,
        ) {
            let primary = primary % sizes.len();
            let start = -sizes[..primary].iter().map(|(w, _)| i32::try_from(*w).unwrap()).sum::<i32>();
            let mut left = start;
            let monitors: Vec<Monitor> = sizes
                .iter()
                .enumerate()
                .map(|(i, &(w, h))| {
                    let m = monitor(left, 0, w, h, i == primary);
                    left += i32::try_from(w).unwrap();
                    m
                })
                .collect();
            let layout = MonitorLayout::new(&monitors).unwrap();
            monitor_defs_read_back(&build_monitor_data(&layout), &monitors)?;
        }

        /// may arrive: refused or built, never a panic, and a built one is
        /// the size its count says.
        #[test]
        fn any_layout_is_refused_or_well_formed(
            monitors in proptest::collection::vec(
                (any::<i32>(), any::<i32>(), any::<u32>(), any::<u32>(), any::<bool>()),
                0..20,
            ),
        ) {
            let monitors: Vec<Monitor> = monitors
                .into_iter()
                .map(|(l, t, w, h, p)| monitor(l, t, w, h, p))
                .collect();
            if let Ok(layout) = MonitorLayout::new(&monitors) {
                let data = build_monitor_data(&layout);
                prop_assert_eq!(data.len(), 8 + 20 * monitors.len());
                monitor_defs_read_back(&data, &monitors)?;
                let (w, h) = layout.size();
                prop_assert!((200..=32766).contains(&w) && (200..=32766).contains(&h));
            }
        }
    }

    use proptest::prelude::*;

    /// PER length determinant as create_gcc_data writes it.
    fn per_len(data: &[u8], pos: &mut usize) -> usize {
        per::read_length(data, pos).unwrap()
    }

    /// Unwrap the T.124 ConferenceCreateRequest around the client user data.
    fn user_data_of(gcc: &[u8]) -> Vec<u8> {
        assert_eq!(&gcc[..7], &[0x00, 0x05, 0x00, 0x14, 0x7c, 0x00, 0x01]);
        let mut pos = 7;
        let conf_len = per_len(gcc, &mut pos);
        assert_eq!(gcc.len() - pos, conf_len);
        assert_eq!(
            &gcc[pos..pos + 8],
            &[0x00, 0x08, 0x00, 0x10, 0x00, 0x01, 0xc0, 0x00]
        );
        pos += 8;
        assert_eq!(&gcc[pos..pos + 4], b"Duca");
        pos += 4;
        let ud_len = per_len(gcc, &mut pos);
        assert_eq!(gcc.len() - pos, ud_len);
        gcc[pos..].to_vec()
    }

    fn block(user_data: &[u8], block_type: u16) -> Vec<u8> {
        blocks(user_data)
            .into_iter()
            .find(|(t, _)| *t == block_type)
            .map(|(_, payload)| payload)
            .unwrap_or_else(|| panic!("block {block_type:04x}"))
    }

    // ── create_gcc_data / build_user_data: exact bytes

    #[test]
    fn create_gcc_data_wraps_user_data_in_a_conference_create_request() {
        let gcc = create_gcc_data(&negotiated()).unwrap();
        let user_data = user_data_of(&gcc);
        assert_eq!(user_data, build_user_data(&negotiated()));
        // 234 + 32 + 12 + 12 + 8 + 8 bytes of blocks, both PER lengths in
        // the two-byte form. The network block lost 24 bytes when rdpdr and
        // cliprdr left the default request: 12 per channel entry; the core
        // block gained 18 when its optional tail began to go on every login
        // (docs/design/2026-10-30-client-core-data-tail.md); the last 8 are
        // the multitransport block's (SC-18).
        assert_eq!(user_data.len(), 306);
        assert_eq!(&gcc[7..9], &[0x81, 0x40]);
        assert_eq!(&gcc[21..23], &[0x81, 0x32]);
        assert_eq!(gcc.len(), 7 + 2 + 8 + 4 + 2 + 306);
    }

    #[test]
    fn core_data_matches_ts_ud_cs_core_for_the_default_client() {
        let core = block(&build_user_data(&ClientData::default()), 0xC001);
        assert_eq!(core.len(), 230);
        let mut expected = Vec::new();
        expected.extend_from_slice(&[0x07, 0x00, 0x08, 0x00]); // RDP_VERSION_10_2
        expected.extend_from_slice(&[0x00, 0x05, 0xd0, 0x02]); // 1280 x 720
        expected.extend_from_slice(&[0x01, 0xca, 0x03, 0xaa]); // colorDepth, SASSequence
        expected.extend_from_slice(&[0x09, 0x04, 0x00, 0x00]); // keyboardLayout
        expected.extend_from_slice(&[0x5d, 0x58, 0x00, 0x00]); // clientBuild 22621
        let mut name: Vec<u8> = "remo"
            .encode_utf16()
            .flat_map(|c| c.to_le_bytes())
            .collect();
        name.resize(32, 0);
        expected.extend_from_slice(&name);
        expected.extend_from_slice(&[0x04, 0, 0, 0, 0, 0, 0, 0, 0x0c, 0, 0, 0]); // keyboard type/subtype/fnkeys
        expected.extend_from_slice(&[0u8; 64]); // imeFileName
        expected.extend_from_slice(&[0x01, 0xca, 0x01, 0x00]); // postBeta2ColorDepth, clientProductId
        expected.extend_from_slice(&[0, 0, 0, 0]); // serialNumber
                                                   // earlyCaps 0x05a7: ERRINFO 1, 32BPP 2, STATUSINFO 4 (2026-10-30, the
                                                   // progress line), VALID_CONNECTION_TYPE 0x20, NETCHAR 0x80, GFX 0x100,
                                                   // HEARTBEAT 0x400 (2026-11-17, SC-18).
        expected.extend_from_slice(&[0x18, 0x00, 0x0f, 0x00, 0xa7, 0x05]); // highColorDepth, supported, earlyCaps
        expected.extend_from_slice(&[0u8; 64]); // clientDigProductId
        expected.extend_from_slice(&[0x06, 0x00]); // connectionType LAN, pad
        expected.extend_from_slice(&[0, 0, 0, 0]); // serverSelectedProtocol
        expected.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]); // desktopPhysicalWidth/Height: not stated
        expected.extend_from_slice(&[0, 0]); // desktopOrientation: landscape
        expected.extend_from_slice(&[0x64, 0, 0, 0, 0x64, 0, 0, 0]); // desktopScaleFactor, deviceScaleFactor: 100 %
        assert_eq!(core, expected);
    }

    #[test]
    fn core_data_carries_size_layout_and_selected_protocol() {
        let cd = ClientData {
            width: 1920,
            height: 1080,
            kbd_layout: 0x041d,
            server_selected_protocol: 2,
            ..ClientData::default()
        };
        let core = block(&build_user_data(&cd), 0xC001);
        assert_eq!(&core[4..8], &[0x80, 0x07, 0x38, 0x04]);
        assert_eq!(&core[12..16], &[0x1d, 0x04, 0x00, 0x00]);
        assert_eq!(&core[208..212], &[0x02, 0x00, 0x00, 0x00]);
    }

    #[test]
    fn network_data_lists_the_default_channels_with_their_options() {
        // Two, and only the two this client reads: a named channel is one
        // the server opens and sends on.
        let net = block(&build_user_data(&ClientData::default()), 0xC003);
        let mut expected = vec![0x02, 0, 0, 0];
        for (name, options) in [(b"rdpsnd\0\0", 0xC000_0000u32), (b"drdynvc\0", 0xC080_0000)] {
            expected.extend_from_slice(name);
            expected.extend_from_slice(&options.to_le_bytes());
        }
        assert_eq!(net, expected);
    }

    #[test]
    fn network_data_truncates_long_names_and_allows_no_channels() {
        let cd = ClientData {
            channels: vec![Channel {
                name: "averylongname".into(),
                options: 1,
            }],
            ..ClientData::default()
        };
        let net = block(&build_user_data(&cd), 0xC003);
        // Seven characters and the NUL, not eight characters: CHANNEL_DEF's
        // name field is eight bytes holding a null-terminated seven, so a
        // longer name has to lose its eighth character and not its
        // terminator (MS-RDPBCGR 2.2.1.3.4.1).
        assert_eq!(
            net,
            [&[1, 0, 0, 0][..], b"averylo\0", &[1, 0, 0, 0]].concat()
        );
        assert_eq!(net[11], 0, "the name the server reads is terminated");

        let cd = ClientData {
            channels: Vec::new(),
            ..negotiated()
        };
        let user_data = build_user_data(&cd);
        assert_eq!(block(&user_data, 0xC003), vec![0, 0, 0, 0]);
        assert_eq!(user_data.len(), 330 - 48);
    }

    /// Client Network Data announces the first 31 channels (MS-RDPBCGR
    /// 2.2.1.3.4: channelCount is at most 31), with a warning only past
    /// them (cargo-mutants, 2026-10-30: `>` read as `>=` and as `==` lived).
    #[test]
    fn network_data_announces_up_to_thirty_one_channels_and_warns_past_them() {
        crate::test_log::install();
        let channels = |n: usize| -> Vec<Channel> {
            (0..n)
                .map(|i| Channel {
                    name: format!("ch{i}"),
                    options: 0,
                })
                .collect()
        };
        let exact = ClientData {
            channels: channels(MAX_STATIC_CHANNELS),
            ..ClientData::default()
        };
        let net = block(&build_user_data(&exact), 0xC003);
        assert_eq!(&net[..4], &31u32.to_le_bytes());
        assert_eq!(net.len(), 4 + 31 * 12);
        let over = ClientData {
            channels: channels(MAX_STATIC_CHANNELS + 2),
            ..ClientData::default()
        };
        let net = block(&build_user_data(&over), 0xC003);
        assert_eq!(&net[..4], &31u32.to_le_bytes(), "the first 31 of 33");
        assert_eq!(net.len(), 4 + 31 * 12);
        let warnings: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(l, m)| *l == log::Level::Warn && m.contains("static channels requested"))
            .map(|(_, m)| m)
            .collect();
        assert_eq!(
            warnings,
            ["[GCC] 33 static channels requested, only the first 31 are announced"],
            "a warning for 33, none for exactly 31"
        );
    }

    #[test]
    fn security_and_message_channel_blocks_are_constant() {
        let user_data = build_user_data(&negotiated());
        assert_eq!(block(&user_data, 0xC002), vec![0x0b, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(block(&user_data, 0xC006), vec![0, 0, 0, 0]);
    }

    /// Client Multitransport Channel Data (MS-RDPBCGR 2.2.1.3.8) naming no
    /// protocol: a Windows server sends the session's RTT Measure Requests
    /// and Network Characteristics Results only to a client that sent the
    /// block (SC-18 of docs/audit/2026-11-16-server-compatibility.md). An
    /// Extended Client Data Block, so not for a server that advertised none.
    #[test]
    fn the_multitransport_block_names_no_protocol_and_goes_only_with_extended_client_data() {
        let user_data = build_user_data(&negotiated());
        assert_eq!(block(&user_data, 0xC00A), vec![0, 0, 0, 0]);
        let plain = build_user_data(&ClientData::default());
        assert!(blocks(&plain).iter().all(|(t, _)| *t != 0xC00A));
    }

    // ── parse_gcc_response

    /// T.124 ConferenceCreateResponse header as a real server sends it, the
    /// bytes the parser scans past before it finds the first block.
    fn conference_create_response(blocks: &[u8]) -> Vec<u8> {
        let mut out = vec![
            0x00, 0x05, 0x00, 0x14, 0x7c, 0x00, 0x01, 0x2a, 0x14, 0x76, 0x0a, 0x01, 0x01, 0x00,
            0x01, 0xc0, 0x00, 0x4d, 0x63, 0x44, 0x6e,
        ];
        out.push(blocks.len() as u8);
        out.extend_from_slice(blocks);
        out
    }

    fn server_block(block_type: u16, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        write_u16_le(&mut out, block_type);
        write_u16_le(&mut out, (payload.len() + 4) as u16);
        out.extend_from_slice(payload);
        out
    }

    fn sc_core() -> Vec<u8> {
        server_block(
            0x0C01,
            &[0x04, 0x00, 0x08, 0x00, 0x02, 0, 0, 0, 0x1f, 0, 0, 0],
        )
    }

    fn sc_security(method: u32, level: u32, random: &[u8], cert: &[u8]) -> Vec<u8> {
        let mut p = Vec::new();
        write_u32_le(&mut p, method);
        write_u32_le(&mut p, level);
        if method != 0 {
            write_u32_le(&mut p, random.len() as u32);
            write_u32_le(&mut p, cert.len() as u32);
            p.extend_from_slice(random);
            p.extend_from_slice(cert);
        }
        server_block(0x0C02, &p)
    }

    fn sc_net(io_channel: u16, channels: &[u16]) -> Vec<u8> {
        let mut p = Vec::new();
        write_u16_le(&mut p, io_channel);
        write_u16_le(&mut p, channels.len() as u16);
        for ch in channels {
            write_u16_le(&mut p, *ch);
        }
        if channels.len() % 2 == 1 {
            write_u16_le(&mut p, 0); // pad to a 4-byte boundary as servers do
        }
        server_block(0x0C03, &p)
    }

    fn sc_msgchannel(ch: u16) -> Vec<u8> {
        server_block(0x0C04, &ch.to_le_bytes())
    }

    #[test]
    fn parse_gcc_response_reads_a_typical_tls_response() {
        let blocks = [
            sc_core(),
            sc_net(1003, &[1004, 1005, 1006, 1007]),
            sc_security(0, 0, &[], &[]),
            sc_msgchannel(1008),
        ]
        .concat();
        let sd = parse_gcc_response(&conference_create_response(&blocks)).unwrap();
        assert_eq!(sd.io_channel, 1003);
        assert_eq!(sd.channels, vec![1004, 1005, 1006, 1007]);
        assert_eq!(sd.msg_channel, Some(1008));
    }

    /// CL-22 (inventory 2026-10-17): the header is read, not scanned past.
    /// A `tag` INTEGER of 0x0C put `01 0C` in the header, which the scan
    /// took for block 0x0C01 and refused a valid response over.
    #[test]
    fn parse_gcc_response_reads_the_t124_header_rather_than_scanning_it() {
        let blocks = [sc_core(), sc_net(1003, &[1004])].concat();
        let mut response = conference_create_response(&blocks);
        assert_eq!(&response[11..13], &[0x01, 0x01], "tag, one octet");
        response[12] = 0x0C;
        let sd = parse_gcc_response(&response).unwrap();
        assert_eq!(sd.io_channel, 1003);
        assert_eq!(sd.channels, [1004]);
    }

    /// A ConferenceCreateResponse whose result is not success, or whose
    /// H.221 key is not `McDn`, is not one to read blocks from.
    #[test]
    fn parse_gcc_response_refuses_a_failed_or_foreign_conference() {
        let blocks = sc_net(1003, &[]);
        let mut refused = conference_create_response(&blocks);
        refused[13] = 0x01; // result
        assert!(parse_gcc_response(&refused).is_err());
        let mut foreign = conference_create_response(&blocks);
        foreign[17] = b'X'; // McDn -> XcDn
        assert!(parse_gcc_response(&foreign).is_err());
    }

    #[test]
    fn parse_gcc_response_refuses_a_response_with_no_block_at_all() {
        assert!(parse_gcc_response(&[]).is_err());
        assert!(parse_gcc_response(&conference_create_response(&[])).is_err());
        // present but too short to hold MCSChannelId, so it names nothing
        assert!(parse_gcc_response(&server_block(0x0C03, &[0xEB])).is_err());
    }

    /// Without Server Network Data there is no MCSChannelId, so the I/O
    /// channel every share PDU travels on would be a guess (MS-RDPBCGR
    /// 2.2.1.4.4).
    #[test]
    fn parse_gcc_response_rejects_a_response_without_server_network_data() {
        let blocks = [sc_core(), sc_security(0, 0, &[], &[]), sc_msgchannel(1008)].concat();
        let Err(err) = parse_gcc_response(&conference_create_response(&blocks)) else {
            panic!("a response with no Server Network Data must be refused");
        };
        assert!(
            matches!(err, RdpError::Protocol(_)),
            "expected a protocol error, got {err:?}"
        );
    }

    /// CL-23 (inventory 2026-10-17): Server Core Data's
    /// clientRequestedProtocols is read when the block carries it.
    #[test]
    fn parse_gcc_response_reads_client_requested_protocols() {
        let blocks = [sc_core(), sc_net(1003, &[])].concat();
        let sd = parse_gcc_response(&conference_create_response(&blocks)).unwrap();
        assert_eq!(sd.client_requested_protocols, Some(2));
        let version_only = server_block(0x0C01, &[0x04, 0x00, 0x08, 0x00]);
        let blocks = [version_only, sc_net(1003, &[])].concat();
        let sd = parse_gcc_response(&conference_create_response(&blocks)).unwrap();
        assert_eq!(sd.client_requested_protocols, None);
    }

    /// A well-formed Server Security Data block is skipped (CL-41).
    #[test]
    fn parse_gcc_response_skips_a_well_formed_security_block() {
        let random = [0x11u8; 32];
        let cert = [0x22u8; 40];
        let blocks = [sc_security(2, 1, &random, &cert), sc_net(1003, &[1004])].concat();
        let sd = parse_gcc_response(&conference_create_response(&blocks)).unwrap();
        assert_eq!(sd.io_channel, 1003);
        assert_eq!(sd.channels, [1004]);
    }

    /// The Pad after an odd-length channelIdArray is not a channel id: its
    /// value "MUST be ignored" (MS-RDPBCGR 2.2.1.4.4), and channelCount,
    /// not the length of the block, says how many ids there are. Reading it
    /// as one handed the next channel the client asked for an id of 0, and
    /// the client then sent a Channel Join Request for channel 0.
    /// A block of exactly its header (blockLen 4) is a block to step over,
    /// not the end of the walk (cargo-mutants, 2026-10-30: `< 4` read as
    /// `<= 4` lived, which ended the walk before the net block).
    #[test]
    fn parse_gcc_response_steps_over_an_empty_block() {
        let blocks = [server_block(0x0C09, &[]), sc_net(1003, &[1004])].concat();
        let sd = parse_gcc_response(&conference_create_response(&blocks)).unwrap();
        assert_eq!(sd.io_channel, 1003);
        assert_eq!(sd.channels, vec![1004]);
    }

    /// Server Security Data's serverRandomLen and serverCertLen are read
    /// only when encryptionMethod is set and the block holds them
    /// (MS-RDPBCGR 2.2.1.4.3): with the method 0 the bytes after the level
    /// are not lengths, and a block too short for its lengths is skipped,
    /// not read past (cargo-mutants, 2026-10-30: `&&` read as `||` and
    /// `p + 8` as `p - 8` lived).
    #[test]
    fn parse_gcc_response_reads_security_lengths_only_when_they_are_there() {
        let mut no_encryption = Vec::new();
        write_u32_le(&mut no_encryption, 0);
        write_u32_le(&mut no_encryption, 0);
        no_encryption.extend_from_slice(&[0xFF; 8]);
        let blocks = [server_block(0x0C02, &no_encryption), sc_net(1003, &[1004])].concat();
        let sd = parse_gcc_response(&conference_create_response(&blocks)).unwrap();
        assert_eq!(sd.channels, vec![1004]);
        let mut short = Vec::new();
        write_u32_le(&mut short, 1);
        write_u32_le(&mut short, 1);
        short.extend_from_slice(&[0xFF; 4]);
        let blocks = [server_block(0x0C02, &short), sc_net(1003, &[1004])].concat();
        let sd = parse_gcc_response(&conference_create_response(&blocks)).unwrap();
        assert_eq!(sd.channels, vec![1004]);
    }

    #[test]
    fn parse_gcc_response_does_not_take_the_net_pad_as_a_channel() {
        let blocks = sc_net(1003, &[1004]);
        let sd = parse_gcc_response(&conference_create_response(&blocks)).unwrap();
        assert_eq!(sd.channels, vec![1004]);
    }

    /// channelCount is the peer's number, so it is a bound to read up to,
    /// not a length to trust: a block that does not hold that many ids
    /// yields the ids it does hold.
    #[test]
    fn parse_gcc_response_stops_at_the_end_of_a_short_channel_array() {
        crate::test_log::install();
        let mut payload = Vec::new();
        write_u16_le(&mut payload, 1003);
        write_u16_le(&mut payload, 4);
        write_u16_le(&mut payload, 1004);
        write_u16_le(&mut payload, 1005);
        let sd = parse_gcc_response(&server_block(0x0C03, &payload)).unwrap();
        assert_eq!(sd.io_channel, 1003);
        assert_eq!(sd.channels, vec![1004, 1005]);
        // And says so (cargo-mutants, 2026-10-30: the warning's `<` read as
        // `>` lived, which never warned).
        let warnings: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(l, m)| *l == log::Level::Warn && m.starts_with("[GCC] Server Network Data"))
            .map(|(_, m)| m)
            .collect();
        assert_eq!(
            warnings,
            ["[GCC] Server Network Data names 4 channels but carries 2"]
        );
    }

    #[test]
    fn parse_gcc_response_reads_no_more_ids_than_channel_count_names() {
        let mut payload = Vec::new();
        write_u16_le(&mut payload, 1003);
        write_u16_le(&mut payload, 1);
        write_u16_le(&mut payload, 1004);
        write_u16_le(&mut payload, 1005);
        let sd = parse_gcc_response(&server_block(0x0C03, &payload)).unwrap();
        assert_eq!(sd.channels, vec![1004]);
    }

    #[test]
    fn parse_gcc_response_skips_unknown_blocks() {
        let mut blocks = server_block(0x0CFF, &[1, 2, 3]);
        blocks.extend_from_slice(&sc_msgchannel(1010));
        blocks.extend_from_slice(&sc_net(1003, &[1004, 1005]));
        let sd = parse_gcc_response(&blocks).unwrap();
        assert_eq!(sd.msg_channel, Some(1010));
        assert_eq!(sd.channels, vec![1004, 1005]);
    }

    /// A block that cannot be walked past ends the walk, so anything behind
    /// it -- here the Server Network Data -- is not read, and a response
    /// whose I/O channel was never named is refused.
    #[test]
    fn parse_gcc_response_stops_at_a_bad_length() {
        for bad in [
            &[0x03, 0x0C, 0x02, 0x00][..], // length below the 4-byte header
            &[0x03, 0x0C, 0x40, 0x00],     // length past the end of the buffer
        ] {
            let mut blocks = sc_msgchannel(1010);
            blocks.extend_from_slice(bad);
            blocks.extend_from_slice(&sc_net(1003, &[1004, 1005]));
            assert!(
                parse_gcc_response(&blocks).is_err(),
                "bad length {bad:02x?}"
            );
        }
    }

    /// The walk keeps what it read before a block it cannot pass, so a
    /// truncated block after the Server Network Data costs only itself.
    #[test]
    fn parse_gcc_response_keeps_what_it_read_before_a_bad_length() {
        let mut blocks = sc_msgchannel(1010);
        blocks.extend_from_slice(&sc_net(1004, &[1005]));
        blocks.extend_from_slice(&[0x02, 0x0C, 0x40, 0x00, 0xEB, 0x03]);
        let sd = parse_gcc_response(&blocks).unwrap();
        assert_eq!(sd.msg_channel, Some(1010));
        assert_eq!(sd.io_channel, 1004);
    }

    #[test]
    fn parse_gcc_response_ignores_short_security_and_msgchannel_blocks() {
        let mut blocks = server_block(0x0C02, &[1, 0, 0, 0]);
        blocks.extend_from_slice(&server_block(0x0C04, &[0x11]));
        blocks.extend_from_slice(&server_block(0x0C03, &[0xEB]));
        blocks.extend_from_slice(&sc_net(1003, &[]));
        let sd = parse_gcc_response(&blocks).unwrap();
        assert_eq!(sd.msg_channel, None);
        assert_eq!(sd.io_channel, 1003);
    }

    /// A serverRandomLen or serverCertLen running past the block is a
    /// malformed block, refused rather than half read (MS-RDPBCGR 2.2.1.4.3).
    #[test]
    fn parse_gcc_response_refuses_random_and_certificate_that_overshoot() {
        let mut p = Vec::new();
        write_u32_le(&mut p, 1);
        write_u32_le(&mut p, 1);
        write_u32_le(&mut p, 8);
        write_u32_le(&mut p, 100);
        p.extend_from_slice(&[0x55; 8]);
        let blocks = [server_block(0x0C02, &p), sc_net(1003, &[])].concat();
        assert!(matches!(
            parse_gcc_response(&blocks),
            Err(RdpError::Protocol(_))
        ));
    }

    /// CL-1 (inventory 2026-10-17): `p + serverRandomLen` wrapped on a
    /// 32-bit `usize` (wasm32), passed the bounds check and panicked on the
    /// slice. Refused on every target, so this fails on 64-bit too if the
    /// length is ever trusted again.
    #[test]
    fn parse_gcc_response_refuses_a_server_random_length_near_u32_max() {
        let mut p = Vec::new();
        write_u32_le(&mut p, 1); // encryptionMethod
        write_u32_le(&mut p, 1); // encryptionLevel
        write_u32_le(&mut p, 0xFFFF_FFF8); // serverRandomLen
        write_u32_le(&mut p, 0); // serverCertLen
        let blocks = [server_block(0x0C02, &p), sc_net(1003, &[])].concat();
        assert!(matches!(
            parse_gcc_response(&blocks),
            Err(RdpError::Protocol(_))
        ));
    }

    // ── ServerData::channels_to_join

    /// CL-21 (inventory 2026-10-17): only the ids that pair with a requested
    /// channel are joined, in the order assigned.
    #[test]
    fn only_requested_channels_are_joined() {
        let req = requested(&["rdpsnd", "drdynvc"]);
        assert_eq!(
            assigned(&[1005, 1006, 1007]).channels_to_join(&req),
            [1005, 1006]
        );
        assert_eq!(assigned(&[1005]).channels_to_join(&req), [1005]);
        let names: Vec<String> = (0..40).map(|i| format!("c{i}")).collect();
        let many = requested(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let ids: Vec<u16> = (1005..1045).collect();
        assert_eq!(assigned(&ids).channels_to_join(&many), ids[..31]);
    }

    // ── ServerData::static_channel_id

    fn requested(names: &[&str]) -> Vec<Channel> {
        names
            .iter()
            .map(|n| Channel {
                name: (*n).into(),
                options: 0xC000_0000,
            })
            .collect()
    }

    /// A Server Network Data reply that assigned `ids`, built without the
    /// parser so these tests turn only on the pairing.
    fn assigned(ids: &[u16]) -> ServerData {
        ServerData {
            io_channel: 1003,
            channels: ids.to_vec(),
            client_requested_protocols: None,
            msg_channel: None,
        }
    }

    #[test]
    fn the_default_request_pairs_each_name_with_the_id_at_its_position() {
        let sd = assigned(&[1005, 1006, 1007, 1008]);
        let cd = ClientData::default();
        assert_eq!(sd.static_channel_id(&cd.channels, "rdpsnd"), Some(1005));
        assert_eq!(sd.static_channel_id(&cd.channels, "drdynvc"), Some(1006));
        // Not requested, so not ours, whatever else the server assigned.
        assert_eq!(sd.static_channel_id(&cd.channels, "rdpdr"), None);
        assert_eq!(sd.static_channel_id(&cd.channels, "cliprdr"), None);
    }

    /// MS-RDPBCGR 2.2.1.4.4: each id "corresponds in position to the
    /// channels requested in the Client Network Data structure", so the
    /// position that names a channel is its position in the request, not a
    /// constant. Ask in another order and the ids follow the names.
    #[test]
    fn reordering_the_request_moves_the_ids_with_the_names() {
        let sd = assigned(&[1005, 1006, 1007]);
        let req = requested(&["drdynvc", "cliprdr", "rdpsnd"]);
        assert_eq!(sd.static_channel_id(&req, "drdynvc"), Some(1005));
        assert_eq!(sd.static_channel_id(&req, "cliprdr"), Some(1006));
        assert_eq!(sd.static_channel_id(&req, "rdpsnd"), Some(1007));
    }

    #[test]
    fn trimming_the_request_moves_the_ids_with_the_names() {
        let sd = assigned(&[1005, 1006]);
        let req = requested(&["rdpsnd", "drdynvc"]);
        assert_eq!(sd.static_channel_id(&req, "rdpsnd"), Some(1005));
        assert_eq!(sd.static_channel_id(&req, "drdynvc"), Some(1006));
    }

    /// A server may answer for fewer channels than were asked for. The
    /// ones it did answer for are still the first ones requested, so the
    /// pairing holds for them and the rest have no id at all.
    #[test]
    fn a_channel_the_server_did_not_answer_for_has_no_id() {
        // An explicit request rather than the default: the point is a list
        // longer than the answer, and the default is only two names now.
        let sd = assigned(&[1005, 1006]);
        let req = requested(&["rdpsnd", "drdynvc", "cliprdr", "rdpdr"]);
        assert_eq!(sd.static_channel_id(&req, "rdpsnd"), Some(1005));
        assert_eq!(sd.static_channel_id(&req, "drdynvc"), Some(1006));
        assert_eq!(sd.static_channel_id(&req, "cliprdr"), None);
        assert_eq!(sd.static_channel_id(&req, "rdpdr"), None);
    }

    /// The mirror image: ids past the end of the request name nothing,
    /// because there is no channel they could correspond in position to.
    #[test]
    fn ids_past_the_requested_list_name_no_channel() {
        let sd = assigned(&[1005, 1006, 1007, 1008]);
        let req = requested(&["rdpsnd"]);
        assert_eq!(sd.static_channel_id(&req, "rdpsnd"), Some(1005));
        assert_eq!(sd.static_channel_id(&req, "drdynvc"), None);
    }

    #[test]
    fn a_name_that_was_never_requested_has_no_id() {
        let sd = assigned(&[1005, 1006, 1007, 1008]);
        let cd = ClientData::default();
        assert_eq!(sd.static_channel_id(&cd.channels, "rail"), None);
    }

    #[test]
    fn a_name_is_matched_ignoring_ascii_case() {
        let sd = assigned(&[1005, 1006, 1007, 1008]);
        let cd = ClientData::default();
        assert_eq!(sd.static_channel_id(&cd.channels, "RDPSND"), Some(1005));
    }

    /// Twice the same name is one channel to the server, which answers per
    /// entry; the first entry is the one this client would use.
    #[test]
    fn the_first_entry_with_a_name_wins() {
        let sd = assigned(&[1005, 1006]);
        let req = requested(&["rdpsnd", "rdpsnd"]);
        assert_eq!(sd.static_channel_id(&req, "rdpsnd"), Some(1005));
    }

    /// Only the first 31 entries are announced (MS-RDPBCGR 2.2.1.3.4.1), so
    /// a 32nd channel was never requested and no id can belong to it.
    #[test]
    fn a_channel_past_the_thirty_first_has_no_id() {
        let names: Vec<String> = (0..32).map(|i| format!("ch{i}")).collect();
        let req = requested(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let ids: Vec<u16> = (0..32).map(|i| 1005 + i).collect();
        let sd = assigned(&ids);
        assert_eq!(sd.static_channel_id(&req, "ch30"), Some(1035));
        assert_eq!(sd.static_channel_id(&req, "ch31"), None);
    }

    proptest! {
        /// Round trip: a server data set encoded with the test-side encoder
        /// parses back to the same values.
        #[test]
        fn server_data_round_trips(
            io_channel in any::<u16>(),
            channels in prop::collection::vec(any::<u16>(), 0..8),
            method in prop::sample::select(vec![0u32, 1, 2, 8, 16]),
            random in prop::collection::vec(any::<u8>(), 0..40),
            cert in prop::collection::vec(any::<u8>(), 0..64),
            msg_channel in prop::option::of(any::<u16>()),
        ) {
            let mut blocks = sc_core();
            blocks.extend_from_slice(&sc_net(io_channel, &channels));
            blocks.extend_from_slice(&sc_security(method, 1, &random, &cert));
            if let Some(ch) = msg_channel {
                blocks.extend_from_slice(&sc_msgchannel(ch));
            }
            let sd = parse_gcc_response(&blocks).unwrap();
            prop_assert_eq!(sd.io_channel, io_channel);
            prop_assert_eq!(sd.channels, channels);
            prop_assert_eq!(sd.msg_channel, msg_channel);
        }

        /// Fuzz-style: arbitrary bytes never panic.
        #[test]
        fn parse_gcc_response_never_panics(data in prop::collection::vec(any::<u8>(), 0..128)) {
            if let Ok(sd) = parse_gcc_response(&data) {
                prop_assert!(sd.channels.len() <= data.len() / 2 + 1);
            }
        }

        /// Client builder: size, layout and protocol always land at their offsets
        /// and the CS_NET block lists exactly the channels given.
        #[test]
        fn client_user_data_reflects_its_inputs(
            width in any::<u16>(),
            height in any::<u16>(),
            kbd in any::<u32>(),
            proto in 0u32..4,
            names in prop::collection::vec("[a-z]{1,12}", 0..6),
        ) {
            let cd = ClientData {
                width,
                height,
                kbd_layout: kbd,
                server_selected_protocol: proto,
                channels: names.iter().map(|n| Channel { name: n.clone(), options: 0x8000_0000 }).collect(),
                ..ClientData::default()
            };
            let user_data = user_data_of(&create_gcc_data(&cd).unwrap());
            let core = block(&user_data, 0xC001);
            prop_assert_eq!(&core[4..6], &width.to_le_bytes());
            prop_assert_eq!(&core[6..8], &height.to_le_bytes());
            prop_assert_eq!(&core[12..16], &kbd.to_le_bytes());
            prop_assert_eq!(&core[208..212], &proto.to_le_bytes());
            let net = block(&user_data, 0xC003);
            prop_assert_eq!(net.len(), 4 + 12 * names.len());
            for (i, name) in names.iter().enumerate() {
                let entry = &net[4 + 12 * i..4 + 12 * i + 8];
                let n = name.len().min(7);
                prop_assert_eq!(&entry[..n], &name.as_bytes()[..n]);
                prop_assert!(entry[n..].iter().all(|b| *b == 0));
            }
        }
    }

    /// Structural mutation: a valid response truncated at every offset parses
    /// without panicking and never reports a channel it did not see whole.
    #[test]
    fn parse_gcc_response_survives_truncation_at_every_offset() {
        let blocks = [
            sc_core(),
            sc_net(1003, &[1004, 1005, 1006]),
            sc_security(1, 1, &[0x11; 32], &[0x22; 8]),
            sc_msgchannel(1008),
        ]
        .concat();
        let full = conference_create_response(&blocks);
        for cut in 0..=full.len() {
            // A cut that removes the Server Network Data is refused, not
            // answered with a guessed I/O channel.
            if let Ok(sd) = parse_gcc_response(&full[..cut]) {
                assert!(sd.channels.len() <= 4, "cut at {cut}");
            }
        }
    }

    /// Structural mutation: every block length off by one in either direction.
    #[test]
    fn parse_gcc_response_survives_block_lengths_off_by_one() {
        let blocks = [
            sc_net(1003, &[1004, 1005]),
            sc_security(1, 1, &[0x11; 32], &[0x22; 8]),
            sc_msgchannel(1008),
        ]
        .concat();
        let mut offsets = Vec::new();
        let mut pos = 0;
        while pos + 4 <= blocks.len() {
            offsets.push(pos);
            pos += u16::from_le_bytes([blocks[pos + 2], blocks[pos + 3]]) as usize;
        }
        for off in offsets {
            for delta in [-1i32, 1, 0x7FFF] {
                let mut mutated = blocks.clone();
                let len = i32::from(u16::from_le_bytes([mutated[off + 2], mutated[off + 3]]));
                let bad = (len + delta).clamp(0, 0xFFFF) as u16;
                mutated[off + 2..off + 4].copy_from_slice(&bad.to_le_bytes());
                let _ = parse_gcc_response(&mutated);
            }
        }
    }
    // ── The optional scale tail (MS-RDPBCGR 2.2.1.3.2) ────────────────────

    #[test]
    fn a_client_with_no_scale_sends_the_tail_at_100_percent() {
        // FreeRDP's reader (gcc.c:1308 in 3.32.2) warns, with a backtrace,
        // for every Client Core Data block that ends at
        // serverSelectedProtocol, since its own client and mstsc always send
        // the five optional fields. So they always go: the two physical
        // sizes at 0 (under 10 mm, ignored), landscape, and the scale pair
        // at 100 %, which is what a server assumes of a client that says
        // nothing (FreeRDP's own defaults, and gnome-remote-desktop's
        // sanitiser, read 0 and 100 alike).
        let plain = build_user_data(&ClientData::default());
        let core = block(&plain, 0xC001);
        assert_eq!(
            core.len(),
            212 + 18,
            "the tail is five fields: 4 + 4 + 2 + 4 + 4"
        );
        let tail = &core[212..];
        let u32_at =
            |i: usize| u32::from_le_bytes([tail[i], tail[i + 1], tail[i + 2], tail[i + 3]]);
        assert_eq!(u32_at(0), 0, "desktopPhysicalWidth: under 10mm, ignored");
        assert_eq!(u32_at(4), 0, "desktopPhysicalHeight: ignored");
        assert_eq!(
            u16::from_le_bytes([tail[8], tail[9]]),
            0,
            "ORIENTATION_LANDSCAPE"
        );
        assert_eq!(u32_at(10), 100, "desktopScaleFactor: 100 % says no scale");
        assert_eq!(u32_at(14), 100, "deviceScaleFactor: 100 % says no scale");
        let scaled_cd = ClientData {
            scale: DisplayScale::new(200, 100),
            ..Default::default()
        };
        let scaled = block(&build_user_data(&scaled_cd), 0xC001);
        assert_eq!(
            scaled.len(),
            core.len(),
            "a scale changes the tail's values, not the length"
        );
        assert_eq!(
            &scaled[..212],
            &core[..212],
            "and nothing before the tail moved"
        );
        assert_eq!(
            &scaled[220..222],
            &core[220..222],
            "nor the orientation between the physical size and the pair"
        );
    }

    /// SC-12 (docs/audit/2026-11-16-server-compatibility.md): a desktop
    /// asked for with a scale is asked for with its physical size, which
    /// xrdp draws its sign-in window by.
    #[test]
    fn the_scale_tail_carries_the_pair_and_the_size_it_means() {
        let cd = ClientData {
            scale: DisplayScale::new(150, 140),
            ..Default::default()
        };
        let core = block(&build_user_data(&cd), 0xC001);
        let tail = &core[core.len() - 18..];
        let u32_at =
            |i: usize| u32::from_le_bytes([tail[i], tail[i + 1], tail[i + 2], tail[i + 3]]);
        // 1280 x 720 at 150 %: 853.3 x 480 CSS pixels, 96 to the inch.
        assert_eq!(u32_at(0), 225, "desktopPhysicalWidth, in mm");
        assert_eq!(u32_at(4), 127, "desktopPhysicalHeight, in mm");
        assert_eq!(
            u16::from_le_bytes([tail[8], tail[9]]),
            0,
            "ORIENTATION_LANDSCAPE"
        );
        assert_eq!(u32_at(10), 150, "desktopScaleFactor");
        assert_eq!(u32_at(14), 140, "deviceScaleFactor");
    }

    /// The two physical sizes are read together or not at all (2.2.1.3.2),
    /// so a desktop with a side under 10 mm sends neither.
    #[test]
    fn a_physical_size_a_server_would_ignore_goes_as_two_zeros() {
        let cd = ClientData {
            width: 1280,
            height: 30,
            scale: DisplayScale::new(200, 100),
            ..Default::default()
        };
        let core = block(&build_user_data(&cd), 0xC001);
        let tail = &core[core.len() - 18..];
        assert_eq!(&tail[..8], &[0; 8], "3 mm tall: both declined");
        assert_eq!(&tail[10..14], &200u32.to_le_bytes(), "the scale still goes");
    }
}
