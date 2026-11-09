//! The websocket Origin check (PRX-03).
//!
//! WebSockets are outside the same-origin policy: any page a victim visits
//! can open `wss://proxy/ws?target=…`, and the browser attaches whatever
//! authenticates the victim to the gateway in front of the relay (cookies
//! unless the gateway set `SameSite` *and* the browser enforces it, HTTP
//! auth, a client certificate, or nothing at all when the gateway trusts the
//! network position). The relay cannot see any of that, so it decides from
//! the `Origin` header, which the browser sets and script cannot forge.
//!
//! Default deny in the same sense as the target policy: with no
//! `--allowed-origin`, the `Origin`'s host must equal the request's `Host`.
//! A request with no `Origin` at all is refused too; the page always sends
//! one, so a request without it is not the page.
//!
//! What that rule proves is bounded, because `Host` is a request header the
//! client chooses as well: a matching pair says the page was loaded from
//! the same name the upgrade was addressed to, not that this proxy served
//! it. A page under another name pointed at the relay, or at a gateway that
//! forwards `Host` unchanged, sends a matching pair and is let through. It
//! still defeats the cookie and HTTP-auth vector, since those are scoped to
//! the name the browser used, but not a gateway that authorises by network
//! position alone; closing that needs a `Host` allowlist. What
//! `--trusted-proxy` adds (PRX-12) is the client's address for the log,
//! not a stronger check here.
//!
//! The second bound is the scheme, which `Host` does not carry (see
//! `matches_host`). On the plain listener the default rule does not compare
//! it; on the proxy's own HTTPS listener it requires `https`, since there
//! the proxy is the TLS terminator and every page it serves is https
//! (SEC-004, audit 2026-10-22). `--allowed-origin` compares it on either.
//! Both bounds are recorded as PRX-03's residuals in
//! `docs/audit/inventory.md`.

use crate::policy::{quoted, split_host_port};
use std::fmt;

/// A serialized origin, `scheme://host[:port]` (RFC 6454 6.1), which is all
/// the `Origin` header carries: no path, no query, no userinfo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    scheme: String,
    /// Host without the brackets an IPv6 literal is written with.
    host: String,
    /// The explicit port, `None` when the origin used its scheme's default.
    port: Option<u16>,
}

impl Origin {
    /// Parse `scheme://host[:port]`, as the header sends it and as the
    /// operator types `--allowed-origin`. One trailing slash is accepted so
    /// an address copied from the browser's address bar works; a path,
    /// query, fragment or userinfo is a mistake worth refusing at startup
    /// rather than silently ignoring.
    ///
    /// Scheme and host are lowercased, so two spellings of one origin
    /// compare equal; the port is kept as written, and `None` means the
    /// origin used its scheme's default (see `effective_port`).
    ///
    /// # Errors
    ///
    /// The string says what was wrong, and reaches either clap (for
    /// `--allowed-origin`) or the log (for a header). Each shows the value
    /// in front of it, so the string names no more than the part at fault,
    /// cut as `quoted` cuts it. It is an error when
    /// there is no `://`, when the scheme is empty or holds a character
    /// RFC 3986 3.1 does not allow, when what follows carries a path,
    /// query, fragment or userinfo, when an IPv6 literal is unbracketed or
    /// its bracket is never closed, when the host is empty or spelled as no
    /// browser sends it (`serialised_host`), or when the port is not a
    /// number written as a browser writes one.
    pub fn parse(s: &str) -> Result<Origin, String> {
        let (scheme, rest) = s
            .split_once("://")
            .ok_or_else(|| "not scheme://host[:port]".to_owned())?;
        if scheme.is_empty()
            || !scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        {
            return Err(format!("{} is not a scheme", quoted(scheme)));
        }
        let authority = rest.strip_suffix('/').unwrap_or(rest);
        if authority.contains(['/', '?', '#', '@']) {
            return Err(format!(
                "{} is more than host[:port]: an origin has no path, query or userinfo",
                quoted(authority)
            ));
        }
        let (host, port) = split_host_port(authority)?;
        Ok(Origin {
            scheme: scheme.to_ascii_lowercase(),
            host: serialised_host(host)?,
            port,
        })
    }

