//! TS_URB structures (MS-RDPEUSB 2.2.9), the server's, read; TS_URB_RESULT
//! structures (2.2.10), the client's, written; and under `cfg(test)` the
//! other direction of each.
//!
//! The URB function codes and the USBD status codes are Windows' own, which
//! the specification takes from the URB definitions of [MSFT-W2KDDK]
//! (Volume 2, Part 4, Chapter 3): `usb.h` of the Windows driver kit.

use super::wire::{len_u16, put_u16, put_u32, Malformed, Parsed, Reader};

// URB functions (usb.h, `URB_FUNCTION_*`).
pub(crate) const SELECT_CONFIGURATION: u16 = 0x0000;
pub(crate) const SELECT_INTERFACE: u16 = 0x0001;
pub(crate) const ABORT_PIPE: u16 = 0x0002;
pub(crate) const GET_CURRENT_FRAME_NUMBER: u16 = 0x0007;
pub(crate) const CONTROL_TRANSFER: u16 = 0x0008;
pub(crate) const BULK_OR_INTERRUPT_TRANSFER: u16 = 0x0009;
pub(crate) const ISOCH_TRANSFER: u16 = 0x000A;
pub(crate) const GET_DESCRIPTOR_FROM_DEVICE: u16 = 0x000B;
pub(crate) const SET_DESCRIPTOR_TO_DEVICE: u16 = 0x000C;
pub(crate) const SET_FEATURE_TO_DEVICE: u16 = 0x000D;
pub(crate) const SET_FEATURE_TO_INTERFACE: u16 = 0x000E;
pub(crate) const SET_FEATURE_TO_ENDPOINT: u16 = 0x000F;
pub(crate) const CLEAR_FEATURE_TO_DEVICE: u16 = 0x0010;
pub(crate) const CLEAR_FEATURE_TO_INTERFACE: u16 = 0x0011;
pub(crate) const CLEAR_FEATURE_TO_ENDPOINT: u16 = 0x0012;
pub(crate) const GET_STATUS_FROM_DEVICE: u16 = 0x0013;
pub(crate) const GET_STATUS_FROM_INTERFACE: u16 = 0x0014;
pub(crate) const GET_STATUS_FROM_ENDPOINT: u16 = 0x0015;
pub(crate) const VENDOR_DEVICE: u16 = 0x0017;
pub(crate) const VENDOR_INTERFACE: u16 = 0x0018;
pub(crate) const VENDOR_ENDPOINT: u16 = 0x0019;
pub(crate) const CLASS_DEVICE: u16 = 0x001A;
pub(crate) const CLASS_INTERFACE: u16 = 0x001B;
pub(crate) const CLASS_ENDPOINT: u16 = 0x001C;
pub(crate) const SYNC_RESET_PIPE_AND_CLEAR_STALL: u16 = 0x001E;
pub(crate) const CLASS_OTHER: u16 = 0x001F;
pub(crate) const VENDOR_OTHER: u16 = 0x0020;
pub(crate) const GET_STATUS_FROM_OTHER: u16 = 0x0021;
pub(crate) const CLEAR_FEATURE_TO_OTHER: u16 = 0x0022;
pub(crate) const SET_FEATURE_TO_OTHER: u16 = 0x0023;
pub(crate) const GET_DESCRIPTOR_FROM_ENDPOINT: u16 = 0x0024;
pub(crate) const SET_DESCRIPTOR_TO_ENDPOINT: u16 = 0x0025;
pub(crate) const GET_CONFIGURATION: u16 = 0x0026;
pub(crate) const GET_INTERFACE: u16 = 0x0027;
pub(crate) const GET_DESCRIPTOR_FROM_INTERFACE: u16 = 0x0028;
pub(crate) const SET_DESCRIPTOR_TO_INTERFACE: u16 = 0x0029;
pub(crate) const GET_MS_FEATURE_DESCRIPTOR: u16 = 0x002A;
pub(crate) const SYNC_RESET_PIPE: u16 = 0x0030;
pub(crate) const SYNC_CLEAR_STALL: u16 = 0x0031;
pub(crate) const CONTROL_TRANSFER_EX: u16 = 0x0032;

// USBD status codes (usb.h, `USBD_STATUS_*`).
pub(crate) const USBD_STATUS_SUCCESS: u32 = 0x0000_0000;
pub(crate) const USBD_STATUS_STALL_PID: u32 = 0xC000_0004;
pub(crate) const USBD_STATUS_DEV_NOT_RESPONDING: u32 = 0xC000_0005;
pub(crate) const USBD_STATUS_BABBLE_DETECTED: u32 = 0xC000_0012;
pub(crate) const USBD_STATUS_INSUFFICIENT_RESOURCES: u32 = 0xC000_1000;
pub(crate) const USBD_STATUS_BUFFER_TOO_SMALL: u32 = 0xC000_3000;
pub(crate) const USBD_STATUS_CANCELED: u32 = 0xC001_0000;
pub(crate) const USBD_STATUS_INVALID_PARAMETER: u32 = 0x8000_0300;
pub(crate) const USBD_STATUS_INVALID_PIPE_HANDLE: u32 = 0x8000_0600;

/// `USBD_START_ISO_TRANSFER_ASAP` in TransferFlags (usb.h): the host picks
/// the frame and says which in the result's StartFrame.
pub(crate) const START_ISO_TRANSFER_ASAP: u32 = 0x0000_0004;

