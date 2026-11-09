//! Display control (MS-RDPEDISP) as a server drives it: the DISPLAYCONTROL
//! PDUs on the dynamic channel a ready session has open, through
//! `RdpSession::recv_event`, and after each the session's own request of a
//! desktop size, which builds a layout against whatever caps the server
//! gave (2.2.2.2: a layout held to MaxNumMonitors and the area factors);
//! the handler and its parser are the crate's own (TEST-003's rdpedisp row;
//! D-9 in docs/audit/2026-10-30-full-review/).
//!
//! The input is a sequence of PDUs, each behind a little-endian u16 length
//! (the last taking whatever is left), each sent as one DYNVC_DATA on the
//! display control channel the target opened first.

use crate::session_support::{chunks, push, ready_session, settle};
use remo_core::testing::{block_on, display_control_data, display_control_open};
use remo_core::DisplayControl;

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    let (mut rdp, inbox) = ready_session();
    push(&inbox, &display_control_open());
    if !settle(&mut rdp) {
        return;
    }
    for pdu in chunks(data) {
        push(&inbox, &display_control_data(pdu));
        if !settle(&mut rdp) {
            return;
        }
        if matches!(rdp.display_control(), DisplayControl::Ready(_)) {
            // Refused or sent, both are answers; the layout is built from
            // the caps the input gave.
            let _ = block_on(rdp.request_desktop_size(1280, 800, None));
        }
    }
}
