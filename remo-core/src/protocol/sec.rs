//! The `flags` field of TS_SECURITY_HEADER (MS-RDPBCGR 2.2.8.1.1.2.1), the
//! checks that read it at each layer of the send path, and the frame buffer
//! those checks decide the fate of; and where an MCS Send Data PDU's channel
//! and user data are, which the same layers' trace dumps redact by.
//!
//! Standard RDP security is not implemented: the client asks for
//! PROTOCOL_SSL or PROTOCOL_HYBRID only (`x224.rs`), so the header it writes
//! never carries an encrypted payload and the flags below are the only ones
//! it can meet. This module holds those values so `client.rs` names them
//! instead of repeating the numbers.

use std::ops::Deref;

use zeroize::Zeroize;

/// The payload that follows the header is encrypted with standard RDP
/// security. We never set it, and we cannot decrypt a payload that has it.
pub const SEC_ENCRYPT: u16 = 0x0008;
/// The Client Info PDU (MS-RDPBCGR 2.2.1.11).
pub const SEC_INFO_PKT: u16 = 0x0040;
/// A licensing PDU (MS-RDPBCGR 2.2.1.12).
pub const SEC_LICENSE_PKT: u16 = 0x0080;

/// True when `user_data`, the payload of an MCS Send Data Request, opens with
/// a TS_SECURITY_HEADER whose flags have SEC_INFO_PKT set: the Client Info
/// PDU (MS-RDPBCGR 2.2.1.11), the one PDU this client sends that carries the
/// password in the clear inside TLS.
///
/// This is the innermost of the three checks; [`mcs_pdu_carries_client_info`]
/// and [`tpdu_carries_client_info`] find the user data first and end here.
/// One layer of the send path asks each, because each is handed the frame in
/// a different state of wrapping.
///
/// All three are deliberately over-inclusive: they read the two bytes where
/// the layer's own header says the user data begins as a flags field, so any
/// frame whose first two bytes happen to have bit 6 set answers true.
///
/// The Client Info PDU is not the only PDU `client.rs` sends through
/// `McsClient::send_data` that opens with a TS_SECURITY_HEADER. The Client
/// Auto-Detect Response PDU (MS-RDPBCGR 2.2.14.2) does too, with
/// `autodetect::SEC_AUTODETECT_RSP` in its flags; bit 6 is clear there, so it
/// answers false, which the test below pins. The rest open with a Share
/// Control Header or a virtual channel PDU header, whose first two bytes are
/// the low half of a length, and a length with bit 6 set answers true here.
///
/// Both callers can afford that: the trace dumps redact a frame they need not
/// have redacted (SEC-05), and the send path wipes a buffer it need not have
/// wiped (SEC-18). Neither can afford a false negative, and a real Client
/// Info PDU always matches. Anything too short to read is "not Client Info".
pub(crate) fn user_data_is_client_info(user_data: &[u8]) -> bool {
    match user_data.get(..2) {
        Some(&[lo, hi]) => u16::from_le_bytes([lo, hi]) & SEC_INFO_PKT != 0,
        _ => false,
    }
}

/// True when `mcs` is an MCS Send Data Request carrying the Client Info PDU.
///
/// `mcs` is the PDU as `X224::send` is handed it, without the X.224 Data
/// header. See [`user_data_is_client_info`] for what "true" is worth.
pub(crate) fn mcs_pdu_carries_client_info(mcs: &[u8]) -> bool {
    // Only the type byte `mcs.rs` emits for a Send Data Request: this is
    // asked of the client's own frames on their way out.
    if mcs.first() != Some(&(SEND_DATA_REQUEST << 2)) {
        return false;
    }
    send_data_channel(mcs)
        .and_then(|found| mcs.get(found.user_data_at..))
        .is_some_and(user_data_is_client_info)
}

/// True when `tpdu` is an X.224 Data TPDU wrapping an MCS Send Data Request
/// that carries the Client Info PDU.
///
/// `tpdu` is the frame as `Tpkt::send` is handed it, without the TPKT header;
/// the MCS PDU is read behind its X.224 Data header as `x224_data_payload`
/// reads it. See [`user_data_is_client_info`] for what "true" is worth.
pub(crate) fn tpdu_carries_client_info(tpdu: &[u8]) -> bool {
    x224_data_payload(tpdu).is_some_and(mcs_pdu_carries_client_info)
}

