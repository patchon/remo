//! The hub played by a server: each channel's setup, a device's life as
//! Windows runs it, the requests answered alone, and the faults a server
//! can send.

use super::descriptors::build;
use super::messages::peer::{self, read_client, ClientMessage};
use super::messages::{ChannelCreated, DeviceRequest};
use super::urb::peer::{read_isoch, read_result, read_select_configuration, urb};
use super::urb::{self, InterfaceRequest, IsoPacket, PipeRequest, TsUrb};
use super::wire::{Mask, CAPABILITIES_INTERFACE, SERVER_NOTIFICATION_INTERFACE};
use super::*;
use crate::test_log;
use proptest::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

const CONTROL: u32 = 1;
const DEVICE_CHANNEL: u32 = 2;
const DEVICE: UsbId = 7;
const COMPLETION: u32 = 0x77;

/// A vendor board: interface 0 with a bulk pair and an interrupt endpoint,
/// interface 1 with no endpoint at setting 0 and an isochronous pair at 1.
fn configuration() -> Vec<u8> {
    let mut body = build::interface(
        0,
        0,
        [0xff, 0, 0],
        &[(0x81, 2, 512, 0), (0x02, 2, 512, 0), (0x83, 3, 64, 4)],
    );
    body.extend(build::interface(1, 0, [0xff, 1, 0], &[]));
    body.extend(build::interface(
        1,
        1,
        [0xff, 1, 0],
        &[(0x84, 1, 1024, 1), (0x05, 1, 1024, 1)],
    ));
    build::configuration(1, 2, &body)
}

fn info() -> UsbDeviceInfo {
    UsbDeviceInfo {
        device_descriptor: build::device(0x0200, [0xff, 0, 0], 0x1209, 0x0001, 0x0100, 1),
        configurations: vec![configuration()],
        product: Some("Test board".into()),
        manufacturer: Some("remo".into()),
        serial: Some("SN1".into()),
        high_speed: true,
    }
}

/// The server's three messages that set a channel up (1.3.1.1).
fn set_up(hub: &mut UsbHub, channel: u32) -> Vec<UsbOutput> {
    vec![
        hub.process(channel, &peer::capability_request(11, 1)),
        hub.process(
            channel,
            &peer::server_channel_created(
                12,
                ChannelCreated {
                    major: 1,
                    minor: 0,
                    capabilities: 0,
                },
            ),
        ),
        hub.process(
            channel,
            &peer::release(SERVER_NOTIFICATION_INTERFACE, Mask::Proxy, 13),
        ),
    ]
}

fn ready_hub() -> UsbHub {
    let mut hub = UsbHub::new();
    assert!(hub.wants(CHANNEL));
    assert!(!hub.wants("URBDRC2"));
    hub.opened(CONTROL);
    set_up(&mut hub, CONTROL);
    assert!(hub.ready());
    hub
}

/// A hub with the board added and its request completion interface given.
struct Lab {
    hub: UsbHub,
    interface: u32,
}

fn lab() -> Lab {
    let mut hub = ready_hub();
    hub.add_device(DEVICE, &info()).unwrap();
    hub.opened(DEVICE_CHANNEL);
    let outs = set_up(&mut hub, DEVICE_CHANNEL);
    let ClientMessage::AddDevice { device, .. } = read_client(&outs[2].sends[0].1) else {
        panic!("no ADD_DEVICE");
    };
    let interface = device.usb_device;
    let mut lab = Lab { hub, interface };
    let out = lab.send(&DeviceRequest::RegisterCallback {
        completion: Some(COMPLETION),
    });
    assert!(out.sends.is_empty() && out.events.is_empty());
    lab
}

impl Lab {
    fn send(&mut self, request: &DeviceRequest<'_>) -> UsbOutput {
        self.hub.process(
            DEVICE_CHANNEL,
            &peer::device_request(self.interface, 5, request),
        )
    }

    fn transfer_in(
        &mut self,
        function: u16,
        request: u32,
        body: &TsUrb,
        output_size: u32,
    ) -> UsbOutput {
        let bytes = urb(function, request, false, body);
        self.send(&DeviceRequest::TransferIn {
            urb: &bytes,
            output_size,
        })
    }

    fn transfer_out(
        &mut self,
        function: u16,
        request: u32,
        no_ack: bool,
        body: &TsUrb,
        data: &[u8],
    ) -> UsbOutput {
        let bytes = urb(function, request, no_ack, body);
        self.send(&DeviceRequest::TransferOut { urb: &bytes, data })
    }

    fn complete(&mut self, request: u32, completion: &UsbCompletion) -> UsbOutput {
        self.hub.complete(DEVICE, request, completion)
    }

    /// Selects configuration 1 with both interfaces at setting 0 and gives
    /// back the result's interfaces.
    fn configure(&mut self) -> Vec<urb::InterfaceResult> {
        let body = TsUrb::SelectConfiguration {
            value: Some(1),
            interfaces: vec![interface_request(0, 0, 3), interface_request(1, 0, 0)],
        };
        let out = self.transfer_in(urb::SELECT_CONFIGURATION, 20, &body, 0);
        assert_eq!(the_op(&out), (20, UsbOp::SelectConfiguration { value: 1 }));
        let done = self.complete(20, &ok());
        let ClientMessage::UrbCompletionNoData {
            result, request, ..
        } = the_send(&done)
        else {
            panic!("no URB_COMPLETION_NO_DATA");
        };
        assert_eq!(request, 20);
        let result = read_result(&result);
        assert_eq!(result.status, urb::USBD_STATUS_SUCCESS);
        let (handle, interfaces) = read_select_configuration(&result.rest);
        assert_ne!(handle, 0);
        interfaces
    }
}

fn interface_request(number: u8, alternate: u8, pipes: usize) -> InterfaceRequest {
    InterfaceRequest {
        number,
        alternate,
        pipes: vec![
            PipeRequest {
                max_packet: 0,
                max_transfer: 0x10_0000,
                flags: 0,
            };
            pipes
        ],
    }
}

fn ok() -> UsbCompletion {
    UsbCompletion {
        status: UsbStatus::Ok,
        data: Vec::new(),
        written: 0,
        packets: Vec::new(),
    }
}

fn read_of(data: &[u8]) -> UsbCompletion {
    UsbCompletion {
        data: data.to_vec(),
        ..ok()
    }
}

/// The one Request event of an output.
fn the_op(out: &UsbOutput) -> (u32, UsbOp) {
    match out.events.as_slice() {
        [UsbEvent::Request {
            device: DEVICE,
            request,
            op,
        }] => (*request, op.clone()),
        other => panic!("not one request: {other:?}"),
    }
}

/// The one message of an output, on the device's channel.
fn the_send(out: &UsbOutput) -> ClientMessage {
    match out.sends.as_slice() {
        [(DEVICE_CHANNEL, bytes)] => read_client(bytes),
        other => panic!(
            "not one message on the device channel: {:?}",
            out_lengths(other)
        ),
    }
}

fn out_lengths(sends: &[(u32, Vec<u8>)]) -> Vec<(u32, usize)> {
    sends.iter().map(|(c, b)| (*c, b.len())).collect()
}

fn pipe_of(interfaces: &[urb::InterfaceResult], endpoint: u8) -> u32 {
    interfaces
        .iter()
        .flat_map(|i| &i.pipes)
        .find(|p| p.endpoint == endpoint)
        .map(|p| p.handle)
        .unwrap()
}

