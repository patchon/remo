//! The target allowlist (PRX-02).
//!
//! The relay connects wherever `?target=` says, so without a policy anyone
//! who gets past the auth gateway can reach every TCP port the proxy host
//! can, loopback and the internal network included, and write the first
//! websocket frame into it. The policy is default deny: with no `--allow`
//! or `--allow-cidr` every target is refused.
//!
//! The check runs *after* DNS resolution and covers every address the name
//! has. A string match on the name alone is beaten by a record that changes
//! between check and connect, and by a name whose second address is
//! `127.0.0.1`; `connect_target` therefore connects to the checked
//! `SocketAddr` and never hands the name to the resolver again.

use crate::steps::DialSteps;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Instant;

/// One `--allow` or `--allow-cidr` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    /// `--allow name[:port]`: the browser must ask for this name, and every
    /// address it resolves to must be a public one. Loopback, private,
    /// link-local and the other ranges in `SPECIAL` are reachable only
    /// through an explicit `--allow-cidr`, so a name the operator trusts
    /// cannot be pointed at the proxy host itself.
    Name {
        /// The name as the browser must spell it in `?target=`, lowercased
        /// at parse time; the comparison is ASCII case-insensitive, as DNS
        /// is, so the case here only shows in the log and in `Display`.
        name: String,
        /// The one port the rule covers, or `None` for any port. A rule
        /// without a port lets the browser reach every port on the name,
        /// which for a host running more than RDP is more than was meant.
        port: Option<u16>,
    },
    /// `--allow-cidr net/len[:port]`, or `--allow ip[:port]` as a full-length
    /// prefix: any target whose every resolved address lies in the network.
    Net {
        /// The network the rule covers. A [`Cidr`] is the only way to say
        /// one here, and it carries its own invariant, so no rule -- parsed
        /// or written out by hand -- can name a prefix the family has no
        /// bits for.
        net: Cidr,
        /// The one port the rule covers, or `None` for any port on every
        /// address in the network. `None` on a wide network is how a relay
        /// ends up able to reach every service the operator runs.
        port: Option<u16>,
    },
}

/// A network: one `--trusted-proxy` entry, or the address half of an
/// `--allow` / `--allow-cidr` rule.
///
/// The prefix is never longer than the family has bits and the host bits
/// outside it are always zero, because [`Cidr::new`] checks both and is the
/// only way to build one. That is what lets `contains` shift by
/// `32 - prefix` without asking whether it can: a `/200` has no mask to
/// compute, and a value that cannot be built cannot be passed.
///
/// An IPv4-mapped IPv6 network (`::ffff:a.b.c.d/len`) is stored as the IPv4
/// network it names, `a.b.c.d/(len - 96)`, so a rule and a resolved address
/// that spell the same host differently still compare equal. Its prefix is
/// read in IPv6 terms, as RFC 4291 2.5.5.2 lays the address out, and must
/// be at least 96: a shorter one reaches past the mapped range (PX-6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cidr {
    network: IpAddr,
    prefix: u8,
}

impl Cidr {
    /// The network `network/prefix`, checked.
    ///
    /// # Errors
    ///
    /// A message for clap to print, without the operator's text in front of
    /// it: `prefix` longer than the family has bits, an IPv4-mapped network
    /// with a prefix under 96, or bits set outside it, in which case the
    /// message gives the network address that was meant.
    pub fn new(network: IpAddr, prefix: u8) -> Result<Self, String> {
        let max = bits(network);
        if prefix > max {
            return Err(format!("prefix length must be 0-{max}"));
        }
        let (network, prefix) = match canonical(network) {
            IpAddr::V4(v4) if network.is_ipv6() => match prefix.checked_sub(96) {
                Some(prefix) => (IpAddr::V4(v4), prefix),
                None => {
                    return Err("an IPv4-mapped network needs a prefix length of 96-128".to_owned())
                }
            },
            _ => (network, prefix),
        };
        let masked = masked(network, prefix);
        if masked != network {
            return Err(format!(
                "host bits set; the network address is {masked}/{prefix}"
            ));
        }
        Ok(Cidr { network, prefix })
    }

    /// Parse `ip` (a single address, as a full-length prefix) or `net/len`,
    /// the `--trusted-proxy` form. Host bits must be zero so a typo like
    /// `10.0.0.5/8` is caught instead of silently trusting the whole
    /// network.
    ///
    /// Every address `--trusted-proxy` names may write the log's idea of who
    /// the client is, so the entry should be the gateway and not the network
    /// the gateway sits on.
    ///
    /// # Errors
    ///
    /// The string names the input and what was wrong with it, for clap to
    /// print: the part before `/` is not an IP address, or whatever
    /// [`Cidr::new`] refused.
    pub fn parse(s: &str) -> Result<Self, String> {
        let (net, len) = match s.split_once('/') {
            Some((net, len)) => (net, Some(len)),
            None => (s, None),
        };
        let network: IpAddr = net
            .parse()
            .map_err(|_| format!("{s:?}: {net:?} is not an IP address"))?;
        let max = bits(network);
        let prefix = match len {
            None => max,
            Some(len) => digits(len)
                .and_then(|l| l.parse::<u8>().ok())
                .ok_or_else(|| format!("{s:?}: prefix length must be 0-{max}"))?,
        };
        Cidr::new(network, prefix).map_err(|why| format!("{s:?}: {why}"))
    }

    /// Whether `ip` is one of the addresses this network names. Families
    /// never match each other; an IPv4-mapped address is read as the IPv4
    /// address it carries.
    pub fn contains(&self, ip: IpAddr) -> bool {
        net_contains(self.network, self.prefix, canonical(ip))
    }

    /// The network address, host bits zero.
    pub fn network(&self) -> IpAddr {
        self.network
    }
}

impl fmt::Display for Cidr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.network, self.prefix)
    }
}

/// Why a target was refused or could not be reached.
#[derive(Debug)]
pub enum TargetError {
    /// Refused by the policy. The text names the address and the rule that
    /// was missing; it goes to the log, never to the browser, which gets a
    /// fixed reason so the relay is not a scanner for the internal network.
    Denied(String),
    /// Not a `host:port` this can work with, so nothing was resolved and
    /// nothing dialled. Its own variant rather than an `Io` of
    /// `InvalidInput` because that difference decides what the browser is
    /// told: a request the relay could not read is the browser's mistake,
    /// while everything below is the target's (PRX-18).
    Malformed(String),
    /// A resolver failure or the connect itself.
    Io(std::io::Error),
}

impl fmt::Display for TargetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TargetError::Denied(why) => write!(f, "target not allowed: {why}"),
            TargetError::Malformed(why) => write!(f, "malformed target: {why}"),
            TargetError::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for TargetError {}

impl From<std::io::Error> for TargetError {
    fn from(e: std::io::Error) -> Self {
        TargetError::Io(e)
    }
}

/// Which targets the relay may connect to. Empty means deny everything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TargetPolicy {
    rules: Vec<Rule>,
}

impl TargetPolicy {
    /// Build a policy out of the rules `--allow` and `--allow-cidr`
    /// produced, in the order they were given. The order does not change
    /// the decision -- a target is allowed when any rule covers every
    /// address it resolved to -- but it is the order the startup line
    /// prints, so keeping it lets an operator read back what was asked for.
    ///
    /// An empty `rules` denies every target; that is the default the relay
    /// starts with, not an oversight to paper over. See `empty_warning`.
    pub fn new(rules: Vec<Rule>) -> Self {
        TargetPolicy { rules }
    }

    /// The rules this policy was built from, for the startup line that
    /// tells the operator what the relay will let a browser reach. The
    /// decision itself is `check` and `resolve`; reimplementing it from
    /// these is how a caller ends up with a rule that matches on the name
    /// alone, which is the check this module exists to avoid.
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// The startup warning for a policy with no rules: the page still
    /// serves, but every session will be refused, and the operator should
    /// learn that from the log rather than from a browser that never
    /// connects.
    pub fn empty_warning(&self) -> Option<String> {
        self.rules.is_empty().then(|| {
            "no --allow or --allow-cidr given: every websocket target will be refused".to_owned()
        })
    }

