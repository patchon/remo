//! WebSocket-to-TCP relay and static web server for the remo browser
//! client. The binary in `main.rs` is a thin wrapper; the router, the relay
//! and the pure helpers live here so tests and benches can reach them.
// Several public items here are knobs an operator turns, and the reason a
// limit or a default is what it is lives nowhere else; the gate runs clippy
// with -D warnings, so a new one cannot be added without saying why.
#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![cfg_attr(
    test,
    allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap
    )
)]

use axum::{
    body::{Body, Bytes},
    extract::{
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, Query, Request, State,
    },
    http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
    Extension, Router,
};
use clap::Parser;
use futures_util::{SinkExt, StreamExt};
use hyper_util::rt::{TokioIo, TokioTimer};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use std::collections::HashMap;
use std::future::Future;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tower_http::services::ServeDir;
use tower_service::Service;

// The policy the browser checks the RDP server's certificate by, which the
// relay's flags make and its first websocket message carries
// (docs/design/2026-10-09-browser-tls.md). The relay reads no key and dials
// no TLS itself any more; `mod one_verifier` and `mod one_walker` in the
// tests keep it that way. Re-exported under the names the proxy's own
// `ServerTls` had, so that `Args::server_tls`, `build_router_with_server_tls`
// and their callers are unchanged by the move.
pub use remo_tls::{FrameError, ServerTls, INSECURE_SERVER_TLS_WARNING};

pub mod forwarded;
pub mod origin;
pub mod policy;
pub mod steps;
pub use forwarded::{client_addr, client_label};
pub use origin::{Origin, OriginPolicy};
use policy::{quoted, split_host_port};
pub use policy::{Cidr, Rule, TargetError, TargetPolicy};
pub use steps::DialSteps;
use steps::StepBudget;

/// One embedded file in each content coding (RFC 9110 8.4.1) the proxy
/// sends it in: as it is, and the brotli and gzip copies build.rs wrote of
/// it, so that a request costs no compression (`send_accepted_coding`).
#[derive(Clone, Copy)]
struct Codings {
    identity: &'static [u8],
    br: &'static [u8],
    gzip: &'static [u8],
}

/// `$identity`, one of the files below, with the copies build.rs wrote of
/// it into REMO_COMPRESSED_DIR, under its path with `.br` and `.gz`
/// added. A macro because `include_bytes!` takes only a literal path, and a
/// function cannot make one out of its argument.
macro_rules! codings {
    ($identity:ident, $asset:literal) => {
        Codings {
            identity: $identity,
            br: include_bytes!(concat!(env!("REMO_COMPRESSED_DIR"), "/", $asset, ".br")),
            gzip: include_bytes!(concat!(env!("REMO_COMPRESSED_DIR"), "/", $asset, ".gz")),
        }
    };
}

// REMO_ASSET_DIR is set by build.rs: the files as served, the page's and
// the scripts' comment lines blanked (RD-2 of
// docs/audit/2026-11-06-release-review/; see there for the placeholder mode).
const INDEX_HTML: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/index.html"));
const INDEX_HTML_CODINGS: Codings = codings!(INDEX_HTML, "index.html");
const INPUT_MJS: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/input.mjs"));
const INPUT_MJS_CODINGS: Codings = codings!(INPUT_MJS, "input.mjs");
const STORE_MJS: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/store.mjs"));
const STORE_MJS_CODINGS: Codings = codings!(STORE_MJS, "store.mjs");
const SW_JS: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/sw.js"));
const SW_JS_CODINGS: Codings = codings!(SW_JS, "sw.js");
const WORKER_MJS: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/video-worker.mjs"));
const WORKER_MJS_CODINGS: Codings = codings!(WORKER_MJS, "video-worker.mjs");
/// The page's engines for a camera, a microphone and USB devices of the
/// person's computer (docs/design/2026-12-03-camera-microphone-and-usb.md).
const DEVICES_MJS: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/devices.mjs"));
const DEVICES_MJS_CODINGS: Codings = codings!(DEVICES_MJS, "devices.mjs");
/// The microphone's capture, an AudioWorklet module (the same design, 4).
const MIC_WORKLET_MJS: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/mic-worklet.mjs"));
const MIC_WORKLET_MJS_CODINGS: Codings = codings!(MIC_WORKLET_MJS, "mic-worklet.mjs");
/// What the page is: the commit the build comes from, which the Makefile
/// writes from git (CLAUDE.md, Browser page).
const VERSION_JSON: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/version.json"));
const VERSION_JSON_CODINGS: Codings = codings!(VERSION_JSON, "version.json");
/// The page's own icon (the maintainer's, 2026-11-02), at the path a
/// browser asks for unbidden as well as the one the page names.
const FAVICON_ICO: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/favicon.ico"));
const FAVICON_ICO_CODINGS: Codings = codings!(FAVICON_ICO, "favicon.ico");
/// remo peeking over the login card
/// (docs/design/2026-11-11-robot-on-the-card.md).
const ROBOT_WEBP: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/robot-at-laptop.webp"));
const ROBOT_WEBP_CODINGS: Codings = codings!(ROBOT_WEBP, "robot-at-laptop.webp");
/// remo flying in the loading view
/// (docs/design/2026-11-11-remo-flying-while-connecting.md).
const FLYING_WEBP: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/robot-flying.webp"));
const FLYING_WEBP_CODINGS: Codings = codings!(FLYING_WEBP, "robot-flying.webp");
/// remo standing by while a reconnect is under way (the same design).
const RECONNECTING_WEBP: &[u8] =
    include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/robot-reconnecting.webp"));
const RECONNECTING_WEBP_CODINGS: Codings = codings!(RECONNECTING_WEBP, "robot-reconnecting.webp");
/// remo holding an empty folder, Saved with nothing saved
/// (docs/design/2026-11-12-remo-saved-error-head.md).
const SAVED_WEBP: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/robot-saved.webp"));
const SAVED_WEBP_CODINGS: Codings = codings!(SAVED_WEBP, "robot-saved.webp");
/// remo by a warning sign, in the box of a page that cannot start (the same design).
const ERROR_WEBP: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/robot-error.webp"));
const ERROR_WEBP_CODINGS: Codings = codings!(ERROR_WEBP, "robot-error.webp");
/// remo peeking over the one window's corner
/// (docs/design/2026-11-12-bar-name-and-marks.md).
const PEEKING_WEBP: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/robot-peeking.webp"));
const PEEKING_WEBP_CODINGS: Codings = codings!(PEEKING_WEBP, "robot-peeking.webp");
/// The notices of every third-party crate the proxy and the bundle compile
/// in (RD-1 of docs/audit/2026-11-06-release-review/), which the page's
/// About links to: written by tools/third_party_notices.py, held to
/// Cargo.lock by make check.
const NOTICES: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/third-party-notices.txt"));
const NOTICES_CODINGS: Codings = codings!(NOTICES, "third-party-notices.txt");
const WASM_JS: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/pkg/rdp_wasm.js"));
const WASM_JS_CODINGS: Codings = codings!(WASM_JS, "pkg/rdp_wasm.js");
const WASM_BG: &[u8] = include_bytes!(concat!(env!("REMO_ASSET_DIR"), "/pkg/rdp_wasm_bg.wasm"));
const WASM_BG_CODINGS: Codings = codings!(WASM_BG, "pkg/rdp_wasm_bg.wasm");

/// The page's Content-Security-Policy, computed by build.rs from the page
/// as embedded, its comment lines blanked (`page_policy` there; D-2 of
/// docs/audit/2026-10-30-full-review/).
const PAGE_CSP: &str = env!("REMO_PAGE_CSP");
/// Every other embedded file's: not to be framed (PX-2), which is all a
/// script, a wasm or a JSON needs of a policy.
const FRAMING_CSP: &str = "frame-ancestors 'none'";

/// Command-line flags of the proxy binary. `Clone` so that the start-up
/// check can take them to the thread its deadline is kept from
/// (`within_deadline`).
#[derive(Parser, Debug, Clone)]
#[command(
    name = "remo-proxy",
    about = "WebSocket-to-TCP proxy + web server for RDP",
    // This many flags are too many to read in declaration order, so they are
    // grouped by what they govern (`help_heading` per field) and sorted
    // inside each group: `next_display_order = None` is clap's switch for
    // alphabetical rather than declaration order.
    next_display_order = None,
    disable_help_flag = true,
    styles = clap::builder::Styles::styled()
        .header(clap::builder::styling::Style::new().bold())
        .literal(clap::builder::styling::Style::new().bold())
)]
pub struct Args {
    // An ordinary flag rather than clap's help action, which would print and
    // exit before the page could be narrowed. Which spelling was used decides
    // short or long help, so `main` reads that from the command line itself.
    // A `//` comment, since a doc comment's later paragraphs are `--help`'s
    // text (PX-18, DC-17).
    /// Print help (see more with '--help')
    #[arg(short = 'h', long = "help", action = clap::ArgAction::SetTrue)]
    pub help: bool,
    // An ordinary flag for the same reason: `main` prints the line the build
    // script made (`version_line`), with the commit, which clap's version
    // action cannot know.
    /// Print the version and the commit it was built from
    #[arg(short = 'V', long = "version", action = clap::ArgAction::SetTrue)]
    pub version: bool,

    /// Address to listen on
    ///
    /// Loopback by default: the relay is meant to sit behind an auth gateway
    /// on the same host, so anything that can reach this port skips
    /// authentication. Bind 0.0.0.0 only on purpose.
    #[arg(
        help_heading = "Listening",
        long,
        value_name = "ADDR",
        default_value = "127.0.0.1:8081"
    )]
    pub listen: SocketAddr,
    /// Directory to serve the page and its assets from
    ///
    /// For development. It replaces the embedded copies: a file the directory
    /// does not have is a 404, not the version compiled into the binary.
    #[arg(help_heading = "Listening", long = "static", value_name = "DIR")]
    pub static_dir: Option<String>,
    /// PEM certificate chain to serve HTTPS with
    ///
    /// Requires --tls-key. Serving over HTTPS gives the browser the secure
    /// origin the page needs before it connects at all, and WebCodecs' H.264
    /// decoder with it, without the http://localhost SSH tunnel.
    #[arg(
        help_heading = "Browser-facing TLS (the page's own origin)",
        long = "tls-cert",
        value_name = "PATH"
    )]
    pub tls_cert: Option<PathBuf>,
    /// PEM private key for --tls-cert: PKCS#8, PKCS#1 or SEC1, unencrypted
    #[arg(
        help_heading = "Browser-facing TLS (the page's own origin)",
        long = "tls-key",
        value_name = "PATH"
    )]
    pub tls_key: Option<PathBuf>,
    /// Host the browser may connect to
    ///
    /// Given as `name[:port]` or `ip[:port]` (IPv6 in brackets). Repeatable.
    /// A name is checked after DNS resolution and only reaches public
    /// addresses; use --allow-cidr for loopback, private or link-local
    /// ranges. With neither flag every target is refused. Give the port,
    /// 3389 for RDP: the relay checks only the first bytes each way, so a
    /// rule without one also reaches any service on the host that acts on
    /// what it is sent, whatever it answers, and every one that speaks TPKT
    /// as RDP does; each such rule is warned about at startup.
    #[arg(help_heading = "Access control", long = "allow", value_name = "HOST[:PORT]", value_parser = Rule::parse_host)]
    pub allow: Vec<Rule>,
    /// Network the browser may connect to
    ///
    /// Given as `net/len[:port]`, an IPv6 network in brackets, with a port
    /// or without (`[net/len]:port`, `[net/len]`). Repeatable. Give the port, 3389 for RDP: a network
    /// without one is every port of every host in it, and the relay checks
    /// only the first bytes each way, which leaves any service that acts on
    /// what it is sent, whatever it answers, and every one that speaks TPKT;
    /// each such rule is warned about at startup.
    #[arg(help_heading = "Access control", long = "allow-cidr", value_name = "CIDR[:PORT]", value_parser = Rule::parse_cidr)]
    pub allow_cidr: Vec<Rule>,
    /// Browser origin allowed to open /ws
    ///
    /// Given as `scheme://host[:port]`. Repeatable. Give it when the page is
    /// served from another origin than the one the browser addresses this
    /// proxy by. With none given, only a page from the proxy's own Host may
    /// connect, and with --tls-cert only an https one; a request without an
    /// Origin is refused either way.
    #[arg(help_heading = "Access control", long = "allowed-origin", value_name = "URL", value_parser = Origin::parse)]
    pub allowed_origin: Vec<Origin>,
    /// Proxy whose X-Forwarded-For names the client
    ///
    /// The address or network of a proxy in front of this one, as `ip` or
    /// `net/len`. Repeatable. With none given the header is ignored and every
    /// line names the peer that opened the connection, which is what a relay
    /// reached directly has to do: X-Forwarded-For is a request header, so
    /// whatever can reach the listener can write it. What it is believed for
    /// is the log and the count of a client's sessions under
    /// --max-sessions-per-client. No other check reads it, and no check is
    /// skipped because of it. Name the gateway rather than the network it
    /// sits on: every address named here can make up the clients it
    /// forwards for, and so spread their sessions past that ceiling.
    #[arg(help_heading = "Access control", long = "trusted-proxy", value_name = "IP|CIDR", value_parser = Cidr::parse)]
    pub trusted_proxy: Vec<Cidr>,
    /// Send the browser every step of the dial, failures included
    ///
    /// By default the browser is told where the proxy connected and how long
    /// it took, and of a failed dial only that the target was not allowed or
    /// is unavailable. With this flag it is sent the dial as the log has it,
    /// as it happens: the name looked up, the addresses it resolved to, each
    /// connect and the OS's reason it failed, and why a target was refused.
    /// That tells whoever can open a session what the allowlist's names
    /// resolve to and which of its addresses answer, which is what a port
    /// scan wants to learn. Give it where the users may see that. A name no
    /// --allow names for its port, which a rule of addresses for the port
    /// lets be looked up, is said resolved only once every address it
    /// resolved to is allowed, and refused only as matching no rule, so the
    /// flag tells neither what such a name resolves to nor whether it
    /// exists.
    #[arg(help_heading = "Access control", long = "show-dial-steps")]
    pub show_dial_steps: bool,
    /// Write the page's debug lines to the log, up to 200 a session
    ///
    /// The page's Logs can send its layout lines (the window's size, where
    /// the session bar was dropped and why), and its Statistics the numbers
    /// it shows, once or every 5 seconds, for a bug report from a phone.
    /// Without this flag the page shows no button that sends them, and any
    /// that come are ignored. With it, each is written at info, quoted and
    /// cut to 300 bytes, beside the session's other lines. They are text a
    /// client chose, so give it where the log's readers expect that.
    #[arg(help_heading = "Access control", long = "log-browser-debug")]
    pub log_browser_debug: bool,
    /// How many relay sessions may run at once
    ///
    /// Further upgrades are refused with 503 until a session ends. The
    /// default is meant for the handful of browsers behind one auth gateway,
    /// not for a crowd.
    #[arg(
        help_heading = "Limits and timeouts",
        long = "max-sessions",
        value_name = "N",
        default_value_t = DEFAULT_MAX_SESSIONS,
        value_parser = clap::value_parser!(u32).range(1..),
    )]
    pub max_sessions: u32,
    /// How many relay sessions one client address may hold at once (0: no ceiling)
    ///
    /// The address is the one the log blames: the peer, or the client a
    /// proxy named by --trusted-proxy forwards for. An IPv6 address is
    /// counted by its /64, the prefix of the link it is on, since its host
    /// may use any address in it. Across the Internet that is mostly one
    /// host or household, as an IPv4 NAT is one address. But where this
    /// proxy, or the gateway it trusts, sees a LAN's clients without NAT,
    /// every IPv6 client on one link counts as one client, while each IPv4
    /// address counts alone. An IPv6 address that embeds an IPv4 one,
    /// ::ffff:a.b.c.d, ::a.b.c.d or a translator's 64:ff9b::a.b.c.d, counts
    /// as that IPv4 address, and any other that starts with binary 000,
    /// such as ::1, as itself. Behind a gateway that is not named every
    /// visitor is one address, the gateway's, and this ceiling holds them
    /// all together. The refusal is a 503 before the upgrade, as
    /// --max-sessions refuses.
    #[arg(
        help_heading = "Limits and timeouts",
        long = "max-sessions-per-client",
        value_name = "N",
        default_value_t = 0
    )]
    pub max_sessions_per_client: u32,
    /// How many TCP connections the listener holds open at once [default: 8 × --max-sessions]
    ///
    /// At the ceiling it stops accepting, so further connections wait in the
    /// kernel's backlog rather than in this process. The default is eight per
    /// session slot: a browser loads the page over several connections and
    /// opens the websocket over one more. A connection that becomes a session
    /// holds its slot until the session ends, so set below --max-sessions it
    /// is this ceiling that decides how many sessions there can be.
    #[arg(
        help_heading = "Limits and timeouts",
        long = "max-connections",
        value_name = "N",
        value_parser = clap::value_parser!(u32).range(1..),
    )]
    pub max_connections: Option<u32>,
    /// Seconds a session may sit idle before the relay ends it, at most 604800 (7 days)
    ///
    /// Idle is no byte moving in either direction. There is no way to switch
    /// it off: a session nothing is using still costs two sockets and a task,
    /// and the relay has no way to tell a half-dead one apart from a quiet
    /// one. Raise it for deployments where a desktop is meant to sit
    /// untouched for longer than the default.
    #[arg(
        help_heading = "Limits and timeouts",
        long = "idle-timeout",
        value_name = "SECONDS",
        default_value_t = DEFAULT_IDLE_TIMEOUT.as_secs(),
        value_parser = clap::value_parser!(u64).range(1..=MAX_IDLE_TIMEOUT_SECS),
    )]
    pub idle_timeout: u64,
    /// Seconds to resolve the target and connect to it, at most 300 (5 minutes)
    ///
    /// The two together. Neither has a deadline of its own: the resolver
    /// decides how long a name that answers nothing takes, and an address
    /// that swallows the SYN is the kernel's timeout, minutes on Linux. Both
    /// are paid for with a session slot. The page gives the dial and the
    /// whole sign-in after it 30 seconds together, so a value near that
    /// leaves the sign-in no time, and one past it holds the session's slot
    /// after the page has given up and said it timed out. It also bounds
    /// the start-up reads of the --server-ca files, the system root bundle
    /// and the --tls-cert and --tls-key files.
    #[arg(
        help_heading = "Limits and timeouts",
        long = "connect-timeout",
        value_name = "SECONDS",
        default_value_t = DEFAULT_CONNECT_TIMEOUT.as_secs(),
        value_parser = clap::value_parser!(u64).range(1..=MAX_CONNECT_TIMEOUT_SECS),
    )]
    pub connect_timeout: u64,
    /// PEM file or directory of CAs the RDP server's certificate may chain to
    ///
    /// Sent to the browser on top of the system roots, as the anchors it
    /// checks the server against. Repeatable; a file may hold a chain, and
    /// a directory is read the way SSL_CERT_DIR is. Give it where the RDP
    /// servers carry a private CA's certificate. A self-signed server
    /// certificate is its own CA only when it is CA:FALSE and names the
    /// server in its subjectAltName; gnome-remote-desktop's is neither, so
    /// trust that one with --server-pin.
    #[arg(
        help_heading = "RDP-server TLS (what the browser is told to check)",
        long = "server-ca",
        value_name = "PATH"
    )]
    pub server_ca: Vec<PathBuf>,
    /// Tell the browser not to check the RDP server's certificate
    ///
    /// The certificate's chain, name and dates are not checked, only that
    /// the server signs the handshake with its key, so the browser cannot
    /// tell the server from anything else that answers on its address with
    /// a certificate of its own, and what it sends into that connection is
    /// its domain, user name and NTLM response. It is here for a test box
    /// whose certificate is not worth naming with --server-ca, and every
    /// session it opens says so in the log.
    #[arg(
        help_heading = "RDP-server TLS (what the browser is told to check)",
        long = "insecure-server-tls",
        conflicts_with = "server_ca"
    )]
    pub insecure_server_tls: bool,
    /// Trust the RDP server whose public key this is, and no other
    ///
    /// For a server with a self-signed certificate like the one
    /// gnome-remote-desktop makes for itself, which --server-ca refuses by
    /// name and by address alike. PIN is `sha256//<base64>`, the SHA-256 of
    /// the server's SubjectPublicKeyInfo (RFC 7469), or a PEM file holding
    /// the server's certificate. Repeatable. The key is what the browser
    /// checks: as in DANE-EE (RFC 7671), the certificate's name and dates
    /// are not, and with a pin given no other certificate is accepted. Where
    /// a pin is what would let a refused server in, the refusal names it:
    /// the page shows the refusal in full in its Logs, which the Details
    /// button under its card opens.
    #[arg(
        help_heading = "RDP-server TLS (what the browser is told to check)",
        long = "server-pin",
        value_name = "PIN",
        conflicts_with_all = ["server_ca", "insecure_server_tls"]
    )]
    pub server_pin: Vec<String>,
    /// Seconds one session may relay, or 0 for no cap; at most 2592000 (30 days)
    ///
    /// Counted from the relay's start, after the dial and the policy frame,
    /// which --connect-timeout and --idle-timeout bound. The cap holds however
    /// busy the session is. No cap is the default:
    /// hours at a desktop are what the relay is for, and --idle-timeout
    /// already ends the sessions nobody is using. Give it where a session is
    /// not meant to outlive the shift that opened it, so a tab left at a
    /// login screen, which keeps answering the server and so never goes idle,
    /// cannot hold a session slot for days.
    #[arg(
        help_heading = "Limits and timeouts",
        long = "max-session-duration",
        value_name = "SECONDS",
        default_value_t = 0,
        value_parser = clap::value_parser!(u64).range(0..=MAX_SESSION_DURATION_SECS),
    )]
    pub max_session_duration: u64,
    /// Seconds between websocket keepalive pings, or 0 for none; at most 3600
    ///
    /// On a still desktop no byte crosses the relay, so a stateful middlebox
    /// on the path -- a firewall, a TLS-inspecting proxy -- may
    /// drop the connection as idle and leave the browser the abnormal close
    /// 1006. A ping every interval keeps it warm, since the browser cannot
    /// ping itself. It is not session traffic: --idle-timeout still ends a
    /// session that moves no data for its whole window. Off by default; set
    /// it below the shortest idle window on the path.
    #[arg(
        help_heading = "Limits and timeouts",
        long = "keepalive-interval",
        value_name = "SECONDS",
        default_value_t = 0,
        value_parser = clap::value_parser!(u64).range(0..=MAX_KEEPALIVE_INTERVAL_SECS),
    )]
    pub keepalive_interval: u64,
}