/// TS_URB_HEADER (2.2.9.1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UrbHeader {
    /// Size, the TS_URB's bytes.
    pub(crate) size: u16,
    /// URB Function.
    pub(crate) function: u16,
    /// RequestId, the low 31 bits.
    pub(crate) request: u32,
    /// NoAck, the top bit: the server wants no completion.
    pub(crate) no_ack: bool,
}

pub(crate) fn read_header(r: &mut Reader<'_>) -> Parsed<UrbHeader> {
    let size = r.u16("TS_URB_HEADER Size")?;
    let function = r.u16("URB Function")?;
    let field = r.u32("RequestId")?;
    Ok(UrbHeader {
        size,
        function,
        request: field & 0x7FFF_FFFF,
        no_ack: field & 0x8000_0000 != 0,
    })
}

/// A TS_USBD_PIPE_INFORMATION (2.2.9.1.3): what the driver gave for one
/// pipe, which the result echoes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PipeRequest {
    pub(crate) max_packet: u16,
    pub(crate) max_transfer: u32,
    pub(crate) flags: u32,
}

/// A TS_USBD_INTERFACE_INFORMATION (2.2.9.1.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InterfaceRequest {
    pub(crate) number: u8,
    pub(crate) alternate: u8,
    pub(crate) pipes: Vec<PipeRequest>,
}

/// A USBD_ISO_PACKET_DESCRIPTOR, as TS_URB_ISOCH_TRANSFER (2.2.9.8) and
/// its result (2.2.10.5) carry it: 12 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IsoPacket {
    pub(crate) offset: u32,
    pub(crate) length: u32,
    pub(crate) status: u32,
}

/// The body of a TS_URB after its header, by the URB function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TsUrb {
    /// TS_URB_SELECT_CONFIGURATION (2.2.9.2): `value` is the descriptor's
    /// bConfigurationValue, `None` when ConfigurationDescriptorIsValid is 0,
    /// which unconfigures the device.
    SelectConfiguration {
        value: Option<u8>,
        interfaces: Vec<InterfaceRequest>,
    },
    /// TS_URB_SELECT_INTERFACE (2.2.9.3).
    SelectInterface {
        configuration: u32,
        interface: InterfaceRequest,
    },
    /// TS_URB_PIPE_REQUEST (2.2.9.4): ABORT_PIPE and the three resets.
    Pipe { pipe: u32 },
    /// TS_URB_GET_CURRENT_FRAME_NUMBER (2.2.9.5).
    FrameNumber,
    /// TS_URB_CONTROL_TRANSFER (2.2.9.6), or TS_URB_CONTROL_TRANSFER_EX
    /// (2.2.9.16) with its Timeout.
    Control {
        pipe: u32,
        flags: u32,
        timeout: Option<u32>,
        setup: [u8; 8],
    },
    /// TS_URB_BULK_OR_INTERRUPT_TRANSFER (2.2.9.7).
    BulkOrInterrupt { pipe: u32, flags: u32 },
    /// TS_URB_ISOCH_TRANSFER (2.2.9.8).
    Isoch {
        pipe: u32,
        flags: u32,
        start_frame: u32,
        error_count: u32,
        packets: Vec<IsoPacket>,
    },
    /// TS_URB_CONTROL_DESCRIPTOR_REQUEST (2.2.9.9).
    Descriptor {
        index: u8,
        descriptor_type: u8,
        language: u16,
    },
    /// TS_URB_CONTROL_FEATURE_REQUEST (2.2.9.10).
    Feature { selector: u16, index: u16 },
    /// TS_URB_CONTROL_GET_STATUS_REQUEST (2.2.9.11).
    GetStatus { index: u16 },
    /// TS_URB_CONTROL_VENDOR_OR_CLASS_REQUEST (2.2.9.12).
    VendorOrClass {
        flags: u32,
        reserved_bits: u8,
        request: u8,
        value: u16,
        index: u16,
    },
    /// TS_URB_CONTROL_GET_CONFIGURATION_REQUEST (2.2.9.13).
    GetConfiguration,
    /// TS_URB_CONTROL_GET_INTERFACE_REQUEST (2.2.9.14).
    GetInterface { interface: u16 },
    /// TS_URB_OS_FEATURE_DESCRIPTOR_REQUEST (2.2.9.15).
    OsFeatureDescriptor {
        recipient: u8,
        interface: u8,
        page: u8,
        feature: u16,
    },
    /// A function 2.2.9 gives no structure for (the frame length controls
    /// Windows 2000 retired, the reserved codes, anything newer).
    Unsupported,
}

fn read_interface(r: &mut Reader<'_>) -> Parsed<InterfaceRequest> {
    // Length is read and not trusted: 2.2.9.1.2 says the number of pipes
    // is NumberOfPipes', so that is what the walk goes by.
    let _length = r.u16("TS_USBD_INTERFACE_INFORMATION Length")?;
    let _expected = r.u16("NumberOfPipesExpected")?;
    let number = r.u8("InterfaceNumber")?;
    let alternate = r.u8("AlternateSetting")?;
    let _padding = r.u16("Padding")?;
    let count = r.u32("NumberOfPipes")?;
    let count = usize::try_from(count).map_err(|_| Malformed("NumberOfPipes"))?;
    // Each pipe is 12 bytes: a count past what is left cannot be read, and
    // is refused before anything is allocated for it.
    if count > r.remaining() / 12 {
        return Err(Malformed("NumberOfPipes"));
    }
    let mut pipes = Vec::with_capacity(count);
    for _ in 0..count {
        let max_packet = r.u16("MaximumPacketSize")?;
        let _padding = r.u16("Padding")?;
        pipes.push(PipeRequest {
            max_packet,
            max_transfer: r.u32("MaximumTransferSize")?,
            flags: r.u32("PipeFlags")?,
        });
    }
    Ok(InterfaceRequest {
        number,
        alternate,
        pipes,
    })
}

