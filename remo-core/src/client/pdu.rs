//! The PDUs this client builds and sends.
//!
//! The Client Info PDU of the connection sequence (MS-RDPBCGR 2.2.1.11), the
//! SuppressOutput pair that asks for a fresh keyframe (2.2.11.3.1) and
//! `build_data_pdu`, the ShareControlHeader + ShareDataHeader + body wrapper
//! every Data PDU the session sends goes through.

use crate::core::io::*;
use crate::protocol::nla::ntlm::to_utf16_le;
use crate::protocol::pdu::{
    ShareControlHeader, ShareDataHeader, PDUTYPE2_SUPPRESS_OUTPUT, PDUTYPE_DATAPDU,
};
use crate::protocol::sec::SEC_INFO_PKT;
use zeroize::Zeroizing;

pub(super) const PDUTYPE2_FRAME_ACKNOWLEDGE: u8 = 0x38;

/// A Share Control Header is six bytes: totalLength, pduType, pduSource
/// (MS-RDPBCGR 2.2.8.1.1.1.1).
const SHARE_CONTROL_HEADER_LEN: usize = 6;

/// The `totalLength` that marks a T.128 FlowPDU, which "MUST be ignored"
/// (2.2.8.1.1.1.1).
const FLOW_PDU_TOTAL_LENGTH: u16 = 0x8000;

/// The Share Control PDU at `offset` of the user data of one MCS Send Data
/// Indication on the I/O channel, and the offset of the next one.
///
/// One indication may carry several PDUs, each the length its
/// `totalLength` says (MS-RDPBCGR 2.2.8.1.1.1.1: "the total length of the
/// packet in bytes", header included), so the walk follows that field.
/// `None` at the end, and at a length the walk cannot follow, which ends
/// the indication there with a warning: one below the header's own six
/// bytes, one past what came, or 0x8000, a T.128 FlowPDU that the section
/// says MUST be ignored (at `debug`, since a server may send one). Fewer
/// than six bytes left are handed on whole, so the header parser reports
/// them as it always did. `recv_event` and login's two waits read through
/// it, so its lines say `[client]`.
pub(super) fn next_share_control_pdu(data: &[u8], offset: usize) -> Option<(&[u8], usize)> {
    let rest = data.get(offset..)?;
    if rest.is_empty() {
        return None;
    }
    if rest.len() < SHARE_CONTROL_HEADER_LEN {
        return Some((rest, data.len()));
    }
    let total_length = u16::from_le_bytes([rest[0], rest[1]]);
    if total_length == FLOW_PDU_TOTAL_LENGTH {
        log::debug!("[client] T.128 FlowPDU ignored (MS-RDPBCGR 2.2.8.1.1.1.1)");
        return None;
    }
    let total_length = usize::from(total_length);
    if total_length < SHARE_CONTROL_HEADER_LEN {
        log::warn!(
            "[client] Share Control PDU totalLength={total_length} is below its header; \
             the rest of the indication ({} bytes) ignored",
            rest.len()
        );
        return None;
    }
    if total_length > rest.len() {
        log::warn!(
            "[client] Share Control PDU totalLength={total_length} exceeds the {} bytes \
             that came; ignored",
            rest.len()
        );
        return None;
    }
    Some((&rest[..total_length], offset + total_length))
}

/// The suppress (AllowDisplayUpdates=0, no rectangle) and allow (=1 with a
/// `width` x `height` rectangle at (0, 0)) SuppressOutput PDUs that make the
/// server send a fresh keyframe (MS-RDPBCGR 2.2.11.3.1).
pub(super) fn build_force_refresh_pdus(
    share_id: u32,
    user_channel: u16,
    width: u16,
    height: u16,
) -> (Vec<u8>, Vec<u8>) {
    let suppress = build_data_pdu(
        share_id,
        user_channel,
        PDUTYPE2_SUPPRESS_OUTPUT,
        &[0x00, 0x00, 0x00, 0x00],
    );
    let allow = build_allow_display_updates(share_id, user_channel, width, height);
    (suppress, allow)
}