impl Args {
    /// The target policy from --allow and --allow-cidr, in the order given.
    pub fn target_policy(&self) -> TargetPolicy {
        TargetPolicy::new(self.allow.iter().chain(&self.allow_cidr).cloned().collect())
    }

    /// How the browser is told to check the RDP server's certificate
    /// (PRX-09): against the system roots plus every --server-ca, by the key
    /// --server-pin names, or not at all when --insecure-server-tls says so.
    /// The files are read here so a path that is wrong stops the proxy at
    /// startup and not at the first session.
    ///
    /// # Errors
    ///
    /// The message names the `--server-ca` path or the `--server-pin` value
    /// and what went wrong with it: it could not be read, it holds no
    /// `CERTIFICATE` block, or a block in it is not a certificate.
    /// `--insecure-server-tls` reads no files and so never fails here; the
    /// flags conflict in clap, so this never has to choose between them.
    pub fn server_tls(&self) -> Result<ServerTls, String> {
        if self.insecure_server_tls {
            Ok(ServerTls::insecure())
        } else if !self.server_pin.is_empty() {
            ServerTls::pinning(&self.server_pin)
        } else {
            ServerTls::verifying(&self.server_ca)
        }
    }

    /// The origin policy from --allowed-origin; empty means the request's
    /// own Host is the only origin allowed, and with --tls-cert only over
    /// https (SEC-004). A --tls-cert without its --tls-key stops the
    /// binary before it listens, so it never serves under this policy.
    pub fn origin_policy(&self) -> OriginPolicy {
        let policy = OriginPolicy::new(self.allowed_origin.clone());
        if self.tls_cert.is_some() {
            policy.on_https_listener()
        } else {
            policy
        }
    }

    /// What one session may cost: the ceiling from --max-sessions and the
    /// idle timeout from --idle-timeout.
    pub fn session_limits(&self) -> SessionLimits {
        SessionLimits {
            sessions: ConcurrencyLimit::new(self.max_sessions as usize),
            idle_timeout: Duration::from_secs(self.idle_timeout),
            connect_timeout: Duration::from_secs(self.connect_timeout),
            // 0 is the flag's way of saying "no cap": every other value is
            // a deadline, and a deadline of zero would end each session as
            // it opened.
            max_session_duration: match self.max_session_duration {
                0 => None,
                secs => Some(Duration::from_secs(secs)),
            },
            dials: dial_limit(self.max_sessions as usize),
            frame_builds: frame_build_limit(self.max_sessions as usize),
            // 0 is the flag's way of saying "no keepalive"; every other
            // value is an interval.
            keepalive: match self.keepalive_interval {
                0 => None,
                secs => Some(Duration::from_secs(secs)),
            },
            show_dial_steps: self.show_dial_steps,
            log_browser_debug: self.log_browser_debug,
            clients: ClientLimit::new(self.max_sessions_per_client as usize),
        }
    }

    /// The connection ceiling from --max-connections, or, with the flag
    /// absent, one derived from --max-sessions so that an operator who
    /// raises the sessions does not have to raise this one too.
    pub fn connection_limit(&self) -> ConcurrencyLimit {
        let max = self
            .max_connections
            .unwrap_or_else(|| self.max_sessions.saturating_mul(CONNECTIONS_PER_SESSION));
        ConcurrencyLimit::new(max as usize)
    }
}

/// How many sessions run at once with no --max-sessions.
///
/// One browser opens one session, so this is the number of tabs the relay
/// serves at the same time; the point is that it is a number at all.
pub const DEFAULT_MAX_SESSIONS: u32 = 64;

/// Connections the default ceiling leaves per session slot.
///
/// A browser loads the page over several connections (six per origin is the
/// usual browser limit) and opens the websocket over one more, so the
/// connection ceiling has to sit above the session one or page loads would
/// queue behind sessions.
pub const CONNECTIONS_PER_SESSION: u32 = 8;

/// How long a session may sit with no byte moving when --idle-timeout is
/// not given (PRX-06).
///
/// A live RDP session is rarely quiet for this long: the server keeps
/// drawing, and even an untouched desktop has a clock. Ten minutes of
/// nothing therefore means the browser is gone in a way that left no close
/// frame behind (a lid closed, a NAT mapping dropped without an RST), and
/// the session holds a task and both sockets until this ends it. It is also
/// what ends a session whose peer never says anything at all: the relay
/// reads nothing of what it carries, so no step before it has a deadline
/// of its own (the browser's login runs under core's `CONNECT_TIMEOUT`).
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(600);

/// The largest --idle-timeout, a week. The point of the ceiling is that
/// `Instant + Duration` panics on overflow, so the flag may not name a
/// deadline the clock cannot hold; a week is already far past any value
/// that means "end sessions nobody is using".
pub const MAX_IDLE_TIMEOUT_SECS: u64 = 7 * 24 * 60 * 60;

/// The largest --keepalive-interval, an hour. The relay arms the keepalive
/// as `interval_at(Instant::now() + period, period)`, an `Instant +
/// Duration` that panics on overflow (the reason the other timeouts are
/// bounded), and a ping spaced wider than an hour keeps no middlebox warm
/// that an hour would not (`docs/design/2026-10-19-websocket-keepalive.md`).
pub const MAX_KEEPALIVE_INTERVAL_SECS: u64 = 60 * 60;

/// How long resolving the target and connecting to it may take together
/// with no --connect-timeout (PRX-08).
///
/// The relay dials one host on the operator's own network, so a target that
/// is up answers in milliseconds; ten seconds leaves room for a resolver
/// that has to ask upstream. What it bounds is the other case: a name that
/// resolves to nothing and an address that swallows the SYN both take far
/// longer than any client is waiting for (the kernel alone retries for about
/// two minutes), and each of those waits holds a slot of --max-sessions, so
/// the browser is better told to try again.
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The largest --connect-timeout, five minutes. A ceiling is needed at all
/// because `tokio::time::timeout` computes `Instant + Duration`, which
/// panics on overflow, and five minutes is where it sits because past that
/// the flag no longer bounds anything the kernel does not bound already.
///
/// A session's dial gets nothing out of most of it: the upgrade comes
/// before the dial, so the page's login deadline, core's 30 s
/// `CONNECT_TIMEOUT` (WASM-14), takes in the dial and the whole sign-in
/// after it, and a dial still running past it holds the session's slot, the
/// client's count and a dial slot for a page that has given up (R2-18,
/// `docs/audit/2026-11-06-release-review/`). The ceiling stays for the
/// flag's other use, the start-up reads of `--server-ca`, the system roots
/// and the HTTPS identity, where a slow mount may want longer; the help and
/// the README say what a session's dial can use.
pub const MAX_CONNECT_TIMEOUT_SECS: u64 = 5 * 60;

/// The largest --max-session-duration, 30 days, and the reason there is a
/// ceiling at all is the one the other timeouts have: the relay turns the
/// value into `Instant + Duration`, which panics on overflow. A month is
/// past any shift a cap on a session is meant to describe, and a
/// deployment that wants longer wants no cap, which is what 0 is for.
pub const MAX_SESSION_DURATION_SECS: u64 = 30 * 24 * 60 * 60;

/// The most resolve-and-connect attempts the relay keeps in flight at once,
/// whatever --max-sessions says (PRX-08).
///
/// A dial that is resolving a name is `getaddrinfo` on a thread of tokio's
/// blocking pool, 512 threads shared with everything else in the process,
/// and no deadline can take that thread back: dropping the future leaves
/// the closure to run to its end. So the ceiling on dials has to hold even
/// when it is --connect-timeout and not the resolver that ends the wait,
/// and it has to stay well under the pool, because a relay whose resolver
/// is hanging must not stall every other `spawn_blocking` in the process.
pub const MAX_DIALS_IN_FLIGHT: usize = 128;

/// The ceiling on dials for a relay that runs at most `sessions` sessions:
/// one dial per session slot, since a session dials once, and never more
/// than `MAX_DIALS_IN_FLIGHT` however many sessions the operator asked for.
pub fn dial_limit(sessions: usize) -> ConcurrencyLimit {
    ConcurrencyLimit::new(sessions.min(MAX_DIALS_IN_FLIGHT))
}

/// The most policy frames the relay builds at once, whatever --max-sessions
/// says (the BT-P4 follow-up of `docs/audit/2026-10-10-browser-tls.md`).
///
/// A build reads the system root bundle on a thread of tokio's blocking
/// pool, and no deadline takes that thread back from a file that never
/// answers, a FIFO or a hung mount: dropping the wait leaves the read to run
/// to its end. So builds have a ceiling of their own, apart from the dials'
/// (`MAX_DIALS_IN_FLIGHT`), and the two together leave most of the pool's
/// 512 threads to everything else: builds stuck on a hung mount cannot take
/// the threads the dials' `getaddrinfo` needs.
pub const MAX_FRAME_BUILDS_IN_FLIGHT: usize = 128;

/// The ceiling on policy frame builds for a relay that runs at most
/// `sessions` sessions: one per session slot, since a session builds once,
/// and never more than `MAX_FRAME_BUILDS_IN_FLIGHT`.
pub fn frame_build_limit(sessions: usize) -> ConcurrencyLimit {
    ConcurrencyLimit::new(sessions.min(MAX_FRAME_BUILDS_IN_FLIGHT))
}

/// What one relay session is allowed to cost: how many may run at once
/// (PRX-05), how long one may sit idle before the relay ends it (PRX-06)
/// and how long one may last at all (PRX-20).
#[derive(Clone, Debug)]
pub struct SessionLimits {
    /// The ceiling on sessions running at the same time.
    pub sessions: ConcurrencyLimit,
    /// How long neither direction may move a byte before the session ends.
    pub idle_timeout: Duration,
    /// How long resolving the target and connecting to it may take
    /// together before the session ends.
    pub connect_timeout: Duration,
    /// How long one session may last however busy it is, or `None` for no
    /// cap (PRX-20).
    pub max_session_duration: Option<Duration>,
    /// The ceiling on dials in flight, counted apart from `sessions`
    /// because a dial outlives the session that started it: the deadline
    /// ends the session's wait, and the resolver's thread keeps going
    /// (PRX-08).
    pub dials: ConcurrencyLimit,
    /// The ceiling on policy frame builds in flight, counted apart from
    /// `sessions` for the reason `dials` is: a build given up on at
    /// --idle-timeout keeps its thread until the read under it returns.
    pub frame_builds: ConcurrencyLimit,
    /// How often the relay sends a websocket keepalive ping to the browser,
    /// or `None` for none (`docs/design/2026-10-19-websocket-keepalive.md`).
    /// A ping is not activity, so it does not reset `idle_timeout`.
    pub keepalive: Option<Duration>,
    /// Whether the browser is sent every step of the dial as it happens,
    /// failures included (--show-dial-steps), or only where the relay
    /// connected, which PRX-02 allows
    /// (`docs/design/2026-10-19-connect-details.md`).
    pub show_dial_steps: bool,
    /// Whether the relay writes the page's debug lines to the log
    /// (--log-browser-debug,
    /// `docs/design/2026-10-28-debug-lines-to-the-proxy.md`).
    pub log_browser_debug: bool,
    /// The ceiling on sessions one client address holds at once, or none
    /// (`docs/design/2026-10-25-sessions-per-client.md`, DEC-042).
    pub clients: ClientLimit,
}

impl Default for SessionLimits {
    /// The limits an unconfigured relay runs with.
    fn default() -> Self {
        Self {
            sessions: ConcurrencyLimit::default(),
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            max_session_duration: None,
            dials: dial_limit(DEFAULT_MAX_SESSIONS as usize),
            frame_builds: frame_build_limit(DEFAULT_MAX_SESSIONS as usize),
            keepalive: None,
            show_dial_steps: false,
            log_browser_debug: false,
            clients: ClientLimit::none(),
        }
    }
}

/// The line the binary starts with: what a session is held to, as the
/// flags set it. Each optional clause is named only when it is on, so the
/// line says what a session actually meets.
pub fn startup_line(connections: &ConcurrencyLimit, limits: &SessionLimits) -> String {
    // What the line says is what a session is held to (PRX-20).
    let capped = match limits.max_session_duration {
        Some(max) => format!(", and after {max:?} however busy"),
        None => String::new(),
    };
    // The ping keeps an idle connection warm across a middlebox but is not
    // counted as data, so the idle timeout before it is unaffected
    // (`docs/design/2026-10-19-websocket-keepalive.md`).
    let kept = match limits.keepalive {
        Some(interval) => format!(", pinging an idle browser every {interval:?}"),
        None => String::new(),
    };
    // The operator should read here that PRX-02's oracle is open to the
    // browser, since nothing else at startup says so.
    let steps = if limits.show_dial_steps {
        ", sending the browser every dial step"
    } else {
        ""
    };
    // A client's text in the log, which PRX-13 otherwise keeps out.
    let debug = if limits.log_browser_debug {
        format!(", logging up to {MAX_DEBUG_LINES} debug lines a session from the browser")
    } else {
        String::new()
    };
    // What the per-client ceiling is keyed on, so an operator who set it
    // behind a gateway not named trusted reads that every visitor is one
    // address (docs/design/2026-10-25-sessions-per-client.md, 4), and that
    // an IPv6 client is its /64 (`client_key`).
    let per_client = match limits.clients.max() {
        Some(max) => format!(
            ", {max} of them for one client address (the peer, or the client a trusted proxy \
             forwards for), an IPv6 one counted by its /64"
        ),
        None => String::new(),
    };
    format!(
        "at most {} concurrent connections and {} sessions{per_client}, each given {:?} to reach \
         its target and ended after {:?} without data{capped}{kept}{steps}{debug}",
        connections.max(),
        limits.sessions.max(),
        limits.connect_timeout,
        limits.idle_timeout
    )
}

/// A ceiling on the sessions one client address holds at once
/// (`docs/design/2026-10-25-sessions-per-client.md`, DEC-042), keyed on the
/// address the log blames: the peer, or the client a trusted proxy forwards
/// for, which makes this the one check that reads the forwarded header; an
/// IPv6 address is counted by its /64, or as the IPv4 address it carries
/// (`client_key`). A trusted proxy that lies can only spread its own
/// sessions over addresses it invents, under the process-wide ceiling,
/// which stands. `None` is no ceiling, the default. The count is a map
/// from key to sessions; a session takes its count with its slot and gives
/// it back when its task returns, as the slot is.
#[derive(Clone, Debug, Default)]
pub struct ClientLimit {
    max: Option<usize>,
    held: Arc<ClientCounts>,
}

/// The sessions each client holds right now, by `client_key`, shared by a
/// ceiling and the permits it gave out.
type ClientCounts = Mutex<HashMap<ClientKey, usize>>;

/// What one client's sessions are counted under (`client_key`): a network,
/// its address with every bit past `prefix` cleared, written as the address
/// alone when it is one address, so that a refusal can say what it counted
/// (Q1-12, `docs/audit/2026-11-06-release-review/`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ClientKey {
    network: IpAddr,
    prefix: u8,
}

impl ClientKey {
    /// `ip` alone, all of its bits.
    fn address(ip: IpAddr) -> Self {
        let prefix = match ip {
            IpAddr::V4(_) => 32,
            IpAddr::V6(_) => 128,
        };
        Self {
            network: ip,
            prefix,
        }
    }
}

impl std::fmt::Display for ClientKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if *self == Self::address(self.network) {
            write!(f, "{}", self.network)
        } else {
            write!(f, "{}/{}", self.network, self.prefix)
        }
    }
}

/// What a client's sessions are counted under: an IPv4 address as it is,
/// an IPv6 one that embeds an IPv4 address as that address
/// (`embedded_ipv4`), any other that starts with binary 000 as it is, and
/// every other IPv6 address by its /64 (R1-70 and Q3-01,
/// `docs/audit/2026-11-06-release-review/`). The low 64 bits of an IPv6
/// address outside ::/3 are the interface identifier its host chooses
/// (RFC 4291 2.5.4) and may change at will (RFC 8981's temporary
/// addresses), so a host may use every address of its /64. Counting the
/// whole address let one client spread its sessions past the ceiling over
/// as many of them. The /64 is the prefix of a whole link, though, shared
/// by every interface on it (2.5.1): across the Internet that is mostly
/// one host or household, as an IPv4 NAT is one address, but where the
/// proxy, or the gateway it trusts, sees a LAN's clients without NAT,
/// every IPv6 client of one link is one client, while each IPv4 address
/// counts alone (Q2-04). Under ::/3 RFC 4291 2.5.4 gives the low bits no
/// such structure, and the addresses that embed an IPv4 one are there
/// (2.5.5), so a /64 held every IPv4 client a translator writes as
/// 64:ff9b::a.b.c.d. The log still names the address itself.
fn client_key(client: IpAddr) -> ClientKey {
    let v6 = match policy::canonical(client) {
        IpAddr::V6(v6) => v6,
        v4 @ IpAddr::V4(_) => return ClientKey::address(v4),
    };
    if let Some(v4) = embedded_ipv4(v6) {
        return ClientKey::address(IpAddr::V4(v4));
    }
    let bits = u128::from(v6);
    if bits >> 125 == 0 {
        // Binary 000: no 64-bit interface identifier to set apart.
        return ClientKey::address(IpAddr::V6(v6));
    }
    ClientKey {
        network: IpAddr::V6(Ipv6Addr::from(bits & (u128::MAX << 64))),
        prefix: 64,
    }
}

