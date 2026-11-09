//! The three verifiers and the one rustls client configuration either client
//! is built from. Compiled only with a client feature (`native` or `web`),
//! since only a client installs a verifier: the base alone holds the policy,
//! the roots and the error types, with nothing here to go unused.
//!
//! Each verifier takes the signature algorithms of the provider the client
//! runs on, rather than naming one: the native client's is aws-lc-rs and the
//! browser's is ring, and the check of the certificate is the same on both.
//!
//! A refusal of the certificate tells the server why with the alert RFC 8446
//! section 6.2 and RFC 5246 section 7.2.2 name for the reason, and tells the
//! person in this crate's words ([`Refusal`]).

use crate::frame::FramePolicy;
use crate::pin_of;
use remo_spki as spki;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{alg_id, AlgorithmIdentifier, CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, OtherError, RootCertStore};
use rustls::{DigitallySignedStruct, SignatureScheme};
use std::io;
use std::ops::RangeInclusive;
use std::sync::{Arc, OnceLock};

/// What a client checks the server against, as one of the three policies
/// resolves it: `native` reads the system roots plus `--server-ca`, and the
/// browser reads the anchors the proxy's frame carries. Both come through
/// [`FramePolicy`], so the check is the policy by another name.
pub(crate) enum Check {
    Insecure,
    Pins(Vec<spki::Pin>),
    Roots(RootCertStore),
}

impl From<FramePolicy> for Check {
    fn from(policy: FramePolicy) -> Self {
        match policy {
            FramePolicy::Insecure => Check::Insecure,
            FramePolicy::Pins(pins) => Check::Pins(pins),
            FramePolicy::Roots(anchors) => Check::Roots(RootCertStore { roots: anchors }),
        }
    }
}

/// A verifier's refusal of the server's certificate, kept in the verifier's
/// own words for the one connection whose configuration installed it, which
/// reports it in place of what rustls says (PROTO-015).
///
/// rustls 0.23 chooses the alert it sends from the error the verifier
/// returns (`send_cert_verify_error_alert` in its `common_state.rs`): for an
/// `Error::InvalidCertificate`, the description its `CertificateError` maps
/// to, as for its own webpki refusals (unknown_ca for `UnknownIssuer`,
/// bad_certificate for a name or an encoding, certificate_expired, and so
/// on); for anything else, `Error::General` included, handshake_failure,
/// which says the two sides could not "negotiate an acceptable set of
/// security parameters" (RFC 8446 section 6.2) and is no certificate's
/// reason. The words a refusal is read by (the pin to give, and the flag
/// the page tells a refused certificate by) rode in an `Error::General`, so
/// every refusal was sent as handshake_failure. No one error can carry both:
/// the one `CertificateError` with text of its own, `Other`, always maps to
/// certificate_unknown, and the pin hint wraps webpki's own error, whose
/// alert `Other` would lose.
///
/// So a verifier hands rustls the reason, which picks the alert, and keeps
/// here the `Error::General` it used to return, which the connection
/// reports ([`Refusal::reported`]). The person reads what they always read,
/// word for word, `unexpected error: ` and all, since it is rustls's Display
/// of the same error; only the alert on the wire changed.
#[derive(Clone, Debug, Default)]
pub(crate) struct Refusal(Arc<OnceLock<rustls::Error>>);

impl Refusal {
    /// Keeps `words` as what the connection reports, and returns `reason`
    /// for the verifier to give rustls, which sends the alert `reason` maps
    /// to and ends the handshake.
    fn refuse(&self, reason: rustls::Error, words: String) -> rustls::Error {
        // rustls asks the verifier once a handshake, and a refusal ends the
        // handshake, so there is never a second refusal to keep.
        let _ = self.0.set(rustls::Error::General(words));
        reason
    }

