//! Guard: this crate's log messages keep the workspace's wording convention.
//!
//! The scan and its rules are `support/log_convention.rs`, shared with
//! `remo-live/tests/live_log_convention.rs`; each reads its own `src/`.

#[path = "support/log_convention.rs"]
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
