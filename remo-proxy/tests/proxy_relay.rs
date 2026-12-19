//! Websocket sessions end to end: the browser side is a websocket client,
//! the RDP side a scripted TcpListener. The proxy is a pipe after its checks
//! (`docs/design/2026-10-09-browser-tls.md`): once the dial succeeds it
//! sends the browser one policy frame and relays bytes it does not read, so
//! what is held here is the checks before the target, the frame each policy
//! makes, and the relay's own rules, with the X.224 exchange and the TLS the
//! browser does carried as bytes like any other.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use axum::Router;
use common::*;
use futures_util::SinkExt;
use remo_proxy::{
    build_router, build_router_with, build_router_with_dialer, build_router_with_server_tls,
    serve_http, Cidr, ClientLimit, ConcurrencyLimit, Dialer, OriginPolicy, ServerTls,
    SessionLimits, TargetPolicy,
};
use remo_tls::{PolicyFrame, PolicyKind};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::CertificateDer;
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::MaybeTlsStream;

// ---------------------------------------------------------------- before the target

#[tokio::test]
async fn a_foreign_origin_never_reaches_the_target() {
    // PRX-03 end to end: the upgrade is refused before `handle_socket` runs,
    // so the page that asked never gets a socket and the target host never
    // sees a connection.
    let (target, listener) = target_listener().await;
    let addr = serve(loopback_router()).await;
    let refused = try_ws_connect(
        addr,
        &format!("target={target}"),
        Some("https://attacker.example"),
    )
    .await
    .expect_err("the upgrade must be refused");
    assert!(refused.contains("403"), "refused with {refused:?}");
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), listener.accept())
            .await
            .is_err(),
        "the target was connected to anyway"
    );
}

/// A page from before the version marker, a tab left open across a proxy
/// deploy, would read the policy frame's `rrpf` as a fast-path header and
/// wait 30 s, or fail with an unrelated X.224 error. So a socket whose query
/// lacks the marker, or names another version, is closed with a reason the
/// page shows as it is, after the upgrade, since a page reads no reason
/// from a refused one, and before the dial, so that the target sees nothing
/// of it (BT-W3, decided 2026-10-10). A page with no marker predates it and
/// is older; one whose marker names another version, an empty one included,
/// may be older or newer, and is said to be another build (added 2026-10-11
/// by the review's follow-up; the maintainer has not ruled on it).
#[tokio::test]
async fn a_page_from_an_older_build_is_refused_before_the_dial() {
    let (target, listener) = target_listener().await;
    let addr = serve(loopback_router()).await;
    for (query, reason) in [
        (
            format!("target={target}"),
            "page from an older build: reload",
        ),
        (
            format!("target={target}&policy=0"),
            "page from another build: reload",
        ),
        (
            format!("target={target}&policy="),
            "page from another build: reload",
        ),
    ] {
        let request = ws_request_from_an_older_page(addr, &query, Some(&own_origin(addr)));
        let (mut ws, _) = tokio_tungstenite::connect_async(request)
            .await
            .unwrap_or_else(|e| panic!("{query}: the upgrade must succeed: {e}"));
        expect_close(&mut ws, CloseCode::Policy, reason).await;
        let accepted = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
        assert!(accepted.is_err(), "{query}: the target was dialed");
    }
}

/// The other side: the marker, written here by hand rather than added by
/// `ws_request`, and in either place in the query, is what lets the session
/// on to its dial and its policy frame.
#[tokio::test]
async fn a_page_with_the_marker_gets_the_policy_frame() {
    let (target, listener) = target_listener().await;
    let addr = serve(loopback_router()).await;
    for query in [
        format!("target={target}&{}", policy_marker()),
        format!("{}&target={target}", policy_marker()),
    ] {
        let request = ws_request_from_an_older_page(addr, &query, Some(&own_origin(addr)));
        let (mut ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        let _srv = listener.accept().await.unwrap();
        assert_eq!(expect_policy_frame(&mut ws).await.name(), "127.0.0.1");
    }
}

#[tokio::test]
async fn empty_target_is_treated_as_missing() {
    let addr = serve(loopback_router()).await;
    let mut ws = ws_connect(addr, "target=").await;
    match next_message(&mut ws).await {
        Some(Ok(Message::Close(Some(frame)))) => {
            assert_eq!(frame.code, CloseCode::Policy);
            assert_eq!(frame.reason, "missing target");
        }
        other => panic!("expected a Close frame, got {other:?}"),
    }
}

#[tokio::test]
async fn a_dial_that_never_finishes_ends_the_session() {
    // PRX-08 on the path a browser takes, which is the path the deadline
    // has to be wired into: without it the session waits for the dial as
    // long as the resolver and the kernel feel like (minutes), holding the
    // browser's socket, a task and a session slot, and the helper's own
    // tests would not notice. The dial stands in for a name that answers
    // nothing and a port that swallows the SYN, neither of which a test can
    // arrange on a real network deterministically.
    const CONNECT: Duration = Duration::from_millis(150);
    let addr = serve(build_router_with_dialer(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            connect_timeout: CONNECT,
            ..Default::default()
        },
        Dialer::new(|_target, _policy| std::future::pending()),
    ))
    .await;
    // The dial never looks at the target, so any well-formed one will do.
    let started = Instant::now();
    let mut ws = ws_target(addr, "127.0.0.1:3389").await;
    let message = tokio::time::timeout(Duration::from_secs(5), next_message(&mut ws))
        .await
        .expect("the session must end at the connect deadline");
    match message {
        // A dial that ran out of time is one more target the browser
        // cannot reach, told apart from a refused one only in the log.
        Some(Ok(Message::Close(Some(frame)))) => {
            assert_eq!(frame.code, CloseCode::Error);
            assert_eq!(frame.reason, "target unavailable");
        }
        other => panic!("expected a Close frame, got {other:?}"),
    }
    assert!(
        started.elapsed() >= CONNECT,
        "the session gave up before the deadline"
    );
}

#[tokio::test]
async fn missing_target_closes_with_reason() {
    // The wire contract the browser reads (PRX-18, WASM-09): 1008 for what
    // the relay itself refuses, with a reason the page can show.
    let addr = serve(loopback_router()).await;
    let mut ws = ws_connect(addr, "").await;
    match next_message(&mut ws).await {
        Some(Ok(Message::Close(Some(frame)))) => {
            assert_eq!(frame.code, CloseCode::Policy);
            assert_eq!(frame.reason, "missing target");
        }
        other => panic!("expected a Close frame, got {other:?}"),
    }
}

#[tokio::test]
async fn refused_target_closes_with_a_generic_reason() {
    // The other half of the contract: 1011 for everything that failed
    // towards the target, with one reason for all of them, so a session
    // cannot tell a refused port from a filtered one (PRX-02, PRX-18).
    let addr = serve(loopback_router()).await;
    let (target, _held) = closed_port().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    match next_message(&mut ws).await {
        Some(Ok(Message::Close(Some(frame)))) => {
            assert_eq!(frame.code, CloseCode::Error);
            assert_eq!(frame.reason, "target unavailable");
        }
        other => panic!("expected a Close frame, got {other:?}"),
    }
}

