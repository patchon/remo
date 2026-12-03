//! The client's side of MS-RDPEUSB (3.3): every `URBDRC` channel, each
//! device's setup on its own channel, and the server's requests, answered
//! here where nothing of the device is needed and handed to the frontend as
//! one [`UsbOp`] each where it is.

use super::descriptors::{self, AltSetting, Configuration, DeviceDescriptor};
use super::identity;
use super::messages::{self, AddDevice, DeviceRequest};
use super::urb::{
    self, InterfaceRequest, InterfaceResult, IsoPacket, PipeResult, TsUrb, UrbHeader,
};
use super::wire::{
    Header, Mask, Reader, CAPABILITIES_INTERFACE, CHANNEL_CREATED, INTERFACE_ID_MASK,
    RIMCALL_QUERYINTERFACE, RIMCALL_RELEASE, RIM_EXCHANGE_CAPABILITY_REQUEST,
    SERVER_NOTIFICATION_INTERFACE,
};
use super::{UsbCompletion, UsbDeviceInfo, UsbEvent, UsbId, UsbOp, UsbOutput, UsbStatus};
use crate::client::Clock;
use crate::error::RdpError;
use std::collections::{BTreeMap, VecDeque};

/// The devices one session shares at once.
const MAX_DEVICES: usize = 16;
/// The `URBDRC` channels kept that no device asked for.
const MAX_IDLE_CHANNELS: usize = 8;
/// The requests one device has running at once. A driver queues a few
/// reads on each pipe; past this the server is answered at once with
/// USBD_STATUS_INSUFFICIENT_RESOURCES rather than kept waiting.
const MAX_PENDING: usize = 512;
/// The most one transfer from the device may ask for, so a server cannot
/// have the frontend set aside gigabytes for one read.
const MAX_TRANSFER_BYTES: u32 = 16 * 1024 * 1024;
/// The first interface id the hub gives a device: 0 to 3 are the default
/// interfaces of 2.2.3 to 2.2.5.
const FIRST_DEVICE_INTERFACE: u32 = 4;
/// A USB string descriptor's most characters (USB 2.0 9.6.7: bLength is a
/// byte), the most device text a QUERY_DEVICE_TEXT_RSP carries.
const MAX_TEXT_UNITS: usize = 126;

/// HRESULT_FROM_WIN32(ERROR_GEN_FAILURE), the HResult of a URB that failed.
/// FreeRDP's client (`data_transfer.c`) found that a failed URB has to fail
/// its request on the server too, or Windows' class drivers never run
/// their stall recovery; the specification leaves the HResult open.
const HRESULT_GEN_FAILURE: u32 = 0x8007_001F;
/// HRESULT_FROM_WIN32(ERROR_NOT_SUPPORTED), for an IO control or a device
/// text this client does not answer.
const HRESULT_NOT_SUPPORTED: u32 = 0x8007_0032;
/// HRESULT_FROM_WIN32(ERROR_INSUFFICIENT_BUFFER), which 2.2.7.1 names.
const HRESULT_INSUFFICIENT_BUFFER: u32 = 0x8007_007A;

// IO control codes ([MSFT-W2KDDK] Volume 2, Part 4, Chapter 1; usbioctl.h).
const IOCTL_INTERNAL_USB_RESET_PORT: u32 = 0x0022_0007;
const IOCTL_INTERNAL_USB_GET_PORT_STATUS: u32 = 0x0022_0013;
const IOCTL_INTERNAL_USB_CYCLE_PORT: u32 = 0x0022_001F;
const IOCTL_INTERNAL_USB_SUBMIT_IDLE_NOTIFICATION: u32 = 0x0022_0027;
/// 2.2.13.1.
const IOCTL_TSUSBGD_IOCTL_USBDI_QUERY_BUS_TIME: u32 = 0x0022_4000;
/// USBD_PORT_ENABLED | USBD_PORT_CONNECTED, what
/// IOCTL_INTERNAL_USB_GET_PORT_STATUS reports of a port with a working
/// device on it (usbioctl.h).
const PORT_ENABLED_AND_CONNECTED: u32 = 0x0000_0003;

/// USBD_STATUS_INVALID_URB_FUNCTION (usb.h), for a function 2.2.9 gives no
/// structure for.
const USBD_STATUS_INVALID_URB_FUNCTION: u32 = 0x8000_0200;

/// Which way a TS_URB's data goes: the message it came in (2.2.6.7,
/// 2.2.6.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dir {
    In,
    Out,
}

/// What a `URBDRC` channel is to the hub.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// The first the server opened (1.3.1.1).
    Control,
    /// A device's, opened for its ADD_VIRTUAL_CHANNEL.
    Device(UsbId),
    /// One no device was waiting for.
    Idle,
}

struct Channel {
    id: u32,
    role: Role,
    /// Our CHANNEL_CREATED went (the exchange-completed event, 3.1).
    created: bool,
    /// The server released its channel notification interface.
    released: bool,
    /// What a channel does once set up (Ready, ADD_DEVICE) is done.
    set_up: bool,
}

/// The request completion interface REGISTER_REQUEST_CALLBACK gave
/// (2.2.6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Callback {
    /// None yet: a request cannot be answered.
    Unset,
    /// Completions go to this interface.
    Set(u32),
    /// The server took it back: nothing more goes (3.3.5.3.2).
    Withdrawn,
}

/// A pipe the hub gave a handle for in a select's result.
#[derive(Clone, Copy, Debug)]
struct Pipe {
    handle: u32,
    interface: u8,
    endpoint: u8,
    transfer_type: u8,
}

/// The configuration a select made the device's, as the hub keeps it.
struct Active {
    value: u8,
    /// Each interface's alternate setting now.
    settings: Vec<(u8, u8)>,
    pipes: Vec<Pipe>,
}

/// What a standard request run as its WebUSB call changes once done.
#[derive(Clone, Copy, Debug)]
enum Change {
    Configuration(u8),
    Interface(u8, u8),
    Nothing,
}

/// The step an OS feature descriptor request is at (3.3.5.3.9).
#[derive(Clone, Copy, Debug)]
struct OsFeature {
    recipient: u8,
    interface: u8,
    page: u8,
    feature: u16,
    length: u16,
}

/// What a request the frontend is running becomes once it is done.
enum Kind {
    /// IOCTL_INTERNAL_USB_RESET_PORT, run as [`UsbOp::Reset`].
    IoReset,
    /// Data from the device, at most `max` bytes.
    In {
        max: u32,
    },
    /// Data to the device, `size` bytes.
    Out {
        size: u32,
    },
    /// SET_CONFIGURATION, SET_INTERFACE or CLEAR_FEATURE(ENDPOINT_HALT)
    /// sent as a plain control transfer, run as the call that does it.
    Standard(Change),
    /// TS_URB_SELECT_CONFIGURATION: the configuration, then each interface
    /// asked at an alternate setting other than 0, one step each.
    SelectConfiguration {
        value: u8,
        interfaces: Vec<InterfaceRequest>,
        steps: VecDeque<(u8, u8)>,
    },
    /// TS_URB_SELECT_CONFIGURATION without a descriptor: unconfigure.
    Unconfigure,
    SelectInterface(InterfaceRequest),
    /// A pipe request or CLEAR_FEATURE(ENDPOINT_HALT), run as a clear.
    ClearHalt,
    IsochIn {
        max: Vec<u32>,
        start_frame: u32,
    },
    IsochOut {
        offsets: Vec<u32>,
        lengths: Vec<u32>,
        start_frame: u32,
    },
    /// TS_URB_OS_FEATURE_DESCRIPTOR_REQUEST's first step, the OS string
    /// descriptor whose vendor code the second asks with.
    OsString(OsFeature),
}

struct Pending {
    message: u32,
    /// The URB function, `None` for an IO control.
    function: Option<u16>,
    no_ack: bool,
    /// The endpoint, for an ABORT_PIPE to find what runs on its pipe.
    endpoint: Option<u8>,
    cancelled: bool,
    kind: Kind,
}

/// An ABORT_PIPE waiting for its pipe's requests to end.
struct Abort {
    request: u32,
    message: u32,
    no_ack: bool,
    endpoint: u8,
}

struct Device {
    id: UsbId,
    /// UsbDevice of ADD_DEVICE: the interface the server's requests name.
    interface: u32,
    channel: Option<u32>,
    added: bool,
    callback: Callback,
    configurations: Vec<Configuration>,
    add: AddDevice,
    vendor: u16,
    product: u16,
    text: String,
    port: u16,
    active: Option<Active>,
    pending: BTreeMap<u32, Pending>,
    aborts: Vec<Abort>,
}

impl Device {
    fn pipe(&self, handle: u32) -> Option<Pipe> {
        self.active
            .as_ref()?
            .pipes
            .iter()
            .find(|p| p.handle == handle)
            .copied()
    }

    fn configuration(&self, value: u8) -> Option<&Configuration> {
        self.configurations.iter().find(|c| c.value == value)
    }

    fn busy(&self, request: u32) -> bool {
        self.pending.contains_key(&request) || self.aborts.iter().any(|a| a.request == request)
    }
}

fn configuration_handle(value: u8) -> u32 {
    0x4300_0000 | u32::from(value)
}

fn interface_handle(value: u8, number: u8, alternate: u8) -> u32 {
    0x4900_0000 | (u32::from(value) << 16) | (u32::from(number) << 8) | u32::from(alternate)
}

fn pipe_handle(value: u8, interface: u8, endpoint: u8) -> u32 {
    0x5000_0000 | (u32::from(value) << 16) | (u32::from(interface) << 8) | u32::from(endpoint)
}

