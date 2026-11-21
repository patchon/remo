//! The X.224 Connection Confirm and the RDP_NEG_RSP or RDP_NEG_FAILURE in
//! it (MS-RDPBCGR 2.2.1.2): `X224::recv_confirm` over the scripted
//! transport, which reads the TPKT header (RFC 1006) and the X.224 header
//! (X.224 13.4) in front of it, so one input covers the three readers of
//! the first bytes a server sends. A read past the input is the peer hanging
//! up, not a wait (TEST-003's `fuzz_x224_confirm`; D-9 in
//! docs/audit/2026-10-30-full-review/).

use remo_core::protocol::tpkt::Tpkt;
use remo_core::protocol::x224::X224;
use remo_core::testing::{block_on, Scripted};

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    let mut x224 = X224::new(Tpkt::new(Scripted::new(data).hung_up()));
    // Every outcome is expected: the target asserts only that the read
    // returns, and returns without panicking, whatever the server sent.
    let _ = block_on(x224.recv_confirm());
}
