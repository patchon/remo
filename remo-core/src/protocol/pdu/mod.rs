//! Share-level PDUs: the headers every post-connection PDU carries, and the
//! ones the connection sequence finishes with.
//!
//! Above MCS, RDP wraps its PDUs in a Share Control Header
//! (MS-RDPBCGR 2.2.8.1.1.1.1) and, for the Data PDU type, a Share Data Header
//! (2.2.8.1.1.1.2) inside it. The `PDUTYPE_*` constants name the outer type
//! and the `PDUTYPE2_*` constants the inner one. [`caps`] holds the capability
//! sets exchanged during activation and [`input`] the input events sent back.

pub mod caps;
pub mod error_info;
pub mod fastpath_input;
pub mod input;

use crate::core::io::*;
use crate::core::lines::{log_per_message, PerMessage};
use crate::error::RdpError;

// The `pduType` field of the Share Control Header (MS-RDPBCGR 2.2.8.1.1.1.1).
// Only the low nibble is the type; the high nibble is the protocol version,
// which `ShareControlHeader::parse` masks off and `build` puts back.

/// Server Demand Active PDU (2.2.1.13.1): the server states its capabilities
/// and opens the activation sequence.
pub const PDUTYPE_DEMANDACTIVEPDU: u16 = 0x1;
/// Client Confirm Active PDU (2.2.1.13.2): the client's answer, carrying its
/// own capability sets.
pub const PDUTYPE_CONFIRMACTIVEPDU: u16 = 0x3;
/// Deactivate All PDU (2.2.3.1): the server drops the share. Either the
/// session is ending or a deactivation-reactivation sequence (1.3.1.3) is
/// about to re-run activation with new settings.
pub(crate) const PDUTYPE_DEACTIVATEALLPDU: u16 = 0x6;
/// Data PDU (2.2.8.1.1.1.1): the general carrier, whose Share Data Header
/// names the real type in its `pduType2` field.
pub const PDUTYPE_DATAPDU: u16 = 0x7;
/// Server Redirection PDU (2.2.13.1) arriving after activation, as opposed to
/// the enhanced form that comes wrapped in a security header before it.
pub const PDUTYPE_SERVER_REDIR_PKT: u16 = 0xA;

// The `pduType2` field of the Share Data Header (MS-RDPBCGR 2.2.8.1.1.1.2),
// which says what a PDUTYPE_DATAPDU really is.

/// Slow-path Update PDU (2.2.9.1.1): a display update, whose own
/// `updateType` says which. The fast-path form is far more common.
pub(crate) const PDUTYPE2_UPDATE: u8 = 0x02;
/// Control PDU (2.2.1.15.1): the cooperate / request-control / granted-control
/// exchange of the activation sequence.
pub const PDUTYPE2_CONTROL: u8 = 0x14;
/// Synchronize PDU (2.2.1.14), sent by both sides during activation.
pub const PDUTYPE2_SYNCHRONIZE: u8 = 0x1F;
/// Client Input Event PDU (2.2.8.1.1.3): the slow-path carrier for the
/// keyboard and mouse events built in [`input`].
pub const PDUTYPE2_INPUT: u8 = 0x1C;
/// Server Font Map PDU (2.2.1.22), the last PDU of the connection sequence:
/// receiving it is what makes a session ready.
pub const PDUTYPE2_FONTMAP: u8 = 0x28;
/// Client Font List PDU (2.2.1.18), which the client sends to ask for the
/// Font Map that ends activation.
pub const PDUTYPE2_FONTLIST: u8 = 0x27;
/// Suppress Output PDU (2.2.11.3.1): tells the server whether to send display
/// updates at all. A suppress→allow pair is also how this client asks an H.264
/// stream for a fresh keyframe.
pub const PDUTYPE2_SUPPRESS_OUTPUT: u8 = 0x23;

/// Set Error Info PDU (2.2.5.1.1): the server says why it is about to end
/// the connection, or ERRINFO_NONE. The client asks for it with
/// SUPPORT_ERRINFO_PDU in Client Core Data's earlyCapabilityFlags.
pub(crate) const PDUTYPE2_SET_ERROR_INFO_PDU: u8 = 0x2F;
/// Server Status Info PDU (2.2.5.2): what the server is doing while it
/// readies the destination, sent only to a client whose Client Core Data
/// set RNS_UD_CS_SUPPORT_STATUSINFO_PDU (2.2.1.3.2).
pub const PDUTYPE2_STATUS_INFO_PDU: u8 = 0x36;
/// Server Save Session Info PDU (2.2.10.1): the logon happened, with what
/// the client asked for in Client Info's flags, or failed.
pub const PDUTYPE2_SAVE_SESSION_INFO: u8 = 0x26;

