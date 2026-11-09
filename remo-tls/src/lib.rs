//! The one check of the RDP server's certificate, for every client this
//! tree has: the live checks' harness (`remo-live`), through the `native`
//! feature, and the browser (`remo-wasm`), whose transport runs the `web`
//! feature's client by the policy the proxy (`remo-proxy`) sends it as its
//! first message. The proxy checks no certificate itself: it builds the base
//! to write that policy (`docs/design/2026-10-09-browser-tls.md`).
//!
//! The session's TLS is what carries the password -- in the NTLM exchange
//! and again in the Client Info PDU -- and the server's `subjectPublicKey`,
//! which CredSSP binds the NTLM exchange to (MS-CSSP 3.1.5). [`ServerTls`] is
//! the policy that decides which server that is: the system roots plus any
//! `--server-ca`, a `--server-pin`, or `--insecure-server-tls`.
//!
//! The crate is a base and three features (`docs/design/2026-10-09-browser-tls.md`):
//!
//! - **The base** builds for every target, wasm32 included: [`ServerTls`] and
//!   the reading of its pins and CA files, the system roots (file and
//!   environment reads that compile on wasm32 and are never called there),
//!   the policy frame the proxy sends and the browser reads
//!   ([`ServerTls::policy_frame`], [`PolicyFrame`]), [`ConnectError`] and
//!   [`Negotiated`]. The proxy depends on the base alone.
//! - **`native`** is the tokio handshake on aws-lc-rs: `ServerTls::connect`
//!   and `ServerStream`. The live checks (`remo-live`) dial with it; the
//!   proxy's tests use it as an HTTPS client, and nothing the proxy ships does.
//! - **`web`** is rustls on ring, with the X25519MLKEM768 group and
//!   `web::Client`, a client with no I/O of its own, for the browser.
//!
//! - **`testing`** is `testing::FixtureServer`, a rustls server with no I/O
//!   of its own, on aws-lc-rs, presenting the test fixtures: a TLS peer for
//!   crates whose tests may not name rustls, which is the wasm's. It implies
//!   `native`, and lets the hybrid group encapsulate, the server side its own
//!   tests need. Never for a binary.
//!
//! The proxy has depended on the base alone since the browser took the
//! server's TLS over; its `native` is a dev-dependency's, for those HTTPS
//! tests.
//!
//! The native and the web client check the certificate through the same
//! three verifiers, which take the signature algorithms of the provider in
//! use instead of naming one, so that the clients cannot drift apart the way
//! the two X.509 walkers did (SEC-11). No public item names a rustls or
//! tokio-rustls type: the proxy's public API carries [`ServerTls`], so a
//! change of TLS stack is then this crate's alone.

#![forbid(unsafe_code)]

mod frame;
#[cfg(feature = "native")]
mod native;
#[cfg(any(feature = "web", feature = "testing"))]
mod pump;
#[cfg(feature = "testing")]
pub mod testing;
#[cfg(any(feature = "native", feature = "web"))]
mod verify;
#[cfg(feature = "web")]
pub mod web;

pub use frame::{
    check_frame_name, longest_frame_name, FrameError, PolicyFrame, PolicyKind, WrittenFrame, MAGIC,
    MAX_FRAME, MAX_RELAY_MESSAGE, VERSION,
};
#[cfg(feature = "native")]
pub use native::ServerStream;

use remo_spki as spki;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::CertificateDer;
use rustls::RootCertStore;
use sha2::Digest;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "native")]
use verify::Check;

/// The pin on a DER certificate's key: SHA-256 over its SubjectPublicKeyInfo
/// (RFC 7469 section 2.4), the rule `remo-spki` holds for every client.
fn pin_of(cert_der: &[u8]) -> Option<spki::Pin> {
    spki::Pin::of_certificate(cert_der, |der| sha2::Sha256::digest(der).into())
}

/// PEM bundles of the system's trusted roots, in the order they are tried.
///
/// There is no portable API for this and no crate here to ask, so the list is
/// the one OpenSSL itself compiles in on the platforms this client runs on:
/// Fedora and RHEL first, then the Debian family, then SUSE, then the BSD and
/// macOS layout. `SSL_CERT_FILE` and `SSL_CERT_DIR` override the list, as they
/// do for OpenSSL.
///
/// # macOS
///
/// `/etc/ssl/cert.pem` exists there, so this finds roots, but it is the static
/// bundle shipped with the OS. macOS keeps the trust decisions a user or an
/// administrator makes in the Keychain, which is a database and not a file, and
/// nothing here reads it. A root installed into the System keychain -- how a
/// private CA usually arrives -- is therefore invisible to this client, and
/// such a server has to be named with `--server-ca`. Reading the Keychain needs
/// Security.framework, i.e. a dependency; that trade is deliberate, not an
/// oversight.
const SYSTEM_ROOT_BUNDLES: &[&str] = &[
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/ssl/ca-bundle.pem",
    "/etc/ssl/cert.pem",
];

/// What the log says on every connection whose server certificate is not
/// checked. It is per connection and not once at start-up
/// because it is each connection's credentials that travel unauthenticated;
/// the proxy logs these words for that reason for each session whose
/// browser it tells not to check, the browser logs them to the console, and
/// the live checks log them on every connection.
pub const INSECURE_SERVER_TLS_WARNING: &str =
    "the server certificate is not checked: --insecure-server-tls";

