//! What the page passes in through URLs: the console's level from the page's
//! query string and the proxy target from the WebSocket URL.

/// The console's level from the page's query string, e.g. `?log=trace`: the
/// level it names, in any case, or `off` with none or one that names no
/// level. The page's Debug is where a person reads lines, every one at
/// `debug` and above, so the console writes nothing unless asked and no
/// line is in both by default (`docs/design/2026-10-29-one-log.md`);
/// `?log=trace` is how trace is read, with every level above it for the
/// steps around it.
pub fn console_level_from_query(query: &str) -> log::LevelFilter {
    value_of(query, "log")
        .and_then(|value| value.parse().ok())
        .unwrap_or(log::LevelFilter::Off)
}

/// The first value for `key` in a query string, with or without its `?`.
fn value_of<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query
        .trim_start_matches('?')
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, value)| value)
}

/// The `target=host:port` value from the proxy URL's query string, with the
/// escapes the page's `encodeURIComponent` writes in a target decoded back
/// (`decode_target`), so an IPv6 literal reads `[2001:db8::1]:3389`.
/// Used to name where a redirected reconnect or a rejoin is going, on the
/// bar and in the log; the reconnect itself reuses `proxy_url`.
pub fn proxy_target(url: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(key, _)| *key == "target")
        .map(|(_, value)| decode_target(value))
}

/// `value` with `%3A` between host and port and `%5B` and `%5D` around an
/// IPv6 literal decoded, in either case, and no other escape: the three the
/// page's `encodeURIComponent` writes in a target (R1-58,
/// docs/audit/2026-11-06-release-review/). Replacing them one after another
/// decodes in one pass, since what each becomes is neither `%` nor a hex
/// digit, so nothing decoded can make a new escape with its neighbours.
fn decode_target(value: &str) -> String {
    [
        ("%3A", ":"),
        ("%3a", ":"),
        ("%5B", "["),
        ("%5b", "["),
        ("%5D", "]"),
        ("%5d", "]"),
    ]
    .iter()
    .fold(value.to_string(), |text, (escape, plain)| {
        text.replace(escape, plain)
    })
}

/// The port of a decoded `host[:port]` target, read as the proxy's
/// `split_host_port` reads it, so the two cannot disagree about which part
/// is the port (BR-9): after `]:` for a bracketed IPv6 literal, none for an
/// unbracketed string with more than one `:` (a bare IPv6 literal, whose
/// last group may be all digits and is still no port), else after the one
/// `:`. Only an all-digit port is one.
fn target_port(target: &str) -> Option<&str> {
    let port = if let Some(rest) = target.strip_prefix('[') {
        rest.split_once("]:")?.1
    } else if target.matches(':').count() > 1 {
        return None;
    } else {
        target.split_once(':')?.1
    };
    (!port.is_empty() && port.chars().all(|c| c.is_ascii_digit())).then_some(port)
}

/// A host this client is willing to splice into the proxy URL's `?target=`.
///
/// The name comes off the wire, from a Server Redirection PDU's TargetFQDN,
/// TargetNetAddress or TargetNetBiosName (MS-RDPBCGR 2.2.13.1), so it is a
/// server's choice of bytes and not a host until something checks. Anything
/// with URL syntax in it would otherwise let that server add a query
/// parameter, change the path or point the page somewhere else entirely, so
/// the rule is a deny-list-free one: letters, digits, dot and hyphen, or an
/// IPv6 literal, and nothing else. A name this refuses is not a name this
/// client can honour, and the caller reconnects where it already was.
///
/// This is not the security boundary -- the proxy resolves every `?target=`
/// and checks it against its allowlist on every connection, so a host that
/// gets through here still has to be one the deployment permits. It is the
/// narrower job of keeping a server's bytes inside the field they belong to.
fn host_for_url(host: &str) -> Option<String> {
    if let Ok(v6) = host.parse::<std::net::Ipv6Addr>() {
        return Some(format!("[{v6}]"));
    }
    let plausible = !host.is_empty()
        && host.len() <= 253
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    plausible.then(|| host.to_string())
}

/// Percent-encode a target value the way the page's `encodeURIComponent`
/// does, so a rewritten URL is spelled like the one the page built.
fn encode_target(value: &str) -> String {
    value
        .chars()
        .map(|c| match c {
            ':' => "%3A".to_string(),
            '[' => "%5B".to_string(),
            ']' => "%5D".to_string(),
            other => other.to_string(),
        })
        .collect()
}

