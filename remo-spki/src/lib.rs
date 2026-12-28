//! The subjectPublicKey of an X.509 certificate, walked with every length
//! checked, and the pin on it that lets a client trust a self-signed server
//! ([`Pin`], [`subject_public_key_info`], [`not_after`]; the design is
//! `docs/design/2026-09-23-server-pinning.md`), with the size and the
//! public exponent of an RSA key, which decide whether a pin could take its
//! server at all ([`rsa_modulus_bits`], [`rsa_public_exponent`]). The browser applies that rule through
//! `remo-tls`, as the live checks' native transport does, which is why it
//! lives here and only here.
//!
//! One home for that walk, and nothing else (SEC-11, filed again as
//! PRX-14). It used to sit in two crates, remo-proxy among them, as two
//! copies of the same sixty lines, and the two had drifted: one accepted a
//! nine-octet length that only fits a `usize` because it is padded with
//! zeros and the other refused it, and they disagreed over a certificate
//! whose tbsCertificate length is understated. For a parser of
//! attacker-controlled bytes that disagreement is the whole of the finding.
//!
//! The certificate arrives from whatever the TCP target presented, so every
//! length in it is hostile input: nothing here indexes, unwraps or adds
//! without a bound, and a certificate that does not hold what it declares is
//! `None` rather than a panic.
//!
//! This is a crate of its own because it has to be reachable from
//! remo-core and from remo-tls, whose base the network-facing
//! remo-proxy builds: taking the walk from remo-core would pull that
//! crate's twelve dependencies into the relay for a DER walk that needs
//! none. The relay used the walk itself until the browser took the server's
//! TLS over (`docs/design/2026-10-09-browser-tls.md`), and reads no key now.
//! This crate therefore depends on nothing at all, the way remo-log is
//! tiny on purpose.

#![forbid(unsafe_code)]
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![cfg_attr(
    test,
    allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap
    )
)]

/// The `subjectPublicKey` BIT STRING contents of a DER-encoded X.509
/// certificate, that is, the public key without the SubjectPublicKeyInfo
/// wrapper and without the unused-bits octet.
///
/// This is **not** RSA-specific, whatever the name of the two functions it
/// replaces suggested. The AlgorithmIdentifier is skipped without being
/// read, so what comes back is whatever the key algorithm encodes into that
/// BIT STRING: the PKCS#1 `RSAPublicKey` SEQUENCE for an RSA certificate, the
/// uncompressed point `04 || X || Y` for an EC one (65 bytes on P-256), and
/// an unexamined blob for anything else. Both callers want exactly that:
/// the browser's `web::Client` in remo-tls and `remo-live`'s
/// `NativeTransport` each read
/// the key out of the certificate their own handshake was shown and hand it
/// to the CredSSP public-key binding, and neither interprets it. The proxy
/// reads no key: a pin travels in its policy frame as its digest
/// ([`Pin::sha256`]).
///
/// Structure walked, verified against RFC 5280 section 4.1:
///
/// ```text
/// Certificate          ::= SEQUENCE { tbsCertificate, signatureAlgorithm, signatureValue }
/// TBSCertificate       ::= SEQUENCE { version [0] EXPLICIT DEFAULT v1, serialNumber,
///                                     signature, issuer, validity, subject,
///                                     subjectPublicKeyInfo, ... }
/// SubjectPublicKeyInfo ::= SEQUENCE { algorithm AlgorithmIdentifier,
///                                     subjectPublicKey BIT STRING }
/// ```
///
/// The five fields between the optional version and subjectPublicKeyInfo are
/// skipped by tag and length without being parsed, and the first content
/// octet of the BIT STRING is its count of unused bits (RFC 5280 section
/// 4.2.1.2 names it as part of the encoding, "excluding the tag, length, and
/// number of unused bits") and is dropped.
///
/// Returns `None` when the bytes are not a certificate this walk understands:
/// a wrong tag, a length that names more bytes than arrived or more than a
/// `usize` holds or that DER would not encode, a tbsCertificate that would
/// end past the declared Certificate, or a subjectPublicKey that would end
/// past the declared subjectPublicKeyInfo. Everything after the declared end of the certificate is
/// ignored, and nothing checks that the key itself is well formed.
pub fn subject_public_key(cert_der: &[u8]) -> Option<Vec<u8>> {
    let tbs = locate(cert_der)?;
    // Both fields below are bounded by the SubjectPublicKeyInfo element's
    // own end, so the key is always inside the element a pin hashes: bounded
    // by the tbsCertificate's, a malformed certificate could put the key
    // CredSSP binds outside it (PX-13).
    let spki_end = tbs
        .spki
        .checked_add(element(cert_der, tbs.spki, tbs.end)?.len())?;
    let mut pos = tbs.spki;

    // subjectPublicKeyInfo ::= SEQUENCE, whose length `element` has read.
    pos += 1;
    der_read_length(cert_der, &mut pos)?;

    // algorithm AlgorithmIdentifier: skipped whole, which is what makes this
    // walk algorithm-independent.
    der_expect_tag(cert_der, &mut pos, TAG_SEQUENCE)?;
    let alg_len = der_read_length(cert_der, &mut pos)?;
    pos = der_advance(pos, alg_len, spki_end)?;

    // subjectPublicKey BIT STRING
    der_expect_tag(cert_der, &mut pos, TAG_BIT_STRING)?;
    let bit_string_len = der_read_length(cert_der, &mut pos)?;
    // The unused-bits octet is part of the contents, so an empty BIT STRING
    // carries no key at all.
    if bit_string_len < 1 || pos >= spki_end {
        return None;
    }
    pos += 1;
    let end = der_advance(pos, bit_string_len - 1, spki_end)?;
    cert_der.get(pos..end).map(<[u8]>::to_vec)
}

