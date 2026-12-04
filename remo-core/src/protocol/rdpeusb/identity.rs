//! What ADD_DEVICE says of a device (MS-RDPEUSB 2.2.4.2): its instance,
//! hardware and compatibility ids and its container id, made from its
//! descriptors the way Windows' USB hub names a device it enumerates, and
//! its USB_DEVICE_CAPABILITIES (2.2.11).
//!
//! The server recognises a device by its HardwareIds (1.3.1.2), so those
//! are Windows' own: `USB\VID_v&PID_p&REV_r` and `USB\VID_v&PID_p`. The
//! compatibility ids are what Windows gives a single-function device, the
//! class triple of its device descriptor, or of its first interface when
//! the device descriptor leaves the class to the interfaces, and for a
//! composite device the `USB\DevClass_` triple and `USB\COMPOSITE`, which
//! loads Windows' generic parent driver for it on the server.
//!
//! # Attribution
//!
//! USB_DEVICE_CAPABILITIES' values the specification leaves to the client
//! (the bus interface version, the USBDI version and the isochronous jitter
//! buffer) are FreeRDP 3.34.1's client's (`channels/urbdrc/client/urbdrc_main.c`:
//! Copyright 2012 Atrust corp., Copyright 2012 Alfred Liu; Apache License,
//! Version 2.0). The licence's text and these notices are in
//! `tools/adapted-notices/` and in the notices the proxy serves
//! (`static/third-party-notices.txt`, Adapted code).

use super::descriptors::{Configuration, DeviceDescriptor};
use super::messages::Capabilities;
use sha2::{Digest, Sha256};

/// USB_DEVICE_CAPABILITIES' UsbBusInterfaceVersion: the USBDI bus interface
/// version, 2 being the one with every function, DeviceIsHighSpeed's
/// included (2.2.11 allows 0 to 2; a 0 forbids reporting high speed).
const BUS_INTERFACE_VERSION: u32 = 2;
/// USB_DEVICE_CAPABILITIES' USBDI_Version, 0x500 or 0x600 (2.2.11).
const USBDI_VERSION: u32 = 0x600;
/// NoAckIsochWriteJitterBufferSizeInMs (2.2.11): nonzero says this client
/// takes isochronous writes the server wants no completion of, and how many
/// milliseconds of them it expects outstanding, 10 to 512. The value is
/// FreeRDP's client's (`urbdrc_main.c`), which Windows servers have run
/// against; the specification leaves the choice to the client.
pub(crate) const NO_ACK_ISOCH_JITTER_MS: u32 = 80;

/// The hardware ids (2.2.4.2), most specific first.
pub(crate) fn hardware_ids(device: &DeviceDescriptor) -> Vec<String> {
    vec![
        format!(
            "USB\\VID_{:04X}&PID_{:04X}&REV_{:04X}",
            device.vendor, device.product, device.bcd_device
        ),
        format!("USB\\VID_{:04X}&PID_{:04X}", device.vendor, device.product),
    ]
}

/// Whether Windows takes the device as composite, a device of several
/// functions its generic parent driver splits: its class left to its
/// interfaces (0), or the Interface Association triple 0xEF, 0x02, 0x01;
/// several interfaces; one configuration.
pub(crate) fn is_composite(device: &DeviceDescriptor, configurations: &[Configuration]) -> bool {
    let class_allows =
        device.class == 0 || (device.class, device.subclass, device.protocol) == (0xEF, 0x02, 0x01);
    let several_interfaces = configurations
        .first()
        .is_some_and(|c| c.interface_count > 1);
    class_allows && several_interfaces && device.configurations <= 1 && configurations.len() == 1
}

/// The compatibility ids (2.2.4.2), most specific first.
pub(crate) fn compatibility_ids(
    device: &DeviceDescriptor,
    configurations: &[Configuration],
) -> Vec<String> {
    let triple = |prefix: &str, class: u8, subclass: u8, protocol: u8| {
        vec![
            format!("USB\\{prefix}_{class:02x}&SubClass_{subclass:02x}&Prot_{protocol:02x}"),
            format!("USB\\{prefix}_{class:02x}&SubClass_{subclass:02x}"),
            format!("USB\\{prefix}_{class:02x}"),
        ]
    };
    if is_composite(device, configurations) {
        let mut ids = triple("DevClass", device.class, device.subclass, device.protocol);
        ids.push("USB\\COMPOSITE".to_owned());
        return ids;
    }
    let mut ids = if device.class != 0 {
        triple("Class", device.class, device.subclass, device.protocol)
    } else {
        // The class is the interfaces': a device of one function has one,
        // the first interface's first setting.
        match configurations
            .first()
            .and_then(|c| c.settings.iter().find(|s| s.alternate == 0))
        {
            Some(s) => triple("Class", s.class, s.subclass, s.protocol),
            None => triple("Class", 0, 0, 0),
        }
    };
    if ids
        .first()
        .is_some_and(|id| id.starts_with("USB\\Class_ff"))
    {
        ids.push(WINUSB_COMPATIBLE_ID.to_owned());
    }
    ids
}

