//! The MCS Connect Response (T.125 11.2, BER) and the GCC Conference Create
//! Response with the server data blocks inside it (T.124, PER; MS-RDPBCGR
//! 2.2.1.4: core, security, network, message channel and multitransport
//! data): `McsClient::recv_connect_response` over the scripted transport,
//! through the TPKT and X.224 Data readers in front of it (TEST-003's
//! `fuzz_ber`, its GCC half; D-9 in docs/audit/2026-10-30-full-review/).

use remo_core::protocol::t125::mcs::McsClient;
use remo_core::protocol::tpkt::Tpkt;
use remo_core::protocol::x224::X224;
use remo_core::testing::{block_on, Scripted};

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    let mut mcs = McsClient::new(X224::new(Tpkt::new(Scripted::new(data).hung_up())));
    // Every outcome is expected: the target asserts only that the read
    // returns, and returns without panicking, whatever the server sent.
    let _ = block_on(mcs.recv_connect_response());
}