/// The whole SubjectPublicKeyInfo element of a DER-encoded X.509
/// certificate, tag and length included: the "DER-encoded ASN.1
/// representation of the Subject Public Key Info" that RFC 7469 section 2.4
/// hashes into a pin, algorithm identifier and all.
///
/// Walked as [`subject_public_key`] walks it, and `None` for the same
/// reasons, and also when the element's declared length runs past the
/// declared end of the tbsCertificate.
pub fn subject_public_key_info(cert_der: &[u8]) -> Option<&[u8]> {
    let tbs = locate(cert_der)?;
    element(cert_der, tbs.spki, tbs.end)
}

/// The certificate's notAfter, in seconds since the Unix epoch.
///
/// For the warning a pinned certificate past its date gets: under DANE-EE a
/// matching key authenticates the server whatever the dates say (RFC 7671
/// section 5.1), so this is information and not a check.
///
/// `validity ::= SEQUENCE { notBefore Time, notAfter Time }`, and `Time` is
/// UTCTime `YYMMDDHHMMSSZ` (RFC 5280 section 4.1.2.5.1, a year below 50 is
/// 20YY) or GeneralizedTime `YYYYMMDDHHMMSSZ` (4.1.2.5.2), both with seconds
/// and a `Z` and nothing else, which is all a conforming certificate may
/// carry. Anything else is `None`.
pub fn not_after(cert_der: &[u8]) -> Option<u64> {
    let tbs = locate(cert_der)?;
    let validity = element(cert_der, tbs.validity, tbs.end)?;
    let mut pos = 0;
    der_expect_tag(validity, &mut pos, TAG_SEQUENCE)?;
    der_read_length(validity, &mut pos)?;
    // notBefore: skipped by tag and length, a one-octet tag as above.
    if validity.get(pos)? & 0x1F == 0x1F {
        return None;
    }
    pos += 1;
    let len = der_read_length(validity, &mut pos)?;
    pos = der_advance(pos, len, validity.len())?;
    let tag = *validity.get(pos)?;
    pos += 1;
    let len = der_read_length(validity, &mut pos)?;
    let end = der_advance(pos, len, validity.len())?;
    parse_time(tag, validity.get(pos..end)?)
}