/// The compatible id Windows gives a device whose Microsoft OS descriptor
/// names WINUSB, which binds Windows' generic WinUSB driver to it, added for
/// a single-function vendor-specific device (class 0xFF).
///
/// MS-RDPEUSB 2.2.4.2 has the client send "the compatibility IDs of the
/// client-side device", and a Windows client's list carries this one for
/// such a device; a browser cannot read that list. On the server the device
/// sits under the Remote Desktop USB Hub with exactly the ids the client
/// sends, and that hub reads no OS descriptor itself (measured on Windows
/// 10, 2026-12-04: with the class triple alone the device had no driver,
/// problem code 28). A device this client shares is one WebUSB opens, which
/// on a Windows client means one already running WinUSB, so WinUSB is its
/// driver in the session too, unless the session has a driver for its
/// hardware id, which ranks above every compatible id and keeps it
/// (docs/design/2026-12-03-camera-microphone-and-usb.md, 5).
pub(crate) const WINUSB_COMPATIBLE_ID: &str = "USB\\MS_COMP_WINUSB";

/// Sixteen bytes that name the device as long as its ids and serial are the
/// same, and differ between two devices of one model with no serial, which
/// the frontend's id for each tells apart.
fn name_bytes(domain: &str, device: &DeviceDescriptor, serial: Option<&str>, id: u32) -> [u8; 16] {
    let mut hash = Sha256::new();
    hash.update(domain.as_bytes());
    hash.update(device.vendor.to_le_bytes());
    hash.update(device.product.to_le_bytes());
    match serial.filter(|s| !s.is_empty()) {
        Some(serial) => {
            hash.update([1]);
            hash.update(serial.as_bytes());
        }
        None => {
            hash.update([0]);
            hash.update(id.to_le_bytes());
        }
    }
    let digest = hash.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    // An RFC 9562 version 8 UUID, the version for one made by a rule of
    // its maker's, with RFC 9562's variant: never all zeros, which 2.2.4.2
    // forbids a container id.
    bytes[6] = (bytes[6] & 0x0F) | 0x80;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    bytes
}

fn guid_text(b: [u8; 16]) -> String {
    let hex: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        hex[..4].concat(),
        hex[4..6].concat(),
        hex[6..8].concat(),
        hex[8..10].concat(),
        hex[10..].concat()
    )
}

/// The container id (2.2.4.2): a GUID in its curly braced string form
/// (MS-DTYP 2.3.4.3), the same for the same physical device as long as it
/// has a serial number.
pub(crate) fn container_id(device: &DeviceDescriptor, serial: Option<&str>, id: u32) -> String {
    format!(
        "{{{}}}",
        guid_text(name_bytes("remo usb container", device, serial, id))
    )
}

/// The device instance id (2.2.4.2), which tells two devices of one model
/// apart on the server: made like the container id, without the braces.
/// `salt` is 0 but when another shared device already has the id.
pub(crate) fn instance_id(
    device: &DeviceDescriptor,
    serial: Option<&str>,
    id: u32,
    salt: u32,
) -> String {
    let domain = if salt == 0 {
        "remo usb instance".to_owned()
    } else {
        format!("remo usb instance {salt}")
    };
    guid_text(name_bytes(&domain, device, serial, id))
}

/// USB_DEVICE_CAPABILITIES (2.2.11). Supported_USB_Version is the device's
/// bcdUSB as one of the three values 2.2.11 allows, a later version taken
/// as 2.0, which is the most this protocol describes.
pub(crate) fn capabilities(device: &DeviceDescriptor, high_speed: bool) -> Capabilities {
    let supported_usb_version = match device.bcd_usb {
        v if v >= 0x0200 => 0x200,
        v if v >= 0x0110 => 0x110,
        _ => 0x100,
    };
    Capabilities {
        bus_interface_version: BUS_INTERFACE_VERSION,
        usbdi_version: USBDI_VERSION,
        supported_usb_version,
        high_speed,
        no_ack_isoch_jitter_ms: NO_ACK_ISOCH_JITTER_MS,
    }
}