/// The same proxy URL with its `?target=` pointed at `host`, keeping the port
/// the current target names.
///
/// `None` when there is nothing to rewrite (no `target=` in the URL) or when
/// `host` is not one `host_for_url` will accept. The port is kept rather
/// than replaced because a Server Redirection carries no port: it names a
/// machine, and the service is the one already being spoken to.
#[must_use]
pub fn retarget(url: &str, host: &str) -> Option<String> {
    let host = host_for_url(host)?;
    let current = proxy_target(url)?;
    let port = target_port(&current);
    let replacement = match port {
        Some(p) => encode_target(&format!("{host}:{p}")),
        None => encode_target(&host),
    };

    let (base, query) = url.split_once('?')?;
    let rewritten: Vec<String> = query
        .split('&')
        .map(|kv| match kv.split_once('=') {
            Some(("target", _)) => format!("target={replacement}"),
            _ => kv.to_string(),
        })
        .collect();
    Some(format!("{base}?{}", rewritten.join("&")))
}

/// The proxy URL with this page's version marker on it, `policy=` and the
/// version of the policy frame the page reads (`remo_tls::VERSION`), which
/// the proxy holds every socket to before it dials (BT-W3 of
/// `docs/audit/2026-10-10-browser-tls.md`, decided 2026-10-10).
///
/// A page from before the marker, a tab left open across a proxy deploy,
/// sends none and is closed `1008 page from an older build: reload`, which it
/// shows as it is, where it would otherwise read the frame's `rrpf` as a
/// fast-path header and wait 30 s. Its one caller is `WsTransport::connect`,
/// which every socket of a session is opened through, a redirect's included,
/// so the URLs the page and `retarget` build never carry it themselves. Any
/// `policy` the URL already has is dropped first, so the proxy reads one
/// value, and it is this page's.
#[must_use]
pub fn with_policy_marker(url: &str) -> String {
    let marker = format!("policy={}", remo_tls::VERSION);
    let Some((base, query)) = url.split_once('?') else {
        return format!("{url}?{marker}");
    };
    let mut kept: Vec<&str> = query
        .split('&')
        .filter(|kv| !kv.is_empty() && kv.split_once('=').map_or(*kv, |(key, _)| key) != "policy")
        .collect();
    kept.push(&marker);
    format!("{base}?{}", kept.join("&"))
}

#[cfg(test)]
mod tests {
    use super::{console_level_from_query, proxy_target, retarget, with_policy_marker};
    use log::LevelFilter;

    /// The console is silent unless `?log=` names a level
    /// (docs/design/2026-10-29-one-log.md): the page's Debug is where a
    /// person reads lines.
    #[test]
    fn the_console_is_off_without_a_log_parameter() {
        assert_eq!(console_level_from_query(""), LevelFilter::Off);
        assert_eq!(
            console_level_from_query("?host=x&port=3389"),
            LevelFilter::Off
        );
    }

    #[test]
    fn reads_the_log_parameter_case_insensitively() {
        assert_eq!(console_level_from_query("?log=debug"), LevelFilter::Debug);
        assert_eq!(console_level_from_query("?log=TRACE"), LevelFilter::Trace);
        assert_eq!(
            console_level_from_query("?a=1&log=warn&b=2"),
            LevelFilter::Warn
        );
        assert_eq!(console_level_from_query("?log=info"), LevelFilter::Info);
        assert_eq!(console_level_from_query("?log=off"), LevelFilter::Off);
    }

    /// A value that names no level is not a guess at what was meant.
    #[test]
    fn an_unknown_level_leaves_the_console_off() {
        assert_eq!(console_level_from_query("?log=loud"), LevelFilter::Off);
        assert_eq!(console_level_from_query("?log="), LevelFilter::Off);
    }

    /// Another parameter, the overlay's `debug=1` of before 2026-10-29
    /// included, leaves the console to `log`.
    #[test]
    fn other_parameters_leave_the_console_to_log() {
        assert_eq!(console_level_from_query("?debug=1"), LevelFilter::Off);
        assert_eq!(
            console_level_from_query("?debug=1&log=warn"),
            LevelFilter::Warn
        );
        assert_eq!(
            console_level_from_query("?log=trace&debug=1"),
            LevelFilter::Trace
        );
    }

    #[test]
    fn proxy_target_reads_the_target_query_parameter() {
        assert_eq!(
            proxy_target("ws://p:8081/ws?target=srv%3A3389").as_deref(),
            Some("srv:3389")
        );
        assert_eq!(
            proxy_target("wss://p/ws?log=debug&target=srv:3389").as_deref(),
            Some("srv:3389")
        );
        assert_eq!(proxy_target("ws://p:8081/ws"), None);
    }

