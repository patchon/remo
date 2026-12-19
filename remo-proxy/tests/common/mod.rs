//! Shared plumbing for the proxy integration tests: an in-process listener
//! for the router, a hand-rolled HTTP/1.1 client (enough to read a status
//! line, headers and body), a websocket client and the fixtures.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]
// Each test binary uses a subset of these helpers; the unused ones would
// otherwise warn per binary.
#![allow(dead_code)]

pub mod binary;

use axum::Router;
use futures_util::StreamExt;
use remo_proxy::{
    build_router, build_router_with_server_tls, serve_http, ConcurrencyLimit, OriginPolicy, Rule,
    ServerTls, SessionLimits, TargetPolicy,
};
use remo_tls::PolicyFrame;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::CertificateDer;
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

pub const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

pub fn fixture(name: &str) -> PathBuf {
    Path::new(FIXTURES).join(name)
}

/// A server certificate fixture and the key its server signs with, by file
/// name. The HTTPS listener tests load it through the proxy's own
/// `load_identity` (`load`); the relay no longer dials any TLS itself, so no
/// fake RDP server here serves one.
#[derive(Clone, Copy, Debug)]
pub struct ServerIdentity {
    pub cert: &'static str,
    pub key: &'static str,
}

impl ServerIdentity {
    /// The pair as the HTTPS listener loads it.
    pub fn load(self) -> remo_proxy::Identity {
        remo_proxy::load_identity(&fixture(self.cert), &fixture(self.key)).unwrap()
    }
}

/// A self-signed server certificate for localhost and 127.0.0.1, made by
/// `fixtures/make-certs.sh` from `rsa-key.pem`. It is CA:FALSE, which is
/// what lets it stand as its own `--server-ca`: webpki never takes a CA:TRUE
/// certificate as the server's own.
pub fn rsa_identity() -> ServerIdentity {
    ServerIdentity {
        cert: "rsa-cert.pem",
        key: "rsa-key.pem",
    }
}

pub fn ec_identity() -> ServerIdentity {
    ServerIdentity {
        cert: "ec-cert.pem",
        key: "ec-key.pem",
    }
}

/// The pin of `fixtures/grd-cert.pem`, a self-signed CA:TRUE certificate
/// with no subjectAltName, the shape of the one gnome-remote-desktop makes
/// for itself, as the openssl CLI computes it:
/// `openssl x509 -in <cert> -pubkey -noout | openssl pkey -pubin -outform der
///  | openssl dgst -sha256 -binary | base64`.
pub const GRD_PIN: &str = "sha256//u3ckjh0NUdVhLXkq6qXtbFlJkRcFu+J3Fj/ZbXlDNaE=";

/// A loopback router that pins the server's key (`--server-pin`).
pub fn pin_router(pins: &[&str]) -> Router {
    build_router_with_server_tls(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits::default(),
        ServerTls::pinning(&pins.iter().map(|p| (*p).to_string()).collect::<Vec<_>>()).unwrap(),
    )
}

/// The relay tests' targets are listeners on 127.0.0.1; this policy lets
/// the router reach that range and nothing else.
pub fn loopback_policy() -> TargetPolicy {
    TargetPolicy::new(vec![Rule::parse_cidr("127.0.0.0/8").unwrap()])
}

/// The same for a listener on the IPv6 loopback, which the relay is given
/// as the bracketed `[::1]:port` form.
pub fn v6_loopback_policy() -> TargetPolicy {
    TargetPolicy::new(vec![Rule::parse_cidr("[::1/128]").unwrap()])
}

/// A policy from flag values, `--allow` for hosts and `--allow-cidr` for
/// networks, as the operator would type them.
pub fn policy(hosts: &[&str], cidrs: &[&str]) -> TargetPolicy {
    TargetPolicy::new(
        hosts
            .iter()
            .map(|h| Rule::parse_host(h).unwrap())
            .chain(cidrs.iter().map(|c| Rule::parse_cidr(c).unwrap()))
            .collect(),
    )
}

/// The router with embedded assets and loopback targets allowed.
pub fn loopback_router() -> Router {
    build_router(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits::default(),
    )
}

/// `loopback_router` with the browser told to check no certificate
/// (--insecure-server-tls): its policy frame is the insecure kind.
pub fn insecure_loopback_router() -> Router {
    build_router_with_server_tls(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits::default(),
        ServerTls::insecure(),
    )
}

/// A router whose policy frame carries the certificates in `ca` on top of
/// the system roots, as --server-ca does, and that reaches the targets
/// `policy` allows.
pub fn pinned_router(ca: &Path, targets: TargetPolicy) -> Router {
    build_router_with_server_tls(
        None,
        targets,
        OriginPolicy::default(),
        SessionLimits::default(),
        ServerTls::verifying(&[ca.to_path_buf()]).unwrap(),
    )
}

/// `pinned_router` for the tests whose target is on the IPv4 loopback.
pub fn pinned_loopback_router(ca: &Path) -> Router {
    pinned_router(ca, loopback_policy())
}

/// Serve `app` exactly as main does for plain HTTP, on an ephemeral port.
pub async fn serve(app: Router) -> SocketAddr {
    serve_limited(app, ConcurrencyLimit::default()).await
}

/// `serve` with the connection ceiling the test wants to reach.
pub async fn serve_limited(app: Router, connections: ConcurrencyLimit) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(serve_http(listener, app, connections));
    addr
}