#[test]
fn the_control_channel_is_set_up_by_the_capabilities_channel_created_and_the_release() {
    let mut hub = UsbHub::new();
    assert!(hub.opened(CONTROL).sends.is_empty());
    let outs = set_up(&mut hub, CONTROL);
    // 3.3.5.5.1: the capability request answered with version 1, S_OK.
    assert_eq!(
        read_client(&outs[0].sends[0].1),
        ClientMessage::CapabilityResponse {
            message: 11,
            capability: 1,
            result: 0
        }
    );
    // 2.2.5.1: CHANNEL_CREATED answered on interface 3 with 1.0.
    assert_eq!(
        read_client(&outs[1].sends[0].1),
        ClientMessage::ChannelCreated {
            message: 12,
            created: ChannelCreated {
                major: 1,
                minor: 0,
                capabilities: 0
            }
        }
    );
    assert!(
        outs[1].events.is_empty(),
        "not ready before the server's release"
    );
    assert_eq!(outs[2].events, [UsbEvent::Ready]);
    assert!(outs[2].sends.is_empty());
    assert!(hub.ready());
}

#[test]
fn the_release_before_channel_created_sets_up_as_well() {
    let mut hub = UsbHub::new();
    hub.opened(CONTROL);
    let early = hub.process(
        CONTROL,
        &peer::release(SERVER_NOTIFICATION_INTERFACE, Mask::Proxy, 1),
    );
    assert!(early.events.is_empty());
    let created = hub.process(
        CONTROL,
        &peer::server_channel_created(
            2,
            ChannelCreated {
                major: 1,
                minor: 0,
                capabilities: 0,
            },
        ),
    );
    assert_eq!(created.events, [UsbEvent::Ready]);
    // A second release changes nothing.
    let again = hub.process(
        CONTROL,
        &peer::release(SERVER_NOTIFICATION_INTERFACE, Mask::Proxy, 3),
    );
    assert!(again.events.is_empty());
}

#[test]
fn a_device_waits_for_the_control_channel() {
    let mut hub = UsbHub::new();
    assert!(hub.add_device(DEVICE, &info()).is_err());
    hub.opened(CONTROL);
    assert!(hub.add_device(DEVICE, &info()).is_err());
}

#[test]
fn a_device_asks_for_a_channel_and_its_add_device_follows_that_channel_s_setup() {
    let mut hub = ready_hub();
    let out = hub.add_device(DEVICE, &info()).unwrap();
    assert!(matches!(
        read_client(&out.sends[0].1),
        ClientMessage::AddVirtualChannel { .. }
    ));
    assert_eq!(out.sends[0].0, CONTROL);
    assert!(
        hub.add_device(DEVICE, &info()).is_err(),
        "an id is shared once"
    );

    assert!(hub.opened(DEVICE_CHANNEL).sends.is_empty());
    let outs = set_up(&mut hub, DEVICE_CHANNEL);
    assert_eq!(outs[0].sends[0].0, DEVICE_CHANNEL);
    assert_eq!(outs[2].events, [UsbEvent::Added { device: DEVICE }]);
    let ClientMessage::AddDevice { device, .. } = read_client(&outs[2].sends[0].1) else {
        panic!("no ADD_DEVICE");
    };
    assert_eq!(
        device.usb_device, 5,
        "FreeRDP's first, past the default interfaces"
    );
    assert_eq!(
        device.hardware_ids,
        ["USB\\VID_1209&PID_0001&REV_0100", "USB\\VID_1209&PID_0001"]
    );
    assert_eq!(
        device.compatibility_ids,
        [
            "USB\\Class_ff&SubClass_00&Prot_00",
            "USB\\Class_ff&SubClass_00",
            "USB\\Class_ff",
            "USB\\MS_COMP_WINUSB"
        ]
    );
    assert!(device.container_id.starts_with('{'));
    assert!(device.capabilities.high_speed);
    assert_eq!(device.capabilities.supported_usb_version, 0x200);
}

#[test]
fn descriptors_that_cannot_be_read_are_refused() {
    let mut hub = ready_hub();
    let mut bad = info();
    bad.device_descriptor.truncate(10);
    assert!(hub.add_device(1, &bad).is_err());
    let mut bad = info();
    bad.configurations.clear();
    assert!(hub.add_device(2, &bad).is_err());
    let mut bad = info();
    bad.configurations[0].truncate(20);
    assert!(hub.add_device(3, &bad).is_err());
    // Nothing was asked of the server for any of them.
    assert!(hub.add_device(4, &info()).is_ok());
}

#[test]
fn two_twins_get_their_own_instance_and_interface() {
    let mut hub = ready_hub();
    hub.add_device(1, &info()).unwrap();
    hub.add_device(2, &info()).unwrap();
    hub.opened(10);
    hub.opened(11);
    let a = set_up(&mut hub, 10).remove(2);
    let b = set_up(&mut hub, 11).remove(2);
    assert_eq!(a.events, [UsbEvent::Added { device: 1 }]);
    assert_eq!(b.events, [UsbEvent::Added { device: 2 }]);
    let (ClientMessage::AddDevice { device: a, .. }, ClientMessage::AddDevice { device: b, .. }) =
        (read_client(&a.sends[0].1), read_client(&b.sends[0].1))
    else {
        panic!("no ADD_DEVICE");
    };
    assert_ne!(a.usb_device, b.usb_device);
    assert_ne!(a.instance_id, b.instance_id);
}

