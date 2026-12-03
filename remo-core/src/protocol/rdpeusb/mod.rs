//! USB devices of this computer's in the session: MS-RDPEUSB, the USB Devices
//! Virtual Channel Extension, RemoteFX USB redirection
//! (`docs/design/2026-12-03-camera-microphone-and-usb.md`).
//!
//! Every channel is named [`CHANNEL`]: the first the server opens is the
//! control channel, each later one a device's, opened for the client's
//! ADD_VIRTUAL_CHANNEL. [`UsbHub`] is sans-I/O and keyed by the dynamic
//! channel's id: `drdynvc` routes every `URBDRC` channel's data here and wraps
//! what it answers in DVC PDUs. The server's requests that need the device
//! become one [`UsbOp`] each, which the frontend runs (WebUSB in the browser)
//! and answers with [`UsbHub::complete`].
//!
//! What a transfer carries is the person's (CLAUDE.md, Devices from this
//! computer): its bytes are never logged, and every type here that holds
//! them prints lengths in `Debug`.

use crate::error::RdpError;

/// Every channel's name (MS-RDPEUSB 2.1).
pub const CHANNEL: &str = "URBDRC";

/// A device the frontend shares, by an id the frontend chose.
pub type UsbId = u32;

/// What the frontend knows of a device it shares, as USB 2.0 chapter 9
/// describes it.
#[derive(Clone)]
pub struct UsbDeviceInfo {
    /// The device descriptor, 18 bytes (USB 2.0 9.6.1).
    pub device_descriptor: Vec<u8>,
    /// Each configuration descriptor with every descriptor under it, its
    /// `wTotalLength` bytes (USB 2.0 9.6.3), in the device's order.
    pub configurations: Vec<Vec<u8>>,
    /// The product string, if the device has one.
    pub product: Option<String>,
    /// The manufacturer string, if the device has one.
    pub manufacturer: Option<String>,
    /// The serial number string, if the device has one.
    pub serial: Option<String>,
    /// Whether the device runs at high speed (USB 2.0's 480 Mb/s).
    pub high_speed: bool,
}

impl std::fmt::Debug for UsbDeviceInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UsbDeviceInfo")
            .field("device_descriptor", &self.device_descriptor.len())
            .field(
                "configurations",
                &self.configurations.iter().map(Vec::len).collect::<Vec<_>>(),
            )
            .field("high_speed", &self.high_speed)
            .finish_non_exhaustive()
    }
}

/// One operation on the device the frontend runs for the server.
#[derive(Clone, PartialEq, Eq)]
pub enum UsbOp {
    /// Select a configuration by its `bConfigurationValue`; 0 unconfigures.
    SelectConfiguration {
        /// `bConfigurationValue`.
        value: u8,
    },
    /// Select an interface's alternate setting.
    SelectInterface {
        /// `bInterfaceNumber`.
        interface: u8,
        /// `bAlternateSetting`.
        alternate: u8,
    },
    /// A control transfer from the device: the setup packet (USB 2.0 9.3) and
    /// the most bytes to read.
    ControlIn {
        /// `bmRequestType`, `bRequest`, `wValue`, `wIndex`, `wLength`.
        setup: [u8; 8],
        /// The most bytes to read.
        length: u32,
    },
    /// A control transfer to the device, with its data stage.
    ControlOut {
        /// `bmRequestType`, `bRequest`, `wValue`, `wIndex`, `wLength`.
        setup: [u8; 8],
        /// The data stage.
        data: Vec<u8>,
    },
    /// A bulk or interrupt transfer from the device.
    TransferIn {
        /// The endpoint's address, its direction bit set.
        endpoint: u8,
        /// The most bytes to read.
        length: u32,
    },
    /// A bulk or interrupt transfer to the device.
    TransferOut {
        /// The endpoint's address.
        endpoint: u8,
        /// What to write.
        data: Vec<u8>,
    },
    /// An isochronous transfer from the device, a length a packet.
    IsochIn {
        /// The endpoint's address, its direction bit set.
        endpoint: u8,
        /// Each packet's most bytes.
        packets: Vec<u32>,
    },
    /// An isochronous transfer to the device.
    IsochOut {
        /// The endpoint's address.
        endpoint: u8,
        /// Every packet's bytes, one after another.
        data: Vec<u8>,
        /// Each packet's length.
        packets: Vec<u32>,
    },
    /// Clear an endpoint's halt.
    ClearHalt {
        /// The endpoint's address.
        endpoint: u8,
    },
    /// Reset the device.
    Reset,
}

impl std::fmt::Debug for UsbOp {
    /// Lengths alone: a transfer's bytes are the person's.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SelectConfiguration { value } => write!(f, "SelectConfiguration({value})"),
            Self::SelectInterface {
                interface,
                alternate,
            } => write!(f, "SelectInterface({interface}, {alternate})"),
            Self::ControlIn { setup, length } => {
                write!(f, "ControlIn(setup {setup:02x?}, {length} bytes)")
            }
            Self::ControlOut { setup, data } => {
                write!(f, "ControlOut(setup {setup:02x?}, {} bytes)", data.len())
            }
            Self::TransferIn { endpoint, length } => {
                write!(f, "TransferIn(0x{endpoint:02x}, {length} bytes)")
            }
            Self::TransferOut { endpoint, data } => {
                write!(f, "TransferOut(0x{endpoint:02x}, {} bytes)", data.len())
            }
            Self::IsochIn { endpoint, packets } => {
                write!(f, "IsochIn(0x{endpoint:02x}, {} packets)", packets.len())
            }
            Self::IsochOut {
                endpoint,
                data,
                packets,
            } => write!(
                f,
                "IsochOut(0x{endpoint:02x}, {} bytes in {} packets)",
                data.len(),
                packets.len()
            ),
            Self::ClearHalt { endpoint } => write!(f, "ClearHalt(0x{endpoint:02x})"),
            Self::Reset => write!(f, "Reset"),
        }
    }
}