#[tokio::test]
async fn unresolvable_target_closes_like_a_refused_one() {
    // The name is allowed, so the resolver is asked -- and what it said
    // stays in the log: a browser that could tell NXDOMAIN from a refused
    // port would have a scanner (PRX-02, PRX-18).
    let addr = serve(build_router(
        None,
        policy(&["no-such-host.invalid"], &[]),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let mut ws = ws_target(addr, "no-such-host.invalid:3389").await;
    match next_message(&mut ws).await {
        Some(Ok(Message::Close(Some(frame)))) => {
            assert_eq!(frame.code, CloseCode::Error);
            assert_eq!(frame.reason, "target unavailable");
        }
        other => panic!("expected a Close frame, got {other:?}"),
    }
}

#[tokio::test]
async fn target_policy_denies_by_default() {
    // PRX-02: with no --allow / --allow-cidr every target is refused with a
    // fixed Close reason before any TCP connection is made.
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let first = tokio::time::timeout(Duration::from_secs(5), next_message(&mut ws))
        .await
        .expect("the refusal arrives without waiting for a request");
    match first {
        Some(Ok(Message::Close(Some(frame)))) => {
            assert_eq!(frame.code, CloseCode::Policy);
            assert_eq!(frame.reason, "target not allowed");
        }
        other => panic!("expected a Close frame, got {other:?}"),
    }
    assert_eq!(
        drain_to_end(&mut ws).await,
        None,
        "clean close after the frame"
    );
    let accepted = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
    assert!(accepted.is_err(), "the target must never be connected to");
}

/// The first frame must be the policy's Close, and the listener must stay
/// silent: the refusal happens before any connect.
async fn expect_refusal(
    addr: std::net::SocketAddr,
    target: &str,
    listener: &tokio::net::TcpListener,
) {
    let mut ws = ws_target(addr, target).await;
    match next_message(&mut ws).await {
        Some(Ok(Message::Close(Some(frame)))) => {
            assert_eq!(frame.code, CloseCode::Policy);
            assert_eq!(frame.reason, "target not allowed");
        }
        other => panic!("expected a Close frame for {target}, got {other:?}"),
    }
    let accepted = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
    assert!(accepted.is_err(), "{target} must never be connected to");
}

#[tokio::test]
async fn a_target_outside_the_allowlist_is_refused_with_the_same_reason() {
    // The reason does not say whether the address, the port or the name
    // was the problem, so the relay is not a map of the internal network.
    let (target, listener) = target_listener().await;
    let other_port = target.port().wrapping_add(1).max(1);
    let addr = serve(build_router(
        None,
        policy(
            &["rdp.example", &format!("127.0.0.1:{other_port}")],
            &["10.0.0.0/8"],
        ),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    expect_refusal(addr, &target.to_string(), &listener).await;
    expect_refusal(
        addr,
        &format!("[::ffff:127.0.0.1]:{}", target.port()),
        &listener,
    )
    .await;
    expect_refusal(addr, &format!("localhost:{}", target.port()), &listener).await;
}

#[tokio::test]
async fn an_allowed_name_that_resolves_to_loopback_is_refused() {
    // DNS rebinding: the operator trusts the name, but the address it
    // resolves to is inside; only --allow-cidr opens that.
    let (target, listener) = target_listener().await;
    let addr = serve(build_router(
        None,
        policy(&["localhost"], &[]),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    expect_refusal(addr, &format!("localhost:{}", target.port()), &listener).await;
}

#[tokio::test]
async fn an_allowed_ip_literal_with_its_port_reaches_the_target() {
    let (target, listener) = target_listener().await;
    let addr = serve(build_router(
        None,
        policy(&[&target.to_string()], &[]),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    accept_and_confirm(&listener, &plain_connection_confirm()).await;
    expect_policy_frame(&mut ws).await;
    assert_eq!(expect_binary(&mut ws).await, plain_connection_confirm());
}

#[tokio::test]
async fn a_target_name_rustls_refuses_is_a_malformed_target() {
    // BT-P5: `127.1` is inet_aton's shorthand for 127.0.0.1, so the
    // resolver dials it and the /8 rule allows it, but it is no TLS server
    // name: not an address literal, and a DNS name whose last label is all
    // digits, which rustls-pki-types refuses. The frame cannot name it, and
    // that is the browser's request at fault, not a root the relay lacks,
    // which is what `1011 no root certificates` used to tell the page. It
    // is the request's fault, so it is refused before the dial, as a target
    // the relay cannot read is, and the target sees nothing of it.
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &format!("127.1:{}", target.port())).await;
    expect_close(&mut ws, CloseCode::Policy, "malformed target").await;
    let accepted = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
    assert!(accepted.is_err(), "the target was dialed");
}

#[tokio::test]
async fn a_malformed_target_is_refused_not_reported_as_unavailable() {
    // No port, or a port of 0, or brackets that do not close: the relay
    // cannot read the request, so it refuses it before any address is
    // resolved or dialled. Telling the page the target is unavailable
    // would send it back to retry an address that never existed (PRX-18).
    let addr = serve(loopback_router()).await;
    for bad in ["127.0.0.1", "127.0.0.1:0", "[::1", "::1:3389"] {
        let mut ws = ws_target(addr, bad).await;
        match next_message(&mut ws).await {
            Some(Ok(Message::Close(Some(frame)))) => {
                assert_eq!(frame.code, CloseCode::Policy, "{bad}");
                assert_eq!(frame.reason, "malformed target", "{bad}");
            }
            other => panic!("{bad}: expected a Close frame, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_target_longer_than_any_frame_names_is_refused_by_its_length_alone() {
    // R4-10 (docs/audit/2026-11-06-release-review/): the whole ?target= went
    // into the connect line, and into every line after it as the session's
    // tag, before anything had read it, so one request wrote lines as long
    // as its URL could be. A target longer than any a policy frame can name
    // is refused as malformed, and the log gives its length, never its text.
    captured_log::watch_this_thread();
    let addr = serve(loopback_router()).await;
    let long = format!("{}:3389", "a".repeat(60_000));
    let mut ws = ws_target(addr, &long).await;
    expect_close(&mut ws, CloseCode::Policy, "malformed target").await;
    let lines = captured_log::lines_of_this_thread();
    let longest = lines.iter().map(String::len).max().unwrap_or(0);
    assert!(
        longest < 1024,
        "a line of {longest} bytes: {:?}",
        lines
            .iter()
            .map(|l| l.chars().take(120).collect::<String>())
            .collect::<Vec<_>>()
    );
    assert_eq!(logged("a target of 60005 bytes").len(), 1, "{lines:#?}");
    let refused = logged("malformed target: 60005 bytes");
    assert_eq!(refused.len(), 1, "{lines:#?}");
}

#[tokio::test]
async fn the_longest_target_a_frame_names_is_still_quoted() {
    // The other side of R4-10's bound: the longest name a policy frame
    // carries, with the longest port, is quoted as every target is, and is
    // refused, here, by the checks after it; one byte more is not quoted.
    // Digits, so that no check after the length dials it: a name whose last
    // label is all digits is no server name (remo_tls::check_frame_name).
    captured_log::watch_this_thread();
    let addr = serve(loopback_router()).await;
    let name = remo_tls::longest_frame_name().replace('a', "1");
    let longest = format!("{name}:65535");
    assert_eq!(longest.len(), 259);
    let mut ws = ws_target(addr, &longest).await;
    expect_close(&mut ws, CloseCode::Policy, "malformed target").await;
    assert_eq!(logged(&format!("target={longest:?}")).len(), 1);
    let over = format!("1{longest}");
    let mut ws = ws_target(addr, &over).await;
    expect_close(&mut ws, CloseCode::Policy, "malformed target").await;
    assert_eq!(logged(&over), Vec::<String>::new());
    assert_eq!(logged("a target of 260 bytes").len(), 1);
}

// ---------------------------------------------------------------- step lines

/// The limits of a relay run with --show-dial-steps.
fn showing_dial_steps() -> SessionLimits {
    SessionLimits {
        show_dial_steps: true,
        ..Default::default()
    }
}

/// By default the browser is told where the relay connected and how long
/// that took, and nothing else of the dial (PRX-02 stands,
/// `docs/design/2026-10-19-connect-details.md`): one step line, before the
/// policy frame, and no text after it.
#[tokio::test]
async fn by_default_one_step_says_where_the_relay_connected() {
    let (target, listener) = target_listener().await;
    let addr = serve(loopback_router()).await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    let _srv = accept_and_confirm(&listener, &plain_connection_confirm()).await;
    assert_eq!(connected_to(&expect_step(&mut ws).await), target);
    PolicyFrame::parse(&expect_binary(&mut ws).await).expect("the frame follows the step");
    assert_eq!(expect_binary(&mut ws).await, plain_connection_confirm());
}

/// A dial that reports its steps is not heard by default: what it met on
/// the way is the scan oracle of PRX-02, whether it succeeded or not.
#[tokio::test]
async fn by_default_the_dial_s_own_steps_stay_with_the_relay() {
    let (target, listener) = target_listener().await;
    let addr = serve(build_router_with_dialer(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits::default(),
        Dialer::with_steps(|target, policy, mut steps| async move {
            steps.say(|| "resolving \"secret.example\"".to_owned());
            remo_proxy::connect_target(&target, &policy, Duration::from_secs(10)).await
        }),
    ))
    .await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let _srv = listener.accept().await.unwrap();
    assert_eq!(connected_to(&expect_step(&mut ws).await), target);
    expect_binary(&mut ws).await;
}

/// A failed dial sends no step line by default, however much the dial
/// reported: the browser gets the class in the close reason, as before.
#[tokio::test]
async fn by_default_a_failed_dial_sends_no_step() {
    let addr = serve(build_router_with_dialer(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits::default(),
        Dialer::with_steps(|_target, _policy, mut steps| async move {
            steps.say(|| "connect to 10.0.0.1:3389 failed: refused".to_owned());
            Err(remo_proxy::TargetError::Io(std::io::Error::other(
                "the dial ended",
            )))
        }),
    ))
    .await;
    let mut ws = ws_target(addr, "127.0.0.1:3389").await;
    expect_close(&mut ws, CloseCode::Error, "target unavailable").await;
}

/// --show-dial-steps: a name is resolved, its addresses named, each tried
/// in turn, and the one that answered is the connected line, all before the
/// frame. `localhost` may resolve to ::1 as well, in the host's order, and
/// only 127.0.0.1 listens, so an attempt may fail first.
#[tokio::test]
async fn dial_steps_show_the_resolve_and_each_connect() {
    let (target, listener) = target_listener().await;
    let addr = serve(build_router(
        None,
        policy(&[], &["127.0.0.0/8", "[::1/128]"]),
        OriginPolicy::default(),
        showing_dial_steps(),
    ))
    .await;
    let mut ws = ws_target(addr, &format!("localhost:{}", target.port())).await;
    let _srv = listener.accept().await.unwrap();
    assert_eq!(expect_step(&mut ws).await, "resolving \"localhost\"");
    let resolved = expect_step(&mut ws).await;
    assert!(
        resolved.starts_with("\"localhost\" resolved to ")
            && resolved.contains("127.0.0.1")
            && resolved.ends_with(" ms"),
        "{resolved}"
    );
    let mut attempts = Vec::new();
    loop {
        let step = expect_step(&mut ws).await;
        if step.starts_with("connected to ") {
            assert_eq!(connected_to(&step), target);
            break;
        }
        attempts.push(step);
    }
    assert_eq!(
        attempts.last().unwrap(),
        &format!("connecting to {target}"),
        "{attempts:?}"
    );
    for step in &attempts {
        assert!(
            step.starts_with("connecting to ") || step.starts_with("connect to "),
            "{attempts:?}"
        );
    }
    PolicyFrame::parse(&expect_binary(&mut ws).await).expect("the frame follows the steps");
}

/// An address is not looked up, so its steps start at the connect.
#[tokio::test]
async fn dial_steps_of_an_address_start_at_the_connect() {
    let (target, listener) = target_listener().await;
    let addr = serve(build_router(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        showing_dial_steps(),
    ))
    .await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let _srv = listener.accept().await.unwrap();
    assert_eq!(
        expect_step(&mut ws).await,
        format!("connecting to {target}")
    );
    expect_policy_frame(&mut ws).await;
}

/// A refused connect: the attempt, the OS's reason for it, and the reason
/// the journal gets, then the close the browser always had.
#[tokio::test]
async fn dial_steps_say_why_the_target_is_unavailable() {
    let addr = serve(build_router(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        showing_dial_steps(),
    ))
    .await;
    let (target, _held) = closed_port().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    assert_eq!(
        expect_step(&mut ws).await,
        format!("connecting to {target}")
    );
    let failed = expect_step(&mut ws).await;
    let prefix = format!("connect to {target} failed: ");
    let os = failed
        .strip_prefix(&prefix)
        .unwrap_or_else(|| panic!("{failed}"));
    assert!(!os.is_empty(), "{failed}");
    assert_eq!(
        expect_step(&mut ws).await,
        format!("tcp connect failed: {os}")
    );
    expect_close(&mut ws, CloseCode::Error, "target unavailable").await;
}

/// A refused target: the reason the journal gets, then `target not
/// allowed`. One no rule could cover is refused before the resolver is
/// asked, so nothing precedes it.
#[tokio::test]
async fn dial_steps_say_why_the_target_is_not_allowed() {
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        showing_dial_steps(),
    ))
    .await;
    let mut ws = ws_target(addr, "127.0.0.1:3389").await;
    assert_eq!(
        expect_step(&mut ws).await,
        "target not allowed: \"127.0.0.1:3389\" matches no --allow or --allow-cidr rule"
    );
    expect_close(&mut ws, CloseCode::Policy, "target not allowed").await;

    // A name allowed by name that resolves inside: resolved, then refused
    // for the address it resolved to.
    let (target, listener) = target_listener().await;
    let addr = serve(build_router(
        None,
        policy(&["localhost"], &[]),
        OriginPolicy::default(),
        showing_dial_steps(),
    ))
    .await;
    let mut ws = ws_target(addr, &format!("localhost:{}", target.port())).await;
    assert_eq!(expect_step(&mut ws).await, "resolving \"localhost\"");
    assert!(expect_step(&mut ws)
        .await
        .starts_with("\"localhost\" resolved to "));
    let refused = expect_step(&mut ws).await;
    assert!(
        refused.starts_with("target not allowed: \"localhost\" resolves to ")
            && refused.ends_with("a non-public address that only --allow-cidr can allow"),
        "{refused}"
    );
    expect_close(&mut ws, CloseCode::Policy, "target not allowed").await;
    let accepted = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
    assert!(accepted.is_err(), "the target was dialed");
}

/// Every step line the relay sends until its close, and the close. Its
/// patience is past the dial's own deadline (the default --connect-timeout,
/// 10 s), so a resolver slow to answer for a name that does not exist ends
/// in the relay's words rather than in this helper's.
async fn steps_until_close(ws: &mut Ws) -> (Vec<String>, CloseFrame) {
    const PATIENCE: Duration = Duration::from_secs(20);
    let mut steps = Vec::new();
    loop {
        let next = tokio::time::timeout(PATIENCE, next_message(ws))
            .await
            .unwrap_or_else(|_| panic!("no close within {PATIENCE:?}, after {steps:?}"));
        match next {
            Some(Ok(Message::Text(text))) => steps.push(
                text.strip_prefix("STEP: ")
                    .unwrap_or_else(|| panic!("a text message that is no step line: {text:?}"))
                    .to_owned(),
            ),
            Some(Ok(Message::Close(Some(frame)))) => return (steps, frame),
            other => panic!("expected a step line or the relay's close, got {other:?}"),
        }
    }
}

/// R3-05 (docs/audit/2026-11-06-release-review/): a rule of addresses for
/// the port lets any name on it be looked up, an --allow of an address
/// among them, and the refusal sent after the steps was the journal's,
/// naming what the name resolved to, or the resolver's answer for one that
/// does not resolve: with --show-dial-steps whoever could open a session
/// could read the addresses of any name the proxy's resolver answers, and
/// which names exist. Such a name is told only that it matches no rule, in
/// the same words either way, and the journal keeps the reason.
#[tokio::test]
async fn dial_steps_name_no_address_of_a_name_no_rule_names() {
    captured_log::watch_this_thread();
    for rules in [
        policy(&["192.0.2.10:3389"], &[]),
        policy(&[], &["192.0.2.0/24"]),
    ] {
        let addr = serve(build_router(
            None,
            rules,
            OriginPolicy::default(),
            showing_dial_steps(),
        ))
        .await;
        for name in ["localhost", "no-such-host.invalid"] {
            let mut ws = ws_target(addr, &format!("{name}:3389")).await;
            let (steps, close) = steps_until_close(&mut ws).await;
            assert_eq!(
                steps,
                [
                    format!("resolving {name:?}"),
                    format!(
                        "target not allowed: \"{name}:3389\" matches no --allow or --allow-cidr rule"
                    ),
                ],
                "{name}: the browser is told more than that the name matches no rule"
            );
            assert_eq!(close.code, CloseCode::Policy, "{name}");
            assert_eq!(close.reason, "target not allowed", "{name}");
        }
    }
    for journal in [
        "-> \"localhost:3389\"] target not allowed: \"localhost\" resolves to ",
        "-> \"no-such-host.invalid:3389\"] target not allowed: \"no-such-host.invalid\" did not \
         resolve (",
    ] {
        assert_eq!(logged(journal).len(), 2, "{journal}");
    }
}

/// The steps are sent as the dial makes them, not saved for its end: a
/// step reaches the browser while the dial is still waiting.
#[tokio::test]
async fn dial_steps_are_sent_while_the_dial_runs() {
    let finish = std::sync::Arc::new(tokio::sync::Notify::new());
    let ended = std::sync::Arc::clone(&finish);
    let addr = serve(build_router_with_dialer(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        showing_dial_steps(),
        Dialer::with_steps(move |_target, _policy, mut steps| {
            let ended = std::sync::Arc::clone(&ended);
            async move {
                steps.say(|| "resolving \"slow.example\"".to_owned());
                ended.notified().await;
                Err(remo_proxy::TargetError::Io(std::io::Error::other(
                    "the dial ended",
                )))
            }
        }),
    ))
    .await;
    let mut ws = ws_target(addr, "127.0.0.1:3389").await;
    let first = tokio::time::timeout(Duration::from_secs(5), expect_step(&mut ws))
        .await
        .expect("the step arrives while the dial waits");
    assert_eq!(first, "resolving \"slow.example\"");
    finish.notify_one();
    assert_eq!(
        expect_step(&mut ws).await,
        "tcp connect failed: the dial ended"
    );
    expect_close(&mut ws, CloseCode::Error, "target unavailable").await;
}

/// A dial that runs out of --connect-timeout is told as the journal has it.
#[tokio::test]
async fn dial_steps_say_when_the_dial_ran_out_of_time() {
    let addr = serve(build_router_with_dialer(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            connect_timeout: Duration::from_millis(150),
            ..showing_dial_steps()
        },
        Dialer::new(|_target, _policy| std::future::pending()),
    ))
    .await;
    let mut ws = ws_target(addr, "127.0.0.1:3389").await;
    assert_eq!(
        expect_step(&mut ws).await,
        "tcp connect failed: resolve and connect did not finish in 150ms"
    );
    expect_close(&mut ws, CloseCode::Error, "target unavailable").await;
}

// ---------------------------------------------------------------- session limit

/// The upgrade a second browser sends while the first holds the only slot.
async fn second_upgrade_status(addr: SocketAddr, target: SocketAddr) -> u16 {
    raw_upgrade_status(
        addr,
        &format!("/ws?target={target}"),
        &[("Origin", "http://test")],
    )
    .await
}

#[tokio::test]
async fn relay_refuses_beyond_max_sessions() {
    // PRX-05: every accepted websocket costs a task, a read buffer and a
    // socket out of this host, and nothing in front of the relay
    // authenticates the client. With the limit at one session the second
    // browser is refused before the upgrade, and the running session is
    // untouched.
    let (target, listener) = target_listener().await;
    let addr = serve(build_router(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            sessions: ConcurrencyLimit::new(1),
            ..Default::default()
        },
    ))
    .await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let mut server = listener.accept().await.unwrap().0;

    assert_eq!(second_upgrade_status(addr, target).await, 503);
    assert!(
        tokio::time::timeout(Duration::from_millis(100), listener.accept())
            .await
            .is_err(),
        "the refused client reached the target anyway"
    );

    // The first session is still a session: its request reaches the target.
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    assert_eq!(
        read_tpkt(&mut server).await,
        connection_request(PROTOCOL_SSL)
    );
}

/// The upgrade a browser sends as the client a trusted gateway forwards for.
async fn forwarded_upgrade_status(addr: SocketAddr, target: SocketAddr, client: &str) -> u16 {
    raw_upgrade_status(
        addr,
        &format!("/ws?target={target}"),
        &[("Origin", "http://test"), ("X-Forwarded-For", client)],
    )
    .await
}

/// A relay with room for `sessions` in all and `per_client` for one client
/// address, behind a gateway on the loopback that the relay trusts.
fn per_client_router(sessions: usize, per_client: usize, trusted: &[&str]) -> Router {
    let limits = SessionLimits {
        sessions: ConcurrencyLimit::new(sessions),
        clients: ClientLimit::new(per_client),
        ..Default::default()
    };
    let connect_timeout = limits.connect_timeout;
    build_router_with(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        limits,
        Dialer::tcp(connect_timeout),
        ServerTls::default(),
        trusted.iter().map(|c| Cidr::parse(c).unwrap()).collect(),
    )
}

#[tokio::test]
async fn relay_refuses_a_client_beyond_its_own_sessions() {
    // docs/design/2026-10-25-sessions-per-client.md (DEC-042): one person
    // may not hold every slot. With room for three sessions and one per
    // client address, the second session of one forwarded client is refused
    // before the upgrade while another client still gets in, and the refused
    // one never reaches the target. The refusal names the client, whose
    // address is what it was counted by.
    captured_log::watch_this_thread();
    let (target, listener) = target_listener().await;
    let addr = serve(per_client_router(3, 1, &["127.0.0.1"])).await;
    let _first = ws_target_forwarded(addr, &target.to_string(), "10.0.0.1").await;
    let _server = listener.accept().await.unwrap().0;
    assert_eq!(
        forwarded_upgrade_status(addr, target, "10.0.0.1").await,
        503
    );
    let refused: Vec<String> = logged("websocket client 10.0.0.1 via 127.0.0.1:")
        .into_iter()
        .filter(|line| line.contains(" refused: "))
        .collect();
    assert_eq!(refused.len(), 1, "{refused:#?}");
    assert!(
        refused[0].ends_with(" refused: all 1 sessions for one client address are in use"),
        "{refused:#?}"
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(100), listener.accept())
            .await
            .is_err(),
        "the refused client reached the target anyway"
    );
    assert_eq!(
        forwarded_upgrade_status(addr, target, "10.0.0.2").await,
        101,
        "another client"
    );
}

#[tokio::test]
async fn an_ipv6_client_is_one_client_across_its_64() {
    // R1-70 (docs/audit/2026-11-06-release-review/): behind a gateway that
    // forwards a visitor's full IPv6 address, one client could open its
    // sessions from as many addresses of its own /64. The ceiling counts
    // the /64, and the refusal names the address that asked and the /64 it
    // was counted by, which holds no session of its own address (Q1-12).
    captured_log::watch_this_thread();
    let (target, listener) = target_listener().await;
    let addr = serve(per_client_router(3, 1, &["127.0.0.1"])).await;
    let _first = ws_target_forwarded(addr, &target.to_string(), "2001:db8::1").await;
    let _server = listener.accept().await.unwrap().0;
    assert_eq!(
        forwarded_upgrade_status(addr, target, "2001:db8::2").await,
        503
    );
    let refused = logged("websocket client 2001:db8::2 via 127.0.0.1:");
    assert_eq!(refused.len(), 1, "{refused:#?}");
    assert!(
        refused[0].ends_with(" refused: all 1 sessions for client 2001:db8::/64 are in use"),
        "{refused:#?}"
    );
    assert_eq!(
        forwarded_upgrade_status(addr, target, "2001:db8:0:1::1").await,
        101,
        "another /64"
    );
}

#[tokio::test]
async fn an_ipv4_client_a_translator_carries_is_counted_as_its_ipv4_address() {
    // Q3-01 (docs/audit/2026-11-06-release-review/): an IPv4 client that
    // reaches an IPv6-only gateway through a stateless translator arrives as
    // 64:ff9b::a.b.c.d (RFC 6052 2.1), which the ceiling counts as the IPv4
    // address it carries, not by a /64 every such client shares. The
    // refusal names that address (Q1-12).
    captured_log::watch_this_thread();
    let (target, listener) = target_listener().await;
    let addr = serve(per_client_router(3, 1, &["127.0.0.1"])).await;
    let _first = ws_target_forwarded(addr, &target.to_string(), "192.0.2.1").await;
    let _server = listener.accept().await.unwrap().0;
    assert_eq!(
        forwarded_upgrade_status(addr, target, "64:ff9b::c000:201").await,
        503,
        "the IPv4 client that holds the slot"
    );
    let refused = logged("websocket client 64:ff9b::c000:201 via 127.0.0.1:");
    assert_eq!(refused.len(), 1, "{refused:#?}");
    assert!(
        refused[0].ends_with(" refused: all 1 sessions for client 192.0.2.1 are in use"),
        "{refused:#?}"
    );
    assert_eq!(
        forwarded_upgrade_status(addr, target, "64:ff9b::c000:202").await,
        101,
        "another IPv4 client behind the translator"
    );
}

#[tokio::test]
async fn a_clients_finished_session_frees_its_count() {
    // The count is given back with the slot, when the session task returns.
    let (target, listener) = target_listener().await;
    let addr = serve(per_client_router(3, 1, &["127.0.0.1"])).await;
    let ws = ws_target_forwarded(addr, &target.to_string(), "10.0.0.1").await;
    let mut server = listener.accept().await.unwrap().0;
    assert_eq!(
        forwarded_upgrade_status(addr, target, "10.0.0.1").await,
        503
    );
    drop(ws);
    wait_for_end(&mut server).await;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let status = forwarded_upgrade_status(addr, target, "10.0.0.1").await;
        if status == 101 {
            break;
        }
        assert_eq!(status, 503, "unexpected status while waiting for the count");
        assert!(Instant::now() < deadline, "the count was never freed");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn without_a_trusted_proxy_every_forwarded_client_is_the_peer() {
    // PRX-12: the header is believed from a trusted peer alone, so with none
    // named two forwarded clients are one address, the peer's, and the
    // second is refused by the first's count.
    let (target, listener) = target_listener().await;
    let addr = serve(per_client_router(3, 1, &[])).await;
    let _first = ws_target_forwarded(addr, &target.to_string(), "10.0.0.1").await;
    let _server = listener.accept().await.unwrap().0;
    assert_eq!(
        forwarded_upgrade_status(addr, target, "10.0.0.2").await,
        503
    );
}

#[tokio::test]
async fn no_per_client_ceiling_counts_nothing() {
    // Off by default: a relay with the flag at 0 takes as many sessions from
    // one address as the process-wide ceiling allows.
    let (target, listener) = target_listener().await;
    let addr = serve(per_client_router(2, 0, &["127.0.0.1"])).await;
    let _first = ws_target_forwarded(addr, &target.to_string(), "10.0.0.1").await;
    let _server = listener.accept().await.unwrap().0;
    let _second = ws_target_forwarded(addr, &target.to_string(), "10.0.0.1").await;
    let _server2 = listener.accept().await.unwrap().0;
    assert_eq!(
        forwarded_upgrade_status(addr, target, "10.0.0.1").await,
        503,
        "the process-wide ceiling, not the client's"
    );
}

#[tokio::test]
async fn a_finished_session_frees_its_slot() {
    // The permit is held for the life of the session and released with it;
    // held any longer the first --max-sessions clients would use the relay
    // up for good.
    let (target, listener) = target_listener().await;
    let addr = serve(build_router(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            sessions: ConcurrencyLimit::new(1),
            ..Default::default()
        },
    ))
    .await;
    let ws = ws_target(addr, &target.to_string()).await;
    let mut server = listener.accept().await.unwrap().0;
    drop(ws);
    // The session ends when the browser goes away; the target sees that as
    // the end of its connection.
    wait_for_end(&mut server).await;

    // The permit is dropped when the session task returns, a moment after
    // the socket it held, so the next upgrade is polled for rather than
    // assumed.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let status = second_upgrade_status(addr, target).await;
        if status == 101 {
            break;
        }
        assert_eq!(status, 503, "unexpected status while waiting for the slot");
        assert!(Instant::now() < deadline, "the slot was never freed");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn an_upgraded_session_holds_its_connection_slot() {
    // PRX-05: the connection ceiling is what bounds the descriptors, and an
    // upgraded websocket keeps its descriptor -- and the target socket it
    // dialled -- for the whole session. The hyper connection future returns
    // at the upgrade, so a permit released with it would count the session's
    // connection only until it became a session: with the ceiling at one, a
    // second connection must wait in the kernel's backlog for as long as the
    // session runs.
    let (target, listener) = target_listener().await;
    let addr = serve_limited(loopback_router(), ConcurrencyLimit::new(1)).await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let mut server = listener.accept().await.unwrap().0;

    let mut second = tokio::net::TcpStream::connect(addr).await.unwrap();
    second
        .write_all(b"GET / HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut peek = [0u8; 16];
    assert!(
        tokio::time::timeout(Duration::from_millis(300), second.read(&mut peek))
            .await
            .is_err(),
        "a second connection was served while the session held the only slot"
    );

    // The session itself is untouched by the ceiling it is holding.
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    assert_eq!(
        read_tpkt(&mut server).await,
        connection_request(PROTOCOL_SSL)
    );

    // And the slot comes back when the session ends, request and all. Both
    // ends go away, and the relay ends with whichever it notices first.
    drop(ws);
    drop(server);
    let mut raw = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), second.read_to_end(&mut raw))
        .await
        .expect("the slot was never freed")
        .unwrap();
    assert_eq!(parse_http(&raw).status, 200);
}

// ---------------------------------------------------------------- the policy frame

/// The relay's first message, after the dial and before any server byte, is
/// the frame the one writer in `remo-tls` makes from the relay's flags:
/// with none of the three given, the trust anchors of the system roots
/// (D4 of the design: the browser carries no root store of its own), which
/// both machines that run this have.
#[tokio::test]
async fn the_default_policy_sends_the_hosts_roots_first() {
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (mut srv, _) = listener.accept().await.unwrap();
    let frame = expect_policy_frame(&mut ws).await;
    assert_eq!(frame.kind(), PolicyKind::Roots);
    assert!(frame.entries() > 0, "the host's roots are in the frame");
    assert_eq!(frame.name(), "127.0.0.1");
    // Before any server byte: the target has written nothing yet, and the
    // next message is what it writes.
    srv.write_all(&plain_connection_confirm()).await.unwrap();
    assert_eq!(expect_binary(&mut ws).await, plain_connection_confirm());
}

/// The subjectPublicKeyInfo field the frame gives the trust anchor of the
/// certificate at `path`: webpki's anchor of it, which holds the SEQUENCE's
/// contents with its tag and length left off, behind the 16-bit length the
/// frame writes before each anchor field. Made by rustls's
/// `RootCertStore::add`, which makes an anchor as the
/// `add_parsable_certificates` that `remo-tls` reads `--server-ca` with
/// does, so the test reads no DER itself.
fn anchor_key_field(path: &std::path::Path) -> Vec<u8> {
    let mut store = rustls::RootCertStore::empty();
    store
        .add(CertificateDer::from_pem_file(path).unwrap())
        .unwrap();
    let key = store.roots[0].subject_public_key_info.as_ref();
    let mut field = u16::try_from(key.len()).unwrap().to_be_bytes().to_vec();
    field.extend_from_slice(key);
    field
}

/// --server-ca: its certificate rides in the frame as one more anchor on
/// top of the system roots, so the browser checks what the operator named.
/// The count alone would pass with any one anchor in its place, so the
/// frame is also shown to carry this certificate's key.
#[tokio::test]
async fn a_server_ca_is_sent_among_the_roots() {
    let (target, listener) = target_listener().await;
    let addr = serve(loopback_router()).await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let _srv = listener.accept().await.unwrap();
    let system = expect_policy_frame(&mut ws).await.entries();

    let ca = fixture("rsa-cert.pem");
    let addr = serve(pinned_loopback_router(&ca)).await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let _srv = listener.accept().await.unwrap();
    assert_eq!(connected_to(&expect_step(&mut ws).await), target);
    let bytes = expect_binary(&mut ws).await;
    let frame = PolicyFrame::parse(&bytes).unwrap();
    assert_eq!(frame.kind(), PolicyKind::Roots);
    assert_eq!(
        frame.entries(),
        system + 1,
        "the --server-ca certificate is one anchor more than the system's"
    );
    let key = anchor_key_field(&ca);
    assert!(
        bytes.windows(key.len()).any(|field| field == key),
        "the frame carries no anchor with the --server-ca certificate's key"
    );
}

/// --server-pin: the frame carries the pins and no root, so no handshake
/// the browser completes is with a key no pin names (DANE-EE, RFC 7671
/// section 5.1); grd's kind of server, which no CA check takes, is reached
/// this way.
#[tokio::test]
async fn a_pin_router_sends_a_pins_frame_carrying_the_pin() {
    let addr = serve(pin_router(&[GRD_PIN])).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (mut srv, _) = listener.accept().await.unwrap();
    let frame = expect_policy_frame(&mut ws).await;
    assert_eq!(frame.kind(), PolicyKind::Pins);
    assert_eq!(frame.entries(), 1);
    assert_eq!(frame.pins()[0].to_string(), GRD_PIN);

    // And the session relays after it: the TLS is the browser's now, and
    // the relay reads none of it.
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    assert_eq!(read_tpkt(&mut srv).await, connection_request(PROTOCOL_SSL));
}

/// --insecure-server-tls: the frame says so, and the session's own warning
/// line is `proxy_cli.rs`'s to read off the binary's log.
#[tokio::test]
async fn an_insecure_router_sends_an_insecure_frame() {
    let addr = serve(insecure_loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let _srv = listener.accept().await.unwrap();
    let frame = expect_policy_frame(&mut ws).await;
    assert_eq!(frame.kind(), PolicyKind::Insecure);
    assert_eq!(frame.entries(), 0);
}

/// A policy the frame cannot carry, 65 pins where it carries 64, is the
/// relay's own failure and closes `1011 policy cannot be sent` (BT-P5). The
/// binary refuses such a policy at start-up, so a running proxy meets it only
/// if the system bundle grows past the caps after; a router built without
/// that check, as here, meets it for every session.
#[tokio::test]
async fn a_policy_the_frame_cannot_carry_cannot_be_sent() {
    // Base64 of 32 bytes is 43 characters and a pad; digits are in its
    // alphabet, and an `A` last leaves no stray bits.
    let pins: Vec<String> = (0..65).map(|i| format!("sha256//{i:042}A=")).collect();
    let addr = serve(build_router_with_server_tls(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits::default(),
        ServerTls::pinning(&pins).unwrap(),
    ))
    .await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (mut srv, _) = listener.accept().await.unwrap();
    assert_eq!(connected_to(&expect_step(&mut ws).await), target);
    expect_close(&mut ws, CloseCode::Error, "policy cannot be sent").await;
    assert_eq!(read_to_eof(&mut srv).await, b"", "the target got a byte");
}

/// The frame's name is the host part of the target as the relay dialed it,
/// which for `[::1]:port` is the address inside the brackets: splitting on
/// ':' gave "[", which no certificate could match (PRX-09), and an address
/// is what the browser sends no SNI for (RFC 6066 section 3).
#[tokio::test]
async fn a_bracketed_ipv6_target_names_the_address_alone() {
    let (target, listener) = v6_target_listener().await;
    let addr = serve(pinned_router(&fixture("v6-cert.pem"), v6_loopback_policy())).await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let _srv = listener.accept().await.unwrap();
    assert_eq!(expect_policy_frame(&mut ws).await.name(), "::1");
}

/// A target given as a name is named as such, so the browser puts it, and
/// only it, in the hello (PRX-15), and checks the certificate against it.
#[tokio::test]
async fn a_name_target_is_named_as_a_name() {
    let (target, listener) = target_listener().await;
    let targets = policy(&["localhost"], &["127.0.0.0/8", "[::1/128]"]);
    let addr = serve(pinned_router(&fixture("rsa-cert.pem"), targets)).await;
    let mut ws = ws_target(addr, &format!("localhost:{}", target.port())).await;
    let _srv = listener.accept().await.unwrap();
    assert_eq!(expect_policy_frame(&mut ws).await.name(), "localhost");
}

// ---------------------------------------------------------------- a pipe after it

#[tokio::test]
async fn a_first_frame_the_relay_cannot_read_ends_the_session() {
    // A first message over the bound is not one the relay can carry, and it
    // leaves the socket writable, so the browser is told in the relay's own
    // terms rather than with the abnormal 1006 of a dropped socket (PRX-04,
    // PRX-18). 65,716 is one past `MAX_RELAY_MESSAGE`, written out so that a
    // bound that moved would move this test with it. It starts as a TPKT
    // does, `03 00`, so that the shape check passes it and only the bound
    // refuses it (BT-P7): a message of anything else is refused by the shape
    // check with the same close, and held nothing to the bound.
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (mut srv, _) = listener.accept().await.unwrap();
    let mut oversized = vec![0x5a; 65_716];
    oversized[..2].copy_from_slice(&[0x03, 0x00]);
    ws.send(Message::Binary(oversized.into())).await.unwrap();
    expect_policy_frame(&mut ws).await;
    expect_close(&mut ws, CloseCode::Policy, "unexpected message").await;
    // Nothing of it was forwarded: the target sees the end of a session
    // that never sent a byte.
    assert_eq!(read_to_eof(&mut srv).await, b"");
}

#[tokio::test]
async fn client_close_right_after_the_frame_ends_the_session() {
    // A browser that closes first is not refused: the relay answers its
    // closing handshake, so the page sees the normal closure it asked for
    // instead of a reset (RFC 6455 section 5.5.1, PRX-18).
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (mut srv, _) = listener.accept().await.unwrap();
    ws.close(None).await.unwrap();
    // The handshake completes: the stream ends without the reset a dropped
    // socket gives.
    assert_eq!(drain_to_end(&mut ws).await, None, "clean close");
    assert_eq!(read_to_eof(&mut srv).await, b"");
}

#[tokio::test]
async fn the_request_is_forwarded_verbatim_before_any_reply() {
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (mut srv, _) = listener.accept().await.unwrap();
    let payload = connection_request(PROTOCOL_SSL);
    ws.send(Message::Binary(payload.clone().into()))
        .await
        .unwrap();
    let mut got = vec![0u8; payload.len()];
    srv.read_exact(&mut got).await.unwrap();
    assert_eq!(got, payload);
}

// ---------------------------------------------------------------- RDP's shape

/// The next message is the relay's close, with `code` and `reason`, and
/// nothing came before it: no byte of what was refused reached the browser.
/// Five seconds of real time for it, so that a relay that refuses nothing
/// fails the test rather than hang it.
async fn expect_close(ws: &mut Ws, code: CloseCode, reason: &str) {
    let next = tokio::time::timeout(Duration::from_secs(5), next_message(ws))
        .await
        .unwrap_or_else(|_| panic!("no close within 5 s: the relay refused nothing"));
    match next {
        Some(Ok(Message::Close(Some(frame)))) => {
            assert_eq!(frame.code, code);
            assert_eq!(frame.reason, reason);
        }
        other => panic!("expected the relay's close, got {other:?}"),
    }
}

#[tokio::test]
async fn a_reply_that_is_not_rdp_is_refused_and_none_of_it_reaches_the_browser() {
    // The relay reads nothing of the session, but it does look at the first
    // byte the target sends: a relay of bytes it cannot read would otherwise
    // tunnel to whatever an allowlist rule permits, and read back its
    // answers (decided 2026-10-10). An RDP server answers a Connection
    // Request with a TPKT, whose first byte is its version, 3 (RFC 1006
    // section 6); an HTTP server answers the same bytes with a status line.
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (mut srv, _) = listener.accept().await.unwrap();
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    read_tpkt(&mut srv).await;
    srv.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n")
        .await
        .unwrap();
    expect_policy_frame(&mut ws).await;
    expect_close(&mut ws, CloseCode::Error, "target is not RDP").await;
    assert_eq!(drain_to_end(&mut ws).await, None, "clean close after it");
}

#[tokio::test]
async fn a_target_that_speaks_first_and_is_not_rdp_is_refused_at_its_first_byte() {
    // An SSH server sends its banner as the connection opens (RFC 4253
    // section 4.2), before the browser has said anything. It is refused on
    // that first byte, whether or not the browser has sent its Connection
    // Request yet, so the browser gets no byte of it. A Connection Request
    // the browser sent first may still have crossed before the banner was
    // looked at, as the design allows; this browser sends none, so the
    // target gets nothing either.
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (mut srv, _) = listener.accept().await.unwrap();
    srv.write_all(b"SSH-2.0-x\r\n").await.unwrap();
    expect_policy_frame(&mut ws).await;
    expect_close(&mut ws, CloseCode::Error, "target is not RDP").await;
    assert_eq!(read_to_eof(&mut srv).await, b"", "the target got a byte");
}

#[tokio::test]
async fn a_first_message_that_is_not_rdp_is_refused_and_none_of_it_reaches_the_target() {
    // The browser's half of the check: its first message is the Connection
    // Request, which starts with a TPKT header, 3 and then a reserved 0. An
    // HTTP request to an admin page behind the allowlist does not.
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (mut srv, _) = listener.accept().await.unwrap();
    ws.send(Message::Binary(
        b"GET /admin HTTP/1.1\r\nHost: inside\r\n\r\n"
            .to_vec()
            .into(),
    ))
    .await
    .unwrap();
    expect_policy_frame(&mut ws).await;
    expect_close(&mut ws, CloseCode::Policy, "unexpected message").await;
    assert_eq!(read_to_eof(&mut srv).await, b"", "the target got a byte");
}

#[tokio::test]
async fn a_first_message_that_is_not_rdp_is_refused_after_the_target_has_passed() {
    // The browser's check holds whether or not the target's has already
    // passed (BT-P8): a target that speaks first with `0x03`, as a TPKT
    // service does, is relayed, and the browser's first message, an HTTP
    // request here, is still refused and none of it reaches the target. A
    // relay that checked the browser only while the target had not answered
    // passed every other test.
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (mut srv, _) = listener.accept().await.unwrap();
    srv.write_all(&plain_connection_confirm()).await.unwrap();
    expect_policy_frame(&mut ws).await;
    assert_eq!(expect_binary(&mut ws).await, plain_connection_confirm());
    ws.send(Message::Binary(
        b"GET /admin HTTP/1.1\r\nHost: inside\r\n\r\n"
            .to_vec()
            .into(),
    ))
    .await
    .unwrap();
    expect_close(&mut ws, CloseCode::Policy, "unexpected message").await;
    assert_eq!(read_to_eof(&mut srv).await, b"", "the target got a byte");
}

#[tokio::test]
async fn a_second_message_before_the_target_has_answered_is_refused() {
    // The Connection Request is the one thing that crosses before both
    // checks have passed: an RDP client waits for the Confirm before it
    // sends anything else, so a second message while the target has said
    // nothing is not RDP's, and relaying it would feed a service that never
    // answers whatever the browser liked.
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (mut srv, _) = listener.accept().await.unwrap();
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    assert_eq!(read_tpkt(&mut srv).await, connection_request(PROTOCOL_SSL));
    expect_policy_frame(&mut ws).await;
    expect_close(&mut ws, CloseCode::Policy, "unexpected message").await;
    assert_eq!(
        read_to_eof(&mut srv).await,
        b"",
        "the second message crossed"
    );
}

#[tokio::test]
async fn a_first_read_of_the_version_byte_alone_passes() {
    // The target's check is its first byte, and a read may return just
    // that: the version on its own is a TPKT's start, and what follows it
    // is relayed unread like everything after.
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    let (mut srv, _) = listener.accept().await.unwrap();
    read_tpkt(&mut srv).await;
    let confirm = plain_connection_confirm();
    srv.write_all(&confirm[..1]).await.unwrap();
    expect_policy_frame(&mut ws).await;
    assert_eq!(expect_binary(&mut ws).await, [0x03]);
    srv.write_all(&confirm[1..]).await.unwrap();
    let mut got = Vec::new();
    while got.len() < confirm.len() - 1 {
        got.extend(expect_binary(&mut ws).await);
    }
    assert_eq!(got, confirm[1..]);
    // The check is behind it, and the browser's next message goes through.
    ws.send(Message::Binary(b"records".to_vec().into()))
        .await
        .unwrap();
    let mut got = [0u8; 7];
    srv.read_exact(&mut got).await.unwrap();
    assert_eq!(&got, b"records");
}

// ---------------------------------------------------------------- the relay

/// A session up to the relay: the frame read off, the browser's request
/// carried to the target and the target's plain confirm carried back, which
/// is the X.224 exchange a login starts with, now relayed as bytes.
async fn relayed_session(addr: SocketAddr, listener: &tokio::net::TcpListener) -> (Ws, TcpStream) {
    let target = listener.local_addr().unwrap();
    let mut ws = ws_target(addr, &target.to_string()).await;
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    let srv = accept_and_confirm(listener, &plain_connection_confirm()).await;
    expect_policy_frame(&mut ws).await;
    assert_eq!(expect_binary(&mut ws).await, plain_connection_confirm());
    (ws, srv)
}

#[tokio::test]
async fn a_session_relays_both_ways_after_the_frame() {
    let addr = serve(loopback_router()).await;
    let (_target, listener) = target_listener().await;
    let (mut ws, mut srv) = relayed_session(addr, &listener).await;

    // browser -> server: each message is one write, in order.
    for i in 0..3u8 {
        let pdu = vec![i; 50];
        ws.send(Message::Binary(pdu.clone().into())).await.unwrap();
        let mut got = vec![0u8; 50];
        srv.read_exact(&mut got).await.unwrap();
        assert_eq!(got, pdu);
    }

    // server -> browser: bytes come back as binary frames, in order.
    srv.write_all(b"display stream").await.unwrap();
    let mut got = Vec::new();
    while got.len() < 14 {
        got.extend(expect_binary(&mut ws).await);
    }
    assert_eq!(got, b"display stream");
}

#[tokio::test]
async fn text_and_ping_frames_are_ignored_during_the_relay() {
    let addr = serve(loopback_router()).await;
    let (_target, listener) = target_listener().await;
    let (mut ws, mut srv) = relayed_session(addr, &listener).await;

    ws.send(Message::Text("ignored".into())).await.unwrap();
    ws.send(Message::Ping(vec![1, 2, 3].into())).await.unwrap();
    ws.send(Message::Binary(b"after".to_vec().into()))
        .await
        .unwrap();
    let mut got = vec![0u8; 5];
    srv.read_exact(&mut got).await.unwrap();
    assert_eq!(got, b"after");
    // The Ping is answered by the websocket layer, not forwarded.
    match next_message(&mut ws).await {
        Some(Ok(Message::Pong(p))) => assert_eq!(p, vec![1, 2, 3]),
        other => panic!("expected a Pong, got {other:?}"),
    }
}

#[tokio::test]
async fn the_relay_pings_an_idle_browser() {
    // A still desktop moves no bytes, so a stateful middlebox on the path
    // may drop the connection as idle and leave the browser the abnormal
    // 1006; the relay keeps it warm with a websocket Ping every interval
    // (docs/design/2026-10-19-websocket-keepalive.md).
    const KEEPALIVE: Duration = Duration::from_millis(150);
    let addr = serve(build_router(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            keepalive: Some(KEEPALIVE),
            ..Default::default()
        },
    ))
    .await;
    let (_target, listener) = target_listener().await;
    let (mut ws, _srv) = relayed_session(addr, &listener).await;

    // Nothing moves either way; within a few intervals a Ping arrives.
    let got = within_real(REAL_PATIENCE, next_message(&mut ws))
        .await
        .expect("a keepalive ping within real time");
    match got {
        Some(Ok(Message::Ping(_))) => {}
        other => panic!("expected a keepalive Ping, got {other:?}"),
    }
}

#[tokio::test]
async fn no_keepalive_means_no_ping() {
    // With the interval off (the default), an idle session gets no Ping;
    // only its idle timer, far away, would ever close it.
    let addr = serve(loopback_router()).await;
    let (_target, listener) = target_listener().await;
    let (mut ws, _srv) = relayed_session(addr, &listener).await;

    // A full second, many times the interval the test above pings on; a
    // relay that kept no keepalive off stays silent.
    let quiet = tokio::time::timeout(Duration::from_secs(1), next_message(&mut ws)).await;
    assert!(
        quiet.is_err(),
        "an idle session with no keepalive stayed silent, got {quiet:?}"
    );
}

#[tokio::test]
async fn a_keepalive_ping_does_not_reset_the_idle_timer() {
    // A keepalive keeps the connection warm but is not session traffic, so
    // the idle timer still ends a session that carries no data -- even while
    // pings go out and the browser's pongs come back. If either counted as
    // activity this session would never end.
    const KEEPALIVE: Duration = Duration::from_millis(100);
    const IDLE: Duration = Duration::from_secs(1);
    let addr = serve(build_router(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            keepalive: Some(KEEPALIVE),
            idle_timeout: IDLE,
            ..Default::default()
        },
    ))
    .await;
    let (_target, listener) = target_listener().await;
    let (mut ws, mut srv) = relayed_session(addr, &listener).await;

    // Keep the browser side polled so its runtime answers each Ping with a
    // Pong that reaches the proxy; the target side sees EOF when the idle
    // timer ends the relay despite the pings.
    let drain = tokio::spawn(async move { while next_message(&mut ws).await.is_some() {} });
    let eof = within_real(REAL_PATIENCE, read_to_eof(&mut srv))
        .await
        .expect("the idle timer ends the relay despite pings");
    assert_eq!(eof, b"", "the target sees a clean end at the idle timeout");
    drain.abort();
}

#[tokio::test]
async fn a_message_at_the_bound_passes_through() {
    // The other side of PRX-04's cap: 65,715 is `MAX_RELAY_MESSAGE`, a
    // 65,535-byte PDU as four TLS records of 29 bytes' framing each plus
    // the relay's slack, and the bound is inclusive, so the largest message
    // the browser's TLS makes of the largest TPKT frame is not cut short.
    let addr = serve(loopback_router()).await;
    let (_target, listener) = target_listener().await;
    let (mut ws, mut srv) = relayed_session(addr, &listener).await;

    let big = vec![0x5a; 65_715];
    ws.send(Message::Binary(big.clone().into())).await.unwrap();
    let mut got = vec![0u8; big.len()];
    srv.read_exact(&mut got).await.unwrap();
    assert_eq!(got, big);
}

#[tokio::test]
async fn a_message_past_the_bound_is_rejected() {
    let addr = serve(loopback_router()).await;
    let (_target, listener) = target_listener().await;
    let (mut ws, mut srv) = relayed_session(addr, &listener).await;

    ws.send(Message::Binary(vec![0x5a; 65_716].into()))
        .await
        .unwrap();
    // The server side sees the session end without receiving the message:
    // nothing of it is buffered, let alone forwarded.
    let eof = tokio::time::timeout(Duration::from_secs(5), read_to_eof(&mut srv))
        .await
        .expect("the oversized message ends the session");
    assert_eq!(eof, b"");
    // The browser is told in the same terms as a first frame the relay
    // cannot read (`a_first_frame_the_relay_cannot_read_ends_the_session`):
    // it is the same mistake, and it is the browser's, so it is a refusal
    // and not a target that failed (PRX-18).
    match next_message(&mut ws).await {
        Some(Ok(Message::Close(Some(frame)))) => {
            assert_eq!(frame.code, CloseCode::Policy);
            assert_eq!(frame.reason, "unexpected message");
        }
        other => panic!("expected a Close frame, got {other:?}"),
    }
    // What follows it is the socket let go of, with no closing handshake: the
    // relay cannot read past the frame that broke the session, so the close
    // frame above is the last thing that gets through, and the stream ends
    // at once. How it ends is the kernel's: a reset where the frame's bytes
    // were still unread in the relay's receive buffer, which is what a page
    // sees, or an ordinary end of stream where they had not yet arrived
    // when the socket was dropped, which loopback on a busy Mac does now and
    // then (MAC-11, docs/audit/2026-09-23-proxy-on-macos.md). Either is the
    // end this test is about; what it refuses is a stream that stays open.
    let ended = tokio::time::timeout(Duration::from_secs(5), drain_to_end(&mut ws)).await;
    assert!(
        ended.is_ok(),
        "the stream stayed open after the close frame"
    );
}

#[tokio::test]
async fn server_eof_sends_a_close_frame() {
    // A session that ran and ended is a normal closure, so the page can
    // tell it from the abnormal 1006 of a socket that was dropped
    // (PRX-18); the reason says which side stopped and nothing more.
    let addr = serve(loopback_router()).await;
    let (_target, listener) = target_listener().await;
    let (mut ws, srv) = relayed_session(addr, &listener).await;
    drop(srv);
    match next_message(&mut ws).await {
        Some(Ok(Message::Close(Some(frame)))) => {
            assert_eq!(frame.code, CloseCode::Normal);
            assert_eq!(frame.reason, "server side ended");
        }
        other => panic!("expected a Close frame, got {other:?}"),
    }
    assert_eq!(drain_to_end(&mut ws).await, None, "clean close after it");
}

#[tokio::test]
async fn a_refusal_after_the_pages_connection_request_ends_cleanly() {
    // R4-01 (docs/audit/2026-11-06-release-review/): the page sends its
    // Connection Request the moment the socket opens (RdpSession::login), and
    // the relay reads nothing of the browser's during the dial. A refusal
    // after a slow dial found the request unread, and a socket dropped with
    // bytes unread ends in a reset (RFC 9112 9.6), which Chrome reports as
    // 1006 with no reason: the card said the network had dropped the
    // connection to a proxy that was there, about a server that was not.
    // The relay reads what the browser still sends up to the close that
    // answers its own, as RFC 6455 5.5.1 and 7.1.1 ask, so the end is clean
    // and the close the page reads is the relay's.
    let addr = serve(build_router_with_dialer(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits::default(),
        Dialer::new(|_target, _policy| async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            Err(remo_proxy::TargetError::Io(std::io::Error::other(
                "the dial ended",
            )))
        }),
    ))
    .await;
    let mut ws = ws_target(addr, "127.0.0.1:3389").await;
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    expect_close(&mut ws, CloseCode::Error, "target unavailable").await;
    assert_eq!(drain_to_end(&mut ws).await, None, "clean close after it");
}

#[tokio::test]
async fn a_close_never_answered_holds_the_session_for_seconds_alone() {
    // R4-01's bound: a browser that took the close and never answers it,
    // one that has gone, holds its session's slot for 5 s, not for
    // --idle-timeout (ten minutes here, four hours where a deployment raises it).
    const ANSWER: Duration = Duration::from_secs(5);
    // The wait starts when the close is sent, one loopback read before the
    // pause, so the reading is held to the 5 s far more closely than
    // ARMED_BEFORE_THE_PAUSE's 2 s, under which 3 s passed (Q1-11,
    // docs/audit/2026-11-06-release-review/).
    const CLOSE_READ_BEFORE_THE_PAUSE: Duration = Duration::from_millis(500);
    let sessions = ConcurrencyLimit::new(1);
    let addr = serve(build_router_with_dialer(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            sessions: sessions.clone(),
            ..Default::default()
        },
        Dialer::new(|_target, _policy| async {
            Err(remo_proxy::TargetError::Io(std::io::Error::other(
                "the dial ended",
            )))
        }),
    ))
    .await;
    let mut ws = ws_target(addr, "127.0.0.1:3389").await;
    expect_close(&mut ws, CloseCode::Error, "target unavailable").await;
    // Read and never answered: nothing polls this socket again, so its
    // answer stays queued in the test's client. Nothing crosses loopback
    // from here (MAC-06).
    let clock = PausedClock::pause();
    let released = within_real(REAL_PATIENCE, sessions.acquire()).await;
    assert!(
        matches!(released, Ok(Some(_))),
        "the session never ended: it waits on an answer that never comes"
    );
    clock.assert_armed_within(
        ANSWER,
        CLOSE_READ_BEFORE_THE_PAUSE,
        "a close never answered",
    );
    drop(ws);
}

#[tokio::test]
async fn a_relay_that_ends_with_input_unread_closes_cleanly() {
    // R4-01 in the relay: a session it ends while the page's input is still
    // arriving, here a message after the one it refused, larger than the
    // relay reads at a time so that most of it waits in the kernel. The
    // close the page reads is the relay's, not a reset after it.
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (mut srv, _) = listener.accept().await.unwrap();
    let mut after = vec![0x5a; 32 * 1024];
    after[..2].copy_from_slice(&[0x03, 0x00]);
    for message in [
        connection_request(PROTOCOL_SSL),
        connection_request(PROTOCOL_SSL),
        after,
    ] {
        ws.send(Message::Binary(message.into())).await.unwrap();
    }
    assert_eq!(read_tpkt(&mut srv).await, connection_request(PROTOCOL_SSL));
    expect_policy_frame(&mut ws).await;
    expect_close(&mut ws, CloseCode::Policy, "unexpected message").await;
    assert_eq!(drain_to_end(&mut ws).await, None, "clean close after it");
}

#[tokio::test]
async fn a_target_that_closes_before_its_first_byte_has_failed() {
    // BT-P3: a target that accepts and closes before it has said anything,
    // a port forwarder whose backend is down, is no session that ran, and a
    // page told 1000 would report a clean end of a session that never
    // began. It failed, as one refused at the dial did (PRX-18).
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (srv, _) = listener.accept().await.unwrap();
    drop(srv);
    expect_policy_frame(&mut ws).await;
    expect_close(&mut ws, CloseCode::Error, "server side failed").await;
}

#[tokio::test]
async fn a_target_that_breaks_mid_session_is_not_a_clean_end() {
    // PRX-18: a session the target tore down is not a session that ended.
    // Whichever leg of the relay notices first -- the read that gets the
    // reset, or the next write from the browser onto the dead socket --
    // the page must learn that the upstream leg failed, because 1000 would
    // tell it the session finished and there is nothing to report.
    let addr = serve(loopback_router()).await;
    let (_target, listener) = target_listener().await;
    let (mut ws, mut srv) = relayed_session(addr, &listener).await;
    // The relay forwards the frame in one write, so all 64 bytes sit in the
    // target's receive queue as one segment; reading 8 of them leaves the
    // rest unread, and a socket closed with bytes still queued answers with
    // a reset instead of a FIN. That is the difference under test: a reset
    // is a session that broke, where the orderly shutdown of
    // `server_eof_sends_a_close_frame` is a session that ended.
    ws.send(Message::Binary(vec![0x5a; 64].into()))
        .await
        .unwrap();
    let mut got = [0u8; 8];
    srv.read_exact(&mut got).await.unwrap();
    drop(srv);
    // Input the page sends after that has nowhere to go either.
    let _ = ws.send(Message::Binary(vec![0x5a; 64].into())).await;
    match next_message(&mut ws).await {
        Some(Ok(Message::Close(Some(frame)))) => {
            assert_eq!(frame.code, CloseCode::Error);
            assert_eq!(frame.reason, "server side failed");
        }
        other => panic!("expected a Close frame, got {other:?}"),
    }
}

#[tokio::test]
async fn client_close_frame_ends_the_session_and_the_server_sees_eof() {
    let addr = serve(loopback_router()).await;
    let (_target, listener) = target_listener().await;
    let (mut ws, mut srv) = relayed_session(addr, &listener).await;
    ws.close(None).await.unwrap();
    assert_eq!(read_to_eof(&mut srv).await, b"");
}

#[tokio::test]
async fn client_dropping_the_socket_ends_the_session() {
    let addr = serve(loopback_router()).await;
    let (_target, listener) = target_listener().await;
    let (ws, mut srv) = relayed_session(addr, &listener).await;
    drop(ws);
    assert_eq!(read_to_eof(&mut srv).await, b"");
}

// The deadline tests below run the steps they wait for on the real clock and
// pause it after the last one that crosses loopback, so the one timer the
// paused clock can reach is the proxy's deadline under test, and they wait for
// its effect in real time (`within_real`). A test that paused first, or kept its
// patience on the paused clock, had the clock leap past loopback bytes still in
// flight on macOS (MAC-06). The paused clock's reading once the effect has
// arrived is how long the deadline was, which each holds to its documented
// value (`PausedClock::assert_within`).

#[tokio::test]
async fn relay_closes_after_idle_timeout() {
    let addr = serve(loopback_router()).await;
    let (_target, listener) = target_listener().await;
    let (_ws, mut srv) = relayed_session(addr, &listener).await;
    let clock = PausedClock::pause();
    // Neither side moves a byte: the default idle timeout ends the relay.
    let eof = within_real(REAL_PATIENCE, read_to_eof(&mut srv)).await;
    assert_eq!(eof.expect("idle timeout fires"), b"");
    // The target's end of stream is what says the deadline fired, and the
    // relay arms its wait for the browser's close answer right behind it,
    // which the paused clock may be stepped toward before that end is read
    // (MAC-11).
    clock.assert_within_then(RELAY_IDLE_DEADLINE, CLOSE_ANSWER_WAIT, "idle relay");
}

/// What each end of the session below asks the kernel to buffer: the
/// proxy's send buffer and the browser's receive buffer. Linux keeps to it
/// (it doubles the number, and a non-reading peer then took 9 KB in a probe
/// on testhost on 2026-10-10); macOS raises both to its own floors on loopback
/// (the same probe: 137 KB on a Mac, and 552 KB with neither set).
const SMALL_SOCKET_BUFFER: u32 = 4096;

/// How many trust anchors `inflated_server_ca` writes, and how long each
/// one's subject is: forty of 16,000 bytes make a frame of about 700 KB
/// with the system roots, past what either machine's loopback takes from a
/// peer that does not read, and inside the frame's 1 MiB cap with room for
/// a system bundle twice the size of either machine's.
const INFLATED_ANCHORS: usize = 40;
const INFLATED_SUBJECT: usize = 16_000;

/// A `--server-ca` bundle in `dir` of `INFLATED_ANCHORS` certificates, each
/// its own anchor with a subject of `INFLATED_SUBJECT` bytes, for a policy
/// frame larger than the loopback will hold.
fn inflated_server_ca(dir: &std::path::Path) -> std::path::PathBuf {
    server_ca_bundle(dir, INFLATED_ANCHORS, INFLATED_SUBJECT)
}

#[tokio::test]
async fn a_browser_that_never_reads_the_frame_is_ended_at_the_idle_timeout() {
    // The frame is sent after the dial and before the relay, where neither
    // the relay's idle timer nor --max-session-duration reaches. A browser
    // that upgrades and then never reads leaves the send waiting on a full
    // socket, and the session held its slot, its connection slot and a TCP
    // connection to the target for as long as the browser liked. The send
    // runs under --idle-timeout, as every step from the dial on does
    // (decided 2026-10-10).
    //
    // The send waits only for a frame larger than everything between the
    // proxy's write and the browser's read, and neither half of that can be
    // had alone on both machines: a frame is at most 1 MiB, which Linux's
    // loopback takes whole from a peer that does not read, and macOS raises
    // a small socket buffer to its own floor. So both: buffers asked small,
    // which is what holds on Linux (the proxy's through its listening
    // socket, whose size the sockets it accepts inherit), and a frame of
    // about 700 KB from an inflated --server-ca, which is what holds on
    // macOS. The frame's size is asserted, so that a bundle the proxy reads
    // as fewer anchors fails here and not as a test that passes for nothing;
    // and so is what reached the browser, below, since a loopback that took
    // the whole frame would pass the rest of the test for nothing too.
    //
    // 20 s, far over ARMED_BEFORE_THE_PAUSE's 2 s, which a paused clock
    // reaches at no cost: at 2 s no reading fell short of it, and the send's
    // deadline cut tenfold passed (Q1-11,
    // docs/audit/2026-11-06-release-review/).
    const IDLE: Duration = Duration::from_secs(20);
    captured_log::watch_this_thread();
    let dir = tempfile::tempdir().unwrap();
    let server_ca = inflated_server_ca(dir.path());
    let frame = ServerTls::verifying(std::slice::from_ref(&server_ca))
        .unwrap()
        .policy_frame("127.0.0.1")
        .unwrap()
        .bytes
        .len();
    assert!(
        frame > 600_000,
        "the inflated frame is {frame} bytes, within what macOS's loopback holds"
    );

    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.set_send_buffer_size(SMALL_SOCKET_BUFFER).unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let proxy = socket.listen(16).unwrap();
    let addr = proxy.local_addr().unwrap();
    tokio::spawn(serve_http(
        proxy,
        build_router_with_server_tls(
            None,
            loopback_policy(),
            OriginPolicy::default(),
            SessionLimits {
                idle_timeout: IDLE,
                ..Default::default()
            },
            ServerTls::verifying(&[server_ca]).unwrap(),
        ),
        ConcurrencyLimit::default(),
    ));

    let (target, listener) = target_listener().await;
    let browser = tokio::net::TcpSocket::new_v4().unwrap();
    browser.set_recv_buffer_size(SMALL_SOCKET_BUFFER).unwrap();
    let stream = browser.connect(addr).await.unwrap();
    let (mut ws, _) = tokio_tungstenite::client_async(
        ws_request(addr, &format!("target={target}"), Some(&own_origin(addr))),
        stream,
    )
    .await
    .unwrap();
    // The dial is done and the frame is under way: bytes of it wait on the
    // browser's socket, which nothing reads, and a peek leaves them there.
    let (mut srv, _) = listener.accept().await.unwrap();
    let mut probe = [0u8; 1];
    assert_eq!(ws.get_ref().peek(&mut probe).await.unwrap(), 1);

    // Nothing crosses loopback from here but the frame filling the buffers,
    // which no timer of the test's waits on (MAC-06).
    let clock = PausedClock::pause();
    let ended = within_real(REAL_PATIENCE, read_to_eof(&mut srv)).await;
    assert_eq!(
        ended.expect("the session never ended: the frame's send has no deadline"),
        b"",
        "the target is let go of without a byte"
    );
    clock.assert_within(IDLE, "a policy frame the browser never reads");

    // Which deadline that was. Had the frame fitted in the buffers, its send
    // would have finished, the relay would have started, and the relay's
    // own idle timer would have ended the session at the same reading of
    // the paused clock: the test would pass with the send's deadline gone.
    // The two leave different things on the browser's socket. A send that
    // ran out of time leaves part of the frame and then the end of the
    // stream, since a browser that never took the frame is sent no close
    // (`browser side failed` has no code); the relay leaves the whole frame
    // and then its `1000 idle`. Before either is the step that says where
    // the relay connected, a few bytes sent ahead of the frame.
    let step = within_real(REAL_PATIENCE, futures_util::StreamExt::next(&mut ws))
        .await
        .expect("the browser's socket was never closed");
    match step {
        Some(Ok(Message::Text(step))) => {
            let step = step.strip_prefix("STEP: ").expect("a step line");
            assert_eq!(connected_to(step), target);
        }
        other => panic!("expected the connected step before the frame, got {other:?}"),
    }
    let reached = within_real(REAL_PATIENCE, futures_util::StreamExt::next(&mut ws))
        .await
        .expect("the browser's socket was never closed");
    match reached {
        Some(Err(_)) | None => {}
        Some(Ok(Message::Binary(frame))) => panic!(
            "the whole {}-byte frame reached the browser: its send never \
             waited, so the relay's idle timeout may be what ended the session",
            frame.len()
        ),
        Some(Ok(other)) => {
            panic!("the browser got {other:?} and not a frame cut off: the send never waited")
        }
    }

    // A frame that timed out and one whose send failed both end `browser
    // side failed`; the debug line before it says which (BT-P13).
    let lines = captured_log::lines_of_this_thread();
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("DEBUG ") && l.contains("policy frame not taken within 20s")),
        "{lines:#?}"
    );
}