    /// What the connection reports for a handshake that failed with `err`:
    /// the refusal in the verifier's words, when the verifier refused and
    /// `err` is rustls's error, which after a refusal can only be the
    /// refusal (rustls keeps a connection's first error as its state and
    /// gives it back on every later call); `err` itself otherwise, such as
    /// a socket's error.
    pub(crate) fn reported(&self, err: io::Error) -> io::Error {
        let from_rustls = err
            .get_ref()
            .is_some_and(|inner| inner.is::<rustls::Error>());
        match self.0.get() {
            Some(words) if from_rustls => io::Error::new(err.kind(), words.clone()),
            _ => err,
        }
    }
}

/// A verifier that accepts every certificate, installed only for
/// [`ServerTls::insecure`](crate::ServerTls::insecure), and still checks that
/// the server holds the key of the one it presents.
///
/// What it gives up is not theoretical: the connection then reaches whatever
/// answered on the target's address, and the client sends it the domain, the
/// user name and the NTLMv2 response before anything else. SEC-02 keeps such
/// a peer from completing the login -- core checks the CredSSP public-key
/// proof in constant time, and a terminating man-in-the-middle cannot produce
/// it -- but the response is out by then, to be cracked offline at leisure.
///
/// That much holds only because the two signature checks below are rustls's
/// own, against the certificate's key, as [`PinVerifier`]'s are. CredSSP binds
/// to the key in the certificate the client was shown (MS-CSSP 3.1.5), so a
/// verifier that took any signature would let a man-in-the-middle show the
/// real server's certificate, finish the handshake with a key of its own, and
/// relay the login to the real server untouched (TLS-01).
#[derive(Debug)]
struct NoCertVerifier {
    algorithms: WebPkiSupportedAlgorithms,
}

impl NoCertVerifier {
    fn new(algorithms: WebPkiSupportedAlgorithms) -> Self {
        Self { algorithms }
    }
}

impl ServerCertVerifier for NoCertVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// The verifier for `--server-pin`: the server is authenticated when the key
/// its certificate carries is one of the pins, and refused otherwise.
///
/// DANE-EE semantics, RFC 7671 section 5.1, as
/// `docs/design/2026-09-23-server-pinning.md` decides: the name is not checked
/// ("MUST be considered authenticated even if none of the names in the
/// certificate match"), neither are the dates ("the expiration date of the
/// server certificate MUST be ignored", which [`pinned_past_not_after`]
/// reports for each client to log in its own words), nor the chain, and
/// nothing falls back to the CA path. What the key match does not show, that
/// the server holds the private key, the handshake does: the two signature
/// checks below are rustls's own, against the certificate's key.
#[derive(Debug)]
struct PinVerifier {
    pins: Vec<spki::Pin>,
    algorithms: WebPkiSupportedAlgorithms,
    refusal: Refusal,
}

impl PinVerifier {
    fn new(pins: Vec<spki::Pin>, algorithms: WebPkiSupportedAlgorithms, refusal: Refusal) -> Self {
        Self {
            pins,
            algorithms,
            refusal,
        }
    }
}

