//! Little cursor-style readers and writers for the wire formats in this crate.
//!
//! Every reader takes the buffer and a `pos` cursor it advances by the width it
//! read. They are deliberately total: a read that runs past the end of the
//! buffer yields zero (or an empty `Vec`) and **still advances the cursor** by
//! the full width, so a parser walking a truncated PDU keeps making progress
//! towards the end instead of panicking. That is the property the fuzz
//! properties in this module pin down, and it is why wire parsing in this crate
//! can index a header field by field without a bounds check before each one.
//!
//! The cost is that a reader cannot distinguish a zero on the wire from the end
//! of the buffer. A parser that cares must check `data.len()` itself before
//! trusting what it read — which is what the callers of these functions do when
//! a field drives an allocation or a slice.
//!
//! RDP is little-endian nearly everywhere, so the readers are little-endian;
//! the big-endian writers serve the MCS headers, which are network order.

/// Reads one byte, or zero past the end of `data`.
pub fn read_u8(data: &[u8], pos: &mut usize) -> u8 {
    let v = data.get(*pos).copied().unwrap_or(0);
    *pos += 1;
    v
}

/// Reads a little-endian `UINT16`, the width of most RDP header fields.
///
/// Yields zero past the end of `data`.
pub fn read_u16_le(data: &[u8], pos: &mut usize) -> u16 {
    let v = data
        .get(*pos..*pos + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .unwrap_or(0);
    *pos += 2;
    v
}

/// Reads a little-endian `UINT32`, or zero past the end of `data`.
pub fn read_u32_le(data: &[u8], pos: &mut usize) -> u32 {
    let v = data
        .get(*pos..*pos + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .unwrap_or(0);
    *pos += 4;
    v
}

/// The next `len` bytes of `data` from `*pos`, advancing past them, or
/// `None` (cursor unmoved) when fewer remain. `len` is often a wire length
/// field, so the bound is checked by subtraction: `*pos + len` wraps on
/// wasm32 for a `UINT32` near its top (CH-2).
pub(crate) fn take<'a>(data: &'a [u8], pos: &mut usize, len: usize) -> Option<&'a [u8]> {
    let bytes = data.get(*pos..)?.get(..len)?;
    *pos += len;
    Some(bytes)
}

/// Appends one byte.
pub fn write_u8(buf: &mut Vec<u8>, v: u8) {
    buf.push(v);
}

/// Appends a little-endian `UINT16`.
pub fn write_u16_le(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

/// Appends a little-endian `UINT32`.
pub fn write_u32_le(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

/// Appends a big-endian `UINT16`, for the network-order headers named above.
pub fn write_u16_be(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

/// Appends a big-endian `UINT32`.
pub fn write_u32_be(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_be_bytes());
}

/// Appends a slice unchanged, for payloads a caller has already encoded.
pub fn write_bytes(buf: &mut Vec<u8>, data: &[u8]) {
    buf.extend_from_slice(data);
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn readers_decode_in_place_and_advance() {
        let data = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0xAA, 0xBB];
        let mut pos = 0;
        assert_eq!(read_u8(&data, &mut pos), 0x01);
        assert_eq!(read_u16_le(&data, &mut pos), 0x0302);
        assert_eq!(read_u32_le(&data, &mut pos), 0x0706_0504);
        assert_eq!(take(&data, &mut pos, 2), Some(&[0xAA, 0xBB][..]));
        assert_eq!(pos, 9);
    }

    #[test]
    fn readers_past_the_end_return_zero_and_still_advance() {
        let data = [0x11, 0x22, 0x33];
        let mut pos = 2;
        assert_eq!(read_u16_le(&data, &mut pos), 0);
        assert_eq!(pos, 4);
        let mut pos = 0;
        assert_eq!(read_u32_le(&data, &mut pos), 0);
        assert_eq!(read_u8(&data, &mut pos), 0);
        assert_eq!(pos, 5);
    }

    #[test]
    fn take_refuses_a_length_past_the_end_whatever_its_size() {
        let data = [1, 2, 3, 4, 5];
        let mut pos = 1;
        assert_eq!(take(&data, &mut pos, 3), Some(&[2, 3, 4][..]));
        assert_eq!(pos, 4);
        assert_eq!(take(&data, &mut pos, 2), None);
        assert_eq!(pos, 4);
        // A length whose sum with the cursor wraps, as a u32 length does on
        // wasm32 (CH-2): refused, not a panic.
        assert_eq!(take(&data, &mut pos, usize::MAX), None);
        assert_eq!(take(&data, &mut pos, usize::MAX - 2), None);
        assert_eq!(pos, 4);
        assert_eq!(take(&data, &mut pos, 1), Some(&[5][..]));
        assert_eq!(take(&data, &mut pos, 0), Some(&[][..]));
    }

    #[test]
    fn writers_append_in_the_named_byte_order() {
        let mut buf = Vec::new();
        write_u8(&mut buf, 0x01);
        write_u16_le(&mut buf, 0x0302);
        write_u32_le(&mut buf, 0x0706_0504);
        write_u16_be(&mut buf, 0x0809);
        write_u32_be(&mut buf, 0x0A0B_0C0D);
        write_bytes(&mut buf, &[0xEE, 0xFF]);
        assert_eq!(
            buf,
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 0x0A, 0x0B, 0x0C, 0x0D, 0xEE, 0xFF]
        );
    }

    proptest! {
        #[test]
        fn prop_write_then_read_round_trips(
            a in any::<u8>(), b in any::<u16>(), c in any::<u32>(), d in any::<u16>(),
            e in any::<u32>(), tail in proptest::collection::vec(any::<u8>(), 0..16),
        ) {
            let mut buf = Vec::new();
            write_u8(&mut buf, a);
            write_u16_le(&mut buf, b);
            write_u32_le(&mut buf, c);
            write_u16_be(&mut buf, d);
            write_u32_be(&mut buf, e);
            write_bytes(&mut buf, &tail);
            let mut pos = 0;
            prop_assert_eq!(read_u8(&buf, &mut pos), a);
            prop_assert_eq!(read_u16_le(&buf, &mut pos), b);
            prop_assert_eq!(read_u32_le(&buf, &mut pos), c);
            prop_assert_eq!(take(&buf, &mut pos, 2), Some(&d.to_be_bytes()[..]));
            prop_assert_eq!(take(&buf, &mut pos, 4), Some(&e.to_be_bytes()[..]));
            prop_assert_eq!(take(&buf, &mut pos, tail.len()), Some(&tail[..]));
            prop_assert_eq!(pos, buf.len());
        }

        #[test]
        fn prop_readers_never_panic_at_any_offset(
            data in proptest::collection::vec(any::<u8>(), 0..32),
            start in 0usize..40,
            n in 0usize..40,
        ) {
            let mut pos = start;
            let _ = read_u8(&data, &mut pos);
            let _ = read_u16_le(&data, &mut pos);
            let _ = read_u32_le(&data, &mut pos);
            prop_assert_eq!(pos, start + 7);
            match take(&data, &mut pos, n) {
                Some(bytes) => prop_assert_eq!((bytes.len(), pos), (n, start + 7 + n)),
                None => prop_assert_eq!(pos, start + 7),
            }
        }
    }
}