/// The IPv4 address `v6` embeds, in the two forms whose place for it is
/// fixed, IPv4-mapped ones having been read as theirs by
/// `policy::canonical`: an IPv4-compatible address, `::a.b.c.d` (RFC 4291
/// 2.5.5.1, deprecated, whose IPv4 address is a global unicast one, so
/// never in 0.0.0.0/8, where `::` and `::1` are), and one under RFC 6052's
/// Well-Known Prefix, `64:ff9b::a.b.c.d` (2.1, in 2.2's /96 layout), which
/// a stateless translator gives every IPv4 client it carries to an IPv6
/// listener (SIIT-DC, RFC 7755). A network-specific prefix of the
/// translator's own, RFC 8215's local-use 64:ff9b:1::/48 included, puts the
/// IPv4 address where its length says, which the proxy cannot know.
fn embedded_ipv4(v6: Ipv6Addr) -> Option<Ipv4Addr> {
    let [.., a, b, c, d] = v6.octets();
    match v6.segments() {
        [0, 0, 0, 0, 0, 0, _, _] if a != 0 => Some(Ipv4Addr::new(a, b, c, d)),
        [0x64, 0xff9b, 0, 0, 0, 0, _, _] => Some(Ipv4Addr::new(a, b, c, d)),
        _ => None,
    }
}

impl ClientLimit {
    /// A ceiling of `max` sessions for one address; 0 is none.
    pub fn new(max: usize) -> Self {
        Self {
            max: (max > 0).then_some(max),
            held: Arc::default(),
        }
    }

    /// No ceiling.
    pub fn none() -> Self {
        Self::default()
    }

    /// The ceiling, or `None` for none.
    pub fn max(&self) -> Option<usize> {
        self.max
    }

    /// One session for `client`, or `Err(max)` when it holds that many
    /// already, counted under its key: its /64 for most IPv6 addresses
    /// (`client_key`). Never waits, as `ConcurrencyLimit::try_acquire` does
    /// not.
    pub fn try_acquire(&self, client: IpAddr) -> Result<ClientPermit, usize> {
        let Some(max) = self.max else {
            return Ok(ClientPermit { held: None });
        };
        let key = client_key(client);
        // The map is sound at every point a holder could have panicked, so
        // a poisoned lock is taken as it is rather than ending the relay.
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let count = held.entry(key).or_insert(0);
        if *count >= max {
            return Err(max);
        }
        *count += 1;
        Ok(ClientPermit {
            held: Some((key, Arc::clone(&self.held))),
        })
    }
}

/// A client's session, counted against its ceiling while it lives, under
/// the key it was counted by; `held` is `None` under no ceiling.
#[derive(Debug)]
pub struct ClientPermit {
    held: Option<(ClientKey, Arc<ClientCounts>)>,
}

impl Drop for ClientPermit {
    fn drop(&mut self) {
        let Some((client, held)) = self.held.take() else {
            return;
        };
        let mut held = held.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(count) = held.get_mut(&client) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                held.remove(&client);
            }
        }
    }
}

/// A ceiling on how many of something run at once (PRX-05): a `Semaphore`
/// plus the maximum it was built with, so a refusal can say how many are in
/// use. The relay keeps two of them, one for relay sessions and one for the
/// connections a listener accepts.
///
/// Nothing in front of the relay authenticates the client, and both are paid
/// for out of the same file descriptor table: a session costs a task with a
/// 32 KiB read buffer and a socket out of this host; a connection costs a
/// task, a descriptor and, on the HTTPS listener, the TLS state before it
/// has said anything at all. Without a ceiling one page opening sockets in a loop walks the
/// process into descriptor exhaustion, which takes the sessions of everyone
/// else with it.
///
/// A session permit is taken before the upgrade, so a refusal is an HTTP
/// status and costs no session, and held until the session task returns; a
/// connection permit is taken before the accept and held until the
/// connection is over, which for a connection the browser upgrades is the
/// end of the session it became (`ConnectionPermit`).
#[derive(Clone, Debug)]
pub struct ConcurrencyLimit {
    permits: Arc<Semaphore>,
    max: usize,
}

impl ConcurrencyLimit {
    /// A ceiling of `max` at once. A `max` above tokio's
    /// `Semaphore::MAX_PERMITS` is clamped to it rather than panicking, so
    /// `max()` is what this will really allow and not what was asked for;
    /// no flag can reach that number, and neither ceiling is meant to be
    /// set anywhere near it.
    pub fn new(max: usize) -> Self {
        // Semaphore::new panics above MAX_PERMITS; the flag cannot reach
        // that, but this type is public and a caller could.
        let max = max.min(Semaphore::MAX_PERMITS);
        Self {
            permits: Arc::new(Semaphore::new(max)),
            max,
        }
    }

    /// The configured maximum.
    pub fn max(&self) -> usize {
        self.max
    }

    /// How many could start right now.
    pub fn available(&self) -> usize {
        self.permits.available_permits()
    }

    /// One slot, or `None` when they are all taken. Never waits: a client
    /// that has to queue is better told so than left hanging on an upgrade
    /// that may never complete.
    pub fn try_acquire(&self) -> Option<OwnedSemaphorePermit> {
        Arc::clone(&self.permits).try_acquire_owned().ok()
    }

    /// One slot, waiting for one to come back when they are all taken. The
    /// accept loops wait here, which is the backpressure: the kernel's
    /// backlog holds the connections this process is not ready to pay for.
    /// `None` means the semaphore was closed, which nothing here does.
    pub async fn acquire(&self) -> Option<OwnedSemaphorePermit> {
        Arc::clone(&self.permits).acquire_owned().await.ok()
    }
}

impl Default for ConcurrencyLimit {
    /// The session ceiling an unconfigured relay runs with. The connection
    /// ceiling is not this one: it is derived from it, in
    /// `Args::connection_limit`.
    fn default() -> Self {
        Self::new(DEFAULT_MAX_SESSIONS as usize)
    }
}

/// One accepted connection's slot of the connection ceiling, carried in the
/// request extensions so a handler can keep it past the point where the
/// connection future returns (PRX-05).
///
/// hyper's upgradeable connection future resolves as soon as the connection
/// is upgraded and hands the socket to the upgrade (hyper 1.12.0
/// `upgrade::on`), so the accept loop's own hold on the permit ends at the
/// upgrade while the descriptor lives on as a relay session. The permit is
/// an `Arc` for that: the accept task and the session task each hold one,
/// and the slot comes back when the last of them is done. Without the
/// handover `--max-connections` would bound only the connections that never
/// became sessions, and the descriptor budget an operator computes from it
/// would be short by one connection -- and one target socket -- per session.
#[derive(Clone, Debug)]
struct ConnectionPermit(
    // Held for its `Drop` and never read, which is what dead_code sees: the
    // slot comes back when the last clone of the permit goes away.
    #[allow(dead_code, reason = "held for its Drop, never read")] Arc<OwnedSemaphorePermit>,
);

/// How a failed read from the browser ends the session (PX-8, inventory
/// 2026-10-17): a connection that broke under the read is a browser gone
/// (a tab killed, a network lost), one that ended without a close frame a
/// browser that left, and only the rest, a frame over the bound or one that
/// is not a websocket frame, is the browser's fault.
///
/// On the HTTPS listener a connection that ended in order, with no
/// close_notify before it, reaches tungstenite as rustls's `UnexpectedEof`
/// and not as the end of the stream it is on the plain listener, so it is
/// a browser that left there too (R2-16,
/// `docs/audit/2026-11-06-release-review/`). RFC 8446 6.1 has the sender
/// owe the alert, and says only that a receiver of a TCP end without one
/// cannot know it has all the data; what that costs is the application's
/// to judge. Here nothing: the websocket has framing of its own, so such an
/// end cuts nothing short that the relay could miss. The proxy's own side
/// sends its alert (`ClosingTls`, Q3-03).
fn browser_read_failed(e: &axum::Error) -> SessionEnd {
    use tungstenite::error::{Error, ProtocolError};
    match std::error::Error::source(e).and_then(|inner| inner.downcast_ref::<Error>()) {
        Some(Error::Io(io)) if io.kind() == ErrorKind::UnexpectedEof => SessionEnd::BROWSER_ENDED,
        Some(Error::Io(_) | Error::ConnectionClosed | Error::AlreadyClosed) => {
            SessionEnd::BROWSER_GONE
        }
        Some(Error::Protocol(ProtocolError::ResetWithoutClosingHandshake)) => {
            SessionEnd::BROWSER_ENDED
        }
        _ => SessionEnd::BROWSER_FAILED,
    }
}

/// Close code sent when the relay itself refuses the request: policy
/// violation, RFC 6455 section 7.4.1. It covers everything the browser got
/// wrong: before the dial, a page from an older build (BT-W3), a missing or
/// malformed target and one the allowlist does not hold; after it, a target
/// no policy frame can name, and a frame the relay cannot carry or that is
/// not RDP's, whatever the target has said by then. The reason that goes
/// with it is fixed, so the browser learns why it was refused and nothing
/// about the address (PRX-02, PRX-18).
///
/// A registered code and not one from the 4xxx private range because this
/// is what the browser reads: `CloseEvent.code` is all a page gets, and a
/// page that does not know this relay still shows the right thing for 1008.
pub const CLOSE_POLICY_VIOLATION: u16 = 1008;

/// Close code sent when the target leg failed: internal error, RFC 6455
/// section 7.4.1. It covers a dial that failed, a target that is not RDP
/// (its first byte is not a TPKT's), one that closed before its first byte,
/// a session lost under a read from or a write to the target (PRX-08,
/// PRX-18), and the two failures of the relay's own that are nobody's
/// request, a policy with no root to send and one that cannot be sent: the
/// frame cannot carry it, or its build did not return in time.
/// It is never sent for something the browser itself did: the relay tried
/// the target, and the target or the relay's own policy is what went
/// wrong.
///
/// One code for all of them on purpose: a browser that could tell a refused
/// port from a filtered one from a name that does not resolve would have a
/// scanner for whatever the relay can reach (PRX-02).
pub const CLOSE_UPSTREAM_FAILED: u16 = 1011;

/// Close code sent when a session that ran ends without either side
/// failing: normal closure, RFC 6455 section 7.4.1. Without it the page
/// only ever sees the abnormal 1006 that a dropped socket produces and
/// cannot tell a finished session from a lost one -- and a failed session
/// closed with it would be the same confusion the other way round, so the
/// reasons below are the only four that carry it (PRX-18).
pub const CLOSE_SESSION_ENDED: u16 = 1000;

/// The largest websocket message the relay reads from a browser.
///
/// Every message the page sends is one PDU's TLS records, written straight
/// to the RDP server, and the bound is `remo_tls::MAX_RELAY_MESSAGE`,
/// defined once there because the browser's test that one PDU's records fit
/// cannot see this crate: a TPKT frame carries its total length in 16 bits
/// (MS-RDPBCGR 2.2.1, RFC 1006 section 6), so 65,535 bytes is the largest
/// PDU, as four TLS records with their framing, plus the slack the relay
/// always had. The slack is there because this is a memory bound and not a
/// protocol check: the relay does not parse what it forwards, so it should
/// not end a session over a few bytes of framing. Without the bound
/// tungstenite lets one connection buffer its 64 MiB default before the
/// relay sees a byte (PRX-04).
pub const MAX_WS_MESSAGE: usize = remo_tls::MAX_RELAY_MESSAGE;

/// How much the websocket layer reads from the browser's socket at a time:
/// the 4 KiB chunk tungstenite read in up to 0.24. Since 0.25 the buffer is
/// set here and eagerly allocated, 128 KiB by default, which would cost
/// every session that much for the direction that carries input and small
/// TLS records. Reading in small chunks also leaves a frame over
/// `MAX_WS_MESSAGE` mostly unread in the socket when the relay refuses it,
/// so the browser's side ends in a reset after the close frame, as
/// `a_message_past_the_bound_is_rejected` holds; with 128 KiB the whole frame
/// could already be in the buffer and the end came as a clean one or a reset
/// by timing.
const WS_READ_BUFFER: usize = 4 * 1024;

/// How much the websocket layer gathers before it writes to the browser's
/// socket: tungstenite's own default, named here because the bound below is
/// counted from it.
const WS_WRITE_BUFFER: usize = 128 * 1024;

/// The most the websocket layer may hold for a browser (BT-P2).
///
/// tungstenite's default is no bound at all, and every ping a browser sends
/// queues a pong while the browser's socket would block, so one that pings
/// and never reads grew the relay's memory at link rate for as long as
/// `--idle-timeout`, which pings do not reset, gave it. The bound has to
/// take, on top of what is gathered before a write, the largest message the
/// relay sends, the policy frame at up to `remo_tls::MAX_FRAME`, and a
/// relay frame (`READ_CHUNK`, under `MAX_WS_MESSAGE`) besides, so a browser
/// that reads never comes near it: tungstenite asks for at least one message
/// more than it gathers. What reaches it is a browser that reads nothing
/// while it makes the relay queue. Past it tungstenite drops a pong rather
/// than queue it, and refuses a frame, which ends the session as `browser
/// side failed`.
const MAX_WS_WRITE_BUFFER: usize = WS_WRITE_BUFFER + remo_tls::MAX_FRAME + MAX_WS_MESSAGE;

/// The startup warning for a bind address that is not one interface but all
/// of them (`0.0.0.0` or `::`). Under the deployment model only the gateway
/// should reach the relay; a wildcard bind hands the unauthenticated relay to
/// every host that can route to this one, so the operator is told at the
/// moment the choice takes effect. A specific non-loopback address is a
/// deliberate choice and gets no warning. `::ffff:0.0.0.0` is read as the
/// `0.0.0.0` it maps, since Linux binds it to every IPv4 interface (PX-7).
pub fn unspecified_bind_warning(addr: SocketAddr) -> Option<String> {
    policy::canonical(addr.ip()).is_unspecified().then(|| {
        format!(
            "listening on every interface ({addr}): anything that reaches this port \
             bypasses the auth gateway; bind 127.0.0.1 unless that is intended"
        )
    })
}

/// Whether to serve plain HTTP or HTTPS, decided from the --tls-* pair.
#[derive(Debug, PartialEq, Eq)]
pub enum TlsChoice {
    /// Neither flag was given: serve plain HTTP. Only a loopback bind is a
    /// secure origin then, so the page's `VideoDecoder` and, since the
    /// WASM-03 fix, the whole session work over a tunnel and nowhere else.
    /// Something in front of this process is expected to terminate TLS.
    Http,
    /// Both flags were given: serve HTTPS with this certificate chain and
    /// key, in that order (`--tls-cert`, then `--tls-key`). Neither file
    /// has been read yet -- `load_identity` does that -- so this says what
    /// was asked for and not that it will work.
    Https(PathBuf, PathBuf),
}

/// HTTPS needs both the certificate and its key; one without the other is a
/// mistake worth stopping for rather than silently falling back to HTTP.
///
/// Falling back would be the dangerous direction: an operator who asked for
/// HTTPS and got HTTP serves the login page, and therefore the password,
/// over plaintext without being told.
///
/// # Errors
///
/// A static message naming the flag that was missing, for the binary to
/// print before it exits.
pub fn resolve_tls(cert: Option<PathBuf>, key: Option<PathBuf>) -> Result<TlsChoice, &'static str> {
    match (cert, key) {
        (Some(c), Some(k)) => Ok(TlsChoice::Https(c, k)),
        (None, None) => Ok(TlsChoice::Http),
        (Some(_), None) => Err("--tls-cert was given without --tls-key"),
        (None, Some(_)) => Err("--tls-key was given without --tls-cert"),
    }
}

/// The HTTPS listener's certificate chain and private key, as
/// [`load_identity`] read them from `--tls-cert` and `--tls-key`.
///
/// The proxy's own type, as [`TlsAcceptor`] is, so that its public API names
/// no TLS library's and the next change of stack does not break it again
/// (`docs/design/2026-09-30-proxy-tls.md`). `Debug` names the two files and
/// counts the certificates, and never shows the key.
pub struct Identity {
    cert: PathBuf,
    key: PathBuf,
    chain: Vec<CertificateDer<'static>>,
    private_key: PrivateKeyDer<'static>,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity")
            .field("cert", &self.cert)
            .field("key", &self.key)
            .field("certificates", &self.chain.len())
            .finish_non_exhaustive()
    }
}

/// Load a PEM certificate chain and private key for the browser-facing
/// HTTPS listener. This is not the policy the proxy sends the browser for
/// checking the RDP server's certificate, which is [`ServerTls`].
///
/// Both files are PEM. The chain gives every `CERTIFICATE` block, leaf
/// first. The key is the first private key in its file, in any of the three
/// encodings a PEM key comes in (decision 8 of the proxy TLS design): PKCS#8
/// (`BEGIN PRIVATE KEY`, RFC 5958), which is what `make cert` writes, PKCS#1
/// (`BEGIN RSA PRIVATE KEY`, RFC 8017 appendix A.1.2) and SEC1 (`BEGIN EC
/// PRIVATE KEY`, RFC 5915). An encrypted key is refused rather than asked a
/// passphrase for, and so is a key in DER. Whether the key belongs to the
/// certificate is [`tls_acceptor`]'s to check.
///
/// # Errors
///
/// The message names the file and the reason: it could not be read, it
/// holds no `CERTIFICATE` block (a certificate in DER among other things,
/// MAC-02), a block is not base64, or the key file holds no private key the
/// listener can read, an encrypted one said to be one.
pub fn load_identity(cert: &Path, key: &Path) -> Result<Identity, String> {
    let cert_pem = std::fs::read(cert).map_err(|e| format!("read {}: {e}", cert.display()))?;
    let key_pem = std::fs::read(key).map_err(|e| format!("read {}: {e}", key.display()))?;
    let mut chain = Vec::new();
    for block in CertificateDer::pem_slice_iter(&cert_pem) {
        chain.push(block.map_err(|e| format!("load a certificate from {}: {e}", cert.display()))?);
    }
    if chain.is_empty() {
        return Err(format!(
            "{} holds no CERTIFICATE block: --tls-cert takes a PEM certificate chain",
            cert.display()
        ));
    }
    let private_key = listener_key(&key_pem).map_err(|why| format!("{}: {why}", key.display()))?;
    Ok(Identity {
        cert: cert.to_path_buf(),
        key: key.to_path_buf(),
        chain,
        private_key,
    })
}

/// The first private key in a PEM file, or why there is none the listener
/// can read.
fn listener_key(pem: &[u8]) -> Result<PrivateKeyDer<'static>, &'static str> {
    // Both ways a PEM key is encrypted say so in the clear, PKCS#8's label
    // (RFC 5958 section 3) and OpenSSL's traditional Proc-Type header (RFC
    // 1421 section 4.6.1.1), so the refusal can say what to do rather than
    // which block failed to parse.
    let encrypted = b"ENCRYPTED";
    if pem.windows(encrypted.len()).any(|w| w == encrypted) {
        return Err("the private key is encrypted; give --tls-key an unencrypted one");
    }
    PrivateKeyDer::from_pem_slice(pem)
        .map_err(|_| "holds no PEM private key: --tls-key takes PKCS#8, PKCS#1 or SEC1 in PEM")
}

/// Run `work` on a thread of its own and wait for it `deadline` and no
/// longer.
///
/// For the start-up reads of files the operator names, the `--server-ca`
/// files and the system bundle, which may be a FIFO or a hung mount that
/// never answers: the binary stops on a timeout as it does for any other
/// operator's mistake (PRX-19), and its exit ends the thread with it. A
/// thread and not the runtime's blocking pool, whose threads the runtime's
/// shutdown would wait for.
///
/// # Errors
///
/// `RecvTimeoutError::Timeout` when `work` has not returned by `deadline`;
/// the thread is left to finish, or never, on its own.
/// `RecvTimeoutError::Disconnected` when `work` panicked, whose message the
/// panic hook has already printed.
pub fn within_deadline<T, F>(
    deadline: Duration,
    work: F,
) -> Result<T, std::sync::mpsc::RecvTimeoutError>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (done, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(work());
    });
    answer.recv_timeout(deadline)
}

/// Bind the listener the process serves on, naming the address when it
/// cannot be had (PRX-19).
///
/// A port already in use is an operator's mistake, the same kind as a flag
/// pair that does not go together or a certificate file that is not there,
/// and it ends the process the same way: one line and exit(2), not a
/// panic's backtrace over a message the operator has to read `Os { code:
/// 98 }` out of.
///
/// # Errors
///
/// The message is `bind <addr>: <reason>`: the port is already in use, the
/// address belongs to no interface on this host, or the port is privileged
/// and the process is not.
pub async fn bind_listener(addr: SocketAddr) -> Result<TcpListener, String> {
    TcpListener::bind(addr)
        .await
        .map_err(|e| format!("bind {addr}: {e}"))
}

/// The HTTPS listener's TLS, built by [`tls_acceptor`] and handed to
/// [`serve_https`]: the proxy's own type around rustls's, so that its public
/// API names no TLS library's.
#[derive(Clone)]
pub struct TlsAcceptor(tokio_rustls::TlsAcceptor);

