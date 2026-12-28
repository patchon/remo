//! The licensing protocol's own cryptography (MS-RDPELE section 5.1): what a
//! licensing message encrypts and signs, over and above the TLS the
//! connection runs in.
//!
//! The algorithms are the specification's, RSA with no padding, MD5, SHA-1
//! and RC4 among them, and none of them protects anything here: the session's
//! TLS does. They are what a server's licensing expects to read.

use md5::{Digest, Md5};
use rsa::traits::PublicKeyParts;
use rsa::{BoxedUint, PublicKey};
use sha1::Sha1;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use crate::error::RdpError;
use crate::protocol::nla::ntlm::Rc4Cipher;

/// The bytes of a client or server random (MS-RDPELE 5.1.1).
pub(super) const RANDOM_LEN: usize = 32;
/// The bytes of the premaster secret (5.1.1).
pub(super) const PREMASTER_LEN: usize = 48;
/// The bytes of a MACData field (2.2.2.4 and on).
pub(super) const MAC_LEN: usize = 16;

/// The two keys both sides derive once a client random and a premaster
/// secret have gone out (5.1.2). Wiped when dropped.
pub(super) struct Keys {
    mac_salt: Zeroizing<[u8; 16]>,
    encryption: Zeroizing<[u8; 16]>,
}

impl Keys {
    /// 5.1.2, step for step.
    pub(super) fn derive(
        premaster: &[u8; PREMASTER_LEN],
        client: &[u8; RANDOM_LEN],
        server: &[u8; RANDOM_LEN],
    ) -> Self {
        let master = salted(premaster, client, server);
        let blob = salted(&master, server, client);
        let mut mac_salt = Zeroizing::new([0u8; 16]);
        mac_salt.copy_from_slice(&blob[..16]);
        let encryption = Zeroizing::new(
            Md5::new()
                .chain_update(&blob[16..32])
                .chain_update(client)
                .chain_update(server)
                .finalize()
                .into(),
        );
        Self {
            mac_salt,
            encryption,
        }
    }

    /// One field encrypted or decrypted (5.1.3, 5.1.4). The key stream
    /// starts over for each field: in the example of 4.5 both fields of one
    /// message are encrypted with its first bytes.
    pub(super) fn crypt(&self, field: &[u8]) -> Vec<u8> {
        Rc4Cipher::new(&self.encryption).process(field)
    }

    /// A MACData field over `data`, which is unencrypted (5.1.5).
    pub(super) fn mac(&self, data: &[u8]) -> [u8; MAC_LEN] {
        // Every caller's data is a message under 64 KiB.
        let len = u32::try_from(data.len()).unwrap_or(u32::MAX);
        let inner = Sha1::new()
            .chain_update(self.mac_salt.as_slice())
            .chain_update([0x36; 40])
            .chain_update(len.to_le_bytes())
            .chain_update(data)
            .finalize();
        Md5::new()
            .chain_update(self.mac_salt.as_slice())
            .chain_update([0x5C; 48])
            .chain_update(inner)
            .finalize()
            .into()
    }

    /// A field of the server's, decrypted and held to its MACData (3.1.5.1).
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] for a MAC that does not match, after which the
    /// client MUST disconnect (3.3.5.9). `what` names the field.
    pub(super) fn open(
        &self,
        field: &[u8],
        mac: &[u8; MAC_LEN],
        what: &str,
    ) -> Result<Zeroizing<Vec<u8>>, RdpError> {
        let plain = Zeroizing::new(self.crypt(field));
        if bool::from(self.mac(&plain).ct_eq(mac)) {
            Ok(plain)
        } else {
            Err(RdpError::Protocol(format!(
                "licensing: the MAC of the server's {what} does not match"
            )))
        }
    }
}

