//! [`rsa_modulus_bits`], [`rsa_public_exponent`] and [`rsa_key`] over PKCS#1
//! `RSAPublicKey`s built in the test, the
//! subjectPublicKey an RSA certificate carries (RFC 3279 section 2.3.1, RFC
//! 8017 appendix A.1.1). The certificates `remo-tls`'s CA check reads them
//! from, made by OpenSSL with keys of 1024 to 8200 bits and with an
//! exponent of 2^33 + 1, are that crate's
//! fixtures: this crate keeps depending on nothing and carries its own test
//! data.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use proptest::prelude::*;
use remo_spki::{rsa_key, rsa_modulus_bits, rsa_public_exponent};

/// Tag, then the length in DER's fewest octets (X.690 10.1), then `body`:
/// a modulus of 2048 bits needs the long form.
fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    if body.len() < 0x80 {
        out.push(body.len() as u8);
    } else {
        let octets: Vec<u8> = body
            .len()
            .to_be_bytes()
            .into_iter()
            .skip_while(|&b| b == 0)
            .collect();
        out.push(0x80 | octets.len() as u8);
        out.extend_from_slice(&octets);
    }
    out.extend_from_slice(body);
    out
}

/// The INTEGER whose value is the big-endian `magnitude`, which has no
/// leading zero octet, as DER spells it: one zero octet in front when the
/// top bit is set, which would otherwise read as the sign (X.690 8.3.2,
/// 8.3.3), and the value zero as that octet alone.
fn integer(magnitude: &[u8]) -> Vec<u8> {
    let mut contents = Vec::new();
    if magnitude.first().is_none_or(|&b| b & 0x80 != 0) {
        contents.push(0);
    }
    contents.extend_from_slice(magnitude);
    tlv(0x02, &contents)
}

/// `RSAPublicKey ::= SEQUENCE { modulus INTEGER, publicExponent INTEGER }`.
fn rsa_public_key(modulus: &[u8], exponent: &[u8]) -> Vec<u8> {
    let mut body = integer(modulus);
    body.extend_from_slice(&integer(exponent));
    tlv(0x30, &body)
}

/// A modulus of `bits` bits: the top one set, then octets of 0xA5, since
/// its size is the count of octets and the first one's leading zeros alone.
fn modulus_of(bits: usize) -> Vec<u8> {
    let mut modulus = vec![0xA5; bits.div_ceil(8)];
    modulus[0] = 1 << ((bits - 1) % 8);
    modulus
}

/// 65537, the exponent nearly every RSA key has.
const F4: &[u8] = &[0x01, 0x00, 0x01];

#[test]
fn a_modulus_is_read_to_the_bit() {
    for bits in [
        1, 8, 9, 1024, 2041, 2047, 2048, 2049, 3072, 4096, 8191, 8192, 8193, 8200,
    ] {
        assert_eq!(
            rsa_modulus_bits(&rsa_public_key(&modulus_of(bits), F4)),
            Some(bits),
            "{bits}"
        );
    }
}

#[test]
fn a_modulus_of_zero_has_no_bits() {
    assert_eq!(rsa_modulus_bits(&rsa_public_key(&[], F4)), Some(0));
}

#[test]
fn anything_but_exactly_the_sequence_is_none() {
    let n = integer(&modulus_of(2048));
    let e = integer(F4);
    let sequence = |parts: &[&[u8]]| tlv(0x30, &parts.concat());
    let mut trailing = sequence(&[&n, &e]);
    trailing.push(0);
    for (case, key) in [
        ("nothing", Vec::new()),
        // What an EC key's subjectPublicKey is: the uncompressed point.
        ("a P-256 point", [&[0x04][..], &[0x5A; 64]].concat()),
        (
            "a SET for the SEQUENCE",
            tlv(0x31, &[n.as_slice(), &e].concat()),
        ),
        ("a byte after the SEQUENCE", trailing),
        ("an element after the exponent", sequence(&[&n, &e, &e])),
        ("no exponent", sequence(&[&n])),
        ("an empty SEQUENCE", sequence(&[])),
        (
            "a BIT STRING for the modulus",
            sequence(&[&tlv(0x03, &modulus_of(2048)), &e]),
        ),
        ("an empty modulus", sequence(&[&[0x02, 0x00], &e])),
        // X.690 8.3.3: bit 8 of the first octet is the sign.
        (
            "a negative modulus",
            sequence(&[&tlv(0x02, &[0x80, 0x01]), &e]),
        ),
        ("a negative exponent", sequence(&[&n, &tlv(0x02, &[0x81])])),
        // X.690 8.3.2: the first nine bits are never all zero.
        (
            "a zero octet DER would not write",
            sequence(&[&tlv(0x02, &[0x00, 0x7F, 0xFF]), &e]),
        ),
        // BER's indefinite form, which DER forbids (X.690 10.1).
        (
            "an indefinite length",
            [&[0x30, 0x80][..], &n, &e, &[0x00, 0x00]].concat(),
        ),
    ] {
        assert_eq!(rsa_modulus_bits(&key), None, "{case}");
        assert_eq!(rsa_public_exponent(&key), None, "{case}");
        assert_eq!(rsa_key(&key), None, "{case}");
    }
}