/// A parsed HTTP/1.1 response.
#[derive(Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Split a raw HTTP/1.1 response into status, headers and body. The body is
/// whatever follows the blank line; callers send `Connection: close` and
/// read to EOF, so no chunked decoding is needed for the embedded assets.
pub fn parse_http(raw: &[u8]) -> HttpResponse {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("response has a header block");
    let head = std::str::from_utf8(&raw[..split]).unwrap();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap();
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("bad status line {status_line:?}"));
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect();
    HttpResponse {
        status,
        headers,
        body: raw[split + 4..].to_vec(),
    }
}

/// `body` read as a brotli stream (RFC 7932): a compressed copy the proxy
/// sends, or one the build script writes. One that is not a whole stream
/// fails the test.
pub fn brotli_decoded(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    brotli::BrotliDecompress(&mut &body[..], &mut out).expect("a whole brotli stream");
    out
}

/// `body` read as one gzip member (RFC 1952), its CRC-32 and length
/// checked.
pub fn gzip_decoded(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(body), &mut out)
        .expect("a whole gzip member");
    out
}

/// Write a GET over an already connected stream and read to EOF.
pub async fn http_get_over<S: AsyncReadExt + AsyncWriteExt + Unpin>(
    stream: &mut S,
    path: &str,
) -> HttpResponse {
    http_get_over_with(stream, path, &[]).await
}

/// `http_get_over` with headers of the test's own, which is how a request
/// that claims to have been forwarded is written (PRX-12).
pub async fn http_get_over_with<S: AsyncReadExt + AsyncWriteExt + Unpin>(
    stream: &mut S,
    path: &str,
    extra_headers: &[(&str, &str)],
) -> HttpResponse {
    let mut req = format!("GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n");
    for (name, value) in extra_headers {
        req.push_str(&format!("{name}: {value}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    parse_http(&raw)
}

pub async fn http_get(addr: SocketAddr, path: &str) -> HttpResponse {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    http_get_over(&mut stream, path).await
}

/// Send a websocket upgrade request by hand (so the Origin and Host headers
/// are exactly what the test says) and return the status line's code.
pub async fn raw_upgrade_status(
    addr: SocketAddr,
    path: &str,
    extra_headers: &[(&str, &str)],
) -> u16 {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    raw_upgrade_status_over(&mut stream, path, extra_headers).await
}

/// `raw_upgrade_status` over a stream the test opened, such as a TLS one to
/// the HTTPS listener.
pub async fn raw_upgrade_status_over<S: AsyncReadExt + AsyncWriteExt + Unpin>(
    stream: &mut S,
    path: &str,
    extra_headers: &[(&str, &str)],
) -> u16 {
    let mut req = format!(
        "GET {path} HTTP/1.1\r\nHost: test\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
    );
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut buf = vec![0u8; 4096];
    let n = stream.read(&mut buf).await.unwrap();
    let head = String::from_utf8_lossy(&buf[..n]);
    head.split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("bad status line in {head:?}"))
}

pub type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// The version marker a page of this build puts on its WebSocket URL, and
/// without which the relay closes the socket before it dials (BT-W3 of
/// `docs/audit/2026-10-10-browser-tls.md`): `policy=` and the version of the
/// policy frame the page reads.
pub fn policy_marker() -> String {
    format!("policy={}", remo_tls::VERSION)
}

/// The upgrade request a browser sends: the URL, with the version marker a
/// page of this build adds to every one it opens, plus the Origin of the
/// page it came from, which the relay now requires (PRX-03) and the client
/// library does not set by itself. `origin` of `None` sends none at all.
pub fn ws_request(
    addr: SocketAddr,
    query: &str,
    origin: Option<&str>,
) -> tokio_tungstenite::tungstenite::ClientRequestBuilder {
    let marked = if query.is_empty() {
        policy_marker()
    } else {
        format!("{query}&{}", policy_marker())
    };
    ws_request_from_an_older_page(addr, &marked, origin)
}

/// `ws_request` as a page from before the version marker sends it: the
/// query as given and nothing added, which is how a test writes the marker
/// itself, or leaves it out.
pub fn ws_request_from_an_older_page(
    addr: SocketAddr,
    query: &str,
    origin: Option<&str>,
) -> tokio_tungstenite::tungstenite::ClientRequestBuilder {
    let url = if query.is_empty() {
        format!("ws://{addr}/ws")
    } else {
        format!("ws://{addr}/ws?{query}")
    };
    let request = tokio_tungstenite::tungstenite::ClientRequestBuilder::new(url.parse().unwrap());
    match origin {
        Some(origin) => request.with_header("Origin", origin),
        None => request,
    }
}

/// The Origin of a page loaded from this listener, as the browser would
/// send it: the default policy's one acceptable value.
pub fn own_origin(addr: SocketAddr) -> String {
    format!("http://{addr}")
}

/// Open `/ws` on the served router; `query` is everything after `?`.
pub async fn ws_connect(addr: SocketAddr, query: &str) -> Ws {
    try_ws_connect(addr, query, Some(&own_origin(addr)))
        .await
        .unwrap_or_else(|e| panic!("upgrade refused: {e}"))
}

/// `ws_connect` as a result, so a test can assert on a refused upgrade.
pub async fn try_ws_connect(
    addr: SocketAddr,
    query: &str,
    origin: Option<&str>,
) -> Result<Ws, String> {
    match tokio_tungstenite::connect_async(ws_request(addr, query, origin)).await {
        Ok((ws, _)) => Ok(ws),
        Err(e) => Err(e.to_string()),
    }
}

pub async fn ws_target(addr: SocketAddr, target: &str) -> Ws {
    ws_connect(addr, &format!("target={target}")).await
}

/// `ws_target` as a gateway forwards it: with `X-Forwarded-For` naming
/// `client`, which the relay believes only from a peer named by
/// `--trusted-proxy` (PRX-12), and which the per-client session ceiling is
/// keyed on (`docs/design/2026-10-25-sessions-per-client.md`).
pub async fn ws_target_forwarded(addr: SocketAddr, target: &str, client: &str) -> Ws {
    let request = ws_request(addr, &format!("target={target}"), Some(&own_origin(addr)))
        .with_header("X-Forwarded-For", client);
    tokio_tungstenite::connect_async(request)
        .await
        .map(|(ws, _)| ws)
        .unwrap_or_else(|e| panic!("upgrade refused: {e}"))
}

/// The next message, or the way the stream ended.
pub async fn next_message(ws: &mut Ws) -> Option<Result<Message, String>> {
    ws.next().await.map(|r| r.map_err(|e| e.to_string()))
}

/// Read until the stream ends and return how it ended: `None` for a clean
/// end of stream, `Some(err)` for a protocol or I/O error.
pub async fn drain_to_end(ws: &mut Ws) -> Option<String> {
    while let Some(item) = ws.next().await {
        if let Err(e) = item {
            return Some(e.to_string());
        }
    }
    None
}

/// Bind the fake RDP server the proxy will connect to.
pub async fn target_listener() -> (SocketAddr, TcpListener) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    (listener.local_addr().unwrap(), listener)
}

/// The same on the IPv6 loopback: its `SocketAddr` prints as `[::1]:port`,
/// the bracketed form the relay takes as a target.
pub async fn v6_target_listener() -> (SocketAddr, TcpListener) {
    let listener = TcpListener::bind("[::1]:0").await.unwrap();
    (listener.local_addr().unwrap(), listener)
}

/// A port nothing listens on, and what keeps it so: the client end of a
/// loopback connection, held open with its peer. No socket listens on its
/// port, so a connect to it is refused, and no other test can take the port
/// while the pair lives, which a port bound and released allowed (PX-27,
/// inventory 2026-10-17). A socket bound and never listening held the port
/// as well, but macOS drops a SYN to one unanswered, so a dial timed out
/// there instead of being refused (MAC-10). The client binds its port before
/// it connects: a port a connect took for itself, Linux hands to another
/// connect with another peer, the proxy's dial to the port included, which
/// then connected to itself and found something there (TEST-SC-1,
/// docs/audit/2026-11-04-proxy-test-self-connect.md); a port bound is never
/// handed out so. Keep the pair until the test is done.
pub async fn closed_port() -> (SocketAddr, (TcpStream, TcpStream)) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let (held, peer) = tokio::join!(
        socket.connect(listener.local_addr().unwrap()),
        listener.accept()
    );
    let held = held.unwrap();
    (held.local_addr().unwrap(), (held, peer.unwrap().0))
}