impl std::fmt::Debug for TlsAcceptor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TlsAcceptor").finish_non_exhaustive()
    }
}

/// Build the HTTPS listener's acceptor from a loaded identity (PRX-19).
///
/// rustls on the aws-lc-rs provider, which every native TLS in the
/// workspace is on (the browser's, `remo-tls`'s `web`, is ring): TLS 1.3
/// and 1.2 with ECDHE and AEAD suites only, and no ALPN, since both
/// listeners serve HTTP/1.1 alone (PRX-10). Separate from `serve_https` so a
/// refusal is an error the caller turns into a line before it binds, rather
/// than a panic inside the serving loop or, as under OpenSSL, a listener
/// that starts and fails every handshake.
///
/// # Errors
///
/// The message names both files and carries rustls's reason: the key does
/// not belong to the certificate, or it is not a key the provider can sign
/// with.
pub fn tls_acceptor(identity: Identity) -> Result<TlsAcceptor, String> {
    let Identity {
        cert,
        key,
        chain,
        private_key,
    } = identity;
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| format!("build the TLS acceptor: {e}"))?
    .with_no_client_auth()
    .with_single_cert(chain, private_key)
    .map_err(|e| {
        format!(
            "{} and {} make no TLS identity: {e}",
            cert.display(),
            key.display()
        )
    })?;
    Ok(TlsAcceptor(tokio_rustls::TlsAcceptor::from(Arc::new(
        config,
    ))))
}

/// One embedded asset's response.
///
/// `no-store` so a browser never keeps a copy: the JS glue and the .wasm must
/// come from the same build, and a cached copy of one of them breaks
/// WebAssembly instantiation with a LinkError. `no-cache` was not enough: a
/// back or forward navigation takes a `no-cache` page and its modules from
/// the HTTP cache without asking, which after a deploy ran the build before
/// it (measured in Chromium 156, 2026-10-20). No validator is sent, so a
/// revalidation was a full download anyway and `no-store` costs nothing.
///
/// `nosniff` and `frame-ancestors 'none'` because with `--tls-cert` there is
/// no gateway in front to add them (PX-2, inventory 2026-10-17): framed by
/// another origin, the page would take clicks and keys meant for that origin
/// into the remote desktop, and the Origin check cannot see it, since the
/// framed page's websocket is same-origin. Neither costs the page anything:
/// it is never framed and every asset has its type. The page itself goes out
/// with the policy build.rs made from it (`page_policy`, D-2 of
/// docs/audit/2026-10-30-full-review/): its own origin, its inline script
/// and style by their hashes, `'wasm-unsafe-eval'`, `data:` images for its
/// cursors, no plugins, no base, no form submission that navigates (RD-17
/// of docs/audit/2026-11-06-release-review/), no framing; a
/// Permissions-Policy stays the gateway's to choose. `tests/proxy_http.rs`
/// holds the header to the body.
///
/// The file goes as it is, its compressed copies in the response's
/// extensions (values a response carries inside the process, never sent)
/// for `send_accepted_coding`, which the embedded routes are layered with
/// and which swaps in the copy the request takes. `Vary` on every one, the
/// file as it is included, since what comes back depends on Accept-Encoding
/// whether or not the request sent it (RFC 9110 12.5.5).
fn serve_embedded(
    content_type: &'static str,
    file: Codings,
    policy: &'static str,
) -> Response<Body> {
    Response::builder()
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CONTENT_SECURITY_POLICY, policy)
        .header(header::VARY, "accept-encoding")
        .extension(file)
        .body(Body::from(Bytes::from_static(file.identity)))
        .unwrap()
}

async fn serve_index() -> impl IntoResponse {
    serve_embedded("text/html; charset=utf-8", INDEX_HTML_CODINGS, PAGE_CSP)
}

/// `text/javascript`, the type RFC 9239 section 6 registers, which makes
/// `application/javascript` obsolete.
fn serve_js(file: Codings) -> Response<Body> {
    serve_embedded("text/javascript; charset=utf-8", file, FRAMING_CSP)
}

async fn serve_wasm_js() -> impl IntoResponse {
    serve_js(WASM_JS_CODINGS)
}

async fn serve_input_mjs() -> impl IntoResponse {
    serve_js(INPUT_MJS_CODINGS)
}

async fn serve_store_mjs() -> impl IntoResponse {
    serve_js(STORE_MJS_CODINGS)
}

/// The service worker a streamed Save goes through
/// (docs/design/2026-10-24-large-files-stream-to-disk.md, 2), served beside
/// the page so it may take the page's directory as its scope. Its response
/// carries the proxy's `frame-ancestors 'none'` like every embedded file;
/// the downloads it answers are its own responses and carry none.
async fn serve_sw_js() -> impl IntoResponse {
    serve_js(SW_JS_CODINGS)
}

/// The video worker the page decodes and draws in where it can
/// (docs/design/2026-10-29-video-worker.md): a module worker, so it is
/// JavaScript like the page's other modules and imports `input.mjs`.
async fn serve_worker_mjs() -> impl IntoResponse {
    serve_js(WORKER_MJS_CODINGS)
}

/// The device engines the page imports
/// (docs/design/2026-12-03-camera-microphone-and-usb.md).
async fn serve_devices_mjs() -> impl IntoResponse {
    serve_js(DEVICES_MJS_CODINGS)
}

/// The microphone's AudioWorklet module, which `audioWorklet.addModule`
/// loads like any module script, so it is JavaScript like the others (Web
/// Audio 1.32.1, HTML's fetch a module worker script graph).
async fn serve_mic_worklet_mjs() -> impl IntoResponse {
    serve_js(MIC_WORKLET_MJS_CODINGS)
}

/// What this proxy takes from the page, read by the page once at its
/// load: whether it logs the page's debug lines (`--log-browser-debug`),
/// so the page shows the buttons that send them only where they land
/// (CLAUDE.md, the proxy section, decided 2026-11-02). Served whatever the
/// flags, and uncompressed: a few bytes, made per request.
async fn serve_proxy_json(State(state): State<RelayState>) -> impl IntoResponse {
    let body = if state.limits.log_browser_debug {
        "{\"debugLines\":true}"
    } else {
        "{\"debugLines\":false}"
    };
    Response::builder()
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CONTENT_SECURITY_POLICY, FRAMING_CSP)
        .body(Body::from(body))
        .unwrap()
}

/// The build's version, which the page reads once at load.
async fn serve_version_json() -> impl IntoResponse {
    serve_embedded("application/json", VERSION_JSON_CODINGS, FRAMING_CSP)
}

/// `image/vnd.microsoft.icon`, the type IANA registers for the ICO format.
async fn serve_favicon_ico() -> impl IntoResponse {
    serve_embedded("image/vnd.microsoft.icon", FAVICON_ICO_CODINGS, FRAMING_CSP)
}

/// `image/webp`, the type IANA registers for WebP (RFC 9649).
async fn serve_robot_webp() -> impl IntoResponse {
    serve_embedded("image/webp", ROBOT_WEBP_CODINGS, FRAMING_CSP)
}

/// `image/webp`, as the card's robot.
async fn serve_flying_webp() -> impl IntoResponse {
    serve_embedded("image/webp", FLYING_WEBP_CODINGS, FRAMING_CSP)
}

/// `image/webp`, as the card's robot.
async fn serve_reconnecting_webp() -> impl IntoResponse {
    serve_embedded("image/webp", RECONNECTING_WEBP_CODINGS, FRAMING_CSP)
}

/// `image/webp`, as the card's robot.
async fn serve_saved_webp() -> impl IntoResponse {
    serve_embedded("image/webp", SAVED_WEBP_CODINGS, FRAMING_CSP)
}

/// `image/webp`, as the card's robot.
async fn serve_error_webp() -> impl IntoResponse {
    serve_embedded("image/webp", ERROR_WEBP_CODINGS, FRAMING_CSP)
}

/// `image/webp`, as the card's robot.
async fn serve_peeking_webp() -> impl IntoResponse {
    serve_embedded("image/webp", PEEKING_WEBP_CODINGS, FRAMING_CSP)
}

/// The third-party notices, plain text in UTF-8 (RFC 2046 4.1.2), as the
/// licence texts in them are.
async fn serve_notices_txt() -> impl IntoResponse {
    serve_embedded("text/plain; charset=utf-8", NOTICES_CODINGS, FRAMING_CSP)
}

async fn serve_wasm_bg() -> impl IntoResponse {
    serve_embedded("application/wasm", WASM_BG_CODINGS, FRAMING_CSP)
}

/// A content coding (RFC 9110 8.4.1) every embedded file has a copy in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coding {
    /// RFC 7932's, the smaller copy.
    Brotli,
    /// RFC 1952's.
    Gzip,
}

impl Coding {
    /// The name Accept-Encoding and Content-Encoding give the coding.
    fn token(self) -> &'static str {
        match self {
            Coding::Brotli => "br",
            Coding::Gzip => "gzip",
        }
    }

    /// The coding a list element's name stands for, of the two with a copy.
    /// Names are case-insensitive (RFC 9110 8.4.1) and `x-gzip` is gzip
    /// (8.4.1.3). `*` names neither, though 12.5.3 lets it stand for any
    /// coding the field does not list: a client that says only `*` gets the
    /// file as it is, which `*` accepts too.
    fn named(name: &str) -> Option<Coding> {
        if name.eq_ignore_ascii_case("br") {
            Some(Coding::Brotli)
        } else if name.eq_ignore_ascii_case("gzip") || name.eq_ignore_ascii_case("x-gzip") {
            Some(Coding::Gzip)
        } else {
            None
        }
    }
}

/// The copy of an embedded file to send for a request's Accept-Encoding
/// field lines: brotli when they take it, else gzip when they take that,
/// else none, which is the file as it is. Read as RFC 9110 section 12.5.3
/// writes the field: a list of codings separated by commas, the field's
/// lines being one list (5.3) and empty elements skipped (5.6.1), each
/// coding with an optional `;q=` weight (12.4.2), 1 when there is none.
///
/// A coding is taken when it is listed with a weight above 0 and refused
/// nowhere: a weight of 0 refuses it wherever in the list it stands, and so
/// does a weight that is no qvalue, since the copy cannot be known to be
/// wanted and the file as it is can always be sent. The weights decide what
/// is taken, not which of two taken copies goes: brotli is the smaller, so
/// it goes whenever it is taken.
fn accepted_coding<'a>(lines: impl IntoIterator<Item = &'a str>) -> Option<Coding> {
    // Per coding: None while unlisted, then whether every listing takes it.
    let mut brotli: Option<bool> = None;
    let mut gzip: Option<bool> = None;
    for element in lines.into_iter().flat_map(|line| line.split(',')) {
        let mut parts = element.split(';');
        let Some(coding) = parts.next().and_then(|name| Coding::named(name.trim())) else {
            continue;
        };
        let weight = parts.find_map(|parameter| {
            let (name, value) = parameter.split_once('=').unwrap_or((parameter, ""));
            name.trim().eq_ignore_ascii_case("q").then(|| value.trim())
        });
        let takes = weight.is_none_or(qvalue_above_zero);
        let verdict = match coding {
            Coding::Brotli => &mut brotli,
            Coding::Gzip => &mut gzip,
        };
        *verdict = Some(verdict.unwrap_or(true) && takes);
    }
    if brotli == Some(true) {
        Some(Coding::Brotli)
    } else if gzip == Some(true) {
        Some(Coding::Gzip)
    } else {
        None
    }
}

/// Whether a weight is a qvalue above 0 (RFC 9110 12.4.2): `0` or `1` with
/// at most three decimals, all of `1`'s zeros, so 1 is the most a weight
/// can be.
fn qvalue_above_zero(weight: &str) -> bool {
    let (whole, decimals) = weight.split_once('.').unwrap_or((weight, ""));
    if decimals.len() > 3 || !decimals.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    match whole {
        "0" => decimals.bytes().any(|b| b != b'0'),
        "1" => decimals.bytes().all(|b| b == b'0'),
        _ => false,
    }
}

/// Send an embedded file in the copy its request's Accept-Encoding takes
/// (`accepted_coding`): the body `serve_embedded` gave is swapped for the
/// copy, which Content-Encoding then names. A layer, so that the choice is
/// made in one place for every embedded file and a handler only names its
/// file. Layered on the embedded routes alone; a response that carries no
/// `Codings`, such as a 405, goes out as it came. Content-Length is axum's,
/// which it sets from the body once every layer has run.
async fn send_accepted_coding(request: Request, next: Next) -> Response {
    let coding = accepted_coding(
        request
            .headers()
            .get_all(header::ACCEPT_ENCODING)
            .iter()
            // A line whose bytes are not visible ASCII lists nothing: it is
            // not something a browser sends.
            .filter_map(|line| line.to_str().ok()),
    );
    let mut response = next.run(request).await;
    let Some(file) = response.extensions_mut().remove::<Codings>() else {
        return response;
    };
    let Some(coding) = coding else {
        return response;
    };
    let copy = match coding {
        Coding::Brotli => file.br,
        Coding::Gzip => file.gzip,
    };
    *response.body_mut() = Body::from(Bytes::from_static(copy));
    response.headers_mut().insert(
        header::CONTENT_ENCODING,
        HeaderValue::from_static(coding.token()),
    );
    response
}

/// The state the websocket route decides from: which browser origins may
/// ask for a session, and which targets a session may be opened to.
#[derive(Clone)]
struct RelayState {
    origins: Arc<OriginPolicy>,
    targets: Arc<TargetPolicy>,
    limits: SessionLimits,
    dial: Dialer,
    server_tls: Arc<ServerTls>,
    /// The proxies whose X-Forwarded-For names the client (PRX-12).
    trusted: Arc<Vec<Cidr>>,
}

/// The router the binary serves: the websocket relay (every upgrade checked
/// against `origins`, every target against `targets`) and the page it loads
/// from, which is the embedded copy or, with `static_dir`, that directory
/// instead. Access logging wraps everything.
pub fn build_router(
    static_dir: Option<String>,
    targets: TargetPolicy,
    origins: OriginPolicy,
    limits: SessionLimits,
) -> Router {
    let connect_timeout = limits.connect_timeout;
    build_router_with(
        static_dir,
        targets,
        origins,
        limits,
        Dialer::tcp(connect_timeout),
        ServerTls::default(),
        Vec::new(),
    )
}

/// `build_router` with the certificate policy the proxy sends the browser
/// given (PRX-09).
/// Like `build_router` it trusts no forwarding proxy, so every line names
/// the peer; the binary builds with `build_router_with`, which is where
/// --trusted-proxy arrives.
pub fn build_router_with_server_tls(
    static_dir: Option<String>,
    targets: TargetPolicy,
    origins: OriginPolicy,
    limits: SessionLimits,
    server_tls: ServerTls,
) -> Router {
    let connect_timeout = limits.connect_timeout;
    build_router_with(
        static_dir,
        targets,
        origins,
        limits,
        Dialer::tcp(connect_timeout),
        server_tls,
        Vec::new(),
    )
}

/// `build_router` with the dial replaced. The relay dials with
/// `connect_target`; a test substitutes a dial that never finishes, which is
/// how the session's own deadline (PRX-08) is driven without a blackhole
/// address and a network.
pub fn build_router_with_dialer(
    static_dir: Option<String>,
    targets: TargetPolicy,
    origins: OriginPolicy,
    limits: SessionLimits,
    dial: Dialer,
) -> Router {
    build_router_with(
        static_dir,
        targets,
        origins,
        limits,
        dial,
        ServerTls::default(),
        Vec::new(),
    )
}

/// `build_router` with every piece a test or the binary may want to
/// choose: the dial, the certificate policy the proxy sends the browser,
/// and the proxies whose X-Forwarded-For names the client (PRX-12).
pub fn build_router_with(
    static_dir: Option<String>,
    targets: TargetPolicy,
    origins: OriginPolicy,
    limits: SessionLimits,
    dial: Dialer,
    server_tls: ServerTls,
    trusted: Vec<Cidr>,
) -> Router {
    let trusted = Arc::new(trusted);
    // /proxy.json beside the relay, so a --static page reads it too.
    let page = Router::new()
        .route("/ws", get(ws_handler))
        .route("/proxy.json", get(serve_proxy_json));
    // --static replaces the page and its assets rather than backing them
    // up: a developer editing static/index.html has to be served that
    // file, and axum only reaches a fallback when no route matches, so an
    // embedded route registered next to it would always win (PRX-16).
    let page = match static_dir {
        Some(dir) => page.fallback_service(ServeDir::new(dir)),
        // The embedded files in their own router, so that the coding layer
        // stands in front of them and of nothing else: the websocket route
        // never has it in its way.
        None => page.merge(
            Router::new()
                .route("/", get(serve_index))
                .route("/input.mjs", get(serve_input_mjs))
                .route("/store.mjs", get(serve_store_mjs))
                .route("/sw.js", get(serve_sw_js))
                .route("/video-worker.mjs", get(serve_worker_mjs))
                .route("/devices.mjs", get(serve_devices_mjs))
                .route("/mic-worklet.mjs", get(serve_mic_worklet_mjs))
                .route("/version.json", get(serve_version_json))
                .route("/favicon.ico", get(serve_favicon_ico))
                .route("/robot-at-laptop.webp", get(serve_robot_webp))
                .route("/robot-flying.webp", get(serve_flying_webp))
                .route("/robot-reconnecting.webp", get(serve_reconnecting_webp))
                .route("/robot-saved.webp", get(serve_saved_webp))
                .route("/robot-error.webp", get(serve_error_webp))
                .route("/robot-peeking.webp", get(serve_peeking_webp))
                .route("/third-party-notices.txt", get(serve_notices_txt))
                .route("/pkg/rdp_wasm.js", get(serve_wasm_js))
                .route("/pkg/rdp_wasm_bg.wasm", get(serve_wasm_bg))
                .layer(middleware::from_fn(send_accepted_coding)),
        ),
    };
    page.with_state(RelayState {
        origins: Arc::new(origins),
        targets: Arc::new(targets),
        limits,
        dial,
        server_tls: Arc::new(server_tls),
        trusted: Arc::clone(&trusted),
    })
    .layer(middleware::from_fn_with_state(trusted, access_log))
}

/// How long the accept loop waits after an error that is the listener's and
/// not one connection's (EMFILE, ENFILE): without the pause the loop would
/// retry as fast as it runs and flood the log. This is what `axum::serve`
/// did before `serve_http` replaced it.
const ACCEPT_ERROR_PAUSE: Duration = Duration::from_secs(1);

/// How long the loop waits after `accept` failed: nothing when the error
/// belongs to the one connection that died in the backlog, and
/// `ACCEPT_ERROR_PAUSE` for the listener's own errors (EMFILE, ENFILE),
/// which the next call hits again straight away. This is the split
/// `axum::serve` makes with its `is_connection_error` (axum 0.8.9
/// serve/listener.rs:160-167).
fn accept_error_pause(e: &std::io::Error) -> Option<Duration> {
    if matches!(
        e.kind(),
        ErrorKind::ConnectionRefused | ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset
    ) {
        None
    } else {
        Some(ACCEPT_ERROR_PAUSE)
    }
}

/// Wait out `accept_error_pause` before the next accept. The waiting is its
/// own function so a test can watch the clock over it: what the loop must do
/// with the listener's own error is sleep, and a decision the loop then never
/// acts on would still leave it spinning (PRX-11).
async fn pause_after_accept_error(e: &std::io::Error) {
    if let Some(pause) = accept_error_pause(e) {
        tokio::time::sleep(pause).await;
    }
}

