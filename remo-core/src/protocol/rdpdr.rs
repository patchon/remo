//! Device redirection (MS-RDPEFS): its initialization (1.3.1), and the two
//! devices this client can have, a printer (`protocol::rdpepc`;
//! docs/design/2026-12-27-printing-to-this-computer.md) and a folder of this
//! computer's (`protocol::drive`;
//! docs/design/2026-12-28-a-folder-of-this-computers.md).
//!
//! A session that asked for sound alone redirects nothing: no drive,
//! printer, port or smart card. It runs the `rdpdr` channel's
//! initialization all the same, because a Windows server sets sound up only
//! for a client on whose `rdpdr` channel the initialization has run:
//! without it Windows Server 2025 sent no Server Audio Formats on `rdpsnd`
//! and asked for no audio dynamic channel, where it asked FreeRDP, which
//! registers `rdpdr` whenever sound is on ("rdpsnd requires rdpdr to be
//! registered", `client/common/cmdline.c`), for both (measured 2026-11-17,
//! SC-19 of docs/audit/2026-11-16-server-compatibility.md). MS-RDPEA says
//! nothing of it. gnome-remote-desktop and xrdp set sound up without it.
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
//!    (2.2.2.9, 3.2.5.1.9), of the devices there are by then; to a server without it the list goes after the
//!    Client ID Confirm.
//!
//! After it a device may be announced and removed at any time (3.2.5.1.9,
//! 2.2.3.2), and each Device I/O Request (2.2.1.4) is answered, since the
//! server waits for its completion.
//!
//! The client's name is a fixed one: a browser does not know its
//! computer's, and none of the person's is sent.

use crate::core::lines::{log_per_message, PerMessage};
use crate::protocol::drive::{Drive, DriveEntry, DriveEvent, DriveFailure, Said};
use crate::protocol::rdpepc::{JobFailure, Printer, PrinterEvent};

/// The static virtual channel's name (MS-RDPEFS 2.1).
pub const RDPDR: &str = "rdpdr";
/// Its options in Client Network Data (MS-RDPBCGR 2.2.1.3.4.1): initialized
/// and encrypted as RDP data is, as `rdpsnd`'s are, and not compressed.
pub const RDPDR_OPTIONS: u32 = 0xC000_0000;

/// The most a reassembled message of this channel may be with no device
/// shared. Its initialization messages are under a hundred bytes, and
/// nothing longer is owed a reading.
pub const MAX_RDPDR_MESSAGE_LEN: usize = 4096;
/// The same with one shared. Windows 10, 11 and Server 2016 to 2025
/// send a job 256 KiB a write, under 56 bytes of headers (measured
/// 2026-12-27), and a request for a file is its path at most; the
/// specification sets no limit.
pub const MAX_RDPDR_DEVICE_MESSAGE_LEN: usize = 1024 * 1024;

const RDPDR_CTYP_CORE: u16 = 0x4472;
const PAKID_CORE_SERVER_ANNOUNCE: u16 = 0x496E;
const PAKID_CORE_CLIENTID_CONFIRM: u16 = 0x4343;
const PAKID_CORE_CLIENT_NAME: u16 = 0x434E;
const PAKID_CORE_DEVICELIST_ANNOUNCE: u16 = 0x4441;
const PAKID_CORE_SERVER_CAPABILITY: u16 = 0x5350;
const PAKID_CORE_CLIENT_CAPABILITY: u16 = 0x4350;
const PAKID_CORE_USER_LOGGEDON: u16 = 0x554C;
const PAKID_CORE_DEVICE_REPLY: u16 = 0x6472;
const PAKID_CORE_DEVICE_IOREQUEST: u16 = 0x4952;
const PAKID_CORE_DEVICE_IOCOMPLETION: u16 = 0x4943;
const PAKID_CORE_DEVICELIST_REMOVE: u16 = 0x444D;

// NTSTATUS values, as MS-ERREF 2.3.1 has them.
pub(crate) const STATUS_SUCCESS: u32 = 0x0000_0000;
pub(crate) const STATUS_UNSUCCESSFUL: u32 = 0xC000_0001;
pub(crate) const STATUS_INVALID_HANDLE: u32 = 0xC000_0008;
pub(crate) const STATUS_NO_SUCH_DEVICE: u32 = 0xC000_000E;
pub(crate) const STATUS_NOT_SUPPORTED: u32 = 0xC000_00BB;