/// TPKT + X.224 Connection Request with an RDP_NEG_REQ asking for `protocols`
/// (MS-RDPBCGR 2.2.1.1); what the browser sends first.
pub fn connection_request(protocols: u32) -> Vec<u8> {
    let mut f = vec![0x03, 0x00, 0x00, 0x13];
    f.extend_from_slice(&[0x0e, 0xe0, 0x00, 0x00, 0x00, 0x00, 0x00]);
    f.extend_from_slice(&[0x01, 0x00, 0x08, 0x00]);
    f.extend_from_slice(&protocols.to_le_bytes());
    f
}

/// TPKT + X.224 Connection Confirm without a negotiation response (plain RDP).
pub fn plain_connection_confirm() -> Vec<u8> {
    vec![
        0x03, 0x00, 0x00, 0x0b, 0x06, 0xd0, 0x00, 0x00, 0x12, 0x34, 0x00,
    ]
}

/// PROTOCOL_SSL in the RDP_NEG_REQ (MS-RDPBCGR 2.2.1.1.1): what the browser
/// asks the server for, and so what `connection_request` carries here.
pub const PROTOCOL_SSL: u32 = 1;

/// Read exactly one TPKT frame off the fake server's socket, header
/// included: `03 00 len_hi len_lo` and then `len - 4` bytes (RFC 1006
/// section 6). The relay reads nothing of what it carries any more, so the
/// tests keep a reader of their own to see what reached the target.
pub async fn read_tpkt(stream: &mut TcpStream) -> Vec<u8> {
    let mut header = [0u8; 4];
    stream.read_exact(&mut header).await.unwrap();
    assert_eq!(header[0], 0x03, "a TPKT frame starts with its version");
    let total = usize::from(u16::from_be_bytes([header[2], header[3]]));
    assert!(total >= 4, "a TPKT length covers its header");
    let mut frame = header.to_vec();
    frame.resize(total, 0);
    stream.read_exact(&mut frame[4..]).await.unwrap();
    frame
}

/// Accept the proxy's connection and answer the browser's Connection
/// Request, which the relay carries as it carries every byte, with `cc`;
/// returns the server socket ready to relay.
pub async fn accept_and_confirm(listener: &TcpListener, cc: &[u8]) -> TcpStream {
    let (mut srv, _) = listener.accept().await.unwrap();
    let cr = read_tpkt(&mut srv).await;
    assert_eq!(cr, connection_request(PROTOCOL_SSL));
    srv.write_all(cc).await.unwrap();
    srv
}

/// The next websocket message, which the caller expects to be binary.
pub async fn expect_binary(ws: &mut Ws) -> Vec<u8> {
    match next_message(ws).await {
        Some(Ok(Message::Binary(b))) => b.to_vec(),
        other => panic!("expected a binary frame, got {other:?}"),
    }
}