#[test]
fn an_exponent_is_read_as_its_value() {
    let modulus = modulus_of(2048);
    for (exponent, value) in [
        (&[][..], 0),
        (&[0x01][..], 1),
        (&[0x02][..], 2),
        (&[0x03][..], 3),
        (F4, 65_537),
        // 2^33 - 1, the largest either provider takes, and 2^33 + 1.
        (&[0x01, 0xFF, 0xFF, 0xFF, 0xFF][..], (1 << 33) - 1),
        (&[0x02, 0x00, 0x00, 0x00, 0x01][..], (1 << 33) + 1),
        // A top bit set, which DER spells with a zero octet in front.
        (&[0xFF][..], 255),
        (&[0xFF; 8][..], u64::MAX),
    ] {
        assert_eq!(
            rsa_public_exponent(&rsa_public_key(&modulus, exponent)),
            Some(value),
            "{exponent:02x?}"
        );
    }
}

#[test]
fn an_exponent_past_64_bits_or_not_in_its_fewest_octets_is_none() {
    let n = integer(&modulus_of(2048));
    let sequence = |parts: &[&[u8]]| tlv(0x30, &parts.concat());
    for (case, key) in [
        ("65 bits", rsa_public_key(&modulus_of(2048), &[0x01; 9])),
        // X.690 8.3.2: the first nine bits are never all zero.
        (
            "a zero octet in front of 3",
            sequence(&[&n, &tlv(0x02, &[0x00, 0x03])]),
        ),
        (
            "two zero octets in front of 255",
            sequence(&[&n, &tlv(0x02, &[0x00, 0x00, 0xFF])]),
        ),
        ("an empty exponent", sequence(&[&n, &[0x02, 0x00]])),
    ] {
        assert_eq!(rsa_public_exponent(&key), None, "{case}");
        assert_eq!(rsa_key(&key), None, "{case}");
    }
}

proptest! {
    /// Bytes off the wire: never a panic, whatever they hold.
    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..1200)) {
        let _ = rsa_modulus_bits(&bytes);
        let _ = rsa_public_exponent(&bytes);
        let _ = rsa_key(&bytes);
    }

    /// Whatever modulus and exponent DER spells, the modulus's bits, counted
    /// apart from the reader: eight an octet after the first, and the first
    /// octet's own less its leading zeros.
    #[test]
    fn a_built_key_reads_as_its_modulus(
        first in 1u8..=255,
        rest in prop::collection::vec(any::<u8>(), 0..1100),
        exponent in prop::collection::vec(any::<u8>(), 0..6),
    ) {
        let modulus = [&[first][..], &rest].concat();
        let exponent: Vec<u8> = exponent.into_iter().skip_while(|&b| b == 0).collect();
        let bits = rest.len() * 8 + 8 - first.leading_zeros() as usize;
        prop_assert_eq!(rsa_modulus_bits(&rsa_public_key(&modulus, &exponent)), Some(bits));
    }

    /// Whatever exponent of up to 64 bits DER spells, its value, beside any
    /// modulus: the exponent read back is the one built in.
    #[test]
    fn a_built_key_reads_as_its_exponent(
        modulus in prop::collection::vec(any::<u8>(), 1..600),
        value in any::<u64>(),
    ) {
        let modulus: Vec<u8> = modulus.into_iter().skip_while(|&b| b == 0).collect();
        let exponent: Vec<u8> = value.to_be_bytes().into_iter().skip_while(|&b| b == 0).collect();
        let key = rsa_public_key(&modulus, &exponent);
        prop_assert_eq!(rsa_public_exponent(&key), Some(value));
        prop_assert_eq!(rsa_key(&key), Some((&modulus[..], value)));
    }

    /// A key cut short anywhere is no key: the SEQUENCE's length names
    /// every byte.
    #[test]
    fn a_key_cut_short_is_none(
        rest in prop::collection::vec(any::<u8>(), 0..300),
        cut in any::<prop::sample::Index>(),
    ) {
        let key = rsa_public_key(&[&[0x80][..], &rest].concat(), F4);
        let cut = cut.index(key.len());
        prop_assert_eq!(rsa_modulus_bits(&key[..cut]), None);
        prop_assert_eq!(rsa_public_exponent(&key[..cut]), None);
    }
}
