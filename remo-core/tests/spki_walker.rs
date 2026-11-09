//! The X.509 subjectPublicKey walker, one copy for the workspace (SEC-11).
//!
//! The cases are carried over from the copies this module replaces,
//! `extract_rsa_pubkey` in remo-proxy among them. Where they disagreed the
//! stricter one is pinned here.
//!
//! The certificates are the remo-proxy fixtures
//! (`remo-proxy/tests/fixtures/rsa-cert.der`, `rsa-pubkey.der`,
//! `ec-cert.der`), inlined as hex: a test in this crate cannot reach another
//! crate's fixture directory, and a published remo-core must carry its own
//! test data. `rsa-pubkey.der` is `openssl rsa -RSAPublicKey_out` for the same
//! key, an encoder independent of this walker.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use proptest::prelude::*;
use remo_core::protocol::spki::subject_public_key;

const RSA_CERT_HEX: &str = concat!(
    "3082031830820200a003020102021460870c9bb43e42074f5a8f9a7b19111c04",
    "4f7af2300d06092a864886f70d01010b0500301d311b301906035504030c1272",
    "7573747264702d70726f78792d746573743020170d3236303932303132323634",
    "325a180f32313236303832373132323634325a301d311b301906035504030c12",
    "727573747264702d70726f78792d7465737430820122300d06092a864886f70d",
    "01010105000382010f003082010a0282010100888274c5780698605f5ef133f0",
    "f11b8aa5732df3a9ae1b812a123ceafb79e7206d4e4ed9505a95aaca915b888f",
    "2ca1d18f79a5e27abdce1cde50fd6970ca03172e716575d0d3760163b099c05a",
    "defcf2f4a5f1fceaa9424cb8f0269062b4a4ac7f065e125e23bdec1c525aff0c",
    "194a77e574ed923cd219b2f6f4b4fe833968e0fca195fc610db32e16da6df630",
    "ba3e26029e76914bb044122e420b06f5f6eb9f4eb052df364e50c5a003d5d9ce",
    "4bb3be0532cecc72c621e351a72663b74bf1b6d6f898fafa07837466e318aa13",
    "79d79c64d17e2b263114e8e1ae15c2369c96face309ad23af328ec767fcd0999",
    "7484ce180fd14b823c93b4e3411c94eb133b070203010001a34e304c301d0603",
    "551d0e041604147d9a614bf83284c19f7b41d95fa0a3c2330c8005300f060355",
    "1d130101ff040530030101ff301a0603551d110413301182096c6f63616c686f",
    "737487047f000001300d06092a864886f70d01010b050003820101001509a7af",
    "3e634041b8eea77405b9ad8f4ab9b68b34ee2b568a582538ff6ffe1273491f33",
    "f881b2437a62c5b1795d14a0a729fa3f94790d1aa1a5343e5630ce81d4be993a",
    "23e731d7fea2bbdfb2726c61dcb93381aedf8585ec134789df2964af4d2f2f54",
    "c410bf1df015e5ccf8e7ba298cace46023655f0d046a9c8596380c15e01f082f",
    "458ee4625ab592e3b9b4dac92ee10388afa592da870a675556cbefb1f8b7a53e",
    "9831c3083f7a921b000da52c95a690759013b0542c0f20aa13538f71d9b9203d",
    "2e5b43865a5c43bc8d8bcd62c5da9d3b9deb9cf87f118be594b552c5bec6a2f8",
    "935768de9bd696e94624ec131532984519b1b56d75607887df2e15d0",
);

const RSA_PUBKEY_HEX: &str = concat!(
    "3082010a0282010100888274c5780698605f5ef133f0f11b8aa5732df3a9ae1b",
    "812a123ceafb79e7206d4e4ed9505a95aaca915b888f2ca1d18f79a5e27abdce",
    "1cde50fd6970ca03172e716575d0d3760163b099c05adefcf2f4a5f1fceaa942",
    "4cb8f0269062b4a4ac7f065e125e23bdec1c525aff0c194a77e574ed923cd219",
    "b2f6f4b4fe833968e0fca195fc610db32e16da6df630ba3e26029e76914bb044",
    "122e420b06f5f6eb9f4eb052df364e50c5a003d5d9ce4bb3be0532cecc72c621",
    "e351a72663b74bf1b6d6f898fafa07837466e318aa1379d79c64d17e2b263114",
    "e8e1ae15c2369c96face309ad23af328ec767fcd09997484ce180fd14b823c93",
    "b4e3411c94eb133b070203010001",
);