/// Serve `app` on a listener whose accepted sockets ask for a small send
/// buffer, as `a_browser_that_never_reads_the_frame_is_ended_at_the_idle_timeout`
/// does: the proxy's half of a pipeline a browser that stops reading fills.
async fn serve_with_a_small_send_buffer(app: axum::Router) -> SocketAddr {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.set_send_buffer_size(SMALL_SOCKET_BUFFER).unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let proxy = socket.listen(16).unwrap();
    let addr = proxy.local_addr().unwrap();
    tokio::spawn(serve_http(proxy, app, ConcurrencyLimit::default()));
    addr
}

/// A browser whose socket asks for a small receive buffer, connected to the
/// proxy at `addr` for `target`, carried up to the relay: the frame read,
/// then its Connection Request answered by the target's Confirm, and the
/// Confirm read. From here it reads nothing, so the target's stream fills
/// the pipeline. The frame is read before the target is waited for: the
/// relay, which carries the Connection Request, starts only once the frame
/// is sent, and on Linux a roots frame of about 55 KB is more than the small
/// buffers hold, so it waits for the browser to read it.
async fn browser_that_will_stop_reading(
    addr: SocketAddr,
    listener: &tokio::net::TcpListener,
) -> (Ws, TcpStream) {
    let target = listener.local_addr().unwrap();
    let browser = tokio::net::TcpSocket::new_v4().unwrap();
    browser.set_recv_buffer_size(SMALL_SOCKET_BUFFER).unwrap();
    let stream = browser.connect(addr).await.unwrap();
    let (ws, _) = tokio_tungstenite::client_async(
        ws_request(addr, &format!("target={target}"), Some(&own_origin(addr))),
        MaybeTlsStream::Plain(stream),
    )
    .await
    .unwrap();
    let mut ws = ws;
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    expect_policy_frame(&mut ws).await;
    let srv = accept_and_confirm(listener, &plain_connection_confirm()).await;
    assert_eq!(expect_binary(&mut ws).await, plain_connection_confirm());
    (ws, srv)
}

