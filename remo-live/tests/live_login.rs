//! A login against a real RDP server, which no other test in the tree makes.
//!
//! The NLMP-MIC regression passed every test here and failed every login
//! against gnome-remote-desktop (`docs/audit/2026-09-21-nla-mic-regression.md`).
//! The scripted server now checks the MIC as grd does, but only a real server
//! says whether a login works, so this runs one: X.224, TLS with the server's
//! certificate checked as the configuration says, NLA, MCS and activation,
//! through the harness's `connect`; then grd's
//! redirect to the user session, logged in to again; then the first thing the
//! session draws.
//!
//! Ignored, so `make check` compiles it and never runs it: the gate works on a
//! machine without a server. Run it with `make live_login` and the variables
//! `LiveConfig` reads (`RDP_HOST`, `RDP_PORT`, `RDP_USER`,
//! `RDP_PASSWORD`, and `RDP_SERVER_PIN`, `RDP_SERVER_CA` or
//! `RDP_INSECURE_SERVER_TLS` for the certificate). `docs/testing/test-server.md` has
//! the setup for grd.

use remo_core::client::RdpEvent;
use remo_core::CONNECT_TIMEOUT;
use remo_live::{connect, LiveConfig};
use std::time::Duration;

/// How long the whole run may take. grd's first screen takes about 3.6 s
/// with the handover (`docs/testing/test-server.md`).
const DEADLINE: Duration = Duration::from_secs(30);

/// Redirects followed before the test gives up: grd does exactly one.
const MAX_REDIRECTS: usize = 3;

#[tokio::test]
#[ignore = "needs a real RDP server: make live_login"]
async fn a_real_server_logs_us_in_and_serves_the_desktop() {
    // The proxy's own logger, so `RUST_LOG=debug make live_login` traces the login as
    // docs/testing/test-server.md says it does: until 2026-11-16 this test installed none, and the
    // variable did nothing.
    remo_log::init();
    let config = LiveConfig::from_env().unwrap_or_else(|e| panic!("the RDP_* variables: {e}"));
    let run = async {
        let mut redirect = None;
        for attempt in 0..=MAX_REDIRECTS {
            let mut session = connect(&config, redirect.as_ref(), CONNECT_TIMEOUT)
                .await
                .unwrap_or_else(|e| panic!("login {attempt} failed: {e}"));
            loop {
                let event = session
                    .recv_event()
                    .await
                    .unwrap_or_else(|e| panic!("session {attempt} failed: {e}"));
                if let RdpEvent::Redirect(r) = event {
                    redirect = Some(*r);
                    break;
                }
                if event.is_session_output() {
                    return attempt;
                }
            }
        }
        panic!("more than {MAX_REDIRECTS} redirects in a row");
    };
    let redirects = tokio::time::timeout(DEADLINE, run)
        .await
        .unwrap_or_else(|_| panic!("no desktop within {DEADLINE:?}"));
    eprintln!("logged in and served, after {redirects} redirect(s)");
}
