//! What the handshake tests share: the fixtures, a fake RDP server's TLS end
//! over an in-memory pipe, so no test needs a socket or a free port, and the
//! two clients behind one [`handshake`], so that every behaviour test runs
//! against the native client and `web::Client` alike and "one check" is
//! proven for both rather than assumed (`docs/design/2026-10-09-browser-tls.md`,
//! "Guards").

// Each test binary uses its own part of this module.
#![allow(dead_code)]

pub mod hello;

use remo_tls::{web, ConnectError, Negotiated, ServerStream, ServerTls};
use rustls::crypto::{CryptoProvider, SupportedKxGroup};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::{
    AlertDescription, NamedGroup, SignatureScheme, SupportedCipherSuite, SupportedProtocolVersion,
};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio_rustls::server::TlsStream;
use tokio_rustls::TlsAcceptor;

/// One test for each client: `both!(name, |via| { ... })` is `mod name` with
/// a `native` and a `web` test, each running the block with `via` bound to
/// its [`Via`]. Two tests rather than one looping over both, so that a
/// native failure cannot hide the web client's, and the failing test's name
/// says which client it was. A doc comment inside the invocation, before
/// the name, documents the module, since one before the invocation
/// documents nothing.
// `frame.rs`, `hybrid.rs` and `web_client.rs` take this module without
// invoking it: their tests are the web client's alone, or no client's.
#[allow(unused_macros)]
macro_rules! both {
    ($(#[$meta:meta])* $name:ident, |$via:ident| $body:block) => {
        $(#[$meta])*
        mod $name {
            use super::*;

            #[tokio::test]
            async fn native() {
                let $via = $crate::common::Via::Native;
                $body
            }

            #[tokio::test]
            async fn web() {
                let $via = $crate::common::Via::Web;
                $body
            }
        }
    };
}

/// Which client dials: the native tokio client on aws-lc-rs
/// (`ServerTls::connect`), or the browser's `web::Client` on ring, built
/// from the frame the proxy would send for the same policy and host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    Native,
    Web,
}

/// The pin of `server_key_pkcs8.der`, which every self-signed fixture here
/// carries, as the openssl CLI computes it:
/// `openssl x509 -in <cert> -pubkey -noout | openssl pkey -pubin -outform der |
///  openssl dgst -sha256 -binary | base64`
pub const CERT_PIN: &str = "sha256//OCb11GIc+1SIVxVV04cFH91Q/8kaIfkukj+HOF00j0I=";

/// The pin of `server_leaf_key_pkcs8.der`, which both CA-issued leaves carry
/// (`server_leaf_cert.der`, signed by `ca_cert.pem`, and `chain_leaf_cert.pem`,
/// signed by an intermediate), computed the same way.
pub const LEAF_PIN: &str = "sha256//lTdp6/sVa2cmSYcSCSloqFkam3LVEKqtQid02ApOop4=";

/// `--server-pin` naming [`CERT_PIN`], the policy most tests here dial with.
pub fn pinned() -> ServerTls {
    ServerTls::pinning(&[CERT_PIN.to_string()]).unwrap()
}

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// A certificate fixture as DER, from a `.der` file or the one block of a
/// `.pem` file.
pub fn cert(name: &str) -> CertificateDer<'static> {
    let path = fixture(name);
    if name.ends_with(".pem") {
        CertificateDer::from_pem_file(&path).expect("a PEM certificate fixture")
    } else {
        CertificateDer::from(std::fs::read(&path).expect("a DER certificate fixture"))
    }
}

/// A PKCS#8 DER private key fixture.
pub fn key(name: &str) -> PrivateKeyDer<'static> {
    PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
        std::fs::read(fixture(name)).expect("a key fixture"),
    ))
}

/// The server's certificate and the key it signs with, which need not
/// belong together: that is what an impostor is.
pub fn certified(cert_name: &str, key_name: &str) -> Arc<CertifiedKey> {
    certified_chain(&[cert_name], key_name)
}

