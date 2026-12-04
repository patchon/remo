//! The messages of MS-RDPEUSB 2.2 but the TS_URBs (`urb.rs`): the server's
//! read, the client's written, and under `cfg(test)` the other direction of
//! each, for round trips and for the hub's tests to play the server.

use super::wire::{
    len_u32, put_u32, Header, Mask, Parsed, Reader, ADD_DEVICE, ADD_VIRTUAL_CHANNEL,
    CANCEL_REQUEST, CAPABILITIES_INTERFACE, CHANNEL_CREATED, CLIENT_NOTIFICATION_INTERFACE,
    DEVICE_SINK_INTERFACE, INTERNAL_IO_CONTROL, IOCONTROL_COMPLETION, IO_CONTROL,
    QUERY_DEVICE_TEXT, REGISTER_REQUEST_CALLBACK, RETRACT_DEVICE, RIM_CAPABILITY_VERSION_01,
    TRANSFER_IN_REQUEST, TRANSFER_OUT_REQUEST, URB_COMPLETION, URB_COMPLETION_NO_DATA,
};

/// RIM_EXCHANGE_CAPABILITY_REQUEST after its header (2.2.3.1): the server's
/// CapabilityValue.
pub(crate) fn read_capability_request(r: &mut Reader<'_>) -> Parsed<u32> {
    r.u32("CapabilityValue")
}

/// CHANNEL_CREATED after its header (2.2.5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ChannelCreated {
    pub(crate) major: u32,
    pub(crate) minor: u32,
    pub(crate) capabilities: u32,
}

pub(crate) fn read_channel_created(r: &mut Reader<'_>) -> Parsed<ChannelCreated> {
    Ok(ChannelCreated {
        major: r.u32("MajorVersion")?,
        minor: r.u32("MinorVersion")?,
        capabilities: r.u32("Capabilities")?,
    })
}

/// A request of the server's on a USB device interface (2.2.6), its
/// header read.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum DeviceRequest<'a> {
    /// CANCEL_REQUEST (2.2.6.1).
    Cancel { request: u32 },
    /// REGISTER_REQUEST_CALLBACK (2.2.6.2): the request completion
    /// interface, or none when NumRequestCompletion is 0.
    RegisterCallback { completion: Option<u32> },
    /// IO_CONTROL (2.2.6.3) or INTERNAL_IO_CONTROL (2.2.6.4).
    IoControl {
        internal: bool,
        code: u32,
        input: &'a [u8],
        output_size: u32,
        request: u32,
    },
    /// QUERY_DEVICE_TEXT (2.2.6.5).
    QueryText { text_type: u32, locale: u32 },
    /// TRANSFER_IN_REQUEST (2.2.6.7): the TS_URB's bytes and the most the
    /// server takes back.
    TransferIn { urb: &'a [u8], output_size: u32 },
    /// TRANSFER_OUT_REQUEST (2.2.6.8): the TS_URB's bytes and what goes to
    /// the device.
    TransferOut { urb: &'a [u8], data: &'a [u8] },
    /// RETRACT_DEVICE (2.2.6.9).
    Retract { reason: u32 },
}

impl std::fmt::Debug for DeviceRequest<'_> {
    /// Lengths alone: a transfer's bytes are the person's.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancel { request } => write!(f, "Cancel({request})"),
            Self::RegisterCallback { completion } => write!(f, "RegisterCallback({completion:?})"),
            Self::IoControl {
                internal,
                code,
                input,
                output_size,
                request,
            } => write!(
                f,
                "IoControl(internal {internal}, 0x{code:08x}, {} bytes in, {output_size} out, request {request})",
                input.len()
            ),
            Self::QueryText { text_type, locale } => {
                write!(f, "QueryText({text_type}, locale 0x{locale:x})")
            }
            Self::TransferIn { urb, output_size } => {
                write!(f, "TransferIn({} byte TS_URB, {output_size} out)", urb.len())
            }
            Self::TransferOut { urb, data } => write!(
                f,
                "TransferOut({} byte TS_URB, {} bytes)",
                urb.len(),
                data.len()
            ),
            Self::Retract { reason } => write!(f, "Retract({reason})"),
        }
    }
}

