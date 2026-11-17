//! Device redirection's initialization, with no device to redirect
//! (MS-RDPEFS 1.3.1).
//!
//! This client redirects nothing: no drive, printer, port or smart card. It
//! runs the `rdpdr` channel's initialization all the same, in a session
//! that asked for sound, because a Windows server sets sound up only for a
//! client on whose `rdpdr` channel the initialization has run: without it
//! Windows Server 2025 sent no Server Audio Formats on `rdpsnd` and asked
//! for no audio dynamic channel, where it asked FreeRDP, which registers
//! `rdpdr` whenever sound is on ("rdpsnd requires rdpdr to be registered",
//! `client/common/cmdline.c`), for both (measured 2026-11-17, SC-19 of
//! docs/audit/2026-11-16-server-compatibility.md). MS-RDPEA says nothing of
//! it. gnome-remote-desktop and xrdp set sound up without it.
//!
//! The exchange (1.3.1), every message under the Shared Header (2.2.1.1):
//!
//! 1. Server Announce Request (2.2.2.2); the client answers at once with a
//!    Client Announce Reply (2.2.2.3) and a Client Name Request (2.2.2.4).
//! 2. Server Core Capability Request (2.2.2.7); the client answers with a
//!    Client Core Capability Response (2.2.2.8).
//! 3. Server Client ID Confirm (2.2.2.6).
//! 4. Server User Logged On (2.2.2.5), from a server that has it, after
//!    which the client sends its Client Device List Announce Request
//!    (2.2.2.9, 3.2.5.1.9), here of no device; to a server without it the
//!    list goes after the Client ID Confirm.
//!
//! The client's name is a fixed one: a browser does not know its
//! computer's, and none of the person's is sent.

use crate::core::lines::{log_per_message, PerMessage};

/// The static virtual channel's name (MS-RDPEFS 2.1).
pub const RDPDR: &str = "rdpdr";
/// Its options in Client Network Data (MS-RDPBCGR 2.2.1.3.4.1): initialized
/// and encrypted as RDP data is, as `rdpsnd`'s are, and not compressed.
pub const RDPDR_OPTIONS: u32 = 0xC000_0000;

/// The most a reassembled message of this channel may be. Its
/// initialization messages are under a hundred bytes; with no device
/// announced nothing longer is owed a reading.
pub const MAX_RDPDR_MESSAGE_LEN: usize = 4096;

const RDPDR_CTYP_CORE: u16 = 0x4472;
const PAKID_CORE_SERVER_ANNOUNCE: u16 = 0x496E;
const PAKID_CORE_CLIENTID_CONFIRM: u16 = 0x4343;
const PAKID_CORE_CLIENT_NAME: u16 = 0x434E;
const PAKID_CORE_DEVICELIST_ANNOUNCE: u16 = 0x4441;
const PAKID_CORE_SERVER_CAPABILITY: u16 = 0x5350;
const PAKID_CORE_CLIENT_CAPABILITY: u16 = 0x4350;
const PAKID_CORE_USER_LOGGEDON: u16 = 0x554C;

/// The protocol's major version, the only one (2.2.2.2).
const VERSION_MAJOR: u16 = 0x0001;
/// The minor version this client speaks: 12, the first at which the client
/// takes the server's ClientId (3.2.5.1.3) and so needs no random one.
const VERSION_MINOR: u16 = 0x000C;

const CAP_GENERAL_TYPE: u16 = 0x0001;
/// A General Capability Set of version 2 is 44 bytes, its header included
/// (2.2.2.7.1).
const GENERAL_CAPS_LEN: u16 = 44;
const GENERAL_CAPABILITY_VERSION_02: u32 = 0x0000_0002;
/// `ioCode1`'s fourteen bits that are "Unused, always set" (2.2.2.7.1); the
/// two security requests are not asked for.
const IO_CODE_1: u32 = 0x0000_3FFF;
/// `extendedPDU`: RDPDR_CLIENT_DISPLAY_NAME_PDU, "Unused, always set".
const RDPDR_CLIENT_DISPLAY_NAME_PDU: u32 = 0x0000_0002;
/// `extendedPDU`: "Allow the server to send a Server User Logged On packet".
const RDPDR_USER_LOGGEDON_PDU: u32 = 0x0000_0004;