    /// The port the origin speaks to: the explicit one, or the scheme's
    /// default. `None` for a scheme that has no default (`file://` and the
    /// like), which `matches_host` refuses outright; such an origin can
    /// still match an `--allowed-origin` that names the same scheme, since
    /// there the operator asked for it.
    fn effective_port(&self) -> Option<u16> {
        self.port.or(match self.scheme.as_str() {
            "http" | "ws" => Some(80),
            "https" | "wss" => Some(443),
            _ => None,
        })
    }

    /// Whether this origin is the same authority the request was addressed
    /// to. A `Host` without a port names the listener's scheme default, and
    /// an origin without a port was loaded from its own scheme default, so
    /// the two agree exactly when both leave the port out or both name the
    /// same one.
    ///
    /// Host and effective port are all that is compared here. Behind a
    /// TLS-terminating gateway -- the deployment this relay is written for
    /// -- the page's scheme is the gateway's and not the plain listener's,
    /// so comparing the listener's would refuse the real page. The
    /// gateway's scheme arrives as `X-Forwarded-Proto`, which this rule
    /// does not read. The consequence is concrete: with the gateway reached
    /// over https, `Origin: http://rdp.example` against `Host: rdp.example`
    /// is accepted, so a plaintext page on the same name is not kept out by
    /// this rule. `--allowed-origin` compares the scheme and is what pins
    /// it there. On the proxy's own HTTPS listener the scheme is known, and
    /// `OriginPolicy::check` requires `https` on top of this.
    fn matches_host(&self, host_header: &str) -> Result<bool, String> {
        let (host, port) = split_host_port(host_header)?;
        // A scheme with no default port names no port at all, so it cannot
        // be the listener the request was addressed to.
        let Some(effective_port) = self.effective_port() else {
            return Ok(false);
        };
        Ok(self.host.eq_ignore_ascii_case(host)
            && match port {
                Some(port) => effective_port == port,
                None => self.port.is_none(),
            })
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        write!(f, "{}://{host}", self.scheme)?;
        match self.port {
            Some(port) => write!(f, ":{port}"),
            None => Ok(()),
        }
    }
}

/// `host` as a browser serialises it into an `Origin` (RFC 6454 6.2, the
/// URL Standard's host serialiser), or an error for a spelling no browser
/// sends, which as an `--allowed-origin` would match nothing and fail closed
/// in silence (PX-20): a non-ASCII name (browsers send its punycode), or a
/// name the URL Standard reads as an IPv4 address, its last label numeric,
/// that is not the dotted quad it would be written as (`127.1`,
/// `0x7f.0.0.1`, `127.0.0.01`). An IPv6 literal is written in its canonical
/// form (RFC 5952), as a browser writes it.
fn serialised_host(host: &str) -> Result<String, String> {
    if !host.is_ascii() {
        return Err(format!(
            "{} is not ASCII: a browser sends a name's punycode (xn--)",
            quoted(host)
        ));
    }
    let host = host.to_ascii_lowercase();
    if let Ok(v6) = host.parse::<std::net::Ipv6Addr>() {
        return Ok(v6.to_string());
    }
    let last = host.rsplit('.').next().unwrap_or_default();
    let numeric =
        last.starts_with("0x") || (!last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()));
    if numeric
        && host
            .parse::<std::net::Ipv4Addr>()
            .map_or(true, |v4| v4.to_string() != host)
    {
        return Err(format!(
            "{} is an IPv4 address a browser writes as a dotted quad, a.b.c.d",
            quoted(&host)
        ));
    }
    Ok(host)
}

/// Which browser origins may open `/ws`. Empty means only the proxy's own
/// `Host`, which is the deployment model's default (one page, served here).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OriginPolicy {
    allowed: Vec<Origin>,
    /// The proxy terminates the browser's TLS itself (`--tls-cert`), so the
    /// default rule requires an `https` Origin (SEC-004).
    https_listener: bool,
}