/// How a client authenticates the RDP server it dials (PRX-09).
///
/// The session's TLS is what carries the password -- in the NTLM exchange and
/// again in the Client Info PDU -- so what the certificate check decides is
/// whether those reach the server the user named or whatever answered on its
/// address. It is on unless the user turns it off, and the three ways are the
/// proxy's flags: `--server-ca`, `--server-pin` and `--insecure-server-tls`.
///
/// What is kept is the configuration and not a built rustls configuration:
/// a client builds one per connection (`connect`, with `native`), so a
/// failure ends that connection instead of the process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerTls {
    /// Certificates trusted on top of the system roots, as DER, read from
    /// the `--server-ca` files at start-up.
    roots: Vec<CertificateDer<'static>>,
    /// Whether the server's chain, expiry and name are checked at all.
    verify: bool,
    /// `--server-pin`: when there are any, the server's key must be one of
    /// them and nothing else is checked or accepted.
    pins: Vec<spki::Pin>,
}

impl Default for ServerTls {
    /// The system roots and nothing else: a client nobody configured still
    /// checks the server it hands the password to.
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            verify: true,
            pins: Vec::new(),
        }
    }
}

impl ServerTls {
    /// Verify against the system roots plus every certificate in the
    /// `--server-ca` files, which are read and parsed here so that a wrong
    /// path or a file that holds no certificate is a start-up error.
    ///
    /// The roots are *added to* the system ones, never substituted for them,
    /// so naming a private CA does not stop a publicly issued certificate
    /// from verifying. Give it where the RDP server carries a private CA's
    /// certificate. A path may be a directory, read the way `SSL_CERT_DIR` is.
    ///
    /// # Errors
    ///
    /// The message names the path: it could not be read, it holds no
    /// `CERTIFICATE` block (an empty file, or a key file given by mistake),
    /// or one of its blocks is not a certificate a trust anchor can be made
    /// of. A directory is read leniently, as `SSL_CERT_DIR` is: only one
    /// holding no certificate at all is an error.
    pub fn verifying(roots: &[PathBuf]) -> Result<Self, String> {
        let mut certs = Vec::new();
        for path in roots {
            // A directory is read the way `SSL_CERT_DIR` is. Without this the
            // flag and the variable would disagree about what a path may be,
            // which is a difference a user has no reason to expect.
            if path.is_dir() {
                // Lenient about each file, as SSL_CERT_DIR is, but PX-9's
                // check holds for the directory: one with no usable anchor
                // is this path's error at start-up, not a debug line in
                // every session's store (audit 2026-10-22).
                let found = load_pem_dir(path)?;
                if !found
                    .iter()
                    .any(|cert| RootCertStore::empty().add(cert.clone()).is_ok())
                {
                    return Err(format!(
                        "{}: no usable CA certificate in the directory",
                        path.display()
                    ));
                }
                certs.extend(found);
            } else {
                let found = load_pem_certificates(path)?;
                // Each is made a trust anchor now, as the store will make it,
                // so a block that is no X.509 certificate is this path's
                // error at start-up rather than a `debug` line in every
                // session's store, after the flag was said to be trusted
                // (PX-9).
                for cert in &found {
                    RootCertStore::empty().add(cert.clone()).map_err(|e| {
                        format!("{}: not a usable CA certificate: {e}", path.display())
                    })?;
                }
                certs.extend(found);
            }
        }
        Ok(Self {
            roots: certs,
            verify: true,
            pins: Vec::new(),
        })
    }

    /// Accept the server whose key is one of `pins`, and no other
    /// (`--server-pin`). Each is `sha256//<base64>` or the path of a PEM
    /// file whose certificates' keys are pinned, read here so that a wrong
    /// one is a start-up error.
    ///
    /// # Errors
    ///
    /// The message names the flag and the value: text that starts like a
    /// pin and is not one, a file that cannot be read or holds no
    /// certificate, or a certificate whose key cannot be found; and an empty
    /// `pins`, which pins nothing (it built the CA policy until 2026-10-23).
    /// A file that cannot be used whose name is a pin's digest without its
    /// `sha256//` is also told how a pin is written.
    pub fn pinning(pins: &[String]) -> Result<Self, String> {
        if pins.is_empty() {
            return Err("--server-pin: no pin given".to_string());
        }
        let mut parsed = Vec::new();
        for value in pins {
            if value.starts_with("sha256//") {
                parsed.push(
                    value
                        .parse::<spki::Pin>()
                        .map_err(|e| format!("--server-pin {value}: {e}"))?,
                );
                continue;
            }
            let certs = load_pem_certificates(Path::new(value)).map_err(|e| {
                // openssl's recipe prints the digest alone (R1-16,
                // docs/audit/2026-11-06-release-review/), and the one
                // parser of a pin says whether that is what this is.
                let written = format!("sha256//{value}");
                if written.parse::<spki::Pin>().is_ok() {
                    format!("--server-pin {value}: {e}; as a pin it is written {written}")
                } else {
                    format!("--server-pin {value}: {e}")
                }
            })?;
            for cert in certs {
                parsed.push(pin_of(&cert).ok_or_else(|| {
                    format!("--server-pin {value}: no public key in the certificate")
                })?);
            }
        }
        Ok(Self {
            roots: Vec::new(),
            verify: true,
            pins: parsed,
        })
    }

