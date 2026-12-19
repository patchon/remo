//! Characterization tests for the pure helpers and the in-process I/O paths.
//! Each test locks in what the code does today; the ones marked `ignore`
//! describe the behaviour an audit finding will introduce.
use super::{
    accept_error_pause, bind_listener, connect_target, dial_limit, load_identity,
    pause_after_accept_error, resolve_tls, serve_index, serve_input_mjs, serve_wasm_bg,
    serve_wasm_js, startup_line, unspecified_bind_warning, with_connect_timeout, Args, Cidr,
    ConcurrencyLimit, Dialer, Direction, Origin, OriginPolicy, Rule, TargetError, TargetPolicy,
    TlsChoice, ACCEPT_ERROR_PAUSE, CONNECTIONS_PER_SESSION, DEFAULT_CONNECT_TIMEOUT,
    DEFAULT_IDLE_TIMEOUT, DEFAULT_MAX_SESSIONS, INDEX_HTML, INPUT_MJS, MAX_CONNECT_TIMEOUT_SECS,
    MAX_DIALS_IN_FLIGHT, MAX_IDLE_TIMEOUT_SECS, MAX_KEEPALIVE_INTERVAL_SECS,
    MAX_SESSION_DURATION_SECS, MAX_WS_MESSAGE, WASM_BG, WASM_JS,
};
use super::{
    client_addr, connect_addrs, connect_target_with_steps, describe_message, read_frame,
    split_host_port, steps::DialSteps, tls_acceptor, ServerTls, READ_CHUNK,
};
use axum::response::IntoResponse;
use clap::Parser;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn fixture(name: &str) -> PathBuf {
    Path::new(FIXTURES).join(name)
}

// ---------------------------------------------------------------- Args

/// The page reconnects by itself after the target's leg failed, which it
/// reads off this reason (`connectionLost` in `static/input.mjs`,
/// docs/design/2026-10-19-reconnect.md); a change of the reason here is a
/// change there.
#[test]
fn the_page_reads_a_failed_target_leg_by_its_reason() {
    let page = include_str!("../../static/input.mjs");
    assert!(
        page.contains(super::SessionEnd::SERVER_FAILED.reason),
        "connectionLost names {:?}",
        super::SessionEnd::SERVER_FAILED.reason
    );
}

/// The wasm reads the same two reasons into the kind of a session's end it
/// hands the page (`EndStatus::of_close` in remo-wasm/src/events.rs, D-7):
/// `server side failed` as a connection lost, `server side ended` as the
/// remote desktop's own end. A change of either reason here is a change
/// there.
#[test]
fn the_wasm_reads_the_target_legs_two_ends_by_their_reasons() {
    let events = include_str!("../../remo-wasm/src/events.rs");
    for (name, end) in [
        ("SERVER_FAILED_REASON", super::SessionEnd::SERVER_FAILED),
        ("SERVER_ENDED_REASON", super::SessionEnd::SERVER_ENDED),
    ] {
        assert!(
            events.contains(&format!("pub const {name}: &str = \"{}\";", end.reason)),
            "the wasm's {name} is {:?}",
            end.reason
        );
    }
}

/// Every close reason the card's Details explains (`explainFailure` in
/// `static/input.mjs`, docs/design/2026-10-19-connect-details.md) is one the
/// proxy writes, spelled as it writes it: a reason changed here is a
/// message the page would no longer recognise, and say only as raw text.
#[test]
fn the_page_explains_each_close_reason_by_the_proxys_spelling() {
    use super::SessionEnd;
    let page = include_str!("../../static/input.mjs");
    let source = include_str!("lib.rs");
    for end in [
        SessionEnd::OLDER_PAGE,
        SessionEnd::OTHER_PAGE,
        SessionEnd::SERVER_FAILED,
        SessionEnd::BROWSER_FAILED,
        SessionEnd::NOT_RDP,
        SessionEnd::MALFORMED_TARGET,
        SessionEnd::NO_ROOTS,
        SessionEnd::POLICY_UNSENDABLE,
        SessionEnd::SERVER_ENDED,
        SessionEnd::MAX_DURATION,
    ] {
        // The page reads the two build reasons by what comes before the
        // colon, the reload advice being its own.
        let spelling = end.reason.split(':').next().unwrap_or(end.reason);
        assert!(page.contains(spelling), "explainFailure reads {spelling:?}");
    }
    // `idle` is too short a word to find on its own: the page reads it
    // as the reason after a close code's name.
    assert!(
        page.contains(": idle\\b"),
        "explainFailure reads {:?}",
        SessionEnd::IDLE.reason
    );
    // The closes before the relay give their reason as a literal.
    for reason in ["target not allowed", "target unavailable", "missing target"] {
        assert!(
            source.contains(&format!(
                "close_session(&mut socket, CLOSE_POLICY_VIOLATION, \"{reason}\")"
            )) || source.contains(&format!(
                "close_session(&mut socket, CLOSE_UPSTREAM_FAILED, \"{reason}\")"
            )),
            "the proxy closes with {reason:?}"
        );
        assert!(page.contains(reason), "explainFailure reads {reason:?}");
    }
}

/// Every reason docs/proxy.md's "Use all screens behind a gateway" quotes for
/// the page's choice, as `Use all screens (<reason>)` or `(<reason>)`, is
/// one the page gives, spelled as it spells it (`allScreensUnavailable` in
/// `static/store.mjs`, `SITE_BLOCKED` in `static/input.mjs`): the section
/// still quoted `(not inside a frame)` and `(blocked in this site's
/// settings)` for an operator to look for, long after the wording review
/// of 2026-10-19 renamed both (R1-19,
/// docs/audit/2026-11-06-release-review/).
#[test]
fn the_readme_quotes_the_use_all_screens_reasons_the_page_gives() {
    let readme =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/proxy.md")).unwrap();
    let section = readme
        .split("### Use all screens behind a gateway")
        .nth(1)
        .and_then(|rest| rest.split("\n### ").next())
        .expect("docs/proxy.md's Use all screens behind a gateway");
    let section = section.split_whitespace().collect::<Vec<_>>().join(" ");
    let page = [
        include_str!("../../static/store.mjs"),
        include_str!("../../static/input.mjs"),
    ];
    // The text between each pair of backticks.
    let quoted: Vec<&str> = section
        .split('`')
        .skip(1)
        .step_by(2)
        .filter_map(|span| {
            span.strip_prefix("Use all screens ")
                .unwrap_or(span)
                .strip_prefix('(')?
                .strip_suffix(')')
        })
        .collect();
    assert!(!quoted.is_empty(), "the section quotes no reason");
    for reason in quoted {
        assert!(
            page.iter()
                .any(|source| source.contains(&format!("'{reason}'"))
                    || source.contains(&format!("\"{reason}\""))),
            "the README quotes ({reason}), which the page does not give"
        );
    }
}

mod args {
    use super::*;

    #[test]
    fn args_default_listen_is_loopback() {
        // PRX-01: the relay sits behind an auth gateway on the same host, so
        // with no flags it must not be reachable from the network.
        let args = Args::try_parse_from(["remo-proxy"]).unwrap();
        assert_eq!(args.listen, "127.0.0.1:8081".parse().unwrap());
        assert_eq!(args.static_dir, None);
        assert_eq!(args.tls_cert, None);
        assert_eq!(args.tls_key, None);
    }

    #[test]
    fn args_default_policy_denies_every_target() {
        // PRX-02: no --allow / --allow-cidr means the relay refuses everything
        // and says so at startup.
        let args = Args::try_parse_from(["remo-proxy"]).unwrap();
        assert!(args.allow.is_empty());
        assert!(args.allow_cidr.is_empty());
        let policy = args.target_policy();
        assert_eq!(policy, TargetPolicy::default());
        assert!(policy.empty_warning().is_some());
        assert!(policy
            .check("rdp.example", 3389, &["203.0.114.5".parse().unwrap()])
            .is_err());
    }

    #[test]
    fn allow_flags_are_repeatable_and_keep_their_order() {
        let args = Args::try_parse_from([
            "remo-proxy",
            "--allow",
            "rdp.example:3389",
            "--allow-cidr",
            "192.168.0.0/16",
            "--allow",
            "[::1]:3389",
            "--allow-cidr",
            "[fd00::/8]:3389",
        ])
        .unwrap();
        let rules: Vec<String> = args
            .target_policy()
            .rules()
            .iter()
            .map(ToString::to_string)
            .collect();
        // --allow first, then --allow-cidr; the order only matters for the log.
        assert_eq!(
            rules,
            [
                "rdp.example:3389",
                "[::1/128]:3389",
                "192.168.0.0/16",
                "[fd00::/8]:3389"
            ]
        );
        assert!(args.target_policy().empty_warning().is_none());
    }

    #[test]
    fn a_network_given_to_allow_is_a_usage_error() {
        let err = Args::try_parse_from(["remo-proxy", "--allow", "10.0.0.0/8"]).unwrap_err();
        assert!(err.to_string().contains("--allow-cidr"), "{err}");
    }