/// The body of a TS_URB whose header is `header`, from the bytes after the
/// header to the end of the TS_URB (its CbTsUrb bytes).
pub(crate) fn read_body(header: &UrbHeader, r: &mut Reader<'_>) -> Parsed<TsUrb> {
    let urb = match header.function {
        SELECT_CONFIGURATION => {
            let valid = r.u8("ConfigurationDescriptorIsValid")?;
            let _padding = r.bytes(3, "Padding")?;
            let count = r.u32("NumInterfaces")?;
            let count = usize::try_from(count).map_err(|_| Malformed("NumInterfaces"))?;
            if count > r.remaining() / 12 {
                return Err(Malformed("NumInterfaces"));
            }
            let mut interfaces = Vec::with_capacity(count);
            for _ in 0..count {
                interfaces.push(read_interface(r)?);
            }
            let value = if valid == 0 {
                None
            } else {
                // The configuration descriptor (USB 2.0 9.6.3) as far as its
                // bConfigurationValue, the one field a client needs of it.
                let _length = r.u8("bLength")?;
                if r.u8("bDescriptorType")? != 2 {
                    return Err(Malformed("USB_CONFIGURATION_DESCRIPTOR type"));
                }
                let _total = r.u16("wTotalLength")?;
                let _interfaces = r.u8("bNumInterfaces")?;
                Some(r.u8("bConfigurationValue")?)
            };
            TsUrb::SelectConfiguration { value, interfaces }
        }
        SELECT_INTERFACE => TsUrb::SelectInterface {
            configuration: r.u32("ConfigurationHandle")?,
            interface: read_interface(r)?,
        },
        ABORT_PIPE | SYNC_RESET_PIPE_AND_CLEAR_STALL | SYNC_RESET_PIPE | SYNC_CLEAR_STALL => {
            TsUrb::Pipe {
                pipe: r.u32("PipeHandle")?,
            }
        }
        GET_CURRENT_FRAME_NUMBER => TsUrb::FrameNumber,
        CONTROL_TRANSFER | CONTROL_TRANSFER_EX => {
            let pipe = r.u32("PipeHandle")?;
            let flags = r.u32("TransferFlags")?;
            let timeout = if header.function == CONTROL_TRANSFER_EX {
                Some(r.u32("Timeout")?)
            } else {
                None
            };
            let mut setup = [0u8; 8];
            setup.copy_from_slice(r.bytes(8, "SetupPacket")?);
            TsUrb::Control {
                pipe,
                flags,
                timeout,
                setup,
            }
        }
        BULK_OR_INTERRUPT_TRANSFER => TsUrb::BulkOrInterrupt {
            pipe: r.u32("PipeHandle")?,
            flags: r.u32("TransferFlags")?,
        },
        ISOCH_TRANSFER => {
            let pipe = r.u32("PipeHandle")?;
            let flags = r.u32("TransferFlags")?;
            let start_frame = r.u32("StartFrame")?;
            let count = r.u32("NumberOfPackets")?;
            let error_count = r.u32("ErrorCount")?;
            let count = usize::try_from(count).map_err(|_| Malformed("NumberOfPackets"))?;
            if count > r.remaining() / 12 {
                return Err(Malformed("NumberOfPackets"));
            }
            let mut packets = Vec::with_capacity(count);
            for _ in 0..count {
                packets.push(IsoPacket {
                    offset: r.u32("Offset")?,
                    length: r.u32("Length")?,
                    status: r.u32("Status")?,
                });
            }
            TsUrb::Isoch {
                pipe,
                flags,
                start_frame,
                error_count,
                packets,
            }
        }
        GET_DESCRIPTOR_FROM_DEVICE
        | SET_DESCRIPTOR_TO_DEVICE
        | GET_DESCRIPTOR_FROM_ENDPOINT
        | SET_DESCRIPTOR_TO_ENDPOINT
        | GET_DESCRIPTOR_FROM_INTERFACE
        | SET_DESCRIPTOR_TO_INTERFACE => TsUrb::Descriptor {
            index: r.u8("Index")?,
            descriptor_type: r.u8("DescriptorType")?,
            language: r.u16("LanguageId")?,
        },
        SET_FEATURE_TO_DEVICE
        | SET_FEATURE_TO_INTERFACE
        | SET_FEATURE_TO_ENDPOINT
        | SET_FEATURE_TO_OTHER
        | CLEAR_FEATURE_TO_DEVICE
        | CLEAR_FEATURE_TO_INTERFACE
        | CLEAR_FEATURE_TO_ENDPOINT
        | CLEAR_FEATURE_TO_OTHER => TsUrb::Feature {
            selector: r.u16("FeatureSelector")?,
            index: r.u16("Index")?,
        },
        GET_STATUS_FROM_DEVICE
        | GET_STATUS_FROM_INTERFACE
        | GET_STATUS_FROM_ENDPOINT
        | GET_STATUS_FROM_OTHER => TsUrb::GetStatus {
            index: r.u16("Index")?,
        },
        VENDOR_DEVICE | VENDOR_INTERFACE | VENDOR_ENDPOINT | VENDOR_OTHER | CLASS_DEVICE
        | CLASS_INTERFACE | CLASS_ENDPOINT | CLASS_OTHER => TsUrb::VendorOrClass {
            flags: r.u32("TransferFlags")?,
            reserved_bits: r.u8("RequestTypeReservedBits")?,
            request: r.u8("Request")?,
            value: r.u16("Value")?,
            index: r.u16("Index")?,
        },
        GET_CONFIGURATION => TsUrb::GetConfiguration,
        GET_INTERFACE => TsUrb::GetInterface {
            interface: r.u16("Interface")?,
        },
        GET_MS_FEATURE_DESCRIPTOR => {
            // Recipient is the byte's low five bits; the top three are
            // Padding1, ignored (2.2.9.15).
            let recipient = r.u8("Recipient")? & 0x1F;
            TsUrb::OsFeatureDescriptor {
                recipient,
                interface: r.u8("InterfaceNumber")?,
                page: r.u8("MS_PageIndex")?,
                feature: r.u16("MS_FeatureDescriptorIndex")?,
            }
        }
        _ => TsUrb::Unsupported,
    };
    Ok(urb)
}

