//! `connect` through the public API against loopback peers.
//! No RDP server is available here, so these lock in everything up to and
//! including the first PDU on the wire and the failure paths after it.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use remo_core::{ClipboardControls, ClipboardDirection, ServerRedirection, CONNECT_TIMEOUT};
use remo_live::{connect, login_options, LiveConfig};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn config_for(addr: SocketAddr) -> LiveConfig {
    LiveConfig {
        host: addr.ip().to_string(),
        port: addr.port(),
        username: "alice".into(),
        password: "pw".into(),
        domain: "LAB".into(),
        width: 640,
        height: 480,
        // These peers never get as far as a TLS handshake, so the policy
        // only has to be the one a user gets without asking: verifying.
        server_ca: Vec::new(),
        insecure_server_tls: false,
        server_pin: Vec::new(),
        clipboard: None,
        clipboard_controls: ClipboardControls::Strip,
        clipboard_text_limit: remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES,
        license_device: None,
        license_file: None,
    }
}

fn redirect_to(target: Option<&str>, token: Option<&[u8]>) -> ServerRedirection {
    ServerRedirection {
        session_id: 7,
        flags: 0,
        target_net_address: target.map(str::to_owned),
        load_balance_info: token.map(<[u8]>::to_vec),
        username: Some("bob".into()),
        domain: None,
        password: None,
        password_blob: None,
        target_fqdn: None,
        target_netbios_name: None,
        tsv_url: None,
        redirection_guid: None,
        target_certificate: None,
        target_net_addresses: Vec::new(),
    }
}

/// Accept one connection, read what the client sends first, then close.
async fn first_pdu_then_close(listener: TcpListener) -> Vec<u8> {
    let (mut s, _) = listener.accept().await.unwrap();
    let mut head = [0u8; 4];
    s.read_exact(&mut head).await.unwrap();
    let len = u16::from_be_bytes([head[2], head[3]]) as usize;
    let mut body = vec![0u8; len - 4];
    s.read_exact(&mut body).await.unwrap();
    let mut pdu = head.to_vec();
    pdu.extend(body);
    pdu
}

#[tokio::test]
async fn connect_sends_an_x224_connection_request_with_the_username_cookie() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cfg = config_for(listener.local_addr().unwrap());
    let peer = tokio::spawn(first_pdu_then_close(listener));
    let local = tokio::task::LocalSet::new();
    let err = local
        .run_until(async { connect(&cfg, None, CONNECT_TIMEOUT).await.err() })
        .await
        .expect("a peer that closes after the request cannot yield a session");
    assert!(err.to_string().contains("Connection closed"), "{err}");
    let pdu = peer.await.unwrap();
    assert_eq!(pdu[0], 3, "TPKT version");
    assert_eq!(pdu[5], 0xE0, "X.224 Connection Request code");
    let text = String::from_utf8_lossy(&pdu);
    assert!(text.contains("Cookie: mstshash=alice\r\n"), "{text:?}");
}

#[tokio::test]
async fn connect_follows_a_redirect_to_the_host_it_names() {
    // The redirect names a host (the loopback listener) and a user; the
    // configured host is TEST-NET and must never be dialled.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut cfg = config_for(listener.local_addr().unwrap());
    cfg.host = "192.0.2.1".into();
    let peer = tokio::spawn(first_pdu_then_close(listener));
    let redirect = redirect_to(Some("127.0.0.1"), None);
    let local = tokio::task::LocalSet::new();
    let err = local
        .run_until(async { connect(&cfg, Some(&redirect), CONNECT_TIMEOUT).await.err() })
        .await
        .unwrap();
    assert!(err.to_string().contains("Connection closed"), "{err}");
    let pdu = peer.await.unwrap();
    let text = String::from_utf8_lossy(&pdu);
    // The cookie names the login's user, the configured one: a Windows NT
    // client keeps the person's credential (`REDIRECT_CREDENTIALS`).
    assert!(text.contains("Cookie: mstshash=alice\r\n"), "{text:?}");
}

#[tokio::test]
async fn connect_stays_on_the_configured_host_when_a_routing_token_routes() {
    // With LoadBalanceInfo the redirect's address is ignored (the token
    // routes the reconnect, MS-RDPBCGR 2.2.1.1) and replaces the cookie.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cfg = config_for(listener.local_addr().unwrap());
    let peer = tokio::spawn(first_pdu_then_close(listener));
    let redirect = redirect_to(Some("192.0.2.1"), Some(b"tok=1"));
    let local = tokio::task::LocalSet::new();
    let err = local
        .run_until(async { connect(&cfg, Some(&redirect), CONNECT_TIMEOUT).await.err() })
        .await
        .unwrap();
    assert!(err.to_string().contains("Connection closed"), "{err}");
    let pdu = peer.await.unwrap();
    // The token bytes are sent verbatim with a CRLF appended, in place of
    // the mstshash cookie.
    assert_eq!(&pdu[11..18], b"tok=1\r\n");
    assert!(!String::from_utf8_lossy(&pdu).contains("mstshash"));
}

