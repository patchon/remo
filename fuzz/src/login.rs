//! The whole login after the X.224 Connection Confirm, over the scripted
//! transport: the input is the server's byte stream from the MCS Connect
//! Response on, so one run reaches BER, PER and GCC, the Attach User and
//! Channel Join Confirms, licensing, Demand Active's capability sets and the
//! wait for the FontMap, in the order the client reads them and with the
//! state each leaves for the next. The Confirm itself selects plain TLS, so
//! no CredSSP exchange stands between the fuzzer and the MCS layer
//! (`ts_request` has that parser). Reads past the input's end fail as a
//! closed socket rather than parking (TEST-003,
//! docs/audit/2026-10-30-full-review/).

use remo_core::protocol::x224::PROTOCOL_SSL;
use remo_core::testing::{block_on, connection_confirm, options, Scripted};
use remo_core::{LicenseDevice, RdpSession};

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    let mut inbox = connection_confirm(Some(PROTOCOL_SSL));
    inbox.extend_from_slice(data);
    // A read past the input is the peer hanging up, not a wait.
    let transport = Scripted::new(&inbox).hung_up();
    let mut o = options();
    // A server that asks for a licence is answered, not refused at once.
    o.license_device = Some(LicenseDevice {
        hardware: [7; 16],
        name: "remo".into(),
    });
    // Every outcome is expected: the target asserts only that the login
    // returns, and returns without panicking, whatever the server sent.
    let _ = block_on(RdpSession::login(transport, &o));
}