const EC_CERT_HEX: &str = concat!(
    "308201753082011ca00302010202140e92ad8bd58f5a17d40e0889aa2966e89e",
    "ba638c300a06082a8648ce3d0403023020311e301c06035504030c1572757374",
    "7264702d70726f78792d65632d746573743020170d3236303932303132323634",
    "325a180f32313236303832373132323634325a3020311e301c06035504030c15",
    "727573747264702d70726f78792d65632d746573743059301306072a8648ce3d",
    "020106082a8648ce3d03010703420004dfbcf605a46e59b2cb8e47fdef743b69",
    "44335380f822a6cde24a763112bd882ca60269babad2d1b9de94965140b28c01",
    "9958248b1e2bf185e1f04980e4068902a3323030301d0603551d0e0416041446",
    "fb454f65bb3e5c9b35eb8907df5eaa7222e873300f0603551d130101ff040530",
    "030101ff300a06082a8648ce3d0403020347003044022056ea39d65490cf3cd3",
    "b139cb70b75ab1171ed6b44e352ef86f25b8a4dee6e5150220054ab156d61328",
    "893bdd651ae49b2ca6fb527eeb05cd64ecec4cc16afa7c792c",
);

/// Decode a fixture. Test data, not wire data: a bad literal is a bug in the
/// test file and must fail loudly.
fn der(hex: &str) -> Vec<u8> {
    assert!(hex.len().is_multiple_of(2), "fixture hex has an odd length");
    (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).expect("fixture is hex"))
        .collect()
}

fn rsa_cert() -> Vec<u8> {
    der(RSA_CERT_HEX)
}

fn rsa_pubkey() -> Vec<u8> {
    der(RSA_PUBKEY_HEX)
}

fn ec_cert() -> Vec<u8> {
    der(EC_CERT_HEX)
}

#[test]
fn rsa_certificate_yields_the_pkcs1_public_key() {
    assert_eq!(subject_public_key(&rsa_cert()), Some(rsa_pubkey()));
}

#[test]
fn ec_certificate_yields_the_raw_point() {
    // Not RSA at all: the walker returns the BIT STRING content, which for
    // P-256 is the uncompressed point 04 || X || Y. `openssl ec -pubin -text`
    // prints the same 65 bytes for this fixture.
    let point = subject_public_key(&ec_cert()).expect("the fixture parses");
    assert_eq!(point.len(), 65);
    assert_eq!(point[0], 0x04);
}

#[test]
fn empty_input_is_none() {
    assert_eq!(subject_public_key(&[]), None);
}

#[test]
fn outer_tag_must_be_a_sequence() {
    let mut der = rsa_cert();
    der[0] = 0x31;
    assert_eq!(subject_public_key(&der), None);
}

#[test]
fn tbs_tag_must_be_a_sequence() {
    let mut der = rsa_cert();
    der[4] = 0x31;
    assert_eq!(subject_public_key(&der), None);
}

#[test]
fn outer_sequence_alone_is_none() {
    assert_eq!(subject_public_key(&[0x30, 0x00]), None);
    assert_eq!(subject_public_key(&[0x30, 0x02, 0x30, 0x00]), None);
}

#[test]
fn a_certificate_shorter_than_it_declares_is_none() {
    // The SEC-11 case: 19 bytes whose tbsCertificate claims more than the
    // input holds. Both copies indexed past the slice here before they were
    // hardened separately.
    assert_eq!(
        subject_public_key(&[
            0x30, 0x11, 0x30, 0x7f, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01, 0x02,
            0x01, 0x01, 0x02, 0x01, 0x01
        ]),
        None
    );
}