#[test]
fn a_device_s_life_as_windows_runs_it() {
    let mut lab = lab();

    // QUERY_DEVICE_TEXT: the product string, and Windows' location form.
    let out = lab.send(&DeviceRequest::QueryText {
        text_type: 0,
        locale: 0x409,
    });
    let ClientMessage::QueryTextResponse {
        text,
        hresult,
        interface,
        ..
    } = the_send(&out)
    else {
        panic!("no QUERY_DEVICE_TEXT_RSP");
    };
    assert_eq!(
        (text.as_str(), hresult, interface),
        ("Test board", 0, lab.interface)
    );
    let out = lab.send(&DeviceRequest::QueryText {
        text_type: 1,
        locale: 0x409,
    });
    let ClientMessage::QueryTextResponse { text, .. } = the_send(&out) else {
        panic!("no QUERY_DEVICE_TEXT_RSP");
    };
    assert_eq!(text, "Port_#0001.Hub_#0001");

    // The device descriptor: GET_DESCRIPTOR from the device, 18 bytes.
    let body = TsUrb::Descriptor {
        index: 0,
        descriptor_type: 1,
        language: 0,
    };
    let out = lab.transfer_in(urb::GET_DESCRIPTOR_FROM_DEVICE, 1, &body, 18);
    assert_eq!(
        the_op(&out),
        (
            1,
            UsbOp::ControlIn {
                setup: [0x80, 6, 0, 1, 0, 0, 18, 0],
                length: 18
            }
        )
    );
    let descriptor = info().device_descriptor;
    let done = lab.complete(1, &read_of(&descriptor));
    let ClientMessage::UrbCompletion {
        interface,
        request,
        result,
        hresult,
        output,
        ..
    } = the_send(&done)
    else {
        panic!("no URB_COMPLETION");
    };
    assert_eq!((interface, request, hresult), (COMPLETION, 1, 0));
    assert_eq!(output, descriptor);
    let result = read_result(&result);
    assert_eq!(
        (result.function, result.status),
        (urb::GET_DESCRIPTOR_FROM_DEVICE, 0)
    );

    // A string descriptor in a language.
    let body = TsUrb::Descriptor {
        index: 2,
        descriptor_type: 3,
        language: 0x0409,
    };
    let out = lab.transfer_in(urb::GET_DESCRIPTOR_FROM_DEVICE, 2, &body, 255);
    assert_eq!(
        the_op(&out).1,
        UsbOp::ControlIn {
            setup: [0x80, 6, 2, 3, 0x09, 0x04, 255, 0],
            length: 255
        }
    );
    lab.complete(2, &read_of(&[4, 3, b'A', 0]));

    // SELECT_CONFIGURATION: the result's pipes come from the descriptors.
    let interfaces = lab.configure();
    assert_eq!(interfaces.len(), 2);
    let first = &interfaces[0];
    assert_eq!((first.number, first.alternate, first.class), (0, 0, 0xff));
    let endpoints: Vec<(u8, u32, u16, u8)> = first
        .pipes
        .iter()
        .map(|p| (p.endpoint, p.pipe_type, p.max_packet, p.interval))
        .collect();
    assert_eq!(
        endpoints,
        [(0x81, 2, 512, 0), (0x02, 2, 512, 0), (0x83, 3, 64, 4)]
    );
    assert_eq!(
        first.pipes[0].max_transfer, 0x10_0000,
        "echoed from the request"
    );
    assert!(interfaces[1].pipes.is_empty());
    let bulk_in = pipe_of(&interfaces, 0x81);
    let bulk_out = pipe_of(&interfaces, 0x02);
    let interrupt = pipe_of(&interfaces, 0x83);

    // GET_CONFIGURATION is answered from what was selected.
    let done = lab.transfer_in(urb::GET_CONFIGURATION, 3, &TsUrb::GetConfiguration, 1);
    assert!(done.events.is_empty());
    let ClientMessage::UrbCompletion { output, .. } = the_send(&done) else {
        panic!("no URB_COMPLETION");
    };
    assert_eq!(output, [1]);

    // A bulk write: URB_COMPLETION_NO_DATA with the bytes written.
    let body = TsUrb::BulkOrInterrupt {
        pipe: bulk_out,
        flags: 0,
    };
    let out = lab.transfer_out(
        urb::BULK_OR_INTERRUPT_TRANSFER,
        4,
        false,
        &body,
        &[1, 2, 3, 4, 5],
    );
    assert_eq!(
        the_op(&out),
        (
            4,
            UsbOp::TransferOut {
                endpoint: 0x02,
                data: vec![1, 2, 3, 4, 5]
            }
        )
    );
    let done = lab.complete(4, &UsbCompletion { written: 5, ..ok() });
    let ClientMessage::UrbCompletionNoData {
        output_size,
        hresult,
        ..
    } = the_send(&done)
    else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    assert_eq!((output_size, hresult), (5, 0));

    // A bulk read: URB_COMPLETION with the data.
    let body = TsUrb::BulkOrInterrupt {
        pipe: bulk_in,
        flags: 3,
    };
    let out = lab.transfer_in(urb::BULK_OR_INTERRUPT_TRANSFER, 5, &body, 0x32);
    assert_eq!(
        the_op(&out),
        (
            5,
            UsbOp::TransferIn {
                endpoint: 0x81,
                length: 0x32
            }
        )
    );
    let done = lab.complete(5, &read_of(&[9; 0x32]));
    let ClientMessage::UrbCompletion { output, .. } = the_send(&done) else {
        panic!("no URB_COMPLETION");
    };
    assert_eq!(output, [9; 0x32]);

    // A read that comes back empty is URB_COMPLETION_NO_DATA (3.3.5.3.6).
    lab.transfer_in(urb::BULK_OR_INTERRUPT_TRANSFER, 6, &body, 64);
    let done = lab.complete(6, &ok());
    assert!(matches!(
        the_send(&done),
        ClientMessage::UrbCompletionNoData { output_size: 0, .. }
    ));

    // An interrupt read, stalled: the status and a failing HResult.
    let body = TsUrb::BulkOrInterrupt {
        pipe: interrupt,
        flags: 3,
    };
    lab.transfer_in(urb::BULK_OR_INTERRUPT_TRANSFER, 7, &body, 64);
    let done = lab.complete(
        7,
        &UsbCompletion {
            status: UsbStatus::Stall,
            ..ok()
        },
    );
    let ClientMessage::UrbCompletionNoData {
        result, hresult, ..
    } = the_send(&done)
    else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    assert_eq!(read_result(&result).status, urb::USBD_STATUS_STALL_PID);
    assert_eq!(hresult, 0x8007_001F);

    // A vendor request each way.
    let vendor = |flags| TsUrb::VendorOrClass {
        flags,
        reserved_bits: 0,
        request: 0x42,
        value: 0x1234,
        index: 0x0001,
    };
    let out = lab.transfer_in(urb::VENDOR_DEVICE, 8, &vendor(1), 4);
    assert_eq!(
        the_op(&out).1,
        UsbOp::ControlIn {
            setup: [0xC0, 0x42, 0x34, 0x12, 1, 0, 4, 0],
            length: 4
        }
    );
    let done = lab.complete(8, &read_of(&[1, 2, 3, 4]));
    assert!(matches!(
        the_send(&done),
        ClientMessage::UrbCompletion { .. }
    ));
    let out = lab.transfer_out(urb::VENDOR_INTERFACE, 9, false, &vendor(0), &[7, 7]);
    assert_eq!(
        the_op(&out).1,
        UsbOp::ControlOut {
            setup: [0x41, 0x42, 0x34, 0x12, 1, 0, 2, 0],
            data: vec![7, 7]
        }
    );
    let done = lab.complete(9, &UsbCompletion { written: 2, ..ok() });
    assert!(matches!(
        the_send(&done),
        ClientMessage::UrbCompletionNoData { output_size: 2, .. }
    ));

    // The isochronous setting: SELECT_INTERFACE, then a read and a write.
    let body = TsUrb::SelectInterface {
        configuration: 0x4300_0001,
        interface: interface_request(1, 1, 2),
    };
    let out = lab.transfer_in(urb::SELECT_INTERFACE, 10, &body, 0);
    assert_eq!(
        the_op(&out).1,
        UsbOp::SelectInterface {
            interface: 1,
            alternate: 1
        }
    );
    let done = lab.complete(10, &ok());
    let ClientMessage::UrbCompletionNoData { result, .. } = the_send(&done) else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    let result = read_result(&result);
    let interface = urb::peer::read_interface_result(&mut super::wire::Reader::new(&result.rest));
    assert_eq!(interface.pipes.len(), 2);
    let iso_in = interface.pipes[0].handle;
    let iso_out = interface.pipes[1].handle;
    assert_eq!(interface.pipes[0].pipe_type, 1);

    let packets = |offsets: &[u32]| {
        offsets
            .iter()
            .map(|&offset| IsoPacket {
                offset,
                length: 0,
                status: 0,
            })
            .collect::<Vec<_>>()
    };
    let body = TsUrb::Isoch {
        pipe: iso_in,
        flags: 1 | urb::START_ISO_TRANSFER_ASAP,
        start_frame: 0,
        error_count: 0,
        packets: packets(&[0, 100, 200]),
    };
    let out = lab.transfer_in(urb::ISOCH_TRANSFER, 11, &body, 300);
    assert_eq!(
        the_op(&out).1,
        UsbOp::IsochIn {
            endpoint: 0x84,
            packets: vec![100, 100, 100]
        }
    );
    // The second packet failed: its data is not sent, the others packed.
    let done = lab.complete(
        11,
        &UsbCompletion {
            status: UsbStatus::Ok,
            data: [vec![1; 10], vec![2; 5], vec![3; 7]].concat(),
            written: 0,
            packets: vec![
                (UsbStatus::Ok, 10),
                (UsbStatus::Babble, 5),
                (UsbStatus::Ok, 7),
            ],
        },
    );
    let ClientMessage::UrbCompletion { result, output, .. } = the_send(&done) else {
        panic!("no URB_COMPLETION");
    };
    assert_eq!(output, [vec![1; 10], vec![3; 7]].concat());
    let (_, errors, got) = read_isoch(&read_result(&result).rest);
    assert_eq!(errors, 1);
    assert_eq!(
        got,
        [
            IsoPacket {
                offset: 0,
                length: 10,
                status: 0
            },
            IsoPacket {
                offset: 10,
                length: 0,
                status: urb::USBD_STATUS_BABBLE_DETECTED
            },
            IsoPacket {
                offset: 10,
                length: 7,
                status: 0
            },
        ]
    );

    let body = TsUrb::Isoch {
        pipe: iso_out,
        flags: 0,
        start_frame: 1234,
        error_count: 0,
        packets: packets(&[0, 3]),
    };
    let out = lab.transfer_out(urb::ISOCH_TRANSFER, 12, false, &body, &[1, 2, 3, 4, 5]);
    assert_eq!(
        the_op(&out).1,
        UsbOp::IsochOut {
            endpoint: 0x05,
            data: vec![1, 2, 3, 4, 5],
            packets: vec![3, 2]
        }
    );
    let done = lab.complete(
        12,
        &UsbCompletion {
            written: 5,
            packets: vec![(UsbStatus::Ok, 3), (UsbStatus::Ok, 2)],
            ..ok()
        },
    );
    let ClientMessage::UrbCompletionNoData {
        result,
        output_size,
        ..
    } = the_send(&done)
    else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    assert_eq!(output_size, 5);
    let (start, errors, _) = read_isoch(&read_result(&result).rest);
    assert_eq!((start, errors), (1234, 0));

    // A cancel: the frontend hears it and completes the request cancelled.
    lab.transfer_in(
        urb::BULK_OR_INTERRUPT_TRANSFER,
        13,
        &TsUrb::BulkOrInterrupt {
            pipe: bulk_in,
            flags: 3,
        },
        64,
    );
    let out = lab.send(&DeviceRequest::Cancel { request: 13 });
    assert_eq!(
        out.events,
        [UsbEvent::Cancel {
            device: DEVICE,
            request: 13
        }]
    );
    let done = lab.complete(
        13,
        &UsbCompletion {
            status: UsbStatus::Cancelled,
            ..ok()
        },
    );
    let ClientMessage::UrbCompletionNoData { result, .. } = the_send(&done) else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    assert_eq!(read_result(&result).status, urb::USBD_STATUS_CANCELED);
    // A cancel of a request done already is ignored (3.3.5.3.1).
    let out = lab.send(&DeviceRequest::Cancel { request: 13 });
    assert!(out.events.is_empty() && out.sends.is_empty());

    // RETRACT_DEVICE: the channel closes and the device is gone.
    let out = lab.send(&DeviceRequest::Retract { reason: 1 });
    assert_eq!(out.closes, [DEVICE_CHANNEL]);
    assert_eq!(out.events, [UsbEvent::Retracted { device: DEVICE }]);
    assert!(
        lab.complete(5, &ok()).sends.is_empty(),
        "nothing answered of a retracted device"
    );
}