    /// Whether a `Name` rule covers the requested host and port. Names are
    /// compared case-insensitively, as DNS does.
    fn name_allowed(&self, host: &str, port: u16) -> bool {
        self.rules.iter().any(|rule| match rule {
            Rule::Name { name, port: p } => {
                name.eq_ignore_ascii_case(host) && p.is_none_or(|p| p == port)
            }
            Rule::Net { .. } => false,
        })
    }

    /// Whether any `Net` rule could cover an address on `port`; when none
    /// can and no name matches, the target is refused without a DNS query.
    fn net_rule_for_port(&self, port: u16) -> bool {
        self.rules.iter().any(|rule| match rule {
            Rule::Net { port: p, .. } => p.is_none_or(|p| p == port),
            Rule::Name { .. } => false,
        })
    }

    fn net_allowed(&self, ip: IpAddr, port: u16) -> bool {
        self.rules.iter().any(|rule| match rule {
            Rule::Net { net, port: p } => p.is_none_or(|p| p == port) && net.contains(ip),
            Rule::Name { .. } => false,
        })
    }

    /// The decision for `host:port` once it has resolved to `addrs`. Every
    /// address must be allowed: a name that maps to one public and one
    /// internal address is refused as a whole, because the OS picks which
    /// one the connect uses. IPv4-mapped IPv6 addresses are checked as the
    /// IPv4 address they carry.
    ///
    /// # Errors
    ///
    /// `Err` is the refusal, and its text is for the log only: it names
    /// the address that decided it, which is exactly what the browser must
    /// not learn (PRX-02), and the host as `quoted` writes it, since it is
    /// the browser's text (BT-P11). An empty `addrs` is refused as "resolved to no
    /// address"; otherwise the first address no rule covers is named, and
    /// the text says whether a `Name` rule matched and the address was a
    /// special-range one (only `--allow-cidr` reaches those) or whether no
    /// rule matched at all.
    pub fn check(&self, host: &str, port: u16, addrs: &[IpAddr]) -> Result<(), String> {
        if addrs.is_empty() {
            return Err(format!("{} resolved to no address", quoted(host)));
        }
        let by_name = self.name_allowed(host, port);
        for ip in addrs.iter().map(|ip| canonical(*ip)) {
            if self.net_allowed(ip, port) {
                continue;
            }
            if by_name && !is_special(ip) {
                continue;
            }
            let host = quoted(host);
            return Err(if by_name {
                format!(
                    "{host} resolves to {ip}, a non-public address that only --allow-cidr can allow"
                )
            } else {
                format!("{host} resolves to {ip}, which no --allow or --allow-cidr rule covers")
            });
        }
        Ok(())
    }

    /// Resolve `target` (`host:port`, IPv6 literals in brackets) and return
    /// its addresses only if the policy allows all of them; the caller
    /// connects to these and nothing else.
    ///
    /// The port is required: a rule for `name` with no port covers any
    /// port, but the browser still has to say which one it wants.
    ///
    /// # Errors
    ///
    /// `Malformed` when `target` is not `host:port` (`split_host_port`'s
    /// reason) or carries no port; nothing was resolved and nothing
    /// dialled, which is the difference the caller turns into a different
    /// close code (PRX-18). `Denied` when no rule can cover the host and
    /// port -- returned *before* the DNS query, so a refused target does
    /// not tell the resolver's operator which names are being tried -- or
    /// when the name resolved to an address the policy does not allow.
    /// `Io` when the resolver failed for a name an `--allow` rule names.
    ///
    /// A `Net` rule covering the port lets any name be resolved, since a
    /// name may resolve into its network: with `--allow-cidr`, or an
    /// `--allow` of an address, the browser can make the proxy query any
    /// name it likes. What it cannot learn is whether a name exists: one no
    /// `--allow` names that fails to resolve is `Denied` as one resolving
    /// outside the rules is, not `Io`, which the browser would be told apart
    /// as "target unavailable" (PX-3, inventory 2026-10-17). Nor what such a
    /// name resolves to: the steps say it only once every address is allowed
    /// (`resolve_with_steps`), and `shown_refusal` is what a browser may see
    /// of its refusal (R3-05).
    pub async fn resolve(&self, target: &str) -> Result<Vec<SocketAddr>, TargetError> {
        self.resolve_with_steps(target, &mut DialSteps::silent())
            .await
    }

    /// `resolve`, reporting the lookup to `steps` as it goes: `resolving`
    /// when a name is about to be looked up, and what it resolved to and in
    /// how long once it has, for a name an `--allow` rule names, and for any
    /// other name only once every address it resolved to is allowed. An
    /// address is not looked up and reports nothing, and neither does a
    /// target refused before the resolver is asked; why a target was refused
    /// is the caller's to report, from the error (`shown_refusal`).
    ///
    /// # Errors
    ///
    /// As `resolve`.
    pub async fn resolve_with_steps(
        &self,
        target: &str,
        steps: &mut DialSteps,
    ) -> Result<Vec<SocketAddr>, TargetError> {
        let (host, port) = split_host_port(target).map_err(invalid_input)?;
        let port =
            port.ok_or_else(|| invalid_input(format!("{}: missing port", quoted(target))))?;
        if !self.name_allowed(host, port) && !self.net_rule_for_port(port) {
            // Nothing could allow it, so do not even ask the resolver: the
            // query would tell the DNS operator which names are being tried.
            // Quoted (`quoted`): the host is the browser's text, not yet
            // resolved, and the reason goes into the log (BT-P11).
            return Err(TargetError::Denied(format!(
                "{} matches no --allow or --allow-cidr rule",
                quoted(target)
            )));
        }
        let by_name = self.name_allowed(host, port);
        // An address goes through `lookup_host` too, which parses it and
        // asks no resolver, so there is no resolve to report for it. The
        // host is quoted (`quoted`), as every log line has it: it is the
        // browser's text (BT-P11).
        let name = host.parse::<IpAddr>().is_err();
        if name {
            steps.say(|| format!("resolving {}", quoted(host)));
        }
        let started = Instant::now();
        let addrs: Vec<SocketAddr> = match tokio::net::lookup_host((host, port)).await {
            Ok(addrs) => addrs.collect(),
            Err(e) if by_name => return Err(TargetError::Io(e)),
            Err(e) => {
                return Err(TargetError::Denied(format!(
                    "{} did not resolve ({e}), and no --allow or --allow-cidr rule covers a name that does not",
                    quoted(host)
                )))
            }
        };
        let took = started.elapsed();
        let ips: Vec<IpAddr> = addrs.iter().map(SocketAddr::ip).collect();
        let checked = self.check(host, port, &ips);
        // What a name resolved to is the operator's to explain for a name
        // an --allow rule names, before the check, which may refuse one of
        // its addresses. Any other name was resolved only because a rule of
        // addresses covers the port, and saying its addresses before they
        // passed made the relay a resolver of every name for whoever can
        // open a session (R3-05, docs/audit/2026-11-06-release-review/).
        if name && (by_name || checked.is_ok()) {
            steps.say(|| {
                let ips: Vec<String> = ips.iter().map(IpAddr::to_string).collect();
                format!(
                    "{} resolved to {} in {} ms",
                    quoted(host),
                    ips.join(", "),
                    took.as_millis()
                )
            });
        }
        checked.map_err(TargetError::Denied)?;
        Ok(addrs)
    }

