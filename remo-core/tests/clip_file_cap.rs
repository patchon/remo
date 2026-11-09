//! R1-63 (docs/audit/2026-11-06-release-review): a server that appends
//! MS-RDPECLIP product note <1>'s four uncounted bytes to a File Contents
//! Response (Windows 7/8/8.1 and Server 2008 to 2012 R2 do) made a 1 MiB file
//! range answer 1,048,592 bytes, past the text-sized reassembly cap of
//! 1,048,588, so the chain was dropped at its first chunk and any remote file
//! over about 1 MiB could not be saved or dragged out. A file fetch in flight
//! must admit [`MAX_FILE_RANGE_BYTES`] behind its header, stream id and the
//! four note <1> bytes. Driven through `RdpSession` over the scripted server,
//! as the other clipboard session tests are.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use remo_core::testing::{
    block_on, options, poll_once, server_chunks, static_channel, Harness, Script, Scripted,
    CLIPRDR_CHANNEL, GRD_CLIPRDR_CAPS, RDPECLIP_4_1_2, RDPECLIP_4_1_6,
};
use remo_core::{
    ClipboardDirection, ClipboardEvent, FileFetch, RdpEvent, RdpSession, MAX_FILE_RANGE_BYTES,
};
use std::task::Poll;

/// gnome-remote-desktop's chunk length, VCChunkSize (spike A).
const GRD_CHUNK: usize = 16_256;

/// CLIPRDR_HEADER (MS-RDPECLIP 2.2.1) and `body`.
fn pdu(msg_type: u16, msg_flags: u16, body: &[u8]) -> Vec<u8> {
    let mut p = msg_type.to_le_bytes().to_vec();
    p.extend_from_slice(&msg_flags.to_le_bytes());
    p.extend_from_slice(&(body.len() as u32).to_le_bytes());
    p.extend_from_slice(body);
    p
}

/// `text` as a registered format name: UTF-16LE and a closing NUL.
fn unicode(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// A long-name Format List (2.2.3.1.2) of one named format.
fn named_list(id: u32, name: &str) -> Vec<u8> {
    let mut body = id.to_le_bytes().to_vec();
    body.extend_from_slice(&unicode(name));
    pdu(0x0002, 0, &body)
}

/// A Format Data Response OK carrying `data` (2.2.5.2).
fn data_response(data: &[u8]) -> Vec<u8> {
    pdu(0x0005, 0x0001, data)
}

/// A CLIPRDR_FILELIST (2.2.5.2.3) of one file, `name` of `size` bytes: the
/// count, then a 592-byte FILEDESCRIPTORW with FD_FILESIZE set.
fn remote_file_list(name: &str, size: u64) -> Vec<u8> {
    let mut list = 1u32.to_le_bytes().to_vec();
    list.extend_from_slice(&0x0000_0040u32.to_le_bytes()); // flags: FD_FILESIZE
    list.extend_from_slice(&[0; 32]); // reserved1
    list.extend_from_slice(&0u32.to_le_bytes()); // fileAttributes
    list.extend_from_slice(&[0; 16]); // reserved2
    list.extend_from_slice(&0u64.to_le_bytes()); // lastWriteTime
    list.extend_from_slice(&((size >> 32) as u32).to_le_bytes()); // fileSizeHigh
    list.extend_from_slice(&(size as u32).to_le_bytes()); // fileSizeLow
    let mut file_name = unicode(name);
    file_name.resize(520, 0);
    list.extend_from_slice(&file_name);
    assert_eq!(list.len(), 4 + 592);
    list
}

/// A File Contents Response OK (2.2.5.4) for `stream_id` carrying `data`.
fn file_contents_response(stream_id: u32, data: &[u8]) -> Vec<u8> {
    pdu(
        0x0009,
        0x0001,
        &[&stream_id.to_le_bytes()[..], data].concat(),
    )
}

/// Every clipboard event `recv_event` has until it waits for the server.
fn events(rdp: &mut RdpSession<Scripted>) -> Vec<ClipboardEvent> {
    let mut out = Vec::new();
    loop {
        let mut fut = Box::pin(rdp.recv_event());
        match poll_once(&mut fut) {
            Poll::Ready(Ok(RdpEvent::Clipboard(e))) => out.push(e),
            Poll::Ready(Ok(_)) => {}
            Poll::Ready(Err(e)) => panic!("recv_event failed: {e}"),
            Poll::Pending => return out,
        }
    }
}

/// A logged-in session sharing the clipboard with files, grd's init done and
/// a key pressed, so a list that follows is a copy.
fn ready_files() -> (RdpSession<Scripted>, Harness) {
    let (server, transport) = Harness::new(&Script::with_clipboard(true).complete());
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::Both);
    o.clipboard_files = true;
    let mut rdp = block_on(RdpSession::login(transport, &o)).expect("the scripted login");
    for init in [&GRD_CLIPRDR_CAPS[..], &RDPECLIP_4_1_2, &RDPECLIP_4_1_6] {
        server.push(&static_channel(CLIPRDR_CHANNEL, init));
    }
    events(&mut rdp);
    block_on(rdp.send_key_down(0, 0x2E)).unwrap();
    server.drain_sent();
    (rdp, server)
}

/// A 1 MiB file range answer with product note <1>'s four uncounted trailing
/// bytes is delivered, not dropped as too large. Before the fix the chain
/// (8 + 4 + 1 MiB + 4 = 1,048,592 bytes) was past the text cap (1,048,588),
/// so it was dropped at its first chunk and reported FileFailed::TooLarge.
#[test]
fn a_one_mib_range_answer_with_note_1_trailing_bytes_is_delivered() {
    let (mut rdp, server) = ready_files();
    // A remote copy of files, the list fetched and delivered.
    server.push(&static_channel(
        CLIPRDR_CHANNEL,
        &named_list(0xC079, "FileGroupDescriptorW"),
    ));
    events(&mut rdp);
    server.drain_sent();
    server.push(&static_channel(
        CLIPRDR_CHANNEL,
        &data_response(&remote_file_list("big.bin", 5 << 20)),
    ));
    let delivered = events(&mut rdp);
    assert!(
        delivered
            .iter()
            .any(|e| matches!(e, ClipboardEvent::RemoteFiles(list) if list.len() == 1)),
        "the file list was delivered: {delivered:?}"
    );

    // The page asks for the first 1 MiB range.
    let FileFetch::Sent { stream_id } =
        block_on(rdp.fetch_file_range(0, 0, MAX_FILE_RANGE_BYTES)).unwrap()
    else {
        panic!("the range was not asked");
    };
    server.drain_sent();

    // The server answers with 1 MiB of data and note <1>'s four uncounted
    // bytes after the PDU its dataLen measures.
    let data = vec![0xAB; MAX_FILE_RANGE_BYTES as usize];
    let mut answer = file_contents_response(stream_id, &data);
    answer.extend_from_slice(&[0; 4]);
    assert_eq!(answer.len(), 8 + 4 + MAX_FILE_RANGE_BYTES as usize + 4);
    server.push(&server_chunks(CLIPRDR_CHANNEL, &answer, GRD_CHUNK));
    drop((data, answer));

    let got = events(&mut rdp);
    match got.as_slice() {
        [ClipboardEvent::FileData {
            stream_id: s,
            index: 0,
            offset: 0,
            bytes,
        }] if *s == stream_id => {
            assert_eq!(bytes.len(), MAX_FILE_RANGE_BYTES as usize);
        }
        _ => panic!("expected the file data of 1 MiB, got {got:?}"),
    }
}