/// A chain the server presents, in the order given, which a real server
/// gives leaf first, and the key it signs with.
pub fn certified_chain(cert_names: &[&str], key_name: &str) -> Arc<CertifiedKey> {
    let signer = rustls::crypto::aws_lc_rs::default_provider()
        .key_provider
        .load_private_key(key(key_name))
        .expect("a key aws-lc-rs can sign with");
    let chain = cert_names.iter().map(|name| cert(name)).collect();
    Arc::new(CertifiedKey::new(chain, signer))
}

/// Presents one certificate, whatever the client asks for, and remembers
/// what each ClientHello said: the SNI of the last one (`None` for a hello
/// without one), and the groups and signature schemes of every one, in the
/// order they came.
///
/// A resolver rather than `with_single_cert`, which would refuse a key that
/// does not match its certificate. rustls asks it once for each ClientHello,
/// the one a HelloRetryRequest brings included.
#[derive(Debug)]
pub struct FakeServer {
    certified: Arc<CertifiedKey>,
    sni: Mutex<Sni>,
    groups: Mutex<Vec<Vec<NamedGroup>>>,
    schemes: Mutex<Vec<Vec<SignatureScheme>>>,
}

/// What the server saw of the client's server_name extension (RFC 6066
/// section 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sni {
    /// No ClientHello arrived.
    NoHello,
    /// The hello carried no server name.
    NoName,
    /// The name the hello carried.
    Name(String),
}

impl ResolvesServerCert for FakeServer {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        *self.sni.lock().unwrap() = hello
            .server_name()
            .map_or(Sni::NoName, |name| Sni::Name(name.to_owned()));
        self.groups
            .lock()
            .unwrap()
            .push(hello.named_groups().unwrap_or_default().to_vec());
        self.schemes
            .lock()
            .unwrap()
            .push(hello.signature_schemes().to_vec());
        Some(Arc::clone(&self.certified))
    }
}

impl FakeServer {
    pub fn new(certified: Arc<CertifiedKey>) -> Arc<Self> {
        Arc::new(Self {
            certified,
            sni: Mutex::new(Sni::NoHello),
            groups: Mutex::new(Vec::new()),
            schemes: Mutex::new(Vec::new()),
        })
    }

    /// What the ClientHello the server saw said of the server's name.
    pub fn sni(&self) -> Sni {
        self.sni.lock().unwrap().clone()
    }

    /// The supported_groups of each ClientHello the server saw, in the
    /// client's order of preference (RFC 8446 section 4.2.7): one entry for
    /// a handshake without a HelloRetryRequest, two for one with.
    pub fn groups(&self) -> Vec<Vec<NamedGroup>> {
        self.groups.lock().unwrap().clone()
    }

    /// The signature_algorithms of each ClientHello the server saw (RFC
    /// 8446 section 4.2.3), in the order the hellos came.
    pub fn schemes(&self) -> Vec<Vec<SignatureScheme>> {
        self.schemes.lock().unwrap().clone()
    }