/// The length in bits of an RSA key's modulus, read from the PKCS#1
/// `RSAPublicKey` that is an RSA certificate's [`subject_public_key`] (RFC
/// 3279 section 2.3.1, RFC 8017 appendix A.1.1):
///
/// ```text
/// RSAPublicKey ::= SEQUENCE { modulus INTEGER, publicExponent INTEGER }
/// ```
///
/// For `remo-tls`'s CA check, which names the server's pin only where a pin
/// could take the server: every RSA algorithm either of its providers
/// checks a handshake signature with takes a modulus of 2048 to 8192 bits
/// alone, so no pin takes a server whose key is outside them.
///
/// `None` unless `key` is exactly that SEQUENCE, as both providers read it:
/// a wrong tag, a length DER would not encode or that runs past its
/// element, anything after the exponent or after the SEQUENCE, or either
/// INTEGER empty, negative or not in its fewest octets (X.690 8.3.2,
/// 8.3.3).
pub fn rsa_modulus_bits(key: &[u8]) -> Option<usize> {
    let (modulus, _) = rsa_public_key(key)?;
    let Some((&first, rest)) = modulus.split_first() else {
        return Some(0);
    };
    // Eight bits an octet after the first, and the first's eight less its
    // leading zeros: the fewest octets make it non-zero.
    let top = usize::try_from(8 - first.leading_zeros()).ok()?;
    rest.len().checked_mul(8)?.checked_add(top)
}

/// The value of an RSA key's public exponent, read from the same PKCS#1
/// `RSAPublicKey` as [`rsa_modulus_bits`] reads, and refused as it refuses.
///
/// For the same rule in `remo-tls`: both providers check a handshake
/// signature only with an odd exponent of 3 to 2^33 - 1, so no pin takes a
/// server whose key has another.
///
/// `None` as for [`rsa_modulus_bits`], and for an exponent past 64 bits,
/// which no RSA algorithm of either provider takes either.
pub fn rsa_public_exponent(key: &[u8]) -> Option<u64> {
    let (_, exponent) = rsa_public_key(key)?;
    if exponent.len() > core::mem::size_of::<u64>() {
        return None;
    }
    Some(
        exponent
            .iter()
            .fold(0, |value, &octet| (value << 8) | u64::from(octet)),
    )
}

/// An RSA key's modulus, as big-endian octets with no zero in front, and its
/// public exponent, read from the same PKCS#1 `RSAPublicKey` as
/// [`rsa_modulus_bits`] reads, and refused as [`rsa_public_exponent`]
/// refuses.
///
/// For the RDP licensing exchange, which encrypts its secret with the RSA
/// key of a certificate the server sends (MS-RDPELE 5.1.1.1).
pub fn rsa_key(key: &[u8]) -> Option<(&[u8], u64)> {
    let (modulus, _) = rsa_public_key(key)?;
    Some((modulus, rsa_public_exponent(key)?))
}

/// The modulus and the public exponent of the `RSAPublicKey` that is `key`,
/// each as the big-endian octets [`der_unsigned_integer`] gives: the one
/// reading of that SEQUENCE, under [`rsa_modulus_bits`],
/// [`rsa_public_exponent`] and [`rsa_key`] alike.
fn rsa_public_key(key: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut pos = 0;
    der_expect_tag(key, &mut pos, TAG_SEQUENCE)?;
    let len = der_read_length(key, &mut pos)?;
    let end = der_advance(pos, len, key.len())?;
    if end != key.len() {
        return None;
    }
    let modulus = der_unsigned_integer(key, &mut pos, end)?;
    let exponent = der_unsigned_integer(key, &mut pos, end)?;
    if pos != end {
        return None;
    }
    Some((modulus, exponent))
}