/// A SuppressOutput PDU with ALLOW_DISPLAY_UPDATES and a `width` x `height`
/// `desktopRect` at (0, 0) (MS-RDPBCGR 2.2.11.3.1): what the session sends
/// once activation is done, and the allow half of a keyframe request.
///
/// `desktopRect` is inclusive (2.2.11.1), so its right and bottom are the
/// last column and row, `width - 1` and `height - 1`. The size can come off
/// the wire, from a ResetGraphics, and MS-RDPEGFX 2.2.2.14 caps it at 32766
/// without setting a minimum, so it can be zero, for which no inclusive
/// rectangle exists. It then gets the smallest one, the pixel at the origin,
/// rather than a subtraction below zero that panics with overflow checks on
/// and asks for a 65536-wide desktop without them.
pub(super) fn build_allow_display_updates(
    share_id: u32,
    user_channel: u16,
    width: u16,
    height: u16,
) -> Vec<u8> {
    let mut body = Vec::with_capacity(12);
    body.push(0x01u8); // ALLOW_DISPLAY_UPDATES
    body.extend_from_slice(&[0u8; 3]);
    write_u16_le(&mut body, 0);
    write_u16_le(&mut body, 0);
    write_u16_le(&mut body, width.saturating_sub(1));
    write_u16_le(&mut body, height.saturating_sub(1));
    build_data_pdu(share_id, user_channel, PDUTYPE2_SUPPRESS_OUTPUT, &body)
}

/// Build a Data PDU: ShareControlHeader + ShareDataHeader + body.
pub(super) fn build_data_pdu(
    share_id: u32,
    user_channel: u16,
    pdu_type2: u8,
    body: &[u8],
) -> Vec<u8> {
    let sdh = ShareDataHeader::build(share_id, pdu_type2, body.len());
    let inner: Vec<u8> = [sdh, body.to_vec()].concat();
    let sch = ShareControlHeader::build(PDUTYPE_DATAPDU, user_channel, inner.len());
    [sch, inner].concat()
}

/// INFO_AUTOLOGON (MS-RDPBCGR 2.2.1.11.1.1): the server logs the user on
/// with the Client Info password instead of showing its logon screen.
const INFO_AUTOLOGON: u32 = 0x0008;

/// Bytes of the Client Info PDU that do not depend on the credential
/// strings: the TS_SECURITY_HEADER (MS-RDPBCGR 2.2.8.1.1.2.1, 4 bytes), the
/// fixed head of TS_INFO_PACKET (2.2.1.11.1.1: CodePage 4, flags 4 and the
/// five field lengths of 2 each, 18), the five null terminators written
/// below -- Domain, UserName, Password, AlternateShell and WorkingDir, the
/// last two empty (10) -- and the whole TS_EXTENDED_INFO_PACKET
/// (2.2.1.11.1.1.1: clientAddressFamily 2, cbClientAddress 2 with a 2-byte
/// empty clientAddress, cbClientDir 2 with a 2-byte empty clientDir,
/// clientTimeZone 172, clientSessionId 4, performanceFlags 4, so 190).
const CLIENT_INFO_FIXED_LEN: usize = 4 + 18 + 10 + 190;

/// A Client Info string length as its UINT16 field, saturating.
fn field_len(len: usize) -> u16 {
    u16::try_from(len).unwrap_or(u16::MAX)
}

