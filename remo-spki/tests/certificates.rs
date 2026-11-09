//! `subject_public_key` over whole certificates, built in the test.
//!
//! The helper-level cases live next to the helpers in `src/lib.rs`; these
//! drive the one public function of the crate end to end. The certificates
//! are assembled here rather than read from a fixture so this crate keeps
//! depending on nothing and carries its own test data: a real certificate
//! from the remo-proxy fixtures, with the PKCS#1 key and the P-256 point
//! both checked against `openssl`, is walked by
//! `remo-core/tests/spki_walker.rs`.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use proptest::prelude::*;
use remo_spki::{subject_public_key, subject_public_key_info};

/// Tag and short-form length in front of `body`, which is what every element
/// built here is short enough for (RFC 5280 uses DER, so a length below 128
/// is one octet).
fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    assert!(body.len() < 128, "the fixtures stay in the short form");
    let mut out = vec![tag, body.len() as u8];
    out.extend_from_slice(body);
    out
}

/// The five fields the walker steps over between the version and the
/// subjectPublicKeyInfo: serialNumber, signature, issuer, validity, subject.
/// It reads neither their tags nor their contents, so one INTEGER stands in
/// for each.
fn skipped_fields() -> Vec<u8> {
    (0..5).flat_map(|_| tlv(0x02, &[0x01])).collect()
}

/// A certificate whose subjectPublicKey BIT STRING holds `key`, with the
/// optional `[0] EXPLICIT` version present or absent.
fn certificate(key: &[u8], with_version: bool) -> Vec<u8> {
    let mut bit_string = vec![0x00]; // unused bits
    bit_string.extend_from_slice(key);

    let mut spki = tlv(0x30, &[]); // AlgorithmIdentifier, never read
    spki.extend_from_slice(&tlv(0x03, &bit_string));

    let mut tbs = Vec::new();
    if with_version {
        tbs.extend_from_slice(&tlv(0xa0, &tlv(0x02, &[0x02]))); // v3
    }
    tbs.extend_from_slice(&skipped_fields());
    tbs.extend_from_slice(&tlv(0x30, &spki));

    tlv(0x30, &tlv(0x30, &tbs))
}

#[test]
fn the_bit_string_contents_come_back_without_the_unused_bits_octet() {
    let der = certificate(&[0xaa, 0xbb, 0xcc], true);
    assert_eq!(subject_public_key(&der), Some(vec![0xaa, 0xbb, 0xcc]));
}

#[test]
fn a_v1_certificate_has_no_version_element() {
    let der = certificate(&[0xaa, 0xbb, 0xcc], false);
    assert_eq!(subject_public_key(&der), Some(vec![0xaa, 0xbb, 0xcc]));
}

#[test]
fn what_follows_the_certificate_is_ignored() {
    let mut der = certificate(&[0xaa, 0xbb, 0xcc], true);
    der.extend_from_slice(&[0xff; 32]); // signatureAlgorithm, signatureValue
    assert_eq!(subject_public_key(&der), Some(vec![0xaa, 0xbb, 0xcc]));
}

#[test]
fn a_bit_string_of_zero_length_is_none() {
    // Not even the unused-bits octet is there, so this is not a BIT STRING
    // a key could be in. The filler keeps the buffer as long as the
    // enclosing SEQUENCEs still declare it to be, so the walk reaches the
    // BIT STRING rather than refusing the certificate for its length.
    let mut der = certificate(&[], true);
    let end = der.len();
    assert_eq!(der[end - 3..], [0x03, 0x01, 0x00], "the BIT STRING is last");
    der[end - 3..].copy_from_slice(&[0x03, 0x00, 0xff]);
    assert_eq!(subject_public_key(&der), None);
}

#[test]
fn a_bit_string_of_unused_bits_alone_yields_an_empty_key() {
    // One content octet, the unused-bits count, and nothing behind it. The
    // walker drops that octet and has nothing left, which leaves both call
    // sites with the empty key their `unwrap_or_default` already gives them
    // for a `None`.
    assert_eq!(
        subject_public_key(&certificate(&[], true)),
        Some(Vec::new())
    );
}

#[test]
fn every_truncation_is_none() {
    let der = certificate(&[0xaa, 0xbb, 0xcc], true);
    for cut in 0..der.len() {
        assert_eq!(subject_public_key(&der[..cut]), None, "cut {cut}");
    }
}

#[test]
fn a_key_past_the_declared_tbs_end_is_none() {
    // RFC 5280 section 4.1 puts subjectPublicKeyInfo inside tbsCertificate,
    // so a BIT STRING that ends past the declared end of the TBS is a
    // malformed certificate and not a key. This is one of the two cases the
    // two former copies of the walker answered differently (SEC-11).
    let mut der = certificate(&[0xaa, 0xbb, 0xcc], true);
    assert_eq!(der[2], 0x30, "byte 2 is the tbsCertificate tag");
    // Byte 3 is its short-form length; one octet less leaves the last byte
    // of the key past the declared end.
    der[3] -= 1;
    assert_eq!(subject_public_key(&der), None);
}