// The MajorFunctions every device takes (2.2.1.4).
pub(crate) const IRP_MJ_CREATE: u32 = 0x0000_0000;
pub(crate) const IRP_MJ_CLOSE: u32 = 0x0000_0002;
pub(crate) const IRP_MJ_WRITE: u32 = 0x0000_0004;

/// A Device I/O Request (2.2.1.4), its component, packet id, device and
/// completion id read already, and what follows its header.
#[derive(Clone, Copy)]
pub(crate) struct IoRequest<'a> {
    pub(crate) file: u32,
    pub(crate) major: u32,
    pub(crate) minor: u32,
    pub(crate) body: &'a [u8],
}

/// A completion's IoStatus and what follows it (2.2.1.5).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Completion {
    pub(crate) status: u32,
    pub(crate) tail: Vec<u8>,
}

impl Completion {
    /// A refusal: its status, and four bytes for the field each kind of
    /// response begins with (a FileId, a Length), which then says nothing.
    pub(crate) fn refused(status: u32) -> Self {
        Completion {
            status,
            tail: vec![0; 4],
        }
    }
}

/// A length for the wire. What is counted here is built from bounded names
/// and bounded reads, or came in a message of bounded size, so it always
/// fits.
pub(crate) fn length(bytes: &[u8]) -> u32 {
    u32::try_from(bytes.len()).unwrap_or(u32::MAX)
}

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

/// The `rdpdr` channel, client side: its initialization and its devices.
/// One a session.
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
    /// The printer the person shares, announced with the device list or at
    /// once after it.
    printer: Option<Printer>,
    /// The first id the next printer's jobs may have, so that none is given
    /// twice in a session.
    next_job: u32,
    /// What the printer brought, for the session to take.
    events: Vec<PrinterEvent>,
    /// The folder the person shares, announced as the printer is.
    drive: Option<Drive>,
    /// What the folder brought and which, for the session to take.
    drive_events: Vec<(u32, DriveEvent)>,
    /// Whether any device was ever shared: a request for one taken away
    /// since is refused, never left unanswered.
    had_device: bool,
    lines: PerMessage,
}

impl RdpdrHandler {
    /// A handler before the server's first message.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Share a printer under `id`, called `name` in the session. Answers with
    /// the messages to send: none before the device list has gone, which it
    /// then goes with. `None` when a printer is shared already, or `id` is
    /// the folder's.
    pub fn share_printer(&mut self, id: u32, name: &str) -> Option<Vec<Vec<u8>>> {
        if self.printer.is_some() || self.has_device(id) {
            return None;
        }
        let printer = Printer::new(id, name, self.next_job);
        let list = device_list_of(&[printer.announce()]);
        self.printer = Some(printer);
        self.had_device = true;
        Some(if self.listed { vec![list] } else { Vec::new() })
    }

    /// Take the printer back: its open jobs fail, and the server is told
    /// (Client Drive Device List Remove, 2.2.3.2, which "can accept ... any
    /// removed device").
    pub fn unshare_printer(&mut self) -> Vec<Vec<u8>> {
        let Some(mut printer) = self.printer.take() else {
            return Vec::new();
        };
        self.next_job = printer.next_job();
        self.events.extend(printer.fail_jobs(JobFailure::Removed));
        if !self.listed {
            return Vec::new();
        }
        vec![remove(printer.id())]
    }

    /// The id of the folder shared now.
    #[must_use]
    pub fn drive(&self) -> Option<u32> {
        self.drive.as_ref().map(Drive::id)
    }

    fn has_device(&self, id: u32) -> bool {
        self.printer.as_ref().map(Printer::id) == Some(id) || self.drive() == Some(id)
    }

    /// Share a folder under `id`, called `name` in the session
    /// ([`MAX_DRIVE_NAME`](crate::protocol::drive::MAX_DRIVE_NAME)), as
    /// [`share_printer`](Self::share_printer) a printer. `None` when a
    /// folder is shared already, or `id` is the printer's.
    pub fn share_drive(&mut self, id: u32, name: &str) -> Option<Vec<Vec<u8>>> {
        if self.drive.is_some() || self.has_device(id) {
            return None;
        }
        let drive = Drive::new(id, name);
        let list = device_list_of(&[drive.announce()]);
        self.drive = Some(drive);
        self.had_device = true;
        Some(if self.listed { vec![list] } else { Vec::new() })
    }