/// The name this client gives for its computer (2.2.2.4), the same for
/// every session: the product's, never the person's machine's.
const CLIENT_NAME: &str = "remo";

/// The `rdpdr` channel's initialization, client side, for a client with no
/// device. One a session.
#[derive(Debug, Default)]
pub struct RdpdrHandler {
    /// Whether the server's General Capability Set allowed the Server User
    /// Logged On packet, after which the device list is sent; without it
    /// the list goes after the Server Client ID Confirm (3.2.5.1.9).
    server_says_logged_on: bool,
    /// The Client Announce Reply has gone, so a Client ID Confirm is the
    /// server's.
    announced: bool,
    /// The device list has been sent: once an initialization.
    listed: bool,
    lines: PerMessage,
}

impl RdpdrHandler {
    /// A handler before the server's first message.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Take one reassembled message of the channel and answer with the
    /// messages to send back, in order; none for a message that needs no
    /// answer or cannot be read, which is said and ends nothing.
    pub fn process(&mut self, message: &[u8]) -> Vec<Vec<u8>> {
        let replies = self.answer(message);
        self.lines.finish("rdpdr");
        replies
    }

    fn answer(&mut self, message: &[u8]) -> Vec<Vec<u8>> {
        let (Some(component), Some(packet_id)) = (u16_at(message, 0), u16_at(message, 2)) else {
            log_per_message!(
                self.lines,
                Debug,
                "short message",
                "[rdpdr] a message of {} bytes has no header, ignored",
                message.len()
            );
            return Vec::new();
        };
        if component != RDPDR_CTYP_CORE {
            log_per_message!(
                self.lines,
                Debug,
                "another component",
                "[rdpdr] a message for component 0x{component:04x} ignored: this client \
                 redirects no device"
            );
            return Vec::new();
        }
        match packet_id {
            PAKID_CORE_SERVER_ANNOUNCE => self.on_server_announce(message),
            PAKID_CORE_SERVER_CAPABILITY => self.on_server_capability(message),
            PAKID_CORE_CLIENTID_CONFIRM => {
                log::debug!("[rdpdr] the server confirmed the client id");
                // A server without the User Logged On packet is owed the
                // device list now (3.2.5.1.9).
                if self.announced && !self.server_says_logged_on {
                    self.device_list()
                } else {
                    Vec::new()
                }
            }
            PAKID_CORE_USER_LOGGEDON => {
                log::debug!("[rdpdr] the server says the user is logged on");
                self.device_list()
            }
            other => {
                log_per_message!(
                    self.lines,
                    Debug,
                    "unhandled packet",
                    "[rdpdr] packet 0x{other:04x} of {} bytes ignored: this client redirects \
                     no device",
                    message.len()
                );
                Vec::new()
            }
        }
    }

    /// Server Announce Request (2.2.2.2): answered at once with the Client
    /// Announce Reply and the Client Name Request (1.3.1, 3.2.5.1.3).
    fn on_server_announce(&mut self, message: &[u8]) -> Vec<Vec<u8>> {
        let (Some(major), Some(minor), Some(client_id)) =
            (u16_at(message, 4), u16_at(message, 6), u32_at(message, 8))
        else {
            log::warn!(
                "[rdpdr] a Server Announce Request of {} bytes is cut short, not answered",
                message.len()
            );
            return Vec::new();
        };
        // Under minor version 12 the client is to make a random ClientId
        // (3.2.5.1.3), and core has no source of one: such a server, older
        // than Windows XP's, is left unanswered, and sets no sound up.
        if major != VERSION_MAJOR || minor < VERSION_MINOR {
            log::warn!(
                "[rdpdr] the server speaks version {major}.{minor}, under the 1.{VERSION_MINOR} \
                 this client answers: device redirection is not initialized"
            );
            return Vec::new();
        }
        log::debug!("[rdpdr] Server Announce Request, version {major}.{minor}");
        // A new announce starts the initialization over, as a reconnect's.
        self.announced = true;
        self.listed = false;
        self.server_says_logged_on = false;

        let mut reply = header(PAKID_CORE_CLIENTID_CONFIRM);
        reply.extend_from_slice(&VERSION_MAJOR.to_le_bytes());
        reply.extend_from_slice(&VERSION_MINOR.to_le_bytes());
        reply.extend_from_slice(&client_id.to_le_bytes());

        // Client Name Request (2.2.2.4): Unicode, code page 0, the name's
        // bytes counted with its terminator.
        let name_bytes: Vec<u8> = CLIENT_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut name = header(PAKID_CORE_CLIENT_NAME);
        name.extend_from_slice(&1u32.to_le_bytes());
        name.extend_from_slice(&0u32.to_le_bytes());
        name.extend_from_slice(&u32::try_from(name_bytes.len()).unwrap_or(0).to_le_bytes());
        name.extend_from_slice(&name_bytes);
        vec![reply, name]
    }

