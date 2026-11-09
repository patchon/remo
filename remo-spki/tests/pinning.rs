//! Pinning a server's key (design: `docs/design/2026-09-23-server-pinning.md`):
//! the SubjectPublicKeyInfo a pin is taken over, the pin itself in its RFC 7469
//! spelling, and the notAfter a pinned certificate is warned about.
//!
//! Certificates are assembled here, as in `certificates.rs`, so the crate
//! keeps depending on nothing; the fingerprint of a real certificate is
//! checked against the openssl CLI in `remo-live`'s transport tests,
//! where the fixtures are.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use proptest::prelude::*;
use remo_spki::{not_after, subject_public_key_info, Pin};

fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    assert!(body.len() < 128, "the fixtures stay in the short form");
    let mut out = vec![tag, body.len() as u8];
    out.extend_from_slice(body);
    out
}

/// UTCTime (0x17) or GeneralizedTime (0x18) holding `text`.
fn time(tag: u8, text: &str) -> Vec<u8> {
    tlv(tag, text.as_bytes())
}

/// The SubjectPublicKeyInfo element the certificate carries, whole.
fn spki(key: &[u8]) -> Vec<u8> {
    let mut bit_string = vec![0x00];
    bit_string.extend_from_slice(key);
    let mut body = tlv(0x30, &tlv(0x06, &[0x2a, 0x86, 0x48])); // AlgorithmIdentifier
    body.extend_from_slice(&tlv(0x03, &bit_string));
    tlv(0x30, &body)
}

/// A v3 certificate with the given validity times and key.
fn certificate(not_before: &[u8], not_after: &[u8], key: &[u8]) -> Vec<u8> {
    let mut validity = not_before.to_vec();
    validity.extend_from_slice(not_after);
    let mut tbs = tlv(0xa0, &tlv(0x02, &[0x02])); // version v3
    tbs.extend_from_slice(&tlv(0x02, &[0x01])); // serialNumber
    tbs.extend_from_slice(&tlv(0x30, &[])); // signature
    tbs.extend_from_slice(&tlv(0x30, &[])); // issuer
    tbs.extend_from_slice(&tlv(0x30, &validity));
    tbs.extend_from_slice(&tlv(0x30, &[])); // subject
    tbs.extend_from_slice(&spki(key));
    tlv(0x30, &tlv(0x30, &tbs))
}

/// The validity grd's own certificate on testhost carries.
fn grd_validity() -> (Vec<u8>, Vec<u8>) {
    (time(0x17, "260919154110Z"), time(0x17, "360916154110Z"))
}

fn grd_like(key: &[u8]) -> Vec<u8> {
    let (nb, na) = grd_validity();
    certificate(&nb, &na, key)
}

// ---- subject_public_key_info ------------------------------------------------

#[test]
fn the_subject_public_key_info_comes_back_whole() {
    // RFC 7469 section 2.4 hashes "the DER-encoded ASN.1 representation of the
    // Subject Public Key Info", algorithm identifier included, not just the key.
    let key = [0x04, 0x11, 0x22, 0x33];
    assert_eq!(
        subject_public_key_info(&grd_like(&key)),
        Some(&spki(&key)[..])
    );
}

#[test]
fn every_truncation_has_no_subject_public_key_info() {
    let cert = grd_like(&[0x04, 0x11, 0x22, 0x33]);
    for n in 0..cert.len() {
        assert_eq!(subject_public_key_info(&cert[..n]), None, "{n} bytes");
    }
}

// ---- Pin --------------------------------------------------------------------

#[test]
fn a_pin_is_written_the_rfc_7469_way() {
    // base64 per RFC 4648 section 4, the encoding RFC 7469 section 2.4 uses,
    // behind curl's `sha256//` spelling of it. Checked against Python's
    // base64 module.
    let zeros = Pin::from_sha256([0; 32]);
    assert_eq!(
        zeros.to_string(),
        "sha256//AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
    );
    let ones = Pin::from_sha256([0xff; 32]);
    assert_eq!(
        ones.to_string(),
        concat!("sha256//", "//////////////////////////////////////////8=")
    );
}

#[test]
fn a_pin_reads_back_what_it_writes() {
    let bytes: [u8; 32] = std::array::from_fn(|i| i as u8);
    let text = "sha256//AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    assert_eq!(Pin::from_sha256(bytes).to_string(), text);
    assert_eq!(text.parse::<Pin>(), Ok(Pin::from_sha256(bytes)));
}

