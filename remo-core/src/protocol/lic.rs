//! The server side of the licensing phase (MS-RDPELE).
//!
//! Only the server's verdict is read. The client half of the exchange —
//! Client New License Request (MS-RDPELE 2.2.2.2), Client Platform Challenge
//! Response (2.2.2.5) and the license-key crypto behind them — is not
//! implemented, so a server that really wants a Per-Device CAL, sending
//! SERVER_LICENSE_REQUEST or SERVER_PLATFORM_CHALLENGE, ends the login with
//! an error saying so rather than leave it waiting for a Demand Active that
//! never comes. Exactly two paths need no client message and are the ones
//! this covers: a server in Per-Session mode answering STATUS_VALID_CLIENT,
//! and one reporting an error alert with ST_NO_TRANSITION, which changes no
//! state of its own and sends the Demand Active anyway. Every other error alert asks for a client message or ends
//! the protocol, so it ends the login with an error instead of that stall.

use crate::error::RdpError;

const LICENSE_REQUEST: u8 = 0x01;
const PLATFORM_CHALLENGE: u8 = 0x02;
const ERROR_ALERT: u8 = 0xFF;
const NEW_LICENSE: u8 = 0x03;
const UPGRADE_LICENSE: u8 = 0x04;

/// `ERROR_CODE` STATUS_VALID_CLIENT in a Licensing Error Message
/// (MS-RDPBCGR 2.2.1.12.1.3): the server is saying no licence is needed and
/// the connection sequence continues. It arrives as an *error* PDU, which is
/// why the licensing phase treats this one code as success.
pub const STATUS_VALID_CLIENT: u32 = 0x00000007;

// LICENSE_ERROR_MESSAGE.dwStateTransition: the values are listed in
// MS-RDPBCGR 2.2.1.12.1.3 and what they mean in MS-RDPELE 3.1.5.3. Only
// ST_NO_TRANSITION leaves the server able to carry on by itself.
const ST_TOTAL_ABORT: u32 = 0x00000001;
const ST_NO_TRANSITION: u32 = 0x00000002;
const ST_RESET_PHASE_TO_START: u32 = 0x00000003;
const ST_RESEND_LAST_MESSAGE: u32 = 0x00000004;

/// The little-endian `u32` at `offset`, or `None` when the PDU stops short.
fn u32_le_at(data: &[u8], offset: usize) -> Option<u32> {
    let bytes: [u8; 4] = data.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

/// Parses one licensing PDU and reports whether licensing is over.
///
/// `Ok(true)` means the server ended the phase (a LICENSE_ERROR_MESSAGE,
/// MS-RDPELE 2.2.2.8, with STATUS_VALID_CLIENT, or a license the client does
/// not store) and `Ok(false)` that the caller should keep reading: a message
/// type this crate does not know, an error alert the phase survives, or a
/// frame too short to say anything at all, which is warned about instead.
///
/// `Err` means the licensing phase has nowhere left to go, so no Demand
/// Active follows and waiting for one would hang the login: the server
/// rejected this client, or it asked for a client licensing message this
/// crate never sends, or its alert was too truncated to tell which. The error
/// names both fields the verdict rests on.
pub fn parse_license_pdu(data: &[u8]) -> Result<bool, RdpError> {
    if data.len() < 2 {
        log::warn!(
            "[lic] ignoring a licensing PDU of {} bytes, too short for its message type",
            data.len()
        );
        return Ok(false);
    }
    // Licensing Preamble (MS-RDPBCGR 2.2.1.12.1.1): bVersion's low nibble is
    // PREAMBLE_VERSION_2_0 or _3_0, and wMsgSize counts the whole PDU. Read,
    // not trusted: the verdict rests on the message itself.
    let version = data[1] & 0x0F;
    if version != 0x02 && version != 0x03 {
        log::warn!(
            "[lic] preamble bVersion 0x{version:02x} is neither PREAMBLE_VERSION_2_0 nor 3_0"
        );
    }
    if let Some(size) = data
        .get(2..4)
        .map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])))
    {
        if size != data.len() {
            log::warn!(
                "[lic] preamble wMsgSize {size} but the PDU holds {} bytes",
                data.len()
            );
        }
    }
    match data[0] {
        ERROR_ALERT => parse_error_alert(data),
        // The encrypted license blob is not stored: nothing here can use it,
        // and the server treats the client as licensed either way.
        NEW_LICENSE | UPGRADE_LICENSE => Ok(true),
        // Both wait on a client message (MS-RDPELE 2.2.2.2, 2.2.2.5) this
        // crate never sends, so no Demand Active follows (CL-14).
        msg_type @ (LICENSE_REQUEST | PLATFORM_CHALLENGE) => Err(RdpError::Protocol(format!(
            "licensing: the server requires a client licence (message type 0x{msg_type:02x}), and MS-RDPELE's client half is not implemented"
        ))),
        _ => Ok(false),
    }
}