#[test]
fn a_selected_interface_at_a_setting_other_than_0_is_a_second_step() {
    let mut lab = lab();
    let body = TsUrb::SelectConfiguration {
        value: Some(1),
        interfaces: vec![interface_request(0, 0, 3), interface_request(1, 1, 2)],
    };
    let out = lab.transfer_in(urb::SELECT_CONFIGURATION, 30, &body, 0);
    assert_eq!(the_op(&out).1, UsbOp::SelectConfiguration { value: 1 });
    let next = lab.complete(30, &ok());
    assert!(next.sends.is_empty());
    assert_eq!(
        the_op(&next),
        (
            30,
            UsbOp::SelectInterface {
                interface: 1,
                alternate: 1
            }
        )
    );
    let done = lab.complete(30, &ok());
    let ClientMessage::UrbCompletionNoData { result, .. } = the_send(&done) else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    let (_, interfaces) = read_select_configuration(&read_result(&result).rest);
    assert_eq!(interfaces[1].pipes.len(), 2);
}

#[test]
fn a_failed_configuration_is_said_with_no_interface() {
    let mut lab = lab();
    let body = TsUrb::SelectConfiguration {
        value: Some(1),
        interfaces: vec![interface_request(0, 0, 3)],
    };
    lab.transfer_in(urb::SELECT_CONFIGURATION, 31, &body, 0);
    let done = lab.complete(
        31,
        &UsbCompletion {
            status: UsbStatus::Error,
            ..ok()
        },
    );
    let ClientMessage::UrbCompletionNoData {
        result, hresult, ..
    } = the_send(&done)
    else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    let result = read_result(&result);
    assert_eq!(result.status, urb::USBD_STATUS_DEV_NOT_RESPONDING);
    assert_eq!(read_select_configuration(&result.rest), (0, vec![]));
    assert_eq!(hresult, 0x8007_001F);

    // A configuration the device does not have is refused unasked.
    let body = TsUrb::SelectConfiguration {
        value: Some(9),
        interfaces: vec![],
    };
    let done = lab.transfer_in(urb::SELECT_CONFIGURATION, 32, &body, 0);
    assert!(done.events.is_empty());
    assert!(matches!(
        the_send(&done),
        ClientMessage::UrbCompletionNoData { .. }
    ));
}

#[test]
fn standard_requests_webusb_refuses_go_as_their_calls() {
    let mut lab = lab();
    // SET_CONFIGURATION 1 as a plain control transfer.
    let control = |setup| TsUrb::Control {
        pipe: 0,
        flags: 8,
        timeout: None,
        setup,
    };
    let out = lab.transfer_out(
        urb::CONTROL_TRANSFER,
        40,
        false,
        &control([0, 9, 1, 0, 0, 0, 0, 0]),
        &[],
    );
    assert_eq!(the_op(&out).1, UsbOp::SelectConfiguration { value: 1 });
    let done = lab.complete(40, &ok());
    let ClientMessage::UrbCompletionNoData { result, .. } = the_send(&done) else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    assert_eq!(read_result(&result).rest, Vec::<u8>::new());
    // The configuration it set is the one GET_CONFIGURATION says.
    let done = lab.transfer_in(urb::GET_CONFIGURATION, 41, &TsUrb::GetConfiguration, 1);
    let ClientMessage::UrbCompletion { output, .. } = the_send(&done) else {
        panic!("no URB_COMPLETION");
    };
    assert_eq!(output, [1]);
    // SET_INTERFACE 1, setting 1.
    let out = lab.transfer_out(
        urb::CONTROL_TRANSFER_EX,
        42,
        false,
        &TsUrb::Control {
            pipe: 0,
            flags: 8,
            timeout: Some(5000),
            setup: [1, 11, 1, 0, 1, 0, 0, 0],
        },
        &[],
    );
    assert_eq!(
        the_op(&out).1,
        UsbOp::SelectInterface {
            interface: 1,
            alternate: 1
        }
    );
    lab.complete(42, &ok());
    // CLEAR_FEATURE(ENDPOINT_HALT) of endpoint 0x81, both ways it comes.
    let out = lab.transfer_out(
        urb::CONTROL_TRANSFER,
        43,
        false,
        &control([2, 1, 0, 0, 0x81, 0, 0, 0]),
        &[],
    );
    assert_eq!(the_op(&out).1, UsbOp::ClearHalt { endpoint: 0x81 });
    lab.complete(43, &ok());
    let body = TsUrb::Feature {
        selector: 0,
        index: 0x81,
    };
    let out = lab.transfer_in(urb::CLEAR_FEATURE_TO_ENDPOINT, 44, &body, 0);
    assert_eq!(the_op(&out).1, UsbOp::ClearHalt { endpoint: 0x81 });
    // Any other feature request is a control transfer to the device, with
    // no data stage, whichever message carried it.
    let body = TsUrb::Feature {
        selector: 1,
        index: 0,
    };
    let out = lab.transfer_in(urb::SET_FEATURE_TO_DEVICE, 45, &body, 0);
    assert_eq!(
        the_op(&out).1,
        UsbOp::ControlOut {
            setup: [0, 3, 1, 0, 0, 0, 0, 0],
            data: vec![]
        }
    );
}

