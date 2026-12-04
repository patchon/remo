//! A device's own descriptors, as USB 2.0 chapter 9 lays them out: the
//! device descriptor (9.6.1) and each configuration with its interfaces,
//! alternate settings and endpoints (9.6.3, 9.6.5, 9.6.6).
//!
//! The frontend reads them off the device and hands them over; they are
//! still bytes from outside, so this is a parser like any other here:
//! bounds-checked, and a descriptor that does not read is refused whole.

use super::wire::{Malformed, Parsed, Reader};

/// bDescriptorType of a device descriptor (USB 2.0 table 9-5).
const DEVICE: u8 = 1;
/// ... of a configuration descriptor.
const CONFIGURATION: u8 = 2;
/// ... of an interface descriptor.
const INTERFACE: u8 = 4;
/// ... of an endpoint descriptor.
const ENDPOINT: u8 = 5;

/// The most alternate settings one configuration is taken with: each needs
/// a 9-byte descriptor, so a configuration's 65,535 bytes could hold 7,281,
/// far past any device and past what one result can describe.
pub(crate) const MAX_ALTERNATE_SETTINGS: usize = 256;

/// The device descriptor's fields (USB 2.0 9.6.1, table 9-8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DeviceDescriptor {
    pub(crate) bcd_usb: u16,
    pub(crate) class: u8,
    pub(crate) subclass: u8,
    pub(crate) protocol: u8,
    pub(crate) max_packet0: u8,
    pub(crate) vendor: u16,
    pub(crate) product: u16,
    pub(crate) bcd_device: u16,
    pub(crate) configurations: u8,
}

/// An endpoint descriptor's fields (USB 2.0 9.6.6, table 9-13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Endpoint {
    pub(crate) address: u8,
    pub(crate) attributes: u8,
    pub(crate) max_packet: u16,
    pub(crate) interval: u8,
}

impl Endpoint {
    /// The transfer type, bmAttributes' low two bits: control 0,
    /// isochronous 1, bulk 2, interrupt 3. Windows' USBD_PIPE_TYPE numbers
    /// them the same.
    pub(crate) fn transfer_type(self) -> u8 {
        self.attributes & 0x03
    }

    /// The bytes a pipe moves in one (micro)frame, as Windows reports a
    /// pipe's MaximumPacketSize: wMaxPacketSize's low eleven bits, times the
    /// transactions bits 12..11 add for a high-bandwidth isochronous or
    /// interrupt endpoint (USB 2.0 9.6.6, table 9-13).
    pub(crate) fn bytes_a_frame(self) -> u16 {
        let size = self.max_packet & 0x07FF;
        match self.transfer_type() {
            // 11b is reserved; it is taken as the most USB 2.0 allows, two.
            1 | 3 => size.saturating_mul(1 + ((self.max_packet >> 11) & 0x03).min(2)),
            _ => size,
        }
    }
}

/// One alternate setting of one interface (USB 2.0 9.6.5, table 9-12), and
/// the endpoints that follow its descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AltSetting {
    pub(crate) number: u8,
    pub(crate) alternate: u8,
    pub(crate) class: u8,
    pub(crate) subclass: u8,
    pub(crate) protocol: u8,
    pub(crate) endpoints: Vec<Endpoint>,
}

/// A configuration (USB 2.0 9.6.3, table 9-10) and every alternate setting
/// of its interfaces, in the device's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Configuration {
    pub(crate) value: u8,
    pub(crate) interface_count: u8,
    pub(crate) settings: Vec<AltSetting>,
}

impl Configuration {
    /// The alternate setting `alternate` of interface `number`.
    pub(crate) fn setting(&self, number: u8, alternate: u8) -> Option<&AltSetting> {
        self.settings
            .iter()
            .find(|s| s.number == number && s.alternate == alternate)
    }
}