/// A pin on a server's key: the SHA-256 of its SubjectPublicKeyInfo, which is
/// RFC 7469 section 2.4's SPKI fingerprint and what RFC 7671 section 5.1
/// recommends pinning for DANE-EE ("SPKI(1) SHA2-256(1)"). Written and read
/// as `sha256//` and the digest in base64 (RFC 4648 section 4), the spelling
/// curl's `--pinnedpubkey` gives the same fingerprint.
///
/// This crate has no dependencies, so the SHA-256 is the caller's to supply;
/// both callers have one already.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Pin([u8; 32]);

impl Pin {
    /// The pin whose SHA-256 digest is `digest`.
    pub fn from_sha256(digest: [u8; 32]) -> Self {
        Self(digest)
    }

    /// The pin on `cert_der`'s key: `sha256` applied to its
    /// [`subject_public_key_info`]. `None` when that cannot be found.
    pub fn of_certificate(cert_der: &[u8], sha256: impl FnOnce(&[u8]) -> [u8; 32]) -> Option<Self> {
        subject_public_key_info(cert_der).map(|spki| Self(sha256(spki)))
    }

    /// The digest the pin is, for a caller that puts it on the wire rather
    /// than in text: the proxy's policy frame carries pins as 32 bytes each,
    /// since a browser has no flag to read.
    pub fn sha256(&self) -> [u8; 32] {
        self.0
    }
}

/// The prefix a pin is written with.
const PIN_PREFIX: &str = "sha256//";

/// The RFC 4648 section 4 alphabet.
const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `bytes` in base64 (RFC 4648 section 4, with its `=` padding): a pin's
/// digest, and the proxy's hashes of the page's inline script and style for
/// its Content-Security-Policy, which it computes at build time (D-2,
/// `docs/audit/2026-10-30-full-review/`). The one encoder in the tree.
#[must_use]
pub fn base64(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..=chunk.len() {
            let index = usize::try_from((n >> (18 - 6 * i)) & 0x3f).unwrap_or(0);
            text.push(char::from(BASE64[index]));
        }
    }
    while !text.len().is_multiple_of(4) {
        text.push('=');
    }
    text
}

impl std::fmt::Display for Pin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(PIN_PREFIX)?;
        // 32 bytes are ten whole 3-byte groups and two bytes over, which is
        // 43 characters and one `=`.
        f.write_str(&base64(&self.0))
    }
}

impl std::fmt::Debug for Pin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pin({self})")
    }
}

/// Why a string is not a pin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinParseError;

impl std::fmt::Display for PinParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "a pin is `sha256//` followed by the base64 (RFC 4648) of a SHA-256 digest, 44 characters ending in `=`",
        )
    }
}

impl std::error::Error for PinParseError {}

impl std::str::FromStr for Pin {
    type Err = PinParseError;

    /// Strict: the exact prefix, 43 characters of the standard alphabet and
    /// one `=`, and the two bits the last character carries past the digest
    /// zero, so every pin has exactly one spelling.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let body = text.strip_prefix(PIN_PREFIX).ok_or(PinParseError)?;
        let body = body.as_bytes();
        if body.len() != 44 || body[43] != b'=' {
            return Err(PinParseError);
        }
        let mut bits: u64 = 0;
        let mut held = 0u32;
        let mut out = [0u8; 32];
        let mut n = 0;
        for &c in &body[..43] {
            let value = BASE64.iter().position(|&a| a == c).ok_or(PinParseError)?;
            bits = (bits << 6) | u64::try_from(value).map_err(|_| PinParseError)?;
            held += 6;
            if held >= 8 {
                held -= 8;
                let byte = u8::try_from((bits >> held) & 0xff).map_err(|_| PinParseError)?;
                *out.get_mut(n).ok_or(PinParseError)? = byte;
                n += 1;
            }
        }
        // 43 characters are 258 bits: 32 bytes and two bits that must be 0.
        if n != 32 || held != 2 || bits & 0b11 != 0 {
            return Err(PinParseError);
        }
        Ok(Self(out))
    }
}

/// Where the parts of a tbsCertificate this crate reads begin.
struct Tbs {
    /// Offset of the validity element's tag.
    validity: usize,
    /// Offset of the subjectPublicKeyInfo element's tag, which has been
    /// checked to be a SEQUENCE.
    spki: usize,
    /// Offset one past the declared end of the tbsCertificate.
    end: usize,
}