    /// Accept whatever certificate the server sends
    /// (`--insecure-server-tls`), from a server that holds its key: the
    /// handshake's signature is still checked against the certificate,
    /// which is what CredSSP's binding to that key relies on (TLS-01).
    pub fn insecure() -> Self {
        Self {
            roots: Vec::new(),
            verify: false,
            pins: Vec::new(),
        }
    }

    /// Whether the server's certificate is checked at all.
    pub fn verifies(&self) -> bool {
        self.verify
    }

    /// The check this policy asks for, with the roots read now, so a CA added
    /// to the system bundle needs no restart: [`ServerTls::policy`] as the
    /// native client installs it.
    ///
    /// The browser never calls it, since it reads this machine's roots: its
    /// check comes from the anchors the proxy's frame carries, through the
    /// same policy (`PolicyFrame::check`, with `web`).
    #[cfg(feature = "native")]
    pub(crate) fn check(&self) -> Result<Check, String> {
        Ok(self.policy(log::Level::Debug)?.into())
    }
}

/// The roots the CA check verifies against: the `--server-ca` certificates
/// and the system's, `system` being what [`system_roots`] found.
///
/// A function of its two sources, so that its rules can be tested without
/// a machine that has or lacks a bundle: the `--server-ca` roots are added
/// to the system's and never replace them, a machine without system roots
/// is still usable through `--server-ca`, and only a store left empty is an
/// error.
///
/// Its counts are logged at `counts`, which is the caller's to choose
/// (BT-P4 and its follow-up): a native connection checks once and has them
/// at `debug`, while the proxy builds a frame for every session, in a crate
/// with no session to name in a line, and has them at `trace`, its own
/// tagged `debug` line naming the count it sends. A missing system bundle is
/// said at `warn` once each time it is lost, which in the proxy is first its
/// start-up check, and at `debug` while it stays lost, so that a session
/// does not repeat it untagged, nor a native client at each redirect; a
/// bundle found again makes its next loss news.
///
/// # Errors
///
/// A message naming `--server-ca` when neither source gave a usable root,
/// so that the refusal comes before any handshake and says what to do,
/// instead of every server failing one handshake later.
fn root_store(
    server_ca: &[CertificateDer<'static>],
    system: Result<Vec<CertificateDer<'static>>, String>,
    counts: log::Level,
) -> Result<RootCertStore, String> {
    static NO_SYSTEM_ROOTS_SAID: AtomicBool = AtomicBool::new(false);
    root_store_saying(server_ca, system, counts, &NO_SYSTEM_ROOTS_SAID)
}

/// `root_store` with the flag that says whether a missing system bundle has
/// been said at `warn` already: the process's own for every caller, and one
/// of a test's, so that the order of its calls is all that decides.
fn root_store_saying(
    server_ca: &[CertificateDer<'static>],
    system: Result<Vec<CertificateDer<'static>>, String>,
    counts: log::Level,
    no_system_roots_said: &AtomicBool,
) -> Result<RootCertStore, String> {
    let mut store = RootCertStore::empty();
    let (added, unusable) = store.add_parsable_certificates(server_ca.iter().cloned());
    if !server_ca.is_empty() {
        log::log!(
            counts,
            "[tls] --server-ca: {added} root certificates, {unusable} unusable"
        );
    }
    // Best effort: a machine with no bundle is still usable through
    // --server-ca, and it is an empty store, not a missing file, that
    // makes a session impossible.
    match system {
        Ok(certs) => {
            // Found again: its next loss is news, said at `warn` once more.
            no_system_roots_said.store(false, Ordering::Relaxed);
            let (added, unusable) = store.add_parsable_certificates(certs);
            log::log!(
                counts,
                "[tls] system roots: {added} root certificates, {unusable} unusable"
            );
        }
        Err(why) if no_system_roots_said.swap(true, Ordering::Relaxed) => {
            log::debug!("[tls] no system root certificates: {why}");
        }
        Err(why) => log::warn!("[tls] no system root certificates: {why}"),
    }
    // The two sources overlap on some hosts (Fedora's cargo exports
    // SSL_CERT_DIR=/etc/pki/tls/certs beside SSL_CERT_FILE, and that
    // directory's hash symlinks are the bundle again), and rustls pushes
    // every certificate it is given. Natively a duplicate only costs a try,
    // but the policy frame carries each one to the browser. The anchor is
    // the identity (subject, key and constraints), so a re-issued root is
    // one anchor too, and the first occurrence stays, so the order is
    // --server-ca then the system's and the frame's bytes are deterministic.
    let before = store.roots.len();
    let mut seen = std::collections::HashSet::with_capacity(before);
    store.roots.retain(|anchor| seen.insert(anchor.clone()));
    if store.roots.len() < before {
        log::log!(
            counts,
            "[tls] roots: {} duplicate anchors dropped",
            before - store.roots.len()
        );
    }
    if store.is_empty() {
        return Err(
            "no root certificates to verify the server against, name one with --server-ca"
                .to_string(),
        );
    }
    Ok(store)
}

/// Why a client produced no connection: `connect` (with `native`), or
/// `web::Client` (with `web`), which refuses with the same variants so that
/// the two clients word a refusal alike.
///
/// Each frontend words these its own way; `Display` gives a message fit for
/// a log line.
#[derive(Debug)]
pub enum ConnectError {
    /// This connection's TLS configuration could not be built: the provider
    /// has no protocol versions, or verification is on and there is no root
    /// certificate to verify against; for `web::Client`, also a policy frame
    /// it cannot use. The message says which.
    Config(String),
    /// The host, which the error carries, is neither an address nor a name
    /// rustls takes as a DNS name.
    Name(String),
    /// The handshake failed: the socket, the peer, or a certificate the
    /// policy refused. A refusal by the CA check carries the server's pin.
    Handshake(io::Error),
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConnectError::Config(message) => f.write_str(message),
            ConnectError::Name(host) => write!(f, "not a server name: {host}"),
            ConnectError::Handshake(e) => write!(f, "TLS handshake failed: {e}"),
        }
    }
}