#[test]
fn anything_but_a_sha256_pin_is_refused() {
    let good = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    for bad in [
        String::new(),
        good.to_string(),                              // no algorithm
        format!("sha1//{good}"),                       // not SHA-256
        format!("SHA256//{good}"),                     // the prefix is exact
        format!("sha256//{}", &good[..43]),            // padding missing
        format!("sha256//{good}="),                    // too long
        format!("sha256//{}", good.replace('A', "*")), // outside the alphabet
        format!("sha256//{}", good.replace('=', "A")), // no padding
        "sha256//AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh9=".to_string(), // non-canonical last bits
    ] {
        assert!(bad.parse::<Pin>().is_err(), "{bad:?} was accepted");
    }
}

#[test]
fn a_certificates_pin_is_the_hash_of_its_subject_public_key_info() {
    let key = [0x04, 0x11, 0x22, 0x33];
    let cert = grd_like(&key);
    let mut hashed = Vec::new();
    let pin = Pin::of_certificate(&cert, |bytes| {
        hashed = bytes.to_vec();
        [7; 32]
    });
    assert_eq!(
        hashed,
        spki(&key),
        "the whole SPKI goes into the hash, nothing else"
    );
    assert_eq!(pin, Some(Pin::from_sha256([7; 32])));
    assert_eq!(Pin::of_certificate(&cert[..10], |_| [7; 32]), None);
}

// ---- not_after --------------------------------------------------------------

#[test]
fn not_after_reads_a_utc_time() {
    // grd's own certificate on testhost: Sep 16 15:41:10 2036 GMT. Epoch seconds
    // from Python's datetime.
    assert_eq!(not_after(&grd_like(&[0x04])), Some(2_105_192_470));
}

#[test]
fn a_utc_time_year_below_50_is_this_century() {
    // RFC 5280 section 4.1.2.5.1: YY >= 50 is 19YY, YY < 50 is 20YY.
    let nb = time(0x17, "260919154110Z");
    let cert = |na: &str| certificate(&nb, &time(0x17, na), &[0x04]);
    assert_eq!(not_after(&cert("991231235959Z")), Some(946_684_799));
    assert_eq!(not_after(&cert("491231235959Z")), Some(2_524_607_999));
    assert_eq!(not_after(&cert("000229120000Z")), Some(951_825_600));
}

#[test]
fn not_after_reads_a_generalized_time() {
    // RFC 5280 section 4.1.2.5.2: from 2050 on, a certificate uses
    // GeneralizedTime.
    let nb = time(0x17, "260919154110Z");
    let cert = certificate(&nb, &time(0x18, "20500101000000Z"), &[0x04]);
    assert_eq!(not_after(&cert), Some(2_524_608_000));
}

#[test]
fn a_time_rfc_5280_does_not_allow_is_none() {
    let nb = time(0x17, "260919154110Z");
    for (tag, text) in [
        (0x17, "3609161541Z"),       // seconds are required
        (0x17, "360916154110"),      // Z is required
        (0x17, "360916154110+0100"), // no offsets
        (0x17, "361316154110Z"),     // month 13
        (0x17, "360931154110Z"),     // 31 September
        (0x17, "360916244110Z"),     // hour 24
        (0x18, "20360916154110.5Z"), // no fractional seconds
        (0x04, "360916154110Z"),     // not a time at all
    ] {
        let cert = certificate(&nb, &time(tag, text), &[0x04]);
        assert_eq!(not_after(&cert), None, "{text:?}");
    }
}

// ---- the mutants that survived (docs/audit/2026-10-30-full-review/, 3H) ------
// Each test below is one cargo-mutants survivor of 2026-10-30 made to fail:
// a mutant that lives is a path no test reached.

/// A certificate like `certificate`'s, with the SubjectPublicKeyInfo's own
/// tag replaced, for the walk's check that the element after subject is a
/// SEQUENCE.
fn certificate_with_spki_tag(tag: u8, key: &[u8]) -> Vec<u8> {
    let (nb, na) = grd_validity();
    let mut validity = nb;
    validity.extend_from_slice(&na);
    let mut bit_string = vec![0x00];
    bit_string.extend_from_slice(key);
    let mut body = tlv(0x30, &tlv(0x06, &[0x2a, 0x86, 0x48]));
    body.extend_from_slice(&tlv(0x03, &bit_string));
    let mut tbs = tlv(0xa0, &tlv(0x02, &[0x02]));
    tbs.extend_from_slice(&tlv(0x02, &[0x01]));
    tbs.extend_from_slice(&tlv(0x30, &[]));
    tbs.extend_from_slice(&tlv(0x30, &[]));
    tbs.extend_from_slice(&tlv(0x30, &validity));
    tbs.extend_from_slice(&tlv(0x30, &[]));
    tbs.extend_from_slice(&tlv(tag, &body));
    tlv(0x30, &tlv(0x30, &tbs))
}