impl ServerCertVerifier for PinVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        // The walker could not reach the key, so the bytes are not the
        // certificate they claim to be: bad_certificate, "a certificate was
        // corrupt" (RFC 8446 section 6.2), which rustls sends for
        // `BadEncoding`, as it does when webpki cannot parse one.
        let Some(pin) = pin_of(end_entity) else {
            return Err(self.refusal.refuse(
                CertificateError::BadEncoding.into(),
                "the server's certificate holds no public key this client can read".to_string(),
            ));
        };
        if !self.pins.contains(&pin) {
            let words = format!("the server's key is {pin}, which no --server-pin names");
            // certificate_unknown, "some other (unspecified) issue arose in
            // processing the certificate, rendering it unacceptable" (RFC
            // 8446 section 6.2), which rustls sends for `Other`. A pin checks
            // the key alone, never the chain, the dates or the name, so the
            // alerts that say a valid certificate was received (unknown_ca,
            // access_denied) would claim what was not checked, and nothing
            // here was corrupt (bad_certificate).
            let reason = CertificateError::Other(OtherError(Arc::new(rustls::Error::General(
                words.clone(),
            ))));
            return Err(self.refusal.refuse(reason.into(), words));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// The ordinary CA check, unchanged, with the server's pin added to what a
/// refusal says when a pin could take the server ([`a_pin_could_take`]): a
/// self-signed server such as gnome-remote-desktop always ends here, and the
/// key it presented is what `--server-pin` wants. The message tells the user
/// to check the key before trusting it; printing it trusts nothing. A
/// certificate a pin could not take either is refused in webpki's words
/// alone, since naming a pin there sent the person to a second refusal with
/// no hint at all (R1-71 and Q1-08, `docs/audit/2026-11-06-release-review/`).
///
/// rustls is handed webpki's own error, so the server is sent the alert
/// rustls's verifier sends for it (unknown_ca for an unknown issuer,
/// certificate_unknown for grd's CA:TRUE certificate, which webpki refuses
/// as `CaUsedAsEndEntity`), and the words with the pin go to the person
/// through [`Refusal`].
#[derive(Debug)]
struct PinHintVerifier {
    webpki: Arc<rustls::client::WebPkiServerVerifier>,
    /// The provider's algorithms, which a pin's signature check would use.
    algorithms: WebPkiSupportedAlgorithms,
    refusal: Refusal,
}

impl ServerCertVerifier for PinHintVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        self.webpki
            .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
            .map_err(|e| match pin_of(end_entity) {
                Some(pin) if a_pin_could_take(end_entity, &self.algorithms) => {
                    let words = format!(
                        "{e}; the server's key is {pin}, and if you \
                         have checked that it is your server's, --server-pin {pin} trusts it"
                    );
                    self.refusal.refuse(e, words)
                }
                _ => e,
            })
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.webpki.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.webpki.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.webpki.supported_verify_schemes()
    }
}

/// Whether `--server-pin` could take the server whose certificate is
/// `end_entity`, for the CA check's refusal to name its pin.
///
/// A pin skips the chain, the name and the dates (RFC 7671 section 5.1),
/// but [`PinVerifier`] still checks the handshake signature against the
/// certificate's key, and rustls's check parses the certificate as webpki
/// parses a server's before it takes one of the provider's algorithms for
/// the key. So no pin takes a certificate that parse
/// refuses: webpki takes X.509 version 3 alone, and refuses a critical
/// extension it does not know (RFC 5280 section 4.2). Nor one whose key is
/// of a kind the provider has no algorithm for, as ring, the browser's, has
/// none for ECDSA P-521 or ML-DSA, nor an EC key in compressed form, which
/// ring cannot read ([`an_ec_point_both_take`]), nor an RSA key of a size or with a
/// public exponent no RSA algorithm takes ([`RSA_MODULUS_BITS`],
/// [`an_rsa_exponent_both_take`]).
fn a_pin_could_take(
    end_entity: &CertificateDer<'_>,
    algorithms: &WebPkiSupportedAlgorithms,
) -> bool {
    // The parse rustls's signature checks make, which it exports under
    // `server`.
    rustls::server::ParsedCertificate::try_from(end_entity).is_ok()
        && key_has_an_algorithm(end_entity, algorithms)
}

/// The sizes of modulus the RSA algorithms of both providers take: rustls
/// 0.23 checks every RSA signature scheme with webpki's
/// `RSA_PKCS1_2048_8192_*` or `RSA_PSS_2048_8192_*_LEGACY_KEY` alone, on
/// ring and aws-lc-rs alike, so a key outside them is refused at the
/// handshake signature under every policy. aws-lc-rs counts the modulus's
/// bits (its `verify_rsa_signature`), and ring rounds them up to whole
/// octets before it compares them with 2048 (its
/// `PublicModulus::from_be_bytes`), so in the browser a key of 2041 to 2047
/// bits, which ring would take, gets no pin named either: the side of the
/// rule a person can afford to be on.
const RSA_MODULUS_BITS: RangeInclusive<usize> = 2048..=8192;