/// The recipient a function names, as bmRequestType's low bits (USB 2.0
/// 9.3.1): device 0, interface 1, endpoint 2, other 3.
pub(crate) fn recipient(function: u16) -> u8 {
    match function {
        GET_DESCRIPTOR_FROM_INTERFACE
        | SET_DESCRIPTOR_TO_INTERFACE
        | SET_FEATURE_TO_INTERFACE
        | CLEAR_FEATURE_TO_INTERFACE
        | GET_STATUS_FROM_INTERFACE
        | VENDOR_INTERFACE
        | CLASS_INTERFACE => 1,
        GET_DESCRIPTOR_FROM_ENDPOINT
        | SET_DESCRIPTOR_TO_ENDPOINT
        | SET_FEATURE_TO_ENDPOINT
        | CLEAR_FEATURE_TO_ENDPOINT
        | GET_STATUS_FROM_ENDPOINT
        | VENDOR_ENDPOINT
        | CLASS_ENDPOINT => 2,
        SET_FEATURE_TO_OTHER
        | CLEAR_FEATURE_TO_OTHER
        | GET_STATUS_FROM_OTHER
        | VENDOR_OTHER
        | CLASS_OTHER => 3,
        _ => 0,
    }
}

/// A TS_USBD_PIPE_INFORMATION_RESULT (2.2.10.1.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PipeResult {
    pub(crate) max_packet: u16,
    pub(crate) endpoint: u8,
    pub(crate) interval: u8,
    pub(crate) pipe_type: u32,
    pub(crate) handle: u32,
    pub(crate) max_transfer: u32,
    pub(crate) flags: u32,
}

/// A TS_USBD_INTERFACE_INFORMATION_RESULT (2.2.10.1.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InterfaceResult {
    pub(crate) number: u8,
    pub(crate) alternate: u8,
    pub(crate) class: u8,
    pub(crate) subclass: u8,
    pub(crate) protocol: u8,
    pub(crate) handle: u32,
    pub(crate) pipes: Vec<PipeResult>,
}

impl InterfaceResult {
    /// Its Length: 16 bytes and 20 a pipe.
    pub(crate) fn len(&self) -> usize {
        16 + 20 * self.pipes.len()
    }

    fn write(&self, out: &mut Vec<u8>) {
        put_u16(out, len_u16(self.len()));
        out.push(self.number);
        out.push(self.alternate);
        out.push(self.class);
        out.push(self.subclass);
        out.push(self.protocol);
        out.push(0); // Padding
        put_u32(out, self.handle);
        put_u32(out, super::wire::len_u32(self.pipes.len()));
        for pipe in &self.pipes {
            put_u16(out, pipe.max_packet);
            out.push(pipe.endpoint);
            out.push(pipe.interval);
            put_u32(out, pipe.pipe_type);
            put_u32(out, pipe.handle);
            put_u32(out, pipe.max_transfer);
            put_u32(out, pipe.flags);
        }
    }
}

/// The largest TS_URB_RESULT: its Size is a `UINT16` (2.2.10.1.1).
pub(crate) const MAX_RESULT_LEN: usize = 0xFFFF;

/// TS_URB_RESULT_HEADER (2.2.10.1.1). Its Padding "can be set to any
/// value"; the client of 4.1.5's dump writes the URB function there, and so
/// does this one, so that dump is matched byte for byte.
fn put_result_header(out: &mut Vec<u8>, size: usize, function: u16, status: u32) {
    put_u16(out, len_u16(size));
    put_u16(out, function);
    put_u32(out, status);
}

/// A TS_URB_RESULT_HEADER alone, the result of every function 2.2.10 gives
/// no structure of its own.
pub(crate) fn plain_result(function: u16, status: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(8);
    put_result_header(&mut out, 8, function, status);
    out
}