/// How a target's stream into a browser that reads nothing ended.
#[derive(Debug, PartialEq, Eq)]
enum Streamed {
    /// A write sat unfinished for `FULL_AFTER`: everything between the
    /// target and the browser is full, and the relay is stuck in a send.
    Full,
    /// A write failed: the relay let go of the target first.
    Ended,
}

/// How long a write of the target's may sit before the pipeline counts as
/// full. Real time, since the clock is not paused yet, and far longer than
/// a loopback write that has room takes.
const FULL_AFTER: Duration = Duration::from_millis(500);

/// The least the pipeline from the target to a browser that reads nothing
/// holds before the relay is stuck: the relay's own read of the target, the
/// proxy's send buffer and the browser's receive buffer. A write that sits
/// before this much has gone in is a slow write under load, not a full
/// pipeline, and is waited out rather than called full (PX-28, inventory
/// 2026-10-17): calling it full would leave the BT-P1 tests testing a relay
/// that was never stuck.
const PIPELINE_HOLDS_AT_LEAST: usize = 32 * 1024 + 2 * SMALL_SOCKET_BUFFER as usize;

/// Write TLS-record-sized chunks until one does not finish, once at least
/// `PIPELINE_HOLDS_AT_LEAST` has gone in, or the relay lets go of the target.
async fn stream_until_full(srv: &mut TcpStream) -> Streamed {
    let chunk = vec![0x17; 16 * 1024];
    let mut written = 0usize;
    loop {
        let write = srv.write_all(&chunk);
        let done = if written < PIPELINE_HOLDS_AT_LEAST {
            Ok(write.await)
        } else {
            tokio::time::timeout(FULL_AFTER, write).await
        };
        match done {
            Ok(Ok(())) => written += chunk.len(),
            Ok(Err(_)) => return Streamed::Ended,
            Err(_) => return Streamed::Full,
        }
    }
}

