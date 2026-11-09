// Native-only: these use proptest or read the crate's own sources. The
// browser tests are the `*_browser.rs` files, run by `wasm-pack test`.
#![cfg(not(target_arch = "wasm32"))]

//! Characterization of the URL parameter parsers through the crate's public
//! API: exact behaviour for the values the page produces, and proptest
//! round-trip and fuzz-style checks over arbitrary strings.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use log::LevelFilter;
use proptest::prelude::*;
use remo_wasm::console_level_from_query;
use remo_wasm::query::{proxy_target, retarget};

/// Every level the console can be at, `off` its default
/// (docs/design/2026-10-29-one-log.md).
const LEVELS: [LevelFilter; 6] = [
    LevelFilter::Off,
    LevelFilter::Error,
    LevelFilter::Warn,
    LevelFilter::Info,
    LevelFilter::Debug,
    LevelFilter::Trace,
];

/// A query string as `index.html` would carry it: `?log=<level>` among other
/// parameters, none of which is itself named `log`.
fn other_params() -> impl Strategy<Value = Vec<(String, String)>> {
    prop::collection::vec(
        (
            "[a-z]{1,6}".prop_filter("not the log key", |k| k != "log"),
            "[a-z0-9%]{0,6}",
        ),
        0..4,
    )
}

/// A target's value made of the escapes `proxy_target` decodes, their pieces
/// and their neighbours, so a run of them, such as `%%5D3A`, comes up often.
fn target_value() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop::sample::select(vec![
            "%3A", "%3a", "%5B", "%5b", "%5D", "%5d", "%25", "%", "3", "5", "A", "a", "B", "b",
            "D", "d", ":", "[", "]", "1",
        ]),
        0..24,
    )
    .prop_map(|pieces| pieces.concat())
}

/// `value` decoded as the page's `encodeURIComponent` encoded it, in one pass
/// from the left: `%3A`, `%5B` and `%5D` in either case, nothing else.
fn decoded_once(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(next) = rest.chars().next() {
        let plain = match rest.get(..3) {
            Some("%3A" | "%3a") => Some(':'),
            Some("%5B" | "%5b") => Some('['),
            Some("%5D" | "%5d") => Some(']'),
            _ => None,
        };
        match plain {
            Some(plain) => {
                out.push(plain);
                rest = &rest[3..];
            }
            None => {
                out.push(next);
                rest = &rest[next.len_utf8()..];
            }
        }
    }
    out
}