/// The body of a request on a USB device interface, by its FunctionId;
/// `None` for a function 2.2.1 does not give that interface.
pub(crate) fn read_device_request<'a>(
    function: u32,
    r: &mut Reader<'a>,
) -> Parsed<Option<DeviceRequest<'a>>> {
    let request = match function {
        CANCEL_REQUEST => DeviceRequest::Cancel {
            request: r.u32("RequestId")?,
        },
        REGISTER_REQUEST_CALLBACK => {
            let count = r.u32("NumRequestCompletion")?;
            // 2.2.6.2 gives one RequestCompletion field whenever the count is
            // 1 or more; a larger count still carries one.
            let completion = if count == 0 {
                None
            } else {
                Some(r.u32("RequestCompletion")?)
            };
            DeviceRequest::RegisterCallback { completion }
        }
        IO_CONTROL | INTERNAL_IO_CONTROL => {
            let code = r.u32("IoControlCode")?;
            let input_size = r.u32("InputBufferSize")?;
            let input = r.bytes_u32(input_size, "InputBuffer")?;
            DeviceRequest::IoControl {
                internal: function == INTERNAL_IO_CONTROL,
                code,
                input,
                output_size: r.u32("OutputBufferSize")?,
                request: r.u32("RequestId")?,
            }
        }
        QUERY_DEVICE_TEXT => DeviceRequest::QueryText {
            text_type: r.u32("TextType")?,
            locale: r.u32("LocaleId")?,
        },
        TRANSFER_IN_REQUEST => {
            let size = r.u32("CbTsUrb")?;
            let urb = r.bytes_u32(size, "TsUrb")?;
            DeviceRequest::TransferIn {
                urb,
                output_size: r.u32("OutputBufferSize")?,
            }
        }
        TRANSFER_OUT_REQUEST => {
            let size = r.u32("CbTsUrb")?;
            let urb = r.bytes_u32(size, "TsUrb")?;
            let data_size = r.u32("OutputBufferSize")?;
            let data = r.bytes_u32(data_size, "OutputBuffer")?;
            DeviceRequest::TransferOut { urb, data }
        }
        RETRACT_DEVICE => DeviceRequest::Retract {
            reason: r.u32("Reason")?,
        },
        _ => return Ok(None),
    };
    Ok(Some(request))
}

/// RIM_EXCHANGE_CAPABILITY_RESPONSE (2.2.3.2): the request's InterfaceId
/// and MessageId, no FunctionId (a response), our capability and S_OK.
pub(crate) fn capability_response(message: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(16);
    Header {
        interface: CAPABILITIES_INTERFACE,
        mask: Mask::None,
        message,
        function: None,
    }
    .write(&mut out);
    put_u32(&mut out, RIM_CAPABILITY_VERSION_01);
    put_u32(&mut out, 0);
    out
}

/// The client's CHANNEL_CREATED (2.2.5.1): version 1.0, no capabilities,
/// as 4.1.1's dump.
pub(crate) fn channel_created(message: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(24);
    Header::proxy(CLIENT_NOTIFICATION_INTERFACE, message, CHANNEL_CREATED).write(&mut out);
    put_u32(&mut out, 1);
    put_u32(&mut out, 0);
    put_u32(&mut out, 0);
    out
}

/// ADD_VIRTUAL_CHANNEL (2.2.4.1): a header and nothing more.
pub(crate) fn add_virtual_channel(message: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(12);
    Header::proxy(DEVICE_SINK_INTERFACE, message, ADD_VIRTUAL_CHANNEL).write(&mut out);
    out
}

/// USB_DEVICE_CAPABILITIES (2.2.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Capabilities {
    pub(crate) bus_interface_version: u32,
    pub(crate) usbdi_version: u32,
    pub(crate) supported_usb_version: u32,
    pub(crate) high_speed: bool,
    pub(crate) no_ack_isoch_jitter_ms: u32,
}

/// What ADD_DEVICE says of a device (2.2.4.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AddDevice {
    pub(crate) usb_device: u32,
    pub(crate) instance_id: String,
    pub(crate) hardware_ids: Vec<String>,
    pub(crate) compatibility_ids: Vec<String>,
    pub(crate) container_id: String,
    pub(crate) capabilities: Capabilities,
}

/// Appends a null-terminated UTF-16LE string with its count of characters
/// first, the null counted (2.2.4.2's cchDeviceInstanceId).
fn put_counted_string(out: &mut Vec<u8>, text: &str) {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    put_u32(out, len_u32(units.len()));
    for unit in units {
        out.extend_from_slice(&unit.to_le_bytes());
    }
}

/// Appends a multisz string (1.1) with its count of characters first, every
/// null counted; an empty list is a count of 0 and no buffer (2.2.4.2:
/// "the HardwareIds buffer MUST NOT be present").
fn put_counted_multisz(out: &mut Vec<u8>, list: &[String]) {
    if list.is_empty() {
        put_u32(out, 0);
        return;
    }
    let units: Vec<u16> = list
        .iter()
        .flat_map(|s| s.encode_utf16().chain([0]))
        .chain([0])
        .collect();
    put_u32(out, len_u32(units.len()));
    for unit in units {
        out.extend_from_slice(&unit.to_le_bytes());
    }
}

