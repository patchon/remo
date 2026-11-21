//! The Server Redirection PDU (MS-RDPBCGR 2.2.13.1) as `recv_event` reads it:
//! `ServerRedirection::parse` over the bytes after the ShareControlHeader.
//! gnome-remote-desktop sends one at every sign-in, with a one-time credential
//! inside, so the parser runs on every session, over the server's lengths
//! (TEST-003, docs/audit/2026-10-30-full-review/).

use remo_core::ServerRedirection;

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    if let Ok(redirect) = ServerRedirection::parse(data) {
        // The reads a redirected login makes, and the Debug that prints
        // lengths and never a field's bytes; the value then drops and wipes
        // itself (SEC-022).
        let _ = redirect.target_host();
        let _ = format!("{redirect:?}");
    }
}
