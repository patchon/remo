//! The terminal server's licensing certificate, a SERVER_CERTIFICATE
//! (MS-RDPBCGR 2.2.1.4.3.1), whose RSA key the premaster secret is encrypted
//! with (MS-RDPELE 5.1.1.1).
//!
//! **What this certificate says is trusted for nothing.** The server is the
//! one TLS verified, under the connection's own policy and before a byte of
//! this came, and what is encrypted with this key goes to that server inside
//! that TLS. Of the two kinds:
//!
//! - A proprietary certificate, which a server has until a licence server
//!   has given it another, is verified as MS-RDPBCGR 5.3.3.1.3 has it, and
//!   refused when it does not verify (MS-RDPELE 3.3.5.1). Its signing key is
//!   printed in the specification, the private half included, so this finds
//!   a damaged certificate and never a forged one.
//! - An X.509 chain is read for its last certificate, the terminal server's.
//!   Neither specification says what its root is to be held to, and there is
//!   nothing: the chain is the licence server's own, and self-signed where
//!   that was never activated (MS-RDPELE 2.2.1.4.2).

use md5::{Digest, Md5};

use super::keys::raw_rsa;
use super::wire::Reader;
use crate::error::RdpError;
use crate::protocol::spki;

/// `dwVersion`'s two values, in its low 31 bits; the top one says that the
/// certificate is temporary, which changes nothing of how it is read.
const CERT_CHAIN_VERSION_1: u32 = 1;
const CERT_CHAIN_VERSION_2: u32 = 2;

/// What a chain holds: the licence server's certificate and the terminal
/// server's, and at most 200 (MS-RDPELE 2.2.1.4.2).
const CHAIN_LEN: std::ops::RangeInclusive<u32> = 2..=200;

/// The Terminal Services Signing Key's public half (MS-RDPBCGR 5.3.3.1.1),
/// its modulus little-endian as the specification prints it.
const SIGNING_MODULUS: [u8; 64] = [
    0x3d, 0x3a, 0x5e, 0xbd, 0x72, 0x43, 0x3e, 0xc9, 0x4d, 0xbb, 0xc1, 0x1e, 0x4a, 0xba, 0x5f, 0xcb,
    0x3e, 0x88, 0x20, 0x87, 0xef, 0xf5, 0xc1, 0xe2, 0xd7, 0xb7, 0x6b, 0x9a, 0xf2, 0x52, 0x45, 0x95,
    0xce, 0x63, 0x65, 0x6b, 0x58, 0x3a, 0xfe, 0xef, 0x7c, 0xe7, 0xbf, 0xfe, 0x3d, 0xf6, 0x5c, 0x7d,
    0x6c, 0x5e, 0x06, 0x09, 0x1a, 0xf5, 0x61, 0xbb, 0x20, 0x93, 0x09, 0x5f, 0x05, 0x6d, 0xea, 0x87,
];
const SIGNING_EXPONENT: u64 = 0xc088_7b5b;

/// An RSA public key, its modulus big-endian.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ServerKey {
    pub(super) modulus: Vec<u8>,
    pub(super) exponent: u64,
    /// What it came in, for the log.
    pub(super) kind: &'static str,
}

impl ServerKey {
    /// The key of `certificate`.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] where there is none to be had: the caller then
    /// tells the server so (MS-RDPELE 3.3.5.1).
    pub(super) fn of(certificate: &[u8]) -> Result<Self, RdpError> {
        if certificate.is_empty() {
            // Allowed where RDP's own encryption protects the connection,
            // whose certificate is then the one to use (MS-RDPELE 2.2.2.1).
            // This client connects by TLS alone and is sent none.
            return Err(refused("the server sent none"));
        }
        let mut r = Reader::new(certificate);
        match r.u32("the licensing certificate")? & 0x7FFF_FFFF {
            CERT_CHAIN_VERSION_1 => proprietary(certificate),
            CERT_CHAIN_VERSION_2 => chain(&mut r),
            other => Err(refused(&format!("its version is {other}"))),
        }
    }
}

fn refused(why: &str) -> RdpError {
    RdpError::Protocol(format!("licensing: no usable licensing certificate: {why}"))
}

/// The last certificate of an X.509 chain, which is the terminal server's,
/// after the chain's version.
fn chain(r: &mut Reader<'_>) -> Result<ServerKey, RdpError> {
    let count = r.u32("the certificate chain")?;
    if !CHAIN_LEN.contains(&count) {
        return Err(refused(&format!("a chain of {count} certificates")));
    }
    let mut last = &[][..];
    for _ in 0..count {
        last = r.counted("a certificate of the chain")?;
    }
    let key = spki::subject_public_key(last);
    let (modulus, exponent) = key
        .as_deref()
        .and_then(spki::rsa_key)
        .ok_or_else(|| refused("the last of its chain has no RSA key"))?;
    Ok(ServerKey {
        modulus: modulus.to_vec(),
        exponent,
        kind: "an X.509",
    })
}

/// A PROPRIETARYSERVERCERTIFICATE (MS-RDPBCGR 2.2.1.4.3.1.1), verified by
/// 5.3.3.1.3: its signature, opened with the signing key, holds the MD5 of
/// all before it.
fn proprietary(certificate: &[u8]) -> Result<ServerKey, RdpError> {
    const WHAT: &str = "the proprietary certificate";
    let mut r = Reader::new(certificate);
    r.take(12, WHAT)?; // dwVersion, dwSigAlgId and dwKeyAlgId
    let key = r.blob(WHAT)?;
    let signed = &certificate[..certificate.len() - r.left()];
    let signature = r.blob(WHAT)?;

    // 64 octets, and the zeros that follow every such field.
    let Some((signature, _)) = signature.split_at_checked(64) else {
        return Err(refused("its signature is cut short"));
    };
    let mut modulus = SIGNING_MODULUS;
    modulus.reverse();
    let mut expected = [0xFF; 64];
    expected[..16].copy_from_slice(&Md5::digest(signed));
    expected[16] = 0;
    expected[62] = 1;
    expected[63] = 0;
    if raw_rsa(signature, &modulus, SIGNING_EXPONENT).as_deref() != Some(&expected[..]) {
        return Err(refused("its signature does not verify"));
    }
    rsa1_key(key)
}