/// How an operation ended, as WebUSB's `USBTransferStatus` says it, or not at
/// all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsbStatus {
    /// It completed.
    Ok,
    /// The endpoint stalled.
    Stall,
    /// The device sent more than was asked.
    Babble,
    /// It failed otherwise (the device gone, a refusal of the browser's).
    Error,
    /// The server cancelled it.
    Cancelled,
}

/// The frontend's answer to a [`UsbEvent::Request`].
#[derive(Clone, PartialEq, Eq)]
pub struct UsbCompletion {
    /// How it ended.
    pub status: UsbStatus,
    /// What was read, for an operation from the device; every isochronous
    /// packet's bytes one after another.
    pub data: Vec<u8>,
    /// How many bytes were written, for an operation to the device.
    pub written: u32,
    /// Each isochronous packet's status and length.
    pub packets: Vec<(UsbStatus, u32)>,
}

impl std::fmt::Debug for UsbCompletion {
    /// Lengths alone: a transfer's bytes are the person's.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UsbCompletion")
            .field("status", &self.status)
            .field("data", &self.data.len())
            .field("written", &self.written)
            .field("packets", &self.packets.len())
            .finish()
    }
}

/// What the USB protocol tells the frontend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsbEvent {
    /// The control channel is up and capabilities are exchanged: a device
    /// can be added.
    Ready,
    /// The control channel closed: every device is gone.
    Gone,
    /// A device's channel opened and its ADD_DEVICE went.
    Added {
        /// The device.
        device: UsbId,
    },
    /// Run this on the device and answer with [`UsbHub::complete`].
    Request {
        /// The device.
        device: UsbId,
        /// The request's id, the server's.
        request: u32,
        /// What to run.
        op: UsbOp,
    },
    /// The server cancelled a request still running.
    Cancel {
        /// The device.
        device: UsbId,
        /// The request's id.
        request: u32,
    },
    /// The server took the device back (RETRACT_DEVICE), or its channel
    /// closed.
    Retracted {
        /// The device.
        device: UsbId,
    },
}

/// What one call into the hub produced.
#[derive(Default)]
pub struct UsbOutput {
    /// Payloads to send, each on the dynamic channel it names, not yet
    /// wrapped in DVC PDUs.
    pub sends: Vec<(u32, Vec<u8>)>,
    /// Channels the client closes (MS-RDPEDYC 2.2.4).
    pub closes: Vec<u32>,
    /// What the frontend hears.
    pub events: Vec<UsbEvent>,
}

impl std::fmt::Debug for UsbOutput {
    /// Lengths alone: a transfer's bytes are the person's.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let sends: Vec<(u32, usize)> = self.sends.iter().map(|(c, p)| (*c, p.len())).collect();
        f.debug_struct("UsbOutput")
            .field("sends", &sends)
            .field("closes", &self.closes)
            .field("events", &self.events)
            .finish()
    }
}

/// Every `URBDRC` channel of a session (MS-RDPEUSB 3.2, the client's side).
#[derive(Default)]
pub struct UsbHub {}

impl UsbHub {
    /// A hub with no channel open.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a channel the server opens by this name is the hub's.
    pub fn wants(&self, name: &str) -> bool {
        name == CHANNEL
    }

    /// The server opened a `URBDRC` channel on `channel`.
    pub fn opened(&mut self, _channel: u32) -> UsbOutput {
        UsbOutput::default()
    }

    /// One whole message of `channel`.
    pub fn process(&mut self, _channel: u32, _data: &[u8]) -> UsbOutput {
        UsbOutput::default()
    }

    /// `channel` closed.
    pub fn closed(&mut self, _channel: u32) -> UsbOutput {
        UsbOutput::default()
    }

    /// Whether a device can be added now.
    pub fn ready(&self) -> bool {
        false
    }

    /// Share a device (ADD_VIRTUAL_CHANNEL now, its ADD_DEVICE on the channel
    /// the server opens for it).
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] while the control channel is not ready, for an
    /// id already shared, or descriptors that cannot be read.
    pub fn add_device(
        &mut self,
        _device: UsbId,
        _info: &UsbDeviceInfo,
    ) -> Result<UsbOutput, RdpError> {
        Err(RdpError::Protocol(
            "usb: the server has not opened its USB channel".into(),
        ))
    }

    /// The person stopped sharing the device.
    pub fn remove_device(&mut self, _device: UsbId) -> UsbOutput {
        UsbOutput::default()
    }

    /// The frontend's answer to a [`UsbEvent::Request`].
    pub fn complete(
        &mut self,
        _device: UsbId,
        _request: u32,
        _completion: &UsbCompletion,
    ) -> UsbOutput {
        UsbOutput::default()
    }
}