/// TS_URB_SELECT_CONFIGURATION_RESULT (2.2.10.2). The caller keeps the
/// whole under [`MAX_RESULT_LEN`].
pub(crate) fn select_configuration_result(
    function: u16,
    status: u32,
    handle: u32,
    interfaces: &[InterfaceResult],
) -> Vec<u8> {
    let size = 16 + interfaces.iter().map(InterfaceResult::len).sum::<usize>();
    let mut out = Vec::with_capacity(size);
    put_result_header(&mut out, size, function, status);
    put_u32(&mut out, handle);
    put_u32(&mut out, super::wire::len_u32(interfaces.len()));
    for interface in interfaces {
        interface.write(&mut out);
    }
    out
}

/// TS_URB_SELECT_INTERFACE_RESULT (2.2.10.3).
pub(crate) fn select_interface_result(
    function: u16,
    status: u32,
    interface: &InterfaceResult,
) -> Vec<u8> {
    let size = 8 + interface.len();
    let mut out = Vec::with_capacity(size);
    put_result_header(&mut out, size, function, status);
    interface.write(&mut out);
    out
}

/// TS_URB_GET_CURRENT_FRAME_NUMBER_RESULT (2.2.10.4).
pub(crate) fn frame_number_result(function: u16, status: u32, frame: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(12);
    put_result_header(&mut out, 12, function, status);
    put_u32(&mut out, frame);
    out
}

/// TS_URB_ISOCH_TRANSFER_RESULT (2.2.10.5). The packets are bounded by the
/// request's, whose TS_URB Size is a `UINT16` as this one's.
pub(crate) fn isoch_result(
    function: u16,
    status: u32,
    start_frame: u32,
    error_count: u32,
    packets: &[IsoPacket],
) -> Vec<u8> {
    let size = 20 + 12 * packets.len();
    let mut out = Vec::with_capacity(size);
    put_result_header(&mut out, size, function, status);
    put_u32(&mut out, start_frame);
    put_u32(&mut out, super::wire::len_u32(packets.len()));
    put_u32(&mut out, error_count);
    for packet in packets {
        put_u32(&mut out, packet.offset);
        put_u32(&mut out, packet.length);
        put_u32(&mut out, packet.status);
    }
    out
}

/// The server's TS_URBs written, and the client's results read back.
#[cfg(test)]
pub(crate) mod peer {
    use super::*;

    fn header(out: &mut Vec<u8>, function: u16, request: u32, no_ack: bool) {
        put_u16(out, 0); // Size, set once the TS_URB is whole
        put_u16(out, function);
        put_u32(
            out,
            (request & 0x7FFF_FFFF) | if no_ack { 0x8000_0000 } else { 0 },
        );
    }

    fn finish(mut out: Vec<u8>) -> Vec<u8> {
        let size = len_u16(out.len()).to_le_bytes();
        out[..2].copy_from_slice(&size);
        out
    }

    fn put_interface(out: &mut Vec<u8>, interface: &InterfaceRequest) {
        put_u16(out, len_u16(12 + 12 * interface.pipes.len()));
        put_u16(out, len_u16(interface.pipes.len()));
        out.push(interface.number);
        out.push(interface.alternate);
        put_u16(out, 0);
        put_u32(out, super::super::wire::len_u32(interface.pipes.len()));
        for pipe in &interface.pipes {
            put_u16(out, pipe.max_packet);
            put_u16(out, 0);
            put_u32(out, pipe.max_transfer);
            put_u32(out, pipe.flags);
        }
    }

    /// A TS_URB of `function` with `body`, as the server writes it.
    pub(crate) fn urb(function: u16, request: u32, no_ack: bool, body: &TsUrb) -> Vec<u8> {
        let mut out = Vec::new();
        header(&mut out, function, request, no_ack);
        match body {
            TsUrb::SelectConfiguration { value, interfaces } => {
                out.push(u8::from(value.is_some()));
                out.extend([0; 3]);
                put_u32(&mut out, super::super::wire::len_u32(interfaces.len()));
                for interface in interfaces {
                    put_interface(&mut out, interface);
                }
                if let Some(value) = value {
                    out.extend([9, 2, 0x20, 0, 1, *value, 0, 0x80, 50]);
                }
            }
            TsUrb::SelectInterface {
                configuration,
                interface,
            } => {
                put_u32(&mut out, *configuration);
                put_interface(&mut out, interface);
            }
            TsUrb::Pipe { pipe } => put_u32(&mut out, *pipe),
            TsUrb::FrameNumber | TsUrb::GetConfiguration | TsUrb::Unsupported => {}
            TsUrb::Control {
                pipe,
                flags,
                timeout,
                setup,
            } => {
                put_u32(&mut out, *pipe);
                put_u32(&mut out, *flags);
                if let Some(timeout) = timeout {
                    put_u32(&mut out, *timeout);
                }
                out.extend(setup);
            }
            TsUrb::BulkOrInterrupt { pipe, flags } => {
                put_u32(&mut out, *pipe);
                put_u32(&mut out, *flags);
            }
            TsUrb::Isoch {
                pipe,
                flags,
                start_frame,
                error_count,
                packets,
            } => {
                put_u32(&mut out, *pipe);
                put_u32(&mut out, *flags);
                put_u32(&mut out, *start_frame);
                put_u32(&mut out, super::super::wire::len_u32(packets.len()));
                put_u32(&mut out, *error_count);
                for p in packets {
                    put_u32(&mut out, p.offset);
                    put_u32(&mut out, p.length);
                    put_u32(&mut out, p.status);
                }
            }
            TsUrb::Descriptor {
                index,
                descriptor_type,
                language,
            } => {
                out.push(*index);
                out.push(*descriptor_type);
                put_u16(&mut out, *language);
            }
            TsUrb::Feature { selector, index } => {
                put_u16(&mut out, *selector);
                put_u16(&mut out, *index);
            }
            TsUrb::GetStatus { index } => {
                put_u16(&mut out, *index);
                put_u16(&mut out, 0);
            }
            TsUrb::VendorOrClass {
                flags,
                reserved_bits,
                request,
                value,
                index,
            } => {
                put_u32(&mut out, *flags);
                out.push(*reserved_bits);
                out.push(*request);
                put_u16(&mut out, *value);
                put_u16(&mut out, *index);
                put_u16(&mut out, 0);
            }
            TsUrb::GetInterface { interface } => {
                put_u16(&mut out, *interface);
                put_u16(&mut out, 0);
            }
            TsUrb::OsFeatureDescriptor {
                recipient,
                interface,
                page,
                feature,
            } => {
                out.push(*recipient);
                out.push(*interface);
                out.push(*page);
                put_u16(&mut out, *feature);
                out.extend([0; 3]);
            }
        }
        finish(out)
    }

