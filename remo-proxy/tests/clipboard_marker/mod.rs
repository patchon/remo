//! The marker the proxy's two log tests carry through a session, the cliprdr
//! frame they carry it in, and the forms they search a log for:
//! `clipboard_log` in `src/tests.rs`, which captures the relay's records
//! itself, and `tests/proxy_logging.rs`, which runs the binary. One copy, so
//! that a form added for one is searched by both.
//!
//! The integration test takes it with `mod clipboard_marker;`, and
//! `src/tests.rs` with `#[path]`. It is a directory's `mod.rs` because cargo
//! builds every file directly under `tests/` as a test binary of its own.

/// Printable up front, since the forms below are taken from its first eight
/// bytes, and past ASCII after that, as copied text often is.
pub const MARKER: &str = "clip-marker åäö 🦀 7f3a";

/// The channel grd assigned `cliprdr` in every run of spike A
/// (docs/design/2026-09-28-clipboard.md).
const CLIPRDR_CHANNEL: u16 = 1006;

fn utf16le(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// Every form a log of the proxy's is searched for, core's and the websocket
/// library's.
pub fn every_form(marker: &str) -> Vec<String> {
    marker_forms(marker)
        .into_iter()
        .chain(websocket_forms(marker))
        .collect()
}

/// Every form the no-log tests of core and the wasm search a record for
/// (core's `testing::marker_forms`, docs/design/2026-09-28-clipboard.md),
/// written out because the proxy does not depend on core: the marker as text;
/// the first eight bytes of its UTF-8 and of its UTF-16LE encoding as core's
/// `hex_dump` prints them (`63 00 6c 00`), and as `{:02x?}`
/// (`63, 00, 6c, 00`), `{:?}` (`99, 0, 108, 0`), `{:x?}` (`63, 0, 6c, 0`),
/// `{:X?}` (`63, 0, 6C, 0`) and `{:02X?}` (`63, 00, 6C, 00`) do; and those
/// UTF-16LE bytes decoded lossily as text, as `{}` prints them, each
/// character with a NUL after it, which is also how tungstenite's `Message`
/// prints them, and as `{:?}` does (`c\0l\0`). Each form once, in core's
/// order; `forms_are_cores` pins the list core pins for this marker.
fn marker_forms(marker: &str) -> Vec<String> {
    let utf16 = utf16le(marker);
    let mut forms = vec![marker.to_string()];
    for bytes in [marker.as_bytes(), utf16.as_slice()] {
        let head = &bytes[..8];
        let dump: Vec<String> = head.iter().map(|b| format!("{b:02x}")).collect();
        forms.push(dump.join(" "));
        forms.push(format!("{head:02x?}").trim_matches(['[', ']']).to_string());
        forms.push(format!("{head:?}").trim_matches(['[', ']']).to_string());
        forms.push(format!("{head:x?}").trim_matches(['[', ']']).to_string());
        forms.push(format!("{head:X?}").trim_matches(['[', ']']).to_string());
        forms.push(format!("{head:02X?}").trim_matches(['[', ']']).to_string());
    }
    let text = String::from_utf8_lossy(&utf16[..8]);
    forms.push(text.to_string());
    forms.push(format!("{text:?}").trim_matches('"').to_string());
    let mut seen = std::collections::HashSet::new();
    forms.retain(|form| seen.insert(form.clone()));
    forms
}

/// The forms only the proxy's process prints, because only it runs a
/// websocket library in Rust. tungstenite 0.29 writes a frame with `Display`
/// as its payload in hex with no separator (`payload: 0x63006c00`, `Frame`'s
/// `Display`). A message whose bytes happen to be UTF-8 it writes as that
/// text (`Message`'s `Display`), which is among core's forms.
fn websocket_forms(marker: &str) -> Vec<String> {
    let utf16 = utf16le(marker);
    let mut forms = Vec::new();
    for bytes in [marker.as_bytes(), utf16.as_slice()] {
        let head = &bytes[..8];
        forms.push(head.iter().map(|b| format!("{b:02x}")).collect());
    }
    forms
}

/// The list core's `testing::marker_forms` gives for [`MARKER`], which core
/// pins too (`the_proxys_marker_has_the_forms_its_copy_pins`): the proxy
/// cannot call core's, so each side holds its copy to the same literal list.
#[test]
fn forms_are_cores() {
    assert_eq!(
        marker_forms(MARKER),
        [
            "clip-marker åäö 🦀 7f3a",
            "63 6c 69 70 2d 6d 61 72",
            "63, 6c, 69, 70, 2d, 6d, 61, 72",
            "99, 108, 105, 112, 45, 109, 97, 114",
            "63, 6C, 69, 70, 2D, 6D, 61, 72",
            "63 00 6c 00 69 00 70 00",
            "63, 00, 6c, 00, 69, 00, 70, 00",
            "99, 0, 108, 0, 105, 0, 112, 0",
            "63, 0, 6c, 0, 69, 0, 70, 0",
            "63, 0, 6C, 0, 69, 0, 70, 0",
            "63, 00, 6C, 00, 69, 00, 70, 00",
            "c\0l\0i\0p\0",
            "c\\0l\\0i\\0p\\0",
        ]
    );
}

/// Who puts a frame on the wire, which decides its MCS PDU and the flags of
/// its channel header.
#[derive(Clone, Copy)]
pub enum Sender {
    Browser,
    Server,
}

/// A Format Data Response carrying `text` as CF_UNICODETEXT, UTF-16LE with a
/// closing NUL (MS-RDPECLIP 2.2.5.2, laid out as its dump in 4.4.2), in the
/// one static channel chunk (MS-RDPBCGR 2.2.6.1, 2.2.6.1.1) a copy of that
/// size makes: the reply the browser sends when grd fetches an offer, or the
/// one grd sends when the browser fetches a remote copy. Built in full, and
/// not a bare marker, so that the relay and its libraries meet what they will
/// meet in a session, which a library could print differently.
pub fn format_data_response(sender: Sender, text: &str) -> Vec<u8> {
    let mut data = utf16le(text);
    data.extend_from_slice(&[0x00, 0x00]);
    // CLIPRDR_HEADER (2.2.1): CB_FORMAT_DATA_RESPONSE, CB_RESPONSE_OK.
    let mut message = vec![0x05, 0x00, 0x01, 0x00];
    message.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
    message.extend_from_slice(&data);
    // CHANNEL_PDU_HEADER: FIRST | LAST, and SHOW_PROTOCOL from this client
    // only (the design's "Traps": grd never sets it).
    let flags: u32 = match sender {
        Sender::Browser => 0x13,
        Sender::Server => 0x03,
    };
    let mut chunk = u32::try_from(message.len()).unwrap().to_le_bytes().to_vec();
    chunk.extend_from_slice(&flags.to_le_bytes());
    chunk.extend_from_slice(&message);
    // MCS Send Data Request (T.125 choice 25) from the client, Send Data
    // Indication (choice 26) from the server: initiator, channel, priority
    // and segmentation, and a PER length, one octet for a chunk under 128
    // bytes (X.691 10.9.3.6), which the marker's is.
    let (choice, initiator): (u8, u16) = match sender {
        Sender::Browser => (25, 6),
        Sender::Server => (26, 1),
    };
    let mut mcs = vec![choice << 2];
    mcs.extend_from_slice(&initiator.to_be_bytes());
    mcs.extend_from_slice(&CLIPRDR_CHANNEL.to_be_bytes());
    mcs.push(0x70);
    mcs.push(
        u8::try_from(chunk.len())
            .ok()
            .filter(|&n| n < 0x80)
            .unwrap(),
    );
    mcs.extend_from_slice(&chunk);
    // X.224 Data TPDU (X.224 13.7) inside TPKT (RFC 1006 section 6).
    let mut frame = vec![0x03, 0x00];
    frame.extend_from_slice(&u16::try_from(4 + 3 + mcs.len()).unwrap().to_be_bytes());
    frame.extend_from_slice(&[0x02, 0xf0, 0x80]);
    frame.extend_from_slice(&mcs);
    frame
}

/// The session both log tests run, once the policy frame has been read:
/// `marker` carried from the browser to the server and back, each in its
/// Format Data Response, then the browser's close and the server seeing the
/// end with nothing more. Returns the two frames. One copy, so that the
/// session the two searches look at is the same (PX-30, inventory
/// 2026-10-17).
pub async fn carry_both_ways(
    ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    server: &mut tokio::net::TcpStream,
    marker: &str,
) -> (Vec<u8>, Vec<u8>) {
    use futures_util::{SinkExt, StreamExt};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_tungstenite::tungstenite::Message;

    let up = format_data_response(Sender::Browser, marker);
    ws.send(Message::Binary(up.clone().into())).await.unwrap();
    let mut got = vec![0u8; up.len()];
    server.read_exact(&mut got).await.unwrap();
    assert_eq!(got, up);

    let down = format_data_response(Sender::Server, marker);
    server.write_all(&down).await.unwrap();
    let mut got = Vec::new();
    while got.len() < down.len() {
        match ws.next().await {
            Some(Ok(Message::Binary(b))) => got.extend(b),
            other => panic!("expected the server's frame, got {other:?}"),
        }
    }
    assert_eq!(got, down);

    ws.close(None).await.unwrap();
    let mut rest = Vec::new();
    server.read_to_end(&mut rest).await.unwrap();
    assert!(rest.is_empty(), "the server was sent more than the marker");
    (up, down)
}