    /// Server Core Capability Request (2.2.2.7): its General Capability Set
    /// read for the User Logged On packet, and answered with this client's
    /// one set (2.2.2.8).
    fn on_server_capability(&mut self, message: &[u8]) -> Vec<Vec<u8>> {
        self.server_says_logged_on = server_extended_pdu(message)
            .is_some_and(|extended| extended & RDPDR_USER_LOGGEDON_PDU != 0);
        log::debug!(
            "[rdpdr] Server Core Capability Request, user logged on packet: {}",
            self.server_says_logged_on
        );
        let mut reply = header(PAKID_CORE_CLIENT_CAPABILITY);
        reply.extend_from_slice(&1u16.to_le_bytes()); // numCapabilities
        reply.extend_from_slice(&0u16.to_le_bytes()); // Padding
        reply.extend_from_slice(&CAP_GENERAL_TYPE.to_le_bytes());
        reply.extend_from_slice(&GENERAL_CAPS_LEN.to_le_bytes());
        reply.extend_from_slice(&GENERAL_CAPABILITY_VERSION_02.to_le_bytes());
        reply.extend_from_slice(&0u32.to_le_bytes()); // osType, "MUST be ignored"
        reply.extend_from_slice(&0u32.to_le_bytes()); // osVersion, unused
        reply.extend_from_slice(&VERSION_MAJOR.to_le_bytes());
        reply.extend_from_slice(&VERSION_MINOR.to_le_bytes());
        reply.extend_from_slice(&IO_CODE_1.to_le_bytes());
        reply.extend_from_slice(&0u32.to_le_bytes()); // ioCode2, "MUST be set to 0"
        reply.extend_from_slice(
            &(RDPDR_CLIENT_DISPLAY_NAME_PDU | RDPDR_USER_LOGGEDON_PDU).to_le_bytes(),
        );
        reply.extend_from_slice(&0u32.to_le_bytes()); // extraFlags1
        reply.extend_from_slice(&0u32.to_le_bytes()); // extraFlags2, "MUST be set to 0"
        reply.extend_from_slice(&0u32.to_le_bytes()); // SpecialTypeDeviceCap: none
        vec![reply]
    }

    /// The Client Device List Announce Request (2.2.2.9) of no device, once
    /// an initialization.
    fn device_list(&mut self) -> Vec<Vec<u8>> {
        if std::mem::replace(&mut self.listed, true) {
            return Vec::new();
        }
        let mut list = header(PAKID_CORE_DEVICELIST_ANNOUNCE);
        list.extend_from_slice(&0u32.to_le_bytes()); // DeviceCount
        vec![list]
    }
}