#[tokio::test]
async fn a_browser_that_stops_reading_cannot_hold_the_session_past_its_close() {
    // BT-P1: once the relay has ended, its last send, the close frame, and
    // the flush behind it had no deadline. A browser that keeps its TCP
    // alive and reads nothing, a frozen tab, left them waiting on a full
    // socket for ever, and with them the session's slot, its connection
    // slot and the target's socket, past --idle-timeout and
    // --max-session-duration both, and the close line was never written.
    // The close is given --idle-timeout, as the one before the relay is
    // (`end_before_the_relay`), and then given up.
    //
    // The slot coming back is the observable: it is released when the
    // session's task returns, after its close line, and waiting for it is a
    // semaphore, which no timer of the paused clock stands behind.
    const IDLE: Duration = Duration::from_secs(2);
    captured_log::watch_this_thread();
    let sessions = ConcurrencyLimit::new(1);
    let addr = serve_with_a_small_send_buffer(build_router_with_server_tls(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            idle_timeout: IDLE,
            sessions: sessions.clone(),
            ..Default::default()
        },
        ServerTls::pinning(&[GRD_PIN.to_string()]).unwrap(),
    ))
    .await;
    let (target, listener) = target_listener().await;
    let (_ws, mut srv) = browser_that_will_stop_reading(addr, &listener).await;
    assert_eq!(stream_until_full(&mut srv).await, Streamed::Full);

    // Nothing crosses loopback from here: the target is blocked and the
    // browser reads nothing (MAC-06).
    let clock = PausedClock::pause();
    let released = within_real(REAL_PATIENCE, sessions.acquire()).await;
    assert!(
        matches!(released, Ok(Some(_))),
        "the session never ended: its close waits on a browser that reads nothing"
    );
    // The idle end, then a close the browser never takes, given up at its
    // own bound.
    clock.assert_within(IDLE + IDLE, "a session whose browser stopped reading");
    within_real(REAL_PATIENCE, wait_for_end(&mut srv))
        .await
        .expect("the target is still held");
    let closed: Vec<String> = captured_log::lines_of_this_thread()
        .into_iter()
        .filter(|line| line.contains("session closed: ") && line.contains(&target.to_string()))
        .collect();
    assert_eq!(closed.len(), 1, "{closed:#?}");
    assert!(closed[0].contains(" (idle, "), "{}", closed[0]);
}