// TS_INFO_PACKET flags (MS-RDPBCGR 2.2.1.11.1.1) this client sets.
const INFO_MOUSE: u32 = 0x0000_0001;
const INFO_DISABLECTRLALTDEL: u32 = 0x0000_0002;
const INFO_UNICODE: u32 = 0x0000_0010;
const INFO_MAXIMIZESHELL: u32 = 0x0000_0020;
/// The Save Session Info PDU at logon (2.2.10.1), for the frontend's
/// progress line (docs/design/2026-10-30-connect-progress.md); its names
/// are not read.
const INFO_LOGONNOTIFY: u32 = 0x0000_0040;
const INFO_ENABLEWINDOWSKEY: u32 = 0x0000_0100;
const INFO_MOUSE_HAS_WHEEL: u32 = 0x0002_0000;
/// Logon error notifications through the Save Session Info PDU (2.2.10.1),
/// the server's own words for a sign-in that failed.
const INFO_LOGONERRORS: u32 = 0x0001_0000;
/// "audio redirection ... MUST NOT take place" (2.2.1.11.1.1): set for a
/// login that asks for no audio, which also leaves `rdpsnd` out of the
/// channels it names and refuses the audio dynamic channels.
const INFO_NOAUDIOPLAYBACK: u32 = 0x0008_0000;
/// "Indicates that the client supports audio capture" (2.2.1.11.1.1), the
/// microphone of MS-RDPEAI: set for a login that takes a microphone
/// ([`LoginOptions::microphone`](crate::client::LoginOptions::microphone)),
/// since neither gnome-remote-desktop (`grd-session-rdp.c` makes its audio
/// input only for a client that sets it) nor Windows opens `AUDIO_INPUT`
/// without it (docs/design/2026-12-03-camera-microphone-and-usb.md).
const INFO_AUDIOCAPTURE: u32 = 0x0020_0000;
/// "Indicates that the remote session being established is a RemoteApp
/// session" in MS-RDPERP's words (2.2.1.11.1.1): set for a login that opens
/// one program ([`LoginOptions::program`](crate::client::LoginOptions::program)).
const INFO_RAIL: u32 = 0x0000_8000;

// TS_EXTENDED_INFO_PACKET performanceFlags (2.2.1.11.1.1.1) this client sets.
const PERF_DISABLE_WALLPAPER: u32 = 0x0000_0001;
const PERF_DISABLE_FULLWINDOWDRAG: u32 = 0x0000_0002;
const PERF_DISABLE_MENUANIMATIONS: u32 = 0x0000_0004;
const PERF_ENABLE_FONT_SMOOTHING: u32 = 0x0000_0080;
const PERF_ENABLE_DESKTOP_COMPOSITION: u32 = 0x0000_0100;

