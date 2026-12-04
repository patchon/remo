//! What every MS-RDPEUSB message shares: the SHARED_MSG_HEADER (2.2.1), the
//! default interface ids and the function ids, and a checked little-endian
//! reader for the server's bytes.
//!
//! The crate's own readers (`core::io`) are total: they read zero past the
//! end. A message here is read field by field into lengths that drive slices
//! and allocations, so this reader refuses instead, and every parser in the
//! module returns [`Malformed`] for a message cut short.

/// A message of the server's that does not read as its section says.
///
/// The text names the field or the rule, never a byte of the message: a
/// transfer's bytes are the person's (CLAUDE.md, Devices from this computer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Malformed(pub(crate) &'static str);

impl std::fmt::Display for Malformed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

/// A parse that can fail on the server's bytes.
pub(crate) type Parsed<T> = Result<T, Malformed>;

/// The mask in the top two bits of an InterfaceId field (2.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mask {
    /// `STREAM_ID_NONE`: the capability exchange alone (2.2.3).
    None,
    /// `STREAM_ID_PROXY`: a message that is not a response.
    Proxy,
    /// `STREAM_ID_STUB`: a response.
    Stub,
    /// The fourth value, which 2.2.1 does not define.
    Undefined,
}

impl Mask {
    /// The two bits as they sit in the field's top.
    pub(crate) fn bits(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Proxy => 1 << 30,
            Self::Stub => 2 << 30,
            Self::Undefined => 3 << 30,
        }
    }

    fn of(field: u32) -> Self {
        match field >> 30 {
            0 => Self::None,
            1 => Self::Proxy,
            2 => Self::Stub,
            _ => Self::Undefined,
        }
    }
}

/// The 30 bits of an InterfaceId field that name the interface (2.2.1).
pub(crate) const INTERFACE_ID_MASK: u32 = 0x3FFF_FFFF;

/// The Exchange Capabilities Interface (2.2.3).
pub(crate) const CAPABILITIES_INTERFACE: u32 = 0;
/// The Device Sink Interface, the client's (2.2.4).
pub(crate) const DEVICE_SINK_INTERFACE: u32 = 1;
/// The Channel Notification Interface as the server sends on it. 2.2.5's
/// prose gives the two the other way round; 2.2.5.1 and the annotated dump
/// of 4.1.1 agree on 2 from the server and 3 from the client, and a dump is
/// trusted over prose (CLAUDE.md, Specs).
pub(crate) const SERVER_NOTIFICATION_INTERFACE: u32 = 2;
/// The Channel Notification Interface as the client sends on it (4.1.1).
pub(crate) const CLIENT_NOTIFICATION_INTERFACE: u32 = 3;

/// Interface Release (MS-RDPEXPS 2.2.2.2), every interface's.
pub(crate) const RIMCALL_RELEASE: u32 = 0x0000_0001;
/// Query Interface Request (MS-RDPEXPS 2.2.2.1.1), every interface's.
pub(crate) const RIMCALL_QUERYINTERFACE: u32 = 0x0000_0002;
/// 2.2.3.1, on the capabilities interface.
pub(crate) const RIM_EXCHANGE_CAPABILITY_REQUEST: u32 = 0x0000_0100;
/// 2.2.5.1, on either notification interface.
pub(crate) const CHANNEL_CREATED: u32 = 0x0000_0100;
/// 2.2.4.1, on the device sink.
pub(crate) const ADD_VIRTUAL_CHANNEL: u32 = 0x0000_0100;
/// 2.2.4.2, on the device sink.
pub(crate) const ADD_DEVICE: u32 = 0x0000_0101;
/// 2.2.6.1, on a USB device interface.
pub(crate) const CANCEL_REQUEST: u32 = 0x0000_0100;
/// 2.2.6.2.
pub(crate) const REGISTER_REQUEST_CALLBACK: u32 = 0x0000_0101;
/// 2.2.6.3.
pub(crate) const IO_CONTROL: u32 = 0x0000_0102;
/// 2.2.6.4.
pub(crate) const INTERNAL_IO_CONTROL: u32 = 0x0000_0103;
/// 2.2.6.5.
pub(crate) const QUERY_DEVICE_TEXT: u32 = 0x0000_0104;
/// 2.2.6.7.
pub(crate) const TRANSFER_IN_REQUEST: u32 = 0x0000_0105;
/// 2.2.6.8.
pub(crate) const TRANSFER_OUT_REQUEST: u32 = 0x0000_0106;
/// 2.2.6.9.
pub(crate) const RETRACT_DEVICE: u32 = 0x0000_0107;
/// 2.2.7.1, on the request completion interface.
pub(crate) const IOCONTROL_COMPLETION: u32 = 0x0000_0100;
/// 2.2.7.2.
pub(crate) const URB_COMPLETION: u32 = 0x0000_0101;
/// 2.2.7.3.
pub(crate) const URB_COMPLETION_NO_DATA: u32 = 0x0000_0102;