#[tokio::test]
async fn the_target_is_let_go_of_before_the_browser_is_given_its_close() {
    // The other half of BT-P1: the target's halves are dropped as soon as
    // the relay ends, before the close the browser may never take, so the
    // target sees the end of the session whatever the browser does. On real
    // time, because the paused clock cannot tell the two orders apart: it
    // leaps to the close's bound in the same park that delivers the
    // target's end. A cap of seconds can, with the close's bound left at
    // the default ten minutes: the target released at the cap is the order
    // under test, and one released ten minutes later is the other.
    const MAX: Duration = Duration::from_secs(3);
    // The cap runs from the relay's start, which is before this test can
    // see the relay up, so the clock starts first and can only over-measure.
    let started = Instant::now();
    let addr = serve_with_a_small_send_buffer(build_router_with_server_tls(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            max_session_duration: Some(MAX),
            ..Default::default()
        },
        ServerTls::pinning(&[GRD_PIN.to_string()]).unwrap(),
    ))
    .await;
    let (_target, listener) = target_listener().await;
    let (_ws, mut srv) = browser_that_will_stop_reading(addr, &listener).await;
    assert_eq!(stream_until_full(&mut srv).await, Streamed::Full);
    assert!(
        started.elapsed() < MAX,
        "the pipeline filled only after the cap: the close would not have waited"
    );
    tokio::time::timeout(MAX * 3, wait_for_end(&mut srv))
        .await
        .expect("the target is held while the relay waits to give the browser its close");
}