/// ADD_DEVICE (2.2.4.2) on the device sink, with USB_DEVICE_CAPABILITIES
/// (2.2.11) last.
pub(crate) fn add_device(message: u32, device: &AddDevice) -> Vec<u8> {
    let mut out = Vec::with_capacity(256);
    Header::proxy(DEVICE_SINK_INTERFACE, message, ADD_DEVICE).write(&mut out);
    put_u32(&mut out, 1); // NumUsbDevice, "MUST be set to 0x00000001"
    put_u32(&mut out, device.usb_device);
    put_counted_string(&mut out, &device.instance_id);
    put_counted_multisz(&mut out, &device.hardware_ids);
    put_counted_multisz(&mut out, &device.compatibility_ids);
    put_counted_string(&mut out, &device.container_id);
    let caps = device.capabilities;
    put_u32(&mut out, 28); // CbSize, "This value MUST be 28"
    put_u32(&mut out, caps.bus_interface_version);
    put_u32(&mut out, caps.usbdi_version);
    put_u32(&mut out, caps.supported_usb_version);
    put_u32(&mut out, 0); // HcdCapabilities, "MUST always be zero"
    put_u32(&mut out, u32::from(caps.high_speed));
    put_u32(&mut out, caps.no_ack_isoch_jitter_ms);
    out
}

/// QUERY_DEVICE_TEXT_RSP (2.2.6.6): the request's InterfaceId and
/// MessageId, as a response, the text null-terminated and counted.
pub(crate) fn query_text_response(
    interface: u32,
    message: u32,
    text: &str,
    hresult: u32,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + 2 * text.len());
    Header {
        interface,
        mask: Mask::Stub,
        message,
        function: None,
    }
    .write(&mut out);
    put_counted_string(&mut out, text);
    put_u32(&mut out, hresult);
    out
}

/// IOCONTROL_COMPLETION (2.2.7.1) on the request completion interface.
/// `output` is the OutputBuffer; Information is passed apart because
/// 2.2.7.1 has it differ from the buffer's size when the buffer was too
/// small.
pub(crate) fn iocontrol_completion(
    completion: u32,
    message: u32,
    request: u32,
    hresult: u32,
    information: u32,
    output: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(28 + output.len());
    Header::proxy(completion, message, IOCONTROL_COMPLETION).write(&mut out);
    put_u32(&mut out, request);
    put_u32(&mut out, hresult);
    put_u32(&mut out, information);
    put_u32(&mut out, len_u32(output.len()));
    out.extend_from_slice(output);
    out
}

/// URB_COMPLETION (2.2.7.2): a TS_URB_RESULT and the data read.
pub(crate) fn urb_completion(
    completion: u32,
    message: u32,
    request: u32,
    result: &[u8],
    hresult: u32,
    output: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(28 + result.len() + output.len());
    Header::proxy(completion, message, URB_COMPLETION).write(&mut out);
    put_u32(&mut out, request);
    put_u32(&mut out, len_u32(result.len()));
    out.extend_from_slice(result);
    put_u32(&mut out, hresult);
    put_u32(&mut out, len_u32(output.len()));
    out.extend_from_slice(output);
    out
}

/// URB_COMPLETION_NO_DATA (2.2.7.3): a TS_URB_RESULT and, for an OUT
/// transfer, how many bytes went (0 for an IN one).
pub(crate) fn urb_completion_no_data(
    completion: u32,
    message: u32,
    request: u32,
    result: &[u8],
    hresult: u32,
    output_size: u32,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(28 + result.len());
    Header::proxy(completion, message, URB_COMPLETION_NO_DATA).write(&mut out);
    put_u32(&mut out, request);
    put_u32(&mut out, len_u32(result.len()));
    out.extend_from_slice(result);
    put_u32(&mut out, hresult);
    put_u32(&mut out, output_size);
    out
}

/// The failure packet MS-RDPEXPS 3.1.5.1 asks for a FunctionId the receiver
/// does not know, and the failure QI_RSP of 3.1.5.2.1.2 (a QI_RSP without
/// NewInterfaceId): the request's InterfaceId and MessageId alone. It is a
/// response, so its mask is `STREAM_ID_STUB`, but on the capabilities
/// interface, whose every message is `STREAM_ID_NONE` (2.2.1).
pub(crate) fn failure_response(interface: u32, message: u32) -> Vec<u8> {
    let mask = if interface == CAPABILITIES_INTERFACE {
        Mask::None
    } else {
        Mask::Stub
    };
    let mut out = Vec::with_capacity(8);
    Header {
        interface,
        mask,
        message,
        function: None,
    }
    .write(&mut out);
    out
}

/// The server's side of each message, and the client's messages read back:
/// what the hub's tests play and check.
#[cfg(test)]
pub(crate) mod peer {
    use super::super::wire::{
        Header, Mask, Reader, CHANNEL_CREATED, RIMCALL_QUERYINTERFACE, RIMCALL_RELEASE,
        RIM_EXCHANGE_CAPABILITY_REQUEST, SERVER_NOTIFICATION_INTERFACE,
    };
    use super::*;