#[test]
fn pipe_requests_go_by_the_hub_s_handles() {
    let mut lab = lab();
    let interfaces = lab.configure();
    let bulk_in = pipe_of(&interfaces, 0x81);
    for (n, function) in [
        urb::SYNC_RESET_PIPE_AND_CLEAR_STALL,
        urb::SYNC_RESET_PIPE,
        urb::SYNC_CLEAR_STALL,
    ]
    .into_iter()
    .enumerate()
    {
        let request = 50 + u32::try_from(n).unwrap();
        let out = lab.transfer_in(function, request, &TsUrb::Pipe { pipe: bulk_in }, 0);
        assert_eq!(the_op(&out), (request, UsbOp::ClearHalt { endpoint: 0x81 }));
        let done = lab.complete(request, &ok());
        assert!(matches!(
            the_send(&done),
            ClientMessage::UrbCompletionNoData { .. }
        ));
    }
    // A handle the hub never gave.
    let done = lab.transfer_in(urb::SYNC_RESET_PIPE, 60, &TsUrb::Pipe { pipe: 0xdead }, 0);
    let ClientMessage::UrbCompletionNoData { result, .. } = the_send(&done) else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    assert_eq!(
        read_result(&result).status,
        urb::USBD_STATUS_INVALID_PIPE_HANDLE
    );
    // A bulk read on the bulk write pipe is refused.
    let bulk_out = pipe_of(&interfaces, 0x02);
    let body = TsUrb::BulkOrInterrupt {
        pipe: bulk_out,
        flags: 1,
    };
    let done = lab.transfer_in(urb::BULK_OR_INTERRUPT_TRANSFER, 61, &body, 8);
    assert!(done.events.is_empty());
    let ClientMessage::UrbCompletionNoData { result, .. } = the_send(&done) else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    assert_eq!(
        read_result(&result).status,
        urb::USBD_STATUS_INVALID_PARAMETER
    );
}

#[test]
fn abort_pipe_cancels_what_runs_on_the_pipe_and_completes_after_it() {
    let mut lab = lab();
    let interfaces = lab.configure();
    let bulk_in = pipe_of(&interfaces, 0x81);
    let interrupt = pipe_of(&interfaces, 0x83);
    let read = |pipe| TsUrb::BulkOrInterrupt { pipe, flags: 3 };
    lab.transfer_in(urb::BULK_OR_INTERRUPT_TRANSFER, 70, &read(bulk_in), 64);
    lab.transfer_in(urb::BULK_OR_INTERRUPT_TRANSFER, 71, &read(bulk_in), 64);
    lab.transfer_in(urb::BULK_OR_INTERRUPT_TRANSFER, 72, &read(interrupt), 64);
    let out = lab.transfer_in(urb::ABORT_PIPE, 73, &TsUrb::Pipe { pipe: bulk_in }, 0);
    assert!(out.sends.is_empty(), "the abort waits");
    assert_eq!(
        out.events,
        [
            UsbEvent::Cancel {
                device: DEVICE,
                request: 70
            },
            UsbEvent::Cancel {
                device: DEVICE,
                request: 71
            }
        ]
    );
    let cancelled = UsbCompletion {
        status: UsbStatus::Cancelled,
        ..ok()
    };
    let first = lab.complete(70, &cancelled);
    assert_eq!(first.sends.len(), 1, "the read alone");
    let last = lab.complete(71, &cancelled);
    assert_eq!(last.sends.len(), 2, "the read and then the abort");
    let ClientMessage::UrbCompletionNoData {
        request, result, ..
    } = read_client(&last.sends[1].1)
    else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    assert_eq!(request, 73);
    assert_eq!(read_result(&result).status, 0);
    // A pipe with nothing running is aborted at once.
    let done = lab.transfer_in(urb::ABORT_PIPE, 74, &TsUrb::Pipe { pipe: bulk_in }, 0);
    assert!(matches!(
        the_send(&done),
        ClientMessage::UrbCompletionNoData { request: 74, .. }
    ));
}

#[test]
fn io_controls_that_need_no_device_are_answered_alone() {
    let mut lab = lab();
    let millis = Rc::new(Cell::new(0x1a5f_4b53u64));
    let clock = Rc::clone(&millis);
    lab.hub
        .set_clock(Rc::new(move || Duration::from_millis(clock.get())));
    let io = |internal, code, output_size, request| DeviceRequest::IoControl {
        internal,
        code,
        input: &[],
        output_size,
        request,
    };
    // 4.1.2 and 4.1.3: the bus time, the clock's millisecond.
    let out = lab.send(&io(true, 0x0022_4000, 4, 0));
    assert_eq!(
        the_send(&out),
        ClientMessage::IoCompletion {
            interface: COMPLETION,
            message: 5,
            request: 0,
            hresult: 0,
            information: 4,
            output: 0x1a5f_4b53u32.to_le_bytes().to_vec(),
        }
    );
    // The port is enabled and connected.
    let out = lab.send(&io(false, 0x0022_0013, 4, 1));
    let ClientMessage::IoCompletion { output, .. } = the_send(&out) else {
        panic!("no IOCONTROL_COMPLETION");
    };
    assert_eq!(output, [3, 0, 0, 0]);
    // A buffer too small: ERROR_INSUFFICIENT_BUFFER, the size wanted in
    // Information and the server's in OutputBufferSize (2.2.7.1).
    let out = lab.send(&io(false, 0x0022_0013, 2, 2));
    let ClientMessage::IoCompletion {
        hresult,
        information,
        output,
        ..
    } = the_send(&out)
    else {
        panic!("no IOCONTROL_COMPLETION");
    };
    assert_eq!((hresult, information, output.len()), (0x8007_007A, 4, 2));
    // Cycle port and the idle notification: done, no data.
    for (request, code) in [(3, 0x0022_001F), (4, 0x0022_0027)] {
        let out = lab.send(&io(false, code, 0, request));
        assert!(matches!(
            the_send(&out),
            ClientMessage::IoCompletion {
                hresult: 0,
                information: 0,
                ..
            }
        ));
    }
    // Anything else is not supported, and still answered.
    let out = lab.send(&io(false, 0x0022_001B, 4, 5));
    assert!(matches!(
        the_send(&out),
        ClientMessage::IoCompletion {
            hresult: 0x8007_0032,
            ..
        }
    ));
    let out = lab.send(&io(true, 0x1234, 4, 6));
    assert!(matches!(
        the_send(&out),
        ClientMessage::IoCompletion {
            hresult: 0x8007_0032,
            ..
        }
    ));
    // Reset port is the device's reset.
    let out = lab.send(&io(false, 0x0022_0007, 0, 7));
    assert_eq!(the_op(&out), (7, UsbOp::Reset));
    let done = lab.complete(7, &ok());
    assert!(matches!(
        the_send(&done),
        ClientMessage::IoCompletion {
            request: 7,
            hresult: 0,
            ..
        }
    ));

    // The frame number of a TS_URB is the same clock's.
    millis.set(1000);
    let done = lab.transfer_in(urb::GET_CURRENT_FRAME_NUMBER, 8, &TsUrb::FrameNumber, 0);
    let ClientMessage::UrbCompletionNoData { result, .. } = the_send(&done) else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    assert_eq!(read_result(&result).rest, 1000u32.to_le_bytes());
}