    /// What a browser may be told of `why`, this policy's refusal of
    /// `target` (`TargetError::Denied`), when the operator sends it the
    /// dial's steps (--show-dial-steps): the reason as the journal has it
    /// for an address, which the browser wrote itself, and for a name an
    /// `--allow` rule names for its port, whose addresses the operator chose
    /// to explain; for any other name, that it matches no rule, and nothing
    /// of what it resolved to, worded alike whether it resolved outside the
    /// rules, did not resolve at all, or was refused before the resolver
    /// was asked. Sent the journal's reason, the browser learned the
    /// addresses of any name the proxy's resolver answers, and which names
    /// exist (R3-05, docs/audit/2026-11-06-release-review/).
    pub fn shown_refusal(&self, target: &str, why: &str) -> String {
        let explained = split_host_port(target).is_ok_and(|(host, port)| {
            host.parse::<IpAddr>().is_ok() || port.is_some_and(|port| self.name_allowed(host, port))
        });
        if explained {
            why.to_owned()
        } else {
            format!("{} matches no --allow or --allow-cidr rule", quoted(target))
        }
    }
}

fn invalid_input(msg: String) -> TargetError {
    TargetError::Malformed(msg)
}

impl Rule {
    /// Parse an `--allow` value: `name`, `name:port`, `ip`, `ip:port`,
    /// `[v6]` or `[v6]:port`; an IPv6 literal without brackets is refused,
    /// since its port would read as part of it. A network belongs in
    /// `--allow-cidr`.
    ///
    /// An IP literal becomes a `Net` rule with a full-length prefix rather
    /// than a `Name` one, so it is matched as an address and not as a
    /// string: a name that happens to resolve to it is not thereby allowed.
    ///
    /// # Errors
    ///
    /// The string names the input and what was wrong with it, for clap to
    /// print: brackets around something that is not an IPv6 literal, a `/`
    /// (a network needs `--allow-cidr`, which checks the prefix), a
    /// character that cannot be in a host name, an unterminated `[`, an
    /// empty host, or a port outside 1-65535.
    pub fn parse_host(s: &str) -> Result<Rule, String> {
        let (host, port) = split_host_port(s)?;
        if let Ok(ip) = host.parse::<IpAddr>() {
            // Unbracketed, a port cannot be told from the address's last
            // group: `fd00::1:3389` is an address of its own, and taking it
            // would open that address on every port instead (PX-5).
            if ip.is_ipv6() && !s.starts_with('[') {
                return Err(format!(
                    "{s:?}: an IPv6 address goes in brackets, [{host}] or [{host}]:3389"
                ));
            }
            let net = Cidr::new(ip, bits(ip)).map_err(|why| format!("{s:?}: {why}"))?;
            return Ok(Rule::Net { net, port });
        }
        if s.starts_with('[') {
            return Err(format!("{s:?}: brackets are for IPv6 literals"));
        }
        if host.contains('/') {
            return Err(format!("{s:?}: a network needs --allow-cidr"));
        }
        if !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
        {
            return Err(format!("{s:?}: not a host name"));
        }
        Ok(Rule::Name {
            name: host.to_ascii_lowercase(),
            port,
        })
    }

    /// Parse an `--allow-cidr` value: `net/len`, `net/len:port` for IPv4,
    /// `[net/len]:port` for IPv6. Host bits must be zero so a typo like
    /// `10.0.0.5/8` is caught instead of silently widened.
    ///
    /// # Errors
    ///
    /// The string names the input and what was wrong with it, for clap to
    /// print: no `/prefix`, a network part that is not an IP address, a
    /// prefix length over 32 (IPv4) or 128 (IPv6), host bits set outside
    /// the prefix (the message gives the network address that was meant),
    /// or a malformed `host:port` wrapper.
    pub fn parse_cidr(s: &str) -> Result<Rule, String> {
        let (cidr, port) = split_host_port(s)?;
        let (net, len) = cidr
            .split_once('/')
            .ok_or_else(|| format!("{s:?}: missing /prefix length"))?;
        let network: IpAddr = net
            .parse()
            .map_err(|_| format!("{s:?}: {net:?} is not an IP address"))?;
        let max = bits(network);
        let prefix: u8 = digits(len).and_then(|l| l.parse().ok()).ok_or_else(|| {
            format!(
                "{s:?}: prefix length must be 0-{max} \
                 (an IPv6 network with a port is written [fd00::/8]:3389)"
            )
        })?;
        let net = Cidr::new(network, prefix).map_err(|why| format!("{s:?}: {why}"))?;
        Ok(Rule::Net { net, port })
    }
}

impl Rule {
    /// The startup warning for a rule that names no port (BT-P6), or `None`
    /// for one that does. Such a rule reaches every port of what it names,
    /// and the relay reads nothing of a session but the first bytes each
    /// way, so it leaves reachable any service there that acts on what it
    /// is sent whatever it answers, since the browser's first message
    /// crosses before the target's answer is looked at (an inline Redis or
    /// memcached runs the lines after the `03 00`), and every service that
    /// speaks TPKT as RDP does, whose answers pass.
    pub fn any_port_warning(&self) -> Option<String> {
        let port = match self {
            Rule::Name { port, .. } | Rule::Net { port, .. } => port,
        };
        port.is_none().then(|| {
            format!(
                "allowlist rule {self} names no port, so it reaches every port there: the \
                 check of RDP's first bytes still lets through any service that acts on what \
                 it is sent, and every one that speaks TPKT, such as ISO-TSAP on 102 or H.323 \
                 on 1720; give it :3389"
            )
        })
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Rule::Name { name, port: None } => write!(f, "{name}"),
            Rule::Name {
                name,
                port: Some(p),
            } => write!(f, "{name}:{p}"),
            // An IPv6 network needs the brackets back, with a port or
            // without: the one form `parse_cidr` reads it in (D-4).
            Rule::Net { net, port: None } => match net.network() {
                IpAddr::V4(_) => write!(f, "{net}"),
                IpAddr::V6(_) => write!(f, "[{net}]"),
            },
            Rule::Net { net, port: Some(p) } => match net.network() {
                IpAddr::V4(_) => write!(f, "{net}:{p}"),
                IpAddr::V6(_) => write!(f, "[{net}]:{p}"),
            },
        }
    }
}

/// Split `host[:port]`: the host, an IPv6 literal in brackets (RFC 3986
/// 3.2.2), and a port of ASCII digits alone, 1 to 65535, with no leading
/// zero (PX-22: `u16::from_str` would take `+3389` and `03389`, spellings no
/// browser or operator means). Anything else is an error rather than a
/// guess: an unbracketed `fe80::1:3389` cannot be told from a bare address,
/// an empty port is a typo, and a guess would become an allowlist entry the
/// operator did not write, an `Origin` or `Host` that decides access, or the
/// name the server's certificate is verified against (PRX-09).
///
/// The one reader of the shape (ARCH-001, D-4): the relay's `?target=`,
/// `--allow`, `--allow-cidr`, `--allowed-origin` and the `Host` header all
/// come through here, and the page's `parseTarget` is held to the same
/// fixtures (`HOST_PORT_FIXTURES`, in the tests below and in
/// `static/store.test.mjs`).
pub(crate) fn split_host_port(s: &str) -> Result<(&str, Option<u16>), String> {
    let (host, port) = match s.strip_prefix('[') {
        Some(rest) => {
            let (host, after) = rest
                .split_once(']')
                .ok_or_else(|| format!("{} opens a bracket it never closes", quoted(s)))?;
            let port = match after {
                "" => None,
                rest => Some(rest.strip_prefix(':').ok_or_else(|| {
                    format!(
                        "{} has {} after the closing bracket",
                        quoted(s),
                        quoted(rest)
                    )
                })?),
            };
            (host, port)
        }
        None => match s.rsplit_once(':') {
            // Every colon but the last one is already part of the host, so
            // this is an IPv6 literal written without brackets; reading its
            // last group as a port would be a guess.
            Some((host, _)) if host.contains(':') => {
                return Err(format!(
                    "{} needs brackets around its IPv6 literal",
                    quoted(s)
                ));
            }
            Some((host, port)) => (host, Some(port)),
            None => (s, None),
        },
    };
    if host.is_empty() {
        return Err(format!("{} has no host", quoted(s)));
    }
    let port = port
        .map(|p| parse_port(p).map_err(|why| format!("{}: {why}", quoted(s))))
        .transpose()?;
    Ok((host, port))
}