/// The MCS I/O channel until a Connect Response names one: 1003 is the
/// MCSChannelId of MS-RDPBCGR 4.1.4's own dump, gnome-remote-desktop's, and
/// what every server this client has met sends (2.2.1.4.4).
pub(crate) const DEFAULT_IO_CHANNEL: u16 = 1003;

/// DomainMCSPDU choices sendDataRequest and sendDataIndication (T.125 7,
/// part 10), in the six bits PER gives the choice.
const SEND_DATA_REQUEST: u8 = 25;
const SEND_DATA_INDICATION: u8 = 26;

/// Where an MCS Send Data PDU keeps its channel and its user data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SendData {
    /// The channelId the PDU travels on.
    pub(crate) channel: u16,
    /// The offset of the user data in the bytes that were read.
    pub(crate) user_data_at: usize,
    /// How many bytes follow the header: the user data as it is, whatever
    /// the PER length in front of it claims.
    pub(crate) user_len: usize,
}

/// The channel and the user data of `mcs`, an MCS Send Data Request (T.125
/// 11.32) or Send Data Indication (11.33) as `X224::send` is handed one or
/// `X224::recv` returns one: the type, initiator (2), channelId (2),
/// dataPriority and segmentation, then the userData length in PER (one
/// octet below 128, else two with the top bit set), then the user data.
///
/// `None` for every other PDU, and for one too short to hold its own
/// header, which has no user data behind it.
///
/// The one reader of that header: the trace dumps use it to leave a static
/// channel's user data out (CLAUDE.md, "Working rules"),
/// [`mcs_pdu_carries_client_info`] to find the security header, and
/// `McsClient::recv_data` to hand the user data to its channel.
pub(crate) fn send_data_channel(mcs: &[u8]) -> Option<SendData> {
    let kind = mcs.first()? >> 2;
    if kind != SEND_DATA_REQUEST && kind != SEND_DATA_INDICATION {
        return None;
    }
    let channel = u16::from_be_bytes([*mcs.get(3)?, *mcs.get(4)?]);
    let user_data_at = if mcs.get(6)? & 0x80 != 0 { 8 } else { 7 };
    let user_len = mcs.len().checked_sub(user_data_at)?;
    Some(SendData {
        channel,
        user_data_at,
        user_len,
    })
}

/// [`send_data_channel`] for `tpdu`, an X.224 Data TPDU around an MCS PDU,
/// with the offset counted from the TPDU's start. The MCS PDU is where
/// [`x224_data_payload`] finds it, so the dumps redact what `X224::recv`
/// hands on as a channel's.
pub(crate) fn tpdu_send_data(tpdu: &[u8]) -> Option<SendData> {
    let found = send_data_channel(x224_data_payload(tpdu)?)?;
    Some(SendData {
        user_data_at: found.user_data_at + X224_DATA_HEADER.len(),
        ..found
    })
}

/// The X.224 Data TPDU header this client writes in front of every
/// slow-path PDU after the connection confirm (X.224 13.7): LI 2, DT, EOT.
pub(crate) const X224_DATA_HEADER: [u8; 3] = [0x02, 0xF0, 0x80];

/// The MCS PDU inside `tpdu`, an X.224 Data TPDU: what follows its header,
/// which MS-RDPBCGR 2.2.6.1 and every other slow-path PDU's layout give as
/// `x224Data (3 bytes)`. `None` for a TPDU shorter than that.
///
/// The one reader of that header. `X224::recv` hands on what follows it,
/// and the trace dumps and the Client Info check read the MCS PDU there
/// too. Its three bytes are not checked: a server that sends another
/// header has the PDU behind it routed as the channel's, so it is redacted
/// as the channel's as well, where a dump that matched [`X224_DATA_HEADER`]
/// alone printed it in full.
pub(crate) fn x224_data_payload(tpdu: &[u8]) -> Option<&[u8]> {
    tpdu.get(X224_DATA_HEADER.len()..)
}