impl std::error::Error for ConnectError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ConnectError::Handshake(e) => Some(e),
            ConnectError::Config(_) | ConnectError::Name(_) => None,
        }
    }
}

/// A value rustls names, as rustls spells it (`TLSv1_3`, `X25519`), and one
/// it does not know as its number; `none` when the handshake left it unset.
#[cfg(any(feature = "native", feature = "web"))]
fn named<T: fmt::Debug>(value: Option<T>) -> String {
    value.map_or_else(|| "none".to_string(), |value| format!("{value:?}"))
}

/// What a handshake settled on, as text: the protocol version, the cipher
/// suite and the key-exchange group, spelled as rustls spells them.
/// `Display` gives the three, comma-separated, for a log line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Negotiated {
    /// `TLSv1_3` or `TLSv1_2`.
    pub version: String,
    /// The cipher suite by its IANA name, e.g. `TLS13_AES_256_GCM_SHA384`.
    pub suite: String,
    /// The key-exchange group, e.g. `X25519MLKEM768` or `X25519`.
    pub group: String,
}

impl fmt::Display for Negotiated {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}, {}, {}", self.version, self.suite, self.group)
    }
}

/// What `state` settled on, for either client's debug line: the one reading
/// of rustls's connection state, so the two clients cannot spell it apart.
#[cfg(any(feature = "native", feature = "web"))]
pub(crate) fn negotiated_of(state: &rustls::CommonState) -> Negotiated {
    Negotiated {
        version: named(state.protocol_version()),
        suite: named(state.negotiated_cipher_suite().map(|s| s.suite())),
        group: named(state.negotiated_key_exchange_group().map(|g| g.name())),
    }
}

/// Where the system's trusted roots are read from.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RootSource {
    /// One PEM file holding a bundle of certificates.
    File(PathBuf),
    /// A directory of PEM files, OpenSSL's `SSL_CERT_DIR` layout, where the
    /// entries are usually `<subject hash>.<n>` symlinks.
    Dir(PathBuf),
}

/// The system's trusted roots, from `SSL_CERT_FILE`, `SSL_CERT_DIR` or the
/// first of [`SYSTEM_ROOT_BUNDLES`] that exists.
///
/// Both variables are honoured together when both are set, which is what
/// OpenSSL does: a site that points at a directory of extra roots and keeps
/// the distribution bundle as the file gets the union, not whichever this
/// function happened to check first.
///
/// # Errors
///
/// A message naming what was looked for when there is no source at all, or
/// what reading the source said. A directory that holds no usable certificate
/// is an error for the same reason an unreadable file is: the caller asked for
/// these roots and did not get them.
fn system_roots() -> Result<Vec<CertificateDer<'static>>, String> {
    let sources = system_root_sources(|key| std::env::var(key).ok(), |path| path.exists());
    if sources.is_empty() {
        return Err(format!(
            "none of {} is readable, and neither SSL_CERT_FILE nor SSL_CERT_DIR is set",
            SYSTEM_ROOT_BUNDLES.join(", ")
        ));
    }
    roots_from(sources)
}

/// What [`system_roots`] reads from its sources: every root any of them
/// gave. A source that failed while another gave roots is said at `debug`
/// (PX-39), since with both variables set it is a misconfiguration the
/// union would otherwise hide; with no roots at all, every failure is the
/// error.
fn roots_from(sources: Vec<RootSource>) -> Result<Vec<CertificateDer<'static>>, String> {
    let mut roots = Vec::new();
    let mut failures = Vec::new();
    for source in sources {
        match &source {
            RootSource::File(path) => match load_pem_certificates(path) {
                Ok(certs) => roots.extend(certs),
                Err(why) => failures.push(why),
            },
            RootSource::Dir(path) => match load_pem_dir(path) {
                Ok(certs) => roots.extend(certs),
                Err(why) => failures.push(why),
            },
        }
    }
    if roots.is_empty() {
        return Err(failures.join("; "));
    }
    for why in &failures {
        log::debug!("[tls] system roots: one source skipped: {why}");
    }
    Ok(roots)
}

/// Every certificate in a `SSL_CERT_DIR`-style directory.
///
/// OpenSSL looks an entry up by the hash of the subject it wants; there is no
/// index to read, so this reads them all and keeps what parses. An entry that
/// is not a certificate is skipped rather than failing the directory: these
/// directories routinely carry `.r0` revocation lists and stale symlinks
/// beside the certificates.
///
/// # Errors
///
/// A message when the directory cannot be listed, or when it is listed and
/// holds no usable certificate at all.
fn load_pem_dir(dir: &Path) -> Result<Vec<CertificateDer<'static>>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut roots = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            continue;
        }
        if let Ok(certs) = load_pem_certificates(&path) {
            roots.extend(certs);
        }
    }
    if roots.is_empty() {
        return Err(format!(
            "{}: no certificate in the directory",
            dir.display()
        ));
    }
    Ok(roots)
}