/// How long a connection has to send a request head, on both listeners
/// (PRX-10).
///
/// hyper has this timeout and defaults it to 30 s, but only arms it when a
/// `Timer` is set: without one the deadline future is never built (hyper
/// 1.12.0 proto/h1/conn.rs:224-238, common/time.rs:75-78), and neither
/// `axum::serve` nor a fresh `hyper` builder sets one, so until now both
/// listeners had no deadline at all. The value is hyper's own default
/// and is generous for a head a browser writes in one segment; what it ends
/// is the client that opens the connection and then dribbles, which
/// otherwise holds a task, a descriptor and a slot of the connection
/// ceiling for as long as it likes.
///
/// It is armed before the first byte of each head is read (hyper
/// 1.12.0 proto/h1/conn.rs:216-240, at the top of `poll_read_head`) and cleared
/// once the head has parsed, so it bounds every request head on a
/// kept-alive connection, and nothing after the head: a body, a response
/// and an upgraded websocket session all run with no timer of this kind.
pub const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// The largest request head either listener reads, its request line and
/// headers together, in bytes (R2-17, `docs/audit/2026-11-06-release-review/`).
/// Past it hyper answers 431 and closes the connection.
///
/// Without it the only bound was hyper's read buffer, about 408 KB (hyper
/// 1.12.0 proto/h1/io.rs, `DEFAULT_MAX_BUFFER_SIZE`), and a client that
/// writes that much of a head and never ends it holds the buffer for
/// `HEADER_READ_TIMEOUT` on every connection it opens: measured, 100 such
/// connections took 50 MiB, about 270 MiB at the default 512, again every
/// 30 s, where every other buffer a client can fill before it is anyone is
/// bounded so the connection ceiling bounds the process (PRX-04, PRX-05).
/// A head held just under this bound costs about 180 KiB, its buffer
/// grown by doubling. A browser's head is a few KB; 64 KiB is twice what
/// nginx takes by default (four buffers of 8 KB), above Envoy's 60 KiB, and
/// holds the split cookies of a gateway's single sign-on many times over.
pub const MAX_REQUEST_HEAD: usize = 64 * 1024;

// Every head hyper refuses as too large is answered 431, which the accept
// loop's line says (Q2-03): so is one of more than 100 headers, hyper's
// default, and 414, its other answer of the kind, is for a URI over 65,534
// bytes (hyper 1.12.0 proto/h1/role.rs, `MAX_URI_LEN`), checked only in a
// head within this bound, which such a URI cannot be: the head holds at
// least 13 bytes more, a one-letter method, two spaces, `HTTP/1.1` and two
// line feeds.
const _: () = assert!(MAX_REQUEST_HEAD < 65_535 + 13);

/// How long a connection on the HTTPS listener has to finish the TLS
/// handshake (PRX-11).
///
/// A TLS accept has no deadline of its own, tokio-rustls's no more than the
/// tokio-native-tls one it replaced, so a client that opened TCP and then
/// sent no ClientHello — or stopped halfway through the handshake — held a
/// task, a descriptor and a slot of the connection ceiling until it went
/// away, all of it before it had asked for anything.
/// The value is `HEADER_READ_TIMEOUT`'s 30 s: the handshake and the request
/// head are the same kind of step, so one number covers the whole stretch of
/// a connection that runs before the first request.
pub const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);

/// How long one write of a response may wait on a client that takes none of
/// it, on both listeners (PX-1, inventory 2026-10-17).
///
/// hyper bounds the request head (`HEADER_READ_TIMEOUT`) but has no write
/// timeout, and a TCP peer that keeps answering window probes with a zero
/// window is never timed out by the kernel. A client that asked for the
/// WASM and never read held its slot of the connection ceiling for as long
/// as it liked, and `--max-connections` of them stopped the accept loop.
/// The value is the other two deadlines' 30 s: a client that reads at all,
/// however slowly, makes some progress in that time and starts it again.
///
/// It ends at the upgrade: from there the relay's `--idle-timeout` rules,
/// and a session must not end over a browser that paused for 30 s.
pub const WRITE_STALL_TIMEOUT: Duration = Duration::from_secs(30);

/// The connection's stream as hyper writes to it, with `WRITE_STALL_TIMEOUT`
/// on every write, flush and shutdown that stays `Pending`: past it the
/// write fails with `TimedOut`, which ends hyper's connection future and so
/// gives the connection's slot back. Progress of any size restarts the wait.
struct StallBounded<S> {
    inner: S,
    /// When the pending write in progress gives up; `None` while none is.
    deadline: Option<Pin<Box<tokio::time::Sleep>>>,
    /// Set at the upgrade (`WriteStall::lift`), after which writes wait as
    /// long as the peer makes them.
    lifted: Arc<AtomicBool>,
}

impl<S> StallBounded<S> {
    fn new(inner: S, lifted: Arc<AtomicBool>) -> Self {
        Self {
            inner,
            deadline: None,
            lifted,
        }
    }

    /// Pass `poll` on, starting the stall's clock when it is `Pending` and
    /// failing the write when the clock has run out.
    fn bound<T>(
        &mut self,
        cx: &mut std::task::Context<'_>,
        poll: std::task::Poll<std::io::Result<T>>,
    ) -> std::task::Poll<std::io::Result<T>> {
        use std::task::Poll;
        if poll.is_ready() || self.lifted.load(Ordering::Relaxed) {
            self.deadline = None;
            return poll;
        }
        let deadline = self
            .deadline
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(WRITE_STALL_TIMEOUT)));
        match deadline.as_mut().poll(cx) {
            Poll::Ready(()) => {
                self.deadline = None;
                Poll::Ready(Err(std::io::Error::new(
                    ErrorKind::TimedOut,
                    "the client took no part of the response in time",
                )))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for StallBounded<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for StallBounded<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let poll = Pin::new(&mut self.inner).poll_write(cx, buf);
        self.bound(cx, poll)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        bufs: &[std::io::IoSlice<'_>],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let poll = Pin::new(&mut self.inner).poll_write_vectored(cx, bufs);
        self.bound(cx, poll)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }

    fn poll_flush(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let poll = Pin::new(&mut self.inner).poll_flush(cx);
        self.bound(cx, poll)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let poll = Pin::new(&mut self.inner).poll_shutdown(cx);
        self.bound(cx, poll)
    }
}

/// The handle `ws_handler` lifts `WRITE_STALL_TIMEOUT` with at the upgrade,
/// carried in the request extensions as `ConnectionPermit` is.
#[derive(Clone, Debug)]
struct WriteStall(Arc<AtomicBool>);

impl WriteStall {
    fn lift(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Serve plain HTTP: the loop `axum::serve` ran here, plus the ceiling on
/// accepted connections it has no room for (PRX-05).
pub async fn serve_http(listener: TcpListener, app: Router, connections: ConcurrencyLimit) {
    accept_loop(
        listener,
        app,
        connections,
        |tcp, _peer| async move { Some(tcp) },
    )
    .await;
}

/// The HTTPS listener's TLS stream, which sends its close_notify when it is
/// let go of (Q3-03, `docs/audit/2026-11-06-release-review/`).
///
/// tokio-rustls sends the alert in `poll_shutdown`, and nothing above a
/// websocket session calls it: the relay drops the socket once the closing
/// handshake is done (`take_the_browsers_close`), and neither tungstenite's
/// close nor axum's socket reaches the stream's shutdown. So the TCP end
/// came with no close_notify before it, which the browser reads as a
/// truncation, where RFC 8446 6.1 has each party send one before closing
/// its write side and RFC 6455 7.1.1 asks for the TLS session to be closed
/// cleanly with the TCP connection. A `Drop` cannot wait, so the alert goes
/// only as far as the socket takes it at once: after a closing handshake
/// all of it, and from a socket too full to take it, whose peer reads
/// nothing, none, as before. A stream hyper has shut down sent its alert
/// then, and this sends nothing more: rustls's `send_close_notify` does
/// nothing after one, nor after a fatal alert.
struct ClosingTls(tokio_rustls::server::TlsStream<TcpStream>);

impl Drop for ClosingTls {
    fn drop(&mut self) {
        let (tcp, tls) = self.0.get_mut();
        tls.send_close_notify();
        let mut socket = WithoutWaiting(tcp);
        while tls.wants_write() {
            match tls.write_tls(&mut socket) {
                Ok(written) if written > 0 => {}
                _ => break,
            }
        }
    }
}

/// A socket written to only as far as it takes bytes now, for a `Drop`,
/// which cannot wait for it to take more.
struct WithoutWaiting<'a>(&'a TcpStream);

impl std::io::Write for WithoutWaiting<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.try_write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl AsyncRead for ClosingTls {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl AsyncWrite for ClosingTls {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        bufs: &[std::io::IoSlice<'_>],
    ) -> std::task::Poll<std::io::Result<usize>> {
        Pin::new(&mut self.0).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.0.is_write_vectored()
    }

    fn poll_flush(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

/// Serve HTTPS: accept each TCP connection, run the TLS handshake, and hand the
/// encrypted stream to hyper with the same router, connection info and
/// websocket upgrades that the HTTP path gives.
pub async fn serve_https(
    listener: TcpListener,
    app: Router,
    acceptor: TlsAcceptor,
    connections: ConcurrencyLimit,
) {
    accept_loop(listener, app, connections, move |tcp, peer| {
        let acceptor = acceptor.0.clone();
        async move {
            // Dropping the accept future on the deadline closes the socket,
            // which is what ends the client that never starts TLS (PRX-11).
            match tokio::time::timeout(TLS_HANDSHAKE_TIMEOUT, acceptor.accept(tcp)).await {
                Ok(Ok(stream)) => Some(ClosingTls(stream)),
                Ok(Err(e)) => {
                    log::debug!("[{peer}] TLS handshake failed: {e}");
                    None
                }
                Err(_) => {
                    log::debug!("[{peer}] TLS handshake timed out");
                    None
                }
            }
        }
    })
    .await;
}

/// What both listeners do with a connection: accept it, let `ready` turn the
/// socket into the stream hyper speaks over (the socket itself for HTTP, the
/// TLS handshake's result for HTTPS, `None` when the connection never got
/// that far), then serve it with the router, its `ConnectInfo` and websocket
/// upgrades. TCP_NODELAY is set before either, so the display stream's tail
/// segments are not held back.
///
/// The connection is served as HTTP/1.1, with hyper's h1 builder rather than
/// `hyper_util`'s auto builder. There is nothing to choose between: the
/// websocket upgrade this proxy exists for is an HTTP/1.1 mechanism (RFC 6455
/// 4.1), and the HTTPS listener negotiates no ALPN, so h2 was only ever
/// reachable by prior knowledge. Sniffing for it cost the deadline below:
/// the auto builder reads up to the 24 bytes of the HTTP/2 preface itself
/// (hyper-util 0.1.20 server/conn/auto/mod.rs `ReadVersion`) before handing
/// the socket to h1 or h2, and hyper arms `header_read_timeout` only once h1
/// has the socket, so a client that wrote a byte of the preface and then
/// stopped was under no deadline at all, and one that wrote the whole
/// preface reached hyper's h2, which has no such timeout (PRX-10).
///
/// At most `connections` of them are accepted at once (PRX-05). The permit is
/// taken *before* the accept: at the ceiling the loop stops accepting, so the
/// connections beyond it wait in the kernel's backlog, where they cost this
/// process neither a descriptor nor a task, instead of being accepted and
/// then held open by a client that says nothing. It is released when the
/// connection future returns, or, for a connection that became a websocket
/// session, when that session ends: the permit rides in the request
/// extensions as a `ConnectionPermit`, and `ws_handler` keeps its clone for
/// the life of the session, because hyper's future returns at the upgrade
/// while the socket it handed over is still open.
async fn accept_loop<S, F, Fut>(
    listener: TcpListener,
    app: Router,
    connections: ConcurrencyLimit,
    ready: F,
) where
    F: Fn(TcpStream, SocketAddr) -> Fut,
    Fut: Future<Output = Option<S>> + Send + 'static,
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut make_service = app.into_make_service_with_connect_info::<SocketAddr>();

    loop {
        let Some(permit) = connections.acquire().await else {
            // Only a closed semaphore ends that wait and nothing closes this
            // one, so this is unreachable rather than a state to recover
            // from; serving on without the ceiling is not the answer.
            log::error!("connection limit closed, accepting no further connections");
            return;
        };
        let (tcp, peer) = match listener.accept().await {
            Ok(conn) => conn,
            Err(e) => {
                log::warn!("accept failed: {e}");
                pause_after_accept_error(&e).await;
                continue;
            }
        };
        if let Err(e) = tcp.set_nodelay(true) {
            log::warn!("[{peer}] set_nodelay failed: {e}");
        }
        // Build the per-connection service now (infallible) so ConnectInfo(peer)
        // reaches the handlers, exactly as axum::serve did.
        let tower_service = match make_service.call(peer).await {
            Ok(service) => service,
            Err(never) => match never {},
        };
        let ready = ready(tcp, peer);
        // The permit outlives this task whenever the connection is upgraded,
        // so it is shared rather than owned here.
        let permit = Arc::new(permit);
        tokio::spawn(async move {
            let Some(io) = ready.await else {
                return;
            };
            let lifted = Arc::new(AtomicBool::new(false));
            let io = StallBounded::new(io, Arc::clone(&lifted));
            let hyper_service = hyper::service::service_fn(
                move |mut request: hyper::Request<hyper::body::Incoming>| {
                    // Every request on this connection carries the connection's
                    // slot, for the one handler that outlives the connection
                    // future (PRX-05), and the switch that hands its writes
                    // from the stall bound to the relay's idle timeout (PX-1).
                    request
                        .extensions_mut()
                        .insert(ConnectionPermit(Arc::clone(&permit)));
                    request
                        .extensions_mut()
                        .insert(WriteStall(Arc::clone(&lifted)));
                    tower_service.clone().call(request)
                },
            );
            let mut builder = hyper::server::conn::http1::Builder::new();
            // The timer is what arms the header read deadline; the value is
            // set with it so it is this crate's and not a hyper default that
            // its own docs say not to depend on (PRX-10). The head's size is
            // bounded beside its time (R2-17).
            builder
                .timer(TokioTimer::new())
                .header_read_timeout(HEADER_READ_TIMEOUT)
                .max_header_size(MAX_REQUEST_HEAD);
            if let Err(e) = builder
                .serve_connection(TokioIo::new(io), hyper_service)
                .with_upgrades()
                .await
            {
                // hyper answers a head over the bound itself, before the
                // router and so the access line, and a browser whose cookies
                // grew past it is a request the journal should show, at the
                // access line's level (Q2-03,
                // `docs/audit/2026-11-06-release-review/`). The peer alone:
                // the head that would name a forwarded client was not read.
                if e.is_parse_too_large() {
                    log::info!("http request head too large -> 431 for {peer}");
                } else {
                    log::debug!("[{peer}] connection ended: {e}");
                }
            }
            // This task's hold on the permit stands for the connection's
            // descriptor, so it is dropped here, when the connection future
            // is done, and not before. A session that took the connection
            // over holds a clone of its own.
        });
    }
}

/// Connect to the RDP server the policy allows. The target is resolved and
/// checked first, and the connect goes to the checked `SocketAddr`s in
/// resolver order, so the name is never resolved a second time (PRX-02).
///
/// The resolve takes what it takes (`getaddrinfo` on a thread of the
/// blocking pool, which cannot be taken back: PRX-08), and the caller wraps
/// the whole call in `with_connect_timeout`; the connects after the resolve
/// end at `connect_timeout` from the call themselves (`connect_addrs`), so
/// a dial outlives the caller's wait by what the resolver still owes and by
/// nothing more (SEC-021, docs/audit/2026-10-30-full-review/).
///
/// Nagle's algorithm is turned off. Every browser websocket message is
/// written as it is, one PDU's TLS records, and an input PDU is ~50 bytes
/// of plaintext, so with Nagle each small write after the first would wait
/// for the server's delayed ACK (up to 40 ms) and pointer motion arrives in
/// bursts.
///
/// # Errors
///
/// `Denied` and `Malformed` come straight from `TargetPolicy::resolve` and
/// mean nothing was dialled. `Io` is the connect: every allowed address was
/// tried in resolver order and the last failure is the one returned, with
/// the earlier ones only in the log, or `TimedOut` when an address had not
/// answered by the deadline, after which no other is tried. The caller must
/// keep that distinction, because it decides what the browser is told
/// (PRX-18) and, for `Io`, what it must *not* be told (PRX-02).
pub async fn connect_target(
    target: &str,
    policy: &TargetPolicy,
    connect_timeout: Duration,
) -> Result<TcpStream, TargetError> {
    connect_target_with_steps(target, policy, &mut DialSteps::silent(), connect_timeout).await
}

/// `connect_target`, reporting each step to `steps` as it is taken: the
/// resolve (`TargetPolicy::resolve_with_steps`), then `connecting to` each
/// address and, for one that failed, the OS's reason, the text the debug
/// line below has. Where it connected is the session's to say, since it
/// says so for every dial, this one or a test's.
///
/// # Errors
///
/// As `connect_target`.
pub async fn connect_target_with_steps(
    target: &str,
    policy: &TargetPolicy,
    steps: &mut DialSteps,
    connect_timeout: Duration,
) -> Result<TcpStream, TargetError> {
    // Taken as the dial starts, which is when `with_connect_timeout` starts
    // the session's wait on it, so the two deadlines are one.
    let deadline = tokio::time::Instant::now() + connect_timeout;
    let addrs = policy.resolve_with_steps(target, steps).await?;
    connect_addrs(addrs, steps, deadline, TcpStream::connect).await
}

/// The connects of a dial, each given what is left of `deadline`, in the
/// order the resolve gave the addresses: the first that answers is the
/// target, one that fails at once is said and the next tried, and one that
/// has not answered by the deadline ends the dial as timed out without
/// trying the rest. The deadline is the one the session's wait keeps
/// (`with_connect_timeout`): the dial's slot rides with the dial because the
/// resolve's thread cannot be taken back (PRX-08), and with the connects
/// ending here the slot outlives the wait by what the resolver still owes,
/// and by nothing more. Without this, a connect to an allowed address that
/// swallows SYNs held the slot for the kernel's two minutes an address, and
/// a few dozen such requests refused every later dial (SEC-021,
/// docs/audit/2026-10-30-full-review/). The connect is a parameter so a
/// test can hand in one that never answers without a blackhole address.
async fn connect_addrs<F, Fut>(
    addrs: Vec<SocketAddr>,
    steps: &mut DialSteps,
    deadline: tokio::time::Instant,
    mut connect: F,
) -> Result<TcpStream, TargetError>
where
    F: FnMut(SocketAddr) -> Fut,
    Fut: Future<Output = std::io::Result<TcpStream>>,
{
    let mut last_error = None;
    for addr in addrs {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            log::debug!("no time left to connect to {addr}");
            return Err(TargetError::Io(std::io::Error::new(
                ErrorKind::TimedOut,
                format!("no time left to connect to {addr}"),
            )));
        }
        steps.say(|| format!("connecting to {addr}"));
        match tokio::time::timeout(left, connect(addr)).await {
            Ok(Ok(tcp)) => {
                tcp.set_nodelay(true)?;
                return Ok(tcp);
            }
            Ok(Err(e)) => {
                log::debug!("connect to {addr} failed: {e}");
                steps.say(|| format!("connect to {addr} failed: {e}"));
                last_error = Some(e);
            }
            Err(_) => {
                log::debug!("connect to {addr} did not finish before the deadline");
                steps.say(|| format!("connect to {addr} did not finish before the deadline"));
                return Err(TargetError::Io(std::io::Error::new(
                    ErrorKind::TimedOut,
                    format!("connect to {addr} did not finish before the deadline"),
                )));
            }
        }
    }
    // `resolve` never returns an empty list, so the fallback is unreachable
    // in practice; it keeps the function total without a panic.
    Err(TargetError::Io(last_error.unwrap_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::NotFound, "no address to connect to")
    })))
}

/// A dial in flight: what `connect_target` is waiting on, boxed so a
/// session can hold one whatever started it and `'static` so it can be
/// spawned.
pub type Dial = Pin<Box<dyn Future<Output = Result<TcpStream, TargetError>> + Send>>;

/// How a session reaches its target: `connect_target_with_steps` in the
/// binary (`Dialer::tcp`), and in a test a dial that never finishes, since no
/// address on a real network stalls deterministically. The relay's deadline
/// and its ceiling on dials (PRX-08) sit at the call site, around whichever
/// dial this hands back, so the test drives the path a browser takes.
///
/// A dial is handed the `DialSteps` it reports to, which is silent unless
/// --show-dial-steps is on; the dial runs in a task of its own, so its steps
/// reach the session through them while the session waits.
#[derive(Clone)]
pub struct Dialer(Arc<dyn Fn(String, Arc<TargetPolicy>, DialSteps) -> Dial + Send + Sync>);