#[tokio::test]
async fn a_browser_that_pings_and_never_reads_cannot_grow_the_relays_buffer() {
    // BT-P2: the websocket layer's write buffer had no bound, since
    // tungstenite's `max_write_buffer_size` defaults to `usize::MAX`, and
    // every ping the browser sends queues a pong in it while the socket
    // would block. A browser that pings and never reads grew the relay's
    // memory at link rate for as long as --idle-timeout, which pings do not
    // reset, gave it.
    //
    // What the test holds is what the bound does when it is reached:
    // tungstenite refuses a frame that would take the buffer past it, and
    // the relay ends the session `browser side failed` at the target's next
    // frame. With no bound the frame is taken like every pong before it and
    // the relay waits on the flush, so the target is held. A session that
    // ends there, after pongs worth several times the bound were asked for,
    // is one whose buffer stopped at the bound. The pongs the browser then
    // reads say the same from the other side: at most what the bound and the
    // two sockets hold, not the pongs it asked for.
    const PINGS: usize = 64 * 1024;
    // A ping's payload at the most a control frame may carry (RFC 6455
    // section 5.5), so each pong costs the relay 127 bytes.
    const PAYLOAD: usize = 125;
    let asked = PINGS * (PAYLOAD + 2);
    let addr = serve_with_a_small_send_buffer(loopback_router()).await;
    let (_target, listener) = target_listener().await;
    let (mut ws, mut srv) = browser_that_will_stop_reading(addr, &listener).await;
    for _ in 0..PINGS {
        ws.feed(Message::Ping(vec![0x70; PAYLOAD].into()))
            .await
            .unwrap();
    }
    // A message behind the pings, which the relay reads only after them, so
    // its arrival at the target says every pong has been asked for.
    ws.send(Message::Binary(b"after the pings".to_vec().into()))
        .await
        .unwrap();
    let mut got = [0u8; 15];
    srv.read_exact(&mut got).await.unwrap();
    assert_eq!(&got, b"after the pings");

    srv.write_all(&[0x17; 16 * 1024]).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), wait_for_end(&mut srv))
        .await
        .expect("the relay queued the target's frame behind every pong: its buffer has no bound");

    let mut pongs = 0;
    let read = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(Ok(message)) = futures_util::StreamExt::next(&mut ws).await {
            if let Message::Pong(payload) = message {
                pongs += payload.len() + 2;
            }
        }
    })
    .await;
    assert!(read.is_ok(), "the browser's socket never ended");
    assert!(
        pongs < asked / 2,
        "the browser read {pongs} bytes of pongs of the {asked} it asked for"
    );
}

#[tokio::test]
async fn traffic_keeps_the_session_past_the_idle_timeout() {
    // The other half of PRX-06: every frame moves the deadline, so a busy
    // session outlives the timeout however long it runs. Real time and a
    // short timeout, because a paused clock jumps forward whenever the
    // runtime has nothing to poll, which is exactly what bytes in flight
    // between two sockets look like.
    // Three seconds, not one, so that a gap stalled by a loaded `make check`
    // has 2.7 s to spare before it reads as idle (PX-28, inventory
    // 2026-10-17).
    const IDLE: Duration = Duration::from_secs(3);
    let addr = serve(build_router(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            idle_timeout: IDLE,
            ..Default::default()
        },
    ))
    .await;
    let (_target, listener) = target_listener().await;
    let (mut ws, mut srv) = relayed_session(addr, &listener).await;

    // Fourteen gaps of a tenth of the timeout each: 1.4 times the timeout in
    // total (P-14b, docs/audit/2026-11-06-release-review/). A relay whose
    // deadline stands still ends the session at the tenth gap, and one whose
    // deadline moves with the first k gaps and then stands still ends it at
    // gap k + 10, so fourteen catch it up to k = 4. Twenty, twice the
    // timeout, also caught k from 5 to 10 and cost every gate 1.8 s more,
    // but nothing in the relay stops the deadline after a number of frames:
    // every frame that crosses calls the same `touch()`, which stores the
    // time and nothing else. Each gap stays a tenth of the timeout, so
    // PX-28's slack per gap stands.
    for _ in 0..14 {
        tokio::time::sleep(IDLE / 10).await;
        ws.send(Message::Binary(b"x".to_vec().into()))
            .await
            .unwrap();
        let mut got = [0u8; 1];
        srv.read_exact(&mut got)
            .await
            .expect("the session is still relaying");
        assert_eq!(&got, b"x");
    }
}

#[tokio::test]
async fn relay_ends_at_max_session_duration() {
    // PRX-20: the cap is on wall time, not on quiet time, so a session that
    // keeps talking ends at it all the same -- that is what separates it
    // from --idle-timeout, which is left at its default here. The reason
    // the close line then carries is asserted in proxy_cli.rs, where the
    // real binary's log output can be read.
    // Real time and a short cap for the reason
    // traffic_keeps_the_session_past_the_idle_timeout gives: a paused clock
    // jumps forward whenever the runtime has nothing to poll, which is what
    // bytes in flight between two sockets look like.
    const MAX: Duration = Duration::from_secs(1);
    // The clock starts before the session does, as in proxy_cli.rs's test
    // of the cap: the relay's cap runs from the moment it starts copying,
    // which is before this test reads the Confirm back, so a clock started
    // after that measures less than the session ran. The target is let go
    // of at the cap itself since BT-P1, not after the close, and on testhost
    // under load that read the session as 998 ms against the 1 s cap. From
    // here the test can only over-measure, which is the safe direction.
    let started = Instant::now();
    let addr = serve(build_router(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            max_session_duration: Some(MAX),
            ..Default::default()
        },
    ))
    .await;
    let (_target, listener) = target_listener().await;
    let (mut ws, mut srv) = relayed_session(addr, &listener).await;

    // The browser keeps sending, so every frame moves the idle deadline;
    // only the duration cap can end this session.
    let chatter = tokio::spawn(async move {
        while ws.send(Message::Binary(b"x".to_vec().into())).await.is_ok() {
            tokio::time::sleep(MAX / 5).await;
        }
    });
    tokio::time::timeout(MAX * 10, wait_for_end(&mut srv))
        .await
        .expect("the cap ends the session even while both sides talk");
    let ran = started.elapsed();
    assert!(
        ran >= MAX,
        "the session ended after {ran:?}, before the cap"
    );
    chatter.abort();
}

/// The lines of this thread's log that hold `needle`.
fn logged(needle: &str) -> Vec<String> {
    captured_log::lines_of_this_thread()
        .into_iter()
        .filter(|line| line.contains(needle))
        .collect()
}