/// The text of the next websocket message, which the caller expects to be
/// one of the relay's step lines, `STEP: <text>`
/// (`docs/design/2026-10-19-connect-details.md`).
pub async fn expect_step(ws: &mut Ws) -> String {
    match next_message(ws).await {
        Some(Ok(Message::Text(text))) => text
            .strip_prefix("STEP: ")
            .unwrap_or_else(|| panic!("a text message that is no step line: {text:?}"))
            .to_owned(),
        other => panic!("expected a step line, got {other:?}"),
    }
}

/// The address a `connected to <address> in <n> ms` step names, the line
/// every session that reached its target is sent, with or without
/// --show-dial-steps.
pub fn connected_to(step: &str) -> SocketAddr {
    let parsed = step
        .strip_prefix("connected to ")
        .and_then(|rest| rest.strip_suffix(" ms"))
        .and_then(|rest| rest.split_once(" in "))
        .and_then(|(addr, ms)| Some((addr.parse().ok()?, ms.parse::<u64>().ok()?)));
    match parsed {
        Some((addr, _ms)) => addr,
        None => panic!("not a connected step: {step:?}"),
    }
}

/// The relay's messages after its dial: the one step line that says where
/// it connected, then the policy frame, as the one reader in `remo-tls`
/// parses it. Every session that reaches its target gets both before any
/// server byte, so a test reads them off before the bytes it relays.
pub async fn expect_policy_frame(ws: &mut Ws) -> PolicyFrame {
    connected_to(&expect_step(ws).await);
    let bytes = expect_binary(ws).await;
    PolicyFrame::parse(&bytes)
        .unwrap_or_else(|e| panic!("the first message is no policy frame: {e}"))
}

/// Read until EOF on the server side; the bytes received before the close.
pub async fn read_to_eof(stream: &mut TcpStream) -> Vec<u8> {
    let mut out = Vec::new();
    stream.read_to_end(&mut out).await.unwrap();
    out
}

/// Wait for the proxy to drop the server socket. A drop with unread bytes
/// in the proxy's receive buffer arrives as a reset rather than EOF, so
/// both count as "the session ended".
pub async fn wait_for_end(stream: &mut TcpStream) {
    let mut buf = [0u8; 64];
    loop {
        match stream.read(&mut buf).await {
            Ok(0) => return,
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => return,
            Err(e) => panic!("unexpected error while waiting for the end: {e}"),
        }
    }
}

/// The 24 bytes an HTTP/2 client sends before anything else (RFC 9113
/// 3.4). The listener speaks HTTP/1.1 only, so this is here to be probed
/// with, not to be spoken.
pub const H2_PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

/// What the proxy logs at `debug` and above on the threads that asked for it:
/// how a test in a binary whose tests run in parallel reads its own
/// session's close line. A `#[tokio::test]` runs its runtime, and with it
/// every task of the proxy it serves, on the test's own thread, so the
/// thread is what tells one test's lines from another's.
pub mod captured_log {
    use std::sync::{Mutex, Once};
    use std::thread::ThreadId;

    /// The threads whose records are kept.
    static WATCHED: Mutex<Vec<ThreadId>> = Mutex::new(Vec::new());
    /// Every kept record, as `LEVEL target: message`, with its thread.
    static LINES: Mutex<Vec<(ThreadId, String)>> = Mutex::new(Vec::new());

    struct Capture;

    impl log::Log for Capture {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }

        fn log(&self, record: &log::Record) {
            let thread = std::thread::current().id();
            if WATCHED.lock().unwrap().contains(&thread) {
                let line = format!("{} {}: {}", record.level(), record.target(), record.args());
                LINES.lock().unwrap().push((thread, line));
            }
        }

        fn flush(&self) {}
    }

    /// Keep what this thread logs from here on. The capture is installed
    /// once per binary, behind the cap the binary's own logger sits behind;
    /// were another logger there first, nothing would be kept, and a test
    /// that looks for a line fails rather than passing over an empty log.
    pub fn watch_this_thread() {
        static INSTALL: Once = Once::new();
        INSTALL.call_once(|| {
            let _ = remo_log::install(Capture, log::LevelFilter::Debug);
        });
        WATCHED.lock().unwrap().push(std::thread::current().id());
    }

    /// What this thread has logged since it asked.
    pub fn lines_of_this_thread() -> Vec<String> {
        let thread = std::thread::current().id();
        LINES
            .lock()
            .unwrap()
            .iter()
            .filter(|(t, _)| *t == thread)
            .map(|(_, line)| line.clone())
            .collect()
    }
}

/// How long a test of the binary waits for it to start listening, to exit,
/// or to write a line in its log, before it fails (BT-P10). The deadline
/// bounds a failure only: a binary that is up and logging is waited for no
/// longer than it takes. It is this long because macOS scans each fresh
/// binary on its first launch, and under a `make check` that builds and
/// starts dozens at once a start-up ran past the 10 s these waits had.
pub const BINARY_PATIENCE: Duration = Duration::from_secs(60);

/// How long, in real time, a test that runs on a paused clock waits for the
/// proxy to act on the deadline under test. The clock reaches that deadline
/// at once, so what this bounds is only loopback I/O and the work around it:
/// far longer than either takes, and short enough that a proxy which never
/// acts fails the test in seconds.
pub const REAL_PATIENCE: Duration = Duration::from_secs(20);

/// `within_real` ran out of real time before its future finished.
#[derive(Debug)]
pub struct RealTimeElapsed {
    pub patience: Duration,
}