/// A frame on its way down the send path, wiped when it is dropped if it
/// carries the Client Info PDU.
///
/// Every layer below `client.rs` copies the PDU into a buffer of its own to
/// put its header in front of it -- `McsClient::send_data`, `X224::send`,
/// `Tpkt::send` -- so the `Zeroizing` on the buffer `client.rs` built covers
/// none of them (SEC-18). Building each copy here wipes it whatever happens
/// below: an error return, a panic, or the send future being dropped
/// mid-await, which is what a frontend does when input wins its race against
/// `recv_event`.
///
/// What it guarantees. For a frame built with `wipe` set, the allocation this
/// value owns is zeroed before it is freed -- all of it, the bytes written
/// and the spare capacity alike, since `zeroize` on a `Vec` wipes its whole
/// capacity. For a frame built without it, nothing is wiped: the condition is
/// what keeps an unconditional memset off every input event, frame ack and
/// channel reply, and there is no benchmark here to say what that would cost.
///
/// What it does not. A `Vec` that reallocates while it grows copies what it
/// holds into the new block and frees the old one untouched, and no wipe of
/// the finished value reaches that block. [`OutFrame::new`] takes the exact
/// length of the finished frame and reserves it in one allocation, and
/// [`extend_from_slice`](OutFrame::extend_from_slice) is the only way to add
/// to it, so each caller can end -- and does end -- with a
/// `debug_assert_eq!` on the length it reserved. `Tpkt::send_all`, which
/// gathers frames into one, checks [`room`](OutFrame::room) before each. That assert is a
/// `debug_assert`: a caller that writes more than it reserved reallocates
/// anyway, and in a release build nothing says so.
///
/// The buffer is deliberately not reachable as a `Vec`. A `DerefMut` to the
/// whole `Vec` API would hand out `std::mem::take` and `std::mem::replace`,
/// which move the allocation out and leave `Drop` wiping an empty one, and
/// `reserve` and `truncate`, which defeat the sizing above. The [`Deref`] to
/// `[u8]` cannot be moved out of and is what the send functions need to hand
/// the frame to the layer below.
///
/// Crate-private on purpose: nothing outside `remo-core` builds a frame,
/// and a narrow API is only worth what its callers respect.
pub(crate) struct OutFrame {
    buf: Vec<u8>,
    wipe: bool,
}

impl OutFrame {
    /// Reserve `len` bytes in one allocation. `wipe` is what one of the three
    /// checks above answered for this frame.
    pub(crate) fn new(len: usize, wipe: bool) -> Self {
        OutFrame {
            buf: Vec::with_capacity(len),
            wipe,
        }
    }

    /// Append `bytes`.
    pub(crate) fn extend_from_slice(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// The bytes still free in the one allocation: what may be appended
    /// without the reallocation that would leave a copy behind unwiped.
    pub(crate) fn room(&self) -> usize {
        self.buf.capacity() - self.buf.len()
    }

    /// Wipe at the drop after all: for a buffer that gathers frames
    /// (`Tpkt::send_all`), from the first that one of the checks above
    /// answers true for.
    pub(crate) fn wipe_on_drop(&mut self) {
        self.wipe = true;
    }

    /// Empty it for the next frames, keeping the one allocation, so what it
    /// held is overwritten or wiped with the rest at the drop.
    pub(crate) fn clear(&mut self) {
        self.buf.clear();
    }

    /// The wipe [`Drop`] performs, factored out so the tests can watch it on
    /// a value that is still alive: reading a buffer back after it has been
    /// freed is what `tests/nla_zeroize_transport.rs` needs a scan-on-free
    /// allocator for, and nothing a unit test can do soundly.
    fn wipe_now(&mut self) {
        if self.wipe {
            // wipes the whole allocation, not just the filled part
            self.buf.zeroize();
        }
    }

    /// The capacity reserved by [`OutFrame::new`], which the caller must not
    /// outgrow. Only the tests ask.
    #[cfg(test)]
    fn capacity(&self) -> usize {
        self.buf.capacity()
    }

    /// The part of the allocation past the written bytes. Only the tests ask,
    /// because "the whole allocation is wiped" is a claim about this part as
    /// much as about the bytes [`Deref`] hands out.
    #[cfg(test)]
    fn spare_capacity(&mut self) -> &mut [std::mem::MaybeUninit<u8>] {
        self.buf.spare_capacity_mut()
    }
}

impl Deref for OutFrame {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.buf
    }
}