#[tokio::test]
async fn a_browser_note_is_logged_quoted_cut_and_at_most_four_a_session() {
    // docs/design/2026-10-21-end-reports.md: how the page's last connection
    // ended, written to the journal so a drop can be read there. The text
    // is the client's, so it is quoted, cut and counted (PRX-13's concern).
    captured_log::watch_this_thread();
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let (mut ws, mut srv) = relayed_session(addr, &listener).await;

    let long = format!("{}é", "x".repeat(299));
    for note in [
        "NOTE: the connection before ended after 25.9 min".to_string(),
        "NOTE: two\nlines".to_string(),
        format!("NOTE: {long}"),
        "not a note".to_string(),
        "NOTE: fourth".to_string(),
        "NOTE: fifth".to_string(),
    ] {
        ws.send(Message::Text(note.into())).await.unwrap();
    }
    // The notes are read in order before this, which shows they were read.
    ws.send(Message::Binary(b"x".to_vec().into()))
        .await
        .unwrap();
    let mut got = [0u8; 1];
    srv.read_exact(&mut got).await.unwrap();

    let notes = logged("browser note from ");
    assert_eq!(notes.len(), 4, "{notes:#?}");
    assert!(
        notes[0].contains("browser note from 127.0.0.1")
            && notes[0].contains(&format!(
                "-> \"{target}\": \"the connection before ended after 25.9 min\""
            )),
        "{}",
        notes[0]
    );
    assert!(notes[0].starts_with("INFO "), "at info: {}", notes[0]);
    assert!(
        notes[1].ends_with(r#": "two\nlines""#),
        "a line break escaped: {}",
        notes[1]
    );
    assert!(
        notes[2].ends_with(&format!(": \"{}\"", "x".repeat(299))),
        "cut to 300 bytes at a character boundary: {}",
        notes[2]
    );
    assert!(notes[3].ends_with(r#": "fourth""#), "{}", notes[3]);
    assert!(logged("fifth").is_empty(), "a fifth note is not logged");
}

/// A session through a proxy started with `--log-browser-debug` when
/// `debug`, else without it, sent `lines` once the relay runs; returns this
/// thread's log lines of the browser's debug lines, read once the lines
/// have been.
async fn debug_lines_logged(debug: bool, lines: &[String]) -> (std::net::SocketAddr, Vec<String>) {
    captured_log::watch_this_thread();
    let addr = serve(build_router(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            log_browser_debug: debug,
            ..Default::default()
        },
    ))
    .await;
    let (target, listener) = target_listener().await;
    let (mut ws, mut srv) = relayed_session(addr, &listener).await;
    for line in lines {
        ws.send(Message::Text(line.clone().into())).await.unwrap();
    }
    // The lines are read in order before this, which shows they were read.
    ws.send(Message::Binary(b"x".to_vec().into()))
        .await
        .unwrap();
    let mut got = [0u8; 1];
    srv.read_exact(&mut got).await.unwrap();
    (target, logged("browser debug line from "))
}

#[tokio::test]
async fn browser_debug_lines_are_logged_with_the_flag_quoted_cut_and_at_most_200_a_session() {
    // docs/design/2026-10-28-debug-lines-to-the-proxy.md: the page's layout
    // lines, for a repro from a phone. The text is the client's, so it is
    // quoted, cut and counted, and taken only where the operator chose to.
    let long = format!("{}é", "x".repeat(299));
    let mut lines = vec![
        "DEBUG: bar dropped on top, asked left: a column needs 306 px of the window's 290, a row 716 of 844".to_string(),
        "DEBUG: two\nlines".to_string(),
        format!("DEBUG: {long}"),
        "not a debug line".to_string(),
        "NOTE: a note is a note".to_string(),
    ];
    lines.extend((4..=201).map(|n| format!("DEBUG: line {n}")));
    let (target, debug) = debug_lines_logged(true, &lines).await;
    assert_eq!(debug.len(), 200, "{:#?}", &debug[..3]);
    assert!(
        debug[0].contains("browser debug line from 127.0.0.1")
            && debug[0].contains(&format!(
                "-> \"{target}\": \"bar dropped on top, asked left: a column needs 306 px of the window's 290, a row 716 of 844\""
            )),
        "{}",
        debug[0]
    );
    assert!(debug[0].starts_with("INFO "), "at info: {}", debug[0]);
    assert!(
        debug[1].ends_with(r#": "two\nlines""#),
        "a line break escaped: {}",
        debug[1]
    );
    assert!(
        debug[2].ends_with(&format!(": \"{}\"", "x".repeat(299))),
        "cut to 300 bytes at a character boundary: {}",
        debug[2]
    );
    assert!(debug[199].ends_with(r#": "line 200""#), "{}", debug[199]);
    assert!(logged("line 201").is_empty(), "a 201st line is not logged");
    assert_eq!(
        logged("browser note from ").len(),
        1,
        "a note still goes as a note"
    );
}

#[tokio::test]
async fn browser_debug_lines_are_not_logged_without_the_flag() {
    let (_, debug) =
        debug_lines_logged(false, &["DEBUG: window 844 × 290 at 2.625x".to_string()]).await;
    assert_eq!(debug, Vec::<String>::new());
    assert!(logged("844 × 290").is_empty(), "{:#?}", logged("844"));
}

/// The next message the browser's side gets, which must be a Text.
async fn expect_text(ws: &mut Ws) -> String {
    match within_real(REAL_PATIENCE, next_message(ws)).await {
        Ok(Some(Ok(Message::Text(text)))) => text.to_string(),
        other => panic!("expected a text message, got {other:?}"),
    }
}

/// docs/design/2026-11-17-a-round-trip-of-our-own.md: the page times the
/// path to the proxy with a ping the proxy answers on the session's own
/// connection, in order with what it relays, and nothing of it is relayed,
/// counted or logged.
#[tokio::test]
async fn a_ping_is_answered_with_its_number_in_order_and_relays_nothing() {
    captured_log::watch_this_thread();
    let addr = serve(loopback_router()).await;
    let (_target, listener) = target_listener().await;
    let (mut ws, mut srv) = relayed_session(addr, &listener).await;

    ws.send(Message::Text("PING: 7".into())).await.unwrap();
    assert_eq!(expect_text(&mut ws).await, "PONG: 7");
    // In order with the relay: a frame from the server, then the answer to
    // a ping sent after it was.
    srv.write_all(b"picture").await.unwrap();
    assert_eq!(expect_binary(&mut ws).await, b"picture");
    ws.send(Message::Text("PING: 4294967295".into()))
        .await
        .unwrap();
    assert_eq!(expect_text(&mut ws).await, "PONG: 4294967295");
    // What is no ping is answered with nothing: no number, a number too
    // long, a sign, a space, another prefix.
    for not_a_ping in [
        "PING: ",
        "PING: 12345678901",
        "PING: -1",
        "PING: 1 2",
        "PING: x",
        "PING:1",
        "ping: 1",
        "PONG: 1",
    ] {
        ws.send(Message::Text(not_a_ping.into())).await.unwrap();
    }
    ws.send(Message::Text("PING: 9".into())).await.unwrap();
    assert_eq!(expect_text(&mut ws).await, "PONG: 9", "none of those was");
    // Nothing of a ping reached the server: the next byte it reads is the
    // browser's own.
    ws.send(Message::Binary(b"x".to_vec().into()))
        .await
        .unwrap();
    let mut got = [0u8; 1];
    srv.read_exact(&mut got).await.unwrap();
    assert_eq!(&got, b"x");
    assert!(logged("PING").is_empty() && logged("PONG").is_empty());
}

#[tokio::test]
async fn the_pages_pings_do_not_reset_the_idle_timer() {
    // As the keepalive's: an echo is no session traffic, so a session that
    // carries nothing ends at the idle timeout however often the page asks.
    const IDLE: Duration = Duration::from_secs(1);
    let addr = serve(build_router(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            idle_timeout: IDLE,
            ..Default::default()
        },
    ))
    .await;
    let (_target, listener) = target_listener().await;
    let (mut ws, mut srv) = relayed_session(addr, &listener).await;
    let asking = tokio::spawn(async move {
        for n in 0u32.. {
            if ws
                .send(Message::Text(format!("PING: {n}").into()))
                .await
                .is_err()
            {
                break;
            }
            // Its answer, or the relay's close at the idle timeout.
            if !matches!(next_message(&mut ws).await, Some(Ok(Message::Text(_)))) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    let eof = within_real(REAL_PATIENCE, read_to_eof(&mut srv))
        .await
        .expect("the idle timer ends the relay despite the page's pings");
    assert_eq!(eof, b"", "the target sees a clean end at the idle timeout");
    asking.abort();
}

#[tokio::test]
async fn a_ping_before_the_relay_is_not_answered() {
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    ws.send(Message::Text("PING: 1".into())).await.unwrap();
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    let _srv = accept_and_confirm(&listener, &plain_connection_confirm()).await;
    expect_policy_frame(&mut ws).await;
    // The Confirm is the next message, not an answer to the ping.
    assert_eq!(expect_binary(&mut ws).await, plain_connection_confirm());
    ws.send(Message::Text("PING: 2".into())).await.unwrap();
    assert_eq!(expect_text(&mut ws).await, "PONG: 2");
}

#[tokio::test]
async fn a_note_before_the_relay_is_not_logged() {
    captured_log::watch_this_thread();
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    ws.send(Message::Text("NOTE: too early".into()))
        .await
        .unwrap();
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    let _srv = accept_and_confirm(&listener, &plain_connection_confirm()).await;
    expect_policy_frame(&mut ws).await;
    assert_eq!(expect_binary(&mut ws).await, plain_connection_confirm());
    assert!(logged("too early").is_empty(), "{:#?}", logged("too early"));
}

/// A session whose browser drops its TCP connection, with no close frame,
/// in the relay: by a reset when `reset`, else by an orderly end. Returns
/// the session's close line once its slot has come back.
async fn close_line_of_a_dropped_browser(reset: bool) -> String {
    captured_log::watch_this_thread();
    let sessions = ConcurrencyLimit::new(1);
    let addr = serve(build_router(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            sessions: sessions.clone(),
            ..Default::default()
        },
    ))
    .await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (_srv, _) = listener.accept().await.unwrap();
    expect_policy_frame(&mut ws).await;
    if reset {
        match ws.get_ref() {
            MaybeTlsStream::Plain(tcp) => tcp.set_zero_linger().unwrap(),
            _ => unreachable!("the test's websocket is plain TCP"),
        }
    }
    drop(ws);
    let released = within_real(REAL_PATIENCE, sessions.acquire()).await;
    assert!(matches!(released, Ok(Some(_))), "the session never ended");
    let closed: Vec<String> = captured_log::lines_of_this_thread()
        .into_iter()
        .filter(|line| line.contains("session closed: ") && line.contains(&target.to_string()))
        .collect();
    assert_eq!(closed.len(), 1, "{closed:#?}");
    closed[0].clone()
}

#[tokio::test]
async fn a_browser_whose_connection_resets_is_said_to_have_failed() {
    // PX-8 (inventory 2026-10-17): a tab killed or a network lost was
    // logged `unexpected message`, the reason of a refusal, telling the
    // operator the page misbehaved when it went away.
    let line = close_line_of_a_dropped_browser(true).await;
    assert!(line.contains(" (browser side failed, "), "{line}");
}

#[tokio::test]
async fn a_browser_whose_connection_ends_without_a_close_is_said_to_have_ended() {
    // And says it sent no close: a connection cut somewhere between the
    // browser and the relay, which a tab that closed is not
    // (docs/design/2026-10-19-reconnect.md).
    let line = close_line_of_a_dropped_browser(false).await;
    assert!(
        line.contains(" (browser side ended, no close frame, "),
        "{line}"
    );
}

/// The close line of a relayed session whose browser sends `frame` as its
/// Close, once the session's slot has come back.
async fn close_line_of_a_browser_close(frame: Option<CloseFrame>) -> String {
    captured_log::watch_this_thread();
    let sessions = ConcurrencyLimit::new(1);
    let addr = serve(build_router(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            sessions: sessions.clone(),
            ..Default::default()
        },
    ))
    .await;
    let (target, listener) = target_listener().await;
    let (mut ws, _srv) = relayed_session(addr, &listener).await;
    ws.close(frame).await.unwrap();
    let released = within_real(REAL_PATIENCE, sessions.acquire()).await;
    assert!(matches!(released, Ok(Some(_))), "the session never ended");
    let closed: Vec<String> = captured_log::lines_of_this_thread()
        .into_iter()
        .filter(|line| line.contains("session closed: ") && line.contains(&target.to_string()))
        .collect();
    assert_eq!(closed.len(), 1, "{closed:#?}");
    closed[0].clone()
}

#[tokio::test]
async fn a_browser_close_frame_is_named_by_its_code_and_never_its_reason() {
    // 1001 is a page going away: a tab closed, discarded or navigated
    // (RFC 6455 7.4.1). Its reason is the page's to write and is not logged.
    let line = close_line_of_a_browser_close(Some(CloseFrame {
        code: CloseCode::Away,
        reason: "the reason the page gave".into(),
    }))
    .await;
    assert!(
        line.contains(" (browser side ended, close code 1001, "),
        "{line}"
    );
    assert!(!line.contains("the reason the page gave"), "{line}");
}

#[tokio::test]
async fn a_browser_close_frame_without_a_code_says_so() {
    let line = close_line_of_a_browser_close(None).await;
    assert!(
        line.contains(" (browser side ended, close frame without a code, "),
        "{line}"
    );
}