/// `SaltedHash(secret, 'A') + SaltedHash(secret, 'BB') +
/// SaltedHash(secret, 'CCC')` of 5.1.2, where `SaltedHash(S, I) = MD5(S +
/// SHA-1(I + S + first + second))`: the master secret with the client's
/// random first, the session key blob with the server's.
fn salted(secret: &[u8; 48], first: &[u8; 32], second: &[u8; 32]) -> Zeroizing<[u8; 48]> {
    let mut out = Zeroizing::new([0u8; 48]);
    let (parts, _) = out.as_chunks_mut::<16>();
    for (part, label) in parts.iter_mut().zip([&b"A"[..], b"BB", b"CCC"]) {
        let inner = Zeroizing::new(<[u8; 20]>::from(
            Sha1::new()
                .chain_update(label)
                .chain_update(secret)
                .chain_update(first)
                .chain_update(second)
                .finalize(),
        ));
        part.copy_from_slice(
            &Md5::new()
                .chain_update(secret)
                .chain_update(inner.as_slice())
                .finalize(),
        );
    }
    out
}

/// The premaster secret encrypted with the server's RSA key (5.1.1.1): the
/// secret as a little-endian number, the result little-endian too and as
/// long as the modulus (MS-RDPBCGR 5.3.4.1), with the eight zero octets that
/// follow every such field (2.2.1.10.1's `encryptedClientRandom`; the example
/// of MS-RDPELE 4.2 has them).
///
/// `modulus` is big-endian, as a certificate has it.
///
/// # Errors
///
/// [`RdpError::Protocol`] for a key RSA cannot use, the server's.
pub(super) fn encrypt_premaster(
    premaster: &[u8; PREMASTER_LEN],
    modulus: &[u8],
    exponent: u64,
) -> Result<Vec<u8>, RdpError> {
    let mut sealed = raw_rsa(premaster, modulus, exponent).ok_or_else(|| {
        RdpError::Protocol(format!(
            "licensing: the server's licensing certificate has an RSA key of {} bytes this client cannot use",
            modulus.len()
        ))
    })?;
    sealed.extend_from_slice(&[0; 8]);
    Ok(sealed)
}