/// `fut`'s output, or `RealTimeElapsed` once `patience` of real time has
/// passed: the patience of a test whose clock is paused.
///
/// It is kept by a std thread, not by a tokio timer, because a paused clock
/// would reach that timer as soon as the runtime idled. tokio 1.53 advances a
/// paused clock to its next timer in the same park that polls I/O, and an I/O
/// wakeup does not stop the advance; macOS hands loopback bytes to the peer
/// after `write` returns (1,984 of 2,000 writes were not yet readable when it
/// did). A test's own timer therefore ran out while the proxy's bytes were
/// still in flight (MAC-06), and the only timers the paused clock may reach
/// are the proxy's own.
pub async fn within_real<F: Future>(
    patience: Duration,
    fut: F,
) -> Result<F::Output, RealTimeElapsed> {
    let (expired, on_expiry) = tokio::sync::oneshot::channel::<()>();
    let (finished, on_finish) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        // Dropping `finished` wakes this thread early, so a test that ends
        // in time leaves no watchdog behind.
        if on_finish.recv_timeout(patience) == Err(RecvTimeoutError::Timeout) {
            let _ = expired.send(());
        }
    });
    let outcome = tokio::select! {
        biased;
        out = fut => Ok(out),
        _ = on_expiry => Err(RealTimeElapsed { patience }),
    };
    drop(finished);
    outcome
}

// The proxy's deadlines as they are documented, written out rather than read
// from the proxy's constants: a test that took `HEADER_READ_TIMEOUT` would move
// with it, and a deadline raised to a day would still pass.

/// The request-head deadline of both listeners, `HEADER_READ_TIMEOUT` (PRX-10).
pub const REQUEST_HEAD_DEADLINE: Duration = Duration::from_secs(30);
/// The HTTPS listener's TLS handshake deadline, `TLS_HANDSHAKE_TIMEOUT` (PRX-11).
pub const LISTENER_HANDSHAKE_DEADLINE: Duration = Duration::from_secs(30);
/// How long a response may wait on a client that takes none of it,
/// `WRITE_STALL_TIMEOUT` (PX-1, inventory 2026-10-17).
pub const RESPONSE_STALL_DEADLINE: Duration = Duration::from_secs(30);
/// A relay with no byte moving and no --idle-timeout, `DEFAULT_IDLE_TIMEOUT`
/// (PRX-06).
pub const RELAY_IDLE_DEADLINE: Duration = Duration::from_secs(600);
/// How long the relay waits for the browser's answer to a close of its own
/// before it lets the socket go, `CLOSE_ANSWER_TIMEOUT` (R4-01).
pub const CLOSE_ANSWER_WAIT: Duration = Duration::from_secs(5);

/// How far past a deadline tokio may fire it: its timers run on whole
/// milliseconds ("operates at millisecond granularity", `tokio::time::sleep`'s
/// documentation), and a deadline is rounded up to the next one
/// (`deadline_to_tick`, `runtime/time/source.rs` in tokio 1.53).
pub const TIMER_GRAIN: Duration = Duration::from_millis(1);

/// How long before the pause the proxy may have armed the deadline under
/// test, which the paused clock then reads short by: the real time a test's
/// last steps take between the one that arms it and the pause, loopback
/// writes and reads and, the longest, the 500 ms `stream_until_full` waits
/// before it calls a pipeline full, with room for a busy host's scheduling
/// on top. Measured 2026-11-06 over five runs of each, every reading
/// `assert_within` checks was its deadline to the millisecond but that
/// test's, 0.50 s short. A reading further short than this is a shorter
/// deadline.
pub const ARMED_BEFORE_THE_PAUSE: Duration = Duration::from_secs(2);

/// tokio's clock, paused, and the instant it was paused at: what a deadline
/// test measures the proxy's deadline on.
///
/// A test waits for the deadline's effect in real time (`within_real`), and
/// a paused clock leaps to whatever deadline the proxy has, so the real-time
/// wait alone says only that the deadline exists, not how long it is. The
/// paused clock's reading once the effect has arrived is that length.
pub struct PausedClock {
    paused_at: tokio::time::Instant,
}

impl PausedClock {
    /// Pause the clock. Called after the last step of the test that crosses
    /// loopback, so that the one timer the paused clock can reach is the
    /// proxy's deadline under test (MAC-05, MAC-06).
    pub fn pause() -> Self {
        tokio::time::pause();
        Self {
            paused_at: tokio::time::Instant::now(),
        }
    }

    /// Fail unless the paused clock has read `deadline` since the pause: no
    /// more than `TIMER_GRAIN` past it, and short of it by no more than
    /// `ARMED_BEFORE_THE_PAUSE`, the real time by which the proxy may have
    /// armed its timer before the pause. Held from above alone, a deadline
    /// cut tenfold passed: the idle relay's 600 s cut to 60, and the HTTPS
    /// listener's 30 s handshake to 3 (R3-15,
    /// docs/audit/2026-11-06-release-review/).
    pub fn assert_within(&self, deadline: Duration, what: &str) {
        self.assert_armed_within(deadline, ARMED_BEFORE_THE_PAUSE, what);
    }