/// The public exponents both providers check an RSA signature with: odd,
/// and 3 to 2^33 - 1 (ring's `PublicExponent::from_be_bytes` under the
/// minimum of 3 its verification passes; AWS-LC's
/// `is_public_component_of_rsa_key_good`, which refuses an even exponent,
/// one of fewer than two bits and one of more than 33). Another is refused
/// at the handshake signature under every policy, as a modulus outside
/// [`RSA_MODULUS_BITS`] is.
fn an_rsa_exponent_both_take(exponent: u64) -> bool {
    exponent % 2 == 1 && (3..(1 << 33)).contains(&exponent)
}

/// Whether an EC key of the curve `kind` names is in the form both
/// providers read: uncompressed, a first octet of 4 and both coordinates in
/// the curve's field size (SEC 1 2.3.3; RFC 5480 section 2.2 lets a
/// certificate carry the compressed form too). ring reads that form alone
/// (its `ec::suite_b::public_key`, "The encoding must be 4"), aws-lc-rs the
/// compressed one as well, so natively a compressed key gets no pin named
/// either: the side [`RSA_MODULUS_BITS`] is on. A kind that is no EC curve
/// is not this rule's.
fn an_ec_point_both_take(kind: &AlgorithmIdentifier, key: &[u8]) -> bool {
    let field = if *kind == alg_id::ECDSA_P256 {
        32
    } else if *kind == alg_id::ECDSA_P384 {
        48
    } else if *kind == alg_id::ECDSA_P521 {
        66
    } else {
        return true;
    };
    key.first() == Some(&4) && key.len() == 1 + 2 * field
}

/// Whether one of the algorithms the provider checks a handshake signature
/// with is for the kind of key `cert` carries, an EC key's in uncompressed
/// form ([`an_ec_point_both_take`]), and for an RSA key whether
/// its modulus is of a size and its exponent of a value the algorithm takes. webpki takes an algorithm
/// for a key when its public-key AlgorithmIdentifier is the key's, byte for
/// byte, so the certificate's SubjectPublicKeyInfo is compared with the key
/// rebuilt under each algorithm's identifier, rather than walked a second
/// time here, and the modulus and exponent are read by `remo-spki`, the one
/// walker, too.
fn key_has_an_algorithm(cert: &[u8], algorithms: &WebPkiSupportedAlgorithms) -> bool {
    let (Some(spki), Some(key)) = (
        spki::subject_public_key_info(cert),
        spki::subject_public_key(cert),
    ) else {
        return false;
    };
    algorithms
        .mapping
        .iter()
        .flat_map(|(_, candidates)| candidates.iter())
        .any(|algorithm| {
            let kind = algorithm.public_key_alg_id();
            rustls::sign::public_key_to_spki(&kind, &key).as_ref() == spki
                && an_ec_point_both_take(&kind, &key)
                && (kind != alg_id::RSA_ENCRYPTION
                    || (spki::rsa_modulus_bits(&key)
                        .is_some_and(|bits| RSA_MODULUS_BITS.contains(&bits))
                        && spki::rsa_public_exponent(&key).is_some_and(an_rsa_exponent_both_take)))
        })
}

/// One rustls configuration for either client: TLS 1.3 and 1.2, the provider's
/// suites and groups, and the verifier the check asks for. Built per
/// connection rather than once, so a failure ends that connection and not the
/// process, and so the [`Refusal`] returned with it, which the connection
/// reports its handshake's failure through, is that connection's alone.
///
/// # Errors
///
/// A message when the provider has no protocol versions in common with the
/// two, or when the webpki verifier cannot be built over the roots given.
pub(crate) fn client_config(
    check: Check,
    provider: Arc<CryptoProvider>,
) -> Result<(ClientConfig, Refusal), String> {
    let algorithms = provider.signature_verification_algorithms;
    let builder = ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?;
    let refusal = Refusal::default();
    let verifier: Arc<dyn ServerCertVerifier> = match check {
        Check::Insecure => Arc::new(NoCertVerifier::new(algorithms)),
        Check::Pins(pins) => Arc::new(PinVerifier::new(pins, algorithms, refusal.clone())),
        Check::Roots(store) => {
            let webpki = rustls::client::WebPkiServerVerifier::builder_with_provider(
                Arc::new(store),
                provider,
            )
            .build()
            .map_err(|e| e.to_string())?;
            Arc::new(PinHintVerifier {
                webpki,
                algorithms,
                refusal: refusal.clone(),
            })
        }
    };
    let config = builder
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok((config, refusal))
}