    #[test]
    fn the_log_key_must_match_exactly_and_the_first_one_wins() {
        assert_eq!(console_level_from_query("?logx=debug"), LevelFilter::Off);
        assert_eq!(console_level_from_query("?Log=debug"), LevelFilter::Off);
        assert_eq!(console_level_from_query("?xlog=debug"), LevelFilter::Off);
        assert_eq!(
            console_level_from_query("?log=warn&log=error"),
            LevelFilter::Warn
        );
        assert_eq!(
            console_level_from_query("?log=loud&log=error"),
            LevelFilter::Off
        );
    }

    /// Every level's name, and `off`, which says what no value says.
    #[test]
    fn every_level_name_parses_and_anything_else_is_off() {
        assert_eq!(console_level_from_query("?log=error"), LevelFilter::Error);
        assert_eq!(console_level_from_query("?log=warn"), LevelFilter::Warn);
        assert_eq!(console_level_from_query("?log=info"), LevelFilter::Info);
        assert_eq!(console_level_from_query("?log=debug"), LevelFilter::Debug);
        assert_eq!(console_level_from_query("?log=trace"), LevelFilter::Trace);
        assert_eq!(console_level_from_query("?log=off"), LevelFilter::Off);
        assert_eq!(console_level_from_query("?log=debug=1"), LevelFilter::Off);
        assert_eq!(console_level_from_query("?log=%20debug"), LevelFilter::Off);
    }

    #[test]
    fn the_leading_question_mark_is_optional_and_bare_keys_are_skipped() {
        assert_eq!(console_level_from_query("log=debug"), LevelFilter::Debug);
        assert_eq!(console_level_from_query("??log=debug"), LevelFilter::Debug);
        assert_eq!(
            console_level_from_query("?log&log=debug"),
            LevelFilter::Debug
        );
        assert_eq!(console_level_from_query("&&log=warn&&"), LevelFilter::Warn);
    }

    /// The escapes the page's `encodeURIComponent` writes in a target, in
    /// either case, and no other: an IPv6 literal is named with its
    /// brackets, as the person typed it, never `%5B::1%5D` (R1-58,
    /// docs/audit/2026-11-06-release-review/).
    #[test]
    fn proxy_target_decodes_the_colon_and_bracket_escapes_and_no_other() {
        assert_eq!(
            proxy_target("ws://p/ws?target=srv%3a3389").as_deref(),
            Some("srv:3389")
        );
        assert_eq!(
            proxy_target("ws://p/ws?target=%5B%3A%3A1%5D%3A3389").as_deref(),
            Some("[::1]:3389")
        );
        assert_eq!(
            proxy_target("ws://p/ws?target=%5b2001%3adb8%3a%3a1%5d%3a3389").as_deref(),
            Some("[2001:db8::1]:3389")
        );
        assert_eq!(
            proxy_target("ws://p/ws?target=a%3A1#frag").as_deref(),
            Some("a:1#frag")
        );
        // `%25` is not decoded, so the colon behind it was never one.
        assert_eq!(
            proxy_target("ws://p/ws?target=a%2Fb%253A1").as_deref(),
            Some("a%2Fb%253A1")
        );
    }

    #[test]
    fn proxy_target_takes_the_first_target_and_needs_a_query_string() {
        assert_eq!(proxy_target("ws://p/ws?target=").as_deref(), Some(""));
        assert_eq!(
            proxy_target("ws://p/ws?target=a:1&target=b:2").as_deref(),
            Some("a:1")
        );
        assert_eq!(proxy_target("ws://p/ws&target=a:1"), None);
        assert_eq!(proxy_target("ws://p/ws?targets=a:1"), None);
        assert_eq!(proxy_target("ws://p/ws?target"), None);
        assert_eq!(proxy_target(""), None);
        assert_eq!(proxy_target("?target=x").as_deref(), Some("x"));
    }

    // ── Retargeting for a server redirection ──────────────────────────────

    #[test]
    fn retarget_replaces_the_host_and_keeps_the_port() {
        assert_eq!(
            retarget("ws://p:8081/ws?target=srv%3A3389", "other.example").as_deref(),
            Some("ws://p:8081/ws?target=other.example%3A3389")
        );
        assert_eq!(
            retarget("wss://p/ws?log=debug&target=srv:3390", "other").as_deref(),
            Some("wss://p/ws?log=debug&target=other%3A3390"),
            "the other query parameters are left alone"
        );
    }

    /// The host is a TargetFQDN/TargetNetAddress/TargetNetBiosName straight off
    /// the wire, so a server that answers with URL syntax must not be able to
    /// steer the rest of the query -- or the path, or a second parameter.
    #[test]
    fn retarget_refuses_a_host_that_is_not_one() {
        for hostile in [
            "evil&log=trace",
            "evil?x=1",
            "evil#frag",
            "evil/../ws",
            "evil host",
            "evil\nlog=trace",
            "",
            "srv:3389",
            "%2F",
        ] {
            assert_eq!(
                retarget("ws://p:8081/ws?target=srv%3A3389", hostile),
                None,
                "{hostile:?} is not a host name"
            );
        }
    }