    /// `assert_within` for a deadline whose timer the test knows the proxy
    /// armed no more than `armed_before` before the pause, which holds the
    /// reading from below that much more closely: the answer to a close
    /// the test read just before it paused, say, whose timer starts at the
    /// close's send. Both refuse a deadline their slack cannot tell from one
    /// cut tenfold (`holds_nothing`): a 2 s deadline held with 2 s of slack
    /// took every shorter one, and a 5 s one took 3 s (Q1-11,
    /// docs/audit/2026-11-06-release-review/).
    pub fn assert_armed_within(&self, deadline: Duration, armed_before: Duration, what: &str) {
        if let Some(fault) = holds_nothing(deadline, armed_before) {
            panic!("{what}: {fault}");
        }
        let elapsed = self.paused_at.elapsed();
        if let Some(fault) = past_the_deadline(elapsed, deadline)
            .or_else(|| short_of_the_deadline(elapsed, deadline, armed_before))
        {
            panic!("{what}: {fault}");
        }
    }

    /// `assert_within` for a deadline whose effect the relay follows with a
    /// timer of its own, `next_timer`, which the reading may run past the
    /// deadline by: on macOS the bytes that carry the effect reach the test
    /// after the write that sent them returns, and a runtime that parks
    /// meanwhile, with that timer pending, steps the paused clock toward it,
    /// a slot of tokio's wheel at a time. The idle relay read 602.105 s for
    /// its 600 s, with the close-answer wait behind it (MAC-11,
    /// docs/audit/2026-09-23-proxy-on-macos.md). A reading past the deadline
    /// by more than the timer behind it is not the deadline's.
    pub fn assert_within_then(&self, deadline: Duration, next_timer: Duration, what: &str) {
        if let Some(fault) = holds_nothing(deadline, ARMED_BEFORE_THE_PAUSE.max(next_timer)) {
            panic!("{what}: {fault}");
        }
        let elapsed = self.paused_at.elapsed();
        if let Some(fault) = stepped_past_the_deadline(elapsed, deadline, next_timer)
            .or_else(|| short_of_the_deadline(elapsed, deadline, ARMED_BEFORE_THE_PAUSE))
        {
            panic!("{what}: {fault}");
        }
    }

    /// Fail if the paused clock has moved past `deadline` since the pause,
    /// for an effect that may come before the deadline: the listener closes
    /// a connection that sends the whole HTTP/2 preface as soon as it has
    /// read it, at a reading of zero.
    pub fn assert_no_later_than(&self, deadline: Duration, what: &str) {
        if let Some(fault) = past_the_deadline(self.paused_at.elapsed(), deadline) {
            panic!("{what}: {fault}");
        }
    }
}

/// What is wrong with a paused clock's reading of `elapsed`, once the effect
/// of `deadline` has arrived, that went past the deadline, or `None`.
pub fn past_the_deadline(elapsed: Duration, deadline: Duration) -> Option<String> {
    (elapsed > deadline + TIMER_GRAIN).then(|| {
        format!(
            "ended {elapsed:?} after the pause on the paused clock, \
             past the {deadline:?} deadline"
        )
    })
}

/// `past_the_deadline` for a deadline the relay follows with `next_timer`,
/// which a paused clock on macOS may have been stepped toward before the
/// deadline's effect was read (MAC-11).
pub fn stepped_past_the_deadline(
    elapsed: Duration,
    deadline: Duration,
    next_timer: Duration,
) -> Option<String> {
    (elapsed > deadline + next_timer + TIMER_GRAIN).then(|| {
        format!(
            "ended {elapsed:?} after the pause on the paused clock, past the \
             {deadline:?} deadline by more than the {next_timer:?} timer the \
             relay arms behind it"
        )
    })
}