#[test]
fn version_field_is_optional() {
    // A v1 certificate has no [0] EXPLICIT version; build one from the
    // fixture by dropping that element and fixing the two lengths.
    let der = rsa_cert();
    assert_eq!(der[8], 0xa0, "fixture is v3 with the version at offset 8");
    let version_len = 2 + der[9] as usize;
    let mut out = der.clone();
    out.drain(8..8 + version_len);
    let outer = u16::from_be_bytes([der[2], der[3]]) as usize - version_len;
    out[2..4].copy_from_slice(&(outer as u16).to_be_bytes());
    let tbs = u16::from_be_bytes([der[6], der[7]]) as usize - version_len;
    out[6..8].copy_from_slice(&(tbs as u16).to_be_bytes());
    assert_eq!(subject_public_key(&out), Some(rsa_pubkey()));
}

#[test]
fn missing_subject_public_key_info_is_none() {
    // TBS ends right after the five skipped fields.
    let der = rsa_cert();
    let spki_start = find_spki_offset(&der);
    let mut out = der[..spki_start].to_vec();
    let tbs = spki_start - 8;
    out[6..8].copy_from_slice(&(tbs as u16).to_be_bytes());
    out[2..4].copy_from_slice(&((spki_start - 4) as u16).to_be_bytes());
    assert_eq!(subject_public_key(&out), None);
}

#[test]
fn spki_must_be_a_sequence() {
    let mut der = rsa_cert();
    let spki = find_spki_offset(&der);
    der[spki] = 0x04;
    assert_eq!(subject_public_key(&der), None);
}

#[test]
fn algorithm_identifier_must_be_a_sequence() {
    let mut der = rsa_cert();
    let mut alg = find_spki_offset(&der);
    let _ = tlv(&der, &mut alg); // step over the SPKI header
    assert_eq!(der[alg], 0x30);
    der[alg] = 0x04;
    assert_eq!(subject_public_key(&der), None);
}

#[test]
fn public_key_must_be_a_bit_string() {
    let mut der = rsa_cert();
    let bs = find_bit_string_offset(&der);
    der[bs] = 0x04;
    assert_eq!(subject_public_key(&der), None);
}

#[test]
fn empty_bit_string_is_none() {
    // No room for the unused-bits octet, so there is no key to return.
    let der = rsa_cert();
    let bs = find_bit_string_offset(&der);
    let mut out = der[..bs].to_vec();
    out.extend_from_slice(&[0x03, 0x00]);
    // The enclosing SEQUENCE lengths no longer match what follows; only the
    // BIT STRING length matters here.
    assert_eq!(subject_public_key(&out), None);
}

#[test]
fn bit_string_longer_than_the_input_is_none() {
    let mut der = rsa_cert();
    let bs = find_bit_string_offset(&der);
    assert_eq!(der[bs + 1], 0x82);
    der[bs + 2] = 0xff;
    assert_eq!(subject_public_key(&der), None);
}

#[test]
fn bit_string_one_byte_short_returns_the_shorter_key() {
    // The walker trusts the BIT STRING length and never checks that the
    // content is a SEQUENCE.
    let mut der = rsa_cert();
    let bs = find_bit_string_offset(&der);
    let len = u16::from_be_bytes([der[bs + 2], der[bs + 3]]) - 1;
    der[bs + 2..bs + 4].copy_from_slice(&len.to_be_bytes());
    let pubkey = rsa_pubkey();
    assert_eq!(
        subject_public_key(&der).as_deref(),
        Some(&pubkey[..pubkey.len() - 1])
    );
}

#[test]
fn a_public_key_past_the_declared_tbs_end_is_none() {
    // The copies drifted here: remo-proxy's bounded every step by the
    // buffer alone, so a certificate whose TBS length is understated
    // yielded a 270-byte key. RFC 5280 4.1 puts subjectPublicKeyInfo inside
    // tbsCertificate, so the declared tbsCertificate end is the bound, both
    // the stricter and the correct one.
    let mut der = rsa_cert();
    let tbs = u16::from_be_bytes([der[6], der[7]]) - 200;
    der[6..8].copy_from_slice(&tbs.to_be_bytes());
    assert_eq!(subject_public_key(&der), None);
}