/// The pin of a pinned server whose certificate has expired, for the warning
/// both clients log: a pin trusts the key past the dates on purpose.
///
/// `cert` is the leaf the handshake accepted, so with pins given its key is
/// one of them (`PinVerifier` took it); `None` for a certificate still within
/// its dates, or where there are no pins, since a certificate accepted any
/// other way is never past them: the CA check refuses an expired one, and
/// `--insecure-server-tls` has its own warning. Read after the handshake
/// rather than in the verifier, which could only log it, with nothing to say
/// which connection it was about.
pub(crate) fn pinned_past_not_after(pins: &[spki::Pin], cert: &[u8]) -> Option<spki::Pin> {
    pinned_past_not_after_at(pins, cert, UnixTime::now().as_secs())
}

/// [`pinned_past_not_after`] at `now`, in seconds since the epoch: a
/// certificate is past its notAfter from the second after it. The clock
/// read apart, so the boundary has a test that does not race it (a mutant
/// turning `<` into `<=` lived until 2026-10-30).
fn pinned_past_not_after_at(pins: &[spki::Pin], cert: &[u8], now: u64) -> Option<spki::Pin> {
    if pins.is_empty() {
        return None;
    }
    let expired = spki::not_after(cert).is_some_and(|t| t < now);
    if !expired {
        return None;
    }
    pin_of(cert)
}

// The verifier needs a provider's algorithms, and rule 6 of
// tests/one_provider.rs lets only native.rs name one, so the test takes
// aws-lc-rs's through `crate::native::provider()` and runs only where that
// exists.
#[cfg(all(test, feature = "native"))]
mod tests {
    use super::PinVerifier;
    use rustls::pki_types::CertificateDer;
    use std::time::Duration;

    /// A byte-identical copy of `remo-live/tests/fixtures/server_cert.der`:
    /// a self-signed RSA-2048 certificate for CN=remo-test.
    const CERT_DER: &[u8] = include_bytes!("../tests/fixtures/server_cert.der");
    /// Its pin as the openssl CLI computes it (`lib.rs`'s tests check that).
    const CERT_PIN: &str = "sha256//OCb11GIc+1SIVxVV04cFH91Q/8kaIfkukj+HOF00j0I=";

    /// RFC 7671 section 5.1: "the expiration date of the server certificate
    /// MUST be ignored". Checked on the verifier directly, at a time a
    /// century past the fixture's notAfter.
    #[test]
    fn a_pinned_key_is_trusted_past_its_certificates_dates() {
        let verifier = PinVerifier::new(
            vec![CERT_PIN.parse().unwrap()],
            crate::native::provider().signature_verification_algorithms,
            super::Refusal::default(),
        );
        let long_after = rustls::pki_types::UnixTime::since_unix_epoch(Duration::from_secs(
            200 * 365 * 24 * 3600,
        ));
        let name = rustls::pki_types::ServerName::try_from("127.0.0.1").unwrap();
        let cert = CertificateDer::from(CERT_DER.to_vec());
        assert!(
            rustls::client::danger::ServerCertVerifier::verify_server_cert(
                &verifier,
                &cert,
                &[],
                &name,
                &[],
                long_after,
            )
            .is_ok()
        );
    }
}

// Which certificates the CA check's refusal names a pin for, by the
// algorithms each client's provider checks a signature with: the browser's
// through `crate::web::provider()` and the native client's through
// `crate::native::provider()`, the one place rule 6 of
// tests/one_provider.rs lets each be named.
#[cfg(all(test, feature = "native", feature = "web"))]
mod pin_hint {
    use super::{a_pin_could_take, an_ec_point_both_take, an_rsa_exponent_both_take};
    use rustls::pki_types::alg_id;
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::CertificateDer;
    use std::path::Path;