/// Wait, in real time, until a response written to `client`, which reads
/// nothing, has stalled for good: every byte the kernel will move has moved
/// into the client's receive buffer, so the writer's own buffer is full and
/// stays full. Until then the write has not stalled, and a stall clock that
/// restarts on progress, as the proxy's does, restarts with each byte the
/// kernel takes. On macOS it takes more twice after the first write blocks:
/// loopback bytes leave the writer's buffer for the client's only after the
/// write returns, and the writer's buffer grows to take more, at about
/// 60 ms; and the first window probe, at BSD's `TCPTV_PERSMIN` of 5 s, moves
/// the last 7,680 bytes the client's buffer has room for, of which the
/// writer learns by a delayed ACK 100 ms later. A test that paused before
/// those read two or three stalls as one (MAC-11,
/// docs/audit/2026-09-23-proxy-on-macos.md). So on macOS this waits 6 s from
/// its start, and then until the unread count has stood still for 300 ms;
/// Linux moves the bytes before the write returns, so there the stillness
/// alone is the stall. The clock has to be running: this sleeps on it.
pub async fn settle_unread(client: &mut TcpStream) {
    let floor = if cfg!(target_os = "macos") {
        Duration::from_secs(6)
    } else {
        Duration::ZERO
    };
    let quiet = Duration::from_millis(300);
    // Larger than any loopback receive buffer, so that the count is the
    // kernel's and not this buffer's size.
    let mut buf = vec![0u8; 1 << 20];
    let started = std::time::Instant::now();
    let (mut last, mut since) = (0usize, started);
    loop {
        let unread = client.peek(&mut buf).await.unwrap();
        if unread != last {
            (last, since) = (unread, std::time::Instant::now());
        } else if since.elapsed() >= quiet && started.elapsed() >= floor {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the write never settled: {unread} bytes unread"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// What is wrong with a paused clock's reading of `elapsed`, once the effect
/// of `deadline` has arrived, that fell short of the deadline by more than
/// `armed_before`, the real time by which the proxy can have armed it before
/// the pause, or `None`.
pub fn short_of_the_deadline(
    elapsed: Duration,
    deadline: Duration,
    armed_before: Duration,
) -> Option<String> {
    (elapsed + armed_before < deadline).then(|| {
        format!(
            "ended {elapsed:?} after the pause on the paused clock, short of \
             the {deadline:?} deadline by more than the {armed_before:?} \
             its timer can have been armed before the pause"
        )
    })
}

/// Why holding a reading of `deadline` from below with `armed_before` of
/// slack would prove nothing, or `None`: a reading of a tenth of it would
/// pass, so the test could not tell its deadline from one cut tenfold
/// (R3-15). The cure is a deadline several times the slack, which a paused
/// clock reaches at no cost.
pub fn holds_nothing(deadline: Duration, armed_before: Duration) -> Option<String> {
    short_of_the_deadline(deadline / 10, deadline, armed_before)
        .is_none()
        .then(|| {
            format!(
                "a {deadline:?} deadline held from below with {armed_before:?} of slack \
                 takes one cut tenfold; give the test a deadline several times the slack"
            )
        })
}

/// Wait for the listener to close `stream`, failing if it is still open
/// after `REAL_PATIENCE` of real time or if `clock` went past `within` to get
/// there. Bytes it writes first (a status line, say) are read and dropped:
/// what a request deadline promises is that the connection ends, not that it
/// ends silently. On TLS the listener sends its close_notify before the end
/// (Q3-03), and an end without one, which the client reports as an
/// unexpected end rather than a clean one, is taken too, as is a reset:
/// what this holds is when the connection ends, not how. The close
/// may come before `within`, from what the request held, so this holds the
/// clock from above alone (`assert_no_later_than`); a test of how long the
/// deadline is holds it from below as well, as the kept-alive test does.
pub async fn assert_closed_within<S: tokio::io::AsyncRead + Unpin>(
    stream: &mut S,
    clock: &PausedClock,
    within: Duration,
    what: &str,
) {
    let ended = within_real(REAL_PATIENCE, async {
        let mut buf = [0u8; 256];
        loop {
            match stream.read(&mut buf).await {
                Ok(0) => return,
                Ok(_) => continue,
                Err(e) => {
                    assert!(
                        matches!(
                            e.kind(),
                            std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset
                        ),
                        "{what}: unexpected error while waiting for the close: {e}"
                    );
                    return;
                }
            }
        }
    })
    .await;
    assert!(
        ended.is_ok(),
        "{what}: still open after {REAL_PATIENCE:?} of real time"
    );
    clock.assert_no_later_than(within, what);
}

// ------------------------------------------------- --server-ca bundles

/// The length of the DER header at the start of `der` and the length of
/// the contents after it (X.690 8.1.3), for the fixtures built here.
fn der_header(der: &[u8]) -> (usize, usize) {
    match der[1] {
        short @ 0..=0x7f => (2, usize::from(short)),
        long => {
            let n = usize::from(long & 0x7f);
            let len = der[2..2 + n]
                .iter()
                .fold(0, |len, byte| len << 8 | usize::from(*byte));
            (2 + n, len)
        }
    }
}

/// `contents` as one DER element of `tag`, its length in the definite form.
fn der_element(tag: u8, contents: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    match u8::try_from(contents.len()) {
        Ok(len) if len < 0x80 => out.push(len),
        _ => {
            let len = contents.len().to_be_bytes();
            let skip = len.iter().take_while(|byte| **byte == 0).count();
            out.push(0x80 | u8::try_from(len.len() - skip).unwrap());
            out.extend_from_slice(&len[skip..]);
        }
    }
    out.extend_from_slice(contents);
    out
}

/// The elements of the DER SEQUENCE `der`, each whole.
fn der_elements(der: &[u8]) -> Vec<&[u8]> {
    let (header, len) = der_header(der);
    let mut contents = &der[header..header + len];
    let mut elements = Vec::new();
    while !contents.is_empty() {
        let (header, len) = der_header(contents);
        elements.push(&contents[..header + len]);
        contents = &contents[header + len..];
    }
    elements
}

/// `cert` with a subject of one CN, `cn` (RFC 5280 4.1.2.6), and the rest
/// as it was, the signature included, which no longer matches: a trust
/// anchor is made without checking it (webpki's `anchor_from_trusted_cert`),
/// and it is the subject and the key that make one anchor another, so every
/// `cn` is an anchor the frame carries once.
fn with_subject(cert: &[u8], cn: &[u8]) -> Vec<u8> {
    const COMMON_NAME: [u8; 3] = [0x55, 0x04, 0x03];
    let certificate = der_elements(cert);
    // A v3 TBSCertificate: version, serialNumber, signature, issuer,
    // validity, subject, subjectPublicKeyInfo, extensions (4.1.1.1).
    let mut tbs = der_elements(certificate[0]);
    let attribute = [der_element(0x06, &COMMON_NAME), der_element(0x0c, cn)].concat();
    let subject = der_element(0x30, &der_element(0x31, &der_element(0x30, &attribute)));
    tbs[5] = &subject;
    let tbs = der_element(0x30, &tbs.concat());
    der_element(0x30, &[&tbs, certificate[1], certificate[2]].concat())
}

/// `der` as a PEM CERTIFICATE block (RFC 7468 section 2), base64 in lines of
/// 64 characters.
fn pem_certificate(der: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut base64 = String::new();
    for chunk in der.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, byte)| n | u32::from(*byte) << (16 - 8 * i));
        for i in 0..4 {
            base64.push(if i <= chunk.len() {
                char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize])
            } else {
                '='
            });
        }
    }
    let lines: Vec<&str> = base64
        .as_bytes()
        .chunks(64)
        .map(|line| std::str::from_utf8(line).unwrap())
        .collect();
    format!(
        "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
        lines.join("\n")
    )
}