/// The USBD status a frontend's [`UsbStatus`] stands for (usb.h).
fn usbd_status(status: UsbStatus) -> u32 {
    match status {
        UsbStatus::Ok => urb::USBD_STATUS_SUCCESS,
        UsbStatus::Stall => urb::USBD_STATUS_STALL_PID,
        UsbStatus::Babble => urb::USBD_STATUS_BABBLE_DETECTED,
        UsbStatus::Error => urb::USBD_STATUS_DEV_NOT_RESPONDING,
        UsbStatus::Cancelled => urb::USBD_STATUS_CANCELED,
    }
}

/// A URB completion's HResult: a USBD status with its top bit set is an
/// error (usb.h, USBD_ERROR), which fails the request too.
fn urb_hresult(status: u32) -> u32 {
    if status & 0x8000_0000 != 0 {
        HRESULT_GEN_FAILURE
    } else {
        0
    }
}

fn low(v: u16) -> u8 {
    v.to_le_bytes()[0]
}

fn setup(request_type: u8, request: u8, value: u16, index: u16, length: u16) -> [u8; 8] {
    let [v0, v1] = value.to_le_bytes();
    let [i0, i1] = index.to_le_bytes();
    let [l0, l1] = length.to_le_bytes();
    [request_type, request, v0, v1, i0, i1, l0, l1]
}

/// The device text a server shows for the device: its product string, or
/// a name made of its ids, without control characters (a NUL would end
/// the string early), cut to what a string descriptor holds.
fn device_text(info: &UsbDeviceInfo, d: &DeviceDescriptor) -> String {
    let named = info
        .product
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map_or_else(
            || format!("USB device VID_{:04X}&PID_{:04X}", d.vendor, d.product),
            str::to_owned,
        );
    let mut text = String::new();
    let mut units = 0;
    for c in named.chars().filter(|c| !c.is_control()) {
        units += c.len_utf16();
        if units > MAX_TEXT_UNITS {
            break;
        }
        text.push(c);
    }
    text
}

/// Every `URBDRC` channel of a session (MS-RDPEUSB 3.3, the client's side).
///
/// The first channel the server opens is the control channel; each later
/// one belongs to the oldest device still waiting for a channel. On every
/// channel the server sends the capability exchange (2.2.3) and
/// CHANNEL_CREATED (2.2.5.1), which the hub answers, and then releases its
/// channel notification interface (MS-RDPEXPS 2.2.2.2, which 3.1.5.2 asks
/// once a side is finished sending on an interface). The channel is set up
/// once both have happened, in either order: the control channel is then
/// [`ready`](Self::ready), and a device's channel carries its ADD_DEVICE.
/// 3.3.5.2.2 says only that Device Sink messages begin after CHANNEL_CREATED;
/// waiting for the release as well is the order of FreeRDP's client
/// (`urbdrc_main.c`), the one known to work with Windows servers, the only
/// servers of this channel.
pub struct UsbHub {
    channels: Vec<Channel>,
    devices: Vec<Device>,
    ready: bool,
    next_interface: u32,
    next_message: u32,
    next_port: u16,
    clock: Option<Clock>,
    frames_counted: u32,
}

impl Default for UsbHub {
    fn default() -> Self {
        Self {
            channels: Vec::new(),
            devices: Vec::new(),
            ready: false,
            next_interface: FIRST_DEVICE_INTERFACE,
            next_message: 0,
            next_port: 1,
            clock: None,
            frames_counted: 0,
        }
    }
}

impl std::fmt::Debug for UsbHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UsbHub")
            .field("channels", &self.channels.len())
            .field("devices", &self.devices.len())
            .field("ready", &self.ready)
            .finish_non_exhaustive()
    }
}

impl UsbHub {
    /// A hub with no channel open.
    pub fn new() -> Self {
        Self::default()
    }

    /// The clock frame numbers are read from: a millisecond a frame, as
    /// 2.2.10.4 and 2.2.13.1 count them. Without one, each frame number
    /// asked for is one more than the last, from 0.
    pub fn set_clock(&mut self, clock: Clock) {
        self.clock = Some(clock);
    }

    /// Whether a channel the server opens by this name is the hub's.
    pub fn wants(&self, name: &str) -> bool {
        name == super::CHANNEL
    }

    /// Whether a device can be added now: the control channel is set up.
    pub fn ready(&self) -> bool {
        self.ready
    }

    fn frame(&mut self) -> u32 {
        match &self.clock {
            Some(clock) => {
                let ms = clock().as_millis() % (1u128 << 32);
                u32::try_from(ms).unwrap_or_default()
            }
            None => {
                let frame = self.frames_counted;
                self.frames_counted = frame.wrapping_add(1);
                frame
            }
        }
    }

    fn message_id(&mut self) -> u32 {
        let id = self.next_message;
        self.next_message = id.wrapping_add(1);
        id
    }

    fn control_channel(&self) -> Option<u32> {
        self.channels
            .iter()
            .find(|c| c.role == Role::Control)
            .map(|c| c.id)
    }

    fn device_index(&self, device: UsbId) -> Option<usize> {
        self.devices.iter().position(|d| d.id == device)
    }

    /// The server opened a `URBDRC` channel on `channel`.
    pub fn opened(&mut self, channel: u32) -> UsbOutput {
        let mut out = UsbOutput::default();
        if self.channels.iter().any(|c| c.id == channel) {
            log::warn!("[rdpeusb] channel {channel} opened again, taken as closed first");
            out = self.closed(channel);
        }
        let role = if self.control_channel().is_none() {
            log::debug!("[rdpeusb] control channel {channel} opened");
            Role::Control
        } else if let Some(device) = self.devices.iter_mut().find(|d| d.channel.is_none()) {
            device.channel = Some(channel);
            log::debug!(
                "[rdpeusb] channel {channel} opened for device {}",
                device.id
            );
            Role::Device(device.id)
        } else if self
            .channels
            .iter()
            .filter(|c| c.role == Role::Idle)
            .count()
            >= MAX_IDLE_CHANNELS
        {
            log::warn!("[rdpeusb] channel {channel} opened with no device waiting and too many idle, closed");
            out.closes.push(channel);
            return out;
        } else {
            log::warn!(
                "[rdpeusb] channel {channel} opened with no device waiting for it, kept idle"
            );
            Role::Idle
        };
        self.channels.push(Channel {
            id: channel,
            role,
            created: false,
            released: false,
            set_up: false,
        });
        out
    }

    /// `channel` closed.
    pub fn closed(&mut self, channel: u32) -> UsbOutput {
        let mut out = UsbOutput::default();
        let Some(at) = self.channels.iter().position(|c| c.id == channel) else {
            log::debug!("[rdpeusb] channel {channel} closed, not one of the hub's");
            return out;
        };
        let gone = self.channels.remove(at);
        match gone.role {
            Role::Control => {
                // The protocol ends with its control channel (1.5): every
                // device channel goes with it.
                self.ready = false;
                out.closes.extend(self.channels.drain(..).map(|c| c.id));
                self.devices.clear();
                log::info!("[rdpeusb] the control channel closed, every shared device is gone");
                out.events.push(UsbEvent::Gone);
            }
            Role::Device(id) => {
                if let Some(d) = self.device_index(id) {
                    self.devices.remove(d);
                    log::info!("[rdpeusb] device {id}'s channel closed, the device is gone");
                    out.events.push(UsbEvent::Retracted { device: id });
                }
            }
            Role::Idle => log::debug!("[rdpeusb] idle channel {channel} closed"),
        }
        out
    }