#[test]
fn trailing_garbage_is_ignored() {
    let mut der = rsa_cert();
    der.extend_from_slice(&[0xff; 64]);
    assert_eq!(subject_public_key(&der), Some(rsa_pubkey()));
}

#[test]
fn certificate_truncated_at_every_offset_is_none() {
    for cert in [rsa_cert(), ec_cert()] {
        for cut in 0..cert.len() {
            assert_eq!(subject_public_key(&cert[..cut]), None, "cut {cut}");
        }
    }
}

#[test]
fn oversized_lengths_are_none() {
    assert_eq!(
        subject_public_key(&[0x30, 0x84, 0xff, 0xff, 0xff, 0xff]),
        None
    );
    assert_eq!(
        subject_public_key(&[0x30, 0x89, 0x01, 0, 0, 0, 0, 0, 0, 0, 0]),
        None
    );
    // TBS length of usize::MAX, so `pos + tbs_len` overflows.
    assert_eq!(
        subject_public_key(&[
            0x30, 0x0b, 0x30, 0x88, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00
        ]),
        None
    );
}

#[test]
fn every_length_byte_off_by_one_never_panics() {
    for base in [rsa_cert(), ec_cert()] {
        for i in 0..base.len() {
            for delta in [1u8, 0xff] {
                let mut der = base.clone();
                der[i] = der[i].wrapping_add(delta);
                let _ = subject_public_key(&der);
            }
        }
    }
}

#[test]
fn every_byte_set_to_maximum_never_panics() {
    for base in [rsa_cert(), ec_cert()] {
        for i in 0..base.len() {
            let mut der = base.clone();
            der[i] = 0xff;
            let _ = subject_public_key(&der);
        }
    }
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(data in prop::collection::vec(any::<u8>(), 0..1024)) {
        if let Some(key) = subject_public_key(&data) {
            prop_assert!(key.len() <= data.len());
        }
    }

    #[test]
    fn a_certificate_prefix_with_a_random_tail_never_panics(
        cut in 0usize..796,
        tail in prop::collection::vec(any::<u8>(), 0..64),
    ) {
        let cert = rsa_cert();
        let mut der = cert[..cut].to_vec();
        der.extend_from_slice(&tail);
        let _ = subject_public_key(&der);
    }

    #[test]
    fn one_mutated_byte_never_panics(idx in 0usize..796, byte in any::<u8>()) {
        let mut cert = rsa_cert();
        cert[idx] = byte;
        let _ = subject_public_key(&cert);
    }
}

/// Offset of the subjectPublicKeyInfo SEQUENCE in a certificate: walk the
/// same fields as the code under test, independently.
fn find_spki_offset(der: &[u8]) -> usize {
    let mut pos = 4;
    let _ = tlv(der, &mut pos); // TBS header
    let mut p = pos;
    if der[p] == 0xa0 {
        let (_, l) = tlv(der, &mut p);
        p += l;
    }
    for _ in 0..5 {
        let (_, l) = tlv(der, &mut p);
        p += l;
    }
    p
}

fn find_bit_string_offset(der: &[u8]) -> usize {
    let mut p = find_spki_offset(der);
    let _ = tlv(der, &mut p); // SPKI header
    let (_, l) = tlv(der, &mut p); // AlgorithmIdentifier
    p += l;
    assert_eq!(der[p], 0x03);
    p
}

/// Read a tag and length, return (tag, length) and leave `pos` at the value.
fn tlv(der: &[u8], pos: &mut usize) -> (u8, usize) {
    let tag = der[*pos];
    *pos += 1;
    let b = der[*pos];
    *pos += 1;
    let len = if b & 0x80 == 0 {
        b as usize
    } else {
        let n = (b & 0x7f) as usize;
        let mut l = 0;
        for _ in 0..n {
            l = (l << 8) | der[*pos] as usize;
            *pos += 1;
        }
        l
    };
    (tag, len)
}