#[test]
fn a_not_before_in_the_high_tag_number_form_gives_no_not_after() {
    // The walk skips notBefore by its one-octet tag; a tag whose low five
    // bits are all set announces more octets (X.690 8.1.2.4), which the
    // walk does not read, so the certificate has no readable notAfter.
    let (_, na) = grd_validity();
    let cert = certificate(&tlv(0x1F, b"x"), &na, &[0x01]);
    assert_eq!(not_after(&cert), None);
    let cert = certificate(&tlv(0x3F, b"x"), &na, &[0x01]);
    assert_eq!(not_after(&cert), None);
}

#[test]
fn an_element_after_subject_that_is_no_sequence_is_no_key() {
    // Only a SEQUENCE there is the SubjectPublicKeyInfo; an OCTET STRING or
    // an INTEGER of the right shape must not be walked as one.
    for tag in [0x04, 0x02, 0x31] {
        let cert = certificate_with_spki_tag(tag, &[0x01, 0x02]);
        assert_eq!(subject_public_key_info(&cert), None, "tag {tag:#04x}");
        assert_eq!(remo_spki::subject_public_key(&cert), None, "tag {tag:#04x}");
    }
    assert!(subject_public_key_info(&certificate_with_spki_tag(0x30, &[0x01, 0x02])).is_some());
}

#[test]
fn a_pin_parse_error_says_what_a_pin_is() {
    let err = "sha256//nope".parse::<Pin>().expect_err("not a pin");
    let text = err.to_string();
    assert!(
        text.contains("sha256//") && text.contains("44 characters"),
        "{text}"
    );
}

#[test]
fn a_pins_debug_is_its_text_in_a_wrapper() {
    let pin = Pin::from_sha256([0x5a; 32]);
    assert_eq!(format!("{pin:?}"), format!("Pin({pin})"));
    assert!(format!("{pin:?}").starts_with("Pin(sha256//"));
}

#[test]
fn a_pin_whose_last_two_bits_are_set_is_refused() {
    // 43 base64 characters carry 258 bits; the two past the digest must be
    // zero (RFC 4648 3.5 says an encoder sets them so).
    let zero: String = format!("sha256//{}=", "A".repeat(43));
    assert_eq!(zero.parse::<Pin>(), Ok(Pin::from_sha256([0u8; 32])));
    let dirty: String = format!("sha256//{}B=", "A".repeat(42));
    assert_eq!(dirty.parse::<Pin>(), Err(remo_spki::PinParseError));
}

#[test]
fn every_field_of_a_time_is_held_to_its_range() {
    let (nb, _) = grd_validity();
    let read = |text: &str| not_after(&certificate(&nb, &time(0x18, text), &[0x01]));
    assert_eq!(read("19700101000000Z"), Some(0), "the epoch itself");
    assert_eq!(read("19691231235959Z"), None, "before 1970");
    assert_eq!(read("20260101240000Z"), None, "hour 24");
    assert_eq!(read("20260101006000Z"), None, "minute 60");
    assert_eq!(read("20260101000060Z"), None, "second 60");
    assert_eq!(read("20260100000000Z"), None, "day 0");
    assert_eq!(read("20260132000000Z"), None, "January 32nd");
    assert_eq!(read("20260229000000Z"), None, "February 29th of 2026");
    assert!(read("20280229000000Z").is_some(), "February 29th of 2028");
    assert_eq!(read("20261301000000Z"), None, "month 13");
}

proptest! {
    /// Untrusted bytes: what the server presented.
    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        let spki = subject_public_key_info(&bytes);
        let _ = not_after(&bytes);
        let _ = Pin::of_certificate(&bytes, |_| [0; 32]);
        // The key CredSSP binds lies inside the element the pin hashes
        // (PX-13, PX-25).
        if let Some(key) = remo_spki::subject_public_key(&bytes) {
            let spki = spki.expect("a key with no SubjectPublicKeyInfo");
            prop_assert!(
                key.is_empty() || spki.windows(key.len()).any(|w| w == key.as_slice()),
                "the key is not inside the SubjectPublicKeyInfo"
            );
        }
    }

    /// User input: what was typed after --server-pin.
    #[test]
    fn arbitrary_text_never_panics(text in ".{0,80}") {
        let _ = text.parse::<Pin>();
    }

    #[test]
    fn every_pin_round_trips(bytes in any::<[u8; 32]>()) {
        let pin = Pin::from_sha256(bytes);
        prop_assert_eq!(pin.to_string().parse::<Pin>(), Ok(pin));
    }
}