/// A port of ASCII digits alone, 1 to 65535, with no leading zero.
fn parse_port(port: &str) -> Result<u16, String> {
    digits(port)
        .filter(|p| !(p.len() > 1 && p.starts_with('0')))
        .and_then(|p| p.parse::<u16>().ok())
        .filter(|&p| p != 0)
        .ok_or_else(|| format!("{} is not a port from 1 to 65535", quoted(port)))
}

/// The most bytes of one text from the browser that a line quotes. Every
/// `Origin`, `Host` and `?target=` a browser sends is shorter (a DNS name
/// is 253 bytes at most), so what is cut of those is only what no browser
/// sends. A request's path can be longer and is cut too, its whole length
/// still written: the access line names the request, it does not keep it
/// (R3-04 of docs/audit/2026-11-06-release-review/).
pub(crate) const QUOTED_MAX_BYTES: usize = 300;

/// `text`, which the browser wrote, as a line quotes it: as `Debug` writes
/// it, so a line break or a control character in it begins no line of its
/// own (BT-P11), and no more than [`QUOTED_MAX_BYTES`] of it, cut at a
/// character boundary with the text's whole length after the cut. Without
/// the cut an `Origin` of 400,000 `"` went into its refusal whole and
/// escaped, a line of 1.6 MB for a request no check had passed (R3-04,
/// docs/audit/2026-11-06-release-review/).
pub(crate) fn quoted(text: &str) -> Quoted<'_> {
    Quoted(text)
}

/// [`quoted`]'s text, written when the line is.
pub(crate) struct Quoted<'a>(&'a str);

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = self.0;
        // A character boundary no further than the text's end, so the
        // slice cannot panic.
        let end = text.floor_char_boundary(QUOTED_MAX_BYTES);
        let shown = &text[..end];
        if end == text.len() {
            write!(f, "{shown:?}")
        } else {
            write!(f, "{shown:?} (the first {end} of {} bytes)", text.len())
        }
    }
}

/// `s` if it is one or more ASCII digits and nothing else.
fn digits(s: &str) -> Option<&str> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then_some(s)
}

/// An IPv4-mapped IPv6 address (`::ffff:a.b.c.d`) as the IPv4 address it
/// names, so the special-range check and the CIDR rules see one form.
pub(crate) fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        IpAddr::V4(_) => ip,
    }
}

fn bits(ip: IpAddr) -> u8 {
    match ip {
        IpAddr::V4(_) => 32,
        IpAddr::V6(_) => 128,
    }
}

/// `ip` with everything below `prefix` cleared.
///
/// `Cidr` is the only thing that reaches this and it never passes a prefix
/// longer than the family has bits. The subtraction saturates anyway,
/// because the alternative is an overflow that panics in a debug build and
/// wraps in a release one -- and a wrapped shift count leaves the mask at
/// zero, which reads as "every address is in this network".
fn masked(ip: IpAddr, prefix: u8) -> IpAddr {
    match ip {
        IpAddr::V4(v4) => {
            let mask = u32::MAX
                .checked_shl(u32::from(32u8.saturating_sub(prefix)))
                .unwrap_or(0);
            IpAddr::V4(Ipv4Addr::from(u32::from(v4) & mask))
        }
        IpAddr::V6(v6) => {
            let mask = u128::MAX
                .checked_shl(u32::from(128u8.saturating_sub(prefix)))
                .unwrap_or(0);
            IpAddr::V6(Ipv6Addr::from(u128::from(v6) & mask))
        }
    }
}

/// Whether `ip` is inside `network/prefix`. Families never match each other;
/// mapped addresses are unwrapped by `canonical` before they get here.
fn net_contains(network: IpAddr, prefix: u8, ip: IpAddr) -> bool {
    match (network, ip) {
        (IpAddr::V4(_), IpAddr::V4(_)) | (IpAddr::V6(_), IpAddr::V6(_)) => {
            masked(ip, prefix) == network
        }
        _ => false,
    }
}

const fn v4(a: u8, b: u8, c: u8, d: u8, prefix: u8) -> (IpAddr, u8) {
    (IpAddr::V4(Ipv4Addr::new(a, b, c, d)), prefix)
}

const fn v6(segments: [u16; 8], prefix: u8) -> (IpAddr, u8) {
    let [a, b, c, d, e, f, g, h] = segments;
    (IpAddr::V6(Ipv6Addr::new(a, b, c, d, e, f, g, h)), prefix)
}

/// Ranges a `Name` rule never reaches: everything that is not a public
/// unicast address, plus the IPv6 transition prefixes that embed an IPv4
/// address the check would otherwise not see (IANA special-purpose
/// registries, RFC 6890). `--allow-cidr` names them explicitly when wanted.
const SPECIAL: &[(IpAddr, u8)] = &[
    v4(0, 0, 0, 0, 8),       // "this" network; 0.0.0.0 connects to localhost on Linux
    v4(10, 0, 0, 0, 8),      // private
    v4(100, 64, 0, 0, 10),   // shared address space (CGNAT)
    v4(127, 0, 0, 0, 8),     // loopback
    v4(169, 254, 0, 0, 16),  // link-local, including cloud metadata services
    v4(172, 16, 0, 0, 12),   // private
    v4(192, 0, 0, 0, 24),    // IETF protocol assignments
    v4(192, 0, 2, 0, 24),    // documentation
    v4(192, 168, 0, 0, 16),  // private
    v4(198, 18, 0, 0, 15),   // benchmarking
    v4(198, 51, 100, 0, 24), // documentation
    v4(203, 0, 113, 0, 24),  // documentation
    v4(224, 0, 0, 0, 4),     // multicast
    v4(240, 0, 0, 0, 4),     // reserved and limited broadcast
    // IPv4-mapped addresses are checked as IPv4 (`canonical`), so the
    // ranges above cover them.
    v6([0; 8], 96), // unspecified, loopback and IPv4-compatible (RFC 4291 2.5.5.1)
    v6([0x64, 0xff9b, 0, 0, 0, 0, 0, 0], 96), // NAT64 (RFC 6052)
    v6([0x64, 0xff9b, 1, 0, 0, 0, 0, 0], 48), // local-use NAT64, may map to private IPv4 (RFC 8215)
    v6([0x100, 0, 0, 0, 0, 0, 0, 0], 64), // discard-only (RFC 6666)
    v6([0x2001, 0, 0, 0, 0, 0, 0, 0], 32), // Teredo (RFC 4380)
    v6([0x2001, 0xdb8, 0, 0, 0, 0, 0, 0], 32), // documentation
    v6([0x2002, 0, 0, 0, 0, 0, 0, 0], 16), // 6to4
    v6([0x3fff, 0, 0, 0, 0, 0, 0, 0], 20), // documentation (RFC 9637)
    v6([0x5f00, 0, 0, 0, 0, 0, 0, 0], 16), // SRv6 SIDs (RFC 9602)
    v6([0xfc00, 0, 0, 0, 0, 0, 0, 0], 7), // unique local
    v6([0xfe80, 0, 0, 0, 0, 0, 0, 0], 10), // link-local
    v6([0xfec0, 0, 0, 0, 0, 0, 0, 0], 10), // site-local (deprecated, still routed by some)
    v6([0xff00, 0, 0, 0, 0, 0, 0, 0], 8), // multicast
];