impl OriginPolicy {
    /// Build the policy from the `--allowed-origin` values, or from an
    /// empty vector for the default rule: the `Origin`'s host and port
    /// must equal the request's own `Host`.
    ///
    /// Empty is not "allow anything" here, unlike the target policy's
    /// empty, which is "allow nothing". The two defaults differ because
    /// the relay can derive a sane origin rule from the request itself and
    /// cannot derive a target from anything. One entry is enough to
    /// replace the default rule entirely, so an operator adding an origin
    /// for a second page must name the first one too.
    pub fn new(allowed: Vec<Origin>) -> Self {
        OriginPolicy {
            allowed,
            https_listener: false,
        }
    }

    /// The same policy for the proxy's own HTTPS listener, where the
    /// default rule also requires an `https` Origin: every page this
    /// listener serves is https, so a plaintext page on the same name is
    /// someone else's (SEC-004, audit 2026-10-22). `--allowed-origin`
    /// entries are the operator's and stay as given.
    #[must_use]
    pub fn on_https_listener(self) -> Self {
        OriginPolicy {
            https_listener: true,
            ..self
        }
    }

    /// Whether the default rule requires an `https` Origin, which the
    /// binary says in its startup line.
    pub fn requires_https(&self) -> bool {
        self.https_listener
    }

    /// The `--allowed-origin` entries, empty when the default `Host` rule
    /// is in force; the binary prints them in the startup line so the
    /// operator can see which rule is running.
    pub fn allowed(&self) -> &[Origin] {
        &self.allowed
    }