/// Where to read the system roots from: `SSL_CERT_FILE`, `SSL_CERT_DIR`, or
/// the first of [`SYSTEM_ROOT_BUNDLES`] that `exists` reports.
///
/// Both variables are returned when both are set, in OpenSSL's order, and the
/// compiled-in list is consulted only when neither is. Setting one of them is
/// how a user says "these roots, not the distribution's", so falling back to
/// the list as well would put back exactly what they replaced.
///
/// The lookups are arguments so the rules can be tested without a machine that
/// has the files, as `remo-live`'s `LiveConfig::from_sources` takes the
/// environment. A path a variable names is returned whether or not it exists:
/// the user named it, so a missing file there is an error to report and not a
/// reason to silently read something else.
fn system_root_sources<V, E>(var: V, exists: E) -> Vec<RootSource>
where
    V: Fn(&str) -> Option<String>,
    E: Fn(&Path) -> bool,
{
    let named = |key: &str| {
        var(key)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let mut sources = Vec::new();
    if let Some(file) = named("SSL_CERT_FILE") {
        sources.push(RootSource::File(file));
    }
    if let Some(dir) = named("SSL_CERT_DIR") {
        sources.push(RootSource::Dir(dir));
    }
    if sources.is_empty() {
        if let Some(path) = SYSTEM_ROOT_BUNDLES
            .iter()
            .map(PathBuf::from)
            .find(|path| exists(path))
        {
            sources.push(RootSource::File(path));
        }
    }
    sources
}

/// Every `CERTIFICATE` block in a PEM file, as DER.
///
/// # Errors
///
/// The message names the path: it could not be read, one of its blocks is
/// not a certificate, or it holds no certificate at all.
fn load_pem_certificates(path: &Path) -> Result<Vec<CertificateDer<'static>>, String> {
    let pem = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut certs = Vec::new();
    for block in CertificateDer::pem_slice_iter(&pem) {
        certs.push(block.map_err(|e| format!("load a certificate from {}: {e}", path.display()))?);
    }
    if certs.is_empty() {
        return Err(format!("{} holds no CERTIFICATE block", path.display()));
    }
    Ok(certs)
}

#[cfg(test)]
mod tests {
    use super::{
        load_pem_certificates, load_pem_dir, pin_of, root_store, system_root_sources, RootSource,
    };
    use rustls::pki_types::CertificateDer;
    use rustls::RootCertStore;
    use std::path::{Path, PathBuf};

    /// Byte-identical copies of `remo-live/tests/fixtures`. A self-signed
    /// RSA-2048 certificate for CN=remo-test, generated with the openssl CLI.
    const CERT_DER: &[u8] = include_bytes!("../tests/fixtures/server_cert.der");
    /// A CA (`ca_cert.pem`) and the leaf it signed, which carries
    /// `subjectAltName = IP:127.0.0.1` and `extendedKeyUsage = serverAuth`.
    const LEAF_CERT_DER: &[u8] = include_bytes!("../tests/fixtures/server_leaf_cert.der");

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    fn server_ca_pem() -> PathBuf {
        fixture("ca_cert.pem")
    }

    /// PX-9 (inventory 2026-10-17): a `CERTIFICATE` block holding DER that
    /// is no X.509 certificate (`30 03 02 01 00`) passed start-up, and the
    /// store dropped it later, logged at `debug`, after the proxy had said
    /// at `info` that it trusted the file.
    #[test]
    fn a_server_ca_that_is_no_trust_anchor_is_a_start_up_error() {
        let path = fixture("not_x509_cert.pem");
        let why = super::ServerTls::verifying(std::slice::from_ref(&path)).unwrap_err();
        assert!(why.contains(&path.display().to_string()), "{why}");
        assert!(super::ServerTls::verifying(&[server_ca_pem()]).is_ok());
    }

    /// A pin list with nothing in it pins nothing, so it is an error rather
    /// than the CA policy it used to build, against `pinning`'s promise of
    /// accepting the pinned key and no other (audit 2026-10-22). Both
    /// callers test for an empty list first; a third would not have known.
    #[test]
    fn pinning_nothing_is_an_error() {
        let why = super::ServerTls::pinning(&[]).unwrap_err();
        assert!(why.contains("--server-pin"), "{why}");
    }

    /// openssl's recipe for a pin prints the digest alone, which is no pin
    /// and so is read as the path of a file, which does not exist: the
    /// refusal names the flag and says how a pin is written, where it said
    /// only that the file could not be read (R1-16,
    /// docs/audit/2026-11-06-release-review/).
    #[test]
    fn a_digest_without_its_prefix_is_told_how_a_pin_is_written() {
        // The SHA-256 of nothing, in base64.
        let digest = "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=";
        let why = super::ServerTls::pinning(&[digest.to_string()]).unwrap_err();
        assert!(
            why.starts_with(&format!("--server-pin {digest}: read {digest}: ")),
            "{why}"
        );
        assert!(
            why.ends_with(&format!("; as a pin it is written sha256//{digest}")),
            "{why}"
        );
    }

