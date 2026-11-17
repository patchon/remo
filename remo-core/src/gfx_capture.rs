//! A recording of what a server sent on the graphics channel, for the tests
//! of the codecs core decodes (`docs/design/2026-11-16-a-picture-from-every-server.md`).
//!
//! A capture is the messages of `Microsoft::Windows::RDS::Graphics` in the
//! order they came, each as it is handed to
//! [`RdpgfxHandler::process`](crate::protocol::rdpgfx::RdpgfxHandler::process):
//! one reassembled DVC message, still ZGFX-wrapped. Replayed in order into a
//! fresh handler it is the same session again, the compressor's history
//! included, which is what makes a capture a fixture.
//!
//! **A capture holds what was on the remote screen.** It is made only by a
//! harness built with the `testing` feature (`make live_capture`), written
//! only where the person running it says, and never committed: a test that
//! wants one reads it from a directory it is told of, outside the tree or
//! `recordings/` in it, which git ignores.
//!
//! The file: [`MAGIC`], then each message as its length, a `u32` in little
//! endian, and its bytes.

/// The first bytes of a capture file. The digit is the format's version.
pub const MAGIC: &[u8] = b"remo-gfx-capture 1\n";

/// The most one message is taken to be: a DVC message's own bound
/// (`drdynvc`'s reassembly cap is below it), so a length past it is a file
/// that is no capture.
const MAX_MESSAGE: usize = 64 * 1024 * 1024;

/// Start a capture in `out`.
pub fn begin(out: &mut Vec<u8>) {
    out.extend_from_slice(MAGIC);
}

/// Add one message to a capture begun with [`begin`]. A message too long
/// for the length field is left out; no graphics message is.
pub fn append(out: &mut Vec<u8>, message: &[u8]) {
    let Ok(len) = u32::try_from(message.len()) else {
        return;
    };
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(message);
}

/// The messages of a capture file, in order, or why it is not one. The
/// reason names the offset and lengths, never the bytes.
pub fn messages(file: &[u8]) -> Result<Vec<&[u8]>, String> {
    let Some(mut rest) = file.strip_prefix(MAGIC) else {
        return Err("not a graphics capture: the file does not begin with its magic".to_owned());
    };
    let mut found = Vec::new();
    while !rest.is_empty() {
        let offset = file.len() - rest.len();
        let Some((len, after)) = rest.split_first_chunk::<4>() else {
            return Err(format!(
                "message {} at offset {offset}: {} bytes where its length should be",
                found.len(),
                rest.len()
            ));
        };
        let len = u32::from_le_bytes(*len) as usize;
        if len > MAX_MESSAGE || len > after.len() {
            return Err(format!(
                "message {} at offset {offset}: a length of {len} with {} bytes after it",
                found.len(),
                after.len()
            ));
        }
        let (message, after) = after.split_at(len);
        found.push(message);
        rest = after;
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_capture_gives_back_its_messages_in_order() {
        let mut file = Vec::new();
        begin(&mut file);
        append(&mut file, b"first");
        append(&mut file, b"");
        append(&mut file, b"third");
        assert_eq!(
            messages(&file).unwrap(),
            [&b"first"[..], &b""[..], &b"third"[..]]
        );
    }

    #[test]
    fn an_empty_capture_has_no_messages() {
        assert_eq!(messages(MAGIC).unwrap(), Vec::<&[u8]>::new());
    }

    #[test]
    fn a_file_that_is_no_capture_is_refused_by_what_is_wrong_with_it() {
        assert!(messages(b"PNG").unwrap_err().contains("magic"));
        let mut cut = MAGIC.to_vec();
        cut.extend_from_slice(&[5, 0]);
        assert!(messages(&cut)
            .unwrap_err()
            .contains("2 bytes where its length"));
        let mut short = MAGIC.to_vec();
        short.extend_from_slice(&5u32.to_le_bytes());
        short.extend_from_slice(b"four");
        assert_eq!(
            messages(&short).unwrap_err(),
            format!(
                "message 0 at offset {}: a length of 5 with 4 bytes after it",
                MAGIC.len()
            )
        );
    }

    proptest! {
        #[test]
        fn any_messages_round_trip(list in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..300), 0..12)) {
            let mut file = Vec::new();
            begin(&mut file);
            for m in &list {
                append(&mut file, m);
            }
            let read = messages(&file).unwrap();
            prop_assert_eq!(read.len(), list.len());
            for (got, want) in read.iter().zip(&list) {
                prop_assert_eq!(*got, &want[..]);
            }
        }

        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..400), with_magic in any::<bool>()) {
            let mut file = if with_magic { MAGIC.to_vec() } else { Vec::new() };
            file.extend_from_slice(&bytes);
            let _ = messages(&file);
        }
    }
}