    pub(crate) fn capability_request(message: u32, capability: u32) -> Vec<u8> {
        let mut out = Vec::new();
        Header {
            interface: CAPABILITIES_INTERFACE,
            mask: Mask::None,
            message,
            function: Some(RIM_EXCHANGE_CAPABILITY_REQUEST),
        }
        .write(&mut out);
        put_u32(&mut out, capability);
        out
    }

    pub(crate) fn server_channel_created(message: u32, created: ChannelCreated) -> Vec<u8> {
        let mut out = Vec::new();
        Header::proxy(SERVER_NOTIFICATION_INTERFACE, message, CHANNEL_CREATED).write(&mut out);
        put_u32(&mut out, created.major);
        put_u32(&mut out, created.minor);
        put_u32(&mut out, created.capabilities);
        out
    }

    /// IFACE_RELEASE (MS-RDPEXPS 2.2.2.2).
    pub(crate) fn release(interface: u32, mask: Mask, message: u32) -> Vec<u8> {
        let mut out = Vec::new();
        Header {
            interface,
            mask,
            message,
            function: Some(RIMCALL_RELEASE),
        }
        .write(&mut out);
        out
    }

    /// QI_REQ (MS-RDPEXPS 2.2.2.1.1).
    pub(crate) fn query_interface(interface: u32, message: u32) -> Vec<u8> {
        let mut out = Vec::new();
        Header::proxy(interface, message, RIMCALL_QUERYINTERFACE).write(&mut out);
        out.extend_from_slice(&[0x5a; 16]);
        out
    }