    /// Take the folder back: every request still waiting is refused, and
    /// the server is told.
    pub fn unshare_drive(&mut self) -> Vec<Vec<u8>> {
        let Some(mut drive) = self.drive.take() else {
            return Vec::new();
        };
        let id = drive.id();
        let ended = drive.end();
        let mut messages = self.said(id, ended);
        if self.listed {
            messages.push(remove(id));
        }
        messages
    }

    /// What the folder brought since this was last asked, in order, each
    /// with the id of the folder it is about.
    pub fn take_drive_events(&mut self) -> Vec<(u32, DriveEvent)> {
        std::mem::take(&mut self.drive_events)
    }

    /// Say how many bytes of answers wait to leave, which count toward what
    /// the server may have asked for and not been sent
    /// ([`MAX_DRIVE_BYTES_WAITING`](crate::protocol::drive::MAX_DRIVE_BYTES_WAITING)).
    pub fn set_unsent(&mut self, bytes: usize) {
        if let Some(drive) = &mut self.drive {
            drive.set_unsent(bytes);
        }
    }

    /// The answer to [`DriveAsk::Find`](crate::protocol::drive::DriveAsk):
    /// the messages to send. An answer to a question no longer open, of a
    /// folder taken back or a start before this one, is nobody's.
    pub fn drive_found(&mut self, drive: u32, ask: u32, found: DriveEntry) -> Vec<Vec<u8>> {
        self.drive_answer(drive, |d| d.found(ask, Ok(found)))
    }

    /// The answer to [`DriveAsk::List`](crate::protocol::drive::DriveAsk),
    /// as [`drive_found`](Self::drive_found).
    pub fn drive_listed(&mut self, drive: u32, ask: u32, listed: Vec<DriveEntry>) -> Vec<Vec<u8>> {
        self.drive_answer(drive, |d| d.listed(ask, listed))
    }

    /// The answer to [`DriveAsk::Read`](crate::protocol::drive::DriveAsk),
    /// as [`drive_found`](Self::drive_found).
    pub fn drive_read(&mut self, drive: u32, ask: u32, read: &[u8]) -> Vec<Vec<u8>> {
        self.drive_answer(drive, |d| d.read_done(ask, read))
    }

    /// Why a question of any kind has no answer, as
    /// [`drive_found`](Self::drive_found).
    pub fn drive_failed(&mut self, drive: u32, ask: u32, why: DriveFailure) -> Vec<Vec<u8>> {
        self.drive_answer(drive, |d| d.failed(ask, why))
    }

    fn drive_answer(&mut self, id: u32, answer: impl FnOnce(&mut Drive) -> Said) -> Vec<Vec<u8>> {
        let Some(drive) = self.drive.as_mut().filter(|drive| drive.id() == id) else {
            return Vec::new();
        };
        let said = answer(drive);
        self.said(id, said)
    }

    /// Keep what `said` brought, and make its completions.
    fn said(&mut self, device: u32, said: Said) -> Vec<Vec<u8>> {
        self.drive_events
            .extend(said.events.into_iter().map(|event| (device, event)));
        said.completed
            .into_iter()
            .map(|(id, completion)| completion_message(device, id, &completion))
            .collect()
    }

    /// What the printer brought since this was last asked, in order.
    pub fn take_events(&mut self) -> Vec<PrinterEvent> {
        std::mem::take(&mut self.events)
    }

    /// The most the next message may be.
    #[must_use]
    pub fn message_cap(&self) -> usize {
        if self.printer.is_some() || self.drive.is_some() {
            MAX_RDPDR_DEVICE_MESSAGE_LEN
        } else {
            MAX_RDPDR_MESSAGE_LEN
        }
    }

    /// A message of the channel was lost on its way. It may have been a
    /// write, so no open job is a whole document any more.
    pub fn message_lost(&mut self) {
        self.fail_jobs(JobFailure::Lost);
    }