#[cfg(test)]
mod tests {
    use super::super::descriptors::{build, read_configuration, read_device};
    use super::*;

    fn device(class: [u8; 3]) -> DeviceDescriptor {
        read_device(&build::device(0x0200, class, 0x04b4, 0x00f1, 0x0102, 1)).unwrap()
    }

    #[test]
    fn hardware_ids_are_windows_own() {
        assert_eq!(
            hardware_ids(&device([0xff, 0, 0])),
            ["USB\\VID_04B4&PID_00F1&REV_0102", "USB\\VID_04B4&PID_00F1"]
        );
    }

    #[test]
    fn a_device_of_its_own_class_is_named_by_it() {
        let config = read_configuration(&build::configuration(
            1,
            1,
            &build::interface(0, 0, [0xff, 0, 0], &[(0x81, 2, 64, 0)]),
        ))
        .unwrap();
        assert_eq!(
            compatibility_ids(&device([0xff, 0x01, 0x02]), &[config]),
            [
                "USB\\Class_ff&SubClass_01&Prot_02",
                "USB\\Class_ff&SubClass_01",
                "USB\\Class_ff",
                "USB\\MS_COMP_WINUSB"
            ]
        );
    }

    #[test]
    fn a_device_of_one_interface_takes_the_interface_class() {
        let config = read_configuration(&build::configuration(
            1,
            1,
            &build::interface(0, 0, [0xfe, 0x01, 0x02], &[]),
        ))
        .unwrap();
        assert_eq!(
            compatibility_ids(&device([0, 0, 0]), &[config]),
            [
                "USB\\Class_fe&SubClass_01&Prot_02",
                "USB\\Class_fe&SubClass_01",
                "USB\\Class_fe"
            ]
        );
    }

    #[test]
    fn a_composite_device_is_named_composite() {
        let mut body = build::interface(0, 0, [0xff, 0, 0], &[]);
        body.extend(build::interface(1, 0, [0xfe, 1, 1], &[]));
        let config = read_configuration(&build::configuration(1, 2, &body)).unwrap();
        assert_eq!(
            compatibility_ids(&device([0, 0, 0]), std::slice::from_ref(&config)),
            [
                "USB\\DevClass_00&SubClass_00&Prot_00",
                "USB\\DevClass_00&SubClass_00",
                "USB\\DevClass_00",
                "USB\\COMPOSITE"
            ]
        );
        assert!(is_composite(
            &device([0xEF, 0x02, 0x01]),
            std::slice::from_ref(&config)
        ));
        assert!(!is_composite(&device([0xff, 0, 0]), &[config]));
    }

    #[test]
    fn the_ids_name_the_device_by_its_serial_and_tell_unserialed_twins_apart() {
        let d = device([0xff, 0, 0]);
        assert_eq!(
            container_id(&d, Some("A1"), 1),
            container_id(&d, Some("A1"), 2)
        );
        assert_ne!(
            container_id(&d, Some("A1"), 1),
            container_id(&d, Some("B2"), 1)
        );
        assert_ne!(container_id(&d, None, 1), container_id(&d, None, 2));
        assert_ne!(
            instance_id(&d, Some("A1"), 1, 0),
            instance_id(&d, Some("A1"), 1, 1)
        );
        let id = container_id(&d, None, 7);
        assert_eq!(id.len(), 38);
        assert!(id.starts_with('{') && id.ends_with('}'));
        assert_eq!(&id[15..16], "8", "an RFC 9562 version 8 UUID");
        assert_ne!(
            container_id(&d, None, 7),
            "{00000000-0000-0000-0000-000000000000}"
        );
        assert_eq!(instance_id(&d, None, 7, 0).len(), 36);
    }

    #[test]
    fn the_capabilities_take_the_usb_version_and_speed() {
        let mut d = device([0xff, 0, 0]);
        let caps = capabilities(&d, true);
        assert_eq!(caps.supported_usb_version, 0x200);
        assert!(caps.high_speed);
        assert_eq!(caps.bus_interface_version, 2);
        assert_eq!(caps.usbdi_version, 0x600);
        assert!((10..=512).contains(&caps.no_ack_isoch_jitter_ms));
        d.bcd_usb = 0x0300;
        assert_eq!(capabilities(&d, false).supported_usb_version, 0x200);
        d.bcd_usb = 0x0110;
        assert_eq!(capabilities(&d, false).supported_usb_version, 0x110);
        d.bcd_usb = 0x0101;
        assert_eq!(capabilities(&d, false).supported_usb_version, 0x100);
    }
}