fn is_special(ip: IpAddr) -> bool {
    SPECIAL
        .iter()
        .any(|(network, prefix)| net_contains(*network, *prefix, ip))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn cidr(s: &str) -> Cidr {
        Cidr::parse(s).unwrap()
    }

    fn policy(hosts: &[&str], cidrs: &[&str]) -> TargetPolicy {
        let rules = hosts
            .iter()
            .map(|h| Rule::parse_host(h).unwrap())
            .chain(cidrs.iter().map(|c| Rule::parse_cidr(c).unwrap()))
            .collect();
        TargetPolicy::new(rules)
    }

    // ------------------------------------------------------------ default deny

    #[test]
    fn empty_policy_denies_every_address() {
        let empty = TargetPolicy::default();
        for (host, port, addr) in [
            ("127.0.0.1", 22, "127.0.0.1"),
            ("10.0.0.5", 3389, "10.0.0.5"),
            ("::1", 3389, "::1"),
            ("rdp.example", 3389, "203.0.113.5"),
        ] {
            assert!(
                empty.check(host, port, &[ip(addr)]).is_err(),
                "{host}:{port}"
            );
        }
        assert_eq!(
            empty.empty_warning().as_deref(),
            Some("no --allow or --allow-cidr given: every websocket target will be refused")
        );
    }

    #[test]
    fn a_policy_with_rules_has_no_warning() {
        assert_eq!(policy(&["rdp.example"], &[]).empty_warning(), None);
    }

    #[test]
    fn a_rule_without_a_port_is_warned_about_and_one_with_a_port_is_not() {
        for (rule, warned) in [
            (Rule::parse_host("rdp.example").unwrap(), true),
            (Rule::parse_host("192.0.2.10").unwrap(), true),
            (Rule::parse_cidr("10.0.0.0/8").unwrap(), true),
            (Rule::parse_host("rdp.example:3389").unwrap(), false),
            (Rule::parse_cidr("[fd00::/8]:3389").unwrap(), false),
        ] {
            let warning = rule.any_port_warning();
            assert_eq!(warning.is_some(), warned, "{rule}: {warning:?}");
            if let Some(warning) = warning {
                assert!(
                    warning.starts_with(&format!("allowlist rule {rule} names no port")),
                    "{warning}"
                );
            }
        }
    }

    /// The host is the browser's text, and a refusal's reason goes into the
    /// log, so it is quoted as `Debug` writes it and a newline in it begins
    /// no line of its own (BT-P11's rule, for `check`'s reasons too).
    #[test]
    fn a_refusal_quotes_the_host() {
        let p = policy(&["rdp.example"], &[]);
        let hostile = "evil\n1999-01-01 forged";
        for why in [
            p.check(hostile, 3389, &[]).unwrap_err(),
            p.check(hostile, 3389, &[ip("10.0.0.1")]).unwrap_err(),
        ] {
            assert!(!why.contains('\n'), "{why:?}");
            assert!(why.starts_with("\"evil\\n1999-01-01 forged\" "), "{why:?}");
        }
    }

    #[test]
    fn a_long_text_is_quoted_cut_with_its_length() {
        // R3-04 (docs/audit/2026-11-06-release-review/): quoted as `Debug`
        // writes it, up to QUOTED_MAX_BYTES, and past that cut, its whole
        // length said instead of the rest.
        assert_eq!(quoted("rdp.example").to_string(), "\"rdp.example\"");
        assert_eq!(quoted("evil\nline").to_string(), "\"evil\\nline\"");
        let whole = "a".repeat(QUOTED_MAX_BYTES);
        assert_eq!(quoted(&whole).to_string(), format!("{whole:?}"));
        let long = "a".repeat(QUOTED_MAX_BYTES + 1);
        assert_eq!(
            quoted(&long).to_string(),
            format!("{whole:?} (the first 300 of 301 bytes)")
        );
        // A cut never splits a character: the two-byte `é` that would
        // straddle the 300th byte is left out whole.
        let wide = format!("{}é", "a".repeat(QUOTED_MAX_BYTES - 1));
        assert_eq!(
            quoted(&wide).to_string(),
            format!("{:?} (the first 299 of 301 bytes)", "a".repeat(299))
        );
        // And the browser's text is quoted so in every reason the policy gives.
        let target = format!("{}:3389", "h".repeat(100_000));
        let why = split_host_port(&format!("[{target}")).unwrap_err();
        assert!(why.len() < 1_000, "{} bytes", why.len());
        let why = policy(&["rdp.example"], &[])
            .check(&target, 3389, &[])
            .unwrap_err();
        assert!(why.len() < 1_000, "{} bytes", why.len());
    }

    #[test]
    fn no_address_is_a_refusal() {
        let p = policy(&["rdp.example"], &[]);
        assert_eq!(
            p.check("rdp.example", 3389, &[]),
            Err("\"rdp.example\" resolved to no address".to_owned())
        );
    }

    // ------------------------------------------------------------ every address

    #[test]
    fn target_policy_checks_every_resolved_address() {
        // One allowed address next to one that is not: the whole target is
        // refused, because the OS decides which of the two the connect uses.
        let p = policy(&[], &["127.0.0.1/32"]);
        assert!(p.check("h", 3389, &[ip("127.0.0.1")]).is_ok());
        assert_eq!(
            p.check("h", 3389, &[ip("127.0.0.1"), ip("10.0.0.1")]),
            Err(
                "\"h\" resolves to 10.0.0.1, which no --allow or --allow-cidr rule covers"
                    .to_owned()
            )
        );
        assert!(p
            .check("h", 3389, &[ip("10.0.0.1"), ip("127.0.0.1")])
            .is_err());
    }

    #[test]
    fn a_name_rule_refuses_non_public_addresses() {
        // DNS rebinding: the trusted name suddenly resolves inside.
        let p = policy(&["rdp.example:3389"], &[]);
        assert!(p.check("rdp.example", 3389, &[ip("203.0.114.5")]).is_ok());
        for inside in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fd00::1",
            "fe80::1",
            "ff02::1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.5",
        ] {
            let err = p
                .check("rdp.example", 3389, &[ip("203.0.114.5"), ip(inside)])
                .expect_err(inside);
            assert!(
                err.contains("only --allow-cidr can allow"),
                "{inside}: {err}"
            );
        }
    }

    #[test]
    fn a_name_rule_lets_a_cidr_rule_open_a_non_public_range() {
        let p = policy(&["rdp.example"], &["192.168.0.0/16"]);
        assert!(p.check("rdp.example", 3389, &[ip("192.168.1.1")]).is_ok());
        assert!(p.check("rdp.example", 3389, &[ip("10.0.0.1")]).is_err());
    }

    #[test]
    fn a_public_address_is_not_allowed_by_a_cidr_rule_alone() {
        let p = policy(&[], &["10.0.0.0/8"]);
        assert!(p.check("x", 3389, &[ip("10.255.0.1")]).is_ok());
        assert!(p.check("x", 3389, &[ip("11.0.0.1")]).is_err());
        assert!(p.check("x", 3389, &[ip("203.0.114.5")]).is_err());
    }

    // ------------------------------------------------------------ names and ports

    #[test]
    fn name_rules_match_case_insensitively_and_exactly() {
        let p = policy(&["RDP.Example"], &[]);
        let public = [ip("203.0.114.5")];
        assert!(p.check("rdp.example", 1, &public).is_ok());
        assert!(p.check("RDP.EXAMPLE", 65535, &public).is_ok());
        assert!(p.check("rdp.example.", 3389, &public).is_err());
        assert!(p.check("xrdp.example", 3389, &public).is_err());
        assert!(p.check("rdp.example.com", 3389, &public).is_err());
        // The name was allowed, not its address.
        assert!(p.check("203.0.114.5", 3389, &public).is_err());
    }

    #[test]
    fn a_port_in_the_rule_restricts_the_target_port() {
        let p = policy(&["rdp.example:3389", "10.0.0.5:3390"], &["[fd00::/8]:3391"]);
        let public = [ip("203.0.114.5")];
        assert!(p.check("rdp.example", 3389, &public).is_ok());
        assert!(p.check("rdp.example", 3390, &public).is_err());
        assert!(p.check("10.0.0.5", 3390, &[ip("10.0.0.5")]).is_ok());
        assert!(p.check("10.0.0.5", 3389, &[ip("10.0.0.5")]).is_err());
        assert!(p.check("fd00::1", 3391, &[ip("fd00::1")]).is_ok());
        assert!(p.check("fd00::1", 3389, &[ip("fd00::1")]).is_err());
    }

    #[test]
    fn an_ip_literal_rule_allows_its_mapped_form_too() {
        let p = policy(&["127.0.0.1:3389"], &[]);
        assert!(p.check("127.0.0.1", 3389, &[ip("127.0.0.1")]).is_ok());
        assert!(p
            .check("::ffff:127.0.0.1", 3389, &[ip("::ffff:127.0.0.1")])
            .is_ok());
        assert!(p.check("127.0.0.2", 3389, &[ip("127.0.0.2")]).is_err());
    }

    /// The invariant a `Net` rule leans on: there is no way to name a
    /// prefix the family has no bits for, so `check` never meets one. A
    /// rule written out by hand used to go straight past the parsers and
    /// reach the mask arithmetic with, say, a /200.
    #[test]
    fn a_cidr_refuses_a_prefix_the_family_has_no_bits_for() {
        for (network, prefix) in [("10.0.0.0", 33), ("10.0.0.0", 200), ("fd00::", 129)] {
            assert!(
                Cidr::new(ip(network), prefix).is_err(),
                "{network}/{prefix}"
            );
        }
        assert!(Cidr::parse("10.0.0.0/200").is_err());
        assert!(Rule::parse_cidr("10.0.0.0/200").is_err());
        // the longest prefix each family does have room for is fine
        assert_eq!(
            Cidr::new(ip("10.0.0.5"), 32).unwrap().to_string(),
            "10.0.0.5/32"
        );
        assert_eq!(
            Cidr::new(ip("fd00::1"), 128).unwrap().network(),
            ip("fd00::1")
        );
    }

    #[test]
    fn a_mapped_network_reads_its_prefix_in_ipv6_terms() {
        // PX-6 (inventory 2026-10-17): RFC 4291 2.5.5.2 puts the IPv4
        // address in the low 32 bits, so 10/8 is `::ffff:10.0.0.0/104`, and a
        // prefix under 96 reaches past the mapped range.
        assert_eq!(cidr("::ffff:10.0.0.0/104"), cidr("10.0.0.0/8"));
        assert_eq!(cidr("::ffff:10.0.0.5"), cidr("10.0.0.5/32"));
        assert_eq!(
            Rule::parse_cidr("[::ffff:10.0.0.0/104]:3389").unwrap(),
            Rule::Net {
                net: cidr("10.0.0.0/8"),
                port: Some(3389)
            }
        );
        for bad in ["::ffff:10.0.0.0/8", "::ffff:0.0.0.0/95"] {
            let why = Cidr::parse(bad).unwrap_err();
            assert!(why.contains("96"), "{bad:?}: {why}");
            assert!(Rule::parse_cidr(bad).is_err(), "{bad:?}");
        }
    }

    /// The shape's fixtures, which `static/store.test.mjs` holds the page's
    /// `parseTarget` to as well (its `HOST_PORT_FIXTURES`, which the test
    /// after this reads): the input, then the host and the port, or `None`
    /// for a refusal.
    /// What the reader answers for an input: the host and the port, or
    /// `None` for a refusal.
    type Split = Option<(&'static str, Option<u16>)>;
    type OwnedSplit = Option<(String, Option<u16>)>;
    const HOST_PORT_FIXTURES: &[(&str, Split)] = &[
        ("rdp.example", Some(("rdp.example", None))),
        ("rdp.example:3389", Some(("rdp.example", Some(3389)))),
        ("192.0.2.10:3389", Some(("192.0.2.10", Some(3389)))),
        ("[2001:db8::10]:3389", Some(("2001:db8::10", Some(3389)))),
        ("[::1]", Some(("::1", None))),
        ("host:65535", Some(("host", Some(65535)))),
        ("fe80::1:3389", None),
        ("[::1", None),
        ("[::1]x", None),
        ("", None),
        (":3389", None),
        ("host:", None),
        ("host:0", None),
        ("host:65536", None),
        ("host:03389", None),
        ("host:+3389", None),
    ];

    #[test]
    fn split_host_port_holds_to_the_fixtures() {
        for (input, expected) in HOST_PORT_FIXTURES {
            assert_eq!(split_host_port(input).ok(), *expected, "{input:?}");
        }
    }

    /// The page's `parseTarget` reads the same shape (ARCH-001): its test
    /// file carries the fixtures as `HOST_PORT_FIXTURES`, `[input, host,
    /// port]` with `null` for no port or `[input, null]` for a refusal, and
    /// this holds the two tables to each other, entry for entry.
    #[test]
    fn the_pages_target_parser_shares_the_host_port_fixtures() {
        let js = include_str!("../../static/store.test.mjs");
        let start = js
            .find("const HOST_PORT_FIXTURES = [")
            .expect("the page's table");
        let table = &js[start..];
        let end = table.find("\n];").expect("the table's end");
        let unquote = |s: &str| s.trim_matches('\'').to_string();
        let mut seen: Vec<(String, OwnedSplit)> = Vec::new();
        for line in table[..end].lines().skip(1) {
            let line = line.trim();
            if line.is_empty() || line.starts_with("//") {
                continue;
            }
            let inner = line
                .strip_prefix('[')
                .and_then(|l| l.strip_suffix("],").or_else(|| l.strip_suffix(']')))
                .unwrap_or_else(|| panic!("not an entry: {line}"));
            let parts: Vec<&str> = inner.split(", ").collect();
            let entry = match parts.as_slice() {
                [input, "null"] => (unquote(input), None),
                [input, host, port] => (
                    unquote(input),
                    Some((
                        unquote(host),
                        (*port != "null").then(|| port.parse::<u16>().expect("a port")),
                    )),
                ),
                _ => panic!("not an entry: {line}"),
            };
            seen.push(entry);
        }
        let ours: Vec<(String, OwnedSplit)> = HOST_PORT_FIXTURES
            .iter()
            .map(|(i, e)| (i.to_string(), e.map(|(h, p)| (h.to_string(), p))))
            .collect();
        assert_eq!(
            seen, ours,
            "the page's HOST_PORT_FIXTURES and the proxy's differ"
        );
    }

    #[test]
    fn a_port_is_digits_alone() {
        // PX-22: `u16::from_str` takes a leading `+` and zeros.
        for bad in ["rdp.example:+3389", "rdp.example:03389", "[::1]:+1"] {
            assert!(split_host_port(bad).is_err(), "{bad:?}");
            assert!(Rule::parse_host(bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            split_host_port("rdp.example:3389").unwrap(),
            ("rdp.example", Some(3389))
        );
    }

    // ------------------------------------------------------------ parsing

    #[test]
    fn parse_host_accepts_names_and_literals() {
        assert_eq!(
            Rule::parse_host("Rdp.Example").unwrap(),
            Rule::Name {
                name: "rdp.example".into(),
                port: None
            }
        );
        assert_eq!(
            Rule::parse_host("rdp.example:3389").unwrap(),
            Rule::Name {
                name: "rdp.example".into(),
                port: Some(3389)
            }
        );
        assert_eq!(
            Rule::parse_host("10.0.0.5").unwrap(),
            Rule::Net {
                net: cidr("10.0.0.5/32"),
                port: None
            }
        );
        assert_eq!(
            Rule::parse_host("[::1]:3389").unwrap(),
            Rule::Net {
                net: cidr("::1/128"),
                port: Some(3389)
            }
        );
        assert_eq!(
            Rule::parse_host("[fd00::1]").unwrap(),
            Rule::Net {
                net: cidr("fd00::1/128"),
                port: None
            }
        );
        assert_eq!(
            Rule::parse_host("[::ffff:10.0.0.5]:3389").unwrap(),
            Rule::Net {
                net: cidr("10.0.0.5/32"),
                port: Some(3389)
            }
        );
    }

    #[test]
    fn parse_host_rejects_malformed_values() {
        for bad in [
            "",
            ":3389",
            "rdp.example:",
            "rdp.example:0",
            "rdp.example:65536",
            "rdp.example:abc",
            "[::1",
            "[::1]x",
            "[::1]:",
            "[rdp.example]",
            "10.0.0.0/8",
            "rdp example",
            "rdp/example",
            "a:b:c",
        ] {
            assert!(Rule::parse_host(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn parse_host_refuses_an_unbracketed_ipv6_literal() {
        // PX-5 (inventory 2026-10-17): `fd00::1:3389` is itself an IPv6
        // address, so the port the operator meant became part of it, opening
        // another address on every port and not the host meant.
        for bad in ["fd00::1:3389", "fd00::1", "::1"] {
            let why = Rule::parse_host(bad).unwrap_err();
            assert!(why.contains("brackets"), "{bad:?}: {why}");
        }
    }

    #[test]
    fn parse_cidr_accepts_both_families_with_and_without_a_port() {
        assert_eq!(
            Rule::parse_cidr("10.0.0.0/8").unwrap(),
            Rule::Net {
                net: cidr("10.0.0.0/8"),
                port: None
            }
        );
        assert_eq!(
            Rule::parse_cidr("192.168.0.0/24:3389").unwrap(),
            Rule::Net {
                net: cidr("192.168.0.0/24"),
                port: Some(3389)
            }
        );
        assert_eq!(
            Rule::parse_cidr("[fd00::/8]").unwrap(),
            Rule::Net {
                net: cidr("fd00::/8"),
                port: None
            }
        );
        assert_eq!(
            Rule::parse_cidr("[fd00::/8]:3389").unwrap(),
            Rule::Net {
                net: cidr("fd00::/8"),
                port: Some(3389)
            }
        );
        assert_eq!(
            Rule::parse_cidr("0.0.0.0/0").unwrap(),
            Rule::Net {
                net: cidr("0.0.0.0/0"),
                port: None
            }
        );
        assert_eq!(
            Rule::parse_cidr("[::/0]").unwrap(),
            Rule::Net {
                net: cidr("::/0"),
                port: None
            }
        );
    }

    #[test]
    fn parse_cidr_rejects_malformed_values() {
        for bad in [
            "",
            "10.0.0.0",
            "10.0.0.0/",
            "10.0.0.0/33",
            "10.0.0.0/-1",
            "10.0.0.5/8",
            "fd00::/129",
            "fd00::1/8",
            "fd00::/8:3389",
            "rdp.example/24",
            "10.0.0.0/8:0",
            "10.0.0.0/8:x",
            "[10.0.0.0/8",
        ] {
            assert!(Rule::parse_cidr(bad).is_err(), "{bad:?}");
        }
        assert!(Rule::parse_cidr("10.0.0.5/8")
            .unwrap_err()
            .contains("10.0.0.0/8"));
    }

    #[test]
    fn rules_display_in_their_flag_syntax() {
        type Parser = fn(&str) -> Result<Rule, String>;
        let cases: [(Parser, &str); 7] = [
            (Rule::parse_host, "rdp.example"),
            (Rule::parse_host, "rdp.example:3389"),
            (Rule::parse_cidr, "10.0.0.5/32"),
            (Rule::parse_cidr, "10.0.0.0/8"),
            (Rule::parse_cidr, "10.0.0.0/8:3389"),
            (Rule::parse_cidr, "[fd00::/8]"),
            (Rule::parse_cidr, "[fd00::/8]:3389"),
        ];
        for (parse, text) in cases {
            assert_eq!(parse(text).unwrap().to_string(), text);
        }
        // A host literal is a full-length prefix and is logged as one.
        assert_eq!(
            Rule::parse_host("[::1]:3389").unwrap().to_string(),
            "[::1/128]:3389"
        );
        assert_eq!(
            Rule::parse_host("10.0.0.5").unwrap().to_string(),
            "10.0.0.5/32"
        );
    }

    // ------------------------------------------------------------ resolve

    #[tokio::test]
    async fn resolve_returns_the_checked_addresses_of_a_literal() {
        let p = policy(&[], &["127.0.0.0/8"]);
        let addrs = p.resolve("127.0.0.1:3389").await.unwrap();
        assert_eq!(addrs, vec!["127.0.0.1:3389".parse().unwrap()]);
        let addrs = p.resolve("[::ffff:127.0.0.1]:3389").await.unwrap();
        assert_eq!(addrs, vec!["[::ffff:127.0.0.1]:3389".parse().unwrap()]);
    }

    #[tokio::test]
    async fn resolve_requires_a_port() {
        // Malformed and not an I/O error: no name was looked up and no
        // address connected to, so the caller must be able to tell this
        // from a target that failed (PRX-18).
        let p = policy(&[], &["0.0.0.0/0"]);
        for bad in ["127.0.0.1", "", ":3389", "127.0.0.1:0", "::1:3389"] {
            match p.resolve(bad).await {
                Err(TargetError::Malformed(why)) => assert!(why.contains(bad), "{bad:?}: {why}"),
                other => panic!("{bad:?}: {other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn resolve_refuses_without_asking_the_resolver() {
        // A name no rule could match is refused before any DNS query; the
        // unresolvable name would otherwise come back as an I/O error.
        let p = policy(&["rdp.example"], &["10.0.0.0/8:3389"]);
        match p.resolve("no-such-host.invalid:3390").await {
            Err(TargetError::Denied(why)) => assert_eq!(
                why,
                "\"no-such-host.invalid:3390\" matches no --allow or --allow-cidr rule"
            ),
            other => panic!("{other:?}"),
        }
        // With a rule that could match, the resolver is consulted, but a
        // name no `--allow` names that does not resolve is refused as one
        // that resolved outside the rules: told apart, they let a browser
        // learn which internal names exist (PX-3, inventory 2026-10-17).
        // This half pinned `Io` until then.
        match p.resolve("no-such-host.invalid:3389").await {
            Err(TargetError::Denied(why)) => assert!(
                why.contains("no --allow or --allow-cidr rule covers"),
                "{why}"
            ),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn an_allowed_name_that_does_not_resolve_is_unavailable() {
        // The operator named it, so its failing to resolve is theirs to
        // see, and the browser is told the target is unavailable.
        let p = policy(&["no-such-host.invalid"], &[]);
        match p.resolve("no-such-host.invalid:3389").await {
            Err(TargetError::Io(_)) => {}
            other => panic!("{other:?}"),
        }
    }

    /// Every step a dial reported, in order, once it has dropped its end.
    fn said(lines: &mut tokio::sync::mpsc::UnboundedReceiver<String>) -> Vec<String> {
        std::iter::from_fn(|| lines.try_recv().ok()).collect()
    }

    #[tokio::test]
    async fn a_name_no_allow_names_is_said_resolved_once_its_addresses_are_allowed() {
        // R3-05 (docs/audit/2026-11-06-release-review/): any rule of
        // addresses for the port lets any name be resolved, the README's
        // `--allow 127.0.0.1:3389` included, and the steps said what it
        // resolved to before the check, so --show-dial-steps told whoever
        // could open a session the addresses of every name the proxy's
        // resolver answers. The journal keeps them, in the refusal.
        let p = policy(&["192.0.2.10:3389"], &[]);
        let (mut steps, mut lines) = DialSteps::channel();
        let refused = p.resolve_with_steps("localhost:3389", &mut steps).await;
        drop(steps);
        assert_eq!(said(&mut lines), ["resolving \"localhost\""]);
        match refused {
            Err(TargetError::Denied(why)) => assert!(
                why.starts_with("\"localhost\" resolves to ")
                    && why.ends_with("which no --allow or --allow-cidr rule covers"),
                "{why}"
            ),
            other => panic!("{other:?}"),
        }
        // Inside the rules, the resolve is said as before: that is the dial
        // the flag exists to explain.
        let p = policy(&[], &["127.0.0.0/8:3389", "[::1/128]:3389"]);
        let (mut steps, mut lines) = DialSteps::channel();
        p.resolve_with_steps("localhost:3389", &mut steps)
            .await
            .expect("loopback is allowed");
        drop(steps);
        let lines = said(&mut lines);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(
            lines[1].starts_with("\"localhost\" resolved to ") && lines[1].ends_with(" ms"),
            "{lines:?}"
        );
        // A name an --allow names is the operator's to explain, its
        // addresses said before the check refuses one of them.
        let p = policy(&["localhost:3389"], &[]);
        let (mut steps, mut lines) = DialSteps::channel();
        let refused = p.resolve_with_steps("localhost:3389", &mut steps).await;
        drop(steps);
        assert!(
            matches!(refused, Err(TargetError::Denied(_))),
            "{refused:?}"
        );
        let lines = said(&mut lines);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(
            lines[1].starts_with("\"localhost\" resolved to "),
            "{lines:?}"
        );
    }

    #[test]
    fn the_browser_is_shown_a_name_no_allow_names_refused_alone() {
        // R3-05: under --show-dial-steps the browser was sent the journal's
        // reason, which named what any name resolved to, or the resolver's
        // answer for one that did not resolve, so a name's existence was
        // told apart too (PX-3).
        let p = policy(&["rdp.example:3389", "192.0.2.10:3389"], &[]);
        let alone = "\"intranet.example:3389\" matches no --allow or --allow-cidr rule";
        for why in [
            "\"intranet.example\" resolves to 192.0.2.99, which no --allow or --allow-cidr rule covers",
            "\"intranet.example\" did not resolve (failed to lookup address information: Name or \
             service not known), and no --allow or --allow-cidr rule covers a name that does not",
            alone,
        ] {
            assert_eq!(p.shown_refusal("intranet.example:3389", why), alone);
        }
        // A name an --allow rule names on another port is not named for
        // this one.
        assert_eq!(
            p.shown_refusal(
                "rdp.example:3390",
                "\"rdp.example:3390\" matches no --allow or --allow-cidr rule"
            ),
            "\"rdp.example:3390\" matches no --allow or --allow-cidr rule"
        );
        // A name an --allow rule names, and an address the browser wrote
        // itself, are shown the reason as the journal has it.
        for (target, why) in [
            (
                "rdp.example:3389",
                "\"rdp.example\" resolves to 10.0.0.1, a non-public address that only --allow-cidr can allow",
            ),
            (
                "192.0.2.11:3389",
                "\"192.0.2.11\" resolves to 192.0.2.11, which no --allow or --allow-cidr rule covers",
            ),
            (
                "[2001:db8::1]:3389",
                "\"2001:db8::1\" resolves to 2001:db8::1, which no --allow or --allow-cidr rule covers",
            ),
        ] {
            assert_eq!(p.shown_refusal(target, why), why, "{target}");
        }
    }

    #[tokio::test]
    async fn resolve_refuses_a_literal_outside_the_rules() {
        let p = policy(&["rdp.example"], &["10.0.0.0/8"]);
        match p.resolve("127.0.0.1:3389").await {
            Err(TargetError::Denied(why)) => assert!(why.contains("127.0.0.1"), "{why}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn target_error_displays_the_reason() {
        assert_eq!(
            TargetError::Denied("x".into()).to_string(),
            "target not allowed: x"
        );
        assert_eq!(
            TargetError::Malformed("x".into()).to_string(),
            "malformed target: x"
        );
        let io = std::io::Error::other("boom");
        assert_eq!(TargetError::from(io).to_string(), "boom");
    }

    // ------------------------------------------------------------ properties

    proptest! {
        #[test]
        fn parsers_never_panic(s in "\\PC{0,40}") {
            let _ = Rule::parse_host(&s);
            let _ = Rule::parse_cidr(&s);
        }

        #[test]
        fn a_cidr_contains_its_own_range_and_round_trips(
            addr in any::<u32>(), prefix in 0u8..=32, port in proptest::option::of(1u16..)
        ) {
            let network = masked(IpAddr::V4(Ipv4Addr::from(addr)), prefix);
            let text = match port {
                Some(p) => format!("{network}/{prefix}:{p}"),
                None => format!("{network}/{prefix}"),
            };
            let rule = Rule::parse_cidr(&text).unwrap();
            prop_assert_eq!(rule.to_string(), text);
            prop_assert!(net_contains(network, prefix, IpAddr::V4(Ipv4Addr::from(addr))));
            // Flip a bit inside the prefix: no longer contained.
            if prefix > 0 {
                let outside = addr ^ (1u32 << (32 - prefix));
                prop_assert!(!net_contains(network, prefix, IpAddr::V4(Ipv4Addr::from(outside))));
            }
        }

        #[test]
        fn a_v6_cidr_contains_its_own_range(addr in any::<u128>(), prefix in 0u8..=128) {
            let network = masked(IpAddr::V6(Ipv6Addr::from(addr)), prefix);
            let rule = Rule::parse_cidr(&format!("[{network}/{prefix}]")).unwrap();
            prop_assert_eq!(rule, Rule::Net { net: Cidr::new(network, prefix).unwrap(), port: None });
            prop_assert!(net_contains(network, prefix, IpAddr::V6(Ipv6Addr::from(addr))));
        }

        #[test]
        fn v6_special_ranges_are_never_reached_through_a_name(
            low in any::<u128>(),
            which in 0usize..9,
        ) {
            // PX-4 (inventory 2026-10-17): every IPv6 prefix that embeds an
            // IPv4 address, routes locally or is not public unicast.
            let (network, prefix): (&str, u8) = [
                ("::", 96),          // IPv4-compatible, RFC 4291 2.5.5.1
                ("64:ff9b::", 96),   // NAT64, RFC 6052
                ("64:ff9b:1::", 48), // local-use NAT64, RFC 8215
                ("100::", 64),       // discard-only, RFC 6666
                ("2001::", 32),      // Teredo, RFC 4380
                ("2002::", 16),      // 6to4, RFC 3056
                ("3fff::", 20),      // documentation, RFC 9637
                ("5f00::", 16),      // SRv6 SIDs, RFC 9602
                ("fc00::", 7),       // unique local
            ][which];
            let network = network.parse::<Ipv6Addr>().unwrap();
            let host = u128::MAX.checked_shr(u32::from(prefix)).unwrap_or(0);
            let addr = Ipv6Addr::from((u128::from(network) & !host) | (low & host));
            let ip = IpAddr::V6(addr);
            // A mapped address is checked as IPv4 and has its own property.
            prop_assume!(addr.to_ipv4_mapped().is_none());
            let p = policy(&["rdp.example"], &[]);
            prop_assert!(p.check("rdp.example", 3389, &[ip]).is_err(), "{}", addr);
        }

        #[test]
        fn special_ranges_are_never_reached_through_a_name(addr in any::<u32>()) {
            let ip = IpAddr::V4(Ipv4Addr::from(addr));
            let p = policy(&["rdp.example"], &[]);
            let allowed = p.check("rdp.example", 3389, &[ip]).is_ok();
            prop_assert_eq!(allowed, !is_special(ip));
            let v4 = Ipv4Addr::from(addr);
            if v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_multicast()
                || v4.is_broadcast() || v4.is_unspecified() || v4.is_documentation()
            {
                prop_assert!(!allowed, "{}", v4);
            }
        }
    }
}