impl Dialer {
    /// Dial with `dial` rather than with a TCP connect. It reports no
    /// steps; the session still says where it connected.
    pub fn new<F, Fut>(dial: F) -> Self
    where
        F: Fn(String, Arc<TargetPolicy>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<TcpStream, TargetError>> + Send + 'static,
    {
        Self::with_steps(move |target, policy, _steps| dial(target, policy))
    }

    /// Dial with `dial`, which reports its steps to the `DialSteps` it is
    /// given.
    pub fn with_steps<F, Fut>(dial: F) -> Self
    where
        F: Fn(String, Arc<TargetPolicy>, DialSteps) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<TcpStream, TargetError>> + Send + 'static,
    {
        Self(Arc::new(move |target, policy, steps| {
            Box::pin(dial(target, policy, steps))
        }))
    }

    /// What the relay dials with: `connect_target_with_steps`.
    pub fn tcp(connect_timeout: Duration) -> Self {
        Self::with_steps(
            move |target: String, policy: Arc<TargetPolicy>, mut steps: DialSteps| async move {
                connect_target_with_steps(&target, &policy, &mut steps, connect_timeout).await
            },
        )
    }

    /// Start one dial, reporting its steps to `steps`.
    pub fn dial_with_steps(
        &self,
        target: String,
        policy: Arc<TargetPolicy>,
        steps: DialSteps,
    ) -> Dial {
        (self.0)(target, policy, steps)
    }
}

impl std::fmt::Debug for Dialer {
    // `RelayState` and `SessionLimits` are printable; a boxed closure has
    // nothing to print but that it is one.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Dialer")
    }
}

/// Wait for `connect` for at most `timeout`, with the dial itself counted
/// against `dials` for as long as it really runs (PRX-08).
///
/// Neither half of a dial bounds itself. How long a name that answers
/// nothing takes is the resolver's business (glibc retries several
/// nameservers), and an address that swallows the SYN is the kernel's,
/// about two minutes on Linux; a target on a filtered port therefore held a
/// session slot, the browser's socket and a task for minutes, and the
/// browser, which gave up long before, could ask again in the meantime.
///
/// Giving up on the wait does not stop the dial, and cannot: `lookup_host`
/// is `getaddrinfo` on the blocking pool, and dropping the future leaves
/// that thread to finish on its own. So the dial is spawned and the permit
/// rides with it: the wait ends at the deadline, the permit comes back only
/// when the dial does, and a session that asks while every permit is out is
/// refused instead of parking another thread of the pool. Without that,
/// the deadline would make the pile-up worse than no deadline at all: the
/// session slot would come back every `timeout` while the parked threads
/// would not. The connects after the resolve keep the same deadline
/// themselves (`connect_addrs`), so the dial outlives the wait by what the
/// resolver still owes and by nothing more; until 2026-10-30 they had none
/// of their own, and an address that swallowed SYNs kept the permit for the
/// kernel's two minutes an address (SEC-021).
///
/// Expiry reads as `ErrorKind::TimedOut` and a refused dial as
/// `ErrorKind::WouldBlock`, both from the wire rather than kinds of their
/// own, so they travel the caller's existing I/O path; the text names the
/// deadline and not the target.
///
/// # Errors
///
/// `connect`'s own error, unchanged, when the dial finished in time. Past
/// that, three errors of this function's making, all built as `E::from` an
/// `io::Error` so a caller needs no extra variant: `WouldBlock` when every
/// dial permit is out, before `connect` is polled at all; `TimedOut` when
/// the dial did not finish within `timeout`, while the dial itself keeps
/// running and holds its permit; and `io::ErrorKind::Other` when the
/// spawned dial panicked, which keeps this total instead of unwrapping a
/// `JoinError`.
pub async fn with_connect_timeout<T, E, F>(
    connect: F,
    timeout: Duration,
    dials: &ConcurrencyLimit,
) -> Result<T, E>
where
    F: Future<Output = Result<T, E>> + Send + 'static,
    T: Send + 'static,
    E: From<std::io::Error> + Send + 'static,
{
    let Some(permit) = dials.try_acquire() else {
        return Err(std::io::Error::new(
            ErrorKind::WouldBlock,
            format!("all {} dials are in use", dials.max()),
        )
        .into());
    };
    // The dial runs in a task of its own, so giving up on it ends this
    // wait and nothing else: the permit rides along and is dropped when the
    // dial really finishes, whether or not anyone is still waiting for it.
    // A socket that arrives after the deadline is dropped with the task's
    // result, which closes it.
    let dial = tokio::spawn(async move {
        let connected = connect.await;
        drop(permit);
        connected
    });
    match tokio::time::timeout(timeout, dial).await {
        Ok(Ok(connected)) => connected,
        // The dial is `connect_target_with_steps`, which does not panic; this keeps
        // the function total rather than unwrapping a `JoinError`.
        Ok(Err(e)) => Err(std::io::Error::other(format!("the dial ended: {e}")).into()),
        Err(_) => Err(std::io::Error::new(
            ErrorKind::TimedOut,
            format!("resolve and connect did not finish in {timeout:?}"),
        )
        .into()),
    }
}

/// One line per HTTP request: who asked for what, and what they got. Who
/// is the peer, or the client a trusted proxy forwarded for (PRX-12). What
/// they asked for, the method and the path, is the client's text, so each
/// is quoted cut (`quoted`): written whole, a request no check had passed
/// wrote a line as long as its head (R3-04,
/// `docs/audit/2026-11-06-release-review/`). The query is left out.
async fn access_log(
    State(trusted): State<Arc<Vec<Cidr>>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let client = client_label(peer, client_addr(peer.ip(), req.headers(), &trusted));
    let started = Instant::now();
    let response = next.run(req).await;
    log::info!(
        "http {} {} -> {} for {client} in {:.1?}",
        quoted(method.as_str()),
        quoted(&path),
        response.status().as_u16(),
        started.elapsed()
    );
    response
}