    /// Share a device (ADD_VIRTUAL_CHANNEL now, its ADD_DEVICE on the channel
    /// the server opens for it).
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] while the control channel is not ready, for an
    /// id already shared, past the devices a session shares, or descriptors
    /// that cannot be read.
    pub fn add_device(
        &mut self,
        device: UsbId,
        info: &UsbDeviceInfo,
    ) -> Result<UsbOutput, RdpError> {
        let control = match self.control_channel() {
            Some(control) if self.ready => control,
            _ => {
                return Err(RdpError::Protocol(
                    "usb: the server has not opened its USB channel".into(),
                ))
            }
        };
        if self.device_index(device).is_some() {
            return Err(RdpError::Protocol(format!(
                "usb: device {device} is already shared"
            )));
        }
        if self.devices.len() >= MAX_DEVICES {
            return Err(RdpError::Protocol(format!(
                "usb: {MAX_DEVICES} devices are shared already"
            )));
        }
        let descriptor = descriptors::read_device(&info.device_descriptor).map_err(|e| {
            RdpError::Protocol(format!("usb: the device descriptor cannot be read: {e}"))
        })?;
        if info.configurations.is_empty() {
            return Err(RdpError::Protocol(
                "usb: the device has no configuration descriptor".into(),
            ));
        }
        let mut configurations: Vec<Configuration> = Vec::with_capacity(info.configurations.len());
        for bytes in info.configurations.iter().take(usize::from(u8::MAX)) {
            let config = descriptors::read_configuration(bytes).map_err(|e| {
                RdpError::Protocol(format!(
                    "usb: a configuration descriptor cannot be read: {e}"
                ))
            })?;
            if configurations.iter().any(|c| c.value == config.value) {
                return Err(RdpError::Protocol(
                    "usb: two configurations have the same bConfigurationValue".into(),
                ));
            }
            configurations.push(config);
        }

        let interface = self.free_interface();
        let serial = info.serial.as_deref();
        let mut salt = 0;
        let mut instance_id = identity::instance_id(&descriptor, serial, device, salt);
        while self
            .devices
            .iter()
            .any(|d| d.add.instance_id == instance_id)
        {
            salt += 1;
            instance_id = identity::instance_id(&descriptor, serial, device, salt);
        }
        let add = AddDevice {
            usb_device: interface,
            instance_id,
            hardware_ids: identity::hardware_ids(&descriptor),
            compatibility_ids: identity::compatibility_ids(&descriptor, &configurations),
            container_id: identity::container_id(&descriptor, serial, device),
            capabilities: identity::capabilities(&descriptor, info.high_speed),
        };
        let port = self.next_port;
        self.next_port = if port >= 9999 { 1 } else { port + 1 };
        self.devices.push(Device {
            id: device,
            interface,
            channel: None,
            added: false,
            callback: Callback::Unset,
            configurations,
            add,
            vendor: descriptor.vendor,
            product: descriptor.product,
            text: device_text(info, &descriptor),
            port,
            active: None,
            pending: BTreeMap::new(),
            aborts: Vec::new(),
        });
        let message = self.message_id();
        log::debug!(
            "[rdpeusb] device {device} ({:04x}:{:04x}) shared as interface {interface}, ADD_VIRTUAL_CHANNEL sent",
            descriptor.vendor,
            descriptor.product
        );
        Ok(UsbOutput {
            sends: vec![(control, messages::add_virtual_channel(message))],
            ..UsbOutput::default()
        })
    }

    /// An interface id no shared device has, from 4 up, wrapping.
    fn free_interface(&mut self) -> u32 {
        loop {
            let id = self.next_interface;
            self.next_interface = if id >= INTERFACE_ID_MASK {
                FIRST_DEVICE_INTERFACE
            } else {
                id + 1
            };
            if !self.devices.iter().any(|d| d.interface == id) {
                return id;
            }
        }
    }

    /// The person stopped sharing the device: its channel closes, which is
    /// how a client removes a device (1.3).
    pub fn remove_device(&mut self, device: UsbId) -> UsbOutput {
        let mut out = UsbOutput::default();
        let Some(d) = self.device_index(device) else {
            log::debug!("[rdpeusb] device {device} removed, not shared");
            return out;
        };
        let gone = self.devices.remove(d);
        if let Some(channel) = gone.channel {
            self.channels.retain(|c| c.id != channel);
            out.closes.push(channel);
        }
        log::debug!("[rdpeusb] device {device} no longer shared");
        out
    }

    /// One whole message of `channel`.
    pub fn process(&mut self, channel: u32, data: &[u8]) -> UsbOutput {
        let mut out = UsbOutput::default();
        let Some(at) = self.channels.iter().position(|c| c.id == channel) else {
            log::warn!(
                "[rdpeusb] {} bytes on channel {channel}, which is not open, dropped",
                data.len()
            );
            return out;
        };
        let mut r = Reader::new(data);
        let header = match Header::read(&mut r) {
            Ok(header) => header,
            Err(e) => {
                log::warn!("[rdpeusb] channel {channel}: a message of {} bytes with no whole header ({e}), dropped", data.len());
                return out;
            }
        };
        let Some(function) = header.function else {
            // 3.1.5: an out-of-sequence packet is ignored.
            log::warn!(
                "[rdpeusb] channel {channel}: a response on interface {}, to nothing this client asked, dropped",
                header.interface
            );
            return out;
        };
        match (header.interface, header.mask) {
            (CAPABILITIES_INTERFACE, Mask::None) => {
                self.on_capabilities(&mut out, channel, header, function, &mut r);
            }
            (SERVER_NOTIFICATION_INTERFACE, Mask::Proxy) => {
                self.on_notification(&mut out, at, header, function, &mut r);
            }
            (interface, Mask::Proxy) => {
                let device = match self.channels.get(at).map(|c| c.role) {
                    Some(Role::Device(id)) => self
                        .device_index(id)
                        .filter(|&d| self.devices[d].interface == interface && self.devices[d].added),
                    _ => None,
                };
                match device {
                    Some(d) => self.on_device(&mut out, d, header, function, &mut r),
                    None => log::warn!(
                        "[rdpeusb] channel {channel}: function 0x{function:x} on interface {interface}, no added device's on this channel, dropped"
                    ),
                }
            }
            (interface, mask) => log::warn!(
                "[rdpeusb] channel {channel}: interface {interface} with mask {mask:?}, which 2.2.1 does not give it, dropped"
            ),
        }
        out
    }

    fn on_capabilities(
        &mut self,
        out: &mut UsbOutput,
        channel: u32,
        header: Header,
        function: u32,
        r: &mut Reader<'_>,
    ) {
        match function {
            RIM_EXCHANGE_CAPABILITY_REQUEST => match messages::read_capability_request(r) {
                Ok(capability) => {
                    // 3.3.5.5.1: always answered, with the one capability
                    // 2.2.3.2 defines.
                    log::debug!("[rdpeusb] channel {channel}: capability {capability} offered, version 1 answered");
                    out.sends
                        .push((channel, messages::capability_response(header.message)));
                }
                Err(e) => log::warn!(
                    "[rdpeusb] channel {channel}: RIM_EXCHANGE_CAPABILITY_REQUEST {e}, dropped"
                ),
            },
            RIMCALL_RELEASE => {
                log::debug!(
                    "[rdpeusb] channel {channel}: the server released the capabilities interface"
                );
            }
            _ => {
                // MS-RDPEXPS 3.1.5.1: a function the receiver does not know
                // is answered with the failure packet.
                out.sends.push((
                    channel,
                    messages::failure_response(CAPABILITIES_INTERFACE, header.message),
                ));
            }
        }
    }

    fn on_notification(
        &mut self,
        out: &mut UsbOutput,
        at: usize,
        header: Header,
        function: u32,
        r: &mut Reader<'_>,
    ) {
        let channel = self.channels[at].id;
        match function {
            CHANNEL_CREATED => match messages::read_channel_created(r) {
                Ok(created) if created.major != 1 => {
                    // 3.3.5.2.2: a version the client does not support
                    // closes the channel.
                    log::warn!(
                        "[rdpeusb] channel {channel}: the server's USB redirection version {}.{} is not 1.0, channel closed",
                        created.major,
                        created.minor
                    );
                    let more = self.closed(channel);
                    out.sends.extend(more.sends);
                    out.closes.push(channel);
                    out.closes.extend(more.closes);
                    out.events.extend(more.events);
                }
                Ok(created) => {
                    // A later minor version, or capabilities 2.2.5.1 says
                    // are 0, is answered with this client's 1.0 and none, as
                    // FreeRDP's client answers it: the server decides
                    // whether it takes 1.0 (3.2.5.2.2).
                    log::debug!(
                        "[rdpeusb] channel {channel}: CHANNEL_CREATED {}.{} capabilities 0x{:x}, 1.0 answered",
                        created.major,
                        created.minor,
                        created.capabilities
                    );
                    out.sends
                        .push((channel, messages::channel_created(header.message)));
                    self.channels[at].created = true;
                    self.after_setup_step(out, at);
                }
                Err(e) => log::warn!("[rdpeusb] channel {channel}: CHANNEL_CREATED {e}, dropped"),
            },
            RIMCALL_RELEASE => {
                log::debug!("[rdpeusb] channel {channel}: the server released its channel notification interface");
                self.channels[at].released = true;
                self.after_setup_step(out, at);
            }
            _ => {
                // QI_REQ gets the failure QI_RSP (MS-RDPEXPS 3.1.5.2.1.2);
                // any other function the failure packet (3.1.5.1): the same
                // two fields.
                out.sends.push((
                    channel,
                    messages::failure_response(SERVER_NOTIFICATION_INTERFACE, header.message),
                ));
            }
        }
    }

    /// Acts on a channel's setup once both halves have happened.
    fn after_setup_step(&mut self, out: &mut UsbOutput, at: usize) {
        let channel = &mut self.channels[at];
        if channel.set_up || !channel.created || !channel.released {
            return;
        }
        channel.set_up = true;
        let id = channel.id;
        match channel.role {
            Role::Control => {
                self.ready = true;
                log::debug!("[rdpeusb] control channel {id} set up, devices can be added");
                out.events.push(UsbEvent::Ready);
            }
            Role::Device(device) => {
                let Some(d) = self.device_index(device) else {
                    return;
                };
                let message = self.message_id();
                let dev = &mut self.devices[d];
                dev.added = true;
                out.sends
                    .push((id, messages::add_device(message, &dev.add)));
                log::debug!(
                    "[rdpeusb] device {device} ({:04x}:{:04x}) added on channel {id} as interface {}",
                    dev.vendor,
                    dev.product,
                    dev.interface
                );
                out.events.push(UsbEvent::Added { device });
            }
            Role::Idle => log::debug!("[rdpeusb] idle channel {id} set up, nothing to add"),
        }
    }

    fn on_device(
        &mut self,
        out: &mut UsbOutput,
        d: usize,
        header: Header,
        function: u32,
        r: &mut Reader<'_>,
    ) {
        let id = self.devices[d].id;
        let request = match messages::read_device_request(function, r) {
            Ok(Some(request)) => request,
            Ok(None) if function == RIMCALL_RELEASE => {
                log::debug!("[rdpeusb] device {id}: the server released the device's interface");
                return;
            }
            Ok(None) => {
                // QI_REQ and any function 2.2.1 does not give the interface
                // (MS-RDPEXPS 3.1.5.1, 3.1.5.2.1.2).
                if function != RIMCALL_QUERYINTERFACE {
                    log::debug!("[rdpeusb] device {id}: function 0x{function:x} not known, the failure packet answered");
                }
                if let Some(channel) = self.devices[d].channel {
                    out.sends.push((
                        channel,
                        messages::failure_response(self.devices[d].interface, header.message),
                    ));
                }
                return;
            }
            Err(e) => {
                log::warn!("[rdpeusb] device {id}: function 0x{function:x} {e}, dropped");
                return;
            }
        };
        log::trace!("[rdpeusb] device {id}: {request:?}");
        match request {
            DeviceRequest::Cancel { request } => self.on_cancel(out, d, request),
            DeviceRequest::RegisterCallback { completion } => {
                let dev = &mut self.devices[d];
                dev.callback = match completion {
                    Some(interface) => Callback::Set(interface & INTERFACE_ID_MASK),
                    None => Callback::Withdrawn,
                };
                log::debug!(
                    "[rdpeusb] device {id}: request completion interface {:?}",
                    dev.callback
                );
            }
            DeviceRequest::IoControl {
                internal,
                code,
                output_size,
                request,
                ..
            } => self.on_io_control(out, d, header.message, internal, code, output_size, request),
            DeviceRequest::QueryText { text_type, .. } => {
                let dev = &self.devices[d];
                // 2.2.6.5: the text types of IRP_MN_QUERY_DEVICE_TEXT,
                // DeviceTextDescription (0) and DeviceTextLocationInformation
                // (1), the latter in Windows' own form.
                let (text, hresult) = match text_type {
                    0 => (dev.text.clone(), 0),
                    1 => (format!("Port_#{:04}.Hub_#0001", dev.port), 0),
                    _ => (String::new(), HRESULT_NOT_SUPPORTED),
                };
                if let Some(channel) = dev.channel {
                    out.sends.push((
                        channel,
                        messages::query_text_response(
                            dev.interface,
                            header.message,
                            &text,
                            hresult,
                        ),
                    ));
                }
            }
            DeviceRequest::TransferIn { urb, output_size } => {
                self.on_transfer(out, d, header.message, Dir::In, urb, output_size, &[]);
            }
            DeviceRequest::TransferOut { urb, data } => {
                let size = super::wire::len_u32(data.len());
                self.on_transfer(out, d, header.message, Dir::Out, urb, size, data);
            }
            DeviceRequest::Retract { reason } => {
                // 3.3.5.3.8: the client ends the channel and stops sharing
                // the device. Reason 1 is UsbRetractReason_BlockedByPolicy
                // (2.2.8).
                log::info!("[rdpeusb] the server took device {id} back, reason {reason}");
                let gone = self.devices.remove(d);
                if let Some(channel) = gone.channel {
                    self.channels.retain(|c| c.id != channel);
                    out.closes.push(channel);
                }
                out.events.push(UsbEvent::Retracted { device: id });
            }
        }
    }

    fn on_cancel(&mut self, out: &mut UsbOutput, d: usize, request: u32) {
        let dev = &mut self.devices[d];
        let id = dev.id;
        if let Some(at) = dev.aborts.iter().position(|a| a.request == request) {
            let abort = dev.aborts.remove(at);
            let result = urb::plain_result(urb::ABORT_PIPE, urb::USBD_STATUS_CANCELED);
            self.send_urb(
                out,
                d,
                abort.message,
                request,
                abort.no_ack,
                &result,
                urb::USBD_STATUS_CANCELED,
                None,
                0,
            );
            return;
        }
        match dev.pending.get_mut(&request) {
            Some(pending) if !pending.cancelled => {
                pending.cancelled = true;
                out.events.push(UsbEvent::Cancel {
                    device: id,
                    request,
                });
            }
            Some(_) => {}
            // 3.3.5.3.1: a request already completed ignores the cancel.
            None => log::debug!("[rdpeusb] device {id}: cancel of request {request}, not running"),
        }
    }

    #[allow(clippy::too_many_arguments)] // the fields of one IO_CONTROL message
    fn on_io_control(
        &mut self,
        out: &mut UsbOutput,
        d: usize,
        message: u32,
        internal: bool,
        code: u32,
        output_size: u32,
        request: u32,
    ) {
        let id = self.devices[d].id;
        if !matches!(self.devices[d].callback, Callback::Set(_)) {
            log::warn!("[rdpeusb] device {id}: IO control 0x{code:08x} before REGISTER_REQUEST_CALLBACK, dropped");
            return;
        }
        match (internal, code) {
            (true, IOCTL_TSUSBGD_IOCTL_USBDI_QUERY_BUS_TIME) => {
                let frame = self.frame();
                self.answer_u32(out, d, message, request, output_size, frame);
            }
            (false, IOCTL_INTERNAL_USB_GET_PORT_STATUS) => {
                self.answer_u32(
                    out,
                    d,
                    message,
                    request,
                    output_size,
                    PORT_ENABLED_AND_CONNECTED,
                );
            }
            (false, IOCTL_INTERNAL_USB_RESET_PORT) => {
                if self.devices[d].busy(request) {
                    log::warn!("[rdpeusb] device {id}: request {request} given again while it runs, dropped");
                    return;
                }
                self.begin(
                    out,
                    d,
                    request,
                    Pending {
                        message,
                        function: None,
                        no_ack: false,
                        endpoint: None,
                        cancelled: false,
                        kind: Kind::IoReset,
                    },
                    UsbOp::Reset,
                );
            }
            // A port cycle would have the device enumerated again, which a
            // shared device cannot be; an idle notification is completed at
            // once, as FreeRDP's client completes it: neither is a request
            // of the device.
            (
                false,
                IOCTL_INTERNAL_USB_CYCLE_PORT | IOCTL_INTERNAL_USB_SUBMIT_IDLE_NOTIFICATION,
            ) => {
                self.send_io(out, d, message, request, 0, 0, &[]);
            }
            _ => {
                log::debug!("[rdpeusb] device {id}: IO control 0x{code:08x} not supported");
                self.send_io(out, d, message, request, HRESULT_NOT_SUPPORTED, 0, &[]);
            }
        }
    }

    /// An IO control answered with one `UINT32`, or, when the server's
    /// buffer is smaller, ERROR_INSUFFICIENT_BUFFER with Information the
    /// size wanted and OutputBufferSize the server's, as 2.2.7.1 asks.
    fn answer_u32(
        &mut self,
        out: &mut UsbOutput,
        d: usize,
        message: u32,
        request: u32,
        output_size: u32,
        value: u32,
    ) {
        if output_size >= 4 {
            self.send_io(out, d, message, request, 0, 4, &value.to_le_bytes());
        } else {
            let zeros = vec![0u8; usize::try_from(output_size).unwrap_or_default()];
            self.send_io(
                out,
                d,
                message,
                request,
                HRESULT_INSUFFICIENT_BUFFER,
                4,
                &zeros,
            );
        }
    }

    #[allow(clippy::too_many_arguments)] // the fields of one IOCONTROL_COMPLETION
    fn send_io(
        &self,
        out: &mut UsbOutput,
        d: usize,
        message: u32,
        request: u32,
        hresult: u32,
        information: u32,
        output: &[u8],
    ) {
        let dev = &self.devices[d];
        let (Callback::Set(completion), Some(channel)) = (dev.callback, dev.channel) else {
            log::debug!("[rdpeusb] device {}: IO control {request} done, no completion interface to answer on", dev.id);
            return;
        };
        out.sends.push((
            channel,
            messages::iocontrol_completion(
                completion,
                message,
                request,
                hresult,
                information,
                output,
            ),
        ));
    }

    /// A URB's completion: URB_COMPLETION when data comes back, else
    /// URB_COMPLETION_NO_DATA with `written` (3.3.5.4.2, 3.3.5.4.3), nothing
    /// for a request the server marked NoAck (2.2.9.1.1).
    #[allow(clippy::too_many_arguments)] // the fields of one completion
    fn send_urb(
        &self,
        out: &mut UsbOutput,
        d: usize,
        message: u32,
        request: u32,
        no_ack: bool,
        result: &[u8],
        status: u32,
        data: Option<&[u8]>,
        written: u32,
    ) {
        if no_ack {
            return;
        }
        let dev = &self.devices[d];
        let (Callback::Set(completion), Some(channel)) = (dev.callback, dev.channel) else {
            log::debug!(
                "[rdpeusb] device {}: request {request} done, no completion interface to answer on",
                dev.id
            );
            return;
        };
        let hresult = urb_hresult(status);
        let bytes = match data {
            Some(data) if !data.is_empty() => {
                messages::urb_completion(completion, message, request, result, hresult, data)
            }
            _ => messages::urb_completion_no_data(
                completion, message, request, result, hresult, written,
            ),
        };
        out.sends.push((channel, bytes));
    }

    fn begin(&mut self, out: &mut UsbOutput, d: usize, request: u32, pending: Pending, op: UsbOp) {
        let dev = &mut self.devices[d];
        log::trace!("[rdpeusb] device {} request {request}: {op:?}", dev.id);
        dev.pending.insert(request, pending);
        out.events.push(UsbEvent::Request {
            device: dev.id,
            request,
            op,
        });
    }

    #[allow(clippy::too_many_arguments)] // the fields of one TRANSFER_*_REQUEST
    fn on_transfer(
        &mut self,
        out: &mut UsbOutput,
        d: usize,
        message: u32,
        dir: Dir,
        bytes: &[u8],
        output_size: u32,
        data: &[u8],
    ) {
        let id = self.devices[d].id;
        let mut r = Reader::new(bytes);
        let header = match urb::read_header(&mut r) {
            Ok(header) => header,
            Err(e) => {
                log::warn!(
                    "[rdpeusb] device {id}: a TS_URB of {} bytes, {e}, dropped",
                    bytes.len()
                );
                return;
            }
        };
        if !matches!(self.devices[d].callback, Callback::Set(_)) {
            log::warn!(
                "[rdpeusb] device {id}: request {} before REGISTER_REQUEST_CALLBACK, dropped",
                header.request
            );
            return;
        }
        if self.devices[d].busy(header.request) {
            log::warn!(
                "[rdpeusb] device {id}: request {} given again while it runs, dropped",
                header.request
            );
            return;
        }
        // From here the request is answered whatever is wrong with it, so
        // that no request of the server's waits for ever.
        if usize::from(header.size) != bytes.len() {
            log::warn!(
                "[rdpeusb] device {id}: request {} TS_URB Size {} is not its CbTsUrb {}",
                header.request,
                header.size,
                bytes.len()
            );
            self.fail(
                out,
                d,
                message,
                &header,
                None,
                urb::USBD_STATUS_INVALID_PARAMETER,
            );
            return;
        }
        let body = match urb::read_body(&header, &mut r) {
            Ok(body) => body,
            Err(e) => {
                log::warn!(
                    "[rdpeusb] device {id}: request {} function 0x{:x} {e}",
                    header.request,
                    header.function
                );
                self.fail(
                    out,
                    d,
                    message,
                    &header,
                    None,
                    urb::USBD_STATUS_INVALID_PARAMETER,
                );
                return;
            }
        };
        let running = self.devices[d].pending.len() + self.devices[d].aborts.len();
        if running >= MAX_PENDING {
            log::warn!(
                "[rdpeusb] device {id}: {running} requests running, request {} refused",
                header.request
            );
            self.fail(
                out,
                d,
                message,
                &header,
                Some(&body),
                urb::USBD_STATUS_INSUFFICIENT_RESOURCES,
            );
            return;
        }
        self.on_urb(out, d, message, header, dir, body, output_size, data);
    }

    /// A failed URB's result, shaped as its function's (2.2.10), so a server
    /// that reads past the header reads the structure it expects.
    fn fail(
        &self,
        out: &mut UsbOutput,
        d: usize,
        message: u32,
        header: &UrbHeader,
        body: Option<&TsUrb>,
        status: u32,
    ) {
        let result = match (header.function, body) {
            (urb::SELECT_CONFIGURATION, _) => {
                urb::select_configuration_result(header.function, status, 0, &[])
            }
            (urb::SELECT_INTERFACE, Some(TsUrb::SelectInterface { interface, .. })) => {
                urb::select_interface_result(
                    header.function,
                    status,
                    &InterfaceResult {
                        number: interface.number,
                        alternate: interface.alternate,
                        class: 0,
                        subclass: 0,
                        protocol: 0,
                        handle: 0,
                        pipes: Vec::new(),
                    },
                )
            }
            (urb::GET_CURRENT_FRAME_NUMBER, _) => {
                urb::frame_number_result(header.function, status, 0)
            }
            (urb::ISOCH_TRANSFER, _) => urb::isoch_result(header.function, status, 0, 0, &[]),
            _ => urb::plain_result(header.function, status),
        };
        self.send_urb(
            out,
            d,
            message,
            header.request,
            header.no_ack,
            &result,
            status,
            None,
            0,
        );
    }

    #[allow(clippy::too_many_arguments)] // the fields of one TS_URB and its message
    fn on_urb(
        &mut self,
        out: &mut UsbOutput,
        d: usize,
        message: u32,
        header: UrbHeader,
        dir: Dir,
        body: TsUrb,
        output_size: u32,
        data: &[u8],
    ) {
        let request = header.request;
        let function = header.function;
        let pending = |kind: Kind, endpoint: Option<u8>| Pending {
            message,
            function: Some(function),
            no_ack: header.no_ack,
            endpoint,
            cancelled: false,
            kind,
        };
        // A function whose direction 2.2.9 fixes, come the other way.
        let fixed_in = matches!(
            body,
            TsUrb::SelectConfiguration { .. }
                | TsUrb::SelectInterface { .. }
                | TsUrb::Pipe { .. }
                | TsUrb::FrameNumber
                | TsUrb::GetStatus { .. }
                | TsUrb::GetConfiguration
                | TsUrb::GetInterface { .. }
                | TsUrb::OsFeatureDescriptor { .. }
        );
        if fixed_in && dir == Dir::Out {
            log::warn!(
                "[rdpeusb] request {request}: function 0x{function:x} in a TRANSFER_OUT_REQUEST"
            );
            self.fail(
                out,
                d,
                message,
                &header,
                Some(&body),
                urb::USBD_STATUS_INVALID_PARAMETER,
            );
            return;
        }
        match body {
            TsUrb::SelectConfiguration { value: None, .. } => {
                self.begin(
                    out,
                    d,
                    request,
                    pending(Kind::Unconfigure, None),
                    UsbOp::SelectConfiguration { value: 0 },
                );
            }
            TsUrb::SelectConfiguration {
                value: Some(value),
                interfaces,
            } => {
                let known = self.devices[d].configuration(value).is_some_and(|config| {
                    interfaces
                        .iter()
                        .all(|i| config.setting(i.number, i.alternate).is_some())
                });
                if !known {
                    log::warn!("[rdpeusb] request {request}: configuration {value} or an interface of it is not the device's");
                    self.fail(
                        out,
                        d,
                        message,
                        &header,
                        None,
                        urb::USBD_STATUS_INVALID_PARAMETER,
                    );
                    return;
                }
                // SET_CONFIGURATION puts every interface at its setting 0
                // (USB 2.0 9.1.1.5): only the others need a step.
                let steps = interfaces
                    .iter()
                    .filter(|i| i.alternate != 0)
                    .map(|i| (i.number, i.alternate))
                    .collect();
                self.begin(
                    out,
                    d,
                    request,
                    pending(
                        Kind::SelectConfiguration {
                            value,
                            interfaces,
                            steps,
                        },
                        None,
                    ),
                    UsbOp::SelectConfiguration { value },
                );
            }
            TsUrb::SelectInterface { interface, .. } => {
                let known = self.devices[d].active.as_ref().is_some_and(|a| {
                    self.devices[d]
                        .configuration(a.value)
                        .and_then(|c| c.setting(interface.number, interface.alternate))
                        .is_some()
                });
                if !known {
                    log::warn!(
                        "[rdpeusb] request {request}: interface {} setting {} is not the configuration's",
                        interface.number,
                        interface.alternate
                    );
                    let body = TsUrb::SelectInterface {
                        configuration: 0,
                        interface,
                    };
                    self.fail(
                        out,
                        d,
                        message,
                        &header,
                        Some(&body),
                        urb::USBD_STATUS_INVALID_PARAMETER,
                    );
                    return;
                }
                let op = UsbOp::SelectInterface {
                    interface: interface.number,
                    alternate: interface.alternate,
                };
                self.begin(
                    out,
                    d,
                    request,
                    pending(Kind::SelectInterface(interface), None),
                    op,
                );
            }
            TsUrb::Pipe { pipe } => {
                let Some(found) = self.devices[d].pipe(pipe) else {
                    log::warn!(
                        "[rdpeusb] request {request}: pipe 0x{pipe:08x} is not one of the device's"
                    );
                    self.fail(
                        out,
                        d,
                        message,
                        &header,
                        None,
                        urb::USBD_STATUS_INVALID_PIPE_HANDLE,
                    );
                    return;
                };
                if function == urb::ABORT_PIPE {
                    self.abort_pipe(out, d, message, &header, found.endpoint);
                } else {
                    let op = UsbOp::ClearHalt {
                        endpoint: found.endpoint,
                    };
                    self.begin(
                        out,
                        d,
                        request,
                        pending(Kind::ClearHalt, Some(found.endpoint)),
                        op,
                    );
                }
            }
            TsUrb::FrameNumber => {
                let frame = self.frame();
                let result = urb::frame_number_result(function, urb::USBD_STATUS_SUCCESS, frame);
                self.send_urb(out, d, message, request, header.no_ack, &result, 0, None, 0);
            }
            TsUrb::Control { setup: s, .. } => {
                // The pipe handle is not read: WebUSB moves control
                // transfers on the default pipe alone.
                self.control(out, d, message, &header, dir, s, output_size, data);
            }
            TsUrb::BulkOrInterrupt { pipe, .. } => {
                let Some(found) = self.transfer_pipe(out, d, message, &header, dir, pipe, &[2, 3])
                else {
                    return;
                };
                match dir {
                    Dir::In => {
                        if output_size > MAX_TRANSFER_BYTES {
                            self.fail(
                                out,
                                d,
                                message,
                                &header,
                                None,
                                urb::USBD_STATUS_INVALID_PARAMETER,
                            );
                            return;
                        }
                        let op = UsbOp::TransferIn {
                            endpoint: found.endpoint,
                            length: output_size,
                        };
                        self.begin(
                            out,
                            d,
                            request,
                            pending(Kind::In { max: output_size }, Some(found.endpoint)),
                            op,
                        );
                    }
                    Dir::Out => {
                        let op = UsbOp::TransferOut {
                            endpoint: found.endpoint,
                            data: data.to_vec(),
                        };
                        self.begin(
                            out,
                            d,
                            request,
                            pending(Kind::Out { size: output_size }, Some(found.endpoint)),
                            op,
                        );
                    }
                }
            }
            TsUrb::Isoch {
                pipe,
                flags,
                start_frame,
                packets,
                ..
            } => {
                let Some(found) = self.transfer_pipe(out, d, message, &header, dir, pipe, &[1])
                else {
                    return;
                };
                self.isoch(
                    out,
                    d,
                    message,
                    &header,
                    dir,
                    found.endpoint,
                    flags,
                    start_frame,
                    &packets,
                    output_size,
                    data,
                );
            }
            TsUrb::Descriptor {
                index,
                descriptor_type,
                language,
            } => {
                let recipient = urb::recipient(function);
                let get = matches!(
                    function,
                    urb::GET_DESCRIPTOR_FROM_DEVICE
                        | urb::GET_DESCRIPTOR_FROM_ENDPOINT
                        | urb::GET_DESCRIPTOR_FROM_INTERFACE
                );
                if get != (dir == Dir::In) {
                    self.fail(
                        out,
                        d,
                        message,
                        &header,
                        None,
                        urb::USBD_STATUS_INVALID_PARAMETER,
                    );
                    return;
                }
                let value = u16::from_le_bytes([index, descriptor_type]);
                // GET_DESCRIPTOR is request 6 and SET_DESCRIPTOR 7 (USB 2.0
                // table 9-4).
                let (request_type, code) = if get {
                    (0x80 | recipient, 6)
                } else {
                    (recipient, 7)
                };
                self.control(
                    out,
                    d,
                    message,
                    &header,
                    dir,
                    setup(request_type, code, value, language, 0),
                    output_size,
                    data,
                );
            }
            TsUrb::Feature { selector, index } => {
                let recipient = urb::recipient(function);
                let set = matches!(
                    function,
                    urb::SET_FEATURE_TO_DEVICE
                        | urb::SET_FEATURE_TO_INTERFACE
                        | urb::SET_FEATURE_TO_ENDPOINT
                        | urb::SET_FEATURE_TO_OTHER
                );
                // SET_FEATURE (3) and CLEAR_FEATURE (1) have no data stage
                // and go to the device (USB 2.0 9.4.1, 9.4.9), whichever
                // message 2.2.9.10 carries them in.
                let s = setup(recipient, if set { 3 } else { 1 }, selector, index, 0);
                self.control(out, d, message, &header, Dir::Out, s, 0, &[]);
            }
            TsUrb::GetStatus { index } => {
                let s = setup(0x80 | urb::recipient(function), 0, 0, index, 0);
                self.control(out, d, message, &header, Dir::In, s, output_size, &[]);
            }
            TsUrb::VendorOrClass {
                request: code,
                value,
                index,
                ..
            } => {
                // The type, vendor 2 or class 1 (USB 2.0 9.3.1), and the
                // recipient come from the function and the direction from
                // the message; RequestTypeReservedBits, which drivers leave
                // 0, is not set, as FreeRDP's client does not set it.
                let kind = match function {
                    urb::VENDOR_DEVICE
                    | urb::VENDOR_INTERFACE
                    | urb::VENDOR_ENDPOINT
                    | urb::VENDOR_OTHER => 0x40,
                    _ => 0x20,
                };
                let s = setup(kind | urb::recipient(function), code, value, index, 0);
                self.control(out, d, message, &header, dir, s, output_size, data);
            }
            TsUrb::GetConfiguration => {
                // Answered from what the hub selected (2.2.9.13): the
                // device's configuration value, 0 when unconfigured.
                let value = self.devices[d].active.as_ref().map_or(0, |a| a.value);
                if output_size >= 1 {
                    let result = urb::plain_result(function, urb::USBD_STATUS_SUCCESS);
                    self.send_urb(
                        out,
                        d,
                        message,
                        request,
                        header.no_ack,
                        &result,
                        0,
                        Some(&[value]),
                        0,
                    );
                } else {
                    self.fail(
                        out,
                        d,
                        message,
                        &header,
                        None,
                        urb::USBD_STATUS_BUFFER_TOO_SMALL,
                    );
                }
            }
            TsUrb::GetInterface { interface } => {
                // GET_INTERFACE is request 10 to the interface (USB 2.0 9.4.4).
                let s = setup(0x81, 10, 0, interface, 0);
                self.control(out, d, message, &header, Dir::In, s, output_size, &[]);
            }
            TsUrb::OsFeatureDescriptor {
                recipient,
                interface,
                page,
                feature,
            } => {
                let Ok(length) = u16::try_from(output_size) else {
                    self.fail(
                        out,
                        d,
                        message,
                        &header,
                        None,
                        urb::USBD_STATUS_INVALID_PARAMETER,
                    );
                    return;
                };
                // 3.3.5.3.9: the OS string descriptor first, a standard
                // GET_DESCRIPTOR of string 0xEE, language 0, 0x12 bytes.
                let op = UsbOp::ControlIn {
                    setup: setup(0x80, 6, 0x03EE, 0, 0x12),
                    length: 0x12,
                };
                let os = OsFeature {
                    recipient,
                    interface,
                    page,
                    feature,
                    length,
                };
                self.begin(out, d, request, pending(Kind::OsString(os), None), op);
            }
            TsUrb::Unsupported => {
                log::debug!(
                    "[rdpeusb] request {request}: URB function 0x{function:x} not supported"
                );
                self.fail(
                    out,
                    d,
                    message,
                    &header,
                    None,
                    USBD_STATUS_INVALID_URB_FUNCTION,
                );
            }
        }
    }

    /// The pipe a bulk, interrupt or isochronous transfer names, when it is
    /// one of the device's, of one of `types`, its direction the message's;
    /// otherwise the request is failed and `None` comes back.
    #[allow(clippy::too_many_arguments)] // a transfer's fields and what it may be
    fn transfer_pipe(
        &self,
        out: &mut UsbOutput,
        d: usize,
        message: u32,
        header: &UrbHeader,
        dir: Dir,
        handle: u32,
        types: &[u8],
    ) -> Option<Pipe> {
        let Some(pipe) = self.devices[d].pipe(handle) else {
            log::warn!(
                "[rdpeusb] request {}: pipe 0x{handle:08x} is not one of the device's",
                header.request
            );
            self.fail(
                out,
                d,
                message,
                header,
                None,
                urb::USBD_STATUS_INVALID_PIPE_HANDLE,
            );
            return None;
        };
        let input = pipe.endpoint & 0x80 != 0;
        if !types.contains(&pipe.transfer_type) || input != (dir == Dir::In) {
            log::warn!(
                "[rdpeusb] request {}: function 0x{:x} on endpoint 0x{:02x}, which is not of its type or direction",
                header.request,
                header.function,
                pipe.endpoint
            );
            self.fail(
                out,
                d,
                message,
                header,
                None,
                urb::USBD_STATUS_INVALID_PARAMETER,
            );
            return None;
        }
        Some(pipe)
    }

    /// A control transfer with its setup packet, its wLength and direction
    /// bit made the transfer's. The standard requests WebUSB refuses as
    /// transfers go as the calls that do them.
    #[allow(clippy::too_many_arguments)] // a control transfer's fields
    fn control(
        &mut self,
        out: &mut UsbOutput,
        d: usize,
        message: u32,
        header: &UrbHeader,
        dir: Dir,
        mut s: [u8; 8],
        output_size: u32,
        data: &[u8],
    ) {
        let request = header.request;
        let length = match dir {
            Dir::In => output_size,
            Dir::Out => super::wire::len_u32(data.len()),
        };
        // A control transfer's data stage is wLength's 16 bits at most.
        let Ok(length16) = u16::try_from(length) else {
            log::warn!("[rdpeusb] request {request}: a control transfer of {length} bytes");
            self.fail(
                out,
                d,
                message,
                header,
                None,
                urb::USBD_STATUS_INVALID_PARAMETER,
            );
            return;
        };
        s[0] = match dir {
            Dir::In => s[0] | 0x80,
            Dir::Out => s[0] & 0x7F,
        };
        s[6..8].copy_from_slice(&length16.to_le_bytes());
        let value = u16::from_le_bytes([s[2], s[3]]);
        let index = u16::from_le_bytes([s[4], s[5]]);
        let pending = |kind: Kind| Pending {
            message,
            function: Some(header.function),
            no_ack: header.no_ack,
            endpoint: None,
            cancelled: false,
            kind,
        };
        // USB 2.0 table 9-4: SET_CONFIGURATION 9 to the device, SET_INTERFACE
        // 11 to an interface, CLEAR_FEATURE 1 of ENDPOINT_HALT (0) to an
        // endpoint.
        match (s[0] & 0x7F, s[1]) {
            (0x00, 9) => {
                let configuration = low(value);
                let op = UsbOp::SelectConfiguration {
                    value: configuration,
                };
                self.begin(
                    out,
                    d,
                    request,
                    pending(Kind::Standard(Change::Configuration(configuration))),
                    op,
                );
            }
            (0x01, 11) => {
                let (interface, alternate) = (low(index), low(value));
                let op = UsbOp::SelectInterface {
                    interface,
                    alternate,
                };
                self.begin(
                    out,
                    d,
                    request,
                    pending(Kind::Standard(Change::Interface(interface, alternate))),
                    op,
                );
            }
            (0x02, 1) if value == 0 => {
                let op = UsbOp::ClearHalt {
                    endpoint: low(index),
                };
                self.begin(
                    out,
                    d,
                    request,
                    pending(Kind::Standard(Change::Nothing)),
                    op,
                );
            }
            _ => match dir {
                Dir::In => {
                    let op = UsbOp::ControlIn { setup: s, length };
                    self.begin(out, d, request, pending(Kind::In { max: length }), op);
                }
                Dir::Out => {
                    let op = UsbOp::ControlOut {
                        setup: s,
                        data: data.to_vec(),
                    };
                    self.begin(out, d, request, pending(Kind::Out { size: length }), op);
                }
            },
        }
    }

    /// TS_URB_ISOCH_TRANSFER (2.2.9.8): each packet's room is from its
    /// Offset to the next one's, the last's to the buffer's end.
    #[allow(clippy::too_many_arguments)] // an isochronous transfer's fields
    fn isoch(
        &mut self,
        out: &mut UsbOutput,
        d: usize,
        message: u32,
        header: &UrbHeader,
        dir: Dir,
        endpoint: u8,
        flags: u32,
        start_frame: u32,
        packets: &[IsoPacket],
        output_size: u32,
        data: &[u8],
    ) {
        let request = header.request;
        let total = match dir {
            Dir::In => output_size,
            Dir::Out => super::wire::len_u32(data.len()),
        };
        if total > MAX_TRANSFER_BYTES {
            self.fail(
                out,
                d,
                message,
                header,
                None,
                urb::USBD_STATUS_INVALID_PARAMETER,
            );
            return;
        }
        let mut lengths = Vec::with_capacity(packets.len());
        for (at, packet) in packets.iter().enumerate() {
            let end = packets.get(at + 1).map_or(total, |next| next.offset);
            if packet.offset > end || end > total {
                log::warn!("[rdpeusb] request {request}: isochronous packet offsets out of order or past the buffer");
                self.fail(
                    out,
                    d,
                    message,
                    header,
                    None,
                    urb::USBD_STATUS_INVALID_PARAMETER,
                );
                return;
            }
            lengths.push(end - packet.offset);
        }
        // USBD_START_ISO_TRANSFER_ASAP has the host choose the frame, which
        // the result says; otherwise it is the driver's.
        let start_frame = if flags & urb::START_ISO_TRANSFER_ASAP != 0 {
            self.frame()
        } else {
            start_frame
        };
        if packets.is_empty() {
            let result = urb::isoch_result(
                header.function,
                urb::USBD_STATUS_SUCCESS,
                start_frame,
                0,
                &[],
            );
            self.send_urb(out, d, message, request, header.no_ack, &result, 0, None, 0);
            return;
        }
        let pending = |kind: Kind| Pending {
            message,
            function: Some(header.function),
            no_ack: header.no_ack,
            endpoint: Some(endpoint),
            cancelled: false,
            kind,
        };
        match dir {
            Dir::In => {
                let op = UsbOp::IsochIn {
                    endpoint,
                    packets: lengths.clone(),
                };
                self.begin(
                    out,
                    d,
                    request,
                    pending(Kind::IsochIn {
                        max: lengths,
                        start_frame,
                    }),
                    op,
                );
            }
            Dir::Out => {
                let first = packets.first().map_or(0, |p| p.offset);
                let from = usize::try_from(first).unwrap_or_default();
                let op = UsbOp::IsochOut {
                    endpoint,
                    data: data.get(from..).unwrap_or_default().to_vec(),
                    packets: lengths.clone(),
                };
                let offsets = packets.iter().map(|p| p.offset).collect();
                self.begin(
                    out,
                    d,
                    request,
                    pending(Kind::IsochOut {
                        offsets,
                        lengths,
                        start_frame,
                    }),
                    op,
                );
            }
        }
    }

    /// ABORT_PIPE: every request running on the pipe is cancelled, and the
    /// abort completes once none runs, as Windows completes it.
    fn abort_pipe(
        &mut self,
        out: &mut UsbOutput,
        d: usize,
        message: u32,
        header: &UrbHeader,
        endpoint: u8,
    ) {
        let dev = &mut self.devices[d];
        let id = dev.id;
        let mut running = false;
        for (&request, pending) in dev
            .pending
            .iter_mut()
            .filter(|(_, p)| p.endpoint == Some(endpoint))
        {
            running = true;
            if !pending.cancelled {
                pending.cancelled = true;
                out.events.push(UsbEvent::Cancel {
                    device: id,
                    request,
                });
            }
        }
        if running {
            dev.aborts.push(Abort {
                request: header.request,
                message,
                no_ack: header.no_ack,
                endpoint,
            });
        } else {
            let result = urb::plain_result(urb::ABORT_PIPE, urb::USBD_STATUS_SUCCESS);
            self.send_urb(
                out,
                d,
                message,
                header.request,
                header.no_ack,
                &result,
                0,
                None,
                0,
            );
        }
    }

    /// Completes each abort whose pipe has nothing left running.
    fn settle_aborts(&mut self, out: &mut UsbOutput, d: usize) {
        loop {
            let dev = &self.devices[d];
            let Some(at) = dev
                .aborts
                .iter()
                .position(|a| !dev.pending.values().any(|p| p.endpoint == Some(a.endpoint)))
            else {
                return;
            };
            let abort = self.devices[d].aborts.remove(at);
            let result = urb::plain_result(urb::ABORT_PIPE, urb::USBD_STATUS_SUCCESS);
            self.send_urb(
                out,
                d,
                abort.message,
                abort.request,
                abort.no_ack,
                &result,
                0,
                None,
                0,
            );
        }
    }

    /// The frontend's answer to a [`UsbEvent::Request`].
    pub fn complete(
        &mut self,
        device: UsbId,
        request: u32,
        completion: &UsbCompletion,
    ) -> UsbOutput {
        let mut out = UsbOutput::default();
        let Some(d) = self.device_index(device) else {
            log::debug!("[rdpeusb] completion of request {request} for device {device}, not shared, dropped");
            return out;
        };
        let Some(pending) = self.devices[d].pending.remove(&request) else {
            log::debug!(
                "[rdpeusb] device {device}: completion of request {request}, not running, dropped"
            );
            return out;
        };
        log::trace!("[rdpeusb] device {device} request {request} done: {completion:?}");
        self.finish(&mut out, d, request, pending, completion);
        self.settle_aborts(&mut out, d);
        out
    }

    fn finish(
        &mut self,
        out: &mut UsbOutput,
        d: usize,
        request: u32,
        pending: Pending,
        completion: &UsbCompletion,
    ) {
        let status = usbd_status(completion.status);
        let ok = completion.status == UsbStatus::Ok;
        let Some(function) = pending.function else {
            // The one IO control run on the device, the reset.
            let hresult = if ok { 0 } else { HRESULT_GEN_FAILURE };
            self.send_io(out, d, pending.message, request, hresult, 0, &[]);
            return;
        };
        let (message, no_ack) = (pending.message, pending.no_ack);
        match pending.kind {
            Kind::IoReset => {}
            Kind::In { max } => {
                let room = usize::try_from(max).unwrap_or(usize::MAX);
                let (status, data) = if completion.data.len() > room {
                    // More than the server's buffer: the device babbled, and
                    // nothing past the buffer goes (3.3.5.3.6).
                    (urb::USBD_STATUS_BABBLE_DETECTED, &[][..])
                } else {
                    (status, &completion.data[..])
                };
                let result = urb::plain_result(function, status);
                self.send_urb(
                    out,
                    d,
                    message,
                    request,
                    no_ack,
                    &result,
                    status,
                    Some(data),
                    0,
                );
            }
            Kind::Out { size } => {
                let result = urb::plain_result(function, status);
                self.send_urb(
                    out,
                    d,
                    message,
                    request,
                    no_ack,
                    &result,
                    status,
                    None,
                    completion.written.min(size),
                );
            }
            Kind::Standard(change) => {
                if ok {
                    self.apply(d, change);
                }
                let result = urb::plain_result(function, status);
                self.send_urb(out, d, message, request, no_ack, &result, status, None, 0);
            }
            Kind::SelectConfiguration {
                value,
                interfaces,
                mut steps,
            } => {
                if !ok {
                    let result = urb::select_configuration_result(function, status, 0, &[]);
                    self.send_urb(out, d, message, request, no_ack, &result, status, None, 0);
                    return;
                }
                if let Some((interface, alternate)) = steps.pop_front() {
                    let next = Pending {
                        kind: Kind::SelectConfiguration {
                            value,
                            interfaces,
                            steps,
                        },
                        ..pending
                    };
                    self.begin(
                        out,
                        d,
                        request,
                        next,
                        UsbOp::SelectInterface {
                            interface,
                            alternate,
                        },
                    );
                    return;
                }
                self.configured(
                    out,
                    d,
                    message,
                    request,
                    no_ack,
                    function,
                    value,
                    &interfaces,
                );
            }
            Kind::Unconfigure => {
                if ok {
                    self.devices[d].active = None;
                }
                let result = urb::select_configuration_result(function, status, 0, &[]);
                self.send_urb(out, d, message, request, no_ack, &result, status, None, 0);
            }
            Kind::SelectInterface(interface) => {
                let found = self.devices[d].active.as_ref().and_then(|a| {
                    let setting = self.devices[d]
                        .configuration(a.value)?
                        .setting(interface.number, interface.alternate)?;
                    Some((a.value, setting.clone()))
                });
                let (status, built) = match (ok, found) {
                    (true, Some((value, setting))) => {
                        self.apply(d, Change::Interface(interface.number, interface.alternate));
                        (
                            urb::USBD_STATUS_SUCCESS,
                            interface_result(value, &setting, &interface),
                        )
                    }
                    _ => {
                        let status = if ok {
                            urb::USBD_STATUS_INVALID_PARAMETER
                        } else {
                            status
                        };
                        let empty = InterfaceResult {
                            number: interface.number,
                            alternate: interface.alternate,
                            class: 0,
                            subclass: 0,
                            protocol: 0,
                            handle: 0,
                            pipes: Vec::new(),
                        };
                        (status, empty)
                    }
                };
                let result = urb::select_interface_result(function, status, &built);
                self.send_urb(out, d, message, request, no_ack, &result, status, None, 0);
            }
            Kind::ClearHalt => {
                let result = urb::plain_result(function, status);
                self.send_urb(out, d, message, request, no_ack, &result, status, None, 0);
            }
            Kind::IsochIn { max, start_frame } => {
                let (data, packets, errors) = isoch_in_result(&max, completion);
                let result = urb::isoch_result(function, status, start_frame, errors, &packets);
                self.send_urb(
                    out,
                    d,
                    message,
                    request,
                    no_ack,
                    &result,
                    status,
                    Some(&data),
                    0,
                );
            }
            Kind::IsochOut {
                offsets,
                lengths,
                start_frame,
            } => {
                let mut errors = 0u32;
                let mut written = 0u32;
                let packets: Vec<IsoPacket> = offsets
                    .iter()
                    .zip(&lengths)
                    .enumerate()
                    .map(|(at, (&offset, &length))| {
                        let (packet_status, sent) = completion
                            .packets
                            .get(at)
                            .copied()
                            .unwrap_or((completion.status, 0));
                        let sent = sent.min(length);
                        let code = usbd_status(packet_status);
                        if packet_status == UsbStatus::Ok {
                            written = written.saturating_add(sent);
                        } else {
                            errors += 1;
                        }
                        IsoPacket {
                            offset,
                            length: sent,
                            status: code,
                        }
                    })
                    .collect();
                let result = urb::isoch_result(function, status, start_frame, errors, &packets);
                self.send_urb(
                    out, d, message, request, no_ack, &result, status, None, written,
                );
            }
            Kind::OsString(os) => {
                // The OS string descriptor (3.3.5.3.9): type 3, signature
                // "MSFT100" in UTF-16LE, then the vendor code.
                let signature: Vec<u8> = "MSFT100"
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect();
                let vendor = completion
                    .data
                    .get(..18)
                    .filter(|d| ok && d[1] == 0x03 && d[2..16] == signature[..])
                    .map(|d| d[16]);
                let Some(vendor) = vendor else {
                    // No OS descriptor: the device stalls or answers another
                    // string (3.3.5.3.9).
                    let result = urb::plain_result(function, urb::USBD_STATUS_STALL_PID);
                    self.send_urb(
                        out,
                        d,
                        message,
                        request,
                        no_ack,
                        &result,
                        urb::USBD_STATUS_STALL_PID,
                        None,
                        0,
                    );
                    return;
                };
                // The feature descriptor is a vendor request with that
                // code, wValue the interface over the page and wIndex the
                // feature, as FreeRDP's client asks it; 3.3.5.3.9 says only
                // that the code is the request.
                let s = setup(
                    0xC0 | os.recipient,
                    vendor,
                    u16::from_le_bytes([os.page, os.interface]),
                    os.feature,
                    os.length,
                );
                let next = Pending {
                    kind: Kind::In {
                        max: u32::from(os.length),
                    },
                    ..pending
                };
                let op = UsbOp::ControlIn {
                    setup: s,
                    length: u32::from(os.length),
                };
                self.begin(out, d, request, next, op);
            }
        }
    }

    /// Sends the result of a selected configuration and makes it the
    /// device's.
    #[allow(clippy::too_many_arguments)] // the request and the configuration
    fn configured(
        &mut self,
        out: &mut UsbOutput,
        d: usize,
        message: u32,
        request: u32,
        no_ack: bool,
        function: u16,
        value: u8,
        interfaces: &[InterfaceRequest],
    ) {
        let Some(config) = self.devices[d].configuration(value) else {
            let result = urb::select_configuration_result(
                function,
                urb::USBD_STATUS_INVALID_PARAMETER,
                0,
                &[],
            );
            self.send_urb(
                out,
                d,
                message,
                request,
                no_ack,
                &result,
                urb::USBD_STATUS_INVALID_PARAMETER,
                None,
                0,
            );
            return;
        };
        let mut results = Vec::with_capacity(interfaces.len());
        for asked in interfaces {
            if let Some(setting) = config.setting(asked.number, asked.alternate) {
                results.push(interface_result(value, setting, asked));
            }
        }
        let size = 16 + results.iter().map(InterfaceResult::len).sum::<usize>();
        if size > urb::MAX_RESULT_LEN {
            let status = urb::USBD_STATUS_INSUFFICIENT_RESOURCES;
            let result = urb::select_configuration_result(function, status, 0, &[]);
            self.send_urb(out, d, message, request, no_ack, &result, status, None, 0);
            return;
        }
        let pipes = results
            .iter()
            .flat_map(|i| {
                i.pipes.iter().map(move |p| Pipe {
                    handle: p.handle,
                    interface: i.number,
                    endpoint: p.endpoint,
                    transfer_type: u8::try_from(p.pipe_type).unwrap_or_default(),
                })
            })
            .collect();
        self.devices[d].active = Some(Active {
            value,
            settings: interfaces.iter().map(|i| (i.number, i.alternate)).collect(),
            pipes,
        });
        log::debug!(
            "[rdpeusb] device {}: configuration {value} selected",
            self.devices[d].id
        );
        let result = urb::select_configuration_result(
            function,
            urb::USBD_STATUS_SUCCESS,
            configuration_handle(value),
            &results,
        );
        self.send_urb(out, d, message, request, no_ack, &result, 0, None, 0);
    }

    /// What a standard request changed of the device's state, once done.
    fn apply(&mut self, d: usize, change: Change) {
        let dev = &mut self.devices[d];
        match change {
            Change::Nothing => {}
            Change::Configuration(0) => dev.active = None,
            Change::Configuration(value) => {
                // A configuration set as a plain request starts every
                // interface at its setting 0 (USB 2.0 9.1.1.5).
                dev.active = dev.configuration(value).map(|config| {
                    let zero: Vec<&AltSetting> = config
                        .settings
                        .iter()
                        .filter(|s| s.alternate == 0)
                        .collect();
                    Active {
                        value,
                        settings: zero.iter().map(|s| (s.number, 0)).collect(),
                        pipes: zero.iter().flat_map(|s| pipes_of(value, s)).collect(),
                    }
                });
            }
            Change::Interface(number, alternate) => {
                let Some(active) = dev.active.as_mut() else {
                    return;
                };
                let Some(setting) = dev
                    .configurations
                    .iter()
                    .find(|c| c.value == active.value)
                    .and_then(|c| c.setting(number, alternate))
                else {
                    return;
                };
                active.settings.retain(|&(n, _)| n != number);
                active.settings.push((number, alternate));
                active.pipes.retain(|p| p.interface != number);
                active.pipes.extend(pipes_of(active.value, setting));
            }
        }
    }
}