#[tokio::test]
async fn connect_reports_a_refused_tcp_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cfg = config_for(listener.local_addr().unwrap());
    drop(listener);
    let local = tokio::task::LocalSet::new();
    let err = local
        .run_until(async { connect(&cfg, None, CONNECT_TIMEOUT).await.err() })
        .await
        .unwrap();
    assert!(err.to_string().contains("refused"), "{err}");
}

#[tokio::test]
async fn connect_rejects_a_malformed_connection_confirm() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cfg = config_for(listener.local_addr().unwrap());
    let peer = tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 4];
        s.read_exact(&mut buf).await.unwrap();
        // A well-formed TPKT (RFC 1006 6) around an X.224 TPDU that is a
        // Connection Request, 0xE0, where the Connection Confirm's 0xD0
        // belongs (X.224 13.4). Until 2026-10-23 this test sent a TPKT of
        // version 9, which core reads as a fast-path header and refuses for
        // its length, and shut the socket at once, so any error passed it:
        // it could not fail with no confirm checked at all (audit 2026-10-22,
        // TST-005).
        s.write_all(&[3, 0, 0, 11, 6, 0xE0, 0, 0, 0, 0, 0])
            .await
            .unwrap();
        // Open until the client has read the confirm and closed.
        let mut rest = Vec::new();
        s.read_to_end(&mut rest).await.unwrap();
    });
    let local = tokio::task::LocalSet::new();
    let err = local
        .run_until(async { connect(&cfg, None, CONNECT_TIMEOUT).await.err() })
        .await
        .unwrap();
    assert!(err.to_string().contains("Expected CC, got e0"), "{err}");
    peer.await.unwrap();
}

#[tokio::test]
async fn connect_gives_up_on_a_server_that_goes_quiet_and_closes_the_socket() {
    // A server may accept the connection and then say nothing, and no read
    // of the login has a timeout of its own, so the window connect is given
    // is what ends the attempt: core's login_with_deadline, as the browser's
    // login has (WASM-14).
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cfg = config_for(listener.local_addr().unwrap());
    let peer = tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        let mut request = [0u8; 4];
        s.read_exact(&mut request).await.unwrap();
        // Answer nothing; this returns once the client has closed the socket.
        let mut rest = Vec::new();
        s.read_to_end(&mut rest).await.unwrap();
    });
    let local = tokio::task::LocalSet::new();
    let attempt =
        local.run_until(async { connect(&cfg, None, Duration::from_millis(200)).await.err() });
    // Real time, and only the test's own bound: the deadline under test is
    // what has to end the attempt, long before this.
    let err = tokio::time::timeout(Duration::from_secs(10), attempt)
        .await
        .expect("connect never gave up on a server that said nothing")
        .expect("a server that says nothing cannot yield a session");
    assert!(err.to_string().contains("login timed out"), "{err}");
    tokio::time::timeout(Duration::from_secs(10), peer)
        .await
        .expect("the attempt that gave up left its socket open")
        .unwrap();
}

// ---- login_options: what a login is asked for --------------------------------
//
// `connect` needs a server before it logs in, so what it asks the login for
// is built by `login_options`, which these reach with none.

#[test]
fn the_login_options_carry_the_config() {
    let cfg = config_for("127.0.0.1:3389".parse().unwrap());
    let options = login_options(&cfg, None);
    assert_eq!(options.credentials.user, "alice");
    assert_eq!(options.credentials.password, "pw");
    assert_eq!(options.credentials.domain, "LAB");
    assert_eq!((options.width, options.height), (640, 480));
    assert!(
        !options.ack_frames_when_decoded,
        "core acknowledges each frame at its END_FRAME, so grd keeps sending"
    );
    assert_eq!(options.scale, None);
    assert_eq!(options.monitors, None);
    assert_eq!(options.routing_token, None);
    assert_eq!(options.redirected_session_id, 0);
}

#[test]
fn a_redirected_login_follows_the_redirect_and_keeps_the_rest() {
    let cfg = config_for("127.0.0.1:3389".parse().unwrap());
    let redirect = redirect_to(None, Some(b"tok=1"));
    let options = login_options(&cfg, Some(&redirect));
    // The configured user, password and domain: a Windows NT client keeps
    // the person's credential for CredSSP (`REDIRECT_CREDENTIALS`), and the
    // redirect's user goes only to RDSTLS, which it has no GUID for.
    assert_eq!(options.credentials.user, "alice");
    assert_eq!(options.credentials.password, "pw");
    assert_eq!(options.credentials.domain, "LAB");
    assert_eq!(options.routing_token.as_deref(), Some(&b"tok=1"[..]));
    assert_eq!(options.redirected_session_id, 7);
    assert_eq!((options.width, options.height), (640, 480));
}