/// The one capability 2.2.3.1 and 2.2.3.2 define.
pub(crate) const RIM_CAPABILITY_VERSION_01: u32 = 0x0000_0001;

/// A SHARED_MSG_HEADER (2.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Header {
    /// The interface, its mask taken off.
    pub(crate) interface: u32,
    /// The mask.
    pub(crate) mask: Mask,
    /// MessageId.
    pub(crate) message: u32,
    /// FunctionId, which every packet but a response carries.
    pub(crate) function: Option<u32>,
}

impl Header {
    /// Reads a header from the front of a message the server sent. A
    /// response (`STREAM_ID_STUB`) carries no FunctionId; every other
    /// message does (2.2.1).
    pub(crate) fn read(r: &mut Reader<'_>) -> Parsed<Self> {
        let field = r.u32("InterfaceId")?;
        let mask = Mask::of(field);
        let message = r.u32("MessageId")?;
        let function = match mask {
            Mask::Stub => None,
            _ => Some(r.u32("FunctionId")?),
        };
        Ok(Self {
            interface: field & INTERFACE_ID_MASK,
            mask,
            message,
            function,
        })
    }

    /// Appends the header: `function` is `None` for a response.
    pub(crate) fn write(self, out: &mut Vec<u8>) {
        put_u32(out, (self.interface & INTERFACE_ID_MASK) | self.mask.bits());
        put_u32(out, self.message);
        if let Some(function) = self.function {
            put_u32(out, function);
        }
    }

    /// A request on `interface` (`STREAM_ID_PROXY`).
    pub(crate) fn proxy(interface: u32, message: u32, function: u32) -> Self {
        Self {
            interface,
            mask: Mask::Proxy,
            message,
            function: Some(function),
        }
    }
}

/// A checked little-endian reader: every read past the end is
/// [`Malformed`], naming the field that did not fit.
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    /// The next `len` bytes, or [`Malformed`] naming `field`.
    pub(crate) fn bytes(&mut self, len: usize, field: &'static str) -> Parsed<&'a [u8]> {
        let rest = self.data.get(self.pos..).unwrap_or_default();
        let taken = rest.get(..len).ok_or(Malformed(field))?;
        self.pos += len;
        Ok(taken)
    }

    pub(crate) fn u8(&mut self, field: &'static str) -> Parsed<u8> {
        let b = self.bytes(1, field)?;
        Ok(b.first().copied().unwrap_or_default())
    }

    pub(crate) fn u16(&mut self, field: &'static str) -> Parsed<u16> {
        let b = self.bytes(2, field)?;
        let mut le = [0u8; 2];
        le.copy_from_slice(b);
        Ok(u16::from_le_bytes(le))
    }

    pub(crate) fn u32(&mut self, field: &'static str) -> Parsed<u32> {
        let b = self.bytes(4, field)?;
        let mut le = [0u8; 4];
        le.copy_from_slice(b);
        Ok(u32::from_le_bytes(le))
    }

    /// The next `len` bytes, a wire length: a `UINT32` past what this
    /// target's `usize` holds cannot fit in the message either.
    pub(crate) fn bytes_u32(&mut self, len: u32, field: &'static str) -> Parsed<&'a [u8]> {
        let len = usize::try_from(len).map_err(|_| Malformed(field))?;
        self.bytes(len, field)
    }

    /// How many bytes are left.
    pub(crate) fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    /// Everything left, the cursor moved to the end.
    #[cfg(test)]
    pub(crate) fn rest(&mut self) -> &'a [u8] {
        let rest = self.data.get(self.pos..).unwrap_or_default();
        self.pos = self.data.len();
        rest
    }
}