    #[test]
    fn retarget_brackets_an_ipv6_literal() {
        assert_eq!(
            retarget("ws://p/ws?target=srv%3A3389", "2001:db8::1").as_deref(),
            Some("ws://p/ws?target=%5B2001%3Adb8%3A%3A1%5D%3A3389")
        );
    }

    #[test]
    fn retarget_needs_a_target_to_rewrite() {
        assert_eq!(retarget("ws://p:8081/ws", "other"), None);
        assert_eq!(retarget("ws://p:8081/ws?log=debug", "other"), None);
    }

    /// A target with no port keeps having none rather than acquiring 3389
    /// from nowhere: the proxy is what decides the default.
    #[test]
    fn retarget_leaves_a_portless_target_portless() {
        assert_eq!(
            retarget("ws://p/ws?target=srv", "other").as_deref(),
            Some("ws://p/ws?target=other")
        );
    }

    /// The port is read as the proxy's `split_host_port` reads it (BR-9):
    /// after `]:` for a bracketed literal, none for a bare one, whose last
    /// group of digits is no port.
    #[test]
    fn retarget_reads_the_port_as_the_proxy_does() {
        assert_eq!(
            retarget("ws://p/ws?target=fe80%3A%3A1", "other").as_deref(),
            Some("ws://p/ws?target=other")
        );
        assert_eq!(
            retarget("ws://p/ws?target=fe80%3A%3A1%3A3389", "other").as_deref(),
            Some("ws://p/ws?target=other")
        );
        assert_eq!(
            retarget("ws://p/ws?target=%5Bfe80%3A%3A1%5D%3A3390", "other").as_deref(),
            Some("ws://p/ws?target=other%3A3390")
        );
        assert_eq!(
            retarget("ws://p/ws?target=%5Bfe80%3A%3A1%5D", "other").as_deref(),
            Some("ws://p/ws?target=other")
        );
    }

    // ── The version marker (BT-W3) ─────────────────────────────────────────

    /// `policy=` and the version of the policy frame this page reads, which
    /// is what the proxy holds a socket to before it dials.
    fn marker() -> String {
        format!("policy={}", remo_tls::VERSION)
    }

    #[test]
    fn the_marker_goes_after_the_query_the_page_built() {
        assert_eq!(
            with_policy_marker("ws://p:8081/ws?target=srv%3A3389"),
            format!("ws://p:8081/ws?target=srv%3A3389&{}", marker())
        );
        assert_eq!(
            with_policy_marker("wss://p/ws?log=debug&target=srv:3389"),
            format!("wss://p/ws?log=debug&target=srv:3389&{}", marker())
        );
    }

    #[test]
    fn a_url_without_a_query_gets_one_for_the_marker() {
        assert_eq!(
            with_policy_marker("ws://p:8081/ws"),
            format!("ws://p:8081/ws?{}", marker())
        );
        assert_eq!(
            with_policy_marker("ws://p:8081/ws?"),
            format!("ws://p:8081/ws?{}", marker())
        );
    }

    /// One marker whatever the URL already carried: a URL marked twice, or
    /// one naming another version, is spelled as this page's, so the proxy
    /// reads one value and it is this page's.
    #[test]
    fn the_marker_is_there_once_and_names_this_build() {
        let url = "ws://p/ws?target=srv%3A3389";
        let marked = with_policy_marker(url);
        assert_eq!(with_policy_marker(&marked), marked);
        assert_eq!(
            with_policy_marker("ws://p/ws?policy=0&target=srv%3A3389&policy"),
            format!("ws://p/ws?target=srv%3A3389&{}", marker())
        );
    }

    /// A redirect's socket is opened to `retarget`'s URL, through the same
    /// `WsTransport::connect` that adds the marker, so it is marked whether
    /// or not the URL it was made from was; and `retarget` keeps a marker it
    /// is given, as it keeps every parameter but the target.
    #[test]
    fn a_retargeted_url_carries_the_marker() {
        let url = "ws://p:8081/ws?target=srv%3A3389";
        let expected = format!("ws://p:8081/ws?target=other%3A3389&{}", marker());
        assert_eq!(
            with_policy_marker(&retarget(url, "other").unwrap()),
            expected
        );
        assert_eq!(
            retarget(&with_policy_marker(url), "other").as_deref(),
            Some(expected.as_str())
        );
    }
}