/// D2 and D3 of docs/design/2026-10-21-rejoin-after-a-drop.md: a redirected
/// login signs in with the redirect's credentials over RDSTLS when the
/// server's certificate is checked, and never when it is not, since RDSTLS
/// hands the one-time password over in the clear inside TLS.
#[test]
fn a_redirected_login_asks_for_rdstls_only_over_a_checked_connection() {
    let mut cfg = config_for("127.0.0.1:3389".parse().unwrap());
    let mut redirect = redirect_to(None, Some(b"tok=1"));
    redirect.redirection_guid = Some(b"G\0U\0I\0D\0".to_vec());
    redirect.password = Some("otp".into());
    redirect.password_blob = Some(b"o\0t\0p\0\0\0".to_vec());
    let checked = login_options(&cfg, Some(&redirect));
    let rdstls = checked
        .rdstls
        .as_ref()
        .expect("RDSTLS over a checked connection");
    assert_eq!(rdstls.guid(), b"G\0U\0I\0D\0");
    assert_eq!(rdstls.user(), "bob");
    assert_eq!(rdstls.password(), b"o\0t\0p\0\0\0");
    assert!(
        login_options(&cfg, None).rdstls.is_none(),
        "a first login has none"
    );

    cfg.insecure_server_tls = true;
    let unchecked = login_options(&cfg, Some(&redirect));
    assert!(
        unchecked.rdstls.is_none(),
        "never over an unchecked connection"
    );
    // Everything else of the redirect is still followed.
    assert_eq!(unchecked.routing_token.as_deref(), Some(&b"tok=1"[..]));
    assert_eq!(unchecked.redirected_session_id, 7);
}

/// The clipboard asks for images whenever it is on, as the browser does
/// (docs/design/2026-10-17-clipboard-images.md), so the live check meets the
/// login the page makes.
#[test]
fn with_the_clipboard_on_images_are_asked_for_too() {
    let mut cfg = config_for("127.0.0.1:3389".parse().unwrap());
    assert!(!login_options(&cfg, None).clipboard_images);
    cfg.clipboard = Some(ClipboardDirection::Both);
    let redirect = redirect_to(None, Some(b"tok=1"));
    assert!(login_options(&cfg, None).clipboard_images);
    assert!(login_options(&cfg, Some(&redirect)).clipboard_images);
}

/// Core times the clipboard's rules (a request's timeout, copy intent and
/// the echo window) by a clock the frontend lends, and adds none of its own
/// for a session given none (docs/design/2026-09-28-clipboard.md, "Public
/// API"): without one, a lost request is waited for until the session ends
/// and every key since connect counts as a copy. So every login with the
/// clipboard on is lent one, the redirected login grd's handover makes
/// included.
#[test]
fn with_the_clipboard_on_every_login_is_lent_a_clock() {
    for direction in [
        ClipboardDirection::Both,
        ClipboardDirection::ToRemote,
        ClipboardDirection::ToLocal,
    ] {
        let mut cfg = config_for("127.0.0.1:3389".parse().unwrap());
        cfg.clipboard = Some(direction);
        let redirect = redirect_to(None, Some(b"tok=1"));
        for (login, options) in [
            ("first", login_options(&cfg, None)),
            ("redirected", login_options(&cfg, Some(&redirect))),
        ] {
            assert_eq!(options.clipboard, Some(direction), "{login} {direction}");
            let clock = options
                .clock
                .unwrap_or_else(|| panic!("the {login} login with {direction} has no clock"));
            // Present is not enough: a clock that stands still expires no
            // request and holds every server list within copy intent's
            // window of any earlier key, which is the omission itself.
            let earlier = clock();
            assert!(
                earlier < Duration::from_secs(1),
                "the {login} login's clock starts at its connect, not {earlier:?} ago"
            );
            std::thread::sleep(Duration::from_millis(5));
            let later = clock();
            assert!(
                later >= earlier + Duration::from_millis(5),
                "the {login} login's clock moved from {earlier:?} only to {later:?} in 5 ms"
            );
        }
    }
}

#[test]
fn with_the_clipboard_off_the_channel_is_not_asked_for() {
    let cfg = config_for("127.0.0.1:3389".parse().unwrap());
    let redirect = redirect_to(None, Some(b"tok=1"));
    for options in [
        login_options(&cfg, None),
        login_options(&cfg, Some(&redirect)),
    ] {
        assert_eq!(options.clipboard, None);
    }
}

/// Core cleans every remote text under the mode it is given, before an
/// event is made, so the mode of the run is what every login, a redirected
/// one included, hands core.
#[test]
fn every_login_is_given_the_runs_control_character_mode() {
    for mode in [
        ClipboardControls::Strip,
        ClipboardControls::StripBidi,
        ClipboardControls::Keep,
    ] {
        let mut cfg = config_for("127.0.0.1:3389".parse().unwrap());
        cfg.clipboard = Some(ClipboardDirection::Both);
        cfg.clipboard_controls = mode;
        let redirect = redirect_to(None, Some(b"tok=1"));
        cfg.clipboard_text_limit = 1 << 20;
        assert_eq!(login_options(&cfg, None).clipboard_controls, mode);
        // The text limit goes with it, into a redirected login too.
        assert_eq!(login_options(&cfg, None).clipboard_text_limit, 1 << 20);
        assert_eq!(
            login_options(&cfg, Some(&redirect)).clipboard_text_limit,
            1 << 20
        );
        assert_eq!(
            login_options(&cfg, Some(&redirect)).clipboard_controls,
            mode
        );
    }
}