fn join(params: &[(String, String)]) -> String {
    params
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

#[test]
fn the_page_url_forms_map_to_their_level() {
    assert_eq!(console_level_from_query("?log=debug"), LevelFilter::Debug);
    assert_eq!(console_level_from_query("?log=trace"), LevelFilter::Trace);
    assert_eq!(console_level_from_query(""), LevelFilter::Off);
    assert_eq!(console_level_from_query("?"), LevelFilter::Off);
}

#[test]
fn the_proxy_url_index_html_builds_yields_host_and_port() {
    // `ws(s)://<page host>/ws?target=host%3Aport`, the page's encodeURIComponent form.
    assert_eq!(
        proxy_target("wss://testhost:9000/ws?target=testhost%3A3389").as_deref(),
        Some("testhost:3389")
    );
    assert_eq!(
        proxy_target("ws://localhost:8081/ws?target=10.0.0.5%3A3389").as_deref(),
        Some("10.0.0.5:3389")
    );
}

proptest! {
    #[test]
    fn any_query_string_yields_a_level_without_panicking(query in ".{0,64}") {
        let level = console_level_from_query(&query);
        prop_assert!(LEVELS.contains(&level));
    }

    #[test]
    fn a_level_written_into_the_query_reads_back(
        level in prop::sample::select(LEVELS.to_vec()),
        before in other_params(),
        after in other_params(),
        upper in any::<bool>(),
        question_mark in any::<bool>(),
    ) {
        let name = level.as_str();
        let name = if upper { name.to_uppercase() } else { name.to_lowercase() };
        let mut params = before;
        params.push(("log".to_string(), name));
        params.extend(after);
        let prefix = if question_mark { "?" } else { "" };
        let query = format!("{prefix}{}", join(&params));
        prop_assert_eq!(console_level_from_query(&query), level);
    }

    #[test]
    fn a_query_without_a_log_key_leaves_the_console_off(params in other_params()) {
        prop_assert_eq!(console_level_from_query(&format!("?{}", join(&params))), LevelFilter::Off);
    }

    #[test]
    fn host_and_port_round_trip_through_the_target_parameter(
        host in "[a-z0-9.-]{1,24}",
        port in any::<u16>(),
        before in other_params(),
        lowercase_escape in any::<bool>(),
    ) {
        let escape = if lowercase_escape { "%3a" } else { "%3A" };
        let mut params = before;
        params.push(("target".to_string(), format!("{host}{escape}{port}")));
        let url = format!("wss://p/ws?{}", join(&params));
        let expected = format!("{host}:{port}");
        prop_assert_eq!(proxy_target(&url), Some(expected));
    }

    /// A Server Redirection's host is the server's choice of bytes
    /// (MS-RDPBCGR 2.2.13.1), so `retarget` either refuses it or keeps the
    /// URL as it was but for a target of letters, digits, dots and hyphens,
    /// or a bracketed IPv6 literal, with the old port (BR-32).
    #[test]
    fn any_redirect_host_is_refused_or_kept_inside_the_target(
        host in prop_oneof![".{0,40}", "[a-zA-Z0-9.:\\[\\]%&?=/#-]{0,40}"],
        port in prop::option::of(any::<u16>()),
        before in other_params(),
        after in other_params(),
    ) {
        prop_assume!(before.iter().chain(&after).all(|(key, _)| key != "target"));
        let mut params = before;
        let old = match port {
            Some(p) => format!("old%3A{p}"),
            None => "old".to_string(),
        };
        params.push(("target".to_string(), old));
        params.extend(after);
        let url = format!("wss://p/ws?{}", join(&params));
        let Some(rewritten) = retarget(&url, &host) else {
            return Ok(());
        };
        let (base, query) = rewritten.split_once('?').expect("a query");
        prop_assert_eq!(base, "wss://p/ws");
        let keys = |q: &str| q.split('&').map(|kv| kv.split_once('=').map_or(kv, |(k, _)| k).to_string()).collect::<Vec<_>>();
        prop_assert_eq!(keys(query), keys(url.split_once('?').expect("a query").1));
        let target = proxy_target(&rewritten).expect("a target");
        let (name, rest) = match target.strip_prefix('[') {
            Some(v6) => {
                let (inside, rest) = v6.split_once(']').expect("a closing bracket");
                prop_assert!(inside.parse::<std::net::Ipv6Addr>().is_ok(), "{inside}");
                (None, rest.to_string())
            }
            None => match target.split_once(':') {
                Some((name, port)) => (Some(name.to_string()), format!(":{port}")),
                None => (Some(target.clone()), String::new()),
            },
        };
        if let Some(name) = name {
            prop_assert!(!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-'), "{name}");
        }
        prop_assert_eq!(rest, port.map(|p| format!(":{p}")).unwrap_or_default());
    }

    /// No escape of the three the page writes in a target survives, whatever
    /// the URL around it (R1-58).
    #[test]
    fn any_url_yields_a_target_without_panicking_or_an_escape_it_decodes(
        url in prop_oneof![
            ".{0,80}".prop_map(|url| url),
            target_value().prop_map(|value| format!("wss://p/ws?target={value}")),
        ],
    ) {
        if let Some(target) = proxy_target(&url) {
            for escape in ["%3A", "%3a", "%5B", "%5b", "%5D", "%5d"] {
                prop_assert!(!target.contains(escape), "{escape} in {target:?}");
            }
            prop_assert!(url.contains("target="));
        }
    }

    /// The target is decoded once, left to right, as the page encoded it:
    /// an escape is never made out of what another one became, `%25` stays,
    /// and so does a `%` that starts none of the three.
    #[test]
    fn the_target_is_decoded_once(value in target_value()) {
        prop_assert_eq!(
            proxy_target(&format!("wss://p/ws?target={value}")),
            Some(decoded_once(&value))
        );
    }
}