    /// A TS_URB_RESULT read back: its header and what follows it.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct Result_ {
        pub(crate) function: u16,
        pub(crate) status: u32,
        pub(crate) rest: Vec<u8>,
    }

    pub(crate) fn read_result(bytes: &[u8]) -> Result_ {
        let mut r = Reader::new(bytes);
        let size = r.u16("Size").unwrap();
        assert_eq!(
            usize::from(size),
            bytes.len(),
            "a result's Size is its length"
        );
        let function = r.u16("Padding").unwrap();
        let status = r.u32("UsbdStatus").unwrap();
        Result_ {
            function,
            status,
            rest: r.rest().to_vec(),
        }
    }

    /// A TS_URB_SELECT_CONFIGURATION_RESULT's handle and interfaces.
    pub(crate) fn read_select_configuration(rest: &[u8]) -> (u32, Vec<InterfaceResult>) {
        let mut r = Reader::new(rest);
        let handle = r.u32("ConfigurationHandle").unwrap();
        let count = r.u32("NumInterfaces").unwrap();
        let interfaces = (0..count).map(|_| read_interface_result(&mut r)).collect();
        assert_eq!(r.remaining(), 0);
        (handle, interfaces)
    }

    pub(crate) fn read_interface_result(r: &mut Reader<'_>) -> InterfaceResult {
        let length = r.u16("Length").unwrap();
        let number = r.u8("InterfaceNumber").unwrap();
        let alternate = r.u8("AlternateSetting").unwrap();
        let class = r.u8("Class").unwrap();
        let subclass = r.u8("SubClass").unwrap();
        let protocol = r.u8("Protocol").unwrap();
        let _ = r.u8("Padding").unwrap();
        let handle = r.u32("InterfaceHandle").unwrap();
        let count = r.u32("NumberOfPipes").unwrap();
        let pipes: Vec<PipeResult> = (0..count)
            .map(|_| PipeResult {
                max_packet: r.u16("MaximumPacketSize").unwrap(),
                endpoint: r.u8("EndpointAddress").unwrap(),
                interval: r.u8("Interval").unwrap(),
                pipe_type: r.u32("PipeType").unwrap(),
                handle: r.u32("PipeHandle").unwrap(),
                max_transfer: r.u32("MaximumTransferSize").unwrap(),
                flags: r.u32("PipeFlags").unwrap(),
            })
            .collect();
        assert_eq!(usize::from(length), 16 + 20 * pipes.len());
        InterfaceResult {
            number,
            alternate,
            class,
            subclass,
            protocol,
            handle,
            pipes,
        }
    }

    /// A TS_URB_ISOCH_TRANSFER_RESULT's StartFrame, ErrorCount and packets.
    pub(crate) fn read_isoch(rest: &[u8]) -> (u32, u32, Vec<IsoPacket>) {
        let mut r = Reader::new(rest);
        let start = r.u32("StartFrame").unwrap();
        let count = r.u32("NumberOfPackets").unwrap();
        let errors = r.u32("ErrorCount").unwrap();
        let packets = (0..count)
            .map(|_| IsoPacket {
                offset: r.u32("Offset").unwrap(),
                length: r.u32("Length").unwrap(),
                status: r.u32("Status").unwrap(),
            })
            .collect();
        assert_eq!(r.remaining(), 0);
        (start, errors, packets)
    }
}

#[cfg(test)]
mod tests {
    use super::peer::{read_result, urb};
    use super::*;
    use proptest::prelude::*;

    fn read(bytes: &[u8]) -> (UrbHeader, TsUrb) {
        let mut r = Reader::new(bytes);
        let header = read_header(&mut r).unwrap();
        (header, read_body(&header, &mut r).unwrap())
    }

    /// 4.1.4's TS_URB: a bulk read on pipe 0xffff0002, request 2.
    #[test]
    fn the_annotated_bulk_urb_reads() {
        let bytes = [
            0x10, 0x00, 0x09, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x00, 0xff, 0xff, 0x03, 0x00,
            0x00, 0x00,
        ];
        let (header, body) = read(&bytes);
        assert_eq!(
            header,
            UrbHeader {
                size: 16,
                function: BULK_OR_INTERRUPT_TRANSFER,
                request: 2,
                no_ack: false
            }
        );
        assert_eq!(
            body,
            TsUrb::BulkOrInterrupt {
                pipe: 0xffff_0002,
                flags: 3
            }
        );
    }