#[test]
fn without_a_clock_frame_numbers_count_the_asks() {
    let mut lab = lab();
    let frames: Vec<Vec<u8>> = (0..3)
        .map(|n| {
            let done = lab.transfer_in(urb::GET_CURRENT_FRAME_NUMBER, n, &TsUrb::FrameNumber, 0);
            let ClientMessage::UrbCompletionNoData { result, .. } = the_send(&done) else {
                panic!("no URB_COMPLETION_NO_DATA");
            };
            read_result(&result).rest
        })
        .collect();
    assert_eq!(
        frames,
        [0u32.to_le_bytes(), 1u32.to_le_bytes(), 2u32.to_le_bytes()]
    );
}

#[test]
fn a_no_ack_write_is_run_and_never_answered() {
    let mut lab = lab();
    let interfaces = lab.configure();
    let body = TsUrb::SelectInterface {
        configuration: 0,
        interface: interface_request(1, 1, 2),
    };
    lab.transfer_in(urb::SELECT_INTERFACE, 80, &body, 0);
    let done = lab.complete(80, &ok());
    let ClientMessage::UrbCompletionNoData { result, .. } = the_send(&done) else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    let interface =
        urb::peer::read_interface_result(&mut super::wire::Reader::new(&read_result(&result).rest));
    let iso_out = interface.pipes[1].handle;
    assert!(!interfaces.is_empty());
    let body = TsUrb::Isoch {
        pipe: iso_out,
        flags: 0,
        start_frame: 0,
        error_count: 0,
        packets: vec![IsoPacket {
            offset: 0,
            length: 0,
            status: 0,
        }],
    };
    let out = lab.transfer_out(urb::ISOCH_TRANSFER, 81, true, &body, &[1, 2]);
    assert!(matches!(the_op(&out).1, UsbOp::IsochOut { .. }));
    let done = lab.complete(
        81,
        &UsbCompletion {
            written: 2,
            packets: vec![(UsbStatus::Ok, 2)],
            ..ok()
        },
    );
    assert!(done.sends.is_empty());
}

#[test]
fn an_os_feature_descriptor_is_read_in_two_steps() {
    let mut lab = lab();
    let body = TsUrb::OsFeatureDescriptor {
        recipient: 0,
        interface: 0,
        page: 0,
        feature: 4,
    };
    let out = lab.transfer_in(urb::GET_MS_FEATURE_DESCRIPTOR, 90, &body, 40);
    assert_eq!(
        the_op(&out),
        (
            90,
            UsbOp::ControlIn {
                setup: [0x80, 6, 0xEE, 0x03, 0, 0, 0x12, 0],
                length: 0x12
            }
        )
    );
    let mut string = vec![0x12, 0x03];
    string.extend("MSFT100".encode_utf16().flat_map(u16::to_le_bytes));
    string.extend([0x20, 0]);
    let next = lab.complete(90, &read_of(&string));
    assert_eq!(
        the_op(&next),
        (
            90,
            UsbOp::ControlIn {
                setup: [0xC0, 0x20, 0, 0, 4, 0, 40, 0],
                length: 40
            }
        )
    );
    let done = lab.complete(90, &read_of(&[0x28, 0, 0, 0]));
    assert!(matches!(
        the_send(&done),
        ClientMessage::UrbCompletion { request: 90, .. }
    ));

    // A device with no OS string descriptor: the request stalls.
    lab.transfer_in(urb::GET_MS_FEATURE_DESCRIPTOR, 91, &body, 40);
    let done = lab.complete(
        91,
        &UsbCompletion {
            status: UsbStatus::Stall,
            ..ok()
        },
    );
    let ClientMessage::UrbCompletionNoData { result, .. } = the_send(&done) else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    assert_eq!(read_result(&result).status, urb::USBD_STATUS_STALL_PID);
}

#[test]
fn requests_out_of_sequence_or_malformed_never_wait_for_ever() {
    let mut hub = ready_hub();
    hub.add_device(DEVICE, &info()).unwrap();
    hub.opened(DEVICE_CHANNEL);
    let outs = set_up(&mut hub, DEVICE_CHANNEL);
    let ClientMessage::AddDevice { device, .. } = read_client(&outs[2].sends[0].1) else {
        panic!("no ADD_DEVICE");
    };
    let mut lab = Lab {
        hub,
        interface: device.usb_device,
    };
    // Before REGISTER_REQUEST_CALLBACK nothing can be answered: dropped.
    let out = lab.transfer_in(urb::GET_CURRENT_FRAME_NUMBER, 1, &TsUrb::FrameNumber, 0);
    assert!(out.sends.is_empty() && out.events.is_empty());
    lab.send(&DeviceRequest::RegisterCallback {
        completion: Some(COMPLETION),
    });
    // A TS_URB whose Size is not its CbTsUrb is answered as a failure.
    let mut bytes = urb(urb::GET_CURRENT_FRAME_NUMBER, 2, false, &TsUrb::FrameNumber);
    bytes.push(0);
    let out = lab.send(&DeviceRequest::TransferIn {
        urb: &bytes,
        output_size: 0,
    });
    let ClientMessage::UrbCompletionNoData {
        result, request, ..
    } = the_send(&out)
    else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    assert_eq!(request, 2);
    assert_eq!(
        read_result(&result).status,
        urb::USBD_STATUS_INVALID_PARAMETER
    );
    // A request id given again while it runs is dropped.
    let body = TsUrb::Descriptor {
        index: 0,
        descriptor_type: 1,
        language: 0,
    };
    assert_eq!(
        lab.transfer_in(urb::GET_DESCRIPTOR_FROM_DEVICE, 3, &body, 18)
            .events
            .len(),
        1
    );
    let again = lab.transfer_in(urb::GET_DESCRIPTOR_FROM_DEVICE, 3, &body, 18);
    assert!(again.events.is_empty() && again.sends.is_empty());
    // A function 2.2.9 has no structure for: INVALID_URB_FUNCTION.
    let out = lab.transfer_in(0x0003, 4, &TsUrb::Unsupported, 0);
    let ClientMessage::UrbCompletionNoData { result, .. } = the_send(&out) else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    assert_eq!(read_result(&result).status, 0x8000_0200);
    // A GET function in a TRANSFER_OUT_REQUEST.
    let out = lab.transfer_out(
        urb::GET_STATUS_FROM_DEVICE,
        5,
        false,
        &TsUrb::GetStatus { index: 0 },
        &[],
    );
    assert!(out.events.is_empty());
    assert!(matches!(
        the_send(&out),
        ClientMessage::UrbCompletionNoData { request: 5, .. }
    ));
    // A completion of nothing running is dropped.
    assert!(lab.complete(99, &ok()).sends.is_empty());
    // A function the device interface does not have: the failure packet.
    let mut message = Vec::new();
    super::wire::Header::proxy(lab.interface, 8, 0x999).write(&mut message);
    let out = lab.hub.process(DEVICE_CHANNEL, &message);
    assert_eq!(
        the_send(&out),
        ClientMessage::Failure {
            interface: lab.interface,
            mask: Mask::Stub,
            message: 8
        }
    );
    // QI_REQ: the failure QI_RSP.
    let out = lab
        .hub
        .process(DEVICE_CHANNEL, &peer::query_interface(lab.interface, 9));
    assert!(matches!(
        the_send(&out),
        ClientMessage::Failure { message: 9, .. }
    ));
    // A request on another device's interface, or on the control channel.
    let out = lab.hub.process(
        CONTROL,
        &peer::device_request(lab.interface, 1, &DeviceRequest::Cancel { request: 3 }),
    );
    assert!(out.events.is_empty() && out.sends.is_empty());
}