    /// Every refusal of a value read as a certificate file names the flag,
    /// as the refusals of a value read as a pin do, and a value that is no
    /// digest is not told how a pin is written.
    #[test]
    fn a_pin_file_that_cannot_be_used_is_refused_naming_the_flag() {
        let missing = "/no/such/cert.pem";
        let why = super::ServerTls::pinning(&[missing.to_string()]).unwrap_err();
        assert!(
            why.starts_with(&format!("--server-pin {missing}: read {missing}: ")),
            "{why}"
        );
        assert!(!why.contains("sha256//"), "{why}");

        // A key, DER, given in place of a certificate.
        let key = fixture("server_key_pkcs8.der").display().to_string();
        let why = super::ServerTls::pinning(std::slice::from_ref(&key)).unwrap_err();
        assert_eq!(
            why,
            format!("--server-pin {key}: {key} holds no CERTIFICATE block")
        );
    }

    /// PX-9's check for a `--server-ca` directory too: one holding no
    /// usable anchor passed start-up and was dropped in every session's
    /// store at `debug` (audit 2026-10-22). A directory stays lenient about
    /// each file, as `SSL_CERT_DIR` is, as long as one anchor is usable.
    #[test]
    fn a_server_ca_directory_with_no_trust_anchor_is_a_start_up_error() {
        let base = std::env::temp_dir().join(format!("remo-ca-dir-{}", std::process::id()));
        let none = base.join("none");
        let one = base.join("one");
        for dir in [&none, &one] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::copy(fixture("not_x509_cert.pem"), dir.join("bad.pem")).unwrap();
        }
        std::fs::copy(server_ca_pem(), one.join("ca.pem")).unwrap();
        let why = super::ServerTls::verifying(std::slice::from_ref(&none)).unwrap_err();
        assert!(why.contains(&none.display().to_string()), "{why}");
        assert!(super::ServerTls::verifying(std::slice::from_ref(&one)).is_ok());
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// The fixture's pin as the openssl CLI computes it, which is the
    /// independent check on what remo-spki hashes:
    /// `openssl x509 -inform der -in server_cert.der -pubkey -noout |
    ///  openssl pkey -pubin -outform der | openssl dgst -sha256 -binary | base64`
    const CERT_PIN: &str = "sha256//OCb11GIc+1SIVxVV04cFH91Q/8kaIfkukj+HOF00j0I=";
    /// The same for the CA-signed leaf.
    const LEAF_PIN: &str = "sha256//lTdp6/sVa2cmSYcSCSloqFkam3LVEKqtQid02ApOop4=";

    #[test]
    fn a_certificates_pin_is_what_openssl_computes() {
        assert_eq!(pin_of(CERT_DER), CERT_PIN.parse().ok());
        assert_eq!(pin_of(LEAF_CERT_DER), LEAF_PIN.parse().ok());
    }