fn pipes_of(value: u8, setting: &AltSetting) -> Vec<Pipe> {
    setting
        .endpoints
        .iter()
        .map(|ep| Pipe {
            handle: pipe_handle(value, setting.number, ep.address),
            interface: setting.number,
            endpoint: ep.address,
            transfer_type: ep.transfer_type(),
        })
        .collect()
}

/// A TS_USBD_INTERFACE_INFORMATION_RESULT of a setting the device has:
/// its pipes from its endpoint descriptors, handles the hub makes, and
/// MaximumTransferSize and PipeFlags echoed from the driver's request
/// (Windows ignores the first, 2.2.9.1.3's note).
fn interface_result(value: u8, setting: &AltSetting, asked: &InterfaceRequest) -> InterfaceResult {
    InterfaceResult {
        number: setting.number,
        alternate: setting.alternate,
        class: setting.class,
        subclass: setting.subclass,
        protocol: setting.protocol,
        handle: interface_handle(value, setting.number, setting.alternate),
        pipes: setting
            .endpoints
            .iter()
            .enumerate()
            .map(|(at, ep)| {
                let given = asked.pipes.get(at);
                PipeResult {
                    max_packet: ep.bytes_a_frame(),
                    endpoint: ep.address,
                    interval: ep.interval,
                    pipe_type: u32::from(ep.transfer_type()),
                    handle: pipe_handle(value, setting.number, ep.address),
                    max_transfer: given.map_or(u32::MAX, |p| p.max_transfer),
                    flags: given.map_or(0, |p| p.flags),
                }
            })
            .collect(),
    }
}