#[test]
fn a_server_running_past_the_bound_is_refused_not_kept_waiting() {
    let mut lab = lab();
    let body = TsUrb::Descriptor {
        index: 0,
        descriptor_type: 1,
        language: 0,
    };
    for request in 0..512 {
        assert_eq!(
            lab.transfer_in(urb::GET_DESCRIPTOR_FROM_DEVICE, request, &body, 18)
                .events
                .len(),
            1
        );
    }
    let out = lab.transfer_in(urb::GET_DESCRIPTOR_FROM_DEVICE, 512, &body, 18);
    assert!(out.events.is_empty());
    let ClientMessage::UrbCompletionNoData { result, .. } = the_send(&out) else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    assert_eq!(
        read_result(&result).status,
        urb::USBD_STATUS_INSUFFICIENT_RESOURCES
    );
}

#[test]
fn closing_channels_and_removing_devices() {
    // A device channel closed by the server: the device is retracted.
    let mut lab = lab();
    let out = lab.hub.closed(DEVICE_CHANNEL);
    assert_eq!(out.events, [UsbEvent::Retracted { device: DEVICE }]);

    // The person stops sharing: its channel closes.
    let mut lab = self::lab();
    let out = lab.hub.remove_device(DEVICE);
    assert_eq!(out.closes, [DEVICE_CHANNEL]);
    assert!(out.events.is_empty());
    assert!(lab.hub.closed(DEVICE_CHANNEL).events.is_empty());

    // The control channel closed: every device channel goes with it.
    let mut lab = self::lab();
    lab.hub.opened(9); // idle
    let out = lab.hub.closed(CONTROL);
    assert_eq!(out.events, [UsbEvent::Gone]);
    assert_eq!(out.closes, [DEVICE_CHANNEL, 9]);
    assert!(!lab.hub.ready());
    // The next channel opened is a control channel again.
    lab.hub.opened(20);
    set_up(&mut lab.hub, 20);
    assert!(lab.hub.ready());
}

#[test]
fn a_channel_no_device_waits_for_is_kept_idle_and_bounded() {
    let mut hub = ready_hub();
    for channel in 10..18 {
        assert!(hub.opened(channel).closes.is_empty());
        // Its setup is answered, and adds nothing.
        let outs = set_up(&mut hub, channel);
        assert_eq!(outs[0].sends.len(), 1);
        assert!(outs[2].events.is_empty() && outs[2].sends.is_empty());
    }
    assert_eq!(hub.opened(18).closes, [18]);
}

#[test]
fn a_server_of_another_major_version_has_its_channel_closed() {
    let mut hub = UsbHub::new();
    hub.opened(CONTROL);
    let out = hub.process(
        CONTROL,
        &peer::server_channel_created(
            1,
            ChannelCreated {
                major: 2,
                minor: 0,
                capabilities: 0,
            },
        ),
    );
    assert_eq!(out.closes, [CONTROL]);
    assert_eq!(out.events, [UsbEvent::Gone]);
    assert!(!hub.ready());
    // A later minor version is answered with 1.0.
    let mut hub = UsbHub::new();
    hub.opened(CONTROL);
    let out = hub.process(
        CONTROL,
        &peer::server_channel_created(
            1,
            ChannelCreated {
                major: 1,
                minor: 1,
                capabilities: 4,
            },
        ),
    );
    assert!(matches!(
        read_client(&out.sends[0].1),
        ClientMessage::ChannelCreated {
            created: ChannelCreated {
                major: 1,
                minor: 0,
                capabilities: 0
            },
            ..
        }
    ));
}

#[test]
fn an_unknown_function_on_the_capabilities_interface_gets_the_failure_packet() {
    let mut hub = UsbHub::new();
    hub.opened(CONTROL);
    let mut message = Vec::new();
    super::wire::Header {
        interface: CAPABILITIES_INTERFACE,
        mask: Mask::None,
        message: 4,
        function: Some(0x555),
    }
    .write(&mut message);
    let out = hub.process(CONTROL, &message);
    assert_eq!(
        read_client(&out.sends[0].1),
        ClientMessage::Failure {
            interface: 0,
            mask: Mask::None,
            message: 4
        }
    );
    // Data on a channel never opened, and a message with no header.
    assert!(hub.process(42, &message).sends.is_empty());
    assert!(hub.process(CONTROL, &[1, 2, 3]).sends.is_empty());
}

/// A transfer's bytes in no log line at any level and in no `Debug` of
/// what the hub hands on (CLAUDE.md, Devices from this computer).
#[test]
fn a_transfer_s_bytes_are_in_no_line_and_no_debug() {
    test_log::install();
    let marker = "usb-secret-7f3a";
    let mut lab = lab();
    let interfaces = lab.configure();
    let bulk_in = pipe_of(&interfaces, 0x81);
    let bulk_out = pipe_of(&interfaces, 0x02);
    let mut debugs = Vec::new();
    let body = TsUrb::BulkOrInterrupt {
        pipe: bulk_out,
        flags: 0,
    };
    let out = lab.transfer_out(
        urb::BULK_OR_INTERRUPT_TRANSFER,
        1,
        false,
        &body,
        marker.as_bytes(),
    );
    debugs.push(format!("{out:?}"));
    debugs.push(format!("{:?}", out.events));
    let done = lab.complete(
        1,
        &UsbCompletion {
            written: 15,
            ..ok()
        },
    );
    debugs.push(format!("{done:?}"));
    let body = TsUrb::BulkOrInterrupt {
        pipe: bulk_in,
        flags: 3,
    };
    let out = lab.transfer_in(urb::BULK_OR_INTERRUPT_TRANSFER, 2, &body, 64);
    debugs.push(format!("{out:?}"));
    let completion = read_of(marker.as_bytes());
    debugs.push(format!("{completion:?}"));
    let done = lab.complete(2, &completion);
    debugs.push(format!("{done:?}"));
    // The capture is live: the hub wrote lines at trace.
    let lines: Vec<String> = test_log::records()
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    assert!(
        lines.iter().any(|l| l.contains("[rdpeusb]")),
        "the capture is live"
    );
    for form in crate::testing::marker_forms(marker) {
        for line in lines.iter().chain(&debugs) {
            assert!(!line.contains(&form), "{form:?} in {line:?}");
        }
    }
    // The bytes do go to the server, which is what the channel is for.
    let ClientMessage::UrbCompletion { output, .. } = the_send(&done) else {
        panic!("no URB_COMPLETION");
    };
    assert_eq!(output, marker.as_bytes());
}