/// A `--server-ca` bundle in `dir` of `anchors` certificates, each its own
/// trust anchor with a subject of `subject_len` bytes (at least five), made
/// from `fixtures/rsa-cert.pem`: for a policy frame of a size, or a count of
/// anchors, that the fixtures on disk do not reach.
pub fn server_ca_bundle(
    dir: &std::path::Path,
    anchors: usize,
    subject_len: usize,
) -> std::path::PathBuf {
    let fixture = CertificateDer::from_pem_file(fixture("rsa-cert.pem")).unwrap();
    let bundle: String = (0..anchors)
        .map(|i| {
            let mut cn = format!("{i:05}").into_bytes();
            cn.resize(subject_len.max(cn.len()), b'x');
            pem_certificate(&with_subject(fixture.as_ref(), &cn))
        })
        .collect();
    let path = dir.join(format!("server-ca-{anchors}x{subject_len}.pem"));
    std::fs::write(&path, bundle).unwrap();
    path
}

/// The readings a deadline test holds the proxy's deadlines to. They run in
/// every test binary that includes this module, and take no time. The relay
/// bench includes it as well, built with `cfg(test)` but no test harness,
/// so each test names what it uses itself.
#[cfg(test)]
mod reading_a_paused_clock {
    #[test]
    fn a_deadline_read_as_it_is_no_fault() {
        use super::{
            past_the_deadline, short_of_the_deadline, ARMED_BEFORE_THE_PAUSE,
            LISTENER_HANDSHAKE_DEADLINE, RELAY_IDLE_DEADLINE, TIMER_GRAIN,
        };
        for deadline in [RELAY_IDLE_DEADLINE, LISTENER_HANDSHAKE_DEADLINE] {
            for elapsed in [
                deadline,
                deadline + TIMER_GRAIN,
                deadline - ARMED_BEFORE_THE_PAUSE,
            ] {
                assert_eq!(past_the_deadline(elapsed, deadline), None, "{elapsed:?}");
                assert_eq!(
                    short_of_the_deadline(elapsed, deadline, ARMED_BEFORE_THE_PAUSE),
                    None,
                    "{elapsed:?}"
                );
            }
        }
    }

    #[test]
    fn a_reading_past_the_deadline_is_a_fault() {
        use super::{past_the_deadline, RELAY_IDLE_DEADLINE, TIMER_GRAIN};
        let late = RELAY_IDLE_DEADLINE + 2 * TIMER_GRAIN;
        assert!(past_the_deadline(late, RELAY_IDLE_DEADLINE).is_some());
    }

    /// R3-15 (docs/audit/2026-11-06-release-review/): the idle relay's
    /// deadline cut to 60 s and the listener's handshake to 3 s read so,
    /// and passed a check that held the reading from above alone.
    #[test]
    fn a_deadline_cut_tenfold_is_a_fault() {
        use super::{
            short_of_the_deadline, Duration, ARMED_BEFORE_THE_PAUSE, LISTENER_HANDSHAKE_DEADLINE,
            RELAY_IDLE_DEADLINE,
        };
        let short = |elapsed, deadline| {
            short_of_the_deadline(
                Duration::from_secs(elapsed),
                deadline,
                ARMED_BEFORE_THE_PAUSE,
            )
        };
        let cut = short(60, RELAY_IDLE_DEADLINE).expect("a fault");
        assert!(cut.contains("short of the 600s deadline"), "{cut}");
        assert!(short(3, LISTENER_HANDSHAKE_DEADLINE).is_some());
    }

    /// Q1-11 (docs/audit/2026-11-06-release-review/): the policy frame's
    /// send was held to a 2 s deadline with the 2 s of slack, which no
    /// reading falls short of, so its deadline cut tenfold passed; and the
    /// 5 s a close's answer is waited for passed at 3 s. The first is
    /// refused as holding nothing, and a test whose timer was armed just
    /// before the pause gives a slack of its own.
    #[test]
    fn a_bound_its_slack_cannot_tell_from_one_cut_tenfold_is_refused() {
        use super::{holds_nothing, short_of_the_deadline, Duration, ARMED_BEFORE_THE_PAUSE};
        let secs = Duration::from_secs;
        let refusal = holds_nothing(secs(2), ARMED_BEFORE_THE_PAUSE).expect("refused");
        assert!(refusal.contains("takes one cut tenfold"), "{refusal}");
        for deadline in [secs(4), secs(20), secs(30), secs(600)] {
            assert_eq!(holds_nothing(deadline, ARMED_BEFORE_THE_PAUSE), None);
        }
        let close_sent = Duration::from_millis(500);
        assert_eq!(holds_nothing(secs(5), close_sent), None);
        assert_eq!(
            short_of_the_deadline(secs(3), secs(5), ARMED_BEFORE_THE_PAUSE),
            None,
            "the default slack takes 3 s for 5"
        );
        assert!(short_of_the_deadline(secs(3), secs(5), close_sent).is_some());
    }

    #[test]
    fn an_effect_that_may_come_sooner_is_held_from_above_alone() {
        use super::{past_the_deadline, short_of_the_deadline, Duration, REQUEST_HEAD_DEADLINE};
        assert_eq!(
            past_the_deadline(Duration::ZERO, REQUEST_HEAD_DEADLINE),
            None
        );
        assert!(short_of_the_deadline(
            Duration::ZERO,
            REQUEST_HEAD_DEADLINE,
            super::ARMED_BEFORE_THE_PAUSE
        )
        .is_some());
    }
}