/// The one header check that has to happen before the upgrade: a websocket
/// is not covered by the same-origin policy, so without it any page the
/// victim visits can drive a session through the victim's authorised path
/// (PRX-03). The refusal says nothing beyond the status; why it was refused
/// is for the operator's log.
async fn ws_handler(
    ws: WebSocketUpgrade,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(params): Query<HashMap<String, String>>,
    State(state): State<RelayState>,
    // The connection's slot of the connection ceiling, put there by the
    // accept loop (PRX-05). `Option` because a router served by something
    // else -- `axum::serve` in a caller's own binary -- has no such loop and
    // no ceiling to hold; nothing here reads the permit, it is only held.
    connection: Option<Extension<ConnectionPermit>>,
    // `WRITE_STALL_TIMEOUT`'s switch, `Option` for the same reason.
    stall: Option<Extension<WriteStall>>,
    headers: HeaderMap,
) -> Response {
    // A header whose bytes are not visible ASCII reads as absent, which the
    // check refuses: it is not something the page sends.
    let text = |name: HeaderName| headers.get(name).and_then(|v| v.to_str().ok());
    // Who the session belongs to, for every line it logs (PRX-12), and the
    // key of the client's own ceiling below (DEC-042, the one check that
    // reads it): the Origin check reads the request's own headers, and the
    // process-wide slot and the target allowlist know no client.
    let blamed = client_addr(peer.ip(), &headers, &state.trusted);
    let client = client_label(peer, blamed);
    if let Err(why) = state
        .origins
        .check(text(header::ORIGIN), text(header::HOST))
    {
        log::warn!("websocket client {client} refused: {why}");
        return StatusCode::FORBIDDEN.into_response();
    }
    // The client's own ceiling (DEC-042), keyed on the address the log
    // blames: taken before the slot, so the refusal says whose ceiling it
    // was, and given back with it when the session task returns.
    let client_permit = match state.limits.clients.try_acquire(blamed) {
        Ok(permit) => permit,
        Err(max) => {
            // What the count was kept under, named when it is more than the
            // address that asked, which may hold no session itself: its /64,
            // or the IPv4 address it carries (Q1-12).
            let counted = client_key(blamed);
            if counted == ClientKey::address(blamed) {
                log::warn!(
                    "websocket client {client} refused: all {max} sessions for one client \
                     address are in use"
                );
            } else {
                log::warn!(
                    "websocket client {client} refused: all {max} sessions for client {counted} \
                     are in use"
                );
            }
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    // The slot is taken before the upgrade (PRX-05): a session refused here
    // costs a status line, while one refused after the upgrade has already
    // been paid for with a task and a socket.
    let Some(permit) = state.limits.sessions.try_acquire() else {
        log::warn!(
            "websocket client {client} refused: all {} sessions are in use",
            state.limits.sessions.max()
        );
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let target = params.get("target").cloned().unwrap_or_default();
    let marker = params.get("policy").cloned();
    // A target no policy frame can name is quoted nowhere: it is text the
    // client wrote, as long as its URL could be, and the session's tag
    // would carry it into every line after this one (R4-10). It is refused
    // after the upgrade, so that the page reads why (`handle_socket`).
    // Any other is quoted as every text a client chose is (R3-04).
    if target.len() > longest_target() {
        log::info!(
            "websocket client {client} connected, requesting a target of {} bytes",
            target.len()
        );
    } else {
        log::info!(
            "websocket client {client} connected, requesting target={}",
            quoted(&target)
        );
    }
    // The frame limit is what bounds memory read from the browser:
    // tungstenite checks it against the length in the frame header, before
    // the payload is read. The write buffer bound is what bounds memory
    // queued for it (BT-P2).
    ws.max_message_size(MAX_WS_MESSAGE)
        .max_frame_size(MAX_WS_MESSAGE)
        .read_buffer_size(WS_READ_BUFFER)
        .write_buffer_size(WS_WRITE_BUFFER)
        .max_write_buffer_size(MAX_WS_WRITE_BUFFER)
        .on_upgrade(move |socket| async move {
            // From here the session's own timeouts bound every write (PX-1).
            if let Some(Extension(stall)) = &stall {
                stall.lift();
            }
            match page_build(marker.as_deref()) {
                PageBuild::This => {
                    handle_socket(
                        socket,
                        client,
                        target,
                        state.targets,
                        &state.limits,
                        &state.dial,
                        &state.server_tls,
                    )
                    .await;
                }
                PageBuild::Older => {
                    let why = "page from an older build, its URL has no policy=";
                    refuse_a_page_of_another_build(socket, &client, SessionEnd::OLDER_PAGE, why)
                        .await;
                }
                PageBuild::Another => {
                    let why = "page from another build, its URL's policy= is not";
                    refuse_a_page_of_another_build(socket, &client, SessionEnd::OTHER_PAGE, why)
                        .await;
                }
            }
            // Both slots are moved into the session task and dropped here,
            // when the session is over and not before: the session's own
            // (PRX-05) and the connection's, which the accept loop cannot
            // hold itself because hyper's connection future returns at the
            // upgrade while this socket lives on.
            drop(permit);
            drop(client_permit);
            drop(connection);
        })
}

/// How much of the server's stream one read from its socket may take, and
/// so the largest websocket frame the browser receives from the relay: the
/// policy frame, sent before the relay starts, is the one message that may
/// be longer (a roots frame from a system bundle is about 60 KB).
pub const READ_CHUNK: usize = 32 * 1024;

/// Read the next piece of the display stream into the buffer that becomes
/// the websocket frame. An empty frame means the server closed.
///
/// axum 0.8's `Message::Binary` takes a `Bytes`, which takes a `Vec` over
/// without copying it, so each frame is still its own allocation; reading
/// into a buffer the loop keeps and copying out of it pays that allocation
/// *and* a copy of every byte the session carries.
/// Reading straight into the frame's own buffer pays the allocation alone
/// (PRX-PERF). `read_buf` appends to the buffer's spare capacity, so the
/// frame ends up exactly as long as the read was.
///
/// A frame is at most `READ_CHUNK` bytes, since `read_buf` fills spare
/// capacity and no more; it is not a whole PDU and is not meant to be. The
/// relay forwards a byte stream and the browser reassembles.
///
/// # Errors
///
/// Whatever the read returned, which ends the session as a target failure.
pub async fn read_frame<R: AsyncRead + Unpin>(rx: &mut R) -> std::io::Result<Vec<u8>> {
    let mut frame = Vec::with_capacity(READ_CHUNK);
    rx.read_buf(&mut frame).await?;
    Ok(frame)
}

/// Byte and frame counters for one relay direction.
#[derive(Default)]
pub struct Direction {
    frames: AtomicU64,
    bytes: AtomicU64,
}

impl Direction {
    /// Count one frame of `n` bytes.
    pub fn add(&self, n: usize) {
        self.frames.fetch_add(1, Ordering::Relaxed);
        self.bytes.fetch_add(n as u64, Ordering::Relaxed);
    }

    /// The `N frames / M bytes` text used in the session close line.
    pub fn summary(&self) -> String {
        format!(
            "{} frames / {} bytes",
            self.frames.load(Ordering::Relaxed),
            self.bytes.load(Ordering::Relaxed)
        )
    }
}

/// How a session ended, in the relay or before it began: the text of the
/// close line, and the code the page reads when the browser's socket can
/// still carry a close frame.
///
/// The relay ends for four reasons that are nobody's failure and four that
/// are. The step before it, which builds and sends the policy frame, ends a
/// session for three failures of its own, `NO_ROOTS`, `POLICY_UNSENDABLE`
/// and `MALFORMED_TARGET` (the last unreachable since the name is checked
/// before the dial), and with `BROWSER_GONE` when the frame cannot be sent,
/// or not within `--idle-timeout`. Before the dial, where no session has
/// opened and no close line follows, a page of another build is refused
/// with `OLDER_PAGE` or `OTHER_PAGE`. Failure or not is the whole point of
/// the code: a page
/// that reconnects on 1011 and reports 1000 to the user does the wrong
/// thing both ways if a lost session and a finished one look alike
/// (PRX-18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SessionEnd {
    /// `None` when no close frame of the relay's goes to the browser: its
    /// socket is already broken, so the page is left with the abnormal 1006
    /// its runtime makes up, or it closed first and its own closing
    /// handshake is what gets answered. The reason below is then for the
    /// log alone.
    code: Option<u16>,
    reason: &'static str,
}

impl SessionEnd {
    /// The browser closed the websocket, or its stream simply ended.
    const BROWSER_ENDED: Self = Self::normal("browser side ended");
    /// A page with no version marker on its URL, which predates the marker
    /// (BT-W3): refused after the upgrade and before the dial, where no
    /// session has opened, so no close line follows it.
    const OLDER_PAGE: Self = Self {
        code: Some(CLOSE_POLICY_VIOLATION),
        reason: "page from an older build: reload",
    };
    /// A page whose marker names another version than this relay's, which
    /// may be older or newer: refused as `OLDER_PAGE` is.
    const OTHER_PAGE: Self = Self {
        code: Some(CLOSE_POLICY_VIOLATION),
        reason: "page from another build: reload",
    };
    /// The target closed its connection, a read returned end of file,
    /// after its first byte: before it, the target is `SERVER_FAILED`.
    const SERVER_ENDED: Self = Self::normal("server side ended");
    /// No byte moved either way for `--idle-timeout` (PRX-06).
    const IDLE: Self = Self::normal("idle");
    /// The session reached `--max-session-duration` (PRX-20).
    const MAX_DURATION: Self = Self::normal("max duration");
    /// A read from or a write to the target failed: the session is lost,
    /// and the leg that lost it is the target's. One reason for both
    /// directions, since which of them noticed says what the target was
    /// doing (PRX-02). A target that closed before its first byte is this
    /// too, not `SERVER_ENDED`: it never began a session (BT-P3).
    const SERVER_FAILED: Self = Self {
        code: Some(CLOSE_UPSTREAM_FAILED),
        reason: "server side failed",
    };
    /// A frame from the browser the relay could not read: one over
    /// `MAX_WS_MESSAGE`, or one that is not a websocket frame at all; or one
    /// that is not RDP's, a first message that does not start as a TPKT
    /// does, or a second sent before the target's first byte has passed
    /// (`rdp_shaped_request`). Such a frame leaves the socket writable, so
    /// the close is sent. One refused for its shape was read whole, and the
    /// closing handshake after it lets the page read this. After one the
    /// websocket layer could not read, nothing past it can be read, the
    /// browser's answer included (the stream is over), so the socket is let
    /// go of at once, with what is unread, most of an oversized frame above
    /// all, making the end a reset that can erase the close before the page
    /// reads it (Q3-04, `docs/audit/2026-11-06-release-review/`;
    /// `a_message_past_the_bound_is_rejected`). The page sends neither kind.
    /// A socket that broke under the read is `BROWSER_GONE`, not this
    /// (`browser_read_failed`).
    ///
    /// 1008 for all of them, the oversized frame included where RFC 6455
    /// 7.4.1 has 1009 and invalid UTF-8 in a Text where it has 1007: each
    /// is the page sending what this relay does not take, which one code
    /// says, and the page reads the reason rather than the code (PX-38).
    const BROWSER_FAILED: Self = Self {
        code: Some(CLOSE_POLICY_VIOLATION),
        reason: "unexpected message",
    };
    /// The target's first byte is not a TPKT's (`rdp_shaped_reply`), so
    /// it is some other service an allowlist rule happens to reach, and
    /// nothing of it goes to the browser. The target's fault, so 1011, as
    /// for a target that failed; the reason names no more of it than that.
    const NOT_RDP: Self = Self {
        code: Some(CLOSE_UPSTREAM_FAILED),
        reason: "target is not RDP",
    };
    /// Writing to the browser failed, or a read from it broke (a reset, a
    /// connection lost: `browser_read_failed`), so the browser's socket is
    /// what broke and no code of ours can reach it; or the websocket layer
    /// refused a frame because what it already holds for the browser is at
    /// its bound (BT-P2), a socket full rather than broken, of a browser
    /// that makes the relay queue and reads nothing; or, for the policy
    /// frame, the browser did not take it within `--idle-timeout`, which
    /// leaves its socket as full as a broken one. None of these can carry a
    /// close of ours.
    const BROWSER_GONE: Self = Self {
        code: None,
        reason: "browser side failed",
    };
    /// A target whose name the policy frame's writer refused after the
    /// dial. Unreachable: the name is held to the frame's rule before the
    /// dial (`remo_tls::check_frame_name`), where a name rustls takes as
    /// no TLS server name, such as `127.1`, is refused with no session
    /// opened (BT-P5 and its follow-up). Kept so that the writer's refusal
    /// of a name stays the browser's fault, closed as the refusal before the
    /// dial is, should the two ever part, and the session that opened ends
    /// with its close line (TLS-04).
    const MALFORMED_TARGET: Self = Self {
        code: Some(CLOSE_POLICY_VIOLATION),
        reason: "malformed target",
    };
    /// Verification is on, no pin is given, and no root certificate at all
    /// could be loaded, so the browser would have been told to check the
    /// server against nothing; every session fails this way until the
    /// operator names a root (`--server-ca`) or the system bundle has one,
    /// which `main` says at start-up. This and nothing else (BT-P5): close
    /// reasons are fixed strings (PRX-18), so the `error` line before the
    /// close is what carries the writer's own message.
    const NO_ROOTS: Self = Self {
        code: Some(CLOSE_UPSTREAM_FAILED),
        reason: "no root certificates",
    };
    /// The policy frame could not be sent: the policy is more than the frame
    /// carries (more pins or anchors than its caps, an anchor field over its
    /// cap, or a frame over 1 MiB), or its build did not return within
    /// --idle-timeout, or found every build slot taken by builds that had
    /// not (`build_policy_frame`). `main` writes one frame at start-up and
    /// refuses to run with a policy the frame cannot carry, so the binary
    /// meets that only if the system bundle, which every session reads
    /// again, has grown past the caps since; a caller of
    /// `build_router_with_server_tls` that skips that check meets it for
    /// every session. The relay's own failure, so 1011, and its `error` line
    /// names the cause.
    const POLICY_UNSENDABLE: Self = Self {
        code: Some(CLOSE_UPSTREAM_FAILED),
        reason: "policy cannot be sent",
    };

    const fn normal(reason: &'static str) -> Self {
        Self {
            code: Some(CLOSE_SESSION_ENDED),
            reason,
        }
    }
}

/// Whether the browser's first message has RDP's shape: it starts with the
/// first two bytes of a TPKT header, the version 3 and the reserved 0 (RFC
/// 1006 section 6), as the X.224 Connection Request every RDP login opens
/// with does (MS-RDPBCGR 2.2.1.1). The browser sends a PDU per message, so
/// its first message holds the whole header, and one too short for these
/// two bytes is not a Connection Request.
///
/// Two byte comparisons, and no parser: the relay reads nothing of the
/// session, and these bytes come before TLS, where the path already shows
/// them. What it is for is the allowlist: without it, a relay of bytes it
/// cannot read tunnels to any service a rule permits (decided 2026-10-10).
pub(crate) fn rdp_shaped_request(first: &[u8]) -> bool {
    first.starts_with(&[0x03, 0x00])
}

/// Whether the target's first bytes have RDP's shape: the first is a
/// TPKT's version, 3 (RFC 1006 section 6), with which an RDP server's
/// Connection Confirm starts (MS-RDPBCGR 2.2.1.2). One byte is all a read
/// need return, so the version alone passes, and what follows it is
/// relayed unread like everything after. An empty read is the end of the
/// stream, which the relay sees first; given one here, the answer is no.
pub(crate) fn rdp_shaped_reply(first: &[u8]) -> bool {
    first.first() == Some(&0x03)
}

/// Copy bytes between the browser's websocket and the RDP server in both
/// directions until either side closes, `idle_timeout` passes with no byte
/// moving either way, or the session reaches `max_duration`; then let go of
/// the target, give the browser its close within `idle_timeout` and take its
/// answer (`take_the_browsers_close`), and log a per-direction summary and
/// why it ended. It reads nothing of what it carries, the X.224 exchange
/// and then the browser's TLS records, but the
/// first bytes each way, which must have RDP's shape before they cross
/// (`rdp_shaped_request`, `rdp_shaped_reply`); until the target's have, the
/// browser's Connection Request is the one thing that crosses.
pub(crate) async fn relay<R, W>(
    socket: WebSocket,
    mut server_rx: R,
    mut server_tx: W,
    session: &str,
    limits: &SessionLimits,
) where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let SessionLimits {
        idle_timeout,
        max_session_duration: max_duration,
        keepalive,
        log_browser_debug,
        ..
    } = *limits;
    // How many of the page's debug lines the log takes from this session:
    // none unless the operator asked for them.
    let max_debug_lines = if log_browser_debug {
        MAX_DEBUG_LINES
    } else {
        0
    };
    let (mut ws_sink, mut ws_stream) = socket.split();
    let up = Direction::default();
    let down = Direction::default();
    // When a byte last moved, as milliseconds since the relay started. Both
    // copy futures write it and the idle timer reads it, so it is an atomic
    // rather than a `Cell`: the session runs in a spawned task, which a
    // shared `Cell` would make `!Send`. The clock is tokio's, so a test can
    // pause it. Milliseconds because the timeout is minutes, not
    // microseconds, and u64 of them outlast any process by far: `elapsed`
    // counts in `u128`, and it takes half a billion years of one session to
    // need more than the `u64` this narrows to. Saturating rather than
    // wrapping there keeps the deadline in the future, so a session that
    // somehow got that far would not be closed as idle while it is busy.
    let started = tokio::time::Instant::now();
    let last_activity = AtomicU64::new(0);
    let touch = || {
        let elapsed = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        last_activity.store(elapsed, Ordering::Relaxed);
    };
    let idle_deadline =
        || started + Duration::from_millis(last_activity.load(Ordering::Relaxed)) + idle_timeout;
    // Whether the target's first bytes have had RDP's shape. Set by the
    // server-to-browser copy before it sends them on, so it is set before
    // the browser can have seen the Confirm and answered it. An atomic for
    // the reason `last_activity` is one.
    let target_is_rdp = AtomicBool::new(false);

    // The page's ping, for the arm that owns `ws_sink` to answer
    // (docs/design/2026-11-17-a-round-trip-of-our-own.md): room for one, so
    // a ping that comes while one waits is dropped and nothing queues.
    let (ping_tx, mut ping_rx) = tokio::sync::mpsc::channel::<String>(1);

    let ws_to_server = async {
        let mut first = true;
        let mut notes = 0;
        let mut debug_lines = 0;
        while let Some(msg) = ws_stream.next().await {
            match msg {
                Ok(Message::Binary(data)) => {
                    // Nothing crosses before it has RDP's shape: the first
                    // message must, and an RDP client sends nothing between
                    // its Connection Request and the Confirm, so one more
                    // before the target has passed is not RDP's either, and
                    // relaying it would feed a service that never answers.
                    // Refused rather than held, so that the browser's close
                    // in that wait is read at once.
                    if std::mem::take(&mut first) {
                        if !rdp_shaped_request(&data) {
                            log::warn!(
                                "[{session}] browser's first message is not RDP: it does not start a TPKT header, nothing of it relayed"
                            );
                            return (SessionEnd::BROWSER_FAILED, None);
                        }
                    } else if !target_is_rdp.load(Ordering::Relaxed) {
                        log::warn!(
                            "[{session}] browser sent again before the target answered, which an RDP client never does, nothing of it relayed"
                        );
                        return (SessionEnd::BROWSER_FAILED, None);
                    }
                    log::trace!("[{session}] browser -> server {} bytes", data.len());
                    up.add(data.len());
                    touch();
                    if let Err(e) = server_tx.write_all(&data).await {
                        log::debug!("[{session}] write to server failed: {e}");
                        return (SessionEnd::SERVER_FAILED, None);
                    }
                }
                // Its code goes to the close line, never its reason, which
                // is the page's (docs/design/2026-10-19-reconnect.md).
                Ok(Message::Close(frame)) => {
                    log::debug!("[{session}] browser closed the websocket");
                    let code = frame.map(|f| f.code);
                    return (SessionEnd::BROWSER_ENDED, Some(BrowserClose::Frame(code)));
                }
                // The page's note of how its last connection ended, once the
                // relay runs (docs/design/2026-10-21-end-reports.md). The
                // one text of a client's the log carries, against PRX-13's
                // rule, so bounded: quoted, cut, and a few a session.
                Ok(Message::Text(text))
                    if notes < MAX_NOTES
                        && target_is_rdp.load(Ordering::Relaxed)
                        && text.starts_with(NOTE_PREFIX) =>
                {
                    notes += 1;
                    log::info!(
                        "browser note from {session}: {:?}",
                        client_text(&text, NOTE_PREFIX)
                    );
                }
                // The page's layout lines, for a repro from a phone, where
                // the operator chose to take them (--log-browser-debug,
                // docs/design/2026-10-28-debug-lines-to-the-proxy.md):
                // bounded as a note is, many more a session.
                Ok(Message::Text(text))
                    if debug_lines < max_debug_lines
                        && target_is_rdp.load(Ordering::Relaxed)
                        && text.starts_with(DEBUG_PREFIX) =>
                {
                    debug_lines += 1;
                    log::info!(
                        "browser debug line from {session}: {:?}",
                        client_text(&text, DEBUG_PREFIX)
                    );
                }
                // The page timing the path to here, once the relay runs: its
                // number goes to the other arm, which answers it in order
                // with what it relays. Not activity, and nothing of it is
                // relayed, counted or logged; a ping while one waits is
                // dropped (`try_send` on room for one).
                Ok(Message::Text(text))
                    if target_is_rdp.load(Ordering::Relaxed) && ping_number(&text).is_some() =>
                {
                    if let Some(number) = ping_number(&text) {
                        let _ = ping_tx.try_send(format!("{PONG_PREFIX}{number}"));
                    }
                }
                // A text or a ping is nothing the session carries; the
                // websocket layer answers the ping. Named by kind and length
                // alone (PRX-13).
                Ok(other) => log::trace!("[{session}] ignoring {}", describe_message(&other)),
                Err(e) => {
                    log::debug!("[{session}] websocket read failed: {e}");
                    let end = browser_read_failed(&e);
                    // A stream that ended without a close frame; a reset is
                    // `browser side failed`, which says enough.
                    let how = (end == SessionEnd::BROWSER_ENDED).then_some(BrowserClose::NoFrame);
                    return (end, how);
                }
            }
        }
        // The stream ended without a close frame: the browser is gone, but
        // it went quietly and there was nothing wrong with the session.
        (SessionEnd::BROWSER_ENDED, Some(BrowserClose::NoFrame))
    };

    let server_to_ws = async {
        // A keepalive ping on an otherwise idle connection, so a stateful
        // middlebox on the path does not drop a still desktop's connection as
        // idle and leave the browser the abnormal 1006
        // (`docs/design/2026-10-19-websocket-keepalive.md`). It is sent from
        // this arm, which owns `ws_sink`, and the browser answers each with a
        // Pong the other arm ignores. The ping is not activity: `touch()` is
        // called only for a frame that crossed, so `idle_timeout` stays a
        // measure of real relay traffic. The first tick is one interval in,
        // not at connect, and `read_frame` is cancel-safe (one `read_buf`,
        // taking no bytes when the tick wins the race), so a frame the tick
        // interrupts is read whole on the next turn.
        let mut keepalive = keepalive.map(|period| {
            let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            tick
        });
        loop {
            let ping_due = async {
                match keepalive.as_mut() {
                    Some(tick) => {
                        tick.tick().await;
                    }
                    None => std::future::pending::<()>().await,
                }
            };
            let frame = tokio::select! {
                frame = read_frame(&mut server_rx) => frame,
                // The answer to the page's ping, behind whatever this arm
                // was sending: a connection that stalls holds it as it
                // holds the picture, which is what the page times. `recv`
                // is cancel-safe, and the other arm holds the sender for as
                // long as the relay runs.
                Some(pong) = ping_rx.recv() => {
                    if let Err(e) = ws_sink.send(Message::Text(pong.into())).await {
                        log::debug!("[{session}] answer to the browser's ping failed: {e}");
                        return SessionEnd::BROWSER_GONE;
                    }
                    continue;
                }
                () = ping_due => {
                    if let Err(e) = ws_sink.send(Message::Ping(Vec::<u8>::new().into())).await {
                        log::debug!("[{session}] keepalive ping to browser failed: {e}");
                        return SessionEnd::BROWSER_GONE;
                    }
                    log::trace!("[{session}] keepalive ping sent");
                    continue;
                }
            };
            match frame {
                Ok(frame) if frame.is_empty() => {
                    // An end before the target's first byte is no session
                    // that ran: a port forwarder whose backend is down
                    // accepts and closes, and a page told 1000 would report
                    // a clean end of a session that never began (BT-P3).
                    if target_is_rdp.load(Ordering::Relaxed) {
                        log::debug!("[{session}] server closed the connection");
                        return SessionEnd::SERVER_ENDED;
                    }
                    log::debug!("[{session}] server closed the connection before its first byte");
                    return SessionEnd::SERVER_FAILED;
                }
                Ok(frame) => {
                    // Checked at the first byte the target sends, whether or
                    // not the browser has sent anything: a service that
                    // speaks first, as SSH does, is refused before the
                    // browser sees a byte of it.
                    if !target_is_rdp.load(Ordering::Relaxed) {
                        if !rdp_shaped_reply(&frame) {
                            log::warn!(
                                "[{session}] target is not RDP: its first byte does not start a TPKT header, nothing of it relayed"
                            );
                            return SessionEnd::NOT_RDP;
                        }
                        target_is_rdp.store(true, Ordering::Relaxed);
                    }
                    log::trace!("[{session}] server -> browser {} bytes", frame.len());
                    down.add(frame.len());
                    touch();
                    if let Err(e) = ws_sink.send(Message::Binary(frame.into())).await {
                        log::debug!("[{session}] write to browser failed: {e}");
                        return SessionEnd::BROWSER_GONE;
                    }
                }
                Err(e) => {
                    log::debug!("[{session}] read from server failed: {e}");
                    return SessionEnd::SERVER_FAILED;
                }
            }
        }
    };

    // A session with nothing left to do ends by itself; one that nobody is
    // using any more does not, so the third arm ends that one (PRX-06).
    let idle = async {
        loop {
            let until = idle_deadline();
            tokio::time::sleep_until(until).await;
            // A frame that arrived while the timer ran moved the deadline
            // past it; only when it did not has the session really been
            // quiet for the whole timeout.
            if idle_deadline() <= until {
                return;
            }
        }
    };

    // The idle arm above never fires for a session that keeps answering,
    // and a tab left at a login screen does exactly that: the server draws
    // a cursor, the browser acks it, and the pair hold a session slot, two
    // sockets and a task for as long as the tab is open. The fourth arm is
    // the operator's ceiling on that (PRX-20).
    let capped = async {
        match max_duration {
            Some(max) => tokio::time::sleep_until(started + max).await,
            // With no cap this arm simply never completes, leaving the
            // select to watch the other three.
            None => std::future::pending().await,
        }
    };

    // How the browser's side ended, when it did, for the close line.
    let (end, browser) = tokio::select! {
        ended = ws_to_server => ended,
        end = server_to_ws => (end, None),
        // What the close line says when the relay itself ended the
        // session; the configured timeout is in the startup line.
        () = idle => (SessionEnd::IDLE, None),
        () = capped => (SessionEnd::MAX_DURATION, None),
    };
    // The select drops the copy futures, which ends their borrows of the
    // target's halves and frees the sink for the last frame of the session.
    // The target is let go of first, before anything the browser has to
    // take: it sees the session end, and its socket is released, whatever
    // state the browser's socket is in (BT-P1).
    drop(server_rx);
    drop(server_tx);
    // The last frame of the session: dropping the socket instead leaves the
    // page with an abnormal close and no reason, the same 1006 a crash would
    // give (PRX-18). Whichever side ended or failed, the reason names it in
    // the relay's own words and never in the target's, and the code says
    // whose fault it was -- except where the browser's own socket is what
    // broke, which is the one end with no code to send.
    //
    // A browser that closed first already has its answer queued by the
    // websocket layer, so no close of ours is tried (the layer would refuse
    // it, and tokio-tungstenite wrote each refusal at `debug` as "Sending
    // after closing is not allowed"), and the flush is what sends that
    // answer (RFC 6455 section 5.5.1): without it the socket dropped with
    // the answer unwritten, which reached the page as a reset and the
    // abnormal 1006 instead of the normal closure it asked for (PRX-18).
    // Its close was read, so nothing of the browser's is left to take.
    // After a close of ours the flush is already done, and on a socket that
    // broke it is nothing.
    //
    // Both are given `idle_timeout` and no longer, as the close before the
    // relay is (`end_before_the_relay`): a browser that keeps its TCP alive
    // and reads nothing, a frozen tab, would otherwise hold them waiting on
    // a full socket for ever, and with them the session's slot and its
    // connection slot, past --idle-timeout and --max-session-duration both
    // (BT-P1). Past it the browser's socket is dropped without its close,
    // and the close line is written all the same.
    //
    // `true` when a close of ours has gone out and the flush behind it
    // finished: the browser's input up to its close is then read.
    let browser_closed = matches!(browser, Some(BrowserClose::Frame(_)));
    let closing = async {
        if browser_closed {
            let _ = ws_sink.flush().await;
            return false;
        }
        if let Some(code) = end.code {
            let _ = ws_sink
                .send(Message::Close(Some(CloseFrame {
                    code,
                    reason: end.reason.into(),
                })))
                .await;
        }
        ws_sink.flush().await.is_ok() && end.code.is_some()
    };
    match tokio::time::timeout(idle_timeout, closing).await {
        // The input the browser sent while the relay was ending, unread
        // since the select dropped the copy that read it, is read now, up to
        // the browser's own close (R4-01).
        Ok(true) => take_the_browsers_close(&mut ws_stream).await,
        Ok(false) => {}
        Err(_) => log::debug!(
            "[{session}] the browser took no close within {idle_timeout:?}, dropping its socket"
        ),
    }
    log_session_closed(session, end.reason, browser, &up, &down);
}

/// How the browser's side ended a session, for its close line
/// (`docs/design/2026-10-19-reconnect.md`): a page that goes away sends a
/// Close frame, and a connection cut on the way sends none, which is what
/// tells a tab closed from a network that dropped it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BrowserClose {
    /// A Close frame, with its status code if it had one (RFC 6455 7.4).
    /// Its reason is the page's to write and is never logged.
    Frame(Option<u16>),
    /// The stream ended with no Close frame.
    NoFrame,
}

impl BrowserClose {
    /// The clause the close line takes after its reason.
    fn clause(self) -> String {
        match self {
            Self::Frame(Some(code)) => format!(", close code {code}"),
            Self::Frame(None) => ", close frame without a code".to_owned(),
            Self::NoFrame => ", no close frame".to_owned(),
        }
    }
}

/// The line a session that opened ends with, relayed or not: why it ended,
/// how the browser's side ended when it did, and the frames and bytes each
/// direction carried, as the logging conventions ask of every proxied
/// session. One that ended before the relay began has carried nothing, and
/// says so, rather than leaving its `session opened` line without an end
/// (TLS-04).
fn log_session_closed(
    session: &str,
    reason: &str,
    browser: Option<BrowserClose>,
    up: &Direction,
    down: &Direction,
) {
    let how = browser.map(BrowserClose::clause).unwrap_or_default();
    log::info!(
        "session closed: {session} ({reason}{how}, browser -> server {}, server -> browser {})",
        up.summary(),
        down.summary()
    );
}

/// End a session before the relay has carried anything: the target let go
/// of, the close the page reads, where it has a code (PRX-18), then the
/// session's close line, which names the same reason (TLS-04).
///
/// The target goes first, as at the relay's end (BT-P1), so that it is not
/// held while the browser takes its close and answers it. The close is
/// given `idle_timeout` and no longer: a browser that has stopped reading
/// would otherwise hold the session here, and its slots with it, as it
/// could hold the frame's send (decided 2026-10-10). Past it the close is
/// given up and the line written all the same.
async fn end_before_the_relay(
    socket: &mut WebSocket,
    target: TcpStream,
    session: &str,
    end: SessionEnd,
    idle_timeout: Duration,
) {
    drop(target);
    if let Some(code) = end.code {
        let _ = tokio::time::timeout(idle_timeout, close_session(socket, code, end.reason)).await;
    }
    // Before the relay the browser's side has not been read, so there is
    // nothing to say of how it ended.
    log_session_closed(
        session,
        end.reason,
        None,
        &Direction::default(),
        &Direction::default(),
    );
}

/// What starts a browser note, a Text message the relay logs.
const NOTE_PREFIX: &str = "NOTE: ";
/// What the page's ping starts with, a websocket Text message `PING: <n>`,
/// and what its answer does, `PONG: <n>`: the page times the path to the
/// proxy by the pair (docs/design/2026-11-17-a-round-trip-of-our-own.md).
const PING_PREFIX: &str = "PING: ";
const PONG_PREFIX: &str = "PONG: ";
/// The most digits of a ping's number: a `u32`'s.
const PING_MAX_DIGITS: usize = 10;

/// The number of a ping, `PING: <n>` with `n` one to [`PING_MAX_DIGITS`]
/// decimal digits and nothing else, as its digits; `None` for any other
/// text, which is answered with nothing.
fn ping_number(text: &str) -> Option<&str> {
    let number = text.strip_prefix(PING_PREFIX)?;
    let digits = !number.is_empty()
        && number.len() <= PING_MAX_DIGITS
        && number.bytes().all(|b| b.is_ascii_digit());
    digits.then_some(number)
}
/// How many notes a session's log takes; past it they are ignored as any
/// other Text message is.
const MAX_NOTES: u32 = 4;
/// How much of a note, or of a debug line, the log takes, in bytes.
const NOTE_MAX_BYTES: usize = 300;
/// What starts one of the page's debug lines, a Text message the relay
/// logs with --log-browser-debug.
const DEBUG_PREFIX: &str = "DEBUG: ";
/// How many debug lines a session's log takes with --log-browser-debug;
/// past it they are ignored as any other Text message is.
const MAX_DEBUG_LINES: u32 = 200;