/// Reads an 18-byte device descriptor.
pub(crate) fn read_device(bytes: &[u8]) -> Parsed<DeviceDescriptor> {
    let mut r = Reader::new(bytes);
    let length = r.u8("device bLength")?;
    if length != 18 {
        return Err(Malformed("device bLength is not 18"));
    }
    if r.u8("device bDescriptorType")? != DEVICE {
        return Err(Malformed("device bDescriptorType is not 1"));
    }
    let bcd_usb = r.u16("bcdUSB")?;
    let class = r.u8("bDeviceClass")?;
    let subclass = r.u8("bDeviceSubClass")?;
    let protocol = r.u8("bDeviceProtocol")?;
    let max_packet0 = r.u8("bMaxPacketSize0")?;
    let vendor = r.u16("idVendor")?;
    let product = r.u16("idProduct")?;
    let bcd_device = r.u16("bcdDevice")?;
    let _manufacturer = r.u8("iManufacturer")?;
    let _product = r.u8("iProduct")?;
    let _serial = r.u8("iSerialNumber")?;
    let configurations = r.u8("bNumConfigurations")?;
    Ok(DeviceDescriptor {
        bcd_usb,
        class,
        subclass,
        protocol,
        max_packet0,
        vendor,
        product,
        bcd_device,
        configurations,
    })
}

/// Reads a configuration descriptor and every descriptor under it, its
/// wTotalLength bytes, walking each by its bLength. An endpoint belongs to
/// the interface descriptor before it; any other descriptor (an interface
/// association, a class's own) is passed over.
pub(crate) fn read_configuration(bytes: &[u8]) -> Parsed<Configuration> {
    let mut head = Reader::new(bytes);
    let length = head.u8("configuration bLength")?;
    if length < 9 {
        return Err(Malformed("configuration bLength under 9"));
    }
    if head.u8("configuration bDescriptorType")? != CONFIGURATION {
        return Err(Malformed("configuration bDescriptorType is not 2"));
    }
    let total = usize::from(head.u16("wTotalLength")?);
    let interface_count = head.u8("bNumInterfaces")?;
    let value = head.u8("bConfigurationValue")?;
    let all = bytes
        .get(..total)
        .ok_or(Malformed("wTotalLength past the descriptor's bytes"))?;
    let mut r = Reader::new(all);
    // Past the configuration descriptor itself, whatever its bLength says.
    r.bytes(usize::from(length), "configuration descriptor")?;

    let mut settings: Vec<AltSetting> = Vec::new();
    // How many endpoint descriptors the current interface descriptor said
    // follow it, and how many have.
    let mut endpoints_said = 0usize;
    while r.remaining() > 0 {
        let length = usize::from(r.u8("bLength")?);
        let kind = r.u8("bDescriptorType")?;
        if length < 2 {
            return Err(Malformed("a descriptor's bLength under 2"));
        }
        let body = r.bytes(length - 2, "a descriptor past wTotalLength")?;
        let mut b = Reader::new(body);
        match kind {
            INTERFACE => {
                if let Some(last) = settings.last() {
                    if last.endpoints.len() < endpoints_said {
                        return Err(Malformed(
                            "an interface with fewer endpoints than bNumEndpoints",
                        ));
                    }
                }
                if settings.len() == MAX_ALTERNATE_SETTINGS {
                    return Err(Malformed("too many interface descriptors"));
                }
                let number = b.u8("bInterfaceNumber")?;
                let alternate = b.u8("bAlternateSetting")?;
                endpoints_said = usize::from(b.u8("bNumEndpoints")?);
                let class = b.u8("bInterfaceClass")?;
                let subclass = b.u8("bInterfaceSubClass")?;
                let protocol = b.u8("bInterfaceProtocol")?;
                let _string = b.u8("iInterface")?;
                if settings
                    .iter()
                    .any(|s| s.number == number && s.alternate == alternate)
                {
                    return Err(Malformed("an interface's alternate setting given twice"));
                }
                settings.push(AltSetting {
                    number,
                    alternate,
                    class,
                    subclass,
                    protocol,
                    endpoints: Vec::new(),
                });
            }
            ENDPOINT => {
                let Some(setting) = settings.last_mut() else {
                    return Err(Malformed("an endpoint before any interface"));
                };
                // Endpoints past bNumEndpoints are not the interface's.
                if setting.endpoints.len() < endpoints_said {
                    let address = b.u8("bEndpointAddress")?;
                    let attributes = b.u8("bmAttributes")?;
                    let max_packet = b.u16("wMaxPacketSize")?;
                    let interval = b.u8("bInterval")?;
                    if address & 0x0F == 0 {
                        return Err(Malformed("an endpoint descriptor for endpoint 0"));
                    }
                    setting.endpoints.push(Endpoint {
                        address,
                        attributes,
                        max_packet,
                        interval,
                    });
                }
            }
            _ => {}
        }
    }
    if let Some(last) = settings.last() {
        if last.endpoints.len() < endpoints_said {
            return Err(Malformed(
                "an interface with fewer endpoints than bNumEndpoints",
            ));
        }
    }
    Ok(Configuration {
        value,
        interface_count,
        settings,
    })
}