/// Reads a LICENSE_ERROR_MESSAGE (MS-RDPELE 2.2.2.8, laid out in MS-RDPBCGR
/// 2.2.1.12.1.3). In front of it sits the Licensing Preamble bMsgType, flags,
/// wMsgSize (MS-RDPBCGR 2.2.1.12.1.1), so dwErrorCode starts at offset 4 and
/// dwStateTransition at offset 8.
fn parse_error_alert(data: &[u8]) -> Result<bool, RdpError> {
    let Some(code) = u32_le_at(data, 4) else {
        // Nothing here says anything went wrong yet, so this is a malformed
        // PDU the login can ignore: warn and read on.
        log::warn!(
            "[lic] ignoring an ERROR_ALERT of {} bytes, too short for dwErrorCode",
            data.len()
        );
        return Ok(false);
    };
    if code == STATUS_VALID_CLIENT {
        return Ok(true);
    }
    // dwStateTransition, not dwErrorCode, says whether the login can go on.
    match u32_le_at(data, 8) {
        // The server reports a problem but changes no state of its own
        // (MS-RDPELE 3.1.5.3) and goes on to the Demand Active, as one
        // reporting ERR_NO_LICENSE_SERVER does; killing the login here would
        // break a session that works.
        Some(transition @ ST_NO_TRANSITION) => {
            log::warn!(
                "[lic] server error alert dwErrorCode=0x{code:08x} dwStateTransition=0x{transition:08x}, licensing continues"
            );
            Ok(false)
        }
        // ST_RESET_PHASE_TO_START sends the client back to "CLIENT LICENSING
        // AWAIT" and ST_RESEND_LAST_MESSAGE asks it to send its last message
        // again (MS-RDPELE 3.1.5.3). Both then wait on a client licensing
        // message, and this crate sends none, so the server would wait for
        // ever: report it rather than hang in the Demand Active wait.
        Some(transition @ (ST_RESET_PHASE_TO_START | ST_RESEND_LAST_MESSAGE)) => {
            Err(RdpError::Protocol(format!(
                "licensing failed: dwErrorCode=0x{code:08x} dwStateTransition=0x{transition:08x}, the server asks for a client licensing message this client never sends"
            )))
        }
        // ST_TOTAL_ABORT, or a transition no spec section names: the phase
        // cannot go on, so fail rather than wait for a Demand Active.
        Some(transition) => {
            if transition != ST_TOTAL_ABORT {
                log::warn!(
                    "[lic] dwStateTransition=0x{transition:08x} is not one of MS-RDPELE 3.1.5.3, treating it as ST_TOTAL_ABORT"
                );
            }
            Err(RdpError::Protocol(format!(
                "licensing failed: dwErrorCode=0x{code:08x} dwStateTransition=0x{transition:08x}"
            )))
        }
        // Unlike the case above, the server has already said something went
        // wrong; with the field that decides the verdict missing there is no
        // reason to believe a Demand Active is coming, so the login stops
        // instead of waiting for one.
        None => Err(RdpError::Protocol(format!(
            "licensing failed: dwErrorCode=0x{code:08x}, dwStateTransition absent"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// A LICENSE_ERROR_MESSAGE (MS-RDPELE 2.2.2.8): the preamble bMsgType,
    /// flags, wMsgSize, then dwErrorCode, dwStateTransition and an empty
    /// bbErrorInfo.
    fn error_alert(error_code: u32, state_transition: u32) -> Vec<u8> {
        let mut pdu = vec![ERROR_ALERT, 0x03, 0x10, 0x00];
        pdu.extend_from_slice(&error_code.to_le_bytes());
        pdu.extend_from_slice(&state_transition.to_le_bytes());
        pdu.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
        pdu
    }

    fn warnings() -> Vec<String> {
        crate::test_log::records()
            .into_iter()
            .filter(|(level, _)| *level == log::Level::Warn)
            .map(|(_, message)| message)
            .collect()
    }

    #[test]
    fn a_pdu_shorter_than_two_bytes_is_warned_and_skipped() {
        crate::test_log::install();
        assert!(!parse_license_pdu(&[]).unwrap());
        assert!(!parse_license_pdu(&[ERROR_ALERT]).unwrap());
        assert_eq!(
            warnings(),
            [
                "[lic] ignoring a licensing PDU of 0 bytes, too short for its message type",
                "[lic] ignoring a licensing PDU of 1 bytes, too short for its message type",
            ]
        );
    }

    /// CL-54 (inventory 2026-10-17): the Licensing Preamble's bVersion and
    /// wMsgSize (MS-RDPBCGR 2.2.1.12.1.1) are checked, and a PDU that
    /// disagrees with them is warned about and read on.
    #[test]
    fn a_preamble_that_disagrees_with_its_pdu_is_warned_about() {
        crate::test_log::install();
        let mut pdu = error_alert(STATUS_VALID_CLIENT, ST_NO_TRANSITION);
        assert!(parse_license_pdu(&pdu).unwrap());
        assert!(warnings().is_empty(), "{:?}", warnings());
        pdu[2] = 0x20;
        pdu[1] = 0x01;
        assert!(parse_license_pdu(&pdu).unwrap());
        assert_eq!(
            warnings(),
            [
                "[lic] preamble bVersion 0x01 is neither PREAMBLE_VERSION_2_0 nor 3_0",
                "[lic] preamble wMsgSize 32 but the PDU holds 16 bytes",
            ]
        );
    }

    #[test]
    fn error_alert_with_status_valid_client_ends_licensing() {
        assert!(parse_license_pdu(&error_alert(STATUS_VALID_CLIENT, ST_NO_TRANSITION)).unwrap());
    }

    #[test]
    fn error_alert_with_total_abort_is_an_error_naming_both_fields() {
        let err = parse_license_pdu(&error_alert(0x0000_0006, ST_TOTAL_ABORT)).unwrap_err();
        assert_eq!(
            err.to_string(),
            "Protocol error: licensing failed: dwErrorCode=0x00000006 dwStateTransition=0x00000001"
        );
    }

    #[test]
    fn error_alert_with_no_transition_keeps_licensing_going() {
        // ERR_NO_LICENSE_SERVER with ST_NO_TRANSITION: the server reports a
        // problem but does not end the phase, so the login goes on to the
        // Demand Active as it did before SEC-14.
        crate::test_log::install();
        let pdu = [
            0xFF, 0x03, 0x10, 0x00, 0x06, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x04, 0x00,
            0x00, 0x00,
        ];
        assert!(!parse_license_pdu(&pdu).unwrap());
        assert_eq!(
            warnings(),
            ["[lic] server error alert dwErrorCode=0x00000006 dwStateTransition=0x00000002, licensing continues"]
        );
    }

    #[test]
    fn error_alert_with_reset_or_resend_is_an_error() {
        // ST_RESET_PHASE_TO_START puts the client back in "CLIENT LICENSING
        // AWAIT" and ST_RESEND_LAST_MESSAGE asks it to resend its last
        // licensing message (MS-RDPELE 3.1.5.3). Both wait on a client
        // licensing message, and this crate sends none, so the login would
        // wait for a Demand Active that never comes.
        for (transition, text) in [
            (ST_RESET_PHASE_TO_START, "0x00000003"),
            (ST_RESEND_LAST_MESSAGE, "0x00000004"),
        ] {
            let err = parse_license_pdu(&error_alert(0x0000_0006, transition)).unwrap_err();
            assert_eq!(
                err.to_string(),
                format!(
                    "Protocol error: licensing failed: dwErrorCode=0x00000006 dwStateTransition={text}, the server asks for a client licensing message this client never sends"
                )
            );
        }
    }

    #[test]
    fn lic_error_alert_with_non_valid_client_code_is_error() {
        // The acceptance test SEC-14 names (docs/audit/inventory.md)
        // feeds `FF 03 10 00 06 00 00 00 02 00 00 00` and wants an `Err`
        // whose text carries dwErrorCode rather than bMsgType. Those bytes
        // carry dwStateTransition=ST_NO_TRANSITION, which MS-RDPELE 3.1.5.3
        // defines as the server not changing state — it sends the Demand
        // Active next — so that one input stays a warning (see
        // `error_alert_with_no_transition_keeps_licensing_going`) and the
        // acceptance check runs over every transition that does strand the
        // client. That is the single deviation from the audit's wording.
        for transition in [
            ST_TOTAL_ABORT,
            ST_RESET_PHASE_TO_START,
            ST_RESEND_LAST_MESSAGE,
            0x0000_0009,
        ] {
            let err = parse_license_pdu(&error_alert(0x0000_0006, transition)).unwrap_err();
            assert!(
                err.to_string().contains("dwErrorCode=0x00000006"),
                "dwErrorCode missing from {err}"
            );
        }
        crate::test_log::install();
        let audit_bytes = [
            0xFF, 0x03, 0x10, 0x00, 0x06, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x04, 0x00,
            0x00, 0x00,
        ];
        assert!(!parse_license_pdu(&audit_bytes).unwrap());
        assert_eq!(
            warnings(),
            ["[lic] server error alert dwErrorCode=0x00000006 dwStateTransition=0x00000002, licensing continues"]
        );
    }

    #[test]
    fn error_alert_with_an_unknown_transition_is_an_error() {
        // Nothing says the phase survives a transition we cannot name, so the
        // login stops rather than waiting for a Demand Active that may never
        // come.
        crate::test_log::install();
        let err = parse_license_pdu(&error_alert(0x0000_0006, 0x0000_0009)).unwrap_err();
        assert_eq!(
            err.to_string(),
            "Protocol error: licensing failed: dwErrorCode=0x00000006 dwStateTransition=0x00000009"
        );
        assert_eq!(
            warnings(),
            ["[lic] dwStateTransition=0x00000009 is not one of MS-RDPELE 3.1.5.3, treating it as ST_TOTAL_ABORT"]
        );
    }

    #[test]
    fn error_alert_too_short_for_the_state_transition_is_an_error() {
        let err = parse_license_pdu(&[ERROR_ALERT, 0x03, 0x10, 0x00, 0x06, 0x00, 0x00, 0x00])
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "Protocol error: licensing failed: dwErrorCode=0x00000006, dwStateTransition absent"
        );
    }

    #[test]
    fn error_alert_too_short_for_an_error_code_is_warned_and_skipped() {
        crate::test_log::install();
        assert!(!parse_license_pdu(&[ERROR_ALERT, 0x03, 0x10, 0x00, 0x07, 0x00, 0x00]).unwrap());
        assert_eq!(
            warnings(),
            [
                "[lic] preamble wMsgSize 16 but the PDU holds 7 bytes",
                "[lic] ignoring an ERROR_ALERT of 7 bytes, too short for dwErrorCode",
            ]
        );
    }

    #[test]
    fn new_and_upgrade_license_end_licensing() {
        assert!(parse_license_pdu(&[NEW_LICENSE, 0x03]).unwrap());
        assert!(parse_license_pdu(&[UPGRADE_LICENSE, 0x03]).unwrap());
    }

    /// CL-14 (inventory 2026-10-17): LICENSE_REQUEST (0x01) and
    /// PLATFORM_CHALLENGE (0x02) wait on a client message this crate never
    /// sends, so they end the login with an error naming why, where they
    /// used to keep it reading until the connect timeout. This test pinned
    /// that stall.
    #[test]
    fn a_server_asking_for_a_client_licence_ends_the_login() {
        for msg_type in [LICENSE_REQUEST, PLATFORM_CHALLENGE] {
            match parse_license_pdu(&[msg_type, 0x03, 0x04, 0x00]) {
                Err(RdpError::Protocol(m)) => assert!(m.contains("MS-RDPELE"), "{m}"),
                other => panic!("0x{msg_type:02x}: {other:?}"),
            }
        }
        assert!(!parse_license_pdu(&[0x00, 0x00]).unwrap());
    }

    proptest! {
        #[test]
        fn parse_never_panics(data in proptest::collection::vec(any::<u8>(), 0..64)) {
            let _ = parse_license_pdu(&data);
        }

        #[test]
        fn only_a_rejected_client_is_an_error(
            msg_type in any::<u8>(),
            tail in proptest::collection::vec(any::<u8>(), 1..32),
        ) {
            let mut data = vec![msg_type];
            data.extend_from_slice(&tail);
            let result = parse_license_pdu(&data);
            match msg_type {
                NEW_LICENSE | UPGRADE_LICENSE => prop_assert!(result.unwrap()),
                ERROR_ALERT => {
                    let code = u32_le_at(&data, 4);
                    let transition = u32_le_at(&data, 8);
                    // Only a code the server did not mark valid, paired with
                    // a transition other than ST_NO_TRANSITION, leaves the
                    // phase with no way forward.
                    let stuck = matches!(code, Some(c) if c != STATUS_VALID_CLIENT)
                        && !matches!(transition, Some(ST_NO_TRANSITION));
                    match result {
                        Ok(true) => prop_assert_eq!(code, Some(STATUS_VALID_CLIENT)),
                        Ok(false) => prop_assert!(!stuck),
                        Err(RdpError::Protocol(_)) => prop_assert!(stuck),
                        Err(e) => prop_assert!(false, "unexpected {:?}", e),
                    }
                }
                LICENSE_REQUEST | PLATFORM_CHALLENGE => {
                    prop_assert!(matches!(result, Err(RdpError::Protocol(_))));
                }
                _ => prop_assert!(!result.unwrap()),
            }
        }
    }
}