    /// The decision for one upgrade request, from its `Origin` and `Host`
    /// headers. The error text names what was refused and goes to the log,
    /// each header quoted once and cut (`quoted`), so a header of any size
    /// makes a line of under 2 KB (R3-04); the browser only gets the
    /// status.
    ///
    /// Both arguments are `None` when the header is absent *or* when its
    /// bytes are not visible ASCII, which the caller collapses on purpose:
    /// neither is something the page sends.
    ///
    /// # Errors
    ///
    /// Refused when there is no `Origin` at all; when the `Origin` does
    /// not parse; when `--allowed-origin` was given and none of its
    /// entries matches on scheme, host and effective port together; and,
    /// under the default rule, when there is no `Host` header, when the
    /// `Host` does not parse, when it is not the authority the `Origin`
    /// names, or, on the HTTPS listener, when the `Origin` is not `https`.
    /// On the plain listener the default rule does not compare the scheme
    /// -- see `matches_host` for why, and for what that leaves open.
    pub fn check(&self, origin: Option<&str>, host: Option<&str>) -> Result<(), String> {
        let text = origin.ok_or("the request has no Origin header")?;
        let origin = quoted(text);
        let parsed =
            Origin::parse(text).map_err(|why| format!("Origin {origin} is unusable: {why}"))?;
        if !self.allowed.is_empty() {
            // Compared on the effective port, so `--allowed-origin
            // https://rdp.example` matches the header the browser sends for
            // a page on port 443 whether or not it spells the port out.
            return if self.allowed.iter().any(|allowed| {
                allowed.scheme == parsed.scheme
                    && allowed.host == parsed.host
                    && allowed.effective_port() == parsed.effective_port()
            }) {
                Ok(())
            } else {
                Err(format!("Origin {origin} is not an --allowed-origin"))
            };
        }
        let host = host.ok_or_else(|| {
            format!("Origin {origin} cannot be checked: the request has no Host header")
        })?;
        match parsed.matches_host(host) {
            Ok(true) if self.https_listener && parsed.scheme != "https" => Err(format!(
                "Origin {origin} is not https, which every page of this listener is"
            )),
            Ok(true) => Ok(()),
            Ok(false) => Err(format!(
                "Origin {origin} is not the Host {} the request was sent to",
                quoted(host)
            )),
            // `split_host_port`'s reason quotes the Host already.
            Err(why) => Err(format!("Host is unusable: {why}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(s: &str) -> Origin {
        Origin::parse(s).unwrap()
    }

    fn policy(allowed: &[&str]) -> OriginPolicy {
        OriginPolicy::new(allowed.iter().map(|o| origin(o)).collect())
    }

    // ------------------------------------------------------------- parsing

    #[test]
    fn an_origin_is_scheme_host_and_optional_port() {
        assert_eq!(
            origin("https://rdp.example"),
            Origin {
                scheme: "https".to_owned(),
                host: "rdp.example".to_owned(),
                port: None,
            }
        );
        assert_eq!(origin("http://rdp.example:8081").port, Some(8081));
        assert_eq!(origin("http://[::1]:8081").host, "::1");
        assert_eq!(origin("http://[::1]").port, None);
    }

    #[test]
    fn scheme_and_host_are_compared_without_case() {
        assert_eq!(origin("HTTPS://RDP.Example"), origin("https://rdp.example"));
    }

    #[test]
    fn one_trailing_slash_is_accepted_but_a_path_is_not() {
        assert_eq!(
            origin("https://rdp.example/"),
            origin("https://rdp.example")
        );
        for bad in [
            "https://rdp.example/page",
            "https://user@rdp.example",
            "https://rdp.example?q=1",
            "https://rdp.example#f",
        ] {
            assert!(Origin::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_malformed_origin_is_an_error_not_a_match() {
        for bad in [
            "null",
            "rdp.example",
            "://rdp.example",
            "https://",
            "https://rdp.example:port",
            "https://[::1:8081",
            "https://[::1]x",
            // An IPv6 literal belongs in brackets; without them the last
            // colon is not a port separator, so guessing one would put the
            // operator on an allowlist entry no Host can ever equal.
            "http://::1",
            // A colon with no digits after it is a typo, not "no port".
            "http://rdp.example:",
        ] {
            assert!(Origin::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_origin_no_browser_would_send_is_an_error() {
        // PX-20 (inventory 2026-10-17): a browser serialises the origin
        // (RFC 6454 6.2, the URL Standard's host serialisation): punycode,
        // a compressed IPv6 literal, a dotted-quad IPv4 address and a port of
        // digits alone. Taken as written, these never matched a header and
        // failed closed in silence.
        for bad in [
            "http://bücher.example",
            "http://127.1:8081",
            "http://0x7f.0.0.1",
            "http://127.0.0.01",
            "http://x:+80",
            "HTTP://X:0080",
        ] {
            assert!(Origin::parse(bad).is_err(), "{bad}");
        }
        // An IPv6 literal is compared as the address, written as a browser
        // writes it.
        assert_eq!(origin("http://[0:0::1]:8081"), origin("http://[::1]:8081"));
        assert_eq!(
            origin("http://[0:0::1]:8081").to_string(),
            "http://[::1]:8081"
        );
        assert_eq!(origin("http://[FD00::A]").to_string(), "http://[fd00::a]");
    }

    #[test]
    fn an_origin_prints_the_way_it_was_given() {
        for s in [
            "https://rdp.example",
            "http://rdp.example:8081",
            "http://[::1]:8081",
        ] {
            assert_eq!(origin(s).to_string(), s);
        }
    }

    // ------------------------------------------- default: the request's Host

    #[test]
    fn with_no_flag_the_origin_must_be_the_requests_own_host() {
        let policy = OriginPolicy::default();
        assert!(policy
            .check(Some("http://rdp.example"), Some("rdp.example"))
            .is_ok());
        assert!(policy
            .check(Some("https://rdp.example:8443"), Some("rdp.example:8443"))
            .is_ok());
        // Same host, different port: a different origin to the browser too.
        assert!(policy
            .check(Some("http://rdp.example:9000"), Some("rdp.example:8081"))
            .is_err());
        assert!(policy
            .check(Some("https://attacker.example"), Some("rdp.example"))
            .is_err());
        // A prefix or suffix of the host is a different host.
        assert!(policy
            .check(
                Some("https://rdp.example.attacker.example"),
                Some("rdp.example")
            )
            .is_err());
    }

    #[test]
    fn a_default_port_on_one_side_only_still_matches() {
        let policy = OriginPolicy::default();
        assert!(policy
            .check(Some("http://rdp.example"), Some("rdp.example:80"))
            .is_ok());
        assert!(policy
            .check(Some("https://rdp.example"), Some("rdp.example:443"))
            .is_ok());
    }

    #[test]
    fn the_default_rule_does_not_compare_the_scheme() {
        // Characterization, not a wish: `Host` carries no scheme, so on the
        // plain listener both of these pass even when the browser reached
        // the gateway over only one of them. It is a real gap -- a
        // plaintext page on the same name is inside the rule -- and
        // `--allowed-origin` is what closes it there, since that path does
        // compare the scheme. The HTTPS listener closes it itself (below).
        let host_rule = OriginPolicy::default();
        assert!(host_rule
            .check(Some("http://rdp.example"), Some("rdp.example"))
            .is_ok());
        assert!(host_rule
            .check(Some("https://rdp.example"), Some("rdp.example"))
            .is_ok());
        assert!(policy(&["https://rdp.example"])
            .check(Some("http://rdp.example"), Some("rdp.example"))
            .is_err());
    }

    #[test]
    fn on_the_https_listener_the_default_rule_requires_https() {
        // SEC-004 (audit 2026-10-22): with --tls-cert the proxy is the TLS
        // terminator, so every page it serves is https and a plaintext page
        // on the same name is someone else's.
        let https = OriginPolicy::default().on_https_listener();
        assert!(https
            .check(Some("https://rdp.example"), Some("rdp.example"))
            .is_ok());
        assert!(https
            .check(Some("https://rdp.example:9000"), Some("rdp.example:9000"))
            .is_ok());
        for plaintext in [
            ("http://rdp.example", "rdp.example"),
            ("http://rdp.example:9000", "rdp.example:9000"),
        ] {
            let why = https
                .check(Some(plaintext.0), Some(plaintext.1))
                .unwrap_err();
            assert!(why.contains("https"), "{why}");
        }
        // The host rule still holds on top of the scheme.
        assert!(https
            .check(Some("https://attacker.example"), Some("rdp.example"))
            .is_err());
    }

    #[test]
    fn on_the_https_listener_a_configured_origin_is_taken_as_given() {
        // --allowed-origin is the operator's own list, scheme included.
        let configured = policy(&["http://console.example"]).on_https_listener();
        assert!(configured
            .check(Some("http://console.example"), None)
            .is_ok());
    }

    /// The text a request can carry in a header: visible ASCII and tab,
    /// what `HeaderValue::to_str` lets through to the check.
    const HEADER_TEXT: &str = "[\\t\\x20-\\x7e]";

    /// R3-04 (docs/audit/2026-11-06-release-review/): hyper takes a request
    /// head of up to 417,792 bytes, and an `Origin` of 400,000 `"` went into
    /// the refusal whole, `Debug`-escaped and quoted twice, a 1.6 MB line in
    /// the log for a 400 KB request that needed no session slot.
    #[test]
    fn a_long_origin_or_host_is_quoted_cut() {
        let long = "\"".repeat(100_000);
        let why = OriginPolicy::default()
            .check(Some(&long), Some("rdp.example"))
            .unwrap_err();
        assert!(why.len() < 1_000, "{} bytes", why.len());
        assert!(why.contains("(the first 300 of 100000 bytes)"), "{why}");
        let why = OriginPolicy::default()
            .check(Some("http://rdp.example"), Some(&long))
            .unwrap_err();
        assert!(why.len() < 1_000, "{} bytes", why.len());
        // Every refusal, whichever part of the request the long text is in:
        // a line quotes at most three texts, each cut and then escaped.
        let digits = "9".repeat(100_000);
        let name = "a".repeat(100_000);
        let cases = [
            (format!("{long}://rdp.example"), "rdp.example".to_owned()),
            (format!("http://{name}/page"), "rdp.example".to_owned()),
            (
                format!("http://rdp.example:{digits}"),
                "rdp.example".to_owned(),
            ),
            (format!("http://[::1{long}"), "rdp.example".to_owned()),
            (format!("http://{name}"), "rdp.example".to_owned()),
            (
                "http://rdp.example".to_owned(),
                format!("rdp.example:{long}"),
            ),
            ("http://rdp.example".to_owned(), format!("[::1]{long}")),
            ("http://rdp.example".to_owned(), name),
        ];
        for (origin, host) in &cases {
            for policy in [
                OriginPolicy::default(),
                OriginPolicy::default().on_https_listener(),
                policy(&["https://console.example"]),
            ] {
                if let Err(why) = policy.check(Some(origin), Some(host)) {
                    assert!(why.len() < 2_048, "{} bytes: {why}", why.len());
                }
            }
        }
    }

    proptest::proptest! {
        /// Whatever a request's headers hold, the check answers without a
        /// panic, and a refusal is a line of bounded length.
        #[test]
        fn a_refusal_is_bounded_whatever_the_headers_hold(
            origin in proptest::string::string_regex(&format!("{HEADER_TEXT}{{0,2000}}")).unwrap(),
            host in proptest::string::string_regex(&format!("{HEADER_TEXT}{{0,2000}}")).unwrap(),
        ) {
            for policy in [
                OriginPolicy::default(),
                OriginPolicy::default().on_https_listener(),
                policy(&["https://console.example"]),
            ] {
                if let Err(why) = policy.check(Some(&origin), Some(&host)) {
                    proptest::prop_assert!(why.len() < 2_048, "{} bytes: {}", why.len(), why);
                }
            }
        }
    }

    #[test]
    fn a_missing_or_unusable_origin_is_refused() {
        let policy = OriginPolicy::default();
        assert!(policy.check(None, Some("rdp.example")).is_err());
        // file:// pages and sandboxed frames send this literal.
        assert!(policy.check(Some("null"), Some("rdp.example")).is_err());
        // Nothing to compare against: refuse rather than guess.
        assert!(policy.check(Some("http://rdp.example"), None).is_err());
        // A scheme with no default port cannot name the port the listener
        // was reached on, so it cannot be the name the request was sent to.
        assert!(policy
            .check(Some("file://rdp.example"), Some("rdp.example"))
            .is_err());
        assert!(policy
            .check(Some("foo://rdp.example"), Some("rdp.example:8081"))
            .is_err());
        // A Host the parser cannot read decides nothing either; the log
        // line says it was the Host that was unusable, not the Origin.
        let why = policy
            .check(Some("http://rdp.example"), Some("rdp.example:port"))
            .unwrap_err();
        assert!(why.starts_with("Host"), "{why}");
    }

    // --------------------------------------------------- --allowed-origin

    #[test]
    fn a_configured_origin_replaces_the_host_rule() {
        let policy = policy(&["https://console.example"]);
        assert!(policy
            .check(Some("https://console.example"), Some("rdp.example"))
            .is_ok());
        // The proxy's own Host is no longer implied once the flag is given.
        assert!(policy
            .check(Some("http://rdp.example"), Some("rdp.example"))
            .is_err());
    }

    #[test]
    fn a_configured_origin_matches_on_every_part_not_one() {
        // cargo-mutants (2026-10-30): the scheme's `&&` read as `||` lived,
        // since the tests varied the host and the scheme together. One part
        // alike is no match: another host under the same scheme and port,
        // another scheme on the same host and port, another port.
        let policy = policy(&["https://rdp.example", "http://localhost:8081"]);
        assert!(policy.check(Some("https://rdp.example"), None).is_ok());
        assert!(policy.check(Some("http://localhost:8081"), None).is_ok());
        for stranger in [
            "https://other.example",
            "https://rdp.example.evil",
            "http://rdp.example:443",
            "https://rdp.example:8443",
            "https://localhost:8081",
            "http://localhost:8082",
        ] {
            assert!(policy.check(Some(stranger), None).is_err(), "{stranger}");
        }
    }

    #[test]
    fn every_configured_origin_is_allowed_and_the_scheme_counts() {
        let policy = policy(&["https://console.example", "http://localhost:8081"]);
        assert!(policy.check(Some("https://console.example"), None).is_ok());
        assert!(policy.check(Some("http://localhost:8081"), None).is_ok());
        // http:// is not the https:// origin that was allowed.
        assert!(policy.check(Some("http://console.example"), None).is_err());
    }

    #[test]
    fn a_configured_origin_matches_with_or_without_its_default_port() {
        assert!(policy(&["https://console.example"])
            .check(Some("https://console.example:443"), None)
            .is_ok());
        assert!(policy(&["https://console.example:443"])
            .check(Some("https://console.example"), None)
            .is_ok());
    }
}