    fn fail_jobs(&mut self, why: JobFailure) {
        if let Some(printer) = &mut self.printer {
            self.events.extend(printer.fail_jobs(why));
        }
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
                "[rdpdr] a message for component 0x{component:04x} ignored"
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
            PAKID_CORE_DEVICE_REPLY if self.printer.is_some() || self.drive.is_some() => {
                self.on_device_reply(message);
                Vec::new()
            }
            PAKID_CORE_DEVICE_IOREQUEST if self.had_device => self.on_io_request(message),
            other => {
                log_per_message!(
                    self.lines,
                    Debug,
                    "unhandled packet",
                    "[rdpdr] packet 0x{other:04x} of {} bytes ignored",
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
        self.fail_jobs(JobFailure::Lost);
        if let Some(drive) = &mut self.drive {
            // The server no longer waits for what it asked before.
            let (id, ended) = (drive.id(), drive.end());
            self.drive_events
                .extend(ended.events.into_iter().map(|event| (id, event)));
        }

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

    /// The Server Device Announce Response (2.2.2.1).
    fn on_device_reply(&mut self, message: &[u8]) {
        let (Some(id), Some(status)) = (u32_at(message, 4), u32_at(message, 8)) else {
            log::warn!(
                "[rdpdr] a Server Device Announce Response of {} bytes is cut short",
                message.len()
            );
            return;
        };
        if self.drive() == Some(id) {
            let event = if status == 0 {
                log::info!("[rdpdr] the server took the folder");
                DriveEvent::Accepted
            } else {
                log::warn!("[rdpdr] the server refused the folder, status 0x{status:08x}");
                DriveEvent::Refused { status }
            };
            self.drive_events.push((id, event));
            return;
        }
        if self.printer.as_ref().map(Printer::id) != Some(id) {
            return;
        }
        self.events.push(if status == 0 {
            log::info!("[rdpdr] the server took the printer");
            PrinterEvent::Accepted
        } else {
            log::warn!("[rdpdr] the server refused the printer, status 0x{status:08x}");
            PrinterEvent::Refused { status }
        });
    }

    /// A Device I/O Request (2.2.1.4), answered with its completion
    /// (2.2.1.5): the printer's by the printer, the folder's by the folder,
    /// at once or once the frontend has said, any other device's by a
    /// refusal. One without a whole header names no request to answer.
    fn on_io_request(&mut self, message: &[u8]) -> Vec<Vec<u8>> {
        let (Some(device), Some(file), Some(completion_id), Some(major), Some(minor), Some(body)) = (
            u32_at(message, 4),
            u32_at(message, 8),
            u32_at(message, 12),
            u32_at(message, 16),
            u32_at(message, 20),
            message.get(24..),
        ) else {
            log::warn!(
                "[rdpdr] a Device I/O Request of {} bytes is cut short, not answered",
                message.len()
            );
            self.fail_jobs(JobFailure::Lost);
            return Vec::new();
        };
        let request = IoRequest {
            file,
            major,
            minor,
            body,
        };
        if let Some(drive) = self.drive.as_mut().filter(|drive| drive.id() == device) {
            log_per_message!(
                self.lines,
                Trace,
                "folder request",
                "[rdpdr] request 0x{major:x} for the folder, {} bytes",
                body.len()
            );
            let said = drive.request(completion_id, request);
            return self.said(device, said);
        }
        let (completion, event) = match &mut self.printer {
            Some(printer) if printer.id() == device => printer.answer(request),
            _ => (Completion::refused(STATUS_NO_SUCH_DEVICE), None),
        };
        match &event {
            Some(PrinterEvent::Started { job }) => log::info!("[rdpdr] print job {job} began"),
            Some(PrinterEvent::Ended { job }) => log::info!("[rdpdr] print job {job} is whole"),
            Some(PrinterEvent::Failed { job, why }) => {
                log::warn!("[rdpdr] print job {job} failed: {why:?}");
            }
            Some(PrinterEvent::TooManyJobs) => {
                log::warn!("[rdpdr] a print job refused: too many are open");
            }
            _ => log::trace!("[rdpdr] request 0x{major:x}, {} bytes", body.len()),
        }
        self.events.extend(event);
        vec![completion_message(device, completion_id, &completion)]
    }

    /// The Client Device List Announce Request (2.2.2.9) of the devices
    /// there are, once an initialization.
    fn device_list(&mut self) -> Vec<Vec<u8>> {
        if std::mem::replace(&mut self.listed, true) {
            return Vec::new();
        }
        let printer = self.printer.as_ref().map(Printer::announce);
        let drive = self.drive.as_ref().map(Drive::announce);
        let devices: Vec<_> = printer.into_iter().chain(drive).collect();
        vec![device_list_of(&devices)]
    }
}

/// A Client Device List Announce Request (2.2.2.9) of `devices`, each a
/// DEVICE_ANNOUNCE (2.2.1.3).
fn device_list_of(devices: &[Vec<u8>]) -> Vec<u8> {
    let mut list = header(PAKID_CORE_DEVICELIST_ANNOUNCE);
    list.extend_from_slice(&u32::try_from(devices.len()).unwrap_or(0).to_le_bytes()); // DeviceCount
    list.extend(devices.iter().flatten());
    list
}

/// A Client Drive Device List Remove (2.2.3.2) of the one device `id`.
fn remove(id: u32) -> Vec<u8> {
    let mut remove = header(PAKID_CORE_DEVICELIST_REMOVE);
    remove.extend_from_slice(&1u32.to_le_bytes()); // DeviceCount
    remove.extend_from_slice(&id.to_le_bytes());
    remove
}

/// A Device I/O Response (2.2.1.5).
fn completion_message(device: u32, id: u32, completion: &Completion) -> Vec<u8> {
    let mut reply = header(PAKID_CORE_DEVICE_IOCOMPLETION);
    reply.reserve(12 + completion.tail.len());
    reply.extend_from_slice(&device.to_le_bytes());
    reply.extend_from_slice(&id.to_le_bytes());
    reply.extend_from_slice(&completion.status.to_le_bytes());
    reply.extend_from_slice(&completion.tail);
    reply
}

/// The refusal to send in place of `message`, one this handler made, when
/// it answers a request for the device `id`, which is gone.
pub(crate) fn refusal_of(message: &[u8], id: u32) -> Option<Vec<u8>> {
    let answers = u16_at(message, 2)? == PAKID_CORE_DEVICE_IOCOMPLETION;
    if !answers || u32_at(message, 4)? != id {
        return None;
    }
    let refused = Completion::refused(STATUS_NO_SUCH_DEVICE);
    Some(completion_message(id, u32_at(message, 8)?, &refused))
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

    /// A session logged on with a printer shared under id 2.
    fn printing() -> RdpdrHandler {
        let mut rdpdr = RdpdrHandler::new();
        rdpdr.process(&SERVER_ANNOUNCE);
        rdpdr.process(&SERVER_CAPABILITY);
        rdpdr.process(&USER_LOGGED_ON);
        let sent = rdpdr.share_printer(2, "remo").unwrap();
        assert_eq!(sent.len(), 1, "announced at once after the list");
        assert_eq!(
            &sent[0][..12],
            &[0x72, 0x44, 0x41, 0x44, 1, 0, 0, 0, 4, 0, 0, 0]
        );
        rdpdr
    }

    /// MS-RDPEPC 4.1.7's Create, 4.1.8's Close and a write of `data` laid
    /// out as 4.1.9's, each for device 2.
    fn io(major: u32, file: u32, body: &[u8]) -> Vec<u8> {
        let mut out = vec![0x72, 0x44, 0x52, 0x49, 2, 0, 0, 0];
        out.extend_from_slice(&file.to_le_bytes());
        out.extend_from_slice(&5u32.to_le_bytes()); // CompletionId
        out.extend_from_slice(&major.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn a_printer_shared_before_the_logon_goes_with_the_device_list() {
        let mut rdpdr = RdpdrHandler::new();
        assert_eq!(rdpdr.share_printer(2, "remo"), Some(Vec::new()));
        assert_eq!(rdpdr.share_printer(3, "another"), None, "one at a time");
        rdpdr.process(&SERVER_ANNOUNCE);
        rdpdr.process(&SERVER_CAPABILITY);
        let list = rdpdr.process(&USER_LOGGED_ON);
        assert_eq!(
            list,
            [device_list_of(&[rdpdr
                .printer
                .as_ref()
                .unwrap()
                .announce()])]
        );
        assert_eq!(list[0][4], 1);
    }

    #[test]
    fn a_job_is_answered_and_handed_on() {
        let mut rdpdr = printing();
        rdpdr.process(&[0x72, 0x44, 0x72, 0x64, 2, 0, 0, 0, 0, 0, 0, 0]);
        let created = rdpdr.process(&io(0, 0, &[0; 32]));
        // 4.1.10's layout: the device, the completion id, the status, the
        // file id the client gave.
        assert_eq!(
            created,
            [[0x72, 0x44, 0x43, 0x49, 2, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0]]
        );
        let mut body = 3u32.to_le_bytes().to_vec();
        body.extend_from_slice(&[0; 28]);
        body.extend_from_slice(b"abc");
        let written = rdpdr.process(&io(4, 1, &body));
        assert_eq!(&written[0][12..], &[0, 0, 0, 0, 3, 0, 0, 0, 0]);
        rdpdr.process(&io(2, 1, &[0; 32]));
        assert_eq!(
            rdpdr.take_events(),
            [
                PrinterEvent::Accepted,
                PrinterEvent::Started { job: 1 },
                PrinterEvent::Data {
                    job: 1,
                    bytes: b"abc".to_vec().into()
                },
                PrinterEvent::Ended { job: 1 },
            ]
        );
        assert!(rdpdr.take_events().is_empty());
    }

    #[test]
    fn a_refused_printer_says_the_servers_status() {
        let mut rdpdr = printing();
        // xrdp 0.10.1's answer.
        rdpdr.process(&[0x72, 0x44, 0x72, 0x64, 2, 0, 0, 0, 0xBB, 0, 0, 0xC0]);
        // An answer about another device says nothing of this one.
        rdpdr.process(&[0x72, 0x44, 0x72, 0x64, 9, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            rdpdr.take_events(),
            [PrinterEvent::Refused {
                status: 0xC000_00BB
            }]
        );
    }

    #[test]
    fn a_printer_taken_back_is_removed_and_its_job_fails() {
        let mut rdpdr = printing();
        assert_eq!(rdpdr.message_cap(), MAX_RDPDR_DEVICE_MESSAGE_LEN);
        rdpdr.process(&io(0, 0, &[]));
        rdpdr.take_events();
        assert_eq!(
            rdpdr.unshare_printer(),
            [[0x72, 0x44, 0x4d, 0x44, 1, 0, 0, 0, 2, 0, 0, 0]]
        );
        assert_eq!(
            rdpdr.take_events(),
            [PrinterEvent::Failed {
                job: 1,
                why: JobFailure::Removed
            }]
        );
        assert_eq!(rdpdr.message_cap(), MAX_RDPDR_MESSAGE_LEN);
        assert!(rdpdr.unshare_printer().is_empty());
        // A write already on its way is refused, never left unanswered.
        let late = rdpdr.process(&io(4, 1, &[]));
        assert_eq!(&late[0][12..16], &STATUS_NO_SUCH_DEVICE.to_le_bytes());
        // Shared again, its jobs go on from where the ids were.
        rdpdr.share_printer(2, "remo").unwrap();
        rdpdr.process(&io(0, 0, &[]));
        assert_eq!(rdpdr.take_events(), [PrinterEvent::Started { job: 2 }]);
    }

    #[test]
    fn a_lost_message_or_a_new_start_fails_the_open_job() {
        for lose in [(|r| r.message_lost()) as fn(&mut RdpdrHandler), |r| {
            drop(r.process(&SERVER_ANNOUNCE))
        }] {
            let mut rdpdr = printing();
            rdpdr.process(&io(0, 0, &[]));
            rdpdr.take_events();
            lose(&mut rdpdr);
            assert_eq!(
                rdpdr.take_events(),
                [PrinterEvent::Failed {
                    job: 1,
                    why: JobFailure::Lost
                }]
            );
        }
    }

    proptest! {
        /// Arbitrary bytes are answered with at most two short messages and
        /// never a panic, whatever came before.
        #[test]
        fn any_message_is_answered_within_bounds(
            messages in proptest::collection::vec(
                proptest::collection::vec(any::<u8>(), 0..96), 0..8),
            core in any::<bool>(),
            printer in any::<bool>(),
        ) {
            let mut rdpdr = if printer { printing() } else { RdpdrHandler::new() };
            for mut message in messages {
                if core && message.len() >= 2 {
                    message[..2].copy_from_slice(&RDPDR_CTYP_CORE.to_le_bytes());
                }
                let replies = rdpdr.process(&message);
                prop_assert!(replies.len() <= 2);
                prop_assert!(replies.iter().all(|r| r.len() <= 128));
            }
        }
    }
}