/// Descriptors written as a device sends them, for the tests of this
/// module, the identifiers and the hub.
#[cfg(test)]
pub(crate) mod build {
    /// An 18-byte device descriptor.
    pub(crate) fn device(
        bcd_usb: u16,
        class: [u8; 3],
        vendor: u16,
        product: u16,
        bcd_device: u16,
        configurations: u8,
    ) -> Vec<u8> {
        let mut d = vec![18, 1];
        d.extend(bcd_usb.to_le_bytes());
        d.extend(class);
        d.push(64);
        d.extend(vendor.to_le_bytes());
        d.extend(product.to_le_bytes());
        d.extend(bcd_device.to_le_bytes());
        d.extend([1, 2, 3, configurations]);
        d
    }

    /// One interface descriptor and its endpoints: (address, attributes,
    /// wMaxPacketSize, bInterval) each.
    pub(crate) fn interface(
        number: u8,
        alternate: u8,
        class: [u8; 3],
        endpoints: &[(u8, u8, u16, u8)],
    ) -> Vec<u8> {
        let count = u8::try_from(endpoints.len()).unwrap();
        let mut d = vec![
            9, 4, number, alternate, count, class[0], class[1], class[2], 0,
        ];
        for &(address, attributes, max_packet, interval) in endpoints {
            d.extend([7, 5, address, attributes]);
            d.extend(max_packet.to_le_bytes());
            d.push(interval);
        }
        d
    }

    /// A configuration descriptor around `body`, its wTotalLength set.
    pub(crate) fn configuration(value: u8, interfaces: u8, body: &[u8]) -> Vec<u8> {
        let total = u16::try_from(9 + body.len()).unwrap();
        let mut d = vec![9, 2];
        d.extend(total.to_le_bytes());
        d.extend([interfaces, value, 0, 0x80, 50]);
        d.extend(body);
        d
    }
}

#[cfg(test)]
mod tests {
    use super::build;
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_device_descriptor_reads() {
        let bytes = build::device(0x0200, [0xff, 0x01, 0x02], 0x1234, 0xabcd, 0x0110, 1);
        assert_eq!(
            read_device(&bytes).unwrap(),
            DeviceDescriptor {
                bcd_usb: 0x0200,
                class: 0xff,
                subclass: 1,
                protocol: 2,
                max_packet0: 64,
                vendor: 0x1234,
                product: 0xabcd,
                bcd_device: 0x0110,
                configurations: 1,
            }
        );
    }

    #[test]
    fn a_device_descriptor_of_the_wrong_shape_is_refused() {
        let mut bytes = build::device(0x0200, [0, 0, 0], 1, 2, 3, 1);
        assert!(read_device(&bytes[..17]).is_err());
        bytes[1] = 2;
        assert!(read_device(&bytes).is_err());
        bytes[1] = 1;
        bytes[0] = 9;
        assert!(read_device(&bytes).is_err());
    }

