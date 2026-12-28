//! The harness's two TLS warnings, captured from the log.
//!
//! `remo-tls` reports and each client writes (`docs/design/2026-09-30-proxy-tls.md`):
//! `--insecure-server-tls` is a warning on every connection, since each
//! connection's credentials travel unauthenticated, and a pinned key whose
//! certificate is past its notAfter is one on that connection (RFC 7671
//! section 5.1). A test binary of its own, because a process has one
//! logger.
//!
//! `expired_cert.pem` is a copy of `remo-tls/tests/fixtures/expired_cert.pem`,
//! self-signed from `server_key_pkcs8.der`.

use remo_core::protocol::Transport;
use remo_core::CONNECT_TIMEOUT;
use remo_live::{connect, LiveConfig, NativeTransport, ServerTls, INSECURE_SERVER_TLS_WARNING};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

/// `server_key_pkcs8.der`'s pin, as the openssl CLI computes it.
const CERT_PIN: &str = "sha256//OCb11GIc+1SIVxVV04cFH91Q/8kaIfkukj+HOF00j0I=";

static RECORDS: Mutex<Vec<(log::Level, String)>> = Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        if let Ok(mut records) = RECORDS.lock() {
            records.push((record.level(), record.args().to_string()));
        }
    }

    fn flush(&self) {}
}

fn capture() {
    let _ = log::set_logger(&Capture);
    log::set_max_level(log::LevelFilter::Trace);
}

/// How many warnings the log holds whose text `matches`.
fn warnings(matches: impl Fn(&str) -> bool) -> usize {
    RECORDS
        .lock()
        .unwrap()
        .iter()
        .filter(|(level, text)| *level == log::Level::Warn && matches(text))
        .count()
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Each connection warns, before it dials: the port has nobody on it, so
/// the connect fails right after.
#[tokio::test]
async fn every_insecure_connection_warns() {
    capture();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let config = LiveConfig {
        host: "127.0.0.1".into(),
        port,
        username: "alice".into(),
        password: "pw".into(),
        domain: String::new(),
        width: 640,
        height: 480,
        server_ca: Vec::new(),
        insecure_server_tls: true,
        server_pin: Vec::new(),
        clipboard: None,
        clipboard_controls: remo_core::ClipboardControls::Strip,
        clipboard_text_limit: remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES,
        license_device: None,
        license_file: None,
    };
    let expected = format!("[tls] {INSECURE_SERVER_TLS_WARNING}");
    let local = tokio::task::LocalSet::new();
    for _ in 0..2 {
        let connected = local
            .run_until(connect(&config, None, CONNECT_TIMEOUT))
            .await;
        assert!(connected.is_err(), "nothing listens on {port}");
    }
    assert_eq!(warnings(|text| text == expected), 2);
}

#[tokio::test]
async fn a_pinned_certificate_past_its_not_after_is_a_warning() {
    capture();
    let cert = CertificateDer::from_pem_file(fixture("expired_cert.pem")).unwrap();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
        std::fs::read(fixture("server_key_pkcs8.der")).unwrap(),
    ));
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![cert], key)
    .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap())
        .await
        .unwrap();
    let (server, _) = listener.accept().await.unwrap();
    let server = tokio::spawn(async move { acceptor.accept(server).await.map(drop) });

    let policy = ServerTls::pinning(&[CERT_PIN.to_string()]).unwrap();
    let mut transport = NativeTransport::new(client, "127.0.0.1").with_server_tls(policy);
    transport
        .start_tls()
        .await
        .expect("a pinned key is trusted past its dates");
    server.await.unwrap().unwrap();

    let past = |text: &str| text.contains("past its notAfter") && text.contains(CERT_PIN);
    assert_eq!(warnings(past), 1);
}
