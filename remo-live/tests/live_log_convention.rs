//! Guard: this crate's log messages keep the workspace's wording
//! convention: lowercase, ASCII punctuation, nothing trailing, so a new line
//! that opens with `Connecting`, carries an em dash or ends in a full stop
//! fails here instead of reaching a user's terminal.
//!
//! The scan and its rules are `remo-tls/tests/support/log_convention.rs`,
//! shared with `remo-tls/tests/log_convention.rs` (PX-32, inventory
//! 2026-10-17); each reads its own `src/`.

#[path = "../../remo-tls/tests/support/log_convention.rs"]
mod log_convention;

#[test]
fn log_messages_keep_the_wording_convention() {
    let offenders = log_convention::crate_offences(env!("CARGO_MANIFEST_DIR"));
    assert!(
        offenders.is_empty(),
        "log messages break the wording convention:\n{}",
        offenders.join("\n")
    );
}