/// The `statusCode` of a Status Info PDU (2.2.5.2) whose Share Data Header
/// ends at `pos`: `None` when its 4 bytes are not there.
pub(crate) fn status_info_code(pdu: &[u8], pos: usize) -> Option<u32> {
    let b = pdu.get(pos..pos.checked_add(4)?)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// What a Save Session Info PDU says (2.2.10.1.1), as far as a client that
/// keeps no names needs it: that the logon happened, or how it failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionInfo {
    /// INFOTYPE_LOGON (0), INFOTYPE_LOGON_LONG (1), INFOTYPE_LOGON_PLAINNOTIFY
    /// (2), or INFOTYPE_LOGON_EXTENDED_INFO (3) without a Logon Errors Info.
    /// The user name and domain a Logon Info carries are not read.
    LoggedOn,
    /// INFOTYPE_LOGON_EXTENDED_INFO with LOGON_EX_LOGONERRORS: the Logon
    /// Errors Info's `ErrorNotificationType` and `ErrorNotificationData`
    /// (2.2.10.1.1.4.1.1).
    LogonErrors {
        /// `ErrorNotificationType`.
        kind: u32,
        /// `ErrorNotificationData`.
        data: u32,
    },
}

/// Logon Info Extended's `FieldsPresent` flags (2.2.10.1.1.4).
const LOGON_EX_AUTORECONNECTCOOKIE: u32 = 0x0000_0001;
const LOGON_EX_LOGONERRORS: u32 = 0x0000_0002;

/// LOGON_MSG_SESSION_CONTINUE (MS-RDPBCGR 2.2.10.1.1.4.1.1,
/// `ErrorNotificationType`): the logon goes on, which a Windows server says
/// at every sign-in (with LOGON_WARNING or LOGON_FAILED_OTHER as its data;
/// seen from Windows 10, Server 2019 and Server 2025 on 2026-11-16).
const LOGON_MSG_SESSION_CONTINUE: u32 = 0xFFFF_FFFE;

/// Whether a Logon Errors Info of this `ErrorNotificationType` says the
/// logon failed or needs the person: every type but
/// [`LOGON_MSG_SESSION_CONTINUE`], which is a notice.
pub(crate) fn logon_needs_attention(kind: u32) -> bool {
    kind != LOGON_MSG_SESSION_CONTINUE
}