/// An isochronous read's result (2.2.10.5): the data of the packets that
/// came without error one after another, each packet's Offset where its
/// data starts in it, and a packet in error carrying none, which 2.2.10.5
/// says the client copies "if and only if" a packet has no error. FreeRDP's
/// client packs the data the same way.
fn isoch_in_result(max: &[u32], completion: &UsbCompletion) -> (Vec<u8>, Vec<IsoPacket>, u32) {
    let mut data = Vec::new();
    let mut packets = Vec::with_capacity(max.len());
    let mut errors = 0u32;
    let mut from = 0usize;
    for (at, &room) in max.iter().enumerate() {
        let (packet_status, length) = completion.packets.get(at).copied().unwrap_or((
            if completion.status == UsbStatus::Ok {
                UsbStatus::Error
            } else {
                completion.status
            },
            0,
        ));
        let length = usize::try_from(length).unwrap_or(usize::MAX);
        let available = completion.data.len().saturating_sub(from);
        let taken = length.min(available);
        let bytes = completion.data.get(from..from + taken).unwrap_or_default();
        from += taken;
        let offset = super::wire::len_u32(data.len());
        let fits = usize::try_from(room).is_ok_and(|room| taken <= room) && taken == length;
        if packet_status == UsbStatus::Ok && fits {
            data.extend_from_slice(bytes);
            packets.push(IsoPacket {
                offset,
                length: super::wire::len_u32(taken),
                status: urb::USBD_STATUS_SUCCESS,
            });
        } else {
            errors += 1;
            let status = if packet_status == UsbStatus::Ok {
                urb::USBD_STATUS_BABBLE_DETECTED
            } else {
                usbd_status(packet_status)
            };
            packets.push(IsoPacket {
                offset,
                length: 0,
                status,
            });
        }
    }
    (data, packets, errors)
}