    /// A certificate fixture, from a `.der` file or the one block of a
    /// `.pem` file.
    fn fixture(name: &str) -> CertificateDer<'static> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        if name.ends_with(".pem") {
            CertificateDer::from_pem_file(&path).expect("a PEM certificate fixture")
        } else {
            CertificateDer::from(std::fs::read(&path).expect("a DER certificate fixture"))
        }
    }

    /// An EC key is taken in uncompressed form alone, its two coordinates
    /// each the curve's field size, and the rule leaves other kinds alone.
    #[test]
    fn an_ec_point_is_taken_uncompressed_and_whole() {
        let point = |first: u8, len: usize| {
            let mut key = vec![0x5A; len];
            key[0] = first;
            key
        };
        for (kind, key, taken, case) in [
            (alg_id::ECDSA_P256, point(4, 65), true, "P-256 uncompressed"),
            (
                alg_id::ECDSA_P256,
                point(2, 33),
                false,
                "P-256 compressed, even y",
            ),
            (
                alg_id::ECDSA_P256,
                point(3, 33),
                false,
                "P-256 compressed, odd y",
            ),
            (
                alg_id::ECDSA_P256,
                point(4, 64),
                false,
                "P-256 an octet short",
            ),
            (
                alg_id::ECDSA_P256,
                point(4, 66),
                false,
                "P-256 an octet over",
            ),
            (
                alg_id::ECDSA_P256,
                point(4, 97),
                false,
                "P-384's length on P-256",
            ),
            (alg_id::ECDSA_P256, Vec::new(), false, "P-256 no point"),
            (alg_id::ECDSA_P384, point(4, 97), true, "P-384 uncompressed"),
            (alg_id::ECDSA_P384, point(3, 49), false, "P-384 compressed"),
            (
                alg_id::ECDSA_P521,
                point(4, 133),
                true,
                "P-521 uncompressed",
            ),
            (alg_id::ECDSA_P521, point(2, 67), false, "P-521 compressed"),
            (alg_id::RSA_ENCRYPTION, point(0x30, 270), true, "an RSA key"),
            (alg_id::ED25519, point(2, 32), true, "an Ed25519 key"),
        ] {
            assert_eq!(an_ec_point_both_take(&kind, &key), taken, "{case}");
        }
    }

    /// Both providers take an odd exponent of 3 to 2^33 - 1 alone, each
    /// end held by its neighbours.
    #[test]
    fn an_rsa_exponent_is_taken_odd_from_3_to_2_33_less_1() {
        for (exponent, taken) in [
            (0, false),
            (1, false),
            (2, false),
            (3, true),
            (4, false),
            (65_536, false),
            (65_537, true),
            ((1 << 33) - 2, false),
            ((1 << 33) - 1, true),
            (1 << 33, false),
            ((1 << 33) + 1, false),
            (u64::MAX, false),
        ] {
            assert_eq!(an_rsa_exponent_both_take(exponent), taken, "{exponent}");
        }
    }

    /// `p521_cert.pem` is a self-signed ECDSA P-521 certificate,
    /// `p256_compressed_cert.pem` an ECDSA P-256 one whose key is in
    /// compressed form, kept as `p256_compressed_key_pkcs8.der` for
    /// `tests/refusals.rs`'s server to sign with,
    /// `rsa<bits>_cert.pem` self-signed with an RSA key of 1024, 2047, 8192
    /// and 8200 bits, `rsa8193_cert.pem` with one of 8193, and
    /// `rsa_big_exponent_cert.pem` with an RSA-2048 key whose exponent is
    /// 2^33 + 1, their keys not kept, made with OpenSSL 3.4 or later:
    ///
    /// ```text
    /// openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-521 -out p521_key.pem
    /// openssl req -x509 -new -key p521_key.pem -config /dev/null -subj /CN=localhost -sha512 \
    ///     -addext basicConstraints=critical,CA:FALSE -addext subjectAltName=IP:127.0.0.1 \
    ///     -not_before 20190630000000Z -not_after 21190630000000Z -out p521_cert.pem
    /// openssl req -x509 -newkey rsa:<bits> -nodes -keyout /dev/null -config /dev/null \
    ///     -subj /CN=localhost -addext basicConstraints=critical,CA:FALSE \
    ///     -addext subjectAltName=IP:127.0.0.1 \
    ///     -not_before 20190630000000Z -not_after 21190630000000Z -out rsa<bits>_cert.pem
    /// openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 \
    ///     | openssl ec -conv_form compressed -out p256_compressed_key.pem
    /// openssl pkcs8 -topk8 -nocrypt -in p256_compressed_key.pem -outform DER \
    ///     -out p256_compressed_key_pkcs8.der
    /// openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:8193 \
    ///     -pkeyopt rsa_keygen_primes:3 -out rsa8193_key.pem
    /// openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 \
    ///     -pkeyopt rsa_keygen_pubexp:8589934593 -out rsa_big_exponent_key.pem
    /// ```
    ///
    /// The last three keys are signed as the P-521 one is, without
    /// `-sha512`.
    /// OpenSSL 4.0 makes an 8192-bit key when asked for 8193 bits with two
    /// primes, hence three for that one.
    ///
    /// The others are `tests/refusals.rs`'s and `tests/chain.rs`'s.
    #[test]
    fn a_pin_is_named_only_for_a_certificate_a_pin_could_take() {
        let native = crate::native::provider().signature_verification_algorithms;
        let web = crate::web::provider().signature_verification_algorithms;
        // The fixture, then whether a pin could take it natively and in the
        // browser.
        for (name, natively, in_the_browser) in [
            // RSA-2048 and CA:TRUE, as grd's is: the refusal grd's users meet.
            ("grd_shaped_cert.pem", true, true),
            ("server_leaf_cert.der", true, true),
            // An ECDSA P-256 key.
            ("chain_intermediate_cert.pem", true, true),
            // ring, the browser's provider, has no algorithm for P-521.
            ("p521_cert.pem", true, false),
            // ring reads an EC key in uncompressed form alone, so no pin is
            // named for a compressed one, which aws-lc-rs would take: the
            // side the RSA sizes only ring takes are on too.
            ("p256_compressed_cert.pem", false, false),
            // Both providers' RSA algorithms take a modulus of 2048 to 8192
            // bits alone, aws-lc-rs counting every bit, so each bound is held
            // by a key one bit past it.
            ("rsa1024_cert.pem", false, false),
            ("rsa2047_cert.pem", false, false),
            ("rsa8192_cert.pem", true, true),
            ("rsa8193_cert.pem", false, false),
            ("rsa8200_cert.pem", false, false),
            // Nor an exponent of 2^33 + 1: both take an odd one of 3 to
            // 2^33 - 1 alone.
            ("rsa_big_exponent_cert.pem", false, false),
            // webpki parses a server's certificate as version 3 alone, and
            // refuses a critical extension it does not know.
            ("v1_cert.pem", false, false),
            ("critical_extension_cert.pem", false, false),
            // No certificate at all.
            ("not_x509_cert.pem", false, false),
        ] {
            let cert = fixture(name);
            assert_eq!(
                a_pin_could_take(&cert, &native),
                natively,
                "{name}, natively"
            );
            assert_eq!(
                a_pin_could_take(&cert, &web),
                in_the_browser,
                "{name}, in the browser"
            );
        }
    }
}

