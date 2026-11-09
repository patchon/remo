//! A ready session reading the server's bytes as they come: the TPKT,
//! X.224 and MCS readers, the share-control walk of the I/O channel (Save
//! Session Info, Status Info, Set Error Info, Deactivate All and a new
//! Demand Active, a Server Redirection PDU), the fast-path headers, and
//! every static and dynamic channel behind them, with the state each leaves
//! for the next (TEST-003's `recv_event` sequence target; D-9 in
//! docs/audit/2026-10-30-full-review/).
//!
//! The input is the server's stream after the login, unframed: the fuzzer
//! owns every header. The seeds are the scripted server's own frames (the
//! graphics and display control channels opening, a deactivation and
//! reactivation, a redirection, fast-path updates, the audio formats), which
//! is where its mutations start from.

use crate::session_support::{push, ready_session, settle};

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    let (mut rdp, inbox) = ready_session();
    push(&inbox, data);
    // Every outcome is expected, the session's ending included: the target
    // asserts only that it returns without panicking.
    let _ = settle(&mut rdp);
}