    /// 4.1.5's TS_URB_RESULT: Size 8, `09 00` in the padding, success.
    #[test]
    fn the_plain_result_is_the_annotated_one() {
        assert_eq!(
            plain_result(BULK_OR_INTERRUPT_TRANSFER, USBD_STATUS_SUCCESS),
            [0x08, 0x00, 0x09, 0x00, 0, 0, 0, 0]
        );
    }

    #[test]
    fn no_ack_is_the_top_bit_of_the_request_field() {
        let bytes = urb(
            ISOCH_TRANSFER,
            5,
            true,
            &TsUrb::Isoch {
                pipe: 1,
                flags: 0,
                start_frame: 0,
                error_count: 0,
                packets: vec![],
            },
        );
        assert_eq!(&bytes[4..8], &[5, 0, 0, 0x80]);
        let (header, _) = read(&bytes);
        assert!(header.no_ack);
        assert_eq!(header.request, 5);
    }

    #[test]
    fn select_configuration_reads_its_value_from_the_descriptor() {
        let body = TsUrb::SelectConfiguration {
            value: Some(3),
            interfaces: vec![InterfaceRequest {
                number: 0,
                alternate: 0,
                pipes: vec![PipeRequest {
                    max_packet: 64,
                    max_transfer: 0x1000,
                    flags: 0,
                }],
            }],
        };
        let bytes = urb(SELECT_CONFIGURATION, 1, false, &body);
        assert_eq!(read(&bytes).1, body);
        // ConfigurationDescriptorIsValid 0: no descriptor follows.
        let unconfigure = TsUrb::SelectConfiguration {
            value: None,
            interfaces: vec![],
        };
        assert_eq!(
            read(&urb(SELECT_CONFIGURATION, 1, false, &unconfigure)).1,
            unconfigure
        );
    }

    #[test]
    fn a_count_past_the_bytes_is_refused_before_allocating() {
        let mut bytes = vec![0, 0, 0x0A, 0, 1, 0, 0, 0];
        for field in [1u32, 0, 0, u32::MAX, 0] {
            bytes.extend(field.to_le_bytes());
        }
        let mut r = Reader::new(&bytes);
        let header = read_header(&mut r).unwrap();
        assert_eq!(
            read_body(&header, &mut r),
            Err(Malformed("NumberOfPackets"))
        );
    }

    #[test]
    fn the_os_feature_recipient_drops_the_padding_bits() {
        let body = TsUrb::OsFeatureDescriptor {
            recipient: 0xE1,
            interface: 2,
            page: 0,
            feature: 4,
        };
        let (_, read_back) = read(&urb(GET_MS_FEATURE_DESCRIPTOR, 1, false, &body));
        assert_eq!(
            read_back,
            TsUrb::OsFeatureDescriptor {
                recipient: 1,
                interface: 2,
                page: 0,
                feature: 4
            }
        );
    }

    #[test]
    fn results_carry_their_size_and_function() {
        let r = read_result(&frame_number_result(GET_CURRENT_FRAME_NUMBER, 0, 77));
        assert_eq!(r.function, GET_CURRENT_FRAME_NUMBER);
        assert_eq!(r.rest, 77u32.to_le_bytes());
        let interface = InterfaceResult {
            number: 1,
            alternate: 2,
            class: 0xff,
            subclass: 0,
            protocol: 0,
            handle: 9,
            pipes: vec![PipeResult {
                max_packet: 512,
                endpoint: 0x81,
                interval: 0,
                pipe_type: 2,
                handle: 10,
                max_transfer: 0x1000,
                flags: 0,
            }],
        };
        let r = read_result(&select_configuration_result(
            SELECT_CONFIGURATION,
            0,
            5,
            std::slice::from_ref(&interface),
        ));
        assert_eq!(
            peer::read_select_configuration(&r.rest),
            (5, vec![interface.clone()])
        );
        let r = read_result(&select_interface_result(SELECT_INTERFACE, 0, &interface));
        assert_eq!(
            peer::read_interface_result(&mut Reader::new(&r.rest)),
            interface
        );
        let packets = [IsoPacket {
            offset: 0,
            length: 3,
            status: 0,
        }];
        let r = read_result(&isoch_result(ISOCH_TRANSFER, 0, 100, 0, &packets));
        assert_eq!(peer::read_isoch(&r.rest), (100, 0, packets.to_vec()));
    }

    fn interface_strategy() -> impl Strategy<Value = InterfaceRequest> {
        (
            any::<u8>(),
            any::<u8>(),
            prop::collection::vec((any::<u16>(), any::<u32>(), any::<u32>()), 0..4),
        )
            .prop_map(|(number, alternate, pipes)| InterfaceRequest {
                number,
                alternate,
                pipes: pipes
                    .into_iter()
                    .map(|(max_packet, max_transfer, flags)| PipeRequest {
                        max_packet,
                        max_transfer,
                        flags,
                    })
                    .collect(),
            })
    }