    /// The one trust anchor `cert` makes on its own, to find it in a store.
    fn anchor(cert: &CertificateDer<'static>) -> rustls::pki_types::TrustAnchor<'static> {
        let mut store = RootCertStore::empty();
        store.add(cert.clone()).expect("a root rustls takes");
        store.roots.remove(0)
    }

    /// `--server-ca` names a private CA on top of the public ones, so a
    /// publicly issued server still verifies with it given: the two are
    /// added together, never one for the other.
    #[test]
    fn server_ca_roots_are_added_to_the_system_roots() {
        let server_ca = load_pem_certificates(&server_ca_pem()).unwrap();
        let system = vec![CertificateDer::from(CERT_DER.to_vec())];
        let store = root_store(&server_ca, Ok(system.clone()), log::Level::Debug).unwrap();
        assert_eq!(store.len(), 2);
        assert!(store.roots.contains(&anchor(&server_ca[0])));
        assert!(store.roots.contains(&anchor(&system[0])));
    }

    /// The two sources overlap on some hosts: Fedora's cargo exports
    /// `SSL_CERT_DIR=/etc/pki/tls/certs` beside `SSL_CERT_FILE`, and that
    /// directory's hash symlinks are the bundle's roots again. A root the
    /// store held twice cost the browser a copy of it in the policy frame.
    #[test]
    fn the_same_root_from_both_sources_is_one_anchor() {
        let ca = load_pem_certificates(&server_ca_pem()).unwrap().remove(0);
        let store = root_store(
            std::slice::from_ref(&ca),
            Ok(vec![ca.clone()]),
            log::Level::Debug,
        )
        .unwrap();
        assert_eq!(store.roots, vec![anchor(&ca)]);
    }

    /// The first occurrence stays, so the order is `--server-ca` then the
    /// system's and the frame's bytes are the same on every run.
    #[test]
    fn a_root_listed_twice_in_the_system_sources_is_one_anchor_in_order() {
        let ca = load_pem_certificates(&server_ca_pem()).unwrap().remove(0);
        let other = CertificateDer::from(CERT_DER.to_vec());
        let store = root_store(
            &[],
            Ok(vec![ca.clone(), ca.clone(), other.clone()]),
            log::Level::Debug,
        )
        .unwrap();
        assert_eq!(store.roots, vec![anchor(&ca), anchor(&other)]);
    }

    /// A machine without a bundle is still usable through `--server-ca`.
    #[test]
    fn server_ca_is_enough_without_system_roots() {
        let server_ca = load_pem_certificates(&server_ca_pem()).unwrap();
        let store =
            root_store(&server_ca, Err("no bundle".to_string()), log::Level::Debug).unwrap();
        assert_eq!(store.roots, vec![anchor(&server_ca[0])]);
    }

    /// With no root at all nothing could verify, so the configuration is
    /// refused before the handshake, in words that say what to do. The
    /// native transport passes this text through `start_tls` unchanged
    /// (`connect_error` in `remo-live/src/transport.rs`).
    #[test]
    fn a_store_with_no_root_is_refused_naming_server_ca() {
        let expected =
            "no root certificates to verify the server against, name one with --server-ca";
        for system in [Err("no bundle".to_string()), Ok(Vec::new())] {
            let err = root_store(&[], system, log::Level::Debug)
                .map(|_| ())
                .unwrap_err();
            assert_eq!(err, expected);
        }
    }

    #[test]
    fn a_pem_file_yields_every_certificate_in_it() {
        let certs = load_pem_certificates(&server_ca_pem()).unwrap();
        assert_eq!(certs.len(), 1);
        // The same certificate the leaf fixture was signed by.
        assert!(!certs[0].as_ref().is_empty());
    }

    #[test]
    fn the_system_bundle_is_ssl_cert_file_then_the_usual_paths() {
        let none = |_: &str| None;
        let nothing_exists = |_: &Path| false;
        // A path a variable names is taken as it is, existing or not.
        let only = |key: &str, value: &str| {
            let (key, value) = (key.to_string(), value.to_string());
            move |asked: &str| (asked == key).then(|| value.clone())
        };

        // A named path is reported rather than quietly replaced.
        assert_eq!(
            system_root_sources(only("SSL_CERT_FILE", "/tmp/roots.pem"), nothing_exists),
            vec![RootSource::File(PathBuf::from("/tmp/roots.pem"))]
        );
        assert_eq!(
            system_root_sources(only("SSL_CERT_DIR", "/tmp/roots.d"), nothing_exists),
            vec![RootSource::Dir(PathBuf::from("/tmp/roots.d"))]
        );
        // Both together, in OpenSSL's order, and neither suppresses the other.
        assert_eq!(
            system_root_sources(|_| Some("/tmp/both".to_string()), nothing_exists),
            vec![
                RootSource::File(PathBuf::from("/tmp/both")),
                RootSource::Dir(PathBuf::from("/tmp/both")),
            ]
        );
        // Either variable set means the compiled-in list is not consulted:
        // naming roots is how a user replaces the distribution's.
        assert_eq!(
            system_root_sources(only("SSL_CERT_DIR", "/tmp/roots.d"), |_| true),
            vec![RootSource::Dir(PathBuf::from("/tmp/roots.d"))]
        );
        // Empty is unset.
        assert_eq!(
            system_root_sources(|_| Some(String::new()), nothing_exists),
            vec![]
        );
        assert_eq!(system_root_sources(none, nothing_exists), vec![]);
        // Otherwise the first of the list that is there.
        let only_debian = |path: &Path| path == Path::new("/etc/ssl/certs/ca-certificates.crt");
        assert_eq!(
            system_root_sources(none, only_debian),
            vec![RootSource::File(PathBuf::from(
                "/etc/ssl/certs/ca-certificates.crt"
            ))]
        );
        let only_suse = |path: &Path| path == Path::new("/etc/ssl/ca-bundle.pem");
        assert_eq!(
            system_root_sources(none, only_suse),
            vec![RootSource::File(PathBuf::from("/etc/ssl/ca-bundle.pem"))],
            "SUSE keeps its bundle where neither the Fedora nor the Debian path looks"
        );
        assert_eq!(
            system_root_sources(none, |_| true),
            vec![RootSource::File(PathBuf::from(
                "/etc/pki/tls/certs/ca-bundle.crt"
            ))],
            "the first that exists wins"
        );
    }

    /// A `SSL_CERT_DIR` directory yields the certificates in it, skips what is
    /// not one, and is an error when it holds none: the caller asked for these
    /// roots, so coming back empty has to be reported, not silently accepted.
    #[test]
    fn a_root_directory_yields_its_certificates_and_skips_the_rest() {
        let dir = std::env::temp_dir().join(format!("remo-roots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");

        assert!(
            load_pem_dir(&dir).is_err(),
            "an empty directory names no roots"
        );

        let pem = std::fs::read(fixture("ca_cert.pem")).expect("fixture");
        std::fs::write(dir.join("0123abcd.0"), &pem).expect("write");
        // What OpenSSL leaves beside the certificates: a revocation list, and
        // a subdirectory. Neither parses, and neither may fail the directory.
        std::fs::write(dir.join("0123abcd.r0"), b"not a certificate\n").expect("write");
        std::fs::create_dir_all(dir.join("nested")).expect("nested");

        let roots = load_pem_dir(&dir).expect("the directory holds one certificate");
        assert_eq!(roots.len(), 1);
        assert_eq!(
            roots,
            load_pem_certificates(&dir.join("0123abcd.0")).unwrap()
        );

        std::fs::remove_dir_all(&dir).expect("cleanup");
    }
}

// What `root_store` logs, and at which level for which caller (BT-P4 and its
// follow-up): it runs per connection for a native client and per session
// for the proxy, and this crate has no session to name in a line.
#[cfg(test)]
mod root_lines {
    use super::{load_pem_certificates, root_store_saying, roots_from, RootSource, ServerTls};
    use std::path::Path;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Mutex, Once};
    use std::thread::ThreadId;

    /// Every `[tls]` record, with the thread that wrote it.
    static LINES: Mutex<Vec<(ThreadId, log::Level, String)>> = Mutex::new(Vec::new());

    struct Capture;

    impl log::Log for Capture {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }

        fn log(&self, record: &log::Record) {
            let text = record.args().to_string();
            if text.starts_with("[tls]") {
                let thread = std::thread::current().id();
                LINES.lock().unwrap().push((thread, record.level(), text));
            }
        }

        fn flush(&self) {}
    }