    #[test]
    fn a_bad_cidr_is_a_usage_error() {
        for bad in ["10.0.0.5/8", "10.0.0.0/33", "rdp.example", "fd00::/8:3389"] {
            assert!(
                Args::try_parse_from(["remo-proxy", "--allow-cidr", bad]).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn unspecified_bind_address_gets_a_warning() {
        // PRX-01: 0.0.0.0 and :: expose the relay to every interface, which
        // bypasses the gateway; the operator is told so at startup.
        // PX-7 (inventory 2026-10-17): `::ffff:0.0.0.0` listens on every IPv4
        // interface on Linux, the same exposure under another spelling.
        for addr in ["0.0.0.0:8081", "[::]:9000", "[::ffff:0.0.0.0]:8081"] {
            let addr: SocketAddr = addr.parse().unwrap();
            let warning = unspecified_bind_warning(addr).unwrap_or_else(|| panic!("{addr}"));
            assert_eq!(
                warning,
                format!(
                    "listening on every interface ({addr}): anything that reaches this port \
                     bypasses the auth gateway; bind 127.0.0.1 unless that is intended"
                )
            );
        }
    }

    #[test]
    fn specific_bind_address_gets_no_warning() {
        // A concrete address is a deliberate choice, loopback or not.
        for addr in ["127.0.0.1:8081", "[::1]:8081", "192.0.2.10:8081"] {
            let addr: SocketAddr = addr.parse().unwrap();
            assert_eq!(unspecified_bind_warning(addr), None, "{addr}");
        }
    }

    #[test]
    fn every_flag_parses() {
        let args = Args::try_parse_from([
            "remo-proxy",
            "--listen",
            "[::1]:9000",
            "--static",
            "static",
            "--tls-cert",
            "c.pem",
            "--tls-key",
            "k.pem",
            "--allow",
            "rdp.example",
            "--allow-cidr",
            "10.0.0.0/8",
            "--allowed-origin",
            "https://console.example",
            "--trusted-proxy",
            "10.0.0.0/8",
            "--max-sessions",
            "8",
        ])
        .unwrap();
        assert_eq!(args.listen, "[::1]:9000".parse().unwrap());
        assert_eq!(args.static_dir.as_deref(), Some("static"));
        assert_eq!(args.tls_cert, Some(PathBuf::from("c.pem")));
        assert_eq!(args.tls_key, Some(PathBuf::from("k.pem")));
        assert_eq!(args.allow, vec![Rule::parse_host("rdp.example").unwrap()]);
        assert_eq!(
            args.allow_cidr,
            vec![Rule::parse_cidr("10.0.0.0/8").unwrap()]
        );
        assert_eq!(
            args.allowed_origin,
            vec![Origin::parse("https://console.example").unwrap()]
        );
        assert_eq!(args.trusted_proxy, vec![Cidr::parse("10.0.0.0/8").unwrap()]);
        assert_eq!(args.max_sessions, 8);
    }

    #[test]
    fn args_default_trusts_no_forwarding_proxy() {
        // PRX-12: X-Forwarded-For is a request header, so with no
        // --trusted-proxy the relay reads the socket and nothing else.
        let args = Args::try_parse_from(["remo-proxy"]).unwrap();
        assert!(args.trusted_proxy.is_empty());
        let mut headers = axum::http::HeaderMap::new();
        headers.append("x-forwarded-for", "1.2.3.4".parse().unwrap());
        let peer: IpAddr = "10.0.0.5".parse().unwrap();
        assert_eq!(client_addr(peer, &headers, &args.trusted_proxy), peer);
    }

    #[test]
    fn trusted_proxy_is_repeatable_and_a_bad_one_is_a_usage_error() {
        let args = Args::try_parse_from([
            "remo-proxy",
            "--trusted-proxy",
            "10.0.0.5",
            "--trusted-proxy",
            "2001:db8::/32",
        ])
        .unwrap();
        assert_eq!(
            args.trusted_proxy,
            vec![
                Cidr::parse("10.0.0.5").unwrap(),
                Cidr::parse("2001:db8::/32").unwrap(),
            ]
        );
        assert!(Args::try_parse_from(["remo-proxy", "--trusted-proxy", "10.0.0.5/8"]).is_err());
        assert!(
            Args::try_parse_from(["remo-proxy", "--trusted-proxy", "gateway.example"]).is_err()
        );
    }

    #[test]
    fn args_default_origin_policy_is_the_proxys_own_host() {
        // PRX-03: with no --allowed-origin only an Origin equal to the
        // request's own Host may open /ws, and one with no Origin at all is
        // refused.
        let args = Args::try_parse_from(["remo-proxy"]).unwrap();
        assert!(args.allowed_origin.is_empty());
        let origins = args.origin_policy();
        assert_eq!(origins, OriginPolicy::default());
        assert!(origins
            .check(Some("http://rdp.example"), Some("rdp.example"))
            .is_ok());
        assert!(origins
            .check(Some("https://attacker.example"), Some("rdp.example"))
            .is_err());
        assert!(origins.check(None, Some("rdp.example")).is_err());
    }

    #[test]
    fn args_with_tls_cert_make_the_default_origin_rule_require_https() {
        // SEC-004 (audit 2026-10-22): the HTTPS listener knows its scheme.
        let args =
            Args::try_parse_from(["remo-proxy", "--tls-cert", "c.pem", "--tls-key", "k.pem"])
                .unwrap();
        let origins = args.origin_policy();
        assert!(origins.requires_https());
        assert!(origins
            .check(Some("https://rdp.example"), Some("rdp.example"))
            .is_ok());
        assert!(origins
            .check(Some("http://rdp.example"), Some("rdp.example"))
            .is_err());
        assert!(!Args::try_parse_from(["remo-proxy"])
            .unwrap()
            .origin_policy()
            .requires_https());
    }

    #[test]
    fn allowed_origin_is_repeatable_and_a_bad_one_is_a_usage_error() {
        let args = Args::try_parse_from([
            "remo-proxy",
            "--allowed-origin",
            "https://console.example",
            "--allowed-origin",
            "http://localhost:8081",
        ])
        .unwrap();
        assert_eq!(args.origin_policy().allowed().len(), 2);
        for bad in [
            "rdp.example",
            "https://rdp.example/page",
            "null",
            "https://",
        ] {
            assert!(
                Args::try_parse_from(["remo-proxy", "--allowed-origin", bad]).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn listen_must_be_a_socket_address() {
        assert!(Args::try_parse_from(["remo-proxy", "--listen", "localhost:8081"]).is_err());
        assert!(Args::try_parse_from(["remo-proxy", "--listen", "8081"]).is_err());
    }

    #[test]
    fn handshake_timeout_is_no_longer_a_flag() {
        // It bounded the X.224 relay and the server's TLS handshake, steps
        // the proxy no longer takes (PRX-07): the browser does both, under
        // core's CONNECT_TIMEOUT, and a peer that says nothing meets the
        // idle timeout. A flag that silently did nothing would let a
        // deployment believe it bounded something, so it is an error.
        assert!(Args::try_parse_from(["remo-proxy", "--handshake-timeout", "10"]).is_err());
    }

    #[test]
    fn unknown_flag_is_an_error() {
        assert!(Args::try_parse_from(["remo-proxy", "--bogus"]).is_err());
    }

    #[test]
    fn args_default_bounds_the_number_of_sessions() {
        // PRX-05: the relay is unauthenticated, so the number of sessions a
        // client can start has to be a number even with no flag given.
        let args = Args::try_parse_from(["remo-proxy"]).unwrap();
        assert_eq!(args.max_sessions, DEFAULT_MAX_SESSIONS);
        let limit = args.session_limits().sessions;
        assert_eq!(limit.max(), DEFAULT_MAX_SESSIONS as usize);
        assert_eq!(limit.available(), DEFAULT_MAX_SESSIONS as usize);
    }

    #[test]
    fn max_sessions_must_leave_room_for_one_session() {
        // Zero would refuse every upgrade, which reads as a limit that is
        // off rather than a relay that serves nobody.
        for bad in ["0", "-1", "many"] {
            assert!(
                Args::try_parse_from(["remo-proxy", "--max-sessions", bad]).is_err(),
                "{bad}"
            );
        }
        let args = Args::try_parse_from(["remo-proxy", "--max-sessions", "1"]).unwrap();
        assert_eq!(args.session_limits().sessions.max(), 1);
    }

    #[test]
    fn args_default_ends_an_idle_session() {
        // PRX-06: a session nobody is using still holds two sockets and a
        // task, so there is a timeout even with no flag given: the
        // documented ten minutes, written here. Compared with
        // DEFAULT_IDLE_TIMEOUT, the constant the default is made from, a
        // default cut to a tenth passed (R3-15,
        // docs/audit/2026-11-06-release-review/).
        let args = Args::try_parse_from(["remo-proxy"]).unwrap();
        assert_eq!(
            args.session_limits().idle_timeout,
            std::time::Duration::from_secs(600),
            "the default must end idle sessions after the documented 600 s"
        );
    }

    #[test]
    fn idle_timeout_is_a_bounded_number_of_seconds() {
        // Zero would end every session the moment it opened, and a value
        // past the ceiling would push the deadline past what the clock can
        // hold; both are refused rather than clamped.
        for bad in [
            "0",
            "-1",
            "forever",
            &(MAX_IDLE_TIMEOUT_SECS + 1).to_string(),
        ] {
            assert!(
                Args::try_parse_from(["remo-proxy", "--idle-timeout", bad]).is_err(),
                "{bad}"
            );
        }
        let args = Args::try_parse_from(["remo-proxy", "--idle-timeout", "30"]).unwrap();
        assert_eq!(
            args.session_limits().idle_timeout,
            std::time::Duration::from_secs(30)
        );
    }

    #[test]
    fn args_default_bounds_the_connect() {
        // PRX-08: resolving the target and connecting to it is the one wait
        // before the handshake, and the kernel's SYN timeout is minutes.
        let args = Args::try_parse_from(["remo-proxy"]).unwrap();
        assert_eq!(
            args.session_limits().connect_timeout,
            DEFAULT_CONNECT_TIMEOUT,
            "the default must bound resolve and connect"
        );
    }

    #[test]
    fn connect_timeout_is_a_bounded_number_of_seconds() {
        // Zero would refuse every target before the resolver answered, and
        // a value past the ceiling would push the deadline past what the
        // clock can hold; both are refused rather than clamped.
        for bad in [
            "0",
            "-1",
            "never",
            &(MAX_CONNECT_TIMEOUT_SECS + 1).to_string(),
        ] {
            assert!(
                Args::try_parse_from(["remo-proxy", "--connect-timeout", bad]).is_err(),
                "{bad}"
            );
        }
        let args = Args::try_parse_from(["remo-proxy", "--connect-timeout", "3"]).unwrap();
        assert_eq!(
            args.session_limits().connect_timeout,
            std::time::Duration::from_secs(3)
        );
    }

    #[test]
    fn args_default_leaves_the_session_duration_uncapped() {
        // PRX-20: hours at a desktop are what the relay is for, so the cap
        // is an operator's backstop against forgotten sessions rather than
        // something every deployment runs with; --idle-timeout is what ends
        // a session nobody is using.
        let args = Args::try_parse_from(["remo-proxy"]).unwrap();
        assert_eq!(args.max_session_duration, 0);
        assert_eq!(
            args.session_limits().max_session_duration,
            None,
            "the default must not cut a session that is in use"
        );
    }

    #[test]
    fn max_session_duration_is_a_bounded_number_of_seconds() {
        // Zero is the one value that means "no cap"; a value past the
        // ceiling would push the deadline past what the clock can hold and
        // is refused rather than clamped.
        for bad in ["-1", "never", &(MAX_SESSION_DURATION_SECS + 1).to_string()] {
            assert!(
                Args::try_parse_from(["remo-proxy", "--max-session-duration", bad]).is_err(),
                "{bad}"
            );
        }
        let args = Args::try_parse_from(["remo-proxy", "--max-session-duration", "3600"]).unwrap();
        assert_eq!(
            args.session_limits().max_session_duration,
            Some(std::time::Duration::from_secs(3600))
        );
    }

    #[test]
    fn args_default_sends_no_keepalive() {
        // Off by default, like the session cap: a fresh proxy's behaviour
        // does not change, and the operator opts in for the paths that need
        // it (docs/design/2026-10-19-websocket-keepalive.md).
        let args = Args::try_parse_from(["remo-proxy"]).unwrap();
        assert_eq!(args.keepalive_interval, 0);
        assert_eq!(
            args.session_limits().keepalive,
            None,
            "the default must send no keepalive"
        );
    }

    #[test]
    fn keepalive_interval_is_a_bounded_number_of_seconds() {
        // Zero is the one value that means "no keepalive"; a value past the
        // ceiling would push the interval's first deadline past what the
        // clock can hold and is refused rather than clamped.
        for bad in [
            "-1",
            "never",
            &(MAX_KEEPALIVE_INTERVAL_SECS + 1).to_string(),
        ] {
            assert!(
                Args::try_parse_from(["remo-proxy", "--keepalive-interval", bad]).is_err(),
                "{bad}"
            );
        }
        let args = Args::try_parse_from(["remo-proxy", "--keepalive-interval", "30"]).unwrap();
        assert_eq!(
            args.session_limits().keepalive,
            Some(std::time::Duration::from_secs(30))
        );
    }

    #[test]
    fn dial_steps_are_off_by_default_and_a_switch_turns_them_on() {
        // PRX-02 stands unless the operator says otherwise: what a dial met
        // on the way is a scanner's answer, so the browser learns it only
        // where the deployment chose to tell it
        // (docs/design/2026-10-19-connect-details.md).
        let args = Args::try_parse_from(["remo-proxy"]).unwrap();
        assert!(!args.show_dial_steps);
        assert!(!args.session_limits().show_dial_steps);
        assert!(!super::super::SessionLimits::default().show_dial_steps);
        let args = Args::try_parse_from(["remo-proxy", "--show-dial-steps"]).unwrap();
        assert!(args.session_limits().show_dial_steps);
        // A switch: it takes no value.
        assert!(Args::try_parse_from(["remo-proxy", "--show-dial-steps=yes"]).is_err());
    }

    #[test]
    fn browser_debug_lines_are_off_by_default_and_a_switch_turns_them_on() {
        // PRX-13 keeps a client's text out of the log; the page's debug
        // lines go in only where the operator chose to take them
        // (docs/design/2026-10-28-debug-lines-to-the-proxy.md).
        let args = Args::try_parse_from(["remo-proxy"]).unwrap();
        assert!(!args.log_browser_debug);
        assert!(!args.session_limits().log_browser_debug);
        assert!(!super::super::SessionLimits::default().log_browser_debug);
        let args = Args::try_parse_from(["remo-proxy", "--log-browser-debug"]).unwrap();
        assert!(args.session_limits().log_browser_debug);
        assert!(Args::try_parse_from(["remo-proxy", "--log-browser-debug=yes"]).is_err());
    }

    #[test]
    fn the_startup_line_says_what_a_session_is_held_to() {
        // What the operator reads at startup, unchanged by the flags that
        // are off: each optional clause is named only when it is on.
        let args = Args::try_parse_from(["remo-proxy"]).unwrap();
        assert_eq!(
            startup_line(&args.connection_limit(), &args.session_limits()),
            "at most 512 concurrent connections and 64 sessions, each given 10s to reach its \
             target and ended after 600s without data"
        );
        let args = Args::try_parse_from([
            "remo-proxy",
            "--max-session-duration",
            "60",
            "--keepalive-interval",
            "30",
            "--show-dial-steps",
            "--log-browser-debug",
        ])
        .unwrap();
        assert_eq!(
            startup_line(&args.connection_limit(), &args.session_limits()),
            "at most 512 concurrent connections and 64 sessions, each given 10s to reach its \
             target and ended after 600s without data, and after 60s however busy, pinging an \
             idle browser every 30s, sending the browser every dial step, logging up to 200 \
             debug lines a session from the browser"
        );
    }

    #[test]
    fn the_startup_line_names_the_per_client_ceiling_and_its_key() {
        // docs/design/2026-10-25-sessions-per-client.md, 4: an operator who
        // set the flag behind a gateway not named trusted reads here that
        // every visitor is one address; and that an IPv6 client is its /64
        // (R1-70, docs/audit/2026-11-06-release-review/).
        let args = Args::try_parse_from(["remo-proxy", "--max-sessions-per-client", "3"]).unwrap();
        assert_eq!(args.session_limits().clients.max(), Some(3));
        assert_eq!(
            startup_line(&args.connection_limit(), &args.session_limits()),
            "at most 512 concurrent connections and 64 sessions, 3 of them for one client \
             address (the peer, or the client a trusted proxy forwards for), an IPv6 one counted \
             by its /64, each given 10s to reach its target and ended after 600s without data"
        );
        // 0, the default, is no ceiling, and the line says nothing of it.
        let args = Args::try_parse_from(["remo-proxy"]).unwrap();
        assert_eq!(args.max_sessions_per_client, 0);
        assert_eq!(args.session_limits().clients.max(), None);
        let args = Args::try_parse_from(["remo-proxy", "--max-sessions-per-client", "0"]).unwrap();
        assert_eq!(args.session_limits().clients.max(), None);
    }

    #[test]
    fn args_default_bounds_the_number_of_connections() {
        // PRX-05 is about the descriptors a client can tie up, and a
        // connection that never becomes a session costs one all the same,
        // so the listener has a ceiling with no flag given too.
        let args = Args::try_parse_from(["remo-proxy"]).unwrap();
        assert_eq!(args.max_connections, None);
        assert_eq!(
            args.connection_limit().max(),
            (DEFAULT_MAX_SESSIONS * CONNECTIONS_PER_SESSION) as usize
        );
    }

    #[test]
    fn the_connection_default_follows_max_sessions() {
        // Raising the sessions must not leave them queued behind a
        // connection ceiling the operator was never told about.
        let args = Args::try_parse_from(["remo-proxy", "--max-sessions", "100"]).unwrap();
        assert_eq!(
            args.connection_limit().max(),
            (100 * CONNECTIONS_PER_SESSION) as usize
        );
        assert!(args.connection_limit().max() > args.session_limits().sessions.max());
    }

    #[test]
    fn max_connections_overrides_the_derived_default() {
        let args = Args::try_parse_from(["remo-proxy", "--max-connections", "200"]).unwrap();
        assert_eq!(args.max_connections, Some(200));
        assert_eq!(args.connection_limit().max(), 200);
        for bad in ["0", "-1", "many"] {
            assert!(
                Args::try_parse_from(["remo-proxy", "--max-connections", bad]).is_err(),
                "{bad}"
            );
        }
    }
}

// ------------------------------------------------------------ concurrency limit

/// The largest message the relay takes from a browser is the one bound in
/// `remo-tls`'s base, since the browser's test that one PDU's records fit
/// cannot see this crate: 65,535 bytes, the most a TPKT carries, as four
/// TLS records of 29 bytes' framing each, plus the slack the relay always
/// had. Written out, so a bound that moved would move this test with it.
#[test]
fn the_message_bound_is_the_one_remo_tls_defines() {
    assert_eq!(MAX_WS_MESSAGE, 65_715);
    assert_eq!(MAX_WS_MESSAGE, remo_tls::MAX_RELAY_MESSAGE);
}

mod concurrency_limit {
    use super::*;

    #[test]
    fn permits_run_out_and_come_back() {
        let limit = ConcurrencyLimit::new(2);
        let first = limit.try_acquire().expect("the first session starts");
        let second = limit.try_acquire().expect("the second session starts");
        assert_eq!(limit.available(), 0);
        assert!(
            limit.try_acquire().is_none(),
            "a third session must not start"
        );
        drop(first);
        assert_eq!(limit.available(), 1);
        let third = limit.try_acquire().expect("the freed slot is reusable");
        drop(second);
        assert_eq!(limit.available(), 1, "the reused slot is still held");
        drop(third);
        assert_eq!(limit.available(), 2);
    }

    #[test]
    fn a_clone_shares_the_same_slots() {
        // The router hands every request a clone of its state; they all have
        // to count against one pool.
        let limit = ConcurrencyLimit::new(1);
        let clone = limit.clone();
        let _held = limit.try_acquire().expect("the only session starts");
        assert!(clone.try_acquire().is_none());
        assert_eq!(clone.available(), 0);
    }

    #[test]
    fn an_absurd_maximum_does_not_panic() {
        // Semaphore::new panics above MAX_PERMITS; the flag cannot get
        // there, but the type is public.
        let limit = ConcurrencyLimit::new(usize::MAX);
        assert_eq!(limit.max(), tokio::sync::Semaphore::MAX_PERMITS);
        assert!(limit.try_acquire().is_some());
    }

    #[test]
    fn the_default_is_the_flag_default() {
        assert_eq!(
            ConcurrencyLimit::default().max(),
            DEFAULT_MAX_SESSIONS as usize
        );
    }

    #[tokio::test]
    async fn acquire_waits_for_a_slot_instead_of_refusing() {
        // The accept loops wait here rather than accept and drop: that is
        // what leaves the connections beyond the ceiling in the kernel's
        // backlog.
        let limit = ConcurrencyLimit::new(1);
        let held = limit.try_acquire().expect("the only slot");
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(50), limit.acquire())
                .await
                .is_err(),
            "acquire must wait while the slot is taken"
        );
        drop(held);
        assert!(limit.acquire().await.is_some());
    }
}

// ---------------------------------------------------------------- accept loop

#[test]
fn accept_error_backs_off() {
    // PRX-11: the error of a connection that died in the backlog says
    // nothing about the next accept, so the loop retries it at once.
    for kind in [
        std::io::ErrorKind::ConnectionRefused,
        std::io::ErrorKind::ConnectionAborted,
        std::io::ErrorKind::ConnectionReset,
    ] {
        let e = std::io::Error::from(kind);
        assert_eq!(accept_error_pause(&e), None, "{kind:?}");
    }
    // EMFILE (24) and ENFILE (23) are the listener's own and still hold on
    // the next call: without the pause the loop spins at 100 % CPU and
    // floods the log.
    for errno in [24, 23] {
        let e = std::io::Error::from_raw_os_error(errno);
        assert_eq!(
            accept_error_pause(&e),
            Some(ACCEPT_ERROR_PAUSE),
            "errno {errno}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn the_loop_waits_out_an_accept_error_of_the_listener() {
    // PRX-11: deciding on the pause is not the same as taking it. EMFILE
    // holds on the next call, so without the wait the loop retries as fast
    // as it runs -- 100 % CPU and a flooded log -- which is what the pause
    // is there to stop. Time is paused, so the wait is watched rather than
    // waited out.
    let started = tokio::time::Instant::now();
    pause_after_accept_error(&std::io::Error::from_raw_os_error(24)).await;
    assert_eq!(started.elapsed(), ACCEPT_ERROR_PAUSE, "EMFILE");

    // A connection that died in the backlog says nothing about the next
    // accept, so that one costs no time at all.
    let started = tokio::time::Instant::now();
    pause_after_accept_error(&std::io::Error::from(std::io::ErrorKind::ConnectionReset)).await;
    assert_eq!(
        started.elapsed(),
        std::time::Duration::ZERO,
        "ConnectionReset"
    );
}

mod write_stall {
    use super::super::{StallBounded, WRITE_STALL_TIMEOUT};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::io::AsyncWriteExt;

    // An in-memory pipe nobody reads, so the second write stays `Pending`
    // and no loopback is crossed under the paused clock.
    fn full_pipe() -> (tokio::io::DuplexStream, tokio::io::DuplexStream) {
        tokio::io::duplex(16)
    }

    /// A writer that answers no to vectored writes: `AsyncWrite`'s default,
    /// which tokio's own streams all override with yes.
    struct NotVectored<S>(S);

    impl<S: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for NotVectored<S> {
        fn poll_write(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
            buf: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            std::pin::Pin::new(&mut self.0).poll_write(cx, buf)
        }

        fn poll_flush(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::pin::Pin::new(&mut self.0).poll_flush(cx)
        }

        fn poll_shutdown(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::pin::Pin::new(&mut self.0).poll_shutdown(cx)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_write_nobody_takes_fails_after_thirty_seconds() {
        // PX-1 (inventory 2026-10-17). The value is written here, not read
        // from the constant, so that a raised deadline fails this test.
        assert_eq!(WRITE_STALL_TIMEOUT, Duration::from_secs(30));
        let (near, _far) = full_pipe();
        let mut io = StallBounded::new(near, Arc::new(AtomicBool::new(false)));
        let started = tokio::time::Instant::now();
        let err = io.write_all(&[0u8; 64]).await.unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert_eq!(started.elapsed(), Duration::from_secs(30));
    }

    #[tokio::test(start_paused = true)]
    async fn a_lifted_bound_lets_a_write_wait() {
        // After the upgrade the relay's idle timeout rules, not this bound.
        let (near, _far) = full_pipe();
        let lifted = Arc::new(AtomicBool::new(false));
        let mut io = StallBounded::new(near, Arc::clone(&lifted));
        lifted.store(true, Ordering::Relaxed);
        let waited =
            tokio::time::timeout(Duration::from_secs(3600), io.write_all(&[0u8; 64])).await;
        assert!(waited.is_err(), "the lifted write ended on its own");
    }

    #[tokio::test(start_paused = true)]
    async fn lift_is_what_takes_the_bound_off_and_the_wrapper_forwards_the_rest() {
        // `ws_handler` lifts the bound at the upgrade through `WriteStall`;
        // a `lift` that stored nothing (cargo-mutants, 2026-10-30) left the
        // relay under the 30 s rule. And the vectored-write answer is the
        // inner stream's own.
        let (near, _far) = full_pipe();
        let stall = super::super::WriteStall(Arc::new(AtomicBool::new(false)));
        let mut io = StallBounded::new(near, Arc::clone(&stall.0));
        assert!(
            tokio::io::AsyncWrite::is_write_vectored(&io),
            "a duplex pipe's answer is yes"
        );
        // And a stream that says no is answered no: the wrapper forwards the
        // inner's answer rather than giving one of its own (cargo-mutants,
        // 2026-10-31: an answer of `true` whatever the inner said lived,
        // since every inner stream here said so).
        let plain = StallBounded::new(
            NotVectored(tokio::io::sink()),
            Arc::new(AtomicBool::new(false)),
        );
        assert!(!tokio::io::AsyncWrite::is_write_vectored(&plain));
        stall.lift();
        let waited =
            tokio::time::timeout(Duration::from_secs(3600), io.write_all(&[0u8; 64])).await;
        assert!(waited.is_err(), "lifted, the write waits past the bound");
    }

    #[tokio::test(start_paused = true)]
    async fn progress_starts_the_wait_again() {
        let (near, mut far) = full_pipe();
        let mut io = StallBounded::new(near, Arc::new(AtomicBool::new(false)));
        let reader = tokio::spawn(async move {
            let mut buf = [0u8; 16];
            // Take 16 bytes every 20 s: never 30 s without progress.
            for _ in 0..4 {
                tokio::time::sleep(Duration::from_secs(20)).await;
                tokio::io::AsyncReadExt::read_exact(&mut far, &mut buf)
                    .await
                    .unwrap();
            }
            far
        });
        io.write_all(&[0u8; 64]).await.unwrap();
        drop(reader.await.unwrap());
    }
}

// ---------------------------------------------------------------- binding

mod listener {
    use super::*;

    #[tokio::test]
    async fn bind_listener_hands_back_a_bound_port() {
        let listener = bind_listener("127.0.0.1:0".parse().unwrap())
            .await
            .unwrap_or_else(|e| panic!("an ephemeral port is free: {e}"));
        let addr = listener.local_addr().unwrap();
        assert_eq!(addr.ip(), IpAddr::from([127, 0, 0, 1]));
        assert_ne!(addr.port(), 0);
    }

    #[tokio::test]
    async fn bind_failure_names_the_address() {
        // PRX-19: the address that could not be had is the whole content of
        // the line an operator reads, so it belongs in the error rather
        // than in a panic's backtrace.
        let held = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = held.local_addr().unwrap();
        let err = bind_listener(addr).await.expect_err("the port is held");
        assert!(err.contains(&addr.to_string()), "error was: {err}");
    }
}

// ---------------------------------------------------------------- TLS flags

mod tls {
    use super::*;

    #[test]
    fn tls_is_off_with_neither_flag_and_on_with_both() {
        assert_eq!(resolve_tls(None, None), Ok(TlsChoice::Http));
        assert_eq!(
            resolve_tls(Some(PathBuf::from("c.pem")), Some(PathBuf::from("k.pem"))),
            Ok(TlsChoice::Https(
                PathBuf::from("c.pem"),
                PathBuf::from("k.pem")
            ))
        );
    }

    #[test]
    fn tls_needs_both_the_cert_and_the_key() {
        assert_eq!(
            resolve_tls(Some(PathBuf::from("c.pem")), None),
            Err("--tls-cert was given without --tls-key")
        );
        assert_eq!(
            resolve_tls(None, Some(PathBuf::from("k.pem"))),
            Err("--tls-key was given without --tls-cert")
        );
    }

    #[test]
    fn load_identity_names_the_missing_file() {
        // Identity is not Debug, so match rather than unwrap_err.
        match load_identity(
            Path::new("/no/such/cert.pem"),
            Path::new("/no/such/key.pem"),
        ) {
            Ok(_) => panic!("a missing certificate must not load"),
            Err(err) => assert!(err.contains("/no/such/cert.pem"), "error was: {err}"),
        }
    }

    #[test]
    fn load_identity_names_the_missing_key() {
        match load_identity(&fixture("rsa-cert.pem"), Path::new("/no/such/key.pem")) {
            Ok(_) => panic!("a missing key must not load"),
            Err(err) => assert!(err.contains("/no/such/key.pem"), "error was: {err}"),
        }
    }

    #[test]
    fn load_identity_accepts_the_rsa_fixture() {
        assert!(load_identity(&fixture("rsa-cert.pem"), &fixture("rsa-key.pem")).is_ok());
    }

    #[test]
    fn load_identity_accepts_the_ec_fixture() {
        assert!(load_identity(&fixture("ec-cert.pem"), &fixture("ec-key.pem")).is_ok());
    }

    /// T2.6 of the proxy TLS design: a key that does not belong to its
    /// certificate is refused when the acceptor is built, naming both files,
    /// so the proxy stops before it binds. This replaces a test that pinned
    /// the opposite: under OpenSSL the pair loaded and the listener started,
    /// and every handshake failed.
    #[test]
    fn tls_acceptor_refuses_a_key_that_is_not_its_certificates() {
        let identity = load_identity(&fixture("rsa-cert.pem"), &fixture("ec-key.pem"))
            .unwrap_or_else(|e| panic!("each file reads on its own: {e}"));
        match tls_acceptor(identity) {
            Ok(_) => panic!("an acceptor from a key that is not the certificate's"),
            Err(err) => {
                assert!(err.contains("rsa-cert.pem"), "error was: {err}");
                assert!(err.contains("ec-key.pem"), "error was: {err}");
            }
        }
    }

    #[test]
    fn an_identity_that_loads_builds_an_acceptor() {
        // PRX-19: the acceptor is built before the listener is served so a
        // refusal is a line and exit(2), the mismatched pair above among
        // them.
        let identity = load_identity(&fixture("rsa-cert.pem"), &fixture("rsa-key.pem"))
            .unwrap_or_else(|e| panic!("the fixture loads: {e}"));
        assert!(tls_acceptor(identity).is_ok());
    }

    /// T2.7 (decision 8): the listener's key may be PKCS#1 or SEC1 as well
    /// as PKCS#8, which is what `openssl pkey -traditional` and older tools
    /// write, and each builds an acceptor with its certificate.
    #[test]
    fn load_identity_takes_a_pkcs1_or_a_sec1_key() {
        for (cert, key) in [
            ("rsa-cert.pem", "rsa-key-pkcs1.pem"),
            ("ec-cert.pem", "ec-key-sec1.pem"),
        ] {
            let identity = load_identity(&fixture(cert), &fixture(key))
                .unwrap_or_else(|e| panic!("{key} loads: {e}"));
            assert!(tls_acceptor(identity).is_ok(), "{key}");
        }
    }

    /// T2.7: an encrypted key and a key in DER are refused, naming the key's
    /// file, where the only file an error used to name was the certificate.
    #[test]
    fn load_identity_refuses_an_encrypted_or_der_key_naming_it() {
        for key in ["rsa-key-encrypted.pem", "rsa-key.der"] {
            match load_identity(&fixture("rsa-cert.pem"), &fixture(key)) {
                Ok(_) => panic!("{key} loaded"),
                Err(err) => assert!(err.contains(key), "error was: {err}"),
            }
        }
        let err = load_identity(&fixture("rsa-cert.pem"), &fixture("rsa-key-encrypted.pem"))
            .map(|_| ())
            .unwrap_err();
        // Words only the encrypted branch writes: the file's own name
        // has "encrypted" in it, and the error for a key that does not
        // parse names the file too.
        assert!(err.contains("is encrypted"), "error was: {err}");
    }

    #[test]
    fn load_identity_rejects_a_non_pem_file() {
        match load_identity(&fixture("rsa-cert.der"), &fixture("rsa-key.pem")) {
            Ok(_) => panic!("DER input must not load as PEM"),
            Err(err) => assert!(err.contains("rsa-cert.der"), "error was: {err}"),
        }
    }

    /// PRX-11: a connection on the HTTPS listener has the request head's
    /// 30 seconds to finish its TLS handshake, as the README says. The value
    /// is written here, not read from the constant, so that a deadline cut
    /// or raised fails this test (R3-15,
    /// docs/audit/2026-11-06-release-review/).
    #[test]
    fn the_listeners_handshake_has_thirty_seconds() {
        assert_eq!(
            super::super::TLS_HANDSHAKE_TIMEOUT,
            std::time::Duration::from_secs(30)
        );
    }
}

// -------------------------------------------- the policy the browser is sent

mod server_tls {
    use super::*;

    // ---- --server-pin (docs/design/2026-09-23-server-pinning.md) ----------

    /// The grd-shaped fixture's pin as the README's recipe computes it:
    /// `openssl x509 -in <cert> -pubkey -noout | openssl pkey -pubin
    ///  -outform der | openssl dgst -sha256 -binary | base64 | sed
    ///  's|^|sha256//|'`.
    const GRD_PIN: &str = "sha256//u3ckjh0NUdVhLXkq6qXtbFlJkRcFu+J3Fj/ZbXlDNaE=";

    #[test]
    fn pins_come_from_their_text_or_from_a_certificate_file() {
        let from_text = ServerTls::pinning(&[GRD_PIN.to_string()]).unwrap();
        let path = fixture("grd-cert.pem").to_string_lossy().into_owned();
        assert_eq!(from_text, ServerTls::pinning(&[path]).unwrap());
        assert!(from_text.verifies());
    }

    #[test]
    fn a_pin_that_is_neither_text_nor_a_certificate_file_is_named() {
        let err = ServerTls::pinning(&["sha256//short".to_string()]).unwrap_err();
        assert!(err.contains("sha256//short"), "{err}");
        let err = ServerTls::pinning(&["/no/such/cert.pem".to_string()]).unwrap_err();
        assert!(err.contains("/no/such/cert.pem"), "{err}");
    }

    #[test]
    fn server_pin_is_read_from_the_command_line() {
        let args = Args::try_parse_from(["remo-proxy", "--server-pin", GRD_PIN]).unwrap();
        assert_eq!(
            args.server_tls(),
            ServerTls::pinning(&[GRD_PIN.to_string()])
        );
    }

    #[test]
    fn server_pin_with_another_certificate_policy_is_a_usage_error() {
        // DANE: with pins given, nothing else is accepted.
        for other in [
            ["--server-ca", "ca.pem"].as_slice(),
            ["--insecure-server-tls"].as_slice(),
        ] {
            let mut argv = vec!["remo-proxy", "--server-pin", GRD_PIN];
            argv.extend_from_slice(other);
            assert!(Args::try_parse_from(argv).is_err(), "{other:?}");
        }
    }

    #[test]
    fn the_server_certificate_is_checked_unless_a_flag_says_otherwise() {
        // PRX-09: the relay forwards the browser's CredSSP exchange into
        // this connection, so with no flags it must know who answered.
        let args = Args::try_parse_from(["remo-proxy"]).unwrap();
        assert!(args.server_ca.is_empty());
        assert!(!args.insecure_server_tls);
        assert_eq!(args.server_tls(), Ok(ServerTls::default()));
        assert!(ServerTls::default().verifies());
    }

    #[test]
    fn insecure_server_tls_turns_the_check_off() {
        let args = Args::try_parse_from(["remo-proxy", "--insecure-server-tls"]).unwrap();
        assert!(args.insecure_server_tls);
        assert_eq!(args.server_tls(), Ok(ServerTls::insecure()));
        assert!(!ServerTls::insecure().verifies());
    }

    #[test]
    fn insecure_server_tls_and_server_ca_are_a_usage_error() {
        // Naming a CA and then saying no certificate is checked describes
        // two policies; which one was meant is not for the proxy to guess.
        let args = Args::try_parse_from([
            "remo-proxy",
            "--server-ca",
            "ca.pem",
            "--insecure-server-tls",
        ]);
        assert!(args.is_err());
    }

    #[test]
    fn server_ca_is_repeatable_and_keeps_its_order() {
        let args = Args::try_parse_from([
            "remo-proxy",
            "--server-ca",
            "one.pem",
            "--server-ca",
            "two.pem",
        ])
        .unwrap();
        assert_eq!(
            args.server_ca,
            vec![PathBuf::from("one.pem"), PathBuf::from("two.pem")]
        );
    }

    #[test]
    fn server_ca_accepts_the_rsa_fixture_and_keeps_verifying() {
        let tls = ServerTls::verifying(&[fixture("rsa-cert.pem")]).unwrap();
        assert!(tls.verifies());
        assert_ne!(tls, ServerTls::default(), "the root was taken in");
    }

    #[test]
    fn server_ca_names_a_file_it_cannot_read() {
        let err = ServerTls::verifying(&[PathBuf::from("/no/such/ca.pem")]).unwrap_err();
        assert!(err.contains("/no/such/ca.pem"), "error was: {err}");
    }

    #[test]
    fn server_ca_refuses_a_file_that_holds_no_certificate() {
        // A key is PEM but not a certificate: caught at startup rather
        // than by the first session that dials.
        let err = ServerTls::verifying(&[fixture("rsa-key.pem")]).unwrap_err();
        assert!(err.contains("no CERTIFICATE block"), "error was: {err}");
    }

    #[test]
    fn server_ca_refuses_a_der_file() {
        let err = ServerTls::verifying(&[fixture("rsa-cert.der")]).unwrap_err();
        assert!(err.contains("rsa-cert.der"), "error was: {err}");
    }

    #[test]
    fn sni_hostname_handles_ipv6_literal() {
        // The name the policy frame carries is the target's host, and the
        // browser's server_name extension and certificate check follow from
        // it. Deriving it by splitting on ':' handed the relay "[" for the
        // bracketed form: not a name any certificate carries, and not an
        // address either, so it went on the wire as SNI (PRX-15).
        // split_host_port yields the address itself, which RFC 6066 3 keeps
        // out of server_name; the relay test
        // `a_bracketed_ipv6_target_names_the_address_alone` reads it off
        // the frame.
        assert_eq!(split_host_port("[::1]:3389").unwrap().0, "::1");
        assert_eq!(split_host_port("[::1]").unwrap().0, "::1");
        assert_eq!(split_host_port("127.0.0.1:3389").unwrap().0, "127.0.0.1");
        assert!(split_host_port("[::1]:3389")
            .unwrap()
            .0
            .parse::<IpAddr>()
            .is_ok());
        assert_eq!(
            split_host_port("rdp.example:3389").unwrap().0,
            "rdp.example"
        );
        assert_eq!(split_host_port("rdp.example").unwrap().0, "rdp.example");
        assert!(split_host_port("rdp.example")
            .unwrap()
            .0
            .parse::<IpAddr>()
            .is_err());
    }
}

// ---------------------------------------------------------------- embedded assets

mod assets {
    use super::*;
    use axum::http::{header, StatusCode};

    async fn parts(resp: axum::response::Response) -> (StatusCode, String, String, Vec<u8>) {
        let status = resp.status();
        let ct = resp
            .headers()
            .get(header::CONTENT_TYPE)
            .map(|v| v.to_str().unwrap().to_owned())
            .unwrap_or_default();
        let cc = resp
            .headers()
            .get(header::CACHE_CONTROL)
            .map(|v| v.to_str().unwrap().to_owned())
            .unwrap_or_default();
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, ct, cc, body.to_vec())
    }

    #[tokio::test]
    async fn index_is_html_and_never_cached() {
        let (status, ct, cc, body) = parts(serve_index().await.into_response()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(ct, "text/html; charset=utf-8");
        assert_eq!(cc, "no-store");
        assert_eq!(body, INDEX_HTML);
    }

    #[tokio::test]
    async fn input_mjs_is_javascript_and_never_cached() {
        let (status, ct, cc, body) = parts(serve_input_mjs().await.into_response()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(ct, "text/javascript; charset=utf-8");
        assert_eq!(cc, "no-store");
        assert_eq!(body, INPUT_MJS);
    }

    #[tokio::test]
    async fn wasm_glue_is_javascript_and_never_cached() {
        let (status, ct, cc, body) = parts(serve_wasm_js().await.into_response()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(ct, "text/javascript; charset=utf-8");
        assert_eq!(cc, "no-store");
        assert_eq!(body, WASM_JS);
    }

    #[tokio::test]
    async fn wasm_binary_has_the_wasm_media_type_and_is_never_cached() {
        let (status, ct, cc, body) = parts(serve_wasm_bg().await.into_response()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(ct, "application/wasm");
        assert_eq!(cc, "no-store");
        assert_eq!(body, WASM_BG);
    }
}

// ---------------------------------------------------------------- Accept-Encoding

/// Which stored copy of an embedded file a request's Accept-Encoding takes
/// (RFC 9110 12.5.3): brotli, else gzip, else the file as it is.
mod accept_encoding {
    use crate::{accepted_coding, Coding};
    use proptest::prelude::*;

    /// The copy for these Accept-Encoding field lines.
    fn coding(lines: &[&str]) -> Option<Coding> {
        accepted_coding(lines.iter().copied())
    }

    #[test]
    fn no_field_or_an_empty_one_takes_the_file_as_it_is() {
        assert_eq!(coding(&[]), None);
        // RFC 9110 12.5.3: an empty value wants no content coding at all.
        assert_eq!(coding(&[""]), None);
    }

    #[test]
    fn a_browser_takes_brotli() {
        // The field value Chrome 157 sends.
        assert_eq!(coding(&["gzip, deflate, br, zstd"]), Some(Coding::Brotli));
        assert_eq!(coding(&["br"]), Some(Coding::Brotli));
    }

    #[test]
    fn gzip_goes_where_brotli_is_not_taken() {
        assert_eq!(coding(&["gzip"]), Some(Coding::Gzip));
        assert_eq!(coding(&["gzip, deflate"]), Some(Coding::Gzip));
        assert_eq!(coding(&["br;q=0, gzip"]), Some(Coding::Gzip));
    }

    #[test]
    fn a_coding_with_no_copy_takes_the_file_as_it_is() {
        for line in ["identity", "deflate", "zstd", "compress", "deflate, zstd"] {
            assert_eq!(coding(&[line]), None, "{line}");
        }
    }

    #[test]
    fn a_zero_weight_refuses_in_every_spelling() {
        // RFC 9110 12.4.2: 0 is "not acceptable".
        for zero in ["0", "0.", "0.0", "0.00", "0.000"] {
            assert_eq!(coding(&[&format!("br;q={zero}")]), None, "{zero}");
            assert_eq!(
                coding(&[&format!("br;q={zero}, gzip;q={zero}")]),
                None,
                "{zero}"
            );
        }
    }

    #[test]
    fn any_weight_above_zero_takes() {
        for weight in ["0.001", "0.5", "0.9", "0.999", "1", "1.", "1.0", "1.000"] {
            assert_eq!(
                coding(&[&format!("br;q={weight}")]),
                Some(Coding::Brotli),
                "{weight}"
            );
        }
    }

    #[test]
    fn between_two_copies_taken_brotli_goes_whatever_their_weights() {
        // The weights say what the client takes; of two it takes, the
        // smaller copy goes.
        assert_eq!(coding(&["gzip;q=1, br;q=0.1"]), Some(Coding::Brotli));
    }

    #[test]
    fn a_weight_that_is_no_qvalue_refuses() {
        // The copy cannot be known to be wanted, and the file as it is
        // always can be sent.
        for weight in [
            "", "2", "1.5", "1.001", "0.0001", "-1", "abc", ".5", "0.5x", "1e0", "0.5.0",
        ] {
            assert_eq!(
                coding(&[&format!("br;q={weight}, gzip")]),
                Some(Coding::Gzip),
                "{weight:?}"
            );
        }
        // A `q` with no value at all is a weight with an empty one.
        assert_eq!(coding(&["br;q, gzip"]), Some(Coding::Gzip));
    }

    #[test]
    fn a_parameter_other_than_the_weight_is_ignored() {
        assert_eq!(coding(&["br;level=1"]), Some(Coding::Brotli));
        assert_eq!(coding(&["br;level=1;q=0, gzip"]), Some(Coding::Gzip));
        assert_eq!(coding(&["br;"]), Some(Coding::Brotli));
    }

    #[test]
    fn codings_and_the_weights_name_are_case_insensitive() {
        // RFC 9110 8.4.1 for content codings, 12.4.2 for "q".
        assert_eq!(coding(&["BR"]), Some(Coding::Brotli));
        assert_eq!(coding(&["GZip"]), Some(Coding::Gzip));
        assert_eq!(coding(&["br;Q=0, gzip"]), Some(Coding::Gzip));
    }

    #[test]
    fn x_gzip_is_gzip() {
        // RFC 9110 8.4.1.3: a recipient SHOULD consider "x-gzip" to be
        // equivalent to "gzip".
        assert_eq!(coding(&["x-gzip"]), Some(Coding::Gzip));
        assert_eq!(coding(&["gzip, x-gzip;q=0"]), None);
    }

    #[test]
    fn whitespace_around_the_parts_is_read_past() {
        // RFC 9110 5.6.1 and 12.4.2: OWS around the commas and the ";".
        assert_eq!(coding(&["  gzip ,\tbr ; q=0.5 "]), Some(Coding::Brotli));
        assert_eq!(coding(&["br ;q=0, gzip"]), Some(Coding::Gzip));
    }

    #[test]
    fn empty_list_elements_are_skipped() {
        // RFC 9110 5.6.1: a recipient MUST accept empty list elements.
        assert_eq!(coding(&[", ,br,"]), Some(Coding::Brotli));
        assert_eq!(coding(&[",,"]), None);
    }

    #[test]
    fn the_asterisk_names_neither_copy() {
        // "*" may stand for any coding the field does not list (RFC 9110
        // 12.5.3); the proxy reads it as naming neither copy, so a client
        // that says only "*" gets the file as it is, which "*" accepts.
        assert_eq!(coding(&["*"]), None);
        assert_eq!(coding(&["*, br;q=0"]), None);
        assert_eq!(coding(&["*;q=0, gzip"]), Some(Coding::Gzip));
    }

    #[test]
    fn a_refusal_outweighs_another_listing_of_the_same_coding() {
        assert_eq!(coding(&["br, br;q=0, gzip"]), Some(Coding::Gzip));
        assert_eq!(coding(&["br;q=0, br"]), None);
    }

    #[test]
    fn several_field_lines_are_one_list() {
        // RFC 9110 5.3: the lines of one field are one comma-separated list.
        assert_eq!(coding(&["gzip", "br"]), Some(Coding::Brotli));
        assert_eq!(coding(&["br", "br;q=0"]), None);
        assert_eq!(coding(&["br;q=0", "gzip"]), Some(Coding::Gzip));
    }

    /// One list element: a coding with a copy or without one, in either
    /// case, with a weight of 0, above it, no qvalue, or none.
    fn element() -> impl Strategy<Value = String> {
        let name = proptest::sample::select(vec![
            "br", "BR", "gzip", "GZIP", "x-gzip", "deflate", "identity", "*", "zstd",
        ]);
        let weight = proptest::option::of(proptest::sample::select(vec![
            "0", "0.0", "0.001", "0.5", "1", "1.0", "2", "x",
        ]));
        (name, weight).prop_map(|(name, weight)| match weight {
            Some(q) => format!("{name};q={q}"),
            None => name.to_owned(),
        })
    }

    proptest! {
        /// The field is the client's to write; no value of it panics.
        #[test]
        fn any_field_lines_are_read_without_panic(
            lines in proptest::collection::vec(any::<String>(), 0..4)
        ) {
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            let _ = coding(&lines);
        }

        /// What is listed decides, not where: neither an element's place in
        /// the list nor the field line it is on changes the answer.
        #[test]
        fn neither_the_order_nor_the_lines_matter(
            elements in proptest::collection::vec(element(), 0..6)
        ) {
            let lines: Vec<&str> = elements.iter().map(String::as_str).collect();
            let reversed: Vec<&str> = lines.iter().rev().copied().collect();
            let one = coding(&[&lines.join(", ")]);
            prop_assert_eq!(one, coding(&[&reversed.join(", ")]));
            prop_assert_eq!(one, coding(&lines));
        }

        /// Brotli refused anywhere is never sent, whatever else is listed.
        #[test]
        fn brotli_refused_anywhere_is_never_sent(
            elements in proptest::collection::vec(element(), 0..6)
        ) {
            let mut lines: Vec<&str> = elements.iter().map(String::as_str).collect();
            lines.push("br;q=0");
            prop_assert_ne!(coding(&lines), Some(Coding::Brotli));
        }

        /// Brotli taken and refused nowhere is sent, whatever else is listed.
        #[test]
        fn brotli_taken_and_refused_nowhere_is_sent(
            elements in proptest::collection::vec(element(), 0..6)
        ) {
            let mut lines: Vec<&str> = elements
                .iter()
                .map(String::as_str)
                .filter(|element| !element.to_ascii_lowercase().starts_with("br"))
                .collect();
            lines.push("br;q=0.5");
            prop_assert_eq!(coding(&lines), Some(Coding::Brotli));
        }
    }
}

// ---------------------------------------------------------------- connect_target

mod connect {
    use super::*;
    use std::time::Duration;

    /// The tests' targets are loopback listeners; the policy under test
    /// allows exactly that range.
    fn loopback() -> TargetPolicy {
        TargetPolicy::new(vec![Rule::parse_cidr("127.0.0.0/8").unwrap()])
    }

    fn io_kind(err: TargetError) -> std::io::ErrorKind {
        match err {
            TargetError::Io(e) => e.kind(),
            TargetError::Denied(why) => panic!("denied instead of an I/O error: {why}"),
            TargetError::Malformed(why) => panic!("malformed instead of an I/O error: {why}"),
        }
    }

    /// What a target the relay cannot read comes back as, for the tests
    /// below: the variant decides whether the browser is told it was
    /// refused or that the target failed (PRX-18).
    fn malformed(err: TargetError) -> String {
        match err {
            TargetError::Malformed(why) => why,
            other => panic!("expected a malformed target, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn connect_target_disables_nagle() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let target = addr.to_string();
        let policy = loopback();
        let (client, accepted) = tokio::join!(
            connect_target(&target, &policy, DEFAULT_CONNECT_TIMEOUT),
            listener.accept()
        );
        accepted.unwrap();
        assert!(client.unwrap().nodelay().unwrap());
    }

    #[tokio::test]
    async fn connect_target_reports_a_refused_port() {
        // The client end of a loopback connection, held open with its peer:
        // nothing listens on its port, so a connect is refused, and the
        // port stays this test's, where one bound and dropped could be taken
        // by a test running beside it (PX-27). A socket bound and never
        // listening holds a port too, but macOS drops a SYN to one
        // unanswered, so the dial timed out there (MAC-10). Its port is bound
        // before it connects, so Linux never hands it to the dial as its own
        // port, which then connected to itself (TEST-SC-1,
        // docs/audit/2026-11-04-proxy-test-self-connect.md).
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let (held, peer) = tokio::join!(
            socket.connect(listener.local_addr().unwrap()),
            listener.accept()
        );
        let (held, _peer) = (held.unwrap(), peer.unwrap());
        let target = held.local_addr().unwrap().to_string();
        let err = connect_target(&target, &loopback(), DEFAULT_CONNECT_TIMEOUT)
            .await
            .expect_err("nothing listens");
        assert_eq!(io_kind(err), std::io::ErrorKind::ConnectionRefused);
    }

    #[tokio::test]
    async fn connect_target_rejects_an_empty_target() {
        let err = connect_target("", &loopback(), DEFAULT_CONNECT_TIMEOUT)
            .await
            .unwrap_err();
        assert!(malformed(err).contains("has no host"));
    }

    #[tokio::test]
    async fn connect_target_rejects_a_target_without_port() {
        let err = connect_target("127.0.0.1", &loopback(), DEFAULT_CONNECT_TIMEOUT)
            .await
            .unwrap_err();
        assert!(malformed(err).contains("missing port"));
    }

    #[tokio::test]
    async fn connect_target_denies_by_default() {
        // PRX-02: an empty policy refuses a reachable listener before any
        // connection is attempted.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target = listener.local_addr().unwrap().to_string();
        match connect_target(&target, &TargetPolicy::default(), DEFAULT_CONNECT_TIMEOUT).await {
            Err(TargetError::Denied(why)) => assert!(why.contains(&target), "{why}"),
            other => panic!("expected a refusal, got {other:?}"),
        }
        let accepted = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
        assert!(
            accepted.is_err(),
            "the listener must never see a connection"
        );
    }

    #[tokio::test]
    async fn connect_target_rejects_unlisted_resolved_address() {
        // PRX-02: the policy names a different network than the one the
        // target resolves to, so the listener never accepts.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target = listener.local_addr().unwrap().to_string();
        let elsewhere = TargetPolicy::new(vec![Rule::parse_cidr("10.0.0.0/8").unwrap()]);
        match connect_target(&target, &elsewhere, DEFAULT_CONNECT_TIMEOUT).await {
            Err(TargetError::Denied(why)) => assert!(why.contains("127.0.0.1"), "{why}"),
            other => panic!("expected a refusal, got {other:?}"),
        }
        let accepted = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
        assert!(
            accepted.is_err(),
            "the listener must never see a connection"
        );
    }

    #[tokio::test]
    async fn connect_target_refuses_a_trusted_name_that_resolves_to_loopback() {
        // DNS rebinding in miniature: `localhost` is an allowed name, but
        // the address it resolves to is loopback, which only --allow-cidr
        // may open.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let by_name = TargetPolicy::new(vec![Rule::parse_host("localhost").unwrap()]);
        match connect_target(
            &format!("localhost:{port}"),
            &by_name,
            DEFAULT_CONNECT_TIMEOUT,
        )
        .await
        {
            Err(TargetError::Denied(why)) => {
                assert!(why.contains("only --allow-cidr can allow"), "{why}")
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
        let accepted = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
        assert!(
            accepted.is_err(),
            "the listener must never see a connection"
        );
    }

    #[tokio::test]
    async fn connect_target_uses_the_checked_address_of_a_name() {
        // `localhost` with loopback opened by CIDR: the connect reaches the
        // listener through whichever address the resolver returned first.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let policy = TargetPolicy::new(vec![
            Rule::parse_host("localhost").unwrap(),
            Rule::parse_cidr("127.0.0.0/8").unwrap(),
            Rule::parse_cidr("[::1/128]").unwrap(),
        ]);
        let target = format!("localhost:{port}");
        let (client, accepted) = tokio::join!(
            connect_target(&target, &policy, DEFAULT_CONNECT_TIMEOUT),
            listener.accept()
        );
        accepted.unwrap();
        client.unwrap();
    }

    #[test]
    fn the_caps_are_the_numbers_the_readme_names() {
        // The caps are read through their constants everywhere else, so a
        // changed product (cargo-mutants' `*` to `+`, 2026-10-30) moved every
        // test with it and the docs alone were wrong. The literals here, and
        // the flags table of docs/configuration.md, each flag's row naming
        // its cap or its default.
        assert_eq!(MAX_IDLE_TIMEOUT_SECS, 604_800, "7 days");
        assert_eq!(MAX_KEEPALIVE_INTERVAL_SECS, 3_600, "an hour");
        assert_eq!(MAX_CONNECT_TIMEOUT_SECS, 300, "5 minutes");
        assert_eq!(MAX_SESSION_DURATION_SECS, 2_592_000, "30 days");
        assert_eq!(DEFAULT_CONNECT_TIMEOUT, Duration::from_secs(10));
        assert_eq!(DEFAULT_IDLE_TIMEOUT, Duration::from_secs(600), "10 minutes");
        let guide = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../docs/configuration.md"
        ))
        .unwrap();
        let table = guide
            .split("\n## The proxy's flags")
            .nth(1)
            .and_then(|rest| rest.split("\n## ").next())
            .expect("docs/configuration.md's flags table");
        for (flag, says) in [
            ("--idle-timeout", "| `600` |"),
            ("--idle-timeout", "604800"),
            ("--keepalive-interval", "3600"),
            ("--connect-timeout", "| `10` |"),
            ("--connect-timeout", "300"),
            ("--max-session-duration", "2592000"),
        ] {
            let row = table
                .lines()
                .find(|line| line.starts_with(&format!("| `{flag}")))
                .unwrap_or_else(|| panic!("the flags table has no row for {flag}"));
            assert!(row.contains(says), "the {flag} row lacks {says:?}: {row}");
        }
    }

    #[test]
    fn the_connect_timeout_says_the_page_waits_30_seconds_for_dial_and_sign_in() {
        // R2-18 (docs/audit/2026-11-06-release-review/): the upgrade comes
        // before the dial, so the page's login deadline, core's
        // CONNECT_TIMEOUT of 30 s (WASM-14), covers the dial and the whole
        // sign-in after it. A --connect-timeout near that leaves the sign-in
        // no time, and one past it only holds the session's slots after the
        // page has given up; the flag's help and docs/proxy.md's Reaching the
        // target say so where the value is chosen.
        use clap::CommandFactory;
        let help = Args::command()
            .get_arguments()
            .find(|arg| arg.get_long() == Some("connect-timeout"))
            .and_then(|arg| arg.get_long_help())
            .map(ToString::to_string)
            .expect("--connect-timeout has a long help");
        let readme =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/proxy.md"))
                .unwrap();
        let reaching = readme
            .split("### Reaching the target")
            .nth(1)
            .and_then(|rest| rest.split("\n### ").next())
            .expect("docs/proxy.md's Reaching the target");
        for (place, text) in [("--help", help.as_str()), ("the README", reaching)] {
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            for says in ["30 seconds", "has given up"] {
                assert!(text.contains(says), "{place} lacks {says:?}: {text}");
            }
        }
    }

    #[test]
    fn the_relay_buffers_are_the_sizes_the_docs_name() {
        // CLAUDE.md: reads in 4 KiB chunks, a 128 KiB write buffer, 32 KiB
        // reads from the target; the write bound adds the frame's cap and
        // one message.
        assert_eq!(crate::WS_READ_BUFFER, 4_096);
        assert_eq!(crate::WS_WRITE_BUFFER, 131_072);
        assert_eq!(
            crate::MAX_WS_WRITE_BUFFER,
            131_072 + 1_048_576 + MAX_WS_MESSAGE
        );
        assert_eq!(READ_CHUNK, 32_768);
    }

    #[test]
    fn a_released_client_slot_frees_one_and_the_count_stands() {
        // docs/design/2026-10-25-sessions-per-client.md. The permit's drop
        // takes one from the client's count and forgets the client only at
        // zero; a drop that forgot the client at any other count (the `==`
        // mutant, 2026-10-30) let a fourth session in after the first ended.
        let clients = crate::ClientLimit::new(3);
        let client: std::net::IpAddr = "203.0.113.9".parse().unwrap();
        let first = clients.try_acquire(client).unwrap();
        let _second = clients.try_acquire(client).unwrap();
        let _third = clients.try_acquire(client).unwrap();
        assert_eq!(clients.try_acquire(client).err(), Some(3), "full");
        drop(first);
        let _fourth = clients.try_acquire(client).unwrap();
        assert_eq!(
            clients.try_acquire(client).err(),
            Some(3),
            "one released, one taken: full again, not reset"
        );
        assert!(
            crate::ClientLimit::none().try_acquire(client).is_ok(),
            "no ceiling: every client is taken"
        );
        assert_eq!(crate::ClientLimit::none().max(), None);
    }

    #[test]
    fn an_ipv6_client_is_counted_by_its_64() {
        // R1-70 (docs/audit/2026-11-06-release-review/): an IPv6 host
        // chooses the low 64 bits of its address itself (RFC 4291 2.5.4)
        // and changes them at will (RFC 8981), so a ceiling keyed on the
        // whole address let one client take every slot from as many
        // addresses of its /64.
        let ip = |s: &str| s.parse::<std::net::IpAddr>().unwrap();
        let clients = crate::ClientLimit::new(1);
        let first = clients.try_acquire(ip("2001:db8::1")).unwrap();
        for same in ["2001:db8::2", "2001:db8::ffff:ffff:ffff:ffff"] {
            assert_eq!(
                clients.try_acquire(ip(same)).err(),
                Some(1),
                "{same} is another address of the first's /64"
            );
        }
        let _other = clients
            .try_acquire(ip("2001:db8:0:1::1"))
            .expect("another /64 is another client");
        // The permit gives back the count it took, the /64's.
        drop(first);
        let _again = clients
            .try_acquire(ip("2001:db8::2"))
            .expect("the first's count came back with its permit");
        // IPv4 is counted by the whole address, an IPv4-mapped one as the
        // address it maps, and never as the /64 the mapping sits in.
        let v4 = crate::ClientLimit::new(1);
        let _held = v4.try_acquire(ip("203.0.113.9")).unwrap();
        assert_eq!(v4.try_acquire(ip("::ffff:203.0.113.9")).err(), Some(1));
        assert!(v4.try_acquire(ip("203.0.113.10")).is_ok());
        assert!(v4.try_acquire(ip("::ffff:203.0.113.11")).is_ok());
        // A unique local and a link-local address have 64-bit interface
        // identifiers too (RFC 4193 3.1, RFC 4291 2.5.6).
        for (held, same) in [("fd00:1::1", "fd00:1::2"), ("fe80::1", "fe80::2")] {
            let ours = crate::ClientLimit::new(1);
            let _held = ours.try_acquire(ip(held)).unwrap();
            assert_eq!(ours.try_acquire(ip(same)).err(), Some(1), "{same}");
        }
    }

    #[test]
    fn an_ipv6_address_that_embeds_an_ipv4_one_is_counted_as_it() {
        // Q3-01 (docs/audit/2026-11-06-release-review/): RFC 4291 2.5.4
        // gives a 64-bit interface identifier only to an address that does
        // not start with binary 000, and names the addresses with an IPv4
        // address embedded (2.5.5) as ones that start so. An IPv4 client
        // that reaches an IPv6-only proxy through a stateless translator
        // arrives as 64:ff9b::a.b.c.d (RFC 6052 2.1 and 2.2, SIIT-DC of
        // RFC 7755), and under the /64 every such client was one client.
        let ip = |s: &str| s.parse::<std::net::IpAddr>().unwrap();
        let clients = crate::ClientLimit::new(1);
        let _translated = clients.try_acquire(ip("64:ff9b::c000:201")).unwrap();
        let _another = clients
            .try_acquire(ip("64:ff9b::c000:202"))
            .expect("another IPv4 client behind the translator");
        assert_eq!(
            clients.try_acquire(ip("192.0.2.1")).err(),
            Some(1),
            "the IPv4 client the first one names"
        );
        // The IPv4-compatible form, deprecated (2.5.5.1), likewise.
        let _compatible = clients.try_acquire(ip("::203.0.113.9")).unwrap();
        let _other = clients
            .try_acquire(ip("::198.51.100.7"))
            .expect("another IPv4-compatible client");
        assert_eq!(clients.try_acquire(ip("203.0.113.9")).err(), Some(1));
        // Any other address that starts with binary 000 counts as itself:
        // the loopback, and RFC 8215's local-use prefix, where the IPv4
        // address sits wherever the prefix length the operator chose puts
        // it (RFC 6052 2.2).
        for (held, apart) in [
            ("::1", "::2"),
            ("64:ff9b:1::c000:201", "64:ff9b:1::c000:202"),
        ] {
            let ours = crate::ClientLimit::new(1);
            let _held = ours.try_acquire(ip(held)).unwrap();
            assert!(ours.try_acquire(ip(apart)).is_ok(), "{apart} is not {held}");
        }
    }

    proptest::proptest! {
        /// Q3-01's three rules over any address: an IPv4 client is one
        /// client however an IPv6 address carries it; two addresses outside
        /// ::/3 are one client exactly when they share their top 64 bits;
        /// and an address under ::/3 that carries no IPv4 address is a
        /// client of its own.
        #[test]
        fn a_client_is_its_ipv4_address_its_64_or_itself(
            v4 in proptest::prelude::any::<u32>(),
            high in proptest::prelude::any::<u64>(),
            low in proptest::prelude::any::<u64>(),
            other in proptest::prelude::any::<u64>(),
        ) {
            use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
            let key = crate::client_key;
            let alone = crate::ClientKey::address;
            let v6 = |bits: u128| IpAddr::V6(Ipv6Addr::from(bits));
            let address = Ipv4Addr::from(v4);
            let as_itself = alone(IpAddr::V4(address));
            let embedded = u128::from(v4);
            proptest::prop_assert_eq!(key(IpAddr::V4(address)), as_itself);
            proptest::prop_assert_eq!(key(v6((0xffff << 32) | embedded)), as_itself);
            proptest::prop_assert_eq!(key(v6((0x0064_ff9b << 96) | embedded)), as_itself);
            if address.octets()[0] != 0 {
                proptest::prop_assert_eq!(key(v6(embedded)), as_itself);
            }
            let top = u128::from(high) << 64;
            let here = v6(top | u128::from(low));
            if high >> 61 == 0 {
                let carries_ipv4 = high == 0 || high == 0x0064_ff9b_0000_0000;
                proptest::prop_assume!(!carries_ipv4);
                proptest::prop_assert_eq!(key(here), alone(here));
            } else {
                proptest::prop_assert_eq!(key(here), key(v6(top | u128::from(other))));
                proptest::prop_assert_ne!(key(here), key(v6(top ^ (1 << 64))));
            }
        }
    }

    #[test]
    fn a_client_key_is_written_as_the_address_or_the_network_it_counts() {
        // Q1-12 (docs/audit/2026-11-06-release-review/): the per-client
        // refusal names what it counted when that is more than the address
        // that asked, which may hold no session itself.
        let key = |s: &str| crate::client_key(s.parse().unwrap()).to_string();
        assert_eq!(key("203.0.113.9"), "203.0.113.9");
        assert_eq!(key("::ffff:203.0.113.9"), "203.0.113.9");
        assert_eq!(key("2001:db8::1"), "2001:db8::/64");
        assert_eq!(key("2001:db8:0:1:2:3:4:5"), "2001:db8:0:1::/64");
        assert_eq!(key("64:ff9b::c000:201"), "192.0.2.1");
        assert_eq!(key("::1"), "::1");
    }

    #[test]
    fn the_debug_of_the_tls_types_names_them_and_never_a_key() {
        let identity = crate::load_identity(
            &super::fixture("rsa-cert.pem"),
            &super::fixture("rsa-key.pem"),
        )
        .unwrap();
        let text = format!("{identity:?}");
        assert!(
            text.starts_with("Identity {") && text.contains("rsa-cert.pem"),
            "{text}"
        );
        assert!(
            !text.contains("PRIVATE KEY") && !text.contains("MII"),
            "{text}"
        );
        let acceptor = crate::tls_acceptor(identity).unwrap();
        assert!(format!("{acceptor:?}").starts_with("TlsAcceptor"));
        assert_eq!(
            format!("{:?}", Dialer::tcp(DEFAULT_CONNECT_TIMEOUT)),
            "Dialer"
        );
    }

    /// A dial that answers only when the test says so, which is how a
    /// resolver that hangs and a SYN nobody answers both look from here.
    async fn stalling_dial(
        finish: tokio::sync::oneshot::Receiver<()>,
    ) -> Result<tokio::net::TcpStream, TargetError> {
        let _ = finish.await;
        Err(TargetError::Io(std::io::Error::other("the dial ended")))
    }

    #[tokio::test(start_paused = true)]
    async fn connect_with_timeout_gives_up() {
        // PRX-08: a target on a filtered port answers neither the resolver
        // nor the SYN, and the kernel gives up after about two minutes. A
        // future that never finishes stands in for both, since a real
        // blackhole address needs the network and is not deterministic.
        let started = tokio::time::Instant::now();
        let err = with_connect_timeout(
            std::future::pending::<std::io::Result<tokio::net::TcpStream>>(),
            Duration::from_secs(10),
            &ConcurrencyLimit::new(1),
        )
        .await
        .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert_eq!(
            started.elapsed(),
            Duration::from_secs(10),
            "the wait must end at the deadline, not before or after"
        );
        // The relay calls it over `connect_target`, whose error type carries
        // the refusals too; expiry has to read as the same kind there.
        let err: TargetError = with_connect_timeout(
            std::future::pending::<Result<tokio::net::TcpStream, TargetError>>(),
            Duration::from_secs(10),
            &ConcurrencyLimit::new(1),
        )
        .await
        .unwrap_err();
        assert_eq!(io_kind(err), std::io::ErrorKind::TimedOut);
    }

    #[tokio::test(start_paused = true)]
    async fn a_connect_that_never_answers_ends_at_the_deadline_and_tries_no_other_address() {
        // SEC-021 (docs/audit/2026-10-30-full-review/): a dial's slot rode
        // through the TCP connects as well as the resolve, and a connect to
        // an address that swallows SYNs has the kernel's two minutes. The
        // resolve's thread cannot be taken back (PRX-08); the connects that
        // follow it end at the deadline themselves.
        let addrs = vec![
            "192.0.2.1:3389".parse().unwrap(),
            "192.0.2.2:3389".parse().unwrap(),
        ];
        let (steps, lines) = DialSteps::channel();
        let mut steps = steps;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let connects = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = connects.clone();
        let err = connect_addrs(addrs, &mut steps, deadline, move |_addr| {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            std::future::pending::<std::io::Result<tokio::net::TcpStream>>()
        })
        .await
        .unwrap_err();
        assert_eq!(io_kind(err), std::io::ErrorKind::TimedOut);
        assert!(
            tokio::time::Instant::now() >= deadline,
            "it waited for the deadline, not less"
        );
        assert_eq!(
            connects.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the second address is not tried past the deadline"
        );
        drop(steps);
        let said = reported(lines);
        assert_eq!(said[0], "connecting to 192.0.2.1:3389");
        assert_eq!(
            said[1], "connect to 192.0.2.1:3389 did not finish before the deadline",
            "{said:?}"
        );
        assert_eq!(said.len(), 2, "{said:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_dial_whose_connects_never_answer_gives_its_slot_back_at_the_deadline() {
        // The inverse of `a_dial_the_wait_gave_up_on_keeps_its_slot`: a
        // resolve that is done and connects that hang end with the wait,
        // so the slot comes back and the next session can dial.
        let dials = ConcurrencyLimit::new(1);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let dial = async move {
            let mut steps = DialSteps::silent();
            connect_addrs(
                vec!["192.0.2.1:3389".parse().unwrap()],
                &mut steps,
                deadline,
                |_addr| std::future::pending::<std::io::Result<tokio::net::TcpStream>>(),
            )
            .await
        };
        let err: TargetError = with_connect_timeout(dial, Duration::from_secs(10), &dials)
            .await
            .unwrap_err();
        assert_eq!(io_kind(err), std::io::ErrorKind::TimedOut);
        for _ in 0..16 {
            if dials.available() == 1 {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(
            dials.available(),
            1,
            "the connects ended with the deadline, so the slot is back"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_dial_the_wait_gave_up_on_keeps_its_slot() {
        // The other half of PRX-08. `lookup_host` is `getaddrinfo` on the
        // blocking pool and dropping the future leaves that thread parked,
        // so the ceiling may not come back with the wait: if it did, every
        // browser would start another lookup each --connect-timeout while
        // the old threads were still there, and the deadline would leave
        // the pool worse off than no deadline at all.
        let dials = ConcurrencyLimit::new(1);
        let (finish, dial) = tokio::sync::oneshot::channel();
        let err: TargetError =
            with_connect_timeout(stalling_dial(dial), Duration::from_secs(10), &dials)
                .await
                .unwrap_err();
        assert_eq!(io_kind(err), std::io::ErrorKind::TimedOut);
        assert_eq!(
            dials.available(),
            0,
            "the dial is still running, so its slot is still taken"
        );

        // The next session finds no slot and is told so, rather than
        // parking a second thread behind the first.
        let err: TargetError = with_connect_timeout(
            std::future::pending::<Result<tokio::net::TcpStream, TargetError>>(),
            Duration::from_secs(10),
            &dials,
        )
        .await
        .unwrap_err();
        assert_eq!(io_kind(err), std::io::ErrorKind::WouldBlock);

        // The slot comes back when the dial itself ends, which is what it
        // stands for.
        finish.send(()).unwrap();
        for _ in 0..16 {
            if dials.available() == 1 {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(
            dials.available(),
            1,
            "the finished dial must give its slot back"
        );
    }

    // A real clock, not `start_paused`: a paused runtime jumps to the next
    // timer as soon as it has nothing to poll, and a real loopback connect
    // leaves it with nothing to poll until the kernel reports completion.
    // Linux reports it before the runtime idles; macOS does not, so a paused
    // clock timed this out on every run there with no time having passed.
    #[tokio::test]
    async fn connect_within_the_timeout_hands_back_the_socket() {
        // The deadline covers resolve and connect together and gets out of
        // the way when both are done: what the bounded call returns is what
        // `connect_target` returned, and the slot is free again.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target = listener.local_addr().unwrap().to_string();
        let policy = Arc::new(loopback());
        let dials = ConcurrencyLimit::new(1);
        let (client, accepted) = tokio::join!(
            with_connect_timeout(
                Dialer::tcp(DEFAULT_CONNECT_TIMEOUT).dial_with_steps(
                    target,
                    Arc::clone(&policy),
                    DialSteps::silent()
                ),
                Duration::from_secs(10),
                &dials
            ),
            listener.accept()
        );
        accepted.unwrap();
        assert!(client.unwrap().nodelay().unwrap());
        assert_eq!(dials.available(), 1, "a finished dial holds nothing");
    }

    /// Every step a dial reported, once it is over.
    fn reported(mut lines: tokio::sync::mpsc::UnboundedReceiver<String>) -> Vec<String> {
        let mut said = Vec::new();
        while let Ok(line) = lines.try_recv() {
            said.push(line);
        }
        said
    }

    #[tokio::test]
    async fn an_address_is_dialled_without_a_resolve_step() {
        // An IP literal is no name: there is nothing to look up, so the
        // steps start at the connect. The success line is the session's,
        // not the dial's, so a dial that reports nothing still gets one.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target = listener.local_addr().unwrap().to_string();
        let (mut steps, lines) = DialSteps::channel();
        let policy = loopback();
        let (client, accepted) = tokio::join!(
            connect_target_with_steps(&target, &policy, &mut steps, DEFAULT_CONNECT_TIMEOUT),
            listener.accept()
        );
        accepted.unwrap();
        client.unwrap();
        drop(steps);
        assert_eq!(reported(lines), [format!("connecting to {target}")]);
    }

    #[tokio::test]
    async fn a_name_is_reported_resolved_and_then_dialled() {
        // `localhost` may resolve to ::1 as well as 127.0.0.1, in an order
        // that is the host's, and only the IPv4 address listens: what is
        // held is the resolve first, then each attempt, the last of them
        // the one that answered.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let policy = TargetPolicy::new(vec![
            Rule::parse_cidr("127.0.0.0/8").unwrap(),
            Rule::parse_cidr("[::1/128]").unwrap(),
        ]);
        let target = format!("localhost:{port}");
        let (mut steps, lines) = DialSteps::channel();
        let (client, accepted) = tokio::join!(
            connect_target_with_steps(&target, &policy, &mut steps, DEFAULT_CONNECT_TIMEOUT),
            listener.accept()
        );
        accepted.unwrap();
        client.unwrap();
        drop(steps);
        let said = reported(lines);
        assert_eq!(said[0], "resolving \"localhost\"", "{said:?}");
        assert!(
            said[1].starts_with("\"localhost\" resolved to ")
                && said[1].contains("127.0.0.1")
                && said[1].ends_with(" ms"),
            "{said:?}"
        );
        assert_eq!(
            said.last().unwrap(),
            &format!("connecting to 127.0.0.1:{port}"),
            "{said:?}"
        );
        for line in &said[2..said.len() - 1] {
            assert!(
                line.starts_with("connecting to ") || line.starts_with("connect to "),
                "{said:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_refused_connect_is_reported_with_the_os_reason() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (held, peer) = tokio::join!(
            tokio::net::TcpStream::connect(listener.local_addr().unwrap()),
            listener.accept()
        );
        let (held, _peer) = (held.unwrap(), peer.unwrap());
        let target = held.local_addr().unwrap().to_string();
        let (mut steps, lines) = DialSteps::channel();
        let err =
            connect_target_with_steps(&target, &loopback(), &mut steps, DEFAULT_CONNECT_TIMEOUT)
                .await
                .expect_err("nothing listens");
        drop(steps);
        let TargetError::Io(e) = err else {
            panic!("expected an I/O error, got {err:?}");
        };
        assert_eq!(
            reported(lines),
            [
                format!("connecting to {target}"),
                format!("connect to {target} failed: {e}")
            ]
        );
    }

    #[tokio::test]
    async fn a_target_no_rule_covers_reports_no_step() {
        // Refused before the resolver is asked, so nothing was resolved and
        // nothing dialled; the reason is the session's to send.
        let (mut steps, lines) = DialSteps::channel();
        let err = connect_target_with_steps(
            "rdp.example:3389",
            &TargetPolicy::default(),
            &mut steps,
            DEFAULT_CONNECT_TIMEOUT,
        )
        .await
        .expect_err("no rule covers it");
        assert!(matches!(err, TargetError::Denied(_)), "{err:?}");
        drop(steps);
        assert_eq!(reported(lines), Vec::<String>::new());
    }

    #[tokio::test]
    async fn the_relay_dials_with_steps() {
        // `Dialer::tcp` is what the binary dials with, so it is the one that
        // must hand its steps on; `dial` alone stays silent.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target = listener.local_addr().unwrap().to_string();
        let (steps, lines) = DialSteps::channel();
        let (client, accepted) = tokio::join!(
            Dialer::tcp(DEFAULT_CONNECT_TIMEOUT).dial_with_steps(
                target.clone(),
                Arc::new(loopback()),
                steps
            ),
            listener.accept()
        );
        accepted.unwrap();
        client.unwrap();
        assert_eq!(reported(lines), [format!("connecting to {target}")]);
    }

    #[test]
    fn dial_limit_follows_the_sessions_but_stops_at_the_pool() {
        // One dial per session slot is the bound the relay wants; the cap
        // is there because the dials are threads of a pool of 512 that the
        // rest of the process shares, and --max-sessions has no ceiling of
        // its own.
        assert_eq!(dial_limit(8).max(), 8);
        assert_eq!(dial_limit(usize::MAX).max(), MAX_DIALS_IN_FLIGHT);
        assert_eq!(
            Args::parse_from(["remo-proxy", "--max-sessions", "9"])
                .session_limits()
                .dials
                .max(),
            9
        );
    }

    #[test]
    fn frame_build_limit_follows_the_sessions_but_stops_at_its_cap() {
        // PX-24 (inventory 2026-10-17): the builds hold blocking threads of
        // the pool the dials' getaddrinfo needs, so their number is capped
        // as the dials' is. The value is written here, not read.
        assert_eq!(super::super::frame_build_limit(8).max(), 8);
        assert_eq!(super::super::frame_build_limit(usize::MAX).max(), 128);
        assert_eq!(
            Args::parse_from(["remo-proxy", "--max-sessions", "9"])
                .session_limits()
                .frame_builds
                .max(),
            9
        );
    }
}

// ------------------------------------------------- this crate's sources

/// The crate's own sources, for the guards that read them (`one_verifier`).
/// The X.509 walker's guard (SEC-11) is `remo-spki/tests/one_walker.rs`,
/// which reads every crate's, this one's included (PX-26).
///
/// The file this module is in is left out, because the names the guards look
/// for are in it as text.
mod sources {
    use std::fs;
    use std::path::{Path, PathBuf};

    /// Every `.rs` file under `src/` except this one, with its text.
    pub(super) fn crate_sources() -> Vec<(PathBuf, String)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut pending = vec![root];
        let mut out = Vec::new();
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(&dir).expect("readable source dir") {
                let path = entry.expect("dir entry").path();
                if path.is_dir() {
                    pending.push(path);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && path.file_name().is_some_and(|n| n != "tests.rs")
                {
                    let text = fs::read_to_string(&path).expect("readable source file");
                    out.push((path, text));
                }
            }
        }
        assert!(!out.is_empty(), "no sources found to scan");
        out
    }
}

// ------------------------------------- one check of the RDP server's certificate

/// The check of the RDP server's certificate is `remo-tls`'s, which the
/// live checks dial with and the browser handshakes with, and this crate
/// keeps no copy of it (`docs/design/2026-09-30-proxy-tls.md`, then
/// `docs/design/2026-10-09-browser-tls.md`).
///
/// The relay had its own once: a native-tls connector and a pin check made
/// on the certificate after the handshake, where `remo-tls` checks the pin
/// inside it. A second copy drifts, as the X.509 walker did (SEC-11,
/// whose guard is `remo-spki/tests/one_walker.rs`), so this scans `src/` the
/// way that guard does, and the way `remo-live/tests/live_one_verifier.rs` and
/// `remo-wasm/tests/wasm_one_verifier.rs` scan the clients', and fails if
/// the crate implements a certificate verifier, installs one, or builds a
/// rustls client configuration of its own: each is a check `remo-tls`
/// does not see. The relay dials no TLS any more; what it does is send the
/// browser the policy `remo-tls` makes from its flags, and the HTTPS
/// listener's rustls configuration is a server's, which checks no
/// certificate.
///
/// The live harness's guard can also keep rustls out of its normal
/// dependencies, so that no alias in `src/` can reach it; the proxy cannot,
/// since its listener is rustls. So the scan forbids the names themselves
/// rather than the phrases a copy writes with them, and an alias does not
/// hide one: a verifier cannot be implemented without naming its trait, nor
/// a client configuration built without naming its type. What it still
/// cannot see is a name put together by a macro or written by a build
/// script, which review has to.
mod one_verifier {
    use super::sources::crate_sources;

    /// What a second check would have to name: rustls's verifier trait,
    /// the module it lives in, the call that installs a verifier, and the
    /// client configuration a verifier goes into. None has a use in the
    /// proxy but a check of its own: the relay dials no TLS, and the check
    /// the browser makes is `remo-tls`'s, by the policy frame it writes.
    const FORBIDDEN: &[&str] = &[
        "ServerCertVerifier",
        "client::danger",
        "with_custom_certificate_verifier",
        "ClientConfig",
    ];

    fn is_word(c: char) -> bool {
        c.is_alphanumeric() || c == '_'
    }

    /// `text` without its comment lines, so that a comment naming an item
    /// is not taken for the item.
    fn code(text: &str) -> String {
        text.lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The forbidden words `text` has in code, each starting a word, so
    /// that `danger::ServerCertVerifier` is found and a type named
    /// `MyServerCertVerifier` is not.
    fn second_checks(text: &str) -> Vec<&'static str> {
        let code = code(text);
        FORBIDDEN
            .iter()
            .filter(|words| {
                code.match_indices(*words)
                    .any(|(at, _)| !code[..at].chars().next_back().is_some_and(is_word))
            })
            .copied()
            .collect()
    }

    #[test]
    fn the_server_certificate_check_is_not_defined_here() {
        let mut found = Vec::new();
        for (path, text) in crate_sources() {
            for words in second_checks(&text) {
                found.push(format!("{} has `{words}`", path.display()));
            }
        }
        assert!(
            found.is_empty(),
            "the server certificate check lives in remo-tls: {}",
            found.join(", ")
        );
    }

    /// What a second writer of the policy frame would have to name: its
    /// magic, as a byte string or as `remo_tls::MAGIC`. The frame's one
    /// writer is `ServerTls::policy_frame`, in `remo-tls`, and a frame
    /// written here instead would drift from the reader the browser runs, as
    /// two copies of a wire format have before (SEC-11). A magic spelled as
    /// four numbers is what this cannot see, which review has to.
    const SECOND_WRITER: &[&str] = &["rrpf", "MAGIC"];

    /// The second writer's words `text` has in code, each starting a word.
    fn second_writers(text: &str) -> Vec<&'static str> {
        let code = code(text);
        SECOND_WRITER
            .iter()
            .filter(|words| {
                code.match_indices(*words)
                    .any(|(at, _)| !code[..at].chars().next_back().is_some_and(is_word))
            })
            .copied()
            .collect()
    }

    /// The other half of the guard: with no check here, the relay has to be
    /// sending the browser the policy `remo-tls` writes, or the browser
    /// would be told to check against nothing (BT-P9). So the library, where
    /// the relay is, calls the one writer, and no source here spells the
    /// frame's magic. Naming any `remo_tls::` path, which this asked
    /// before, the `pub use` above passes.
    #[test]
    fn the_relay_sends_the_policy_through_remo_tls() {
        let sources = crate_sources();
        let writes = sources.iter().any(|(path, text)| {
            path.file_name().is_some_and(|n| n != "main.rs")
                && code(text).contains(".policy_frame(")
        });
        assert!(
            writes,
            "the library does not write the frame with ServerTls::policy_frame"
        );
        let mut found = Vec::new();
        for (path, text) in &sources {
            for words in second_writers(text) {
                found.push(format!("{} has `{words}`", path.display()));
            }
        }
        assert!(
            found.is_empty(),
            "the policy frame's one writer is remo-tls's: {}",
            found.join(", ")
        );
    }

    /// The scan is shown to name each spelling of a second writer, and to
    /// leave comments and look-alike names alone.
    #[test]
    fn the_scan_names_a_second_frame_writer_and_nothing_else() {
        let copy = r#"
            let mut frame = b"rrpf".to_vec();
            frame.extend_from_slice(&remo_tls::MAGIC);
        "#;
        assert_eq!(second_writers(copy), SECOND_WRITER.to_vec());
        let innocent = r#"
            // The frame's magic is `rrpf`, remo_tls::MAGIC, never ours.
            const NO_MAGIC_HERE: u8 = 0;
        "#;
        assert_eq!(second_writers(innocent), Vec::<&str>::new());
    }

    /// A guard that passes on a copy it cannot see is worse than none, so
    /// the scan is shown to name each thing it refuses, and to leave
    /// comments and look-alike names alone.
    #[test]
    fn the_scan_names_a_second_check_and_nothing_else() {
        let copy = r#"
            #[derive(Debug)]
            struct AnyCert;
            impl rustls::client::danger::ServerCertVerifier for AnyCert {}
            fn config() -> rustls::ClientConfig {
                rustls::ClientConfig::builder()
                    .dangerous()
                    .with_custom_certificate_verifier(Arc::new(AnyCert))
                    .with_no_client_auth()
            }
        "#;
        assert_eq!(second_checks(copy), FORBIDDEN.to_vec());

        // The same under other names: an alias hides the phrases a copy
        // writes, never the item it names.
        let aliased_verifier = r#"
            use rustls::client::danger::ServerCertVerifier as Check;
            impl Check for AnyCert {}
        "#;
        assert!(
            second_checks(aliased_verifier).contains(&"ServerCertVerifier"),
            "{:?}",
            second_checks(aliased_verifier)
        );
        let aliased_config = r#"
            use rustls::ClientConfig as Cc;
            let config = Cc::builder();
        "#;
        assert!(
            second_checks(aliased_config).contains(&"ClientConfig"),
            "{:?}",
            second_checks(aliased_config)
        );
        let aliased_module = r#"
            use rustls::client::danger as d;
            impl d::ServerCertVerifier for AnyCert {}
        "#;
        assert!(
            second_checks(aliased_module).contains(&"client::danger"),
            "{:?}",
            second_checks(aliased_module)
        );

        let innocent = r#"
            // The ServerCertVerifier for --server-pin is remo-tls's, and so
            // are with_custom_certificate_verifier and ClientConfig::builder.
            trait MyServerCertVerifier {}
            impl MyServerCertVerifier for Thing {}
            let config = rustls::ServerConfig::builder_with_provider(provider);
        "#;
        assert_eq!(second_checks(innocent), Vec::<&str>::new());
    }
}

// ---------------------------------------------------------------- step lines

/// The text the page and the proxy trade outside the relay, a browser note
/// and a step line, is spelled in both crates, which depend on neither:
/// the proxy's constants here, the wasm's in its `socket.rs`. A copy of
/// a rule is held to the rule (CLAUDE.md, "One copy of each rule"; audit
/// 2026-10-22, REF-010), as `MAX_RELAY_MESSAGE` is by living in
/// `remo-tls`.
#[test]
fn the_page_speaks_the_proxys_note_and_step_grammar() {
    let socket = include_str!("../../remo-wasm/src/socket.rs");
    for line in [
        format!("pub const NOTE_PREFIX: &str = {:?};", super::NOTE_PREFIX),
        format!("pub const DEBUG_PREFIX: &str = {:?};", super::DEBUG_PREFIX),
        // The page's ping and the answer it reads
        // (docs/design/2026-11-17-a-round-trip-of-our-own.md).
        format!("pub const PING_PREFIX: &str = {:?};", super::PING_PREFIX),
        format!("pub const PONG_PREFIX: &str = {:?};", super::PONG_PREFIX),
        format!(
            "pub const NOTE_MAX_BYTES: usize = {};",
            super::NOTE_MAX_BYTES
        ),
        // The page reads a step by its prefix without the space, and trims.
        format!(
            "text.strip_prefix({:?})",
            super::steps::STEP_PREFIX.trim_end()
        ),
        // The page cuts a step to as many characters as the proxy sends
        // bytes, so a proxy that keeps the bound is never cut.
        format!(
            "pub const MAX_STEP_CHARS: usize = {};",
            super::steps::MAX_STEP_BYTES
        ),
    ] {
        assert!(socket.contains(&line), "remo-wasm/src/socket.rs: {line}");
    }
    // The page's Statistics lines are made to fit a debug line, so their
    // bound is this constant too (docs/design/2026-10-30-test-automation.md).
    let store = include_str!("../../static/store.mjs");
    for line in [
        format!("export const DEBUG_LINE_BYTES = {};", super::NOTE_MAX_BYTES),
        // And its stream counts its lines against the proxy's room a session,
        // so it stops itself and says why rather than going on unheard.
        format!(
            "export const DEBUG_LINES_A_SESSION = {};",
            super::MAX_DEBUG_LINES
        ),
    ] {
        assert!(store.contains(&line), "static/store.mjs: {line}");
    }
    // The end note is held within the bytes this proxy logs of it, its end's
    // text giving way, so a note with the session's video numbers is never
    // cut (docs/design/2026-10-21-end-reports.md).
    let input = include_str!("../../static/input.mjs");
    let line = format!("export const NOTE_BYTES = {};", super::NOTE_MAX_BYTES);
    assert!(input.contains(&line), "static/input.mjs: {line}");
}

mod step_lines {
    use super::super::steps::{DialSteps, StepBudget, MAX_STEP_BYTES, MAX_STEP_LINES};

    #[test]
    fn a_step_goes_out_with_its_prefix() {
        let mut budget = StepBudget::default();
        assert_eq!(
            budget.message("connected to 127.0.0.1:3389 in 2 ms"),
            Some("STEP: connected to 127.0.0.1:3389 in 2 ms".to_owned())
        );
    }

    #[test]
    fn a_session_sends_at_most_sixteen_lines() {
        assert_eq!(MAX_STEP_LINES, 16);
        let mut budget = StepBudget::default();
        let sent = (0..40)
            .filter_map(|i| budget.message(&format!("step {i}")))
            .collect::<Vec<_>>();
        assert_eq!(sent.len(), 16);
        assert_eq!(
            sent.last().unwrap(),
            "STEP: step 15",
            "the first sixteen go"
        );
    }

    #[test]
    fn a_long_line_is_cut_to_200_bytes_on_a_char_boundary() {
        assert_eq!(MAX_STEP_BYTES, 200);
        let mut budget = StepBudget::default();
        // `STEP: ` and `x` are seven bytes, so 193 are left for two-byte
        // characters: 96 fit, and the 97th would end mid-character.
        let message = budget.message(&format!("x{}", "é".repeat(200))).unwrap();
        assert_eq!(message.len(), 199);
        assert_eq!(message, format!("STEP: x{}", "é".repeat(96)));
        // Exactly the bound is not cut.
        let exact = "y".repeat(MAX_STEP_BYTES - "STEP: ".len());
        assert_eq!(budget.message(&exact).unwrap().len(), MAX_STEP_BYTES);
    }

    #[test]
    fn a_browser_that_did_not_take_a_step_is_sent_no_more() {
        // The policy frame's send ends the session for a browser that is
        // gone; until then no further step waits on it.
        let mut budget = StepBudget::default();
        assert!(budget.message("one").is_some());
        budget.stop();
        assert_eq!(budget.message("two"), None);
    }

    #[test]
    fn a_silent_dial_formats_nothing() {
        // Without --show-dial-steps the dial's reports cost nothing: the
        // text is never made.
        let mut steps = DialSteps::silent();
        steps.say(|| panic!("a silent dial formatted a step"));
    }

    #[test]
    fn a_dial_hands_on_at_most_fifteen_steps() {
        // A name with many addresses, each refused, would otherwise queue a
        // line per attempt for a browser that is sent sixteen at most; the
        // sixteenth is the session's, for the dial's outcome (audit
        // 2026-10-22).
        let (mut steps, mut lines) = DialSteps::channel();
        for i in 0..40 {
            steps.say(|| format!("step {i}"));
        }
        drop(steps);
        let mut said = 0;
        while lines.try_recv().is_ok() {
            said += 1;
        }
        assert_eq!(said, MAX_STEP_LINES - 1);
    }
}

// ---------------------------------------------------------------- Direction

mod direction {
    use super::*;

    #[test]
    fn fresh_counters_read_zero() {
        assert_eq!(Direction::default().summary(), "0 frames / 0 bytes");
    }

    #[test]
    fn add_counts_one_frame_and_its_bytes() {
        let d = Direction::default();
        d.add(10);
        d.add(0);
        d.add(5);
        assert_eq!(d.summary(), "3 frames / 15 bytes");
    }
}

// ------------------------------------------------------- websocket message kind

mod ws_message {
    use super::*;
    use axum::extract::ws::{CloseFrame, Message};

    #[test]
    fn an_ignored_frame_logs_only_kind_and_length() {
        // PRX-13: a frame the relay ignores (a text or a ping during the
        // relay) is client-controlled, so the trace line about it must carry
        // the kind and the length and nothing the client wrote.
        let secret = "secret".repeat(10);
        let described = describe_message(&Message::Text(secret.into()));
        assert_eq!(described, "text frame, 60 bytes");
        assert!(!described.contains("secret"));
    }

    #[test]
    fn every_message_kind_is_named_with_its_length() {
        assert_eq!(
            describe_message(&Message::Binary(vec![0u8; 7].into())),
            "binary frame, 7 bytes"
        );
        assert_eq!(
            describe_message(&Message::Ping(vec![0u8; 3].into())),
            "ping frame, 3 bytes"
        );
        assert_eq!(
            describe_message(&Message::Pong(Vec::new().into())),
            "pong frame, 0 bytes"
        );
    }

    #[test]
    fn close_frame_reports_its_code_but_not_its_reason() {
        // The reason is client-controlled text like any payload.
        let described = describe_message(&Message::Close(Some(CloseFrame {
            code: 1000,
            reason: "secret".into(),
        })));
        assert_eq!(described, "close frame, code 1000");
        assert!(!described.contains("secret"));
        assert_eq!(describe_message(&Message::Close(None)), "close frame");
    }
}

// ------------------------------------------------------------- RDP's shape

/// The page's version marker (BT-W3): exactly the frame's version, as the
/// page's `WsTransport::connect` spells it, is this build's; no marker is
/// an older page's, and any other value another build's.
mod page_marker {
    use crate::{page_build, PageBuild};

    #[test]
    fn a_page_of_this_build_names_the_frame_version() {
        assert_eq!(
            page_build(Some(remo_tls::VERSION.to_string().as_str())),
            PageBuild::This
        );
    }

    #[test]
    fn no_marker_is_an_older_page() {
        assert_eq!(page_build(None), PageBuild::Older);
    }

    #[test]
    fn another_spelling_is_another_build() {
        let version = remo_tls::VERSION;
        for marker in [
            String::new(),
            format!("0{version}"),
            format!("{version} "),
            format!("{}", version.wrapping_add(1)),
            "v1".to_string(),
        ] {
            assert_eq!(page_build(Some(&marker)), PageBuild::Another, "{marker:?}");
        }
    }
}

mod rdp_shape {
    use crate::{rdp_shaped_reply, rdp_shaped_request};

    /// What core sends first: TPKT, then an X.224 Connection Request with an
    /// RDP_NEG_REQ (MS-RDPBCGR 2.2.1.1).
    const CONNECTION_REQUEST: [u8; 19] = [
        0x03, 0x00, 0x00, 0x13, 0x0e, 0xe0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x08, 0x00,
        0x01, 0x00, 0x00, 0x00,
    ];
    /// An RDP server's answer: TPKT, then an X.224 Connection Confirm.
    const CONNECTION_CONFIRM: [u8; 11] = [
        0x03, 0x00, 0x00, 0x0b, 0x06, 0xd0, 0x00, 0x00, 0x12, 0x34, 0x00,
    ];

    #[test]
    fn a_connection_request_has_rdps_shape() {
        assert!(rdp_shaped_request(&CONNECTION_REQUEST));
        // The two bytes are the whole check: version 3 and the reserved 0
        // (RFC 1006 section 6), whatever follows.
        assert!(rdp_shaped_request(&[0x03, 0x00]));
    }

    #[test]
    fn a_first_message_too_short_for_a_tpkt_header_is_not_rdps() {
        // The browser sends a PDU per message, so its first holds the whole
        // Connection Request: one shorter than the header's first two bytes
        // is not one, and is refused rather than waited on.
        assert!(!rdp_shaped_request(&[]));
        assert!(!rdp_shaped_request(&[0x03]));
    }

    #[test]
    fn what_other_clients_send_first_is_not_rdps() {
        for first in [
            &b"GET /admin HTTP/1.1\r\n"[..],
            b"SSH-2.0-OpenSSH_9.9\r\n",
            // A TLS ClientHello's record header.
            &[0x16, 0x03, 0x01, 0x02, 0x00],
            // SMB over TCP: a NetBIOS session message header.
            &[0x00, 0x00, 0x00, 0x85, 0xff, 0x53, 0x4d, 0x42],
            // Version 3 with the reserved byte not zero.
            &[0x03, 0x01, 0x00, 0x13],
        ] {
            assert!(!rdp_shaped_request(first), "{first:02x?}");
        }
    }

    #[test]
    fn a_reply_needs_its_version_byte_alone() {
        assert!(rdp_shaped_reply(&CONNECTION_CONFIRM));
        // A read may return the one byte, and more follows in the next: the
        // version is the start of a TPKT, and that is the check.
        assert!(rdp_shaped_reply(&[0x03]));
    }

    #[test]
    fn what_other_services_answer_first_is_not_rdps() {
        for first in [
            &[][..],
            b"HTTP/1.1 400 Bad Request\r\n",
            b"SSH-2.0-OpenSSH_9.9\r\n",
            b"220 smtp.example ESMTP\r\n",
            // A TLS alert's record header, from a server that speaks TLS at once.
            &[0x15, 0x03, 0x03, 0x00, 0x02],
            // A NetBIOS negative session response.
            &[0x83, 0x00, 0x00, 0x01, 0x8f],
        ] {
            assert!(!rdp_shaped_reply(first), "{first:02x?}");
        }
    }
}

// ------------------------------------------------- server -> browser frame reads

mod frame_reads {
    use super::*;
    use std::pin::Pin;
    use std::task::{Context, Poll};
    use tokio::io::{AsyncRead, ReadBuf};

    /// A reader that hands out `data` one read at a time and remembers where
    /// it was told to put the bytes. That address is what tells a copy from a
    /// copy-free read: the frame the relay sends is either the very buffer
    /// the bytes landed in, or a second buffer holding the same bytes.
    struct RecordingReader {
        data: Vec<u8>,
        per_read: usize,
        dst: Option<usize>,
    }

    impl RecordingReader {
        fn new(data: &[u8], per_read: usize) -> Self {
            Self {
                data: data.to_vec(),
                per_read,
                dst: None,
            }
        }
    }

    impl AsyncRead for RecordingReader {
        fn poll_read(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            let this = self.get_mut();
            let n = this.data.len().min(this.per_read).min(buf.remaining());
            let chunk: Vec<u8> = this.data.drain(..n).collect();
            buf.put_slice(&chunk);
            // The filled region starts where the reader was pointed, and the
            // buffer it was given was empty, so this is that buffer's start.
            this.dst = Some(buf.filled().as_ptr() as usize);
            Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn the_frame_is_the_buffer_the_bytes_were_read_into() {
        // PRX-PERF: every byte of the display stream goes through this read,
        // so the frame must be the allocation the bytes arrived in and not a
        // copy of one.
        let mut server = RecordingReader::new(b"display stream", 64);
        let frame = read_frame(&mut server).await.unwrap();
        assert_eq!(frame, b"display stream");
        assert_eq!(
            server.dst,
            Some(frame.as_ptr() as usize),
            "the frame is a copy of the buffer the read filled"
        );
    }

    #[tokio::test]
    async fn a_frame_holds_at_most_one_read_chunk() {
        // The frame size the browser sees is unchanged by the finding: one
        // read, at most READ_CHUNK bytes, one frame.
        let mut server = RecordingReader::new(&vec![0x5au8; READ_CHUNK * 2], usize::MAX);
        let frame = read_frame(&mut server).await.unwrap();
        assert_eq!(frame.len(), READ_CHUNK);
    }

    #[tokio::test]
    async fn a_server_that_closed_reads_an_empty_frame() {
        // What ends the arm: a read of zero bytes, as `read` reported it
        // before.
        let mut server = RecordingReader::new(b"", 64);
        assert!(read_frame(&mut server).await.unwrap().is_empty());
    }
}

// ------------------------------------------- clipboard contents stay out of the log

// The marker, its frame and its forms, shared with tests/proxy_logging.rs so
// that the two searches cannot drift apart.
#[path = "../tests/clipboard_marker/mod.rs"]
mod clipboard_marker;

/// Clipboard contents are never logged, at any level, in any crate, and the
/// proxy is one of them (CLAUDE.md, Working rules). The relay carries the
/// session's bytes, which are the browser's TLS records now that the browser
/// does the server's TLS, but what it logs is held to sizes alone whatever
/// it carries, and nothing but a test holds it to that. This is that test:
/// one session through the listener, the router and the relay the binary
/// runs, with a marker crossing both ways in clear inside the cliprdr frames
/// a copy really makes, under a logger that keeps every record at `trace`.
///
/// Everything the proxy's own code writes passes. The websocket library under
/// axum would not, in either direction. At `trace`, tungstenite 0.29 writes
/// every frame the relay sends the browser twice with its whole payload
/// (`Sending frame: {:?}` and `writing frame {}`, `protocol/mod.rs` and
/// `protocol/frame/mod.rs`), so a proxy run with `RUST_LOG=trace` logs each
/// remote copy the browser fetches. It writes every frame the browser sends as
/// well (`received frame {}`, `protocol/frame/mod.rs`), before it removes the
/// mask, and the mask hides nothing from a reader of the log: it is four bytes
/// repeated (RFC 6455 section 5.3), and a slow-path frame starts with four
/// known ones, TPKT's `03 00` and the frame's length (RFC 1006 section 6),
/// which the same line prints. XORed out of the first four printed bytes they
/// give the key, and the key gives the frame: a probe over this capture on
/// 2026-09-29 got the browser's Format Data Response back byte for byte that
/// way, the marker in it. So the Client Info PDU with the password, and every
/// offer to the remote, are in that log too. A message that happens to be valid
/// UTF-8 is also written as text, unmasked (`Received message {}`), which a
/// fast-path keyboard PDU is, every byte of it under 0x80: a press of scancode
/// 0x21 came out as `\u{4}\u{4}\u{0}!`, the key in the clear. No form of the
/// marker finds a masked frame, so the last test below holds that no trace line
/// of the library's reaches the log at all.
///
/// So the binary's logger sits behind a cap that drops every library's
/// records above `debug` whatever `RUST_LOG` says (`remo_log::LibraryCap`,
/// which `remo_log::init` installs; PRX-TRACE-1). The logger here is
/// installed by the test, not by `main`, so it is put behind the same cap by
/// the same `remo_log::install`, and the last two tests see what the
/// binary's log would. The first leaves the library's trace lines out by
/// name, so that it holds the proxy's own lines whatever becomes of the cap.
/// `tests/proxy_logging.rs` runs the binary itself the same way.
mod clipboard_log {
    use super::clipboard_marker::{carry_both_ways, every_form, MARKER};
    use crate::{
        build_router, serve_http, ConcurrencyLimit, OriginPolicy, Rule, SessionLimits, TargetPolicy,
    };
    use futures_util::StreamExt;
    use std::collections::BTreeSet;
    use std::net::SocketAddr;
    use std::sync::{Mutex, Once};
    use std::time::Duration;
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::{ClientRequestBuilder, Message};

    /// Every thread the proxy under test runs on has a name that starts so.
    const PROXY_THREAD: &str = "clipboard-log-proxy";

    /// One record, kept with the thread that wrote it.
    struct Captured {
        thread: String,
        level: log::Level,
        target: String,
        text: String,
    }

    struct Capture(Mutex<Vec<Captured>>);

    impl log::Log for Capture {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }

        fn log(&self, record: &log::Record) {
            let current = std::thread::current();
            // The proxy's threads alone: the test's own websocket client runs
            // the same library on the test's thread, and what it writes is not
            // the proxy's log. Every other test in this binary writes on a
            // thread of its own too, and is left out the same way.
            let Some(thread) = current.name().filter(|n| n.starts_with(PROXY_THREAD)) else {
                return;
            };
            let captured = Captured {
                thread: thread.to_string(),
                level: record.level(),
                target: record.target().to_string(),
                text: record.args().to_string(),
            };
            CAPTURE.0.lock().unwrap().push(captured);
        }

        fn flush(&self) {}
    }

    static CAPTURE: Capture = Capture(Mutex::new(Vec::new()));

    fn install() {
        static INSTALL: Once = Once::new();
        INSTALL.call_once(|| {
            // Behind the cap `remo_log::init` puts the binary's logger
            // behind, installed the same way, so that what reaches this
            // capture is what would reach the binary's log. Nothing else in
            // this binary installs a logger. Were one to, the checks that the
            // capture is live would fail rather than let the search pass over
            // a capture that saw nothing.
            let _ = remo_log::install(&CAPTURE, log::LevelFilter::Trace);
        });
    }

    /// The records the proxy on `thread` wrote, as (level, target, text).
    fn records(thread: &str) -> Vec<(log::Level, String, String)> {
        CAPTURE
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.thread == thread)
            .map(|r| (r.level, r.target.clone(), r.text.clone()))
            .collect()
    }

    /// Serve the router as the binary does, on a thread of its own named
    /// `thread`, and hand back the address it listens on. A current-thread
    /// runtime keeps every task of the proxy on that one thread, and its
    /// blocking pool takes the same name, so a record the proxy writes is
    /// told from the test's own by the thread's name alone.
    fn serve_on_a_thread(thread: &'static str) -> SocketAddr {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name(thread.to_string())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .thread_name(thread)
                    .build()
                    .unwrap();
                runtime.block_on(async move {
                    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                    tx.send(listener.local_addr().unwrap()).unwrap();
                    let router = build_router(
                        None,
                        TargetPolicy::new(vec![Rule::parse_cidr("127.0.0.0/8").unwrap()]),
                        OriginPolicy::default(),
                        SessionLimits::default(),
                    );
                    serve_http(listener, router, ConcurrencyLimit::default()).await;
                });
            })
            .unwrap();
        rx.recv().unwrap()
    }

    /// Run one session through a proxy on `thread` that carries `marker` to
    /// the server and back, then end it from the browser; the frames that
    /// went up and down.
    async fn session_carrying(marker: &str, thread: &'static str) -> (Vec<u8>, Vec<u8>) {
        install();
        let proxy = serve_on_a_thread(thread);
        let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_addr = target.local_addr().unwrap();
        // With the version marker a page of this build sends (BT-W3).
        let url = format!(
            "ws://{proxy}/ws?target={target_addr}&policy={}",
            remo_tls::VERSION
        );
        let request = ClientRequestBuilder::new(url.parse().unwrap())
            .with_header("Origin", format!("http://{proxy}"));
        let (mut ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        let (mut server, _) = target.accept().await.unwrap();

        // The relay's first messages are the step line that says where it
        // connected and its policy frame, both sent before the relay starts
        // and outside its counters, so what the close line counts is the
        // two frames below.
        match ws.next().await {
            Some(Ok(Message::Text(step))) => assert!(
                step.starts_with(&format!("STEP: connected to {target_addr} in ")),
                "{step}"
            ),
            other => panic!("expected the connected step, got {other:?}"),
        }
        match ws.next().await {
            Some(Ok(Message::Binary(frame))) => {
                remo_tls::PolicyFrame::parse(&frame).expect("the policy frame");
            }
            other => panic!("expected the policy frame, got {other:?}"),
        }

        let (up, down) = carry_both_ways(&mut ws, &mut server, marker).await;
        // The relay lets go of the server's socket before it gives the
        // browser its close (BT-P1), and writes its close line after that,
        // so the log is complete once the line is in it.
        while !records(thread)
            .iter()
            .any(|(_, _, text)| text.starts_with("session closed: "))
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        (up, down)
    }

    /// That the capture is the logger the proxy writes through, at `trace`:
    /// the relay's lines for both frames and its close line, with their
    /// sizes, so a search that finds nothing has searched something.
    fn assert_live(records: &[(log::Level, String, String)], up: &[u8], down: &[u8]) {
        let relay = |level: log::Level, text: &str| {
            records
                .iter()
                .any(|(l, target, t)| *l == level && target == "remo_proxy" && t.contains(text))
        };
        assert!(
            relay(
                log::Level::Trace,
                &format!("browser -> server {} bytes", up.len())
            ),
            "the relay's trace line for the browser's frame was not captured"
        );
        assert!(
            relay(log::Level::Trace, "server -> browser"),
            "the relay's trace line for the server's frame was not captured"
        );
        assert!(
            relay(
                log::Level::Info,
                &format!("browser -> server 1 frames / {} bytes", up.len())
            ) && relay(log::Level::Info, &format!("/ {} bytes)", down.len())),
            "the relay's close line was not captured"
        );
    }

    /// The records that hold a form of `marker`, as `level target: form`.
    fn leaks(records: &[(log::Level, String, String)], marker: &str) -> Vec<String> {
        let forms = every_form(marker);
        records
            .iter()
            .flat_map(|(level, target, text)| {
                forms
                    .iter()
                    .filter(|form| text.contains(form.as_str()))
                    .map(move |form| format!("{level} {target}: {form:?}"))
            })
            .collect()
    }

    /// A trace line of tungstenite's, which prints frames (the module's note).
    fn websocket_frame_line((level, target, _): &(log::Level, String, String)) -> bool {
        *level == log::Level::Trace
            && (target == "tungstenite" || target.starts_with("tungstenite::"))
    }

    /// Run the session on `thread`, check that its capture is live, and
    /// return what the proxy wrote.
    async fn logged_session(thread: &'static str) -> Vec<(log::Level, String, String)> {
        let session = session_carrying(MARKER, thread);
        let (up, down) = tokio::time::timeout(Duration::from_secs(30), session)
            .await
            .expect("the session ends");
        let records = records(thread);
        assert_live(&records, &up, &down);
        records
    }

    #[tokio::test]
    async fn the_proxy_logs_no_form_of_a_clipboard_text() {
        let mut records = logged_session("clipboard-log-proxy-relay").await;
        records.retain(|r| !websocket_frame_line(r));
        let leaks = leaks(&records, MARKER);
        assert!(leaks.is_empty(), "{leaks:#?}");
    }

    #[tokio::test]
    async fn not_even_its_websocket_library_does() {
        let records = logged_session("clipboard-log-proxy-library").await;
        let leaks = leaks(&records, MARKER);
        assert!(leaks.is_empty(), "{leaks:#?}");
    }

    #[tokio::test]
    async fn no_trace_line_of_its_websocket_library_reaches_the_log() {
        let records = logged_session("clipboard-log-proxy-frames").await;
        // Named by their first two words, which say what the line is and stop
        // before any payload it carries.
        let lines: BTreeSet<String> = records
            .iter()
            .filter(|r| websocket_frame_line(r))
            .map(|(level, target, text)| {
                let words: Vec<&str> = text.split_whitespace().take(2).collect();
                format!("{level} {target}: {}", words.join(" "))
            })
            .collect();
        assert!(lines.is_empty(), "{lines:#?}");
    }
}