    /// A request on a USB device interface.
    pub(crate) fn device_request(
        interface: u32,
        message: u32,
        request: &DeviceRequest<'_>,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        let function = match request {
            DeviceRequest::Cancel { .. } => CANCEL_REQUEST,
            DeviceRequest::RegisterCallback { .. } => REGISTER_REQUEST_CALLBACK,
            DeviceRequest::IoControl {
                internal: false, ..
            } => IO_CONTROL,
            DeviceRequest::IoControl { internal: true, .. } => INTERNAL_IO_CONTROL,
            DeviceRequest::QueryText { .. } => QUERY_DEVICE_TEXT,
            DeviceRequest::TransferIn { .. } => TRANSFER_IN_REQUEST,
            DeviceRequest::TransferOut { .. } => TRANSFER_OUT_REQUEST,
            DeviceRequest::Retract { .. } => RETRACT_DEVICE,
        };
        Header::proxy(interface, message, function).write(&mut out);
        match *request {
            DeviceRequest::Cancel { request } => put_u32(&mut out, request),
            DeviceRequest::RegisterCallback { completion } => match completion {
                Some(id) => {
                    put_u32(&mut out, 1);
                    put_u32(&mut out, id);
                }
                None => put_u32(&mut out, 0),
            },
            DeviceRequest::IoControl {
                code,
                input,
                output_size,
                request,
                ..
            } => {
                put_u32(&mut out, code);
                put_u32(&mut out, len_u32(input.len()));
                out.extend_from_slice(input);
                put_u32(&mut out, output_size);
                put_u32(&mut out, request);
            }
            DeviceRequest::QueryText { text_type, locale } => {
                put_u32(&mut out, text_type);
                put_u32(&mut out, locale);
            }
            DeviceRequest::TransferIn { urb, output_size } => {
                put_u32(&mut out, len_u32(urb.len()));
                out.extend_from_slice(urb);
                put_u32(&mut out, output_size);
            }
            DeviceRequest::TransferOut { urb, data } => {
                put_u32(&mut out, len_u32(urb.len()));
                out.extend_from_slice(urb);
                put_u32(&mut out, len_u32(data.len()));
                out.extend_from_slice(data);
            }
            DeviceRequest::Retract { reason } => put_u32(&mut out, reason),
        }
        out
    }

    /// A message of the client's, read back.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) enum ClientMessage {
        CapabilityResponse {
            message: u32,
            capability: u32,
            result: u32,
        },
        ChannelCreated {
            message: u32,
            created: ChannelCreated,
        },
        AddVirtualChannel {
            message: u32,
        },
        AddDevice {
            message: u32,
            device: AddDevice,
        },
        QueryTextResponse {
            interface: u32,
            message: u32,
            text: String,
            hresult: u32,
        },
        IoCompletion {
            interface: u32,
            message: u32,
            request: u32,
            hresult: u32,
            information: u32,
            output: Vec<u8>,
        },
        UrbCompletion {
            interface: u32,
            message: u32,
            request: u32,
            result: Vec<u8>,
            hresult: u32,
            output: Vec<u8>,
        },
        UrbCompletionNoData {
            interface: u32,
            message: u32,
            request: u32,
            result: Vec<u8>,
            hresult: u32,
            output_size: u32,
        },
        Failure {
            interface: u32,
            mask: Mask,
            message: u32,
        },
    }

    fn counted_units(r: &mut Reader<'_>) -> Vec<u16> {
        let count = r.u32("count").unwrap();
        (0..count).map(|_| r.u16("unit").unwrap()).collect()
    }

    fn string_of(units: &[u16]) -> String {
        assert_eq!(units.last(), Some(&0), "a counted string ends in its null");
        String::from_utf16(&units[..units.len() - 1]).unwrap()
    }

    fn multisz_of(units: &[u16]) -> Vec<String> {
        if units.is_empty() {
            return Vec::new();
        }
        assert!(units.ends_with(&[0, 0]), "a multisz ends in two nulls");
        units[..units.len() - 1]
            .split(|&u| u == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf16(s).unwrap())
            .collect()
    }

    /// Reads one message the client sent, asserting it is whole and that
    /// nothing follows it.
    pub(crate) fn read_client(bytes: &[u8]) -> ClientMessage {
        let mut r = Reader::new(bytes);
        let field = r.u32("InterfaceId").unwrap();
        let interface = field & super::super::wire::INTERFACE_ID_MASK;
        let mask = match field >> 30 {
            0 => Mask::None,
            1 => Mask::Proxy,
            2 => Mask::Stub,
            _ => Mask::Undefined,
        };
        let message = r.u32("MessageId").unwrap();
        let read = match (interface, mask) {
            (CAPABILITIES_INTERFACE, Mask::None) if r.remaining() == 0 => ClientMessage::Failure {
                interface,
                mask,
                message,
            },
            (CAPABILITIES_INTERFACE, Mask::None) => ClientMessage::CapabilityResponse {
                message,
                capability: r.u32("CapabilityValue").unwrap(),
                result: r.u32("Result").unwrap(),
            },
            (_, Mask::Stub) if r.remaining() == 0 => ClientMessage::Failure {
                interface,
                mask,
                message,
            },
            (_, Mask::Stub) => {
                let text = string_of(&counted_units(&mut r));
                ClientMessage::QueryTextResponse {
                    interface,
                    message,
                    text,
                    hresult: r.u32("HResult").unwrap(),
                }
            }
            (CLIENT_NOTIFICATION_INTERFACE, Mask::Proxy) => {
                assert_eq!(r.u32("FunctionId").unwrap(), CHANNEL_CREATED);
                ClientMessage::ChannelCreated {
                    message,
                    created: read_channel_created(&mut r).unwrap(),
                }
            }
            (DEVICE_SINK_INTERFACE, Mask::Proxy) => match r.u32("FunctionId").unwrap() {
                ADD_VIRTUAL_CHANNEL => ClientMessage::AddVirtualChannel { message },
                ADD_DEVICE => {
                    assert_eq!(r.u32("NumUsbDevice").unwrap(), 1);
                    let usb_device = r.u32("UsbDevice").unwrap();
                    let instance_id = string_of(&counted_units(&mut r));
                    let hardware_ids = multisz_of(&counted_units(&mut r));
                    let compatibility_ids = multisz_of(&counted_units(&mut r));
                    let container_id = string_of(&counted_units(&mut r));
                    assert_eq!(r.u32("CbSize").unwrap(), 28);
                    let bus_interface_version = r.u32("UsbBusInterfaceVersion").unwrap();
                    let usbdi_version = r.u32("USBDI_Version").unwrap();
                    let supported_usb_version = r.u32("Supported_USB_Version").unwrap();
                    assert_eq!(r.u32("HcdCapabilities").unwrap(), 0);
                    let high_speed = match r.u32("DeviceIsHighSpeed").unwrap() {
                        0 => false,
                        1 => true,
                        other => panic!("DeviceIsHighSpeed {other}"),
                    };
                    let no_ack_isoch_jitter_ms = r.u32("NoAck").unwrap();
                    ClientMessage::AddDevice {
                        message,
                        device: AddDevice {
                            usb_device,
                            instance_id,
                            hardware_ids,
                            compatibility_ids,
                            container_id,
                            capabilities: Capabilities {
                                bus_interface_version,
                                usbdi_version,
                                supported_usb_version,
                                high_speed,
                                no_ack_isoch_jitter_ms,
                            },
                        },
                    }
                }
                other => panic!("device sink function 0x{other:x}"),
            },
            (_, Mask::Proxy) => match r.u32("FunctionId").unwrap() {
                IOCONTROL_COMPLETION => {
                    let request = r.u32("RequestId").unwrap();
                    let hresult = r.u32("HResult").unwrap();
                    let information = r.u32("Information").unwrap();
                    let size = r.u32("OutputBufferSize").unwrap();
                    ClientMessage::IoCompletion {
                        interface,
                        message,
                        request,
                        hresult,
                        information,
                        output: r.bytes_u32(size, "OutputBuffer").unwrap().to_vec(),
                    }
                }
                function @ (URB_COMPLETION | URB_COMPLETION_NO_DATA) => {
                    let request = r.u32("RequestId").unwrap();
                    let size = r.u32("CbTsUrbResult").unwrap();
                    let result = r.bytes_u32(size, "TsUrbResult").unwrap().to_vec();
                    let hresult = r.u32("HResult").unwrap();
                    let output_size = r.u32("OutputBufferSize").unwrap();
                    if function == URB_COMPLETION {
                        ClientMessage::UrbCompletion {
                            interface,
                            message,
                            request,
                            result,
                            hresult,
                            output: r.bytes_u32(output_size, "OutputBuffer").unwrap().to_vec(),
                        }
                    } else {
                        ClientMessage::UrbCompletionNoData {
                            interface,
                            message,
                            request,
                            result,
                            hresult,
                            output_size,
                        }
                    }
                }
                other => panic!("completion function 0x{other:x}"),
            },
            other => panic!("client message on {other:?}"),
        };
        assert_eq!(r.remaining(), 0, "nothing follows a message");
        read
    }
}