/// A note's or debug line's text after its `prefix`, cut to
/// [`NOTE_MAX_BYTES`] at a character boundary.
fn client_text<'a>(message: &'a str, prefix: &str) -> &'a str {
    let text = message.strip_prefix(prefix).unwrap_or(message);
    let mut end = text.len().min(NOTE_MAX_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Name a websocket frame by kind and length for a log line. Everything a
/// client controls stays out: the text of a `Text` frame, the payload of a
/// binary or control frame and the reason of a `Close` frame would all let
/// the client write into our log, and `Debug` escaping grows what it wrote
/// (PRX-13).
fn describe_message(msg: &Message) -> String {
    match msg {
        Message::Text(t) => format!("text frame, {} bytes", t.len()),
        Message::Binary(b) => format!("binary frame, {} bytes", b.len()),
        Message::Ping(b) => format!("ping frame, {} bytes", b.len()),
        Message::Pong(b) => format!("pong frame, {} bytes", b.len()),
        Message::Close(Some(f)) => format!("close frame, code {}", f.code),
        Message::Close(None) => "close frame".to_string(),
    }
}

/// Close the browser's websocket with `code` and a reason the page can read
/// without learning anything about the target (PRX-18), then wait for the
/// browser's close in answer (`take_the_browsers_close`).
async fn close_session(socket: &mut WebSocket, code: u16, reason: &'static str) {
    let sent = socket
        .send(Message::Close(Some(CloseFrame {
            code,
            reason: reason.into(),
        })))
        .await;
    if sent.is_ok() {
        take_the_browsers_close(socket).await;
    }
}

/// How long the relay waits, once its close frame has gone to the browser,
/// for the close that answers it (R4-01,
/// `docs/audit/2026-11-06-release-review/`).
///
/// The browser may have sent more before it read the relay's close, the
/// page's Connection Request above all, which it sends as the socket opens
/// and which a refusal after a slow dial finds unread. A socket dropped
/// with bytes unread ends in a reset rather than a FIN, and a reset may
/// erase the close from the browser's buffers before the page reads it
/// (RFC 9112 9.6 says the same of HTTP): Chrome 158 reported the abnormal
/// 1006 with no reason in 10 runs of 12 (measured for R4-01), and the card
/// said the network had dropped the connection to a proxy that was there,
/// about a server that was not. RFC 6455 has the closing handshake finish
/// before the server closes the TCP connection (5.5.1, 7.1.1). A browser
/// answers from its network stack, at once; one that has gone never does,
/// and this is how long it can hold its session and connection slots for
/// that: a few seconds, not `--idle-timeout`, which may be hours.
const CLOSE_ANSWER_TIMEOUT: Duration = Duration::from_secs(5);

/// Read and drop what the browser sends after the relay's close frame, up
/// to the close that answers it or the end of its stream, for at most
/// `CLOSE_ANSWER_TIMEOUT`, so that the socket is let go of with nothing
/// unread (R4-01). The session is over: nothing read is relayed, counted
/// or logged (PRX-13). A browser that closed first has had its answer and
/// has nothing more to send, and the read ends at once.
async fn take_the_browsers_close<S>(browser: &mut S)
where
    S: futures_util::Stream<Item = Result<Message, axum::Error>> + Unpin,
{
    let answered = async {
        while let Some(Ok(message)) = browser.next().await {
            if matches!(message, Message::Close(_)) {
                break;
            }
        }
    };
    let _ = tokio::time::timeout(CLOSE_ANSWER_TIMEOUT, answered).await;
}

/// Which build a page is from, by the version marker on its WebSocket URL,
/// the value of its `policy=` (BT-W3): the version of the policy frame it
/// reads, as the page's `WsTransport::connect` writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageBuild {
    /// It names this relay's frame version.
    This,
    /// It has no marker, so it predates the marker (decided 2026-10-10).
    Older,
    /// It names another version, an empty one included: older or newer, the
    /// relay cannot tell which, so it is not told it is older (added
    /// 2026-10-11 by the review's follow-up; kept 2026-10-16: the remedy,
    /// a reload, is the same either way, and the proxy's page is the one
    /// that matches it).
    Another,
}

/// The build a page is from, by `marker`, the value of `policy=` in its
/// query if it sent one.
pub(crate) fn page_build(marker: Option<&str>) -> PageBuild {
    match marker {
        None => PageBuild::Older,
        Some(marker) if marker == remo_tls::VERSION.to_string() => PageBuild::This,
        Some(_) => PageBuild::Another,
    }
}

/// Refuse a socket whose page is from another build than this relay's
/// (`page_build`), with a reason the page shows as it is. It runs where
/// `handle_socket` would, after the upgrade, since a page reads no reason
/// from a refused upgrade, and in its place, so before the dial and such a
/// page costs the target nothing: a tab left open across a deploy would
/// otherwise read the policy frame's `rrpf` as a fast-path header and wait
/// 30 s, or fail with an X.224 error that names nothing it can act on
/// (BT-W3). The line names what was expected and nothing the page sent,
/// its marker's value included; the connect line before it already names
/// the target.
async fn refuse_a_page_of_another_build(
    mut socket: WebSocket,
    client: &str,
    end: SessionEnd,
    why: &str,
) {
    log::warn!(
        "rejecting websocket client {client}: {why} {}",
        remo_tls::VERSION
    );
    if let Some(code) = end.code {
        close_session(&mut socket, code, end.reason).await;
    }
}

/// Why `build_policy_frame` gave no frame.
enum FrameBuildError {
    /// Every slot of the ceiling on builds is taken, by builds that may
    /// have been given up on and still run; this many there are.
    Busy(usize),
    /// The build did not return within this long.
    TimedOut(Duration),
    /// The writer refused the policy or the name.
    Refused(FrameError),
    /// The runtime is shutting down, and the session goes with it.
    Cancelled,
}

/// The tail of the `error` line for a build that gave no frame: written
/// after "policy frame not built", so that a line names the session first.
impl std::fmt::Display for FrameBuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FrameBuildError::Busy(max) => write!(f, ": all {max} frame builds are in use"),
            FrameBuildError::TimedOut(timeout) => write!(f, " within {timeout:?}"),
            FrameBuildError::Refused(e) => write!(f, ": {e}"),
            FrameBuildError::Cancelled => f.write_str(": the runtime is shutting down"),
        }
    }
}

/// Build the policy frame for `name` on the blocking pool, giving the build
/// `timeout` and holding a slot of `builds` for as long as it really runs
/// (the BT-P4 follow-up of `docs/audit/2026-10-10-browser-tls.md`).
///
/// With the default policy a build reads the system root bundle and parses
/// every certificate in it, file I/O and PEM and webpki work that is the
/// blocking pool's and not a runtime worker's (BT-P4). And it may never
/// return: a `SSL_CERT_FILE` or `SSL_CERT_DIR` that names a FIFO or a hung
/// mount holds the read for ever, and held the session's slot, its
/// connection slot and its target socket with it. So the wait is given
/// `timeout`, --idle-timeout, as every step from the dial on is.
///
/// Giving up on the wait does not stop the read, and cannot, so this is
/// `with_connect_timeout`'s pattern (PRX-08): the slot is moved into the
/// blocking task and comes back only when its thread does, and a session
/// that asks while every slot is out is refused at once instead of parking
/// another thread of the pool. Without the slot riding along, each session
/// given up on would leave a thread behind, and a hung mount would walk the
/// relay into the pool's 512 threads, the dials' `getaddrinfo` included.
async fn build_policy_frame(
    server_tls: &ServerTls,
    name: &str,
    timeout: Duration,
    builds: &ConcurrencyLimit,
) -> Result<remo_tls::WrittenFrame, FrameBuildError> {
    let Some(slot) = builds.try_acquire() else {
        return Err(FrameBuildError::Busy(builds.max()));
    };
    let server_tls = server_tls.clone();
    let name = name.to_owned();
    let build = tokio::task::spawn_blocking(move || {
        let frame = server_tls.policy_frame(&name);
        drop(slot);
        frame
    });
    match tokio::time::timeout(timeout, build).await {
        Ok(Ok(frame)) => frame.map_err(FrameBuildError::Refused),
        // The writer does not panic; were it to, the panic goes on as it
        // would have from the session's task, where the frame was built
        // before BT-P4. The slot was dropped with the closure's unwinding.
        Ok(Err(e)) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        Ok(Err(_)) => Err(FrameBuildError::Cancelled),
        Err(_) => Err(FrameBuildError::TimedOut(timeout)),
    }
}

/// Send the browser one step line, if the session has one left
/// (`StepBudget`), under `timeout`, --idle-timeout, as every send before
/// the relay is.
///
/// A line the browser did not take is not fatal by itself and stops the
/// session's steps: the policy frame's send, which follows a dial that
/// succeeded, is what ends a session whose browser is gone and says so in
/// its line, and a dial that failed ends the session anyway.
async fn send_step(socket: &mut WebSocket, budget: &mut StepBudget, text: &str, timeout: Duration) {
    let Some(message) = budget.message(text) else {
        return;
    };
    let sent = tokio::time::timeout(timeout, socket.send(Message::Text(message.into()))).await;
    if !matches!(sent, Ok(Ok(()))) {
        budget.stop();
    }
}

/// Wait for `dial`, sending the browser each step it reports on `lines` as
/// it arrives, and after it returns the ones it reported on its way out.
/// Without `lines`, --show-dial-steps off, this is the wait alone.
///
/// While a step is being sent the wait is not polled, so a dial that ran
/// out of --connect-timeout during a send is seen when the send is done.
/// The dial itself runs in its own task with its slot (PRX-08), and a send
/// is bounded by --idle-timeout, as the frame's send after it is; the first
/// stalled send stops the steps (`send_step`), so the session holds its
/// slots no longer than a browser that never reads already could.
async fn dial_saying_steps<T>(
    socket: &mut WebSocket,
    lines: Option<&mut tokio::sync::mpsc::UnboundedReceiver<String>>,
    budget: &mut StepBudget,
    timeout: Duration,
    dial: impl Future<Output = T>,
) -> T {
    let Some(lines) = lines else {
        return dial.await;
    };
    let mut dial = std::pin::pin!(dial);
    loop {
        tokio::select! {
            // The dial first: once it has returned, every step it reported
            // before that is in the channel, and goes out in order below.
            biased;
            result = &mut dial => {
                while let Ok(text) = lines.try_recv() {
                    send_step(socket, budget, &text, timeout).await;
                }
                return result;
            }
            Some(text) = lines.recv() => send_step(socket, budget, &text, timeout).await,
        }
    }
}

/// The longest `?target=` a session can have, in bytes: the longest name a
/// policy frame carries (`remo_tls::longest_frame_name`, by the frame's own
/// rule rather than a copy of its number) and the longest port. An IPv6
/// literal in its brackets is far shorter. Anything longer is refused
/// before a line quotes it (R4-10, `docs/audit/2026-11-06-release-review/`).
fn longest_target() -> usize {
    remo_tls::longest_frame_name().len() + ":65535".len()
}

/// Relay one websocket session: the dial with its step lines, the policy
/// frame, then the pipe.
/// `client` is who the session belongs to, as `client_label` writes it: the
/// peer, or the client a trusted proxy forwarded for (PRX-12). It names the
/// session in every line logged here and decides nothing.
async fn handle_socket(
    mut socket: WebSocket,
    client: String,
    target: String,
    policy: Arc<TargetPolicy>,
    limits: &SessionLimits,
    dial: &Dialer,
    server_tls: &ServerTls,
) {
    if target.is_empty() {
        log::warn!("rejecting websocket client {client}: missing ?target=host:port");
        close_session(&mut socket, CLOSE_POLICY_VIOLATION, "missing target").await;
        return;
    }
    // Refused by its length alone, before any line quotes it (R4-10): no
    // check after this one could take it, and each would write it out.
    if target.len() > longest_target() {
        log::warn!(
            "rejecting websocket client {client}: malformed target: {} bytes, longer than any a \
             policy frame can name",
            target.len()
        );
        close_session(&mut socket, CLOSE_POLICY_VIOLATION, "malformed target").await;
        return;
    }
    // The target quoted (`quoted`), as the connect line has it (PRX-13,
    // R3-04): the tag is in every line the session logs, and the raw
    // `?target=` text let a `%0A` in it begin a line of the browser's own
    // writing (BT-P11). Its length is bounded above, so the tag is too.
    let session = format!("{client} -> {}", quoted(&target));

    // The host alone is the name the browser verifies the server against,
    // and the name the policy frame carries, parsed the way the policy
    // parses a target: splitting on ':' would make it "[" for the bracketed
    // `[::1]:3389` form and no certificate could match that (PRX-09). A
    // name no frame can carry, such as `127.1`, which the resolver would
    // dial as 127.0.0.1, is the request's fault and is refused here, before
    // the dial, by the frame's own rule, so the target sees nothing of it.
    let name = match split_host_port(&target) {
        Ok((host, _)) => host.to_owned(),
        Err(why) => {
            log::warn!("[{session}] malformed target: {why}");
            close_session(&mut socket, CLOSE_POLICY_VIOLATION, "malformed target").await;
            return;
        }
    };
    if let Err(why) = remo_tls::check_frame_name(&name) {
        log::warn!("[{session}] malformed target: {why}");
        close_session(&mut socket, CLOSE_POLICY_VIOLATION, "malformed target").await;
        return;
    }

    // The first wait of the session and the only one that includes a name
    // lookup, so both bounds of PRX-08 are here: the wait ends at
    // --connect-timeout, and the dial holds a slot of `limits.dials` for as
    // long as it really runs. With --show-dial-steps the dial's steps are
    // sent as it takes them; without it the dial reports to nothing.
    let mut budget = StepBudget::default();
    let (steps, mut lines) = if limits.show_dial_steps {
        let (steps, lines) = DialSteps::channel();
        (steps, Some(lines))
    } else {
        (DialSteps::silent(), None)
    };
    let started = Instant::now();
    let dialed = dial_saying_steps(
        &mut socket,
        lines.as_mut(),
        &mut budget,
        limits.idle_timeout,
        with_connect_timeout(
            dial.dial_with_steps(target.clone(), Arc::clone(&policy), steps),
            limits.connect_timeout,
            &limits.dials,
        ),
    )
    .await;
    let took = started.elapsed();
    // The reason the journal gets is the browser's too with
    // --show-dial-steps, and only then: it tells refused from unreachable
    // from a name that does not resolve, which is PRX-02's oracle. A
    // refusal is the policy's to word for the browser (`shown_refusal`).
    let shown = |why: &str| limits.show_dial_steps.then(|| why.to_owned());
    let tcp = match dialed {
        Ok(t) => t,
        Err(TargetError::Denied(why)) => {
            log::warn!("[{session}] target not allowed: {why}");
            if limits.show_dial_steps {
                // For a name no --allow rule names, that it matches no
                // rule, and nothing of what it resolved to, nor whether it
                // resolved: the journal's reason told the browser both
                // (R3-05, `docs/audit/2026-11-06-release-review/`).
                let told = format!(
                    "target not allowed: {}",
                    policy.shown_refusal(&target, &why)
                );
                send_step(&mut socket, &mut budget, &told, limits.idle_timeout).await;
            }
            close_session(&mut socket, CLOSE_POLICY_VIOLATION, "target not allowed").await;
            return;
        }
        Err(TargetError::Malformed(why)) => {
            // Refused, not unavailable: this never left the relay -- the
            // `?target=` could not be read, so no name was resolved and no
            // address dialled, and a page told the target is unavailable
            // would retry an address that does not exist (PRX-18). The
            // scan oracle of PRX-02 is not in play for the same reason;
            // the text still stays in the log, since it quotes back what
            // the browser sent.
            log::warn!("[{session}] malformed target: {why}");
            close_session(&mut socket, CLOSE_POLICY_VIOLATION, "malformed target").await;
            return;
        }
        Err(TargetError::Io(e)) => {
            // The text of this error separates refused from unreachable
            // from a name that does not resolve, which is the scan oracle
            // of PRX-02; the browser gets the class, the log gets the rest,
            // unless the operator chose to show the browser the rest too.
            let why = format!("tcp connect failed: {e}");
            log::warn!("[{session}] {why}");
            if let Some(why) = shown(&why) {
                send_step(&mut socket, &mut budget, &why, limits.idle_timeout).await;
            }
            close_session(&mut socket, CLOSE_UPSTREAM_FAILED, "target unavailable").await;
            return;
        }
    };
    log::info!("session opened: {session}");
    // Where the relay connected, which every session is told, flag or not
    // (decided 2026-10-19): a target that answered is one the session goes
    // on to reach, so the line opens no oracle PRX-02 closes, and it is the
    // first thing a person reading Details needs. A socket whose peer is
    // already unreadable is the relay's to find out at the first read; the
    // line is left out rather than guessed.
    if let Ok(peer) = tcp.peer_addr() {
        let connected = format!("connected to {peer} in {} ms", took.as_millis());
        send_step(&mut socket, &mut budget, &connected, limits.idle_timeout).await;
    }

    // The one thing the relay says before it pipes: how the browser is to
    // check the server's certificate, as the flags set it, for the name
    // checked before the dial. Built per session, so a CA added to the system bundle needs no
    // restart, and built under --idle-timeout like every step from the dial
    // on (`build_policy_frame`). One that runs out of time, or finds every
    // build slot taken, is the relay's own failure.
    let frame = match build_policy_frame(
        server_tls,
        &name,
        limits.idle_timeout,
        &limits.frame_builds,
    )
    .await
    {
        Ok(frame) => Ok(frame),
        Err(FrameBuildError::Refused(e)) => Err(e),
        Err(FrameBuildError::Cancelled) => return,
        Err(unbuilt) => {
            log::error!("[{session}] policy frame not built{unbuilt}");
            end_before_the_relay(
                &mut socket,
                tcp,
                &session,
                SessionEnd::POLICY_UNSENDABLE,
                limits.idle_timeout,
            )
            .await;
            return;
        }
    };
    match frame {
        Err(FrameError::Name(why)) => {
            log::warn!("[{session}] malformed target: {why}");
            end_before_the_relay(
                &mut socket,
                tcp,
                &session,
                SessionEnd::MALFORMED_TARGET,
                limits.idle_timeout,
            )
            .await;
            return;
        }
        Err(e) => {
            // The writer's message names the cause, which the fixed close
            // reason cannot: no root to send, after which every session
            // fails here until the operator names one, or a policy the
            // frame cannot carry.
            log::error!("[{session}] {e}");
            let end = match e {
                FrameError::NoRoots(_) => SessionEnd::NO_ROOTS,
                FrameError::Unwritable(_) | FrameError::Name(_) => SessionEnd::POLICY_UNSENDABLE,
            };
            end_before_the_relay(&mut socket, tcp, &session, end, limits.idle_timeout).await;
            return;
        }
        Ok(frame) => {
            // Per session and not once at startup: it is this session's
            // credentials that go into a connection the browser is told
            // not to authenticate (PRX-09).
            if !server_tls.verifies() {
                log::warn!("[{session}] {INSECURE_SERVER_TLS_WARNING}");
            }
            let (kind, entries, len) = (frame.kind, frame.entries, frame.bytes.len());
            // Under the idle timeout, as every step from the dial on is, the
            // frame's build before it and both closes included: the frame
            // comes before the relay, whose own timers do not reach it, and a
            // browser that upgrades and never reads would leave this send
            // waiting on a full socket for ever, holding the
            // session's slots and its connection to the target (decided
            // 2026-10-10). One that has not taken the frame by then is gone
            // as far as the session goes, and its socket is in no state to
            // carry a close.
            let sent = tokio::time::timeout(
                limits.idle_timeout,
                socket.send(Message::Binary(frame.bytes.into())),
            )
            .await;
            // Both ways a send can fail end alike, so the line says which:
            // the error names a kind and a size, never what was sent.
            match &sent {
                Ok(Ok(())) => {}
                Ok(Err(e)) => log::debug!("[{session}] policy frame not sent: {e}"),
                Err(_) => log::debug!(
                    "[{session}] policy frame not taken within {:?}",
                    limits.idle_timeout
                ),
            }
            if !matches!(sent, Ok(Ok(()))) {
                end_before_the_relay(
                    &mut socket,
                    tcp,
                    &session,
                    SessionEnd::BROWSER_GONE,
                    limits.idle_timeout,
                )
                .await;
                return;
            }
            // After the send and not before it: a frame the browser never
            // took was not sent, whatever the line would have said.
            log::debug!("[{session}] policy sent: {kind:?}, {entries} entries, {len} bytes");
        }
    }

    // From here the relay reads nothing but the first bytes each way, which
    // must have RDP's shape before they cross: the browser's Connection
    // Request, the server's Confirm and the TLS handshake and records
    // between them cross as bytes, and the relay's own close line, with its
    // counters, ends every session that got this far (TLS-04).
    let (tcp_read, tcp_write) = tcp.into_split();
    relay(socket, tcp_read, tcp_write, &session, limits).await;
}

#[cfg(test)]
mod tests;