/// The walk every reader here shares, verified against RFC 5280 section 4.1
/// as described on [`subject_public_key`]: to the start of the validity and
/// the subjectPublicKeyInfo, stepping over the other fields by tag and length.
fn locate(cert_der: &[u8]) -> Option<Tbs> {
    let mut pos = 0;

    // Certificate ::= SEQUENCE
    der_expect_tag(cert_der, &mut pos, TAG_SEQUENCE)?;
    let cert_len = der_read_length(cert_der, &mut pos)?;
    // A certificate that says it is longer than the bytes we hold was
    // truncated on the way in; do not go looking for a key inside it.
    let cert_end = pos.checked_add(cert_len)?;
    if cert_end > cert_der.len() {
        return None;
    }

    // tbsCertificate ::= SEQUENCE. Every bound below is taken from its
    // declared length, so a certificate claiming more tbsCertificate than
    // arrived is refused here rather than read past the end later.
    der_expect_tag(cert_der, &mut pos, TAG_SEQUENCE)?;
    let tbs_len = der_read_length(cert_der, &mut pos)?;
    let tbs_end = pos.checked_add(tbs_len)?;
    // Inside the Certificate, not merely inside the bytes (PX-11).
    if tbs_end > cert_end {
        return None;
    }

    // version [0] EXPLICIT, DEFAULT v1: absent from a v1 certificate.
    if cert_der.get(pos) == Some(&TAG_VERSION) {
        pos += 1;
        let len = der_read_length(cert_der, &mut pos)?;
        pos = der_advance(pos, len, tbs_end)?;
    }

    // serialNumber, signature, issuer, validity, subject: skipped by tag and
    // length, their contents never read here. The fourth is the validity.
    let mut validity = 0;
    for field in 0..5 {
        if pos >= tbs_end {
            return None;
        }
        if field == 3 {
            validity = pos;
        }
        // Any one-octet tag; the high-tag-number form (X.690 8.1.2.4), whose
        // number follows in octets of its own, is none of these fields'
        // (PX-53).
        if cert_der.get(pos)? & 0x1F == 0x1F {
            return None;
        }
        pos += 1;
        let len = der_read_length(cert_der, &mut pos)?;
        pos = der_advance(pos, len, tbs_end)?;
    }

    if pos >= tbs_end || cert_der.get(pos) != Some(&TAG_SEQUENCE) {
        return None;
    }
    Some(Tbs {
        validity,
        spki: pos,
        end: tbs_end,
    })
}

/// The whole element (tag, length and contents) starting at `start`, which
/// must end by `end`.
fn element(data: &[u8], start: usize, end: usize) -> Option<&[u8]> {
    let mut pos = start.checked_add(1)?;
    let len = der_read_length(data, &mut pos)?;
    let stop = der_advance(pos, len, end)?;
    data.get(start..stop)
}

/// UTCTime (0x17) `YYMMDDHHMMSSZ` or GeneralizedTime (0x18)
/// `YYYYMMDDHHMMSSZ`, as RFC 5280 section 4.1.2.5 allows them, in seconds
/// since the Unix epoch.
fn parse_time(tag: u8, text: &[u8]) -> Option<u64> {
    let digits = |range: std::ops::Range<usize>| -> Option<u64> {
        let part = text.get(range)?;
        part.iter().try_fold(0u64, |acc, &c| {
            c.is_ascii_digit().then(|| acc * 10 + u64::from(c - b'0'))
        })
    };
    let (year, rest) = match (tag, text.len()) {
        (TAG_UTC_TIME, 13) => {
            let yy = digits(0..2)?;
            (if yy >= 50 { 1900 + yy } else { 2000 + yy }, 2)
        }
        (TAG_GENERALIZED_TIME, 15) => (digits(0..4)?, 4),
        _ => return None,
    };
    if text.last() != Some(&b'Z') {
        return None;
    }
    let month = digits(rest..rest + 2)?;
    let day = digits(rest + 2..rest + 4)?;
    let hour = digits(rest + 4..rest + 6)?;
    let minute = digits(rest + 6..rest + 8)?;
    let second = digits(rest + 8..rest + 10)?;
    let leap = is_leap(year);
    let month_days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let days_in_month = *month_days.get(usize::try_from(month.checked_sub(1)?).ok()?)?;
    if year < 1970 || day == 0 || day > days_in_month || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    // Days from 1970-01-01 to the start of `year`, then of `month`.
    let mut days = (1970..year)
        .map(|y| if is_leap(y) { 366 } else { 365 })
        .sum::<u64>();
    days += month_days
        .iter()
        .take(usize::try_from(month - 1).ok()?)
        .sum::<u64>();
    days += day - 1;
    Some(((days * 24 + hour) * 60 + minute) * 60 + second)
}

