//! The RDSTLS sign-in of a redirected login (MS-RDPBCGR 5.4.5.3): the
//! server's Capabilities PDU (2.2.17.1) and its Authentication Response
//! (2.2.17.3), read by `RdpSession::login` after a Connection Confirm that
//! selects PROTOCOL_RDSTLS, which the target prepends, with the credentials
//! a redirect hands over (TEST-003's RDSTLS row; D-9 in
//! docs/audit/2026-10-30-full-review/). What follows an accepted sign-in is
//! the MCS login the `login` target covers. A read past the input is the
//! peer hanging up, not a wait.

use remo_core::protocol::x224::PROTOCOL_RDSTLS;
use remo_core::testing::{block_on, connection_confirm, options, Scripted};
use remo_core::{RdpSession, RdstlsCredentials};

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    let mut inbox = connection_confirm(Some(PROTOCOL_RDSTLS));
    inbox.extend_from_slice(data);
    let transport = Scripted::new(&inbox).hung_up();
    let mut o = options();
    o.rdstls = Some(RdstlsCredentials::new(
        vec![0x11; 16],
        "alice".to_string(),
        b"one-time".to_vec(),
    ));
    // Every outcome is expected: the target asserts only that the login
    // returns, and returns without panicking, whatever the server sent.
    let _ = block_on(RdpSession::login(transport, &o));
}