/// The same bytes as [`Deref`], for a function that takes frames of either
/// kind (`Tpkt::send_all`, `X224::send_all`).
impl AsRef<[u8]> for OutFrame {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

impl Drop for OutFrame {
    fn drop(&mut self) {
        self.wipe_now();
    }
}

/// Frames from MS-RDPBCGR 4.1's annotated dumps, TPKT header and all, for the
/// tests of every layer that reads an MCS Send Data PDU: the spec's own
/// bytes are the check on a reading that the tests' own builders share.
#[cfg(test)]
pub(crate) mod spec_dumps {
    /// 4.1.9, Client Security Exchange PDU: a Send Data Request on the I/O
    /// channel, 1003, whose userData length takes one PER octet (0x50).
    pub(crate) const SECURITY_EXCHANGE: &str = "
        03 00 00 5e 02 f0 80 64 00 06 03 eb 70 50 01 02
        00 00 48 00 00 00 91 ac 0c 8f 64 8c 39 f4 e7 ff
        0a 3b 79 11 5c 13 51 2a cb 72 8f 9d b7 42 2e f7
        08 4c 8e ae 55 99 62 d2 81 81 e4 66 c8 05 ea d4
        73 06 3f c8 5f af 2a fd fc f1 64 b3 3f 0a 15 1d
        db 2c 10 9d 30 11 00 00 00 00 00 00 00 00
    ";

    /// 4.1.10, Client Info PDU: a Send Data Request on 1003 whose userData
    /// length takes two PER octets (0x81 0x9c, 412), behind a security
    /// header with SEC_INFO_PKT set (0x0048).
    pub(crate) const CLIENT_INFO: &str = "
        03 00 01 ab 02 f0 80 64 00 06 03 eb 70 81 9c 48
        00 00 00 45 ca 46 fa 5e a7 be bc 74 21 d3 65 e9
        ba 76 12 7c 55 4b 9d 84 3b 3e 07 29 20 73 25 7b
        e6 9a bb e8 41 8a a0 69 3f 26 9a cd bc a6 03 27
        f5 ce bb a8 c2 ff 0f 38 a3 bf 74 81 ac cb c9 08
        49 0a 43 cf 91 31 36 cd ba 3d 16 4f 11 d7 69 12
        c8 e9 57 c0 b8 0f c4 72 66 79 bd 86 ba 30 60 76
        b4 cd 52 5e 79 8e 88 95 f0 9a 43 20 d9 96 74 1d
        5c 8a 9a e3 8a 5d d2 55 17 8c f2 66 6b 3f 3d 3a
        e3 2a d4 ff d5 11 30 30 e2 ff e2 e4 11 0c 7f 6a
        1e a3 f4 2f dd 4f 89 8c c0 ca d3 8a 49 d7 00 d9
        09 40 ab 79 1a 72 f9 89 42 af 20 aa 50 c7 cd d0
        b8 1e ab d3 eb 10 01 82 68 9f f5 c9 05 fe 20 bb
        7c 68 b4 72 cd 37 53 df 43 0a 6d de cb be 5f 80
        05 1e b8 f3 5d 04 0c c6 66 3b 39 5f 5d a2 da b9
        ea c9 da ba 7c 9d 4e 4a 4f 4a 16 04 ea 4e 23 d3
        6d 2c 2b 42 58 19 69 10 23 d4 e1 af 46 34 fc 23
        81 59 54 65 5f 6c 67 57 14 62 57 94 f1 81 86 00
        fe 1c 27 f6 76 e2 00 ea c5 f7 b5 e9 b2 ad ef 7f
        87 8b 8a b0 d3 1e 43 54 4b ab f6 ba 7f 5a b9 e5
        2d 5f 81 ab 2a 15 c4 97 bc d3 92 9a da be 8a b0
        fb a4 1a a0 96 26 86 23 10 1b 21 0a 91 05 22 4d
        6c 4d 01 4c 84 f3 50 56 4f 3a e4 c0 24 bf 35 f6
        f5 8b 3f 20 55 98 91 05 4d ee 46 95 44 6d 06 33
        42 1f 9f 84 91 e7 c5 9f 04 11 de cf a5 07 5f 27
        dd c0 ac b1 a7 98 9d 6d 79 00 70 33 bf 4e 16 23
        57 f5 c7 88 82 d1 c6 a3 b4 0b 29
    ";

    /// 4.1.11, Server License Error PDU - Valid Client: a Send Data
    /// Indication on 1003, one PER octet of length (0x1c).
    pub(crate) const LICENSE_ERROR: &str = "
        03 00 00 2a 02 f0 80 68 00 01 03 eb 70 1c 88 02
        02 03 8d 43 9a ab d5 2a 31 39 62 4d c1 ec 0d 99
        88 e6 da ab 2c 02 72 4d 49 90
    ";