/// Whether `year` has a 29 February (the Gregorian rule).
fn is_leap(year: u64) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

/// Universal UTCTime.
const TAG_UTC_TIME: u8 = 0x17;

/// Universal GeneralizedTime.
const TAG_GENERALIZED_TIME: u8 = 0x18;

/// Universal INTEGER, primitive.
const TAG_INTEGER: u8 = 0x02;

/// Universal SEQUENCE, constructed.
const TAG_SEQUENCE: u8 = 0x30;
/// Universal BIT STRING, primitive.
const TAG_BIT_STRING: u8 = 0x03;
/// Context-specific [0], constructed: the EXPLICIT version of a v2/v3
/// tbsCertificate.
const TAG_VERSION: u8 = 0xA0;

/// Step `pos` over `len` content bytes, refusing a length that runs past
/// `end` or off the end of a `usize`.
fn der_advance(pos: usize, len: usize, end: usize) -> Option<usize> {
    let next = pos.checked_add(len)?;
    (next <= end).then_some(next)
}

/// The value of the non-negative INTEGER at `pos`, which must end by
/// `end`, as big-endian octets: its contents less the zero octet DER puts
/// in front of a value whose top bit is set (X.690 8.3.2, 8.3.3), and empty
/// for zero. Leaves `pos` past the element. `None` for an empty INTEGER, a
/// negative one, or one with a leading octet DER would not write.
fn der_unsigned_integer<'a>(data: &'a [u8], pos: &mut usize, end: usize) -> Option<&'a [u8]> {
    der_expect_tag(data, pos, TAG_INTEGER)?;
    let len = der_read_length(data, pos)?;
    let stop = der_advance(*pos, len, end)?;
    let contents = data.get(*pos..stop)?;
    *pos = stop;
    match contents {
        // 8.3.1: "one or more octets".
        [] => None,
        // 8.3.3: the first octet's bit 8 is the sign.
        [first, ..] if first & 0x80 != 0 => None,
        // 8.3.2: the first octet's bits and the second's bit 8 are not all
        // zero.
        [0, second, ..] if second & 0x80 == 0 => None,
        [0, value @ ..] => Some(value),
        value => Some(value),
    }
}

/// Consume the tag at `pos` when it is `expected`, leaving `pos` alone
/// otherwise.
fn der_expect_tag(data: &[u8], pos: &mut usize, expected: u8) -> Option<()> {
    if data.get(*pos) != Some(&expected) {
        return None;
    }
    *pos += 1;
    Some(())
}

