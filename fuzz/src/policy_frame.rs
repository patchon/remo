//! The proxy's policy frame as the browser reads it: `remo_tls::PolicyFrame::parse`,
//! the one reader (CLAUDE.md, "One copy of each rule"), over the first binary
//! message the page's socket gets. The frame comes from the proxy the page
//! was served by, but a middlebox on that hop, or a proxy of another build,
//! is what the reader's refusals are for, so every length in it is hostile
//! (TEST-003, docs/audit/2026-10-30-full-review/).

use remo_tls::PolicyFrame;

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    if let Ok(frame) = PolicyFrame::parse(data) {
        // What the browser reads off an accepted frame, each total: the name
        // is a slice of the input, the counts agree with the pins.
        assert!(frame.name().len() <= data.len());
        let _ = frame.kind();
        assert!(frame.pins().len() <= frame.entries());
    }
}