/// Reads a Save Session Info PDU's data (2.2.10.1.1) from `pos`, where its
/// Share Data Header ended: `None` for an `infoType` the spec does not
/// name or a structure cut short. A Logon Info Extended's fields come in
/// the spec's order, each a Logon Info Field (2.2.10.1.1.4.1): `cbFieldData`
/// then that many bytes, so a cookie is stepped over by its length and the
/// errors read where they are.
pub(crate) fn save_session_info(pdu: &[u8], pos: usize) -> Option<SessionInfo> {
    let u32_at = |at: usize| -> Option<u32> {
        let b = pdu.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let u16_at = |at: usize| -> Option<u16> {
        let b = pdu.get(at..at.checked_add(2)?)?;
        Some(u16::from_le_bytes([b[0], b[1]]))
    };
    match u32_at(pos)? {
        // INFOTYPE_LOGON, INFOTYPE_LOGON_LONG, INFOTYPE_LOGON_PLAINNOTIFY.
        0..=2 => Some(SessionInfo::LoggedOn),
        3 => {
            let at = pos.checked_add(4)?;
            let _length = u16_at(at)?;
            let fields_present = u32_at(at.checked_add(2)?)?;
            let mut field = at.checked_add(6)?;
            if fields_present & LOGON_EX_AUTORECONNECTCOOKIE != 0 {
                let cb = u32_at(field)? as usize;
                field = field.checked_add(4)?.checked_add(cb)?;
                // The cookie's bytes have to be there, read or not.
                if field > pdu.len() {
                    return None;
                }
            }
            if fields_present & LOGON_EX_LOGONERRORS != 0 {
                let cb = u32_at(field)?;
                if cb < 8 {
                    return None;
                }
                let kind = u32_at(field.checked_add(4)?)?;
                let data = u32_at(field.checked_add(8)?)?;
                return Some(SessionInfo::LogonErrors { kind, data });
            }
            Some(SessionInfo::LoggedOn)
        }
        _ => None,
    }
}

/// The `errorInfo` of a Set Error Info PDU (MS-RDPBCGR 2.2.5.1.1), `pos`
/// just past its Share Data Header; `None` when the PDU is too short.
fn set_error_info(data: &[u8], pos: usize) -> Option<u32> {
    let bytes = data.get(pos..pos.checked_add(4)?)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// A Set Error Info PDU (MS-RDPBCGR 2.2.5.1.1) whose Share Data Header
/// ends at `pos`, wherever it arrives, before the Demand Active, during
/// activation or in the session: its one line, through `lines`, its
/// message's count of each kind, and its code kept in `last` unless it is
/// ERRINFO_NONE, the server's reason for the disconnect it sends just after
/// (COR-006, D-11; R1-61). One too short for its code says nothing and
/// keeps nothing.
pub(crate) fn keep_error_info(
    data: &[u8],
    pos: usize,
    last: &mut Option<error_info::ErrorInfo>,
    lines: &mut PerMessage,
) {
    if let Some(code) = set_error_info(data, pos) {
        log_set_error_info(code, lines);
        if code != 0 {
            *last = Some(error_info::ErrorInfo(code));
        }
    }
}

/// The one log line for a Set Error Info PDU, wherever it arrives, written
/// while `lines` admits its kind (one indication may carry thousands;
/// R3-03). The session reads on after it (the disconnect, if one follows,
/// ends it), so it is no `error`: ERRINFO_NONE (0) at `debug`, any other
/// code a `warn` naming it.
fn log_set_error_info(error_info: u32, lines: &mut PerMessage) {
    // The specification's meaning after the code, for a code it lists.
    let info = error_info::ErrorInfo(error_info);
    let meaning = info.name().map(|_| format!(": {info}")).unwrap_or_default();
    if error_info == 0 {
        log_per_message!(
            lines,
            Debug,
            "ERRINFO_NONE",
            "[client] Set Error Info PDU: errorInfo=0x{error_info:08x}{meaning}"
        );
    } else {
        log_per_message!(
            lines,
            Warn,
            "Set Error Info",
            "[client] Set Error Info PDU: errorInfo=0x{error_info:08x}{meaning}"
        );
    }
}

/// The server channel id (MS-RDPBCGR 2.2.1.13.2.1 originatorId, 2.2.1.14.1
/// targetUser): the MCS channel of the server's own user, fixed at 1002.
const SERVER_CHANNEL_ID: u16 = 0x03EA;

/// CTRLACTION_REQUEST_CONTROL and CTRLACTION_COOPERATE, the two `action`s a
/// client sends in a Control PDU (MS-RDPBCGR 2.2.1.15.1, 2.2.1.16.1).
pub(crate) const CTRLACTION_REQUEST_CONTROL: u16 = 0x0001;
/// See [`CTRLACTION_REQUEST_CONTROL`].
pub(crate) const CTRLACTION_COOPERATE: u16 = 0x0004;

/// The body of a Confirm Active PDU after its Share Control Header
/// (MS-RDPBCGR 2.2.1.13.2.1): shareId, originatorId, the "RDP" source
/// descriptor, then `num_caps` capability sets `caps`.
///
/// # Errors
///
/// [`RdpError::Protocol`] when lengthCombinedCapabilities, a UINT16 counting
/// numberCapabilities, pad2Octets and the sets, cannot describe `caps`.
pub(crate) fn build_confirm_active(
    share_id: u32,
    caps: &[u8],
    num_caps: u16,
) -> Result<Vec<u8>, RdpError> {
    let combined = u16::try_from(4 + caps.len()).map_err(|_| {
        RdpError::Protocol(format!(
            "combined capabilities of {} bytes are past the length field",
            4 + caps.len()
        ))
    })?;
    let mut body = Vec::with_capacity(16 + caps.len());
    write_u32_le(&mut body, share_id);
    write_u16_le(&mut body, SERVER_CHANNEL_ID); // originatorId
    write_u16_le(&mut body, 4); // lengthSourceDescriptor
    write_u16_le(&mut body, combined); // lengthCombinedCapabilities
    body.extend_from_slice(b"RDP\0"); // sourceDescriptor
    write_u16_le(&mut body, num_caps);
    write_u16_le(&mut body, 0); // pad2Octets
    body.extend_from_slice(caps);
    Ok(body)
}

/// The body of a Synchronize PDU (MS-RDPBCGR 2.2.1.14.1): SYNCMSGTYPE_SYNC
/// to the server channel.
pub(crate) fn build_synchronize() -> Vec<u8> {
    let mut body = Vec::with_capacity(4);
    write_u16_le(&mut body, 0x0001); // messageType: SYNCMSGTYPE_SYNC
    write_u16_le(&mut body, SERVER_CHANNEL_ID); // targetUser
    body
}

/// The body of a Control PDU (MS-RDPBCGR 2.2.1.15.1, 2.2.1.16.1): `action`,
/// with grantId and controlId zero, as the client sends them.
pub(crate) fn build_control(action: u16) -> Vec<u8> {
    let mut body = Vec::with_capacity(8);
    write_u16_le(&mut body, action);
    write_u16_le(&mut body, 0); // grantId
    write_u32_le(&mut body, 0); // controlId
    body
}

/// The body of a Font List PDU (MS-RDPBCGR 2.2.1.18.1): no fonts, in one
/// list (FONTLIST_FIRST | FONTLIST_LAST), entrySize 50 as the section asks.
pub(crate) fn build_font_list() -> Vec<u8> {
    let mut body = Vec::with_capacity(8);
    write_u16_le(&mut body, 0); // numberFonts
    write_u16_le(&mut body, 0); // totalNumFonts
    write_u16_le(&mut body, 0x0003); // listFlags
    write_u16_le(&mut body, 0x0032); // entrySize
    body
}

/// PACKET_COMPRESSED in a Share Data Header's `compressedType` or a
/// fast-path update's `compressionFlags` (MS-RDPBCGR 2.2.8.1.1.1.2,
/// 2.2.9.1.2.1): the body is bulk-compressed. This client sets no
/// INFO_COMPRESSION in Client Info, so it offers none and reads none.
pub(crate) const PACKET_COMPRESSED: u8 = 0x20;

/// The `updateType` of a slow-path Update PDU that carries bitmap rectangles
/// (MS-RDPBCGR 2.2.9.1.1.3.1.2). The one a desktop's session acts on.
pub const UPDATETYPE_BITMAP: u16 = 0x0001;
/// Of one that carries drawing orders (2.2.9.1.1.3.1), read by a session
/// with one program alone (MS-RDPERP 2.2.1.3).
pub(crate) const UPDATETYPE_ORDERS: u16 = 0x0000;

/// The Share Control Header (MS-RDPBCGR 2.2.8.1.1.1.1) that precedes every
/// slow-path PDU above MCS.
pub struct ShareControlHeader {
    /// `totalLength`: the header plus its payload, in bytes. A `UINT16`, so a
    /// PDU larger than 64 KiB cannot be described at all — see
    /// [`build`](Self::build) for what this crate does about that.
    pub total_length: u16,
    /// `pduType` with the protocol-version nibble already masked off, so it
    /// compares directly against the `PDUTYPE_*` constants.
    pub pdu_type: u16,
    /// `pduSource`: the MCS user channel id of the sender. The client's own is
    /// the one MCS Attach User handed it.
    pub pdu_source: u16,
}

/// The Share Data Header (MS-RDPBCGR 2.2.8.1.1.1.2), inside a
/// [`PDUTYPE_DATAPDU`] and before its body.
pub struct ShareDataHeader {
    /// `shareId`: the identifier the server handed out in its Demand Active
    /// PDU. Everything the client sends afterwards has to echo it.
    pub share_id: u32,
    /// `uncompressedLength`: the payload plus the four trailing header bytes,
    /// in bytes. Another `UINT16`.
    pub uncompressed_length: u16,
    /// `pduType2`: which Data PDU this is, one of the `PDUTYPE2_*` constants.
    pub pdu_type2: u8,
    /// `compressedType`: the bulk compression the body uses, distinct from
    /// the RLE inside a bitmap update. Whether a server may compress is
    /// INFO_COMPRESSION in Client Info (MS-RDPBCGR 3.1.8), which this client
    /// does not set, so [`parse`](Self::parse) refuses a header with
    /// PACKET_COMPRESSED and what is left is a type with no body compressed.
    pub compressed_type: u8,
    /// `compressedLength`: the body's length when compressed.
    pub compressed_length: u16,
}

impl ShareControlHeader {
    /// Read a header from `data` at `*pos`, advancing `pos` past it.
    ///
    /// The version nibble is stripped from `pduType`, so the result compares
    /// directly against the `PDUTYPE_*` constants.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] when fewer than six bytes remain. `pos` is left
    /// where it was in that case, so a caller can try another parse at the
    /// same offset.
    pub fn parse(data: &[u8], pos: &mut usize) -> Result<Self, RdpError> {
        if *pos + 6 > data.len() {
            return Err(RdpError::Protocol("ShareControlHeader too short".into()));
        }
        Ok(ShareControlHeader {
            total_length: read_u16_le(data, pos),
            pdu_type: read_u16_le(data, pos) & 0x0F,
            pdu_source: read_u16_le(data, pos),
        })
    }

    /// The share control header for a PDU of `payload_len` bytes.
    ///
    /// totalLength (MS-RDPBCGR 2.2.8.1.1.1.1) is a UINT16 covering the header
    /// and the payload. Outside the tests this client builds two kinds of PDU
    /// through it, both from its own fields: the Data PDUs of
    /// `build_data_pdu`, whose bodies are a few dozen bytes, and the Confirm
    /// Active of `send_activation`, the largest at 497 bytes -- 24 plus the
    /// 473-byte capability list `build_all_capabilities` returns for any
    /// desktop size and keyboard layout.
    ///
    /// A payload past 64 KiB cannot be described: the length saturates, and
    /// what keeps such a PDU from the server is `Tpkt::send`, which refuses a
    /// frame its own 16-bit length cannot describe (RFC 1006 2.3), and any
    /// PDU this header could not is larger than that.
    pub fn build(pdu_type: u16, pdu_source: u16, payload_len: usize) -> Vec<u8> {
        let mut buf = Vec::new();
        write_u16_le(&mut buf, u16::try_from(payload_len + 6).unwrap_or(u16::MAX));
        write_u16_le(&mut buf, pdu_type | 0x10);
        write_u16_le(&mut buf, pdu_source);
        buf
    }
}

impl ShareDataHeader {
    /// Read a header from `data` at `*pos`, advancing `pos` past its twelve
    /// bytes.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] when fewer than twelve bytes remain, or when
    /// `compressedType` has PACKET_COMPRESSED, a body this client cannot
    /// read since it offers no compression; `pos` is left untouched.
    pub fn parse(data: &[u8], pos: &mut usize) -> Result<Self, RdpError> {
        if *pos + 12 > data.len() {
            return Err(RdpError::Protocol("ShareDataHeader too short".into()));
        }
        if data[*pos + 9] & PACKET_COMPRESSED != 0 {
            return Err(RdpError::Protocol(format!(
                "ShareDataHeader compressedType 0x{:02x}: a compressed body, and this client offers no compression",
                data[*pos + 9]
            )));
        }
        let share_id = read_u32_le(data, pos);
        let _pad = read_u8(data, pos);
        // streamId, the priority class: nothing here depends on it.
        let _stream_id = read_u8(data, pos);
        let uncompressed_length = read_u16_le(data, pos);
        let pdu_type2 = read_u8(data, pos);
        let compressed_type = read_u8(data, pos);
        let compressed_length = read_u16_le(data, pos);
        Ok(ShareDataHeader {
            share_id,
            uncompressed_length,
            pdu_type2,
            compressed_type,
            compressed_length,
        })
    }

    /// The share data header for a `pdu_type2` PDU of `payload_len` bytes on
    /// share `share_id`.
    ///
    /// Sends `streamId` = STREAM_LOW and no compression, which is all this
    /// client ever uses. `uncompressedLength` saturates at `u16::MAX` for the
    /// reason [`ShareControlHeader::build`] gives.
    pub fn build(share_id: u32, pdu_type2: u8, payload_len: usize) -> Vec<u8> {
        let mut buf = Vec::new();
        write_u32_le(&mut buf, share_id);
        write_u8(&mut buf, 0);
        write_u8(&mut buf, 1);
        // uncompressedLength (MS-RDPBCGR 2.2.8.1.1.1.2), a UINT16 like the
        // share control header's, and saturating for the same reason.
        write_u16_le(&mut buf, u16::try_from(payload_len + 4).unwrap_or(u16::MAX));
        write_u8(&mut buf, pdu_type2);
        write_u8(&mut buf, 0);
        write_u16_le(&mut buf, 0);
        buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn share_control_header_build_sets_the_version_bits_and_total_length() {
        let hdr = ShareControlHeader::build(PDUTYPE_DATAPDU, 1004, 10);
        // totalLength counts the 6-byte header (MS-RDPBCGR 2.2.8.1.1.1.1);
        // pduType is the low nibble with versionLow = TS_PROTOCOL_VERSION.
        assert_eq!(hdr, [16, 0, 0x17, 0x00, 0xEC, 0x03]);
    }

    /// CL-48 (inventory 2026-10-17): the activation PDUs' bodies, against
    /// the annotated client PDUs of MS-RDPBCGR 4.1.13 to 4.1.18.
    #[test]
    fn the_activation_bodies_are_the_annotated_bytes() {
        assert_eq!(build_synchronize(), [0x01, 0x00, 0xEA, 0x03]);
        assert_eq!(
            build_control(CTRLACTION_COOPERATE),
            [0x04, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            build_control(CTRLACTION_REQUEST_CONTROL),
            [0x01, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(build_font_list(), [0, 0, 0, 0, 0x03, 0x00, 0x32, 0x00]);
        assert_eq!(
            build_confirm_active(0x0001_03EA, &[0xAA; 10], 1).unwrap(),
            [
                &[0xEA, 0x03, 0x01, 0x00][..], // shareId
                &[0xEA, 0x03],                 // originatorId
                &[0x04, 0x00],                 // lengthSourceDescriptor
                &[0x0E, 0x00],                 // lengthCombinedCapabilities: 2 + 2 + 10
                b"RDP\0",
                &[0x01, 0x00, 0x00, 0x00], // numberCapabilities, pad2Octets
                &[0xAA; 10],
            ]
            .concat()
        );
        assert!(build_confirm_active(1, &vec![0; 65_532], 1).is_err());
        assert!(build_confirm_active(1, &vec![0; 65_531], 1).is_ok());
    }

    /// CL-24 (inventory 2026-10-17): a body bulk-compressed
    /// (PACKET_COMPRESSED in compressedType, MS-RDPBCGR 2.2.8.1.1.1.2) is
    /// refused rather than read as plain: this client offers no compression.
    #[test]
    fn share_data_header_refuses_a_compressed_body() {
        let mut hdr = ShareDataHeader::build(0x1000_0001, PDUTYPE2_CONTROL, 8);
        assert!(ShareDataHeader::parse(&hdr, &mut 0).is_ok());
        hdr[9] = 0x21; // PACKET_COMPRESSED | PACKET_COMPR_TYPE_64K
        let mut pos = 0;
        assert!(matches!(
            ShareDataHeader::parse(&hdr, &mut pos),
            Err(RdpError::Protocol(_))
        ));
        assert_eq!(pos, 0);
        hdr[9] = 0x01; // a type without PACKET_COMPRESSED: the body is plain
        assert!(ShareDataHeader::parse(&hdr, &mut 0).is_ok());
    }

    #[test]
    fn share_control_header_parse_masks_the_version_bits() {
        let mut pos = 0;
        let hdr =
            ShareControlHeader::parse(&[0x20, 0x00, 0xF1, 0xFF, 0xEB, 0x03], &mut pos).unwrap();
        assert_eq!(pos, 6);
        assert_eq!(hdr.total_length, 0x20);
        assert_eq!(hdr.pdu_type, PDUTYPE_DEMANDACTIVEPDU);
        assert_eq!(hdr.pdu_source, 1003);
    }

    #[test]
    fn share_control_header_parse_starts_at_pos_and_rejects_short_input() {
        let data = [0xFF, 0xFF, 6, 0, 0x13, 0, 0xEC, 0x03];
        let mut pos = 2;
        let hdr = ShareControlHeader::parse(&data, &mut pos).unwrap();
        assert_eq!(
            (pos, hdr.pdu_type, hdr.pdu_source),
            (8, PDUTYPE_CONFIRMACTIVEPDU, 1004)
        );

        let mut pos = 3;
        assert!(matches!(
            ShareControlHeader::parse(&data, &mut pos),
            Err(RdpError::Protocol(m)) if m == "ShareControlHeader too short"
        ));
        assert_eq!(pos, 3, "pos is untouched on error");
        let mut pos = 0;
        assert!(ShareControlHeader::parse(&data[..5], &mut pos).is_err());
    }

    #[test]
    fn share_data_header_build_uses_stream_low_and_no_compression() {
        let hdr = ShareDataHeader::build(0x0001_0001, PDUTYPE2_INPUT, 20);
        // shareId, pad1, streamId = STREAM_LOW (1), uncompressedLength counts
        // the 4 trailing header bytes, pduType2, compression type and flags.
        assert_eq!(hdr, [1, 0, 1, 0, 0, 1, 24, 0, 0x1C, 0, 0, 0]);
    }

    #[test]
    fn share_data_header_parse_reads_every_field() {
        let data = [
            0x78, 0x56, 0x34, 0x12, 0xAA, 0x02, 0x10, 0x20, 0x28, 0x03, 0x40, 0x80,
        ];
        let mut pos = 0;
        let hdr = ShareDataHeader::parse(&data, &mut pos).unwrap();
        assert_eq!(pos, 12);
        assert_eq!(hdr.share_id, 0x1234_5678);
        assert_eq!(hdr.uncompressed_length, 0x2010);
        assert_eq!(hdr.pdu_type2, PDUTYPE2_FONTMAP);
        assert_eq!(hdr.compressed_type, 3);
        assert_eq!(hdr.compressed_length, 0x8040);

        let mut pos = 1;
        assert!(matches!(
            ShareDataHeader::parse(&data, &mut pos),
            Err(RdpError::Protocol(m)) if m == "ShareDataHeader too short"
        ));
        assert_eq!(pos, 1);
    }

    #[test]
    fn a_data_pdu_parses_as_control_then_data_header() {
        let body = [0xDE, 0xAD];
        let inner = [
            ShareDataHeader::build(7, PDUTYPE2_SYNCHRONIZE, body.len()),
            body.to_vec(),
        ]
        .concat();
        let pdu = [
            ShareControlHeader::build(PDUTYPE_DATAPDU, 1004, inner.len()),
            inner,
        ]
        .concat();
        assert_eq!(pdu.len(), 6 + 12 + 2);
        let mut pos = 0;
        let sch = ShareControlHeader::parse(&pdu, &mut pos).unwrap();
        assert_eq!(sch.total_length as usize, pdu.len());
        assert_eq!(sch.pdu_type, PDUTYPE_DATAPDU);
        let sdh = ShareDataHeader::parse(&pdu, &mut pos).unwrap();
        assert_eq!(sdh.share_id, 7);
        assert_eq!(sdh.pdu_type2, PDUTYPE2_SYNCHRONIZE);
        assert_eq!(sdh.uncompressed_length, 6);
        assert_eq!(&pdu[pos..], &body);
    }

    proptest! {
        #[test]
        fn share_control_header_round_trips(
            pdu_type in 0u16..16,
            pdu_source in any::<u16>(),
            payload_len in 0usize..0xFFF9,
        ) {
            let built = ShareControlHeader::build(pdu_type, pdu_source, payload_len);
            prop_assert_eq!(built.len(), 6);
            let mut pos = 0;
            let parsed = ShareControlHeader::parse(&built, &mut pos).unwrap();
            prop_assert_eq!(pos, 6);
            prop_assert_eq!(parsed.total_length as usize, payload_len + 6);
            prop_assert_eq!(parsed.pdu_type, pdu_type);
            prop_assert_eq!(parsed.pdu_source, pdu_source);
        }

        #[test]
        fn share_data_header_round_trips(
            share_id in any::<u32>(),
            pdu_type2 in any::<u8>(),
            payload_len in 0usize..0xFFFB,
        ) {
            let built = ShareDataHeader::build(share_id, pdu_type2, payload_len);
            prop_assert_eq!(built.len(), 12);
            let mut pos = 0;
            let parsed = ShareDataHeader::parse(&built, &mut pos).unwrap();
            prop_assert_eq!(pos, 12);
            prop_assert_eq!(parsed.share_id, share_id);
            prop_assert_eq!(built[5], 1, "streamId: STREAM_LOW");
            prop_assert_eq!(parsed.uncompressed_length as usize, payload_len + 4);
            prop_assert_eq!(parsed.pdu_type2, pdu_type2);
            prop_assert_eq!(parsed.compressed_type, 0);
            prop_assert_eq!(parsed.compressed_length, 0);
        }

        #[test]
        fn parsers_never_panic_and_only_fail_on_short_or_compressed_input(
            data in proptest::collection::vec(any::<u8>(), 0..32),
            pos in 0usize..40,
        ) {
            let mut p = pos;
            match ShareControlHeader::parse(&data, &mut p) {
                Ok(h) => {
                    prop_assert!(pos + 6 <= data.len());
                    prop_assert_eq!(p, pos + 6);
                    prop_assert!(h.pdu_type < 16);
                }
                Err(_) => {
                    prop_assert!(pos + 6 > data.len());
                    prop_assert_eq!(p, pos);
                }
            }
            let mut p = pos;
            match ShareDataHeader::parse(&data, &mut p) {
                Ok(_) => {
                    prop_assert!(pos + 12 <= data.len());
                    prop_assert_eq!(p, pos + 12);
                }
                Err(_) => {
                    // Short, or compressed (CL-24).
                    prop_assert!(
                        pos + 12 > data.len() || data[pos + 9] & PACKET_COMPRESSED != 0
                    );
                    prop_assert_eq!(p, pos);
                }
            }
        }
    }
}

/// The server's own word on its progress
/// (docs/design/2026-10-30-connect-progress.md): the Status Info PDU
/// (MS-RDPBCGR 2.2.5.2) and the Save Session Info PDU (2.2.10.1.1), read
/// from where their Share Data Header ends.
#[cfg(test)]
mod server_word_tests {
    use super::{
        save_session_info, status_info_code, SessionInfo, PDUTYPE2_SAVE_SESSION_INFO,
        PDUTYPE2_STATUS_INFO_PDU,
    };
    use proptest::prelude::*;

    #[test]
    fn the_constants_are_the_specs() {
        assert_eq!(PDUTYPE2_STATUS_INFO_PDU, 54);
        assert_eq!(PDUTYPE2_SAVE_SESSION_INFO, 38);
    }

    #[test]
    fn a_status_info_pdu_is_its_code_and_a_short_one_is_none() {
        // 2.2.5.2: the code follows the 18-byte Share Data Header, here
        // stood in for by `pos`.
        let mut pdu = vec![0u8; 18];
        pdu.extend_from_slice(&0x0000_0401u32.to_le_bytes());
        assert_eq!(status_info_code(&pdu, 18), Some(0x401));
        assert_eq!(status_info_code(&pdu[..21], 18), None);
        assert_eq!(status_info_code(&pdu, usize::MAX), None);
    }

    fn save_session(info_type: u32, data: &[u8]) -> Vec<u8> {
        let mut pdu = vec![0u8; 18];
        pdu.extend_from_slice(&info_type.to_le_bytes());
        pdu.extend_from_slice(data);
        pdu
    }

    #[test]
    fn a_logon_info_a_long_one_and_a_plain_notify_say_the_logon_happened() {
        // 2.2.10.1.1: infoType 0, 1 and 2; what follows is not read, since
        // nothing in it is needed and a Logon Info carries the user's name.
        let plain = save_session(2, &[0u8; 576]);
        assert_eq!(save_session_info(&plain, 18), Some(SessionInfo::LoggedOn));
        assert_eq!(
            save_session_info(&save_session(0, &[7u8; 572]), 18),
            Some(SessionInfo::LoggedOn)
        );
        assert_eq!(
            save_session_info(&save_session(1, &[7u8; 40]), 18),
            Some(SessionInfo::LoggedOn)
        );
    }

    /// 2.2.10.1.1.4: Length, FieldsPresent, the fields in the spec's order,
    /// each cbFieldData then its bytes (2.2.10.1.1.4.1), then 570 bytes of
    /// padding.
    fn extended(fields_present: u32, fields: &[&[u8]]) -> Vec<u8> {
        let mut body = Vec::new();
        for f in fields {
            body.extend_from_slice(&(f.len() as u32).to_le_bytes());
            body.extend_from_slice(f);
        }
        let mut info = Vec::new();
        info.extend_from_slice(&((6 + body.len()) as u16).to_le_bytes());
        info.extend_from_slice(&fields_present.to_le_bytes());
        info.extend_from_slice(&body);
        info.extend_from_slice(&[0u8; 570]);
        save_session(3, &info)
    }

    #[test]
    fn a_logon_info_extended_says_the_logon_happened_unless_it_carries_errors() {
        let cookie = [0x1cu8; 28];
        assert_eq!(
            save_session_info(&extended(0, &[]), 18),
            Some(SessionInfo::LoggedOn)
        );
        assert_eq!(
            save_session_info(&extended(1, &[&cookie]), 18),
            Some(SessionInfo::LoggedOn),
            "a cookie alone"
        );
        // 2.2.10.1.1.4.1.1: ERROR_CODE_ACCESS_DENIED with LOGON_FAILED_BAD_PASSWORD.
        let mut errors = Vec::new();
        errors.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        errors.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(
            save_session_info(&extended(2, &[&errors]), 18),
            Some(SessionInfo::LogonErrors {
                kind: 0xFFFF_FFFF,
                data: 0
            })
        );
        assert_eq!(
            save_session_info(&extended(3, &[&cookie, &errors]), 18),
            Some(SessionInfo::LogonErrors {
                kind: 0xFFFF_FFFF,
                data: 0
            }),
            "the cookie stepped over by its length"
        );
        let mut session_continue = Vec::new();
        session_continue.extend_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
        session_continue.extend_from_slice(&5u32.to_le_bytes());
        assert_eq!(
            save_session_info(&extended(2, &[&session_continue]), 18),
            Some(SessionInfo::LogonErrors {
                kind: 0xFFFF_FFFE,
                data: 5
            })
        );
    }

    #[test]
    fn a_cookie_ending_exactly_at_the_pdus_end_is_read_and_one_byte_past_is_not() {
        // cargo-mutants (2026-10-30): the cookie's bound read as `>=` lived.
        let with_cookie = |cb: u32| {
            let mut pdu = save_session(3, &[]);
            pdu.extend_from_slice(&14u16.to_le_bytes());
            pdu.extend_from_slice(&1u32.to_le_bytes()); // LOGON_EX_AUTORECONNECTCOOKIE
            pdu.extend_from_slice(&cb.to_le_bytes());
            pdu.extend_from_slice(&[0xC0; 4]);
            pdu
        };
        assert_eq!(
            save_session_info(&with_cookie(4), 18),
            Some(SessionInfo::LoggedOn),
            "the cookie's four bytes are there"
        );
        assert_eq!(
            save_session_info(&with_cookie(5), 18),
            None,
            "one byte past the end"
        );
    }

    /// SC-7 of docs/audit/2026-11-16-server-compatibility.md: what every
    /// Windows sign-in sends is no error.
    #[test]
    fn a_session_that_continues_is_a_notice_and_every_other_logon_message_needs_attention() {
        assert!(!crate::protocol::pdu::logon_needs_attention(0xFFFF_FFFE));
        // LOGON_MSG_DISCONNECT_REFUSED to LOGON_MSG_SESSION_TERMINATE,
        // ERROR_CODE_ACCESS_DENIED, and an NTSTATUS.
        for kind in [
            0xFFFF_FFF9,
            0xFFFF_FFFA,
            0xFFFF_FFFB,
            0xFFFF_FFFC,
            0xFFFF_FFFD,
        ] {
            assert!(
                crate::protocol::pdu::logon_needs_attention(kind),
                "{kind:#010x}"
            );
        }
        assert!(crate::protocol::pdu::logon_needs_attention(0xFFFF_FFFF));
        assert!(crate::protocol::pdu::logon_needs_attention(0xC000_006D));
    }

    #[test]
    fn a_save_session_info_cut_short_or_of_an_unknown_type_is_none() {
        assert_eq!(
            save_session_info(&save_session(7, &[0u8; 576]), 18),
            None,
            "an infoType the spec does not name"
        );
        assert_eq!(save_session_info(&[0u8; 20], 18), None, "no infoType");
        let errors_short = extended(2, &[&[1u8, 2, 3]]);
        assert_eq!(
            save_session_info(&errors_short, 18),
            None,
            "an errors field under 8 bytes"
        );
        let mut cut = extended(2, &[&[0u8; 8]]);
        cut.truncate(18 + 4 + 6 + 4 + 4);
        assert_eq!(save_session_info(&cut, 18), None, "the data cut off");
        let mut cookie_runs_off = save_session(3, &[]);
        cookie_runs_off.extend_from_slice(&10u16.to_le_bytes());
        cookie_runs_off.extend_from_slice(&1u32.to_le_bytes());
        cookie_runs_off.extend_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
        assert_eq!(
            save_session_info(&cookie_runs_off, 18),
            None,
            "a cookie length past the end"
        );
    }

    proptest! {
        #[test]
        fn neither_reader_panics_on_arbitrary_bytes(
            bytes in proptest::collection::vec(any::<u8>(), 0..700),
            pos in 0usize..32,
        ) {
            let _ = status_info_code(&bytes, pos);
            let _ = save_session_info(&bytes, pos);
        }
    }
}