    /// The bytes of one of the dumps above, checked against the length its
    /// TPKT header gives.
    pub(crate) fn frame(dump: &str) -> Vec<u8> {
        let frame: Vec<u8> = dump
            .split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect();
        assert_eq!(
            usize::from(u16::from_be_bytes([frame[2], frame[3]])),
            frame.len()
        );
        frame
    }
}

#[cfg(test)]
#[expect(
    unsafe_code,
    reason = "the wipe tests read `MaybeUninit` bytes they filled themselves (RA-01)"
)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn the_security_header_flags_match_the_spec() {
        // TS_SECURITY_HEADER flags (MS-RDPBCGR 2.2.8.1.1.2.1).
        assert_eq!(SEC_ENCRYPT, 0x0008);
        assert_eq!(SEC_INFO_PKT, 0x0040);
        assert_eq!(SEC_LICENSE_PKT, 0x0080);
        // The header is the flags in little endian, then flagsHi.
        assert_eq!(SEC_INFO_PKT.to_le_bytes(), [0x40, 0x00]);
        assert_eq!(SEC_LICENSE_PKT.to_le_bytes(), [0x80, 0x00]);
    }

    /// An X.224 Data TPDU around an MCS Send Data Request (initiator 1002,
    /// channel 1003) whose user data starts with the security `flags`.
    fn sdrq(flags: u16, body_len: usize) -> Vec<u8> {
        let mut user = flags.to_le_bytes().to_vec();
        user.extend_from_slice(&[0u8; 2]); // flagsHi
        user.resize(4 + body_len, 0xAA);
        let mut tpdu = vec![0x02, 0xF0, 0x80, 0x64, 0x00, 0x01, 0x03, 0xEB, 0x70];
        if user.len() < 128 {
            tpdu.push(user.len() as u8);
        } else {
            tpdu.extend_from_slice(&(user.len() as u16 | 0x8000).to_be_bytes());
        }
        tpdu.extend_from_slice(&user);
        tpdu
    }

    #[test]
    fn client_info_is_recognised_behind_both_per_length_forms() {
        assert!(tpdu_carries_client_info(&sdrq(SEC_INFO_PKT, 40)));
        assert!(tpdu_carries_client_info(&sdrq(SEC_INFO_PKT, 300)));
        assert!(tpdu_carries_client_info(&sdrq(
            SEC_INFO_PKT | SEC_ENCRYPT,
            40
        )));
    }

    #[test]
    fn other_pdus_are_not_client_info() {
        assert!(!tpdu_carries_client_info(&sdrq(SEC_LICENSE_PKT, 40)));
        assert!(!tpdu_carries_client_info(&sdrq(0, 40)));
        // A Connection Request, an MCS Erect Domain Request and FastPath
        // input share no prefix with a Send Data Request.
        assert!(!tpdu_carries_client_info(&[0x22, 0xE0, 0, 0, 0, 0, 0]));
        assert!(!tpdu_carries_client_info(&[
            0x02, 0xF0, 0x80, 0x04, 0x01, 0x00, 0x01, 0x00
        ]));
        assert!(!tpdu_carries_client_info(&[0x44, 0x08, 0x40, 0x00]));
    }

    #[test]
    fn a_truncated_send_data_request_is_not_client_info() {
        let full = sdrq(SEC_INFO_PKT, 40);
        for cut in 0..12 {
            assert!(!tpdu_carries_client_info(&full[..cut]), "cut at {cut}");
        }
        assert!(!tpdu_carries_client_info(&[]));
    }

    #[test]
    fn each_layer_recognises_the_frame_in_the_state_it_is_handed_it() {
        // the same frame at the three points the send path asks about it
        let tpdu = sdrq(SEC_INFO_PKT, 300);
        let mcs = &tpdu[3..];
        let user_data = &mcs[8..]; // two-byte PER length
        assert!(tpdu_carries_client_info(&tpdu));
        assert!(mcs_pdu_carries_client_info(mcs));
        assert!(user_data_is_client_info(user_data));
        // and the two outer ones refuse the frame in a state they are not
        // meant to see, because they check their own header first
        assert!(!tpdu_carries_client_info(mcs));
        assert!(!mcs_pdu_carries_client_info(&tpdu));
    }

    #[test]
    fn user_data_shorter_than_the_security_header_is_not_client_info() {
        assert!(!user_data_is_client_info(&[]));
        assert!(!user_data_is_client_info(&[0x40]));
        assert!(user_data_is_client_info(&[0x40, 0x00]));
    }

    /// The Share Control Header of a slow-path PDU opens with totalLength,
    /// not a security header, and a length with bit 6 set reads as Client
    /// Info here. The over-inclusiveness is deliberate and costs a redacted
    /// trace line and a wiped buffer, never a leak.
    #[test]
    fn the_check_is_over_inclusive_in_the_safe_direction() {
        assert!(user_data_is_client_info(&0x0048u16.to_le_bytes()));
        assert!(!user_data_is_client_info(&0x0030u16.to_le_bytes()));
        // the innermost check has no header of its own to disqualify a frame
        // it was handed at the wrong layer: sendDataRequest (25 << 2 = 0x64)
        // has bit 6 set like SEC_INFO_PKT does
        assert!(user_data_is_client_info(&sdrq(0, 40)[3..]));
    }

    /// The doc above rests on the flags of the one other PDU this client
    /// sends through `McsClient::send_data` that really does open with a
    /// TS_SECURITY_HEADER (MS-RDPBCGR 2.2.14.2), not on that PDU not
    /// existing. `SEC_AUTODETECT_RSP` has bit 6 clear, so the check answers
    /// false for it; this reads the flags off the builder `client.rs`
    /// actually sends so a change there cannot silently invalidate the doc.
    #[test]
    fn the_auto_detect_response_opens_with_a_security_header_that_is_not_client_info() {
        let rsp = crate::protocol::autodetect::build_rtt_response(7);
        assert_eq!(
            &rsp[..2],
            &crate::protocol::autodetect::SEC_AUTODETECT_RSP.to_le_bytes(),
            "the response opens with a TS_SECURITY_HEADER"
        );
        assert!(!user_data_is_client_info(&rsp));
        assert!(!mcs_pdu_carries_client_info(&rsp));
        assert!(!tpdu_carries_client_info(&rsp));
    }

    #[test]
    fn an_out_frame_reserves_its_length_in_one_allocation() {
        let mut frame = OutFrame::new(9, true);
        assert!(frame.capacity() >= 9);
        let before = frame.as_ptr();
        frame.extend_from_slice(&[0xAA; 9]);
        assert_eq!(frame.len(), 9);
        assert_eq!(frame.as_ptr(), before, "the buffer did not move");
        assert_eq!(&frame[..], &[0xAA; 9]);
    }

    /// [`Drop`] is `wipe_now` and nothing else, so this is the wipe itself:
    /// the vector is emptied and every byte of the allocation behind it,
    /// written or spare, is zero. That the drop glue really runs it on the
    /// three send buffers is what `tests/nla_zeroize_transport.rs` observes,
    /// from inside a scan-on-free allocator; a unit test cannot read a
    /// buffer back after it has been freed.
    #[test]
    fn the_wipe_zeroes_the_whole_allocation() {
        let mut frame = OutFrame::new(16, true);
        frame.extend_from_slice(&[0xAA; 9]);
        let capacity = frame.capacity();
        frame.wipe_now();
        assert!(
            frame.is_empty(),
            "the wipe left {} bytes in the vector",
            frame.len()
        );
        let spare = frame.spare_capacity();
        assert_eq!(capacity, spare.len(), "the whole allocation is spare now");
        for (i, byte) in spare.iter().enumerate() {
            // SAFETY: `zeroize` on a `Vec` clears it and then zeroes its
            // whole spare capacity, so every byte here was written by that
            // call and is initialized, even though the vector's length is 0.
            let byte = unsafe { byte.assume_init() };
            assert_eq!(byte, 0, "byte {i} of the allocation survived the wipe");
        }
    }

    /// The other half of the same decision: a frame the checks above said is
    /// not the Client Info PDU keeps its bytes. The wipe is conditional on
    /// purpose -- an unconditional one would memset every input event, frame
    /// ack and channel reply on the way out, and there is no benchmark here
    /// to say what that costs -- so making it unconditional has to be a
    /// deliberate change, not an accident that no test notices.
    #[test]
    fn the_wipe_leaves_a_frame_that_is_not_client_info_alone() {
        let mut frame = OutFrame::new(9, false);
        frame.extend_from_slice(&[0xAA; 9]);
        frame.wipe_now();
        assert_eq!(&frame[..], &[0xAA; 9]);
    }

    /// `Tpkt::send_all` gathers frames into one buffer and turns its wipe on
    /// at the first frame the checks answer true for; what the buffer held
    /// before an emptying is wiped with the rest.
    #[test]
    fn a_gathering_buffer_told_to_wipe_zeroes_what_it_held() {
        let mut frame = OutFrame::new(16, false);
        frame.extend_from_slice(b"Client Info here");
        frame.clear();
        assert_eq!(frame.room(), 16, "emptied, the one allocation kept");
        frame.extend_from_slice(b"next");
        frame.wipe_on_drop();
        frame.wipe_now();
        // SAFETY: `wipe_now` zeroed the whole allocation, so every byte of
        // the spare capacity is initialised to 0.
        let spare: Vec<u8> = frame
            .spare_capacity()
            .iter()
            .map(|b| unsafe { b.assume_init() })
            .collect();
        assert!(spare.iter().all(|&b| b == 0), "{spare:?}");
    }

    /// An MCS Send Data Request (`kind` 25) or Indication (26), initiator
    /// 1007, on `channel`, carrying `user_len` bytes of user data behind the
    /// PER length form that length takes.
    fn send_data(kind: u8, channel: u16, user_len: usize) -> Vec<u8> {
        let mut mcs = vec![kind << 2, 0x00, 0x06];
        mcs.extend_from_slice(&channel.to_be_bytes());
        mcs.push(0x70);
        if user_len < 128 {
            mcs.push(user_len as u8);
        } else {
            mcs.extend_from_slice(&(user_len as u16 | 0x8000).to_be_bytes());
        }
        mcs.resize(mcs.len() + user_len, 0x5A);
        mcs
    }

    #[test]
    fn send_data_channel_finds_the_channel_and_the_user_data_in_both_directions() {
        for kind in [25, 26] {
            assert_eq!(
                send_data_channel(&send_data(kind, 1006, 20)),
                Some(SendData {
                    channel: 1006,
                    user_data_at: 7,
                    user_len: 20
                }),
                "kind {kind}, one-octet length"
            );
            assert_eq!(
                send_data_channel(&send_data(kind, 1006, 300)),
                Some(SendData {
                    channel: 1006,
                    user_data_at: 8,
                    user_len: 300
                }),
                "kind {kind}, two-octet length"
            );
        }
        // No user data at all is still a Send Data PDU on its channel.
        assert_eq!(
            send_data_channel(&send_data(26, 1003, 0)),
            Some(SendData {
                channel: 1003,
                user_data_at: 7,
                user_len: 0
            })
        );
    }

    /// The user data is what follows the header, whatever the PER length
    /// says: a dump redacts every byte there, and `McsClient::recv_data`
    /// hands every one on.
    #[test]
    fn the_user_data_is_the_rest_of_the_pdu_whatever_its_length_says() {
        let mut mcs = send_data(26, 1006, 20);
        mcs[6] = 2;
        assert_eq!(
            send_data_channel(&mcs),
            Some(SendData {
                channel: 1006,
                user_data_at: 7,
                user_len: 20
            })
        );
    }

    #[test]
    fn other_mcs_pdus_are_not_send_data() {
        // Connect Initial, Erect Domain, Attach User Request, Channel Join
        // Request, Disconnect Provider Ultimatum.
        for mcs in [
            &[0x7F, 0x65, 0x82, 0x01, 0xA2, 0x04, 0x01, 0x01][..],
            &[0x04, 0x01, 0x00, 0x01, 0x00],
            &[0x28],
            &[0x38, 0x00, 0x06, 0x03, 0xEB, 0x00, 0x00, 0x00],
            &[0x21, 0x80],
        ] {
            assert_eq!(send_data_channel(mcs), None, "{mcs:02x?}");
        }
    }

    /// A header cut short has no user data behind it, so there is nothing to
    /// find, and nothing a dump of it could show.
    #[test]
    fn a_send_data_header_cut_short_is_none() {
        let short = send_data(26, 1006, 20);
        for cut in 0..7 {
            assert_eq!(send_data_channel(&short[..cut]), None, "cut at {cut}");
        }
        let long = send_data(26, 1006, 300);
        for cut in 0..8 {
            assert_eq!(send_data_channel(&long[..cut]), None, "cut at {cut}");
        }
    }

    /// The spec's own Send Data PDUs (MS-RDPBCGR 4.1.9, 4.1.10, 4.1.11),
    /// read where the dumps and `McsClient::recv_data` read them: both
    /// directions, both PER length forms, and the length the PER octets give
    /// is the user data that follows.
    #[test]
    fn send_data_channel_reads_the_specs_own_dumps() {
        use spec_dumps::{frame, CLIENT_INFO, LICENSE_ERROR, SECURITY_EXCHANGE};
        for (dump, user_data_at, user_len) in [
            (SECURITY_EXCHANGE, 7 + 7, 0x50),
            (CLIENT_INFO, 7 + 8, 0x19c),
            (LICENSE_ERROR, 7 + 7, 0x1c),
        ] {
            let frame = frame(dump);
            assert_eq!(
                tpdu_send_data(&frame[4..]),
                Some(SendData {
                    channel: 1003,
                    user_data_at: user_data_at - 4,
                    user_len
                }),
                "{:02x?}",
                &frame[..16]
            );
            assert_eq!(frame.len(), user_data_at + user_len);
        }
        // Only the one that is Client Info reads as it.
        assert!(tpdu_carries_client_info(&frame(CLIENT_INFO)[4..]));
        assert!(!tpdu_carries_client_info(&frame(SECURITY_EXCHANGE)[4..]));
        assert!(!tpdu_carries_client_info(&frame(LICENSE_ERROR)[4..]));
    }

    /// The seed the widened property found before the X.224 Data header had
    /// one reader: a Send Data Request with no user data behind the header
    /// `00 00 00`, which `X224::recv` routed and the dumps did not find.
    #[test]
    fn the_seed_behind_a_header_of_zeros_is_found() {
        let tpdu = [0, 0, 0, 0x64, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            tpdu_send_data(&tpdu),
            Some(SendData {
                channel: 0,
                user_data_at: 10,
                user_len: 0
            })
        );
        assert!(!tpdu_carries_client_info(&tpdu));
    }

    #[test]
    fn a_tpdu_finds_its_send_data_behind_the_x224_header() {
        let mut tpdu = vec![0x02, 0xF0, 0x80];
        tpdu.extend_from_slice(&send_data(25, 1007, 300));
        assert_eq!(
            tpdu_send_data(&tpdu),
            Some(SendData {
                channel: 1007,
                user_data_at: 11,
                user_len: 300
            })
        );
        // Not a Data TPDU: a Connection Request.
        assert_eq!(tpdu_send_data(&[0x22, 0xE0, 0, 0, 0, 0, 0]), None);
        assert_eq!(tpdu_send_data(&tpdu[3..]), None);
    }

    proptest! {
        #[test]
        fn client_info_detection_never_panics(data in proptest::collection::vec(any::<u8>(), 0..64)) {
            let _ = tpdu_carries_client_info(&data);
            let _ = mcs_pdu_carries_client_info(&data);
            let _ = user_data_is_client_info(&data);
        }

        /// Arbitrary bytes, a third of them with a Send Data type byte in
        /// front so the header is actually read, behind any three bytes of
        /// X.224 header.
        #[test]
        fn send_data_channel_never_panics_and_agrees_with_the_client_info_check(
            first in prop_oneof![Just(0x64u8), Just(0x68u8), any::<u8>()],
            rest in proptest::collection::vec(any::<u8>(), 0..300),
            x224_header in prop_oneof![Just(X224_DATA_HEADER), any::<[u8; 3]>()],
        ) {
            let mut mcs = vec![first];
            mcs.extend_from_slice(&rest);
            let found = send_data_channel(&mcs);
            if let Some(sd) = found {
                prop_assert!(first >> 2 == 25 || first >> 2 == 26);
                prop_assert!(sd.user_data_at == 7 || sd.user_data_at == 8);
                prop_assert_eq!(sd.user_data_at + sd.user_len, mcs.len());
                prop_assert_eq!(sd.channel, u16::from_be_bytes([mcs[3], mcs[4]]));
            }
            // Both read where a Send Data Request's user data starts; the
            // Client Info check has to find it where a dump would redact it.
            if first == 0x64 {
                let by_offset = found.is_some_and(|sd| user_data_is_client_info(&mcs[sd.user_data_at..]));
                prop_assert_eq!(mcs_pdu_carries_client_info(&mcs), by_offset);
            }
            let mut tpdu = x224_header.to_vec();
            tpdu.extend_from_slice(&mcs);
            prop_assert_eq!(
                tpdu_send_data(&tpdu),
                found.map(|sd| SendData { user_data_at: sd.user_data_at + 3, ..sd })
            );
            if first == 0x64 {
                prop_assert_eq!(tpdu_carries_client_info(&tpdu), mcs_pdu_carries_client_info(&mcs));
            }
        }
    }
}