/// The Shared Header (2.2.1.1) of a core message.
fn header(packet_id: u16) -> Vec<u8> {
    let mut out = RDPDR_CTYP_CORE.to_le_bytes().to_vec();
    out.extend_from_slice(&packet_id.to_le_bytes());
    out
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// The `extendedPDU` of the General Capability Set in a Server Core
/// Capability Request (2.2.2.7, 2.2.2.7.1), or `None` when the request has
/// none that can be read. Each set is walked by its own CapabilityLength,
/// and the walk ends at one that does not fit what is left.
fn server_extended_pdu(message: &[u8]) -> Option<u32> {
    let count = u16_at(message, 4)?;
    let mut at = 8usize;
    for _ in 0..count {
        let kind = u16_at(message, at)?;
        let length = usize::from(u16_at(message, at.checked_add(2)?)?);
        // A set is at least its eight-byte header (2.2.1.2).
        if length < 8 || length > message.len().checked_sub(at)? {
            return None;
        }
        if kind == CAP_GENERAL_TYPE {
            // header (8), osType (4), osVersion (4), versions (4), ioCode1
            // (4), ioCode2 (4), then extendedPDU.
            return (length >= 32).then(|| u32_at(message, at + 28)).flatten();
        }
        at = at.checked_add(length)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// MS-RDPEFS 4.3, "Server Announce Request", 12 bytes.
    const SERVER_ANNOUNCE: [u8; 12] = [
        0x72, 0x44, 0x6e, 0x49, 0x01, 0x00, 0x0c, 0x00, 0x01, 0x00, 0x00, 0x00,
    ];
    /// MS-RDPEFS 4.4, "Client Announce Reply", 12 bytes.
    const CLIENT_ANNOUNCE: [u8; 12] = [
        0x72, 0x44, 0x43, 0x43, 0x01, 0x00, 0x0c, 0x00, 0x01, 0x00, 0x00, 0x00,
    ];
    /// MS-RDPEFS 4.6, "Server User Logged On", 4 bytes.
    const USER_LOGGED_ON: [u8; 4] = [0x72, 0x44, 0x4c, 0x55];
    /// MS-RDPEFS 4.7's shape, "Server Client ID Confirm": 4.4's bytes, sent
    /// by the server.
    const CLIENT_ID_CONFIRM: [u8; 12] = CLIENT_ANNOUNCE;
    /// MS-RDPEFS 4.8, "Server Core Capability Request", 84 bytes: a General
    /// Capability Set with extendedPDU 7, then four device sets.
    const SERVER_CAPABILITY: [u8; 84] = [
        0x72, 0x44, 0x50, 0x53, 0x05, 0x00, 0x00, 0x00, 0x01, 0x00, 0x2c, 0x00, 0x02, 0x00, 0x00,
        0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x0c, 0x00, 0xff, 0xff,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x00, 0x08, 0x00, 0x01, 0x00, 0x00, 0x00,
        0x03, 0x00, 0x08, 0x00, 0x01, 0x00, 0x00, 0x00, 0x04, 0x00, 0x08, 0x00, 0x02, 0x00, 0x00,
        0x00, 0x05, 0x00, 0x08, 0x00, 0x01, 0x00, 0x00, 0x00,
    ];

    #[test]
    fn the_announce_is_answered_with_the_reply_and_the_clients_name() {
        let mut rdpdr = RdpdrHandler::new();
        let replies = rdpdr.process(&SERVER_ANNOUNCE);
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0], CLIENT_ANNOUNCE, "the specification's own reply");
        // 4.5's layout with this client's name: Unicode, code page 0, ten
        // bytes of name with its terminator.
        let mut name = vec![0x72, 0x44, 0x4e, 0x43, 1, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 0];
        name.extend_from_slice(&[b'r', 0, b'e', 0, b'm', 0, b'o', 0, 0, 0]);
        assert_eq!(replies[1], name);
        // The server's ClientId is taken as it came.
        let mut other = SERVER_ANNOUNCE;
        other[8..].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        other[6] = 0x0d;
        let replies = RdpdrHandler::new().process(&other);
        assert_eq!(&replies[0][8..], &0xDEAD_BEEFu32.to_le_bytes());
        assert_eq!(&replies[0][6..8], &[0x0c, 0x00], "this client's own minor");
    }

    #[test]
    fn the_capability_request_is_answered_with_one_general_set() {
        let mut rdpdr = RdpdrHandler::new();
        let replies = rdpdr.process(&SERVER_CAPABILITY);
        assert_eq!(replies.len(), 1);
        let reply = &replies[0];
        assert_eq!(reply.len(), 8 + 44);
        assert_eq!(&reply[..8], &[0x72, 0x44, 0x50, 0x43, 1, 0, 0, 0]);
        // The set as 4.9 lays it out: type 1, 44 bytes, version 2, the OS
        // fields zero, protocol 1.12, the always-set I/O bits and no
        // security requests, the display name and logged-on packets, and
        // no special device.
        assert_eq!(&reply[8..16], &[1, 0, 44, 0, 2, 0, 0, 0]);
        assert_eq!(&reply[16..24], &[0; 8]);
        assert_eq!(&reply[24..28], &[1, 0, 0x0c, 0]);
        assert_eq!(&reply[28..36], &[0xff, 0x3f, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&reply[36..40], &[6, 0, 0, 0]);
        assert_eq!(&reply[40..], &[0; 12]);
    }

    #[test]
    fn the_device_list_of_no_device_follows_the_user_logged_on_once() {
        let mut rdpdr = RdpdrHandler::new();
        rdpdr.process(&SERVER_ANNOUNCE);
        rdpdr.process(&SERVER_CAPABILITY);
        assert!(
            rdpdr.process(&CLIENT_ID_CONFIRM).is_empty(),
            "the server has the logged-on packet: the list waits for it"
        );
        assert_eq!(
            rdpdr.process(&USER_LOGGED_ON),
            [vec![0x72, 0x44, 0x41, 0x44, 0, 0, 0, 0]]
        );
        assert!(rdpdr.process(&USER_LOGGED_ON).is_empty(), "once");
        // A new announce is a new initialization, its list owed again.
        rdpdr.process(&SERVER_ANNOUNCE);
        rdpdr.process(&SERVER_CAPABILITY);
        assert_eq!(rdpdr.process(&USER_LOGGED_ON).len(), 1);
    }

    #[test]
    fn a_server_without_the_logged_on_packet_gets_the_list_at_its_confirm() {
        let mut rdpdr = RdpdrHandler::new();
        rdpdr.process(&SERVER_ANNOUNCE);
        let mut capability = SERVER_CAPABILITY;
        capability[36] = 0x03; // extendedPDU without RDPDR_USER_LOGGEDON_PDU
        rdpdr.process(&capability);
        assert_eq!(rdpdr.process(&CLIENT_ID_CONFIRM).len(), 1);
        assert!(rdpdr.process(&CLIENT_ID_CONFIRM).is_empty());
        // A confirm with no announce before it is owed nothing.
        assert!(RdpdrHandler::new().process(&CLIENT_ID_CONFIRM).is_empty());
    }

    #[test]
    fn what_cannot_be_read_or_is_not_this_clients_is_answered_with_nothing() {
        crate::test_log::install();
        let mut rdpdr = RdpdrHandler::new();
        for message in [
            &[][..],
            &[0x72, 0x44, 0x6e][..],
            // The printing component, and a device I/O request.
            &[0x52, 0x50, 0x43, 0x50, 0, 0, 0, 0][..],
            &[0x72, 0x44, 0x52, 0x49, 0, 0, 0, 0][..],
            // An announce cut short, and one of a version under 12.
            &SERVER_ANNOUNCE[..10],
            &[0x72, 0x44, 0x6e, 0x49, 0x01, 0x00, 0x05, 0x00, 1, 0, 0, 0][..],
        ] {
            assert!(rdpdr.process(message).is_empty(), "{message:02x?}");
        }
        let warned: Vec<_> = crate::test_log::records()
            .into_iter()
            .filter(|(level, line)| *level == log::Level::Warn && line.starts_with("[rdpdr]"))
            .collect();
        assert_eq!(warned.len(), 2, "{warned:?}");
        // A capability request whose sets do not fit is still answered,
        // with no logged-on packet taken from it.
        let cut = &SERVER_CAPABILITY[..20];
        let mut rdpdr = RdpdrHandler::new();
        assert_eq!(rdpdr.process(cut).len(), 1);
        assert!(!rdpdr.server_says_logged_on);
    }

    proptest! {
        /// Arbitrary bytes are answered with at most two short messages and
        /// never a panic, whatever came before.
        #[test]
        fn any_message_is_answered_within_bounds(
            messages in proptest::collection::vec(
                proptest::collection::vec(any::<u8>(), 0..96), 0..8),
            core in any::<bool>(),
        ) {
            let mut rdpdr = RdpdrHandler::new();
            for mut message in messages {
                if core && message.len() >= 2 {
                    message[..2].copy_from_slice(&RDPDR_CTYP_CORE.to_le_bytes());
                }
                let replies = rdpdr.process(&message);
                prop_assert!(replies.len() <= 2);
                prop_assert!(replies.iter().all(|r| r.len() <= 64));
            }
        }
    }
}
