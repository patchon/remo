//! Network Level Authentication: CredSSP (MS-CSSP) over NTLM (MS-NLMP).
//!
//! Runs inside the TLS session X.224 negotiated, before the RDP connection
//! sequence proper. [`cssp`] is the outer SPNEGO/TSRequest exchange, including
//! the channel binding that ties the authentication to the server's
//! certificate; [`ntlm`] is the authentication itself.

pub mod cssp;
/// The NLA peer used by tests that have to get through CredSSP to reach what
/// they are about; see the module docs for why it is shared rather than
/// rewritten per test module.
///
/// Crate-private even when `testing` compiles it for another crate: what
/// that crate gets is [`crate::testing`], which answers CredSSP without
/// handing out the NTLM and BER helpers this module is built from.
// A fixture that builds its messages from literals it owns, so the three
// cast lints cannot be driven by a peer here; they stay on for library code.
// Needed as an item attribute rather than `cfg_attr(test, ..)` in lib.rs
// because `testing` compiles this outside a test build.
#[cfg(any(test, feature = "testing"))]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]
pub(crate) mod fake_server;
pub mod ntlm;