/// Appends a little-endian `UINT16`.
pub(crate) fn put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Appends a little-endian `UINT32`.
pub(crate) fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// A length this module wrote, as the `UINT32` field that carries it.
/// Every buffer here is bounded far below 4 GiB, so the saturation never
/// happens; it keeps a cast that could wrap out of wire code.
pub(crate) fn len_u32(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

/// A length this module wrote, as a `UINT16` field. The callers bound what
/// they write by the 16-bit size field the structure has.
pub(crate) fn len_u16(len: usize) -> u16 {
    u16::try_from(len).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn the_mask_sits_in_the_top_two_bits() {
        // 4.1.1: "02 00 00 40 -> Interface Id = 0x00000002 | mask STREAM_ID_PROXY".
        let bytes = [0x02, 0x00, 0x00, 0x40, 0, 0, 0, 0, 0x00, 0x01, 0x00, 0x00];
        let h = Header::read(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(
            h,
            Header {
                interface: 2,
                mask: Mask::Proxy,
                message: 0,
                function: Some(CHANNEL_CREATED),
            }
        );
        let mut out = Vec::new();
        h.write(&mut out);
        assert_eq!(out, bytes);
    }

    #[test]
    fn a_response_has_no_function_id() {
        let bytes = [0x07, 0x00, 0x00, 0x80, 9, 0, 0, 0];
        let h = Header::read(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(h.mask, Mask::Stub);
        assert_eq!(h.function, None);
        assert_eq!(h.interface, 7);
        assert_eq!(h.message, 9);
    }

    #[test]
    fn a_short_header_names_its_field() {
        assert_eq!(
            Header::read(&mut Reader::new(&[1, 0, 0, 0x40, 0, 0])),
            Err(Malformed("MessageId"))
        );
        assert_eq!(
            Header::read(&mut Reader::new(&[1, 0, 0, 0x40, 0, 0, 0, 0])),
            Err(Malformed("FunctionId"))
        );
    }

    #[test]
    fn the_reader_refuses_a_length_past_the_end() {
        let mut r = Reader::new(&[1, 2, 3]);
        assert_eq!(r.bytes_u32(u32::MAX, "x"), Err(Malformed("x")));
        // A refused read leaves the cursor where it was.
        assert_eq!(r.remaining(), 3);
        assert_eq!(r.u16("y"), Ok(0x0201));
        assert_eq!(r.u16("z"), Err(Malformed("z")));
        assert_eq!(r.rest(), &[3]);
        assert_eq!(r.remaining(), 0);
    }

    proptest! {
        #[test]
        fn a_header_reads_back_as_written(
            interface in 0u32..=INTERFACE_ID_MASK,
            mask in prop::sample::select(vec![Mask::None, Mask::Proxy, Mask::Stub, Mask::Undefined]),
            message: u32,
            function: u32,
        ) {
            let function = (mask != Mask::Stub).then_some(function);
            let h = Header { interface, mask, message, function };
            let mut out = Vec::new();
            h.write(&mut out);
            prop_assert_eq!(Header::read(&mut Reader::new(&out)), Ok(h));
        }

        #[test]
        fn a_header_of_any_bytes_reads_or_refuses(bytes in prop::collection::vec(any::<u8>(), 0..32)) {
            let _ = Header::read(&mut Reader::new(&bytes));
        }
    }
}