// What a connection reports once its verifier has refused: the verifier's
// words for rustls's error, and nothing else replaced.
#[cfg(test)]
mod refusal {
    use super::Refusal;
    use rustls::CertificateError;
    use std::io;

    /// rustls's error as both clients see it: tokio-rustls and `pump::feed`
    /// wrap it alike.
    fn from_rustls(e: rustls::Error) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, e)
    }

    #[test]
    fn a_refusal_is_reported_in_the_verifiers_words_and_nothing_else_is() {
        let refusal = Refusal::default();
        let unrefused = refusal.reported(from_rustls(rustls::Error::DecryptError));
        assert_eq!(unrefused.to_string(), "cannot decrypt peer's message");

        // rustls is handed the reason, which it picks the alert by.
        let handed = refusal.refuse(
            CertificateError::UnknownIssuer.into(),
            "the words".to_string(),
        );
        assert_eq!(
            handed,
            rustls::Error::InvalidCertificate(CertificateError::UnknownIssuer)
        );

        // The connection reports the `Error::General` the verifier used to
        // return, so the text and the error inside are what they were.
        let reported = refusal.reported(from_rustls(handed));
        assert_eq!(reported.kind(), io::ErrorKind::InvalidData);
        assert_eq!(reported.to_string(), "unexpected error: the words");
        assert_eq!(
            reported
                .get_ref()
                .and_then(|e| e.downcast_ref::<rustls::Error>()),
            Some(&rustls::Error::General("the words".to_string()))
        );

        // A socket's error is its own, after a refusal too.
        let eof = refusal.reported(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the server closed the pipe during the handshake",
        ));
        assert_eq!(eof.kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(
            eof.to_string(),
            "the server closed the pipe during the handshake"
        );

        // There is one refusal a handshake, and its words stay.
        refusal.refuse(CertificateError::BadEncoding.into(), "others".to_string());
        assert_eq!(
            refusal
                .reported(from_rustls(rustls::Error::DecryptError))
                .to_string(),
            "unexpected error: the words"
        );
    }
}

