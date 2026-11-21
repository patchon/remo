//! The target name a browser asks the proxy for (`?target=`'s host part):
//! `remo_tls::check_frame_name`, the rule the proxy applies before it dials
//! (CLAUDE.md, The proxy is a pipe after its checks), and the one writer and
//! reader of the frame that carries the name to the browser.
//!
//! The check is public so that the proxy refuses a target no frame can
//! name before it dials one (`check_frame_name`'s documentation), so a name
//! it takes is one the writer takes under each policy, and the reader gives
//! it back as it was: a frame refused after the dial, or a name that came
//! back changed, is what this target finds beside a panic.

use remo_tls::{check_frame_name, PolicyFrame, ServerTls};

/// One input, one run of the target: the input as the name, read as the
/// proxy reads a query, lossily where it is not UTF-8.
pub fn run(data: &[u8]) {
    crate::logging::all();
    let name = String::from_utf8_lossy(data);
    if check_frame_name(&name).is_err() {
        return;
    }
    let pin =
        ServerTls::pinning(&["sha256//AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".to_string()])
            .expect("a pin of 32 zero bytes");
    for (policy, tls) in [("insecure", ServerTls::insecure()), ("pinned", pin)] {
        let written = tls
            .policy_frame(&name)
            .unwrap_or_else(|e| panic!("{policy}: a name the check took was refused: {e:?}"));
        let frame = PolicyFrame::parse(&written.bytes)
            .unwrap_or_else(|e| panic!("{policy}: the reader refused the writer's frame: {e}"));
        assert_eq!(frame.name(), name, "{policy}: the name came back changed");
        assert_eq!(
            frame.kind(),
            written.kind,
            "{policy}: another policy came back"
        );
    }
}
