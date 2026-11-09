//! The card's Details explains a refused server by this crate's words
//! (`explainFailure` in `static/input.mjs`,
//! docs/design/2026-10-19-connect-details.md): a refusal reworded here would
//! leave the page saying only the raw text, so the guard holds the two to
//! each other.

use remo_tls::ConnectError;

const PAGE: &str = include_str!("../../static/input.mjs");
const VERIFY: &str = include_str!("../src/verify.rs");

#[test]
fn a_failed_handshake_is_read_by_the_page_as_this_crate_writes_it() {
    let failed = ConnectError::Handshake(std::io::Error::other("x")).to_string();
    let prefix = failed.trim_end_matches('x').trim_end_matches(": ");
    assert_eq!(prefix, "TLS handshake failed");
    assert!(PAGE.contains(prefix), "explainFailure reads {prefix:?}");
}

#[test]
fn both_certificate_refusals_name_the_flag_the_page_reads_them_by() {
    // The pin check's refusal and the CA check's, which carries the pin to
    // trust the server by: the page tells both from any other handshake
    // failure by the flag they name.
    assert!(
        VERIFY.contains("which no --server-pin names"),
        "the pin check's refusal"
    );
    assert!(
        VERIFY.contains("--server-pin {pin} trusts it"),
        "the CA check's refusal"
    );
    assert!(
        PAGE.contains("'--server-pin'"),
        "explainFailure reads --server-pin"
    );
}

/// A server whose handshake signature does not check out with its
/// certificate's key, or whose RSA key no client here checks a signature
/// with (Q1-08 of docs/audit/2026-11-06-release-review/), is refused in
/// rustls's own words, which this crate hands on as they are
/// (`impostors.rs`, `insecure.rs`, `refusals.rs`); the page reads them by
/// the error's name, so a rustls that spelt it otherwise would leave the
/// card saying only the raw text.
#[test]
fn a_bad_signature_is_read_by_the_page_as_rustls_writes_it() {
    let said =
        rustls::Error::InvalidCertificate(rustls::CertificateError::BadSignature).to_string();
    assert_eq!(said, "invalid peer certificate: BadSignature");
    let name = said.rsplit(": ").next().unwrap_or(&said);
    assert!(
        PAGE.contains(&format!("t.includes('{name}')")),
        "explainFailure reads {name:?}"
    );
}