/// Read a tag's length field and leave `pos` at its contents.
///
/// The short form is one octet below 0x80; the long form's first octet
/// counts the big-endian octets that follow, as few as carry the length. The length octet is consumed
/// before any refusal below, which is what both call sites and their tests
/// expect.
fn der_read_length(data: &[u8], pos: &mut usize) -> Option<usize> {
    let first = *data.get(*pos)?;
    *pos += 1;
    if first & 0x80 == 0 {
        return Some(first as usize);
    }
    let count = (first & 0x7F) as usize;
    // More length octets than a usize holds cannot name a length we could
    // ever satisfy, whatever their value: a 9-octet length that fits only
    // because it is padded with zeros is not one a certificate we can hold
    // needs, and DER would not encode it that way either. No octets at all
    // is BER's indefinite form, which DER forbids (X.690 10.1).
    if count == 0 || count > core::mem::size_of::<usize>() || pos.checked_add(count)? > data.len() {
        return None;
    }
    // The fewest octets, as X.690 10.1 wants: no leading zero, and a long
    // form only for a length the short one cannot carry (PX-12).
    if data.get(*pos) == Some(&0) {
        return None;
    }
    let mut len = 0usize;
    for _ in 0..count {
        len = len
            .checked_mul(256)?
            .checked_add(*data.get(*pos)? as usize)?;
        *pos += 1;
    }
    (len >= 0x80).then_some(len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// RFC 4648 section 10's test vectors, every remainder of three.
    #[test]
    fn base64_is_rfc_4648s() {
        for (bytes, text) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (b"fooba", "Zm9vYmE="),
            (b"foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(bytes), text, "{bytes:?}");
        }
        assert_eq!(
            base64(&[0xFB, 0xFF]),
            "+/8=",
            "the two characters past the alphanumerics"
        );
    }

    #[test]
    fn expect_tag_advances_on_a_match() {
        let mut pos = 0;
        assert_eq!(der_expect_tag(&[0x30, 0x00], &mut pos, 0x30), Some(()));
        assert_eq!(pos, 1);
    }

    #[test]
    fn expect_tag_fails_on_a_mismatch_without_moving() {
        let mut pos = 0;
        assert_eq!(der_expect_tag(&[0x31], &mut pos, 0x30), None);
        assert_eq!(pos, 0);
        let mut pos = 1;
        assert_eq!(der_expect_tag(&[0x30, 0x00], &mut pos, 0x30), None);
        assert_eq!(pos, 1);
    }

    #[test]
    fn expect_tag_fails_at_end_of_input() {
        let mut pos = 1;
        assert_eq!(der_expect_tag(&[0x30], &mut pos, 0x30), None);
        assert_eq!(pos, 1);
        let mut pos = 0;
        assert_eq!(der_expect_tag(&[], &mut pos, 0x30), None);
        let mut pos = 5;
        assert_eq!(der_expect_tag(&[0x30], &mut pos, 0x30), None);
    }

    #[test]
    fn short_form_length_is_one_byte() {
        for b in 0u8..0x80 {
            let mut pos = 0;
            assert_eq!(der_read_length(&[b], &mut pos), Some(b as usize));
            assert_eq!(pos, 1);
        }
    }

    #[test]
    fn long_form_length_is_big_endian() {
        let mut pos = 0;
        assert_eq!(der_read_length(&[0x81, 0x80], &mut pos), Some(128));
        assert_eq!(pos, 2);
        let mut pos = 0;
        assert_eq!(der_read_length(&[0x81, 0xff], &mut pos), Some(0xff));
        assert_eq!(pos, 2);
        let mut pos = 0;
        assert_eq!(der_read_length(&[0x82, 0x03, 0x05], &mut pos), Some(0x0305));
        assert_eq!(pos, 3);
        let mut pos = 0;
        assert_eq!(
            der_read_length(&[0x83, 0x01, 0x02, 0x03], &mut pos),
            Some(0x0001_0203)
        );
        assert_eq!(pos, 4);
    }

    #[test]
    fn a_length_der_would_not_encode_is_none() {
        // PX-12 (inventory 2026-10-17): X.690 10.1 wants the definite form in
        // the fewest octets. 0x80 is BER's indefinite form, which this test
        // pinned as reading zero until then; a long form under 128, or one
        // with a leading zero octet, is a length that has a shorter spelling.
        for input in [
            &[0x80][..],
            &[0x81, 0x05],
            &[0x81, 0x7f],
            &[0x82, 0x00, 0x05],
            &[0x82, 0x00, 0x80],
        ] {
            let mut pos = 0;
            assert_eq!(der_read_length(input, &mut pos), None, "{input:02x?}");
        }
    }

    #[test]
    fn long_form_truncated_is_none() {
        let mut pos = 0;
        assert_eq!(der_read_length(&[0x82, 0x01], &mut pos), None);
        assert_eq!(pos, 1, "the length byte is consumed before the check");
        let mut pos = 0;
        assert_eq!(der_read_length(&[0x82, 0x03], &mut pos), None);
    }

    #[test]
    fn length_at_end_of_input_is_none() {
        let mut pos = 0;
        assert_eq!(der_read_length(&[], &mut pos), None);
        let mut pos = 3;
        assert_eq!(der_read_length(&[1, 2, 3], &mut pos), None);
        let mut pos = 1;
        assert_eq!(der_read_length(&[0x01], &mut pos), None);
    }

    #[test]
    fn eight_byte_length_fills_usize() {
        let mut pos = 0;
        let input = [0x88, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
        assert_eq!(der_read_length(&input, &mut pos), Some(usize::MAX));
        assert_eq!(pos, 9);
    }

    #[test]
    fn nine_byte_length_is_none_however_it_is_padded() {
        // `len << 8` used to discard the bits above usize, so a 9-byte
        // length of 0x01_00..00 read as 0. Checked arithmetic catches that
        // one but still accepts a zero-padded 9-byte length; the remo-proxy
        // copy refused the count outright, which is the stricter reading and
        // what is kept here.
        let mut pos = 0;
        assert_eq!(
            der_read_length(&[0x89, 0x01, 0, 0, 0, 0, 0, 0, 0, 0], &mut pos),
            None
        );
        assert_eq!(pos, 1, "the length byte is consumed before the check");
        let mut pos = 0;
        assert_eq!(
            der_read_length(&[0x89, 0, 0, 0, 0, 0, 0, 0, 0, 0x05], &mut pos),
            None
        );
    }

    #[test]
    fn advance_stops_at_the_declared_end() {
        assert_eq!(der_advance(2, 3, 5), Some(5));
        assert_eq!(der_advance(2, 4, 5), None);
        assert_eq!(der_advance(2, usize::MAX, usize::MAX), None);
    }

    #[test]
    fn a_pin_gives_back_the_digest_it_was_made_from() {
        let digest = [7u8; 32];
        assert_eq!(Pin::from_sha256(digest).sha256(), digest);
    }

    proptest! {
        #[test]
        fn sha256_round_trips_through_text(digest in proptest::array::uniform32(any::<u8>())) {
            let pin = Pin::from_sha256(digest);
            let text = pin.to_string();
            prop_assert_eq!(text.parse::<Pin>().unwrap().sha256(), digest);
        }
    }

    proptest! {
        #[test]
        fn read_length_never_panics_and_never_overruns(
            data in prop::collection::vec(any::<u8>(), 0..256),
            start in 0usize..260,
        ) {
            let mut pos = start;
            let result = der_read_length(&data, &mut pos);
            prop_assert!(pos <= data.len().max(start));
            if result.is_some() {
                let first = data[start];
                let count = if first & 0x80 == 0 { 0 } else { (first & 0x7f) as usize };
                prop_assert_eq!(pos, start + 1 + count);
            }
        }

        #[test]
        fn expect_tag_never_panics(
            data in prop::collection::vec(any::<u8>(), 0..8),
            start in 0usize..10,
            tag in any::<u8>(),
        ) {
            let mut pos = start;
            let result = der_expect_tag(&data, &mut pos, tag);
            prop_assert_eq!(result.is_some(), start < data.len() && data[start] == tag);
            prop_assert_eq!(pos, if result.is_some() { start + 1 } else { start });
        }

        #[test]
        fn advance_never_leaves_the_declared_end(
            pos in any::<usize>(),
            len in any::<usize>(),
            end in any::<usize>(),
        ) {
            if let Some(next) = der_advance(pos, len, end) {
                prop_assert!(next <= end);
                prop_assert_eq!(next, pos + len);
            }
        }
    }
}