/// `value ^ exponent mod modulus`, RSA with no padding (MS-RDPBCGR 5.3.4.1
/// and 5.3.3.1.3), the value and the result little-endian, the result as long
/// as the modulus, which is big-endian. `None` for a key RSA cannot use or a
/// value the modulus does not exceed.
///
/// The key may have 512 bits, as Windows XP's and Server 2003's have
/// (MS-RDPELE note 8) and the key proprietary certificates are signed with.
pub(super) fn raw_rsa(value: &[u8], modulus: &[u8], exponent: u64) -> Option<Vec<u8>> {
    let key = PublicKey::new_with_size_limits(
        BoxedUint::from_be_slice_vartime(modulus),
        BoxedUint::from(exponent),
        512..=PublicKey::MAX_SIZE,
    )
    .ok()?;
    let mut big_endian = Zeroizing::new(value.to_vec());
    big_endian.reverse();
    let value = BoxedUint::from_be_slice(&big_endian, key.n_bits_precision()).ok()?;
    let mut out = rsa::hazmat::rsa_encrypt(&key, &value)
        .ok()?
        .to_le_bytes()
        .to_vec();
    out.resize(modulus.len(), 0);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex<const N: usize>(text: &str) -> [u8; N] {
        let bytes: Vec<u8> = (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect();
        bytes.try_into().unwrap()
    }

    /// The randoms of the examples in MS-RDPELE 4.1 and 4.2 and the
    /// premaster secret 4.2 gives. The examples are not one protocol run
    /// (section 4), so no example has the keys they make: these were worked
    /// out from the formulas of 5.1.2 and 5.1.5 by a program of their own.
    fn example() -> Keys {
        Keys::derive(
            &hex("cf7adbcbfb0e1523871c8481ba9d4e15bbd256bdd8f7f316cc353be1934278dd929ae47ae299d473b1aa6f55943bc9bc"),
            &hex("dc73a0c869256b18af0b947aa9a520af8bbc0dcca395b7b9eb815dbe0a109cd8"),
            &hex("84efae20b1d59e36491ae82e0a9989ac49a6474f339b5ab99503a6c6c23c3f61"),
        )
    }

    /// The platform challenge of 4.4: `TEST`, in UTF-16 with its NUL.
    const TEST: [u8; 10] = [0x54, 0, 0x45, 0, 0x53, 0, 0x54, 0, 0, 0];

    #[test]
    fn the_keys_are_the_ones_the_formulas_give() {
        let keys = example();
        assert_eq!(*keys.mac_salt, hex("74cca2098e38f01d3eddf0b495c56968"));
        assert_eq!(*keys.encryption, hex("6e1891432db6e14ce25985fba5c6f36d"));
    }

    #[test]
    fn a_field_is_encrypted_from_the_start_of_the_key_stream_every_time() {
        let keys = example();
        let sealed = hex::<10>("bf9720b954b30c27dc7b");
        assert_eq!(keys.crypt(&TEST), sealed);
        assert_eq!(keys.crypt(&TEST), sealed, "and again the same");
        assert_eq!(keys.crypt(&sealed), TEST);
    }

    #[test]
    fn a_field_opens_only_with_its_own_mac() {
        let keys = example();
        let mac = hex("e452a73830b396466bda2a6dcada4558");
        assert_eq!(keys.mac(&TEST), mac);
        let sealed = keys.crypt(&TEST);
        assert_eq!(*keys.open(&sealed, &mac, "challenge").unwrap(), TEST);

        let mut wrong = mac;
        wrong[15] ^= 1;
        let error = keys.open(&sealed, &wrong, "challenge").unwrap_err();
        assert_eq!(
            error.to_string(),
            "Protocol error: licensing: the MAC of the server's challenge does not match"
        );
        let mut altered = sealed;
        altered[0] ^= 1;
        assert!(keys.open(&altered, &mac, "challenge").is_err());
    }

    /// The premaster secret of 4.2 under the terminal server's key of 4.1,
    /// whose answer another program's modular power gave.
    #[test]
    fn the_premaster_secret_is_rsa_with_no_padding_little_endian() {
        use sha2::{Digest as _, Sha256};
        let request = include_bytes!("spec/server_license_request.bin");
        // The leaf certificate, at its place in the dump.
        let key = crate::protocol::spki::subject_public_key(&request[885..885 + 1277]).unwrap();
        let (modulus, exponent) = crate::protocol::spki::rsa_key(&key).unwrap();
        let premaster = hex("cf7adbcbfb0e1523871c8481ba9d4e15bbd256bdd8f7f316cc353be1934278dd929ae47ae299d473b1aa6f55943bc9bc");
        let sealed = encrypt_premaster(&premaster, modulus, exponent).unwrap();
        assert_eq!(sealed.len(), 256 + 8);
        assert_eq!(sealed[..8], hex::<8>("f3c4da993c1ea026"));
        assert_eq!(sealed[256..], [0; 8]);
        assert_eq!(
            <[u8; 32]>::from(Sha256::digest(&sealed[..256])),
            hex("54c19f9a23191f3aedb61b25e45dcedc97466db0eaf8d29bbe29fbc3692550f0")
        );
    }

    #[test]
    fn a_key_rsa_cannot_use_is_refused_and_named_by_its_size() {
        for (modulus, exponent) in [
            (&[][..], 65537),
            (&[0x01][..], 65537),
            (&[0xFE; 128][..], 65537),
            (&[0xFF; 63][..], 65537),
            (&[0xFF; 128][..], 0),
            (&[0xFF; 128][..], 2),
        ] {
            let error = encrypt_premaster(&[7; 48], modulus, exponent).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("{} bytes", modulus.len())),
                "{error}"
            );
        }
    }
}