    fn install() {
        static INSTALL: Once = Once::new();
        INSTALL.call_once(|| {
            static CAPTURE: Capture = Capture;
            log::set_logger(&CAPTURE).expect("no other logger in these tests");
            log::set_max_level(log::LevelFilter::Trace);
        });
    }

    /// The `[tls]` records this thread wrote whose text holds `needle`.
    fn this_threads(needle: &str) -> Vec<(log::Level, String)> {
        let thread = std::thread::current().id();
        LINES
            .lock()
            .unwrap()
            .iter()
            .filter(|(t, _, text)| *t == thread && text.contains(needle))
            .map(|(_, level, text)| (*level, text.clone()))
            .collect()
    }

    fn server_ca() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ca_cert.pem")
    }

    /// A native client checks the server once a connection, so its
    /// root counts are `debug` lines, as they were before BT-P4 moved the
    /// proxy's to `trace`; the proxy builds a frame for every session, and
    /// its own tagged `debug` line names what it sends.
    #[cfg(feature = "native")]
    #[test]
    fn the_root_counts_are_debug_for_a_connection_and_trace_for_a_frame() {
        install();
        let policy = ServerTls::verifying(&[server_ca()]).unwrap();
        policy.check().unwrap();
        policy.policy_frame("localhost").unwrap();
        let levels: Vec<log::Level> = this_threads("[tls] --server-ca: 1 root certificates")
            .into_iter()
            .map(|(level, _)| level)
            .collect();
        assert_eq!(levels, vec![log::Level::Debug, log::Level::Trace]);
    }

    /// With both variables set and one source unreadable, the other's roots
    /// are used and the failure is still said, at `debug` (PX-39).
    #[test]
    fn a_failed_source_beside_one_with_roots_is_said() {
        install();
        let missing = std::env::temp_dir().join("remo-tls-px39-no-such-bundle.pem");
        let roots = roots_from(vec![
            RootSource::File(missing),
            RootSource::File(server_ca()),
        ])
        .unwrap();
        assert_eq!(roots.len(), 1);
        let lines = this_threads("[tls] system roots: one source skipped");
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(lines[0].0, log::Level::Debug);
        assert!(
            lines[0].1.contains("remo-tls-px39-no-such-bundle.pem"),
            "{lines:?}"
        );
    }

    /// A missing system bundle is said at `warn` once each time it is lost,
    /// which in the proxy is first its start-up check, and at `debug` while
    /// it stays lost, so that a session does not repeat it untagged, nor a
    /// native client at each redirect; a bundle found again makes the next
    /// loss news. Over a flag of the test's own, since other tests here read
    /// bundles and lose them on their threads at the same time.
    #[test]
    fn a_missing_system_bundle_is_a_warning_once_each_time_it_is_lost() {
        install();
        let server_ca = load_pem_certificates(&server_ca()).unwrap();
        let said = AtomicBool::new(false);
        let missing = || Err("no bundle".to_string());
        let found = || Ok(server_ca.clone());
        for system in [missing(), missing(), found(), missing()] {
            root_store_saying(&server_ca, system, log::Level::Debug, &said).unwrap();
        }
        let levels: Vec<log::Level> = this_threads("[tls] no system root certificates")
            .into_iter()
            .map(|(level, _)| level)
            .collect();
        assert_eq!(
            levels,
            vec![log::Level::Warn, log::Level::Debug, log::Level::Warn]
        );
    }

    #[test]
    fn duplicate_anchors_are_dropped_and_said_once_and_none_is_said_for_none() {
        // The same root through --server-ca twice: one anchor kept, the
        // drop counted in one line at the counts' level; with no duplicate
        // the line is not written at all.
        install();
        let server_ca = load_pem_certificates(&server_ca()).unwrap();
        let said = AtomicBool::new(false);
        let missing = || Err("no bundle".to_string());
        let mut twice = server_ca.clone();
        twice.extend(server_ca.iter().cloned());
        let store = root_store_saying(&twice, missing(), log::Level::Debug, &said).unwrap();
        assert_eq!(store.roots.len(), 1);
        let lines = this_threads("duplicate anchors dropped");
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(
            lines[0],
            (
                log::Level::Debug,
                "[tls] roots: 1 duplicate anchors dropped".to_string()
            )
        );
        root_store_saying(&server_ca, missing(), log::Level::Debug, &said).unwrap();
        assert_eq!(
            this_threads("duplicate anchors dropped").len(),
            1,
            "nothing to say for none"
        );
    }

    #[test]
    fn verifies_says_whether_the_certificate_is_checked_at_all() {
        assert!(!ServerTls::insecure().verifies());
        assert!(ServerTls::default().verifies());
        assert!(ServerTls::verifying(&[server_ca()]).unwrap().verifies());
        assert!(ServerTls::pinning(&[
            "sha256//AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".to_string()
        ])
        .unwrap()
        .verifies());
    }

    #[test]
    fn a_handshake_error_keeps_its_source_and_the_others_have_none() {
        use std::error::Error;
        let handshake = crate::ConnectError::Handshake(std::io::Error::other("the peer hung up"));
        assert_eq!(
            handshake.source().map(|e| e.to_string()).as_deref(),
            Some("the peer hung up")
        );
        assert!(crate::ConnectError::Config("x".into()).source().is_none());
        assert!(crate::ConnectError::Name("x".into()).source().is_none());
    }
}