    /// An acceptor for this server over the TLS versions given.
    pub fn acceptor(
        self: &Arc<Self>,
        versions: &[&'static SupportedProtocolVersion],
    ) -> TlsAcceptor {
        self.acceptor_with(rustls::crypto::aws_lc_rs::default_provider(), versions)
    }

    /// An acceptor for this server over TLS 1.3 whose only key exchange is
    /// `groups`: a client that sent no key share for one of them is asked
    /// for it by a HelloRetryRequest (RFC 8446 section 4.1.1).
    pub fn acceptor_taking(
        self: &Arc<Self>,
        groups: &[&'static dyn SupportedKxGroup],
    ) -> TlsAcceptor {
        let provider = CryptoProvider {
            kx_groups: groups.to_vec(),
            ..rustls::crypto::aws_lc_rs::default_provider()
        };
        self.acceptor_with(provider, &[&rustls::version::TLS13])
    }

    /// An acceptor for this server offering `suites` alone over `versions`,
    /// so a test can make it take each suite the client offers in turn.
    pub fn acceptor_offering(
        self: &Arc<Self>,
        suites: &[SupportedCipherSuite],
        versions: &[&'static SupportedProtocolVersion],
    ) -> TlsAcceptor {
        let provider = CryptoProvider {
            cipher_suites: suites.to_vec(),
            ..rustls::crypto::aws_lc_rs::default_provider()
        };
        self.acceptor_with(provider, versions)
    }

    fn acceptor_with(
        self: &Arc<Self>,
        provider: CryptoProvider,
        versions: &[&'static SupportedProtocolVersion],
    ) -> TlsAcceptor {
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
            .with_protocol_versions(versions)
            .expect("aws-lc-rs offers these versions")
            .with_no_client_auth()
            .with_cert_resolver(Arc::clone(self) as Arc<dyn ResolvesServerCert>);
        TlsAcceptor::from(Arc::new(config))
    }
}

/// TLS 1.3 and 1.2, which is what the RDP servers this client meets offer.
pub const BOTH: &[&SupportedProtocolVersion] = &[&rustls::version::TLS13, &rustls::version::TLS12];

/// What a test reads of a connection that completed, the same from either
/// client: what the handshake settled on, the server's key as the one walker
/// reads it (what CredSSP binds to), and the pin that accepted a certificate
/// past its dates, if one did. The native stream gives these through
/// `ServerStream` and the browser's client through `web::Client`.
pub struct Connected {
    pub negotiated: Negotiated,
    pub peer_spki: Option<Vec<u8>>,
    pub pinned_past_not_after: Option<remo_spki::Pin>,
}

impl Connected {
    fn of_native(stream: &ServerStream<DuplexStream>) -> Self {
        Self {
            negotiated: stream.negotiated(),
            peer_spki: stream
                .peer_certificate()
                .and_then(remo_spki::subject_public_key),
            pinned_past_not_after: stream.pinned_past_not_after(),
        }
    }

    fn of_web(client: &web::Client) -> Self {
        Self {
            negotiated: client.negotiated(),
            peer_spki: client.peer_spki(),
            pinned_past_not_after: client.pinned_past_not_after(),
        }
    }
}

/// What a handshake came to on each side.
pub struct Outcome {
    pub client: Result<Connected, ConnectError>,
    pub server: io::Result<()>,
}

/// `policy` dials `host` through `via`'s client and `acceptor` answers, over
/// an in-memory pipe. Either side giving up drops its end, so the other sees
/// the pipe close rather than waiting for ever.
pub async fn handshake(via: Via, policy: &ServerTls, host: &str, acceptor: TlsAcceptor) -> Outcome {
    handshake_with_hello(via, policy, host, acceptor).await.1
}

/// [`handshake`], with the first record the client wrote, its ClientHello
/// (RFC 8446 section 4.1.2), for the tests that read what a client offered
/// (`key_exchange.rs`, through `hello::client_hello`): the web client's is
/// its first `take_outgoing`, and the native client's is read off the pipe
/// before the server's acceptor sees it. Empty when the client sent nothing,
/// which only a frame or a name the client refused gives.
pub async fn handshake_with_hello(
    via: Via,
    policy: &ServerTls,
    host: &str,
    acceptor: TlsAcceptor,
) -> (Vec<u8>, Outcome) {
    match via {
        Via::Native => {
            let (hello, client, server) = native_pump(policy, host, acceptor).await;
            let client = client.map(|stream| Connected::of_native(&stream));
            (hello, Outcome { client, server })
        }
        Via::Web => {
            // A frame the policy cannot write is the same refusal the native
            // client gives for the same policy: its `check()` and this read
            // the same roots.
            let frame = policy
                .policy_frame(host)
                .map(|frame| frame.bytes)
                .map_err(|e| ConnectError::Config(e.to_string()));
            let (hello, outcome) = web_pump(frame, acceptor).await;
            let client = outcome.client.map(|pipe| Connected::of_web(&pipe.client));
            let server = outcome.server.map(drop);
            (hello, Outcome { client, server })
        }
    }
}

/// The native stream itself, for `stream.rs`'s peer-certificate DER
/// test; every other test reads a [`Connected`] through [`handshake`].
pub async fn handshake_native(
    policy: &ServerTls,
    host: &str,
    acceptor: TlsAcceptor,
) -> Result<ServerStream<DuplexStream>, ConnectError> {
    native_pump(policy, host, acceptor).await.1
}

/// The native client over an in-memory pipe: `policy` dials `host` and
/// `acceptor` answers. The client's first record is read off the server's
/// end before the acceptor sees it, and handed to the acceptor again ahead
/// of the rest, so that a test can read the ClientHello as it reads the web
/// client's; the server reads the same bytes either way. Returns that
/// record, the client's result and the server's.
async fn native_pump(
    policy: &ServerTls,
    host: &str,
    acceptor: TlsAcceptor,
) -> (
    Vec<u8>,
    Result<ServerStream<DuplexStream>, ConnectError>,
    io::Result<()>,
) {
    let (client_io, server_io) = tokio::io::duplex(64 * 1024);
    let server = async move {
        let (mut read, write) = tokio::io::split(server_io);
        let hello = match read_record(&mut read).await {
            Ok(hello) => hello,
            Err(e) => return (Vec::new(), Err(e)),
        };
        let io = tokio::io::join(std::io::Cursor::new(hello.clone()).chain(read), write);
        (hello, acceptor.accept(io).await.map(drop))
    };
    let (client, (hello, server)) = tokio::join!(policy.connect(host, client_io), server);
    (hello, client, server)
}

/// One TLS record off `io`: its header (RFC 8446 section 5.1) and the
/// fragment the header's length announces.
async fn read_record<R: AsyncRead + Unpin>(io: &mut R) -> io::Result<Vec<u8>> {
    let mut record = vec![0u8; 5];
    io.read_exact(&mut record).await?;
    let len = usize::from(u16::from_be_bytes([record[3], record[4]]));
    record.resize(5 + len, 0);
    io.read_exact(&mut record[5..]).await?;
    Ok(record)
}

/// The client's refusal as text, for the tests that read what it says.
pub fn refusal(outcome: &Outcome) -> String {
    match &outcome.client {
        Ok(_) => panic!("the handshake completed"),
        Err(e) => e.to_string(),
    }
}

/// `policy` dials `host` through `via`'s client under TLS 1.3 and then 1.2,
/// and the server presents `cert`, signing with `key`. Asserts that each
/// handshake was refused with `alert` reaching the server, and returns what
/// the client said each time, in that order.
pub async fn refused(
    via: Via,
    policy: &ServerTls,
    host: &str,
    (cert, key): (&str, &str),
    alert: AlertDescription,
) -> Vec<String> {
    let mut said = Vec::new();
    for version in [&rustls::version::TLS13, &rustls::version::TLS12] {
        let server = FakeServer::new(certified(cert, key));
        let outcome = handshake(via, policy, host, server.acceptor(&[version])).await;
        let message = refusal(&outcome);
        assert_server_saw(&outcome.server, alert);
        said.push(message);
    }
    said
}

/// What the CA check says when it refuses a certificate whose key is `pin`
/// for `why`, webpki's reason: the reason, then the pin that would trust the
/// server, which is what a grd user is to do instead.
pub fn ca_refusal(why: &str, pin: &str) -> String {
    format!(
        "TLS handshake failed: unexpected error: invalid peer certificate: {why}; \
         the server's key is {pin}, and if you have checked that it is your server's, \
         --server-pin {pin} trusts it"
    )
}

// ------------------------------------------------------------ the web client

/// The frame the proxy would send for `policy` and `host`: what the browser's
/// client is built from.
pub fn frame(policy: &ServerTls, host: &str) -> Vec<u8> {
    policy
        .policy_frame(host)
        .expect("a frame the policy can write")
        .bytes
}

/// What a web handshake came to on each side. The client's end keeps its
/// pipe, so a test can go on to send and receive through it.
pub struct WebOutcome {
    pub client: Result<WebPipe, ConnectError>,
    pub server: io::Result<TlsStream<DuplexStream>>,
}

/// `web::Client` and its end of the pipe, driven as the wasm's transport
/// drives it over the WebSocket: what the client has to send is written
/// after every step, and what the pipe gives is fed as it comes, in chunks
/// of whatever size the pipe hands over.
pub struct WebPipe {
    pub client: web::Client,
    io: DuplexStream,
}

impl WebPipe {
    /// Writes what the client has to send, if anything.
    pub async fn flush(&mut self) -> io::Result<()> {
        let out = self.client.take_outgoing();
        if !out.is_empty() {
            self.io.write_all(&out).await?;
        }
        Ok(())
    }

    /// Finishes the handshake once the ClientHello is out: each chunk from
    /// the pipe in and the answer out, until the handshake is done or
    /// refused. A refusal's alert goes out before the refusal is reported,
    /// so the server sees why, as it does from the native client.
    async fn handshake(&mut self) -> Result<(), ConnectError> {
        let mut buf = vec![0u8; 16 * 1024];
        while self.client.is_handshaking() {
            let n = self
                .io
                .read(&mut buf)
                .await
                .map_err(ConnectError::Handshake)?;
            if n == 0 {
                return Err(ConnectError::Handshake(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the server closed the pipe during the handshake",
                )));
            }
            let fed = self.client.feed(&buf[..n]);
            self.flush().await.map_err(ConnectError::Handshake)?;
            fed?;
        }
        Ok(())
    }

    /// Encrypts `bytes` and writes the records.
    pub async fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.client.write_plain(bytes).map_err(io::Error::other)?;
        self.flush().await
    }

    /// Reads the pipe, feeding the client, until `n` plaintext bytes have
    /// arrived or the server has closed; what arrived.
    pub async fn recv(&mut self, n: usize) -> Result<Vec<u8>, ConnectError> {
        let mut out = Vec::new();
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            self.client.read_plain(&mut out);
            if out.len() >= n || self.client.peer_closed() {
                return Ok(out);
            }
            let got = self
                .io
                .read(&mut buf)
                .await
                .map_err(ConnectError::Handshake)?;
            if got == 0 {
                return Ok(out);
            }
            let fed = self.client.feed(&buf[..got]);
            self.flush().await.map_err(ConnectError::Handshake)?;
            fed?;
        }
    }

    /// Every byte left in the pipe until the server closes its end, raw and
    /// unfed, for a test that feeds them in one call.
    pub async fn drain_pipe(&mut self) -> Vec<u8> {
        let mut all = Vec::new();
        self.io.read_to_end(&mut all).await.expect("the pipe");
        all
    }

    /// Sends the client's close_notify.
    pub async fn close(&mut self) -> io::Result<()> {
        self.client.close();
        self.flush().await
    }
}

/// The browser's client, built from `frame`, against `acceptor`, over an
/// in-memory pipe. Either side giving up drops its end, so the other sees
/// the pipe close rather than waiting for ever.
///
/// Beside [`handshake`], which answers with a [`Connected`] for either
/// client, because `web_client.rs` and `hybrid.rs` need the [`WebPipe`] and
/// the server's stream after the handshake (bytes both ways, a close_notify,
/// the suites one at a time), as [`handshake_native`] keeps the native
/// stream for `stream.rs`.
pub async fn web_handshake(frame: Vec<u8>, acceptor: TlsAcceptor) -> WebOutcome {
    web_pump(Ok(frame), acceptor).await.1
}

/// [`web_handshake`], with the ClientHello the client sent, its first
/// `take_outgoing`; `frame` is what the policy wrote, or its refusal, which
/// the client reports as its own with nothing sent, as the native client
/// reports the same policy's. The pipe holds 256 KiB each way, so a server
/// can write four full records and close without the client reading in
/// between.
async fn web_pump(
    frame: Result<Vec<u8>, ConnectError>,
    acceptor: TlsAcceptor,
) -> (Vec<u8>, WebOutcome) {
    let (client_io, server_io) = tokio::io::duplex(256 * 1024);
    let server = async move { acceptor.accept(server_io).await };
    let client = async move {
        let mut hello = Vec::new();
        let client = web_connect(frame, client_io, &mut hello).await;
        (hello, client)
    };
    let ((hello, client), server) = tokio::join!(client, server);
    (hello, WebOutcome { client, server })
}

/// `web::Client` built from `frame` and its handshake run over `io`, with
/// the ClientHello it opened with left in `hello`, whether or not the
/// handshake then completed.
async fn web_connect(
    frame: Result<Vec<u8>, ConnectError>,
    io: DuplexStream,
    hello: &mut Vec<u8>,
) -> Result<WebPipe, ConnectError> {
    let client = web::Client::new(&frame?)?;
    let mut pipe = WebPipe { client, io };
    *hello = pipe.client.take_outgoing();
    pipe.io
        .write_all(hello)
        .await
        .map_err(ConnectError::Handshake)?;
    pipe.handshake().await?;
    Ok(pipe)
}

/// The web client's refusal as text, for the tests that read what it says.
pub fn web_refusal(outcome: &WebOutcome) -> String {
    match &outcome.client {
        Ok(_) => panic!("the handshake completed"),
        Err(e) => e.to_string(),
    }
}

/// Whether a refused handshake's server end ended on the alert the client
/// sent, as tokio-rustls surfaces one: rustls's `AlertReceived`, wrapped as
/// an `InvalidData` error whose text names the alert (`received fatal
/// alert: BadCertificate`). A pipe dropped with no alert sent is
/// `UnexpectedEof` instead, and `is_err()` alone cannot tell the two apart,
/// so it could not hold what `feed`'s doc promises: that a refusal's alert
/// is waiting in `take_outgoing` and reaches the server before the socket
/// goes.
pub fn server_saw_alert(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::InvalidData
        && err.to_string().starts_with("received fatal alert: ")
}

/// Asserts that `server`, a refused handshake's server end, saw the alert.
pub fn assert_server_saw_alert<T>(server: &io::Result<T>) {
    match server {
        Ok(_) => panic!("the server completed the handshake"),
        Err(e) => assert!(
            server_saw_alert(e),
            "the server saw no alert: {e} ({:?})",
            e.kind()
        ),
    }
}

/// The alert a refused handshake's server end ended on, read off the
/// rustls error tokio-rustls wraps (`AlertReceived`); `None` for an end
/// that was not an alert.
pub fn server_alert<T>(server: &io::Result<T>) -> Option<AlertDescription> {
    let err = server.as_ref().err()?;
    match err.get_ref()?.downcast_ref::<rustls::Error>()? {
        rustls::Error::AlertReceived(alert) => Some(*alert),
        _ => None,
    }
}

/// Asserts that `server`, a refused handshake's server end, ended on
/// `alert`: the description the client chose for its refusal (RFC 8446
/// section 6.2, RFC 5246 section 7.2.2), which is all the server learns of
/// why, and what its log says.
pub fn assert_server_saw<T>(server: &io::Result<T>, alert: AlertDescription) {
    match server {
        Ok(_) => panic!("the server completed the handshake"),
        Err(e) => assert_eq!(
            server_alert(server),
            Some(alert),
            "the server's end: {e} ({:?})",
            e.kind()
        ),
    }
}
