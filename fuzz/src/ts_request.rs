//! The CredSSP TSRequest parser (MS-CSSP 2.2.1) and, behind it, the NTLM
//! CHALLENGE_MESSAGE parser (MS-NLMP 2.2.1.2).
//!
//! inventory.md section 4 names `extract_token_from_ts_request` and
//! `decode_ber_length` in `nla/cssp.rs`. Both are private to remo-core and
//! this crate does not own that crate, so the parsers are driven where a
//! server drives them: `Cssp::authenticate` over a transport that replays the
//! fuzzer's bytes. One buffer therefore covers `recv_ts_request`'s framing,
//! `extract_token_from_ts_request`, `decode_ber_length_bounded`,
//! `reject_error_code`, `negotiated_version`,
//! `extract_pub_key_auth_from_ts_request` and
//! `Ntlm::get_authenticate_message` — the whole of what a CredSSP server can
//! make this client read, which is the reachable attack surface before a
//! password is sent.
//!
//! This, `cliprdr` and `login` are the three of the eleven targets that reach into
//! remo-core's `testing` feature. That feature is public and opt-in;
//! nothing in remo-core had to change.

use remo_core::error::RdpError;
use remo_core::protocol::nla::cssp::Cssp;
use remo_core::protocol::nla::ntlm::{Ntlm, NtlmRng};
use remo_core::testing::{block_on, Scripted};

/// The SPKI DER the channel binding is computed over. Its contents do not
/// matter here — the binding is checked against what the client itself sent —
/// but it has to be stable, or the same input would not reproduce.
const PUB_KEY: &[u8] = &[0x30, 0x02, 0x05, 0x00];

/// A counter standing in for the platform CSPRNG. `Ntlm::new` draws the
/// client challenge and the ExportedSessionKey from `getrandom`, which would
/// make every run of the same input take a different path through the crypto
/// and leave libFuzzer unable to reproduce a crash from its own artifact.
struct CountingRng(u8);

impl NtlmRng for CountingRng {
    fn fill(&mut self, buf: &mut [u8]) -> Result<(), RdpError> {
        for b in buf.iter_mut() {
            self.0 = self.0.wrapping_add(1);
            *b = self.0;
        }
        Ok(())
    }
}

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    // Hung up: a read that runs past the end of the script fails with
    // RdpError::Closed rather than parking. Without this a truncated
    // TSRequest — the most interesting input there is — would leave the
    // future pending and `block_on` would panic on the harness rather than
    // on anything the library did. And no scripted CredSSP server, which
    // `Scripted::new` leaves out: its `answer` builds the reply with an
    // `expect`, and a panic raised by the test harness would be reported as
    // a finding against the library.
    let transport = Scripted::new(data).hung_up().with_pub_key(PUB_KEY);
    let ntlm = Ntlm::with_rng_and_clock(
        "CORP",
        "alice",
        "secret",
        Box::new(CountingRng(0)),
        // A fixed FILETIME, for the same reason the RNG is fixed.
        Box::new(|| [0u8; 8]),
    );
    let mut cssp = Cssp::with_ntlm(transport, ntlm);
    // Every outcome is expected: this target asserts only that the client
    // returns, and returns without panicking, whatever the server sent.
    let _ = block_on(cssp.authenticate(PUB_KEY));
}