    fn urb_strategy() -> impl Strategy<Value = (u16, TsUrb)> {
        let setup = prop::array::uniform8(any::<u8>());
        prop_oneof![
            (
                prop::option::of(any::<u8>()),
                prop::collection::vec(interface_strategy(), 0..3)
            )
                .prop_map(|(value, interfaces)| (
                    SELECT_CONFIGURATION,
                    TsUrb::SelectConfiguration { value, interfaces }
                )),
            (any::<u32>(), interface_strategy()).prop_map(|(configuration, interface)| (
                SELECT_INTERFACE,
                TsUrb::SelectInterface {
                    configuration,
                    interface
                }
            )),
            (
                prop::sample::select(vec![
                    ABORT_PIPE,
                    SYNC_RESET_PIPE_AND_CLEAR_STALL,
                    SYNC_RESET_PIPE,
                    SYNC_CLEAR_STALL
                ]),
                any::<u32>()
            )
                .prop_map(|(f, pipe)| (f, TsUrb::Pipe { pipe })),
            Just((GET_CURRENT_FRAME_NUMBER, TsUrb::FrameNumber)),
            (any::<u32>(), any::<u32>(), setup).prop_map(|(pipe, flags, setup)| (
                CONTROL_TRANSFER,
                TsUrb::Control {
                    pipe,
                    flags,
                    timeout: None,
                    setup
                }
            )),
            (any::<u32>(), any::<u32>(), any::<u32>(), setup).prop_map(
                |(pipe, flags, t, setup)| (
                    CONTROL_TRANSFER_EX,
                    TsUrb::Control {
                        pipe,
                        flags,
                        timeout: Some(t),
                        setup
                    }
                )
            ),
            (any::<u32>(), any::<u32>()).prop_map(|(pipe, flags)| (
                BULK_OR_INTERRUPT_TRANSFER,
                TsUrb::BulkOrInterrupt { pipe, flags }
            )),
            (
                any::<u32>(),
                any::<u32>(),
                any::<u32>(),
                any::<u32>(),
                prop::collection::vec((any::<u32>(), any::<u32>(), any::<u32>()), 0..5)
            )
                .prop_map(|(pipe, flags, start_frame, error_count, p)| (
                    ISOCH_TRANSFER,
                    TsUrb::Isoch {
                        pipe,
                        flags,
                        start_frame,
                        error_count,
                        packets: p
                            .into_iter()
                            .map(|(offset, length, status)| IsoPacket {
                                offset,
                                length,
                                status
                            })
                            .collect(),
                    }
                )),
            (
                prop::sample::select(vec![
                    GET_DESCRIPTOR_FROM_DEVICE,
                    SET_DESCRIPTOR_TO_INTERFACE,
                    GET_DESCRIPTOR_FROM_ENDPOINT
                ]),
                any::<u8>(),
                any::<u8>(),
                any::<u16>()
            )
                .prop_map(|(f, index, descriptor_type, language)| (
                    f,
                    TsUrb::Descriptor {
                        index,
                        descriptor_type,
                        language
                    }
                )),
            (
                prop::sample::select(vec![
                    SET_FEATURE_TO_DEVICE,
                    CLEAR_FEATURE_TO_ENDPOINT,
                    SET_FEATURE_TO_OTHER
                ]),
                any::<u16>(),
                any::<u16>()
            )
                .prop_map(|(f, selector, index)| (f, TsUrb::Feature { selector, index })),
            (
                prop::sample::select(vec![GET_STATUS_FROM_DEVICE, GET_STATUS_FROM_OTHER]),
                any::<u16>()
            )
                .prop_map(|(f, index)| (f, TsUrb::GetStatus { index })),
            (
                prop::sample::select(vec![VENDOR_DEVICE, CLASS_INTERFACE, VENDOR_OTHER]),
                any::<u32>(),
                any::<u8>(),
                any::<u8>(),
                any::<u16>(),
                any::<u16>()
            )
                .prop_map(|(f, flags, reserved_bits, request, value, index)| (
                    f,
                    TsUrb::VendorOrClass {
                        flags,
                        reserved_bits,
                        request,
                        value,
                        index
                    }
                )),
            Just((GET_CONFIGURATION, TsUrb::GetConfiguration)),
            any::<u16>().prop_map(|interface| (GET_INTERFACE, TsUrb::GetInterface { interface })),
            (0u8..32, any::<u8>(), any::<u8>(), any::<u16>()).prop_map(
                |(recipient, interface, page, feature)| (
                    GET_MS_FEATURE_DESCRIPTOR,
                    TsUrb::OsFeatureDescriptor {
                        recipient,
                        interface,
                        page,
                        feature
                    }
                )
            ),
            Just((0x0003, TsUrb::Unsupported)),
        ]
    }

    proptest! {
        #[test]
        fn every_ts_urb_reads_back_as_the_server_wrote_it(
            (function, body) in urb_strategy(),
            request in 0u32..0x8000_0000,
            no_ack: bool,
        ) {
            let bytes = urb(function, request, no_ack, &body);
            let mut r = Reader::new(&bytes);
            let header = read_header(&mut r).unwrap();
            prop_assert_eq!(header, UrbHeader { size: len_u16(bytes.len()), function, request, no_ack });
            prop_assert_eq!(read_body(&header, &mut r).unwrap(), body);
        }

        #[test]
        fn a_ts_urb_of_any_bytes_reads_or_refuses(function: u16, bytes in prop::collection::vec(any::<u8>(), 0..96)) {
            let mut r = Reader::new(&bytes);
            let header = UrbHeader { size: 0, function, request: 0, no_ack: false };
            let _ = read_body(&header, &mut r);
            let _ = read_header(&mut Reader::new(&bytes));
        }
    }
}