#[test]
fn a_certificate_shorter_than_it_declares_is_none() {
    // 19 bytes whose tbsCertificate claims 0x7f of them: the case both
    // copies indexed past the slice on before SEC-11 was filed.
    assert_eq!(
        subject_public_key(&[
            0x30, 0x11, 0x30, 0x7f, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01, 0x02,
            0x01, 0x01, 0x02, 0x01, 0x01
        ]),
        None
    );
}

#[test]
fn a_tbs_running_past_the_certificate_s_declared_end_is_none() {
    // PX-11 (inventory 2026-10-17): the Certificate's own length bounded
    // nothing, so `30 00 30 <len> <tbs>` was walked.
    let mut cert = certificate(&[0xAA], true);
    cert[1] = 0;
    assert_eq!(subject_public_key(&cert), None);
}

#[test]
fn a_key_outside_the_subject_public_key_info_is_none() {
    // PX-13 (inventory 2026-10-17): the algorithm and the BIT STRING were
    // bounded by the tbsCertificate's end, not the SPKI element's, so a key
    // after an SPKI declaring only its AlgorithmIdentifier came back: the
    // pin would hash one element and CredSSP bind bytes outside it.
    let mut tbs = skipped_fields();
    tbs.extend_from_slice(&tlv(0x30, &tlv(0x30, &[]))); // SPKI: the algorithm alone
    tbs.extend_from_slice(&tlv(0x03, &[0x00, 0xAA, 0xBB])); // a BIT STRING after it
    let cert = tlv(0x30, &tlv(0x30, &tbs));
    assert_eq!(subject_public_key(&cert), None);
    assert_eq!(
        remo_spki::subject_public_key_info(&cert),
        Some(&[0x30, 0x02, 0x30, 0x00][..])
    );
}

#[test]
fn a_high_tag_number_form_in_a_skipped_field_is_none() {
    // PX-53 (inventory 2026-10-17): `0x1F` in the low five bits says the tag
    // number follows in octets of its own (X.690 8.1.2.4), which reading the
    // next octet as the length would misread. X.509's TBS has none.
    let mut tbs = vec![0x1F, 0x01, 0x00];
    tbs.extend_from_slice(&(0..4).flat_map(|_| tlv(0x02, &[0x01])).collect::<Vec<_>>());
    let mut spki = tlv(0x30, &[]);
    spki.extend_from_slice(&tlv(0x03, &[0x00, 0xAA]));
    tbs.extend_from_slice(&tlv(0x30, &spki));
    let cert = tlv(0x30, &tlv(0x30, &tbs));
    assert_eq!(subject_public_key(&cert), None);
}

/// Tag and DER length in the fewest octets, long form included, in front of
/// `body` (X.690 10.1).
fn der(tag: u8, body: &[u8]) -> Vec<u8> {
    let len = body.len();
    let mut out = vec![tag];
    if len < 0x80 {
        out.push(len as u8);
    } else {
        let octets: Vec<u8> = len
            .to_be_bytes()
            .into_iter()
            .skip_while(|b| *b == 0)
            .collect();
        out.push(0x80 | octets.len() as u8);
        out.extend_from_slice(&octets);
    }
    out.extend_from_slice(body);
    out
}

proptest! {
    /// PX-25 (inventory 2026-10-17): whole certificates with fields and keys
    /// long enough for one-, two- and three-octet long-form lengths, which
    /// the short-form builders above never reach. The walk gives back the
    /// key and the SubjectPublicKeyInfo element it was built from.
    #[test]
    fn a_built_certificate_round_trips(
        key in proptest::collection::vec(any::<u8>(), 0..70_000),
        algorithm in proptest::collection::vec(any::<u8>(), 0..300),
        issuer in proptest::collection::vec(any::<u8>(), 0..300),
        with_version in any::<bool>(),
        signature in proptest::collection::vec(any::<u8>(), 0..300),
    ) {
        let mut bit_string = vec![0x00];
        bit_string.extend_from_slice(&key);
        let mut spki_body = der(0x30, &algorithm);
        spki_body.extend_from_slice(&der(0x03, &bit_string));
        let spki = der(0x30, &spki_body);

        let mut tbs = Vec::new();
        if with_version {
            tbs.extend_from_slice(&der(0xa0, &der(0x02, &[0x02])));
        }
        tbs.extend_from_slice(&der(0x02, &[0x01])); // serialNumber
        tbs.extend_from_slice(&der(0x30, &[])); // signature
        tbs.extend_from_slice(&der(0x30, &issuer));
        tbs.extend_from_slice(&der(0x30, &[])); // validity
        tbs.extend_from_slice(&der(0x30, &issuer)); // subject
        tbs.extend_from_slice(&spki);
        let mut cert_body = der(0x30, &tbs);
        cert_body.extend_from_slice(&der(0x30, &[])); // signatureAlgorithm
        cert_body.extend_from_slice(&der(0x03, &signature));
        let cert = der(0x30, &cert_body);

        prop_assert_eq!(subject_public_key(&cert), Some(key));
        prop_assert_eq!(subject_public_key_info(&cert), Some(spki.as_slice()));
    }
}