#[cfg(test)]
mod tests {
    use super::peer::{read_client, ClientMessage};
    use super::*;
    use crate::protocol::rdpeusb::wire::{Header, Malformed};
    use proptest::prelude::*;

    fn hex(text: &str) -> Vec<u8> {
        text.split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    /// 4.1.1's two dumps: the server's CHANNEL_CREATED read, and ours the
    /// client's byte for byte.
    #[test]
    fn channel_created_is_the_annotated_dump() {
        let server = hex("02 00 00 40 00 00 00 00 00 01 00 00 01 00 00 00 00 00 00 00 00 00 00 00");
        let mut r = Reader::new(&server);
        let header = Header::read(&mut r).unwrap();
        assert_eq!(header, Header::proxy(2, 0, CHANNEL_CREATED));
        assert_eq!(
            read_channel_created(&mut r).unwrap(),
            ChannelCreated {
                major: 1,
                minor: 0,
                capabilities: 0
            }
        );
        let client = hex("03 00 00 40 00 00 00 00 00 01 00 00 01 00 00 00 00 00 00 00 00 00 00 00");
        assert_eq!(channel_created(0), client);
    }

    /// 4.1.2's dump: the server's INTERNAL_IO_CONTROL for
    /// IOCTL_TSUSBGD_IOCTL_USBDI_QUERY_BUS_TIME.
    #[test]
    fn internal_io_control_is_the_annotated_dump() {
        let bytes = hex("00 00 00 40 00 00 00 00 03 01 00 00 00 40 22 00
             00 00 00 00 04 00 00 00 00 00 00 00");
        let mut r = Reader::new(&bytes);
        let header = Header::read(&mut r).unwrap();
        assert_eq!(header, Header::proxy(0, 0, INTERNAL_IO_CONTROL));
        assert_eq!(
            read_device_request(INTERNAL_IO_CONTROL, &mut r).unwrap(),
            Some(DeviceRequest::IoControl {
                internal: true,
                code: 0x0022_4000,
                input: &[],
                output_size: 4,
                request: 0,
            })
        );
    }

    /// 4.1.3's dump: the client's IOCONTROL_COMPLETION with the frame
    /// number 0x1a5f4b53.
    #[test]
    fn iocontrol_completion_is_the_annotated_dump() {
        let bytes = hex("00 00 00 40 00 00 00 00 00 01 00 00 00 00 00 00
             00 00 00 00 04 00 00 00 04 00 00 00 53 4b 5f 1a");
        assert_eq!(
            iocontrol_completion(0, 0, 0, 0, 4, &0x1a5f_4b53u32.to_le_bytes()),
            bytes
        );
    }

    /// 4.1.4's dump: the server's TRANSFER_IN_REQUEST of a bulk read of 0x32
    /// bytes, as far as this module reads it (the TS_URB is `urb.rs`'s).
    #[test]
    fn transfer_in_request_is_the_annotated_dump() {
        let bytes = hex("00 00 00 40 00 00 00 00 05 01 00 00 10 00 00 00
             10 00 09 00 02 00 00 00 02 00 ff ff 03 00 00 00
             32 00 00 00");
        let mut r = Reader::new(&bytes);
        let header = Header::read(&mut r).unwrap();
        assert_eq!(header, Header::proxy(0, 0, TRANSFER_IN_REQUEST));
        let Some(DeviceRequest::TransferIn { urb, output_size }) =
            read_device_request(TRANSFER_IN_REQUEST, &mut r).unwrap()
        else {
            panic!("not a transfer in");
        };
        assert_eq!(urb, &bytes[16..32]);
        assert_eq!(output_size, 0x32);
    }

    /// 4.1.5's dump: the client's URB_COMPLETION for that read, 0x32 bytes
    /// back. Its TS_URB_RESULT_HEADER's padding holds the URB function
    /// (`09 00`, "filler"), which `urb.rs` writes the same way.
    #[test]
    fn urb_completion_is_the_annotated_dump() {
        let bytes = hex("00 00 00 40 00 00 00 00 01 01 00 00 02 00 00 00
             08 00 00 00 08 00 09 00 00 00 00 00 00 00 00 00
             32 00 00 00 00 00 00 00 01 00 00 00 02 00 00 00
             03 00 00 00 04 00 00 00 05 00 00 00 06 00 00 00
             07 00 00 00 08 00 00 00 09 00 00 00 0a 00 00 00
             0b 00 00 00 00 00");
        let result = &bytes[20..28];
        let data = &bytes[36..];
        assert_eq!(data.len(), 0x32);
        assert_eq!(urb_completion(0, 0, 2, result, 0, data), bytes);
    }

    #[test]
    fn the_capability_response_echoes_the_message_and_says_s_ok() {
        assert_eq!(
            capability_response(0x1234),
            [0, 0, 0, 0, 0x34, 0x12, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            read_client(&capability_response(7)),
            ClientMessage::CapabilityResponse {
                message: 7,
                capability: 1,
                result: 0
            }
        );
    }

    #[test]
    fn add_virtual_channel_is_a_bare_header() {
        assert_eq!(
            add_virtual_channel(5),
            [1, 0, 0, 0x40, 5, 0, 0, 0, 0, 1, 0, 0]
        );
    }

    #[test]
    fn add_device_counts_every_null() {
        let device = AddDevice {
            usb_device: 9,
            instance_id: "ab".into(),
            hardware_ids: vec!["x".into(), "yz".into()],
            compatibility_ids: vec![],
            container_id: "{c}".into(),
            capabilities: Capabilities {
                bus_interface_version: 2,
                usbdi_version: 0x600,
                supported_usb_version: 0x200,
                high_speed: true,
                no_ack_isoch_jitter_ms: 80,
            },
        };
        let bytes = add_device(0, &device);
        let mut want = vec![1, 0, 0, 0x40, 0, 0, 0, 0, 1, 1, 0, 0];
        want.extend([1, 0, 0, 0, 9, 0, 0, 0]);
        want.extend([3, 0, 0, 0, b'a', 0, b'b', 0, 0, 0]);
        // "x\0yz\0\0": six characters.
        want.extend([6, 0, 0, 0, b'x', 0, 0, 0, b'y', 0, b'z', 0, 0, 0, 0, 0]);
        // No compatibility id: a count of 0 and no buffer.
        want.extend([0, 0, 0, 0]);
        want.extend([4, 0, 0, 0, b'{', 0, b'c', 0, b'}', 0, 0, 0]);
        for v in [28u32, 2, 0x600, 0x200, 0, 1, 80] {
            want.extend(v.to_le_bytes());
        }
        assert_eq!(bytes, want);
        assert_eq!(
            read_client(&bytes),
            ClientMessage::AddDevice { message: 0, device }
        );
    }

    #[test]
    fn the_failure_response_is_two_fields() {
        assert_eq!(failure_response(7, 3), [7, 0, 0, 0x80, 3, 0, 0, 0]);
        assert_eq!(failure_response(0, 3), [0, 0, 0, 0, 3, 0, 0, 0]);
    }

    #[test]
    fn an_unknown_function_reads_as_none() {
        assert_eq!(read_device_request(0x999, &mut Reader::new(&[])), Ok(None));
    }

    #[test]
    fn register_callback_with_no_completion_reads_as_none() {
        let mut r = Reader::new(&[0, 0, 0, 0]);
        assert_eq!(
            read_device_request(REGISTER_REQUEST_CALLBACK, &mut r),
            Ok(Some(DeviceRequest::RegisterCallback { completion: None }))
        );
        let mut r = Reader::new(&[2, 0, 0, 0, 7, 0, 0, 0]);
        assert_eq!(
            read_device_request(REGISTER_REQUEST_CALLBACK, &mut r),
            Ok(Some(DeviceRequest::RegisterCallback {
                completion: Some(7)
            }))
        );
    }

    #[test]
    fn a_transfer_out_longer_than_its_message_is_refused() {
        // CbTsUrb 4, a TS_URB of 4 bytes, then an OutputBufferSize past the end.
        let mut bytes = vec![4, 0, 0, 0, 1, 2, 3, 4];
        bytes.extend(1000u32.to_le_bytes());
        bytes.extend([0; 10]);
        assert_eq!(
            read_device_request(TRANSFER_OUT_REQUEST, &mut Reader::new(&bytes)),
            Err(Malformed("OutputBuffer"))
        );
    }

    #[test]
    fn the_debug_of_a_transfer_prints_lengths() {
        let data = [0x5a; 3];
        let text = format!(
            "{:?}",
            DeviceRequest::TransferOut {
                urb: &[1, 2],
                data: &data
            }
        );
        assert_eq!(text, "TransferOut(2 byte TS_URB, 3 bytes)");
    }

    fn device_request_strategy() -> impl Strategy<Value = (u32, Vec<u8>, Vec<u8>, u32, u32, u32)> {
        (
            0u32..8,
            prop::collection::vec(any::<u8>(), 0..40),
            prop::collection::vec(any::<u8>(), 0..40),
            any::<u32>(),
            any::<u32>(),
            any::<u32>(),
        )
    }

    proptest! {
        #[test]
        fn every_device_request_reads_back_as_the_server_wrote_it(
            (kind, a, b, x, y, z) in device_request_strategy(),
            interface in 0u32..=0x3FFF_FFFF,
            message: u32,
        ) {
            let request = match kind {
                0 => DeviceRequest::Cancel { request: x },
                1 => DeviceRequest::RegisterCallback { completion: (y % 2 == 0).then_some(x) },
                2 => DeviceRequest::IoControl { internal: y % 2 == 0, code: x, input: &a, output_size: y, request: z },
                3 => DeviceRequest::QueryText { text_type: x, locale: y },
                4 => DeviceRequest::TransferIn { urb: &a, output_size: x },
                5 => DeviceRequest::TransferOut { urb: &a, data: &b },
                _ => DeviceRequest::Retract { reason: x },
            };
            let bytes = peer::device_request(interface, message, &request);
            let mut r = Reader::new(&bytes);
            let header = Header::read(&mut r).unwrap();
            prop_assert_eq!(header.interface, interface);
            prop_assert_eq!(header.message, message);
            let read = read_device_request(header.function.unwrap(), &mut r).unwrap();
            prop_assert_eq!(read, Some(request));
            prop_assert_eq!(r.remaining(), 0);
        }

        #[test]
        fn every_reader_takes_any_bytes(function in 0u32..0x110, bytes in prop::collection::vec(any::<u8>(), 0..64)) {
            let _ = read_device_request(function, &mut Reader::new(&bytes));
            let _ = read_channel_created(&mut Reader::new(&bytes));
            let _ = read_capability_request(&mut Reader::new(&bytes));
        }

        #[test]
        fn completions_read_back_as_written(
            completion in 0u32..=0x3FFF_FFFF,
            message: u32,
            request: u32,
            hresult: u32,
            result in prop::collection::vec(any::<u8>(), 0..40),
            output in prop::collection::vec(any::<u8>(), 0..40),
        ) {
            prop_assert_eq!(
                read_client(&urb_completion(completion, message, request, &result, hresult, &output)),
                ClientMessage::UrbCompletion { interface: completion, message, request, result: result.clone(), hresult, output: output.clone() }
            );
            prop_assert_eq!(
                read_client(&urb_completion_no_data(completion, message, request, &result, hresult, 7)),
                ClientMessage::UrbCompletionNoData { interface: completion, message, request, result, hresult, output_size: 7 }
            );
            prop_assert_eq!(
                read_client(&iocontrol_completion(completion, message, request, hresult, 9, &output)),
                ClientMessage::IoCompletion { interface: completion, message, request, hresult, information: 9, output }
            );
        }

        #[test]
        fn add_device_reads_back_as_written(
            usb_device in 4u32..=0x3FFF_FFFF,
            instance in "[A-Za-z0-9&_{}-]{0,40}",
            hardware in prop::collection::vec("[A-Za-z0-9&_\\\\]{1,30}", 0..4),
            compat in prop::collection::vec("[A-Za-z0-9&_\\\\]{1,30}", 0..5),
            container in "[A-Za-z0-9{}-]{0,40}",
            high_speed: bool,
            jitter in 10u32..=512,
        ) {
            let device = AddDevice {
                usb_device,
                instance_id: instance,
                hardware_ids: hardware,
                compatibility_ids: compat,
                container_id: container,
                capabilities: Capabilities {
                    bus_interface_version: 2,
                    usbdi_version: 0x600,
                    supported_usb_version: 0x110,
                    high_speed,
                    no_ack_isoch_jitter_ms: jitter,
                },
            };
            prop_assert_eq!(
                read_client(&add_device(3, &device)),
                ClientMessage::AddDevice { message: 3, device }
            );
        }

        #[test]
        fn the_text_response_reads_back_as_written(interface in 4u32..=0x3FFF_FFFF, message: u32, text in "\\PC{0,60}", hresult: u32) {
            prop_assert_eq!(
                read_client(&query_text_response(interface, message, &text, hresult)),
                ClientMessage::QueryTextResponse { interface, message, text, hresult }
            );
        }
    }
}