    #[test]
    fn a_configuration_reads_its_interfaces_alternates_and_endpoints() {
        let mut body =
            build::interface(0, 0, [0xff, 0, 0], &[(0x81, 2, 512, 0), (0x02, 2, 512, 0)]);
        // An interface association and a class descriptor are passed over.
        body.splice(0..0, [8, 11, 0, 2, 0xff, 0, 0, 0]);
        body.extend([5, 0x24, 1, 2, 3]);
        body.extend(build::interface(1, 0, [3, 0, 0], &[]));
        body.extend(build::interface(1, 1, [3, 0, 0], &[(0x83, 3, 0x1040, 4)]));
        let bytes = build::configuration(2, 2, &body);
        let config = read_configuration(&bytes).unwrap();
        assert_eq!(config.value, 2);
        assert_eq!(config.interface_count, 2);
        assert_eq!(config.settings.len(), 3);
        assert_eq!(config.settings[0].endpoints.len(), 2);
        let interrupt = config.setting(1, 1).unwrap().endpoints[0];
        assert_eq!(interrupt.address, 0x83);
        // 0x1040: 64 bytes, two more transactions a microframe.
        assert_eq!(interrupt.bytes_a_frame(), 192);
        assert_eq!(config.settings[0].endpoints[0].bytes_a_frame(), 512);
        assert!(config.setting(1, 2).is_none());
    }

    #[test]
    fn a_configuration_shorter_than_its_total_length_is_refused() {
        let bytes = build::configuration(
            1,
            1,
            &build::interface(0, 0, [0xff, 0, 0], &[(0x81, 2, 64, 0)]),
        );
        assert!(read_configuration(&bytes[..bytes.len() - 1]).is_err());
        // Bytes past wTotalLength are not the configuration's.
        let mut longer = bytes.clone();
        longer.extend([0xde, 0xad]);
        assert_eq!(read_configuration(&longer), read_configuration(&bytes));
    }

    #[test]
    fn an_interface_missing_an_endpoint_is_refused() {
        let mut iface = build::interface(0, 0, [0xff, 0, 0], &[(0x81, 2, 64, 0)]);
        iface[4] = 2; // bNumEndpoints says 2, one follows
        assert!(read_configuration(&build::configuration(1, 1, &iface)).is_err());
    }

    #[test]
    fn a_zero_length_descriptor_is_refused_rather_than_looped_on() {
        let bytes = build::configuration(1, 1, &[0, 4]);
        assert!(read_configuration(&bytes).is_err());
    }

    #[test]
    fn an_endpoint_zero_descriptor_is_refused() {
        let iface = build::interface(0, 0, [0xff, 0, 0], &[(0x80, 0, 64, 0)]);
        assert!(read_configuration(&build::configuration(1, 1, &iface)).is_err());
    }

    proptest! {
        #[test]
        fn descriptors_of_any_bytes_read_or_refuse(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
            let _ = read_device(&bytes);
            let _ = read_configuration(&bytes);
        }

        #[test]
        fn a_well_formed_configuration_reads_back(
            interfaces in prop::collection::vec(
                (any::<[u8; 3]>(), prop::collection::vec((1u8..16, any::<bool>(), 0u8..4, any::<u16>(), any::<u8>()), 0..4)),
                1..5,
            ),
        ) {
            let mut body = Vec::new();
            for (n, (class, endpoints)) in interfaces.iter().enumerate() {
                let eps: Vec<(u8, u8, u16, u8)> = endpoints
                    .iter()
                    .map(|&(ep, input, kind, max, interval)| (ep | if input { 0x80 } else { 0 }, kind, max, interval))
                    .collect();
                body.extend(build::interface(u8::try_from(n).unwrap(), 0, *class, &eps));
            }
            let count = u8::try_from(interfaces.len()).unwrap();
            let config = read_configuration(&build::configuration(1, count, &body)).unwrap();
            prop_assert_eq!(config.settings.len(), interfaces.len());
            for (setting, (class, endpoints)) in config.settings.iter().zip(&interfaces) {
                prop_assert_eq!([setting.class, setting.subclass, setting.protocol], *class);
                prop_assert_eq!(setting.endpoints.len(), endpoints.len());
            }
        }
    }
}