/// An RSA_PUBLIC_KEY (2.2.1.4.3.1.1.1), whose modulus is little-endian and
/// has eight zero octets after it.
fn rsa1_key(key: &[u8]) -> Result<ServerKey, RdpError> {
    const WHAT: &str = "the proprietary certificate's key";
    let mut r = Reader::new(key);
    if r.take(4, WHAT)? != b"RSA1" {
        return Err(refused("its key is no RSA key"));
    }
    let len = r.u32(WHAT)?;
    r.take(8, WHAT)?; // bitlen and datalen, which keylen says again
    let exponent = u64::from(r.u32(WHAT)?);
    let field = r.take(usize::try_from(len).unwrap_or(usize::MAX), WHAT)?;
    let modulus: Vec<u8> = field
        .iter()
        .rev()
        .copied()
        .skip_while(|&b| b == 0)
        .collect();
    Ok(ServerKey {
        modulus,
        exponent,
        kind: "a proprietary",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// The certificate of MS-RDPBCGR 4.1.4's annotated dump.
    const PROPRIETARY: &[u8] = include_bytes!("spec/proprietary_certificate.bin");

    /// The chain of the Server License Request in MS-RDPELE 4.1, at its
    /// place in the dump: the BLOB's own length says where it ends.
    fn x509() -> &'static [u8] {
        let request = include_bytes!("spec/server_license_request.bin");
        &request[0x70..0x70 + 0x0812]
    }

    fn reason(certificate: &[u8]) -> String {
        ServerKey::of(certificate).unwrap_err().to_string()
    }

    #[test]
    fn a_proprietary_certificate_gives_its_key_the_right_way_round() {
        let key = ServerKey::of(PROPRIETARY).unwrap();
        assert_eq!(key.kind, "a proprietary");
        assert_eq!(key.modulus.len(), 64);
        assert_eq!(key.modulus[..4], [0xbc, 0x12, 0x56, 0x26]);
        assert_eq!(key.modulus[60..], [0xba, 0xfe, 0x81, 0xcb]);
        assert_eq!(key.exponent, 65537);
    }

    #[test]
    fn a_proprietary_certificate_changed_anywhere_it_is_signed_is_refused() {
        // The algorithm, the key's type, the exponent, the modulus, the zeros
        // after it, and the signature's first and last octets.
        for at in [4, 8, 12, 32, 40, 107, 112, 175] {
            let mut altered = PROPRIETARY.to_vec();
            altered[at] ^= 1;
            assert_eq!(
                reason(&altered),
                "Protocol error: licensing: no usable licensing certificate: its signature does not verify",
                "octet {at}"
            );
        }
    }

    #[test]
    fn a_temporary_certificate_is_read_as_a_permanent_one() {
        let mut temporary = x509().to_vec();
        assert_eq!(temporary[3], 0x80, "the example's is temporary");
        let key = ServerKey::of(&temporary).unwrap();
        temporary[3] = 0;
        assert_eq!(ServerKey::of(&temporary).unwrap(), key);
    }

    #[test]
    fn the_last_certificate_of_a_chain_is_the_servers() {
        let key = ServerKey::of(x509()).unwrap();
        assert_eq!(key.kind, "an X.509");
        assert_eq!(key.modulus.len(), 256);
        assert_eq!(key.exponent, 65537);
        // The licence server's own, first in the chain, has another key.
        let first = spki::subject_public_key(&x509()[12..12 + 757]).unwrap();
        assert_ne!(spki::rsa_key(&first).unwrap().0, key.modulus);
    }

    #[test]
    fn a_certificate_with_no_key_to_be_had_says_why() {
        for (certificate, why) in [
            (vec![], "the server sent none"),
            (vec![3, 0, 0, 0], "its version is 3"),
            (vec![2, 0, 0, 0, 1, 0, 0, 0], "a chain of 1 certificates"),
            (
                vec![2, 0, 0, 0, 201, 0, 0, 0],
                "a chain of 201 certificates",
            ),
            (
                [&[2, 0, 0, 0, 2][..], &[0; 11]].concat(),
                "the last of its chain has no RSA key",
            ),
        ] {
            assert!(
                reason(&certificate).ends_with(why),
                "{}",
                reason(&certificate)
            );
        }
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(
            version in 0u32..4,
            bytes in prop::collection::vec(any::<u8>(), 0..400),
        ) {
            let _ = ServerKey::of(&bytes);
            let _ = ServerKey::of(&[&version.to_le_bytes()[..], &bytes].concat());
        }

        #[test]
        fn a_certificate_cut_short_is_refused(
            cut in any::<prop::sample::Index>(),
            x in any::<bool>(),
        ) {
            // The chain's own padding, 8 + 4 for each certificate, is not
            // read, nor are the zeros after a signature.
            let (whole, read) = if x {
                (x509(), x509().len() - 16)
            } else {
                (PROPRIETARY, PROPRIETARY.len())
            };
            prop_assert!(ServerKey::of(&whole[..cut.index(read)]).is_err());
        }
    }
}