#[test]
fn a_cancelled_os_descriptor_step_says_cancelled() {
    let mut lab = lab();
    let body = TsUrb::OsFeatureDescriptor {
        recipient: 0,
        interface: 0,
        page: 0,
        feature: 4,
    };
    lab.transfer_in(urb::GET_MS_FEATURE_DESCRIPTOR, 92, &body, 40);
    let out = lab.send(&DeviceRequest::Cancel { request: 92 });
    assert_eq!(
        out.events,
        [UsbEvent::Cancel {
            device: DEVICE,
            request: 92
        }]
    );
    let done = lab.complete(
        92,
        &UsbCompletion {
            status: UsbStatus::Cancelled,
            ..ok()
        },
    );
    let ClientMessage::UrbCompletionNoData { result, .. } = the_send(&done) else {
        panic!("no URB_COMPLETION_NO_DATA");
    };
    assert_eq!(read_result(&result).status, urb::USBD_STATUS_CANCELED);
}

#[test]
fn the_device_text_falls_back_to_the_maker_then_the_ids() {
    let text_of = |product: Option<&str>, manufacturer: Option<&str>| {
        let mut hub = ready_hub();
        let mut device = info();
        device.product = product.map(str::to_owned);
        device.manufacturer = manufacturer.map(str::to_owned);
        hub.add_device(DEVICE, &device).unwrap();
        hub.opened(DEVICE_CHANNEL);
        let outs = set_up(&mut hub, DEVICE_CHANNEL);
        let ClientMessage::AddDevice { device, .. } = read_client(&outs[2].sends[0].1) else {
            panic!("no ADD_DEVICE");
        };
        let request = DeviceRequest::QueryText {
            text_type: 0,
            locale: 0x409,
        };
        let out = hub.process(
            DEVICE_CHANNEL,
            &peer::device_request(device.usb_device, 1, &request),
        );
        let ClientMessage::QueryTextResponse { text, .. } = the_send(&out) else {
            panic!("no QUERY_DEVICE_TEXT_RSP");
        };
        text
    };
    assert_eq!(text_of(Some("Board\0X"), None), "BoardX");
    assert_eq!(text_of(Some(" Probe\u{0}\u{7} "), Some("remo")), "Probe");
    assert_eq!(text_of(None, Some("Acme")), "Acme USB device");
    assert_eq!(text_of(Some("  "), None), "USB device VID_1209&PID_0001");
    let long = "x".repeat(300);
    assert_eq!(text_of(Some(&long), None).len(), 126);
}

/// One call into the hub, as a property drives it.
#[derive(Clone, Debug)]
enum Call {
    Opened(u32),
    Closed(u32),
    Process(u32, Vec<u8>),
    /// A whole request of the server's on the device's interface, its TS_URB
    /// made of the given function and bytes.
    Request(u32, u8, u16, Vec<u8>),
    Add(UsbId),
    Remove(UsbId),
    Complete(UsbId, u32, u8, Vec<u8>, Vec<(u8, u32)>),
}

fn call_strategy() -> impl Strategy<Value = Call> {
    let channel = 0u32..5;
    prop_oneof![
        channel.clone().prop_map(Call::Opened),
        channel.clone().prop_map(Call::Closed),
        (channel.clone(), prop::collection::vec(any::<u8>(), 0..80))
            .prop_map(|(c, b)| Call::Process(c, b)),
        (
            channel,
            0u8..10,
            0u16..0x40,
            prop::collection::vec(any::<u8>(), 0..60)
        )
            .prop_map(|(c, k, f, b)| Call::Request(c, k, f, b)),
        (0u32..3).prop_map(Call::Add),
        (0u32..3).prop_map(Call::Remove),
        (
            0u32..3,
            0u32..8,
            0u8..5,
            prop::collection::vec(any::<u8>(), 0..40),
            prop::collection::vec((0u8..5, 0u32..50), 0..4)
        )
            .prop_map(|(d, r, s, data, p)| Call::Complete(d, r, s, data, p)),
    ]
}

fn status_of(n: u8) -> UsbStatus {
    match n {
        0 => UsbStatus::Ok,
        1 => UsbStatus::Stall,
        2 => UsbStatus::Babble,
        3 => UsbStatus::Error,
        _ => UsbStatus::Cancelled,
    }
}

proptest! {
    /// The hub fed anything on any channel after any calls never panics,
    /// and never says anything of a device the frontend did not share.
    #[test]
    fn the_hub_takes_any_sequence_of_calls(calls in prop::collection::vec(call_strategy(), 0..60)) {
        let mut hub = ready_hub();
        hub.add_device(0, &info()).unwrap();
        for call in calls {
            let out = match call {
                Call::Opened(c) => {
                    let mut out = hub.opened(c);
                    for step in set_up(&mut hub, c) {
                        out.sends.extend(step.sends);
                        out.events.extend(step.events);
                    }
                    out
                }
                Call::Closed(c) => hub.closed(c),
                Call::Process(c, bytes) => hub.process(c, &bytes),
                Call::Request(c, kind, function, bytes) => {
                    // Interfaces from 5: the first device's, then the others'.
                    let interface = 5 + u32::from(kind % 3);
                    let mut urb_bytes = Vec::new();
                    urb_bytes.extend(u16::try_from(8 + bytes.len()).unwrap().to_le_bytes());
                    urb_bytes.extend(function.to_le_bytes());
                    urb_bytes.extend(u32::from(kind).to_le_bytes());
                    urb_bytes.extend(&bytes);
                    let request = match kind {
                        0 => DeviceRequest::RegisterCallback { completion: Some(9) },
                        1..=3 => DeviceRequest::TransferIn { urb: &urb_bytes, output_size: u32::from(function) },
                        4 | 5 => DeviceRequest::TransferOut { urb: &urb_bytes, data: &bytes },
                        6 => DeviceRequest::Cancel { request: u32::from(function % 8) },
                        7 => DeviceRequest::IoControl { internal: function % 2 == 0, code: 0x0022_0000 | u32::from(function), input: &bytes, output_size: 4, request: 1 },
                        8 => DeviceRequest::QueryText { text_type: u32::from(function % 3), locale: 0 },
                        _ => DeviceRequest::Retract { reason: 1 },
                    };
                    hub.process(c, &peer::device_request(interface, 1, &request))
                }
                Call::Add(d) => hub.add_device(d, &info()).unwrap_or_default(),
                Call::Remove(d) => hub.remove_device(d),
                Call::Complete(d, r, s, data, packets) => hub.complete(d, r, &UsbCompletion {
                    status: status_of(s),
                    data,
                    written: 3,
                    packets: packets.into_iter().map(|(s, n)| (status_of(s), n)).collect(),
                }),
            };
            for event in &out.events {
                let device = match event {
                    UsbEvent::Added { device } | UsbEvent::Request { device, .. }
                    | UsbEvent::Cancel { device, .. } | UsbEvent::Retracted { device } => Some(*device),
                    UsbEvent::Ready | UsbEvent::Gone => None,
                };
                prop_assert!(device.is_none_or(|d| d < 3));
            }
        }
    }
}