/// Build the ClientInfo PDU (includes 4-byte security header and extended info).
///
/// `password: None` sends an empty password and clears `INFO_AUTOLOGON`, so
/// the server prompts on its own logon screen instead of failing an automatic
/// logon with an empty credential. `audio` is the login's
/// [`LoginOptions::audio`](crate::client::LoginOptions::audio): without it the
/// flags say `INFO_NOAUDIOPLAYBACK`. `microphone` is the login's
/// [`LoginOptions::microphone`](crate::client::LoginOptions::microphone): with
/// it the flags say `INFO_AUDIOCAPTURE`. `program` is whether the login opens
/// one program in place of a desktop: `INFO_RAIL`.
///
/// The PDU carries the password in cleartext UTF-16LE, so it comes back in
/// `Zeroizing` and its buffer is sized up front rather than grown (SEC-18):
/// a `Vec` that reallocates while it is filled copies what it holds so far
/// into the new block and frees the old one untouched, which no wipe of the
/// finished value can reach. [`CLIENT_INFO_FIXED_LEN`] plus the three
/// encoded strings is exactly what is written below, so it never grows.
pub(super) fn build_client_info(
    domain: &str,
    user: &str,
    password: Option<&str>,
    audio: bool,
    microphone: bool,
    program: bool,
) -> Zeroizing<Vec<u8>> {
    let domain_utf16 = to_utf16_le(domain);
    let user_utf16 = to_utf16_le(user);
    let pass_utf16 = Zeroizing::new(to_utf16_le(password.unwrap_or("")));

    // grdp's flags, named by MS-RDPBCGR 2.2.1.11.1.1 (CH-51), less
    // INFO_FORCE_ENCRYPTED_CS_PDU (PROTO-003): it asks for client traffic
    // encrypted "when encryption is in force", Standard RDP Security's
    // (5.3), which never is under the Enhanced RDP Security this client
    // insists on (5.4: TLS, CredSSP or RDSTLS do all of it).
    let mut flags: u32 = INFO_MOUSE
        | INFO_DISABLECTRLALTDEL
        | INFO_AUTOLOGON
        | INFO_UNICODE
        | INFO_MAXIMIZESHELL
        | INFO_LOGONNOTIFY
        | INFO_ENABLEWINDOWSKEY
        | INFO_LOGONERRORS
        | INFO_MOUSE_HAS_WHEEL;
    if password.is_none() {
        flags &= !INFO_AUTOLOGON;
    }
    if !audio {
        flags |= INFO_NOAUDIOPLAYBACK;
    }
    if microphone {
        flags |= INFO_AUDIOCAPTURE;
    }
    if program {
        // MS-RDPERP 3.2.5.1.3. INFO_HIDEF_RAIL_SUPPORTED is left out: this
        // client does not ask for Enhanced RemoteApp (`protocol::rail`).
        flags |= INFO_RAIL;
    }

    let mut info = Zeroizing::new(Vec::with_capacity(
        CLIENT_INFO_FIXED_LEN + domain_utf16.len() + user_utf16.len() + pass_utf16.len(),
    ));

    // 4-byte security header: TS_SECURITY_HEADER (MS-RDPBCGR 2.2.8.1.1.2.1)
    write_u16_le(&mut info, SEC_INFO_PKT);
    write_u16_le(&mut info, 0x0000); // flagsHi

    // TS_INFO_PACKET
    write_u32_le(&mut info, 0); // CodePage
    write_u32_le(&mut info, flags);
    // MS-RDPBCGR 2.2.1.11.1.1: cbDomain, cbUserName and cbPassword are
    // UINT16. The three strings are the local credentials, never anything
    // off the wire, and the spec's own limits are far below this; a string
    // past 64 KiB has no length field to describe it, so the count saturates
    // rather than wrapping into a short one that would cut the credential
    // the server reads.
    write_u16_le(&mut info, field_len(domain_utf16.len())); // cbDomain (bytes, without null)
    write_u16_le(&mut info, field_len(user_utf16.len())); // cbUserName
    write_u16_le(&mut info, field_len(pass_utf16.len())); // cbPassword
    write_u16_le(&mut info, 0); // cbAlternateShell
    write_u16_le(&mut info, 0); // cbWorkingDir
                                // Fields include null terminators
    info.extend_from_slice(&domain_utf16);
    info.extend_from_slice(&[0, 0]);
    info.extend_from_slice(&user_utf16);
    info.extend_from_slice(&[0, 0]);
    info.extend_from_slice(&pass_utf16);
    info.extend_from_slice(&[0, 0]);
    info.extend_from_slice(&[0, 0]); // AlternateShell
    info.extend_from_slice(&[0, 0]); // WorkingDir

    // TS_EXTENDED_INFO_PACKET
    write_u16_le(&mut info, 2); // clientAddressFamily (AF_INET)
    write_u16_le(&mut info, 2); // cbClientAddress: empty string (just null terminator)
    info.extend_from_slice(&[0, 0]); // clientAddress: null
    write_u16_le(&mut info, 2); // cbClientDir (empty string, just null)
    info.extend_from_slice(&[0, 0]);
    info.extend_from_slice(&[0u8; 172]); // clientTimeZone
    write_u32_le(&mut info, 0); // clientSessionId
                                // performanceFlags (2.2.1.11.1.1.1), grdp's 0x187.
    write_u32_le(
        &mut info,
        PERF_DISABLE_WALLPAPER
            | PERF_DISABLE_FULLWINDOWDRAG
            | PERF_DISABLE_MENUANIMATIONS
            | PERF_ENABLE_FONT_SMOOTHING
            | PERF_ENABLE_DESKTOP_COMPOSITION,
    );

    debug_assert_eq!(
        info.len(),
        info.capacity(),
        "the Client Info PDU outgrew the capacity reserved for it"
    );
    info
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::tests::{u16s, USER_CHANNEL};
    use crate::protocol::pdu::PDUTYPE2_INPUT;
    use proptest::prelude::*;

    /// Two Data PDUs back to back are walked as two; the walk ends at the
    /// data's end, and a header's own six bytes are the least it follows.
    #[test]
    fn the_walk_follows_total_length_from_one_pdu_to_the_next() {
        let a = build_data_pdu(1, USER_CHANNEL, PDUTYPE2_INPUT, &[1, 2, 3]);
        let b = build_data_pdu(1, USER_CHANNEL, PDUTYPE2_INPUT, &[4]);
        let data = [a.clone(), b.clone()].concat();
        let (first, next) = next_share_control_pdu(&data, 0).unwrap();
        assert_eq!(first, &a[..]);
        assert_eq!(next, a.len());
        let (second, next) = next_share_control_pdu(&data, next).unwrap();
        assert_eq!(second, &b[..]);
        assert_eq!(next, data.len());
        assert!(next_share_control_pdu(&data, next).is_none());
        assert!(next_share_control_pdu(&data, data.len() + 1).is_none());
        // Fewer than six bytes are handed on whole for the header parser to refuse.
        assert_eq!(next_share_control_pdu(&data[..3], 0), Some((&data[..3], 3)));
    }

    /// A `totalLength` below six, past the data, or 0x8000 (a FlowPDU)
    /// ends the walk, whatever follows (MS-RDPBCGR 2.2.8.1.1.1.1).
    #[test]
    fn the_walk_ends_at_a_total_length_it_cannot_follow() {
        let a = build_data_pdu(1, USER_CHANNEL, PDUTYPE2_INPUT, &[1, 2, 3]);
        for bad in [0u16, 1, 5, 0x8000, (2 * a.len() + 1) as u16, u16::MAX] {
            let mut data = a.clone();
            data[..2].copy_from_slice(&bad.to_le_bytes());
            data.extend_from_slice(&a);
            assert!(
                next_share_control_pdu(&data, 0).is_none(),
                "totalLength {bad:#06x}"
            );
        }
    }

    proptest! {
        /// The walk never panics and never hands out bytes it was not given.
        #[test]
        fn the_walk_stays_within_its_data(data in proptest::collection::vec(any::<u8>(), 0..64), offset in 0usize..70) {
            let mut at = offset;
            let mut steps = 0;
            while let Some((pdu, next)) = next_share_control_pdu(&data, at) {
                prop_assert!(at <= data.len());
                prop_assert!(next <= data.len());
                prop_assert!(next > at);
                prop_assert_eq!(pdu, &data[at..next.min(at + pdu.len())]);
                at = next;
                steps += 1;
                prop_assert!(steps <= data.len());
            }
        }
    }

    /// The flags were grdp's 0x0002_413B until PROTO-003 dropped
    /// INFO_FORCE_ENCRYPTED_CS_PDU (0x4000), which only Standard RDP
    /// Security's encryption gives a meaning (MS-RDPBCGR 2.2.1.11.1.1, 5.4).
    #[test]
    fn client_info_carries_the_credentials_as_null_terminated_utf16() {
        let info = build_client_info("D", "user", Some("pw"), true, false, false);
        assert_eq!(&info[..4], &[0x40, 0x00, 0x00, 0x00], "SEC_INFO_PKT");
        assert_eq!(&info[4..8], &[0, 0, 0, 0], "CodePage");
        // MOUSE, DISABLECTRLALTDEL, AUTOLOGON, UNICODE, MAXIMIZESHELL,
        // LOGONNOTIFY, ENABLEWINDOWSKEY, LOGONERRORS, MOUSE_HAS_WHEEL.
        assert_eq!(&info[8..12], &0x0003_017Bu32.to_le_bytes(), "flags");
        assert_eq!(&info[12..22], &u16s(&[2, 8, 4, 0, 0]), "cb fields");
        let strings = &info[22..];
        assert_eq!(&strings[..4], &[b'D', 0, 0, 0]);
        assert_eq!(&strings[4..14], b"u\0s\0e\0r\0\0\0");
        assert_eq!(&strings[14..20], b"p\0w\0\0\0");
        assert_eq!(
            &strings[20..24],
            &[0, 0, 0, 0],
            "AlternateShell, WorkingDir"
        );
        let extended = &strings[24..];
        assert_eq!(&extended[..2], &2u16.to_le_bytes(), "AF_INET");
        assert_eq!(&extended[2..6], &[2, 0, 0, 0], "cbClientAddress + address");
        assert_eq!(&extended[6..10], &[2, 0, 0, 0], "cbClientDir + dir");
        assert_eq!(extended[10..182], [0u8; 172], "clientTimeZone");
        assert_eq!(&extended[182..186], &[0, 0, 0, 0], "clientSessionId");
        assert_eq!(
            &extended[186..],
            &0x0000_0187u32.to_le_bytes(),
            "performanceFlags"
        );
        assert_eq!(info.len(), 4 + 18 + 24 + 190);
    }

    #[test]
    fn client_info_uses_sec_info_pkt_constant() {
        let info = build_client_info("", "u", Some("p"), true, false, false);
        assert_eq!(
            &info[..2],
            &crate::protocol::sec::SEC_INFO_PKT.to_le_bytes()
        );
    }

    #[test]
    fn client_info_with_empty_credentials_has_only_terminators() {
        let info = build_client_info("", "", Some(""), true, false, false);
        assert_eq!(&info[12..18], &[0u8; 6]);
        assert_eq!(&info[22..32], &[0u8; 10]);
        assert_eq!(info.len(), 4 + 18 + 10 + 190);
    }

    #[test]
    fn client_info_without_a_password_drops_autologon() {
        // SEC-01: no credential, and no INFO_AUTOLOGON that would make the
        // server try an empty one; the rest of the PDU is unchanged.
        let info = build_client_info("D", "user", None, true, false, false);
        let with = build_client_info("D", "user", Some(""), true, false, false);
        assert_eq!(&info[8..12], &0x0003_0173u32.to_le_bytes(), "flags");
        assert_eq!(&with[8..12], &0x0003_017Bu32.to_le_bytes(), "flags");
        assert_eq!(&info[16..18], &[0, 0], "cbPassword");
        assert_eq!(info[..8], with[..8]);
        assert_eq!(info[12..], with[12..]);
    }

    /// SEC-18: the buffer is reserved at its exact final size, so it
    /// never reallocates with the password in it and never abandons a
    /// partial copy of it on the free list. `capacity == len` is what
    /// shows no growth happened -- a `Vec` that grows doubles past the
    /// size that was asked for. The last two cases are the ones where a
    /// byte count and a UTF-16 count differ.
    #[test]
    fn client_info_never_outgrows_its_reserved_capacity() {
        for (domain, user, password) in [
            ("D", "user", Some("pw")),
            ("", "", Some("")),
            ("D", "user", None),
            ("dömän", "üser", Some("påsswörd")),
            ("", "u", Some("clef 𝄞")),
        ] {
            let info = build_client_info(domain, user, password, true, false, false);
            assert_eq!(
                info.len(),
                info.capacity(),
                "reallocated while building {domain}/{user}"
            );
        }
    }

    /// SEC-18: the finished PDU wipes itself when it is dropped, which
    /// the heap scan in `tests/client_info_zeroize_heap.rs` cannot see
    /// (its window closes while the buffer is still alive).
    #[test]
    fn client_info_wipes_itself_when_dropped() {
        fn assert_zeroize_on_drop<T: zeroize::ZeroizeOnDrop>(_: &T) {}
        assert_zeroize_on_drop(&build_client_info(
            "D",
            "user",
            Some("pw"),
            true,
            false,
            false,
        ));
    }

    /// PROTO-003 (CH-51): INFO_NOAUDIOPLAYBACK says audio redirection "MUST
    /// NOT take place" (MS-RDPBCGR 2.2.1.11.1.1), so it goes with a login
    /// that asks for no audio and with no other; INFO_FORCE_ENCRYPTED_CS_PDU
    /// goes with neither. Nothing else in the PDU depends on the choice.
    #[test]
    fn client_info_says_no_audio_playback_exactly_when_the_login_wants_no_audio() {
        let with_audio = build_client_info("D", "user", Some("pw"), true, false, false);
        let without = build_client_info("D", "user", Some("pw"), false, false, false);
        let flags = |info: &[u8]| u32::from_le_bytes([info[8], info[9], info[10], info[11]]);
        assert_eq!(flags(&with_audio) & 0x0008_0000, 0, "audio on");
        assert_eq!(flags(&without) & 0x0008_0000, 0x0008_0000, "audio off");
        assert_eq!(flags(&without), 0x000B_017B);
        for info in [&with_audio, &without] {
            assert_eq!(flags(info) & 0x4000, 0, "no INFO_FORCE_ENCRYPTED_CS_PDU");
        }
        assert_eq!(with_audio[..8], without[..8]);
        assert_eq!(with_audio[12..], without[12..]);
    }

    /// A login that opens one program says INFO_RAIL (0x00008000, MS-RDPERP
    /// 3.2.5.1.3) and never INFO_HIDEF_RAIL_SUPPORTED (0x02000000), Enhanced
    /// RemoteApp's; nothing else in the PDU depends on the choice.
    #[test]
    fn a_program_is_the_rail_flag() {
        let with = build_client_info("D", "user", Some("pw"), true, false, true);
        let without = build_client_info("D", "user", Some("pw"), true, false, false);
        let flags = |info: &[u8]| u32::from_le_bytes([info[8], info[9], info[10], info[11]]);
        assert_eq!(flags(&with), flags(&without) | 0x0000_8000);
        assert_eq!(flags(&with) & 0x0200_0000, 0);
        assert_eq!(with[..8], without[..8]);
        assert_eq!(with[12..], without[12..]);
    }

    /// A login that takes a microphone says INFO_AUDIOCAPTURE (0x00200000,
    /// MS-RDPBCGR 2.2.1.11.1.1), without which neither gnome-remote-desktop
    /// nor Windows opens MS-RDPEAI's channel; one that does not, does not.
    /// Nothing else in the PDU depends on the choice.
    #[test]
    fn client_info_says_audio_capture_exactly_when_the_login_takes_a_microphone() {
        let with = build_client_info("D", "user", Some("pw"), true, true, false);
        let without = build_client_info("D", "user", Some("pw"), true, false, false);
        let flags = |info: &[u8]| u32::from_le_bytes([info[8], info[9], info[10], info[11]]);
        assert_eq!(flags(&with) & 0x0020_0000, 0x0020_0000, "microphone on");
        assert_eq!(flags(&without) & 0x0020_0000, 0, "microphone off");
        assert_eq!(flags(&with), flags(&without) | 0x0020_0000);
        assert_eq!(with[..8], without[..8]);
        assert_eq!(with[12..], without[12..]);
    }

    #[test]
    fn data_pdu_is_control_header_data_header_body() {
        let pdu = build_data_pdu(0x0001_0001, USER_CHANNEL, PDUTYPE2_INPUT, &[9, 9, 9]);
        assert_eq!(pdu.len(), 6 + 12 + 3);
        let mut pos = 0;
        let sch = ShareControlHeader::parse(&pdu, &mut pos).unwrap();
        assert_eq!(sch.total_length, 21);
        assert_eq!(sch.pdu_type, PDUTYPE_DATAPDU);
        assert_eq!(sch.pdu_source, USER_CHANNEL);
        let sdh = ShareDataHeader::parse(&pdu, &mut pos).unwrap();
        assert_eq!(sdh.share_id, 0x0001_0001);
        assert_eq!(sdh.pdu_type2, PDUTYPE2_INPUT);
        assert_eq!(sdh.uncompressed_length, 7);
        assert_eq!(&pdu[pos..], &[9, 9, 9]);
    }
}