// The pin's expiry warning at its boundary: notAfter itself is within the
// dates, the second after it is past them (RFC 7671 section 5.1's warning
// is the frontend's, read off this).
#[cfg(test)]
mod past_not_after {
    use super::pinned_past_not_after_at;
    use crate::pin_of;

    fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
        let len = u8::try_from(body.len()).expect("the fixtures stay in the short form");
        assert!(len < 128);
        let mut out = vec![tag, len];
        out.extend_from_slice(body);
        out
    }

    /// A v3 certificate whose notAfter is the GeneralizedTime `not_after`.
    fn certificate(not_after: &str) -> Vec<u8> {
        let mut validity = tlv(0x18, b"20200101000000Z");
        validity.extend_from_slice(&tlv(0x18, not_after.as_bytes()));
        let mut spki = tlv(0x30, &tlv(0x06, &[0x2a, 0x86, 0x48]));
        spki.extend_from_slice(&tlv(0x03, &[0x00, 0x05, 0x06]));
        let mut tbs = tlv(0xa0, &tlv(0x02, &[0x02]));
        tbs.extend_from_slice(&tlv(0x02, &[0x01]));
        tbs.extend_from_slice(&tlv(0x30, &[]));
        tbs.extend_from_slice(&tlv(0x30, &[]));
        tbs.extend_from_slice(&tlv(0x30, &validity));
        tbs.extend_from_slice(&tlv(0x30, &[]));
        tbs.extend_from_slice(&tlv(0x30, &spki));
        tlv(0x30, &tlv(0x30, &tbs))
    }

    #[test]
    fn a_certificate_is_past_its_not_after_from_the_second_after_it() {
        // 2026-01-01T00:00:00Z: 56 years of 365 days and 14 leap days.
        let not_after = (56 * 365 + 14) * 86_400;
        let cert = certificate("20260101000000Z");
        let pin = pin_of(&cert).expect("a key to pin");
        let pins = [pin];
        assert_eq!(pinned_past_not_after_at(&pins, &cert, not_after - 1), None);
        assert_eq!(
            pinned_past_not_after_at(&pins, &cert, not_after),
            None,
            "its last second"
        );
        assert_eq!(
            pinned_past_not_after_at(&pins, &cert, not_after + 1),
            Some(pin)
        );
        assert_eq!(
            pinned_past_not_after_at(&[], &cert, not_after + 1),
            None,
            "no pin, no warning"
        );
    }
}
