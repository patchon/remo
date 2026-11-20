//! The browser's AES-GCM as ring does it, for tests that run natively and
//! may not name a crypto crate, which the wasm's may not (feature
//! `testing`, never for a binary). It opens a [`Sealed`] record with the
//! nonce and the additional data the framer made for it, as the page hands
//! them to the Web Cryptography API, so a test of the page's pipeline sees
//! what the browser would give it.

use super::{ReadKey, Sealed};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_128_GCM, AES_256_GCM};

/// What the browser's AES-GCM opens `sealed` to under `key`: the plaintext,
/// or `None` where its tag does not check out, as the Web Cryptography API
/// rejects such a decrypt (W3C, "AES-GCM", the decrypt operation's
/// OperationError). `key` must be the one `sealed` was cut under; any other
/// opens nothing, as it would in the browser.
pub fn open(key: &ReadKey, sealed: &Sealed) -> Option<Vec<u8>> {
    if key.id() != sealed.key() {
        return None;
    }
    let algorithm = match key.key().len() {
        16 => &AES_128_GCM,
        32 => &AES_256_GCM,
        _ => return None,
    };
    // The version changes nothing here: the nonce and the additional data
    // are the framer's, made as the version has them.
    let key = LessSafeKey::new(UnboundKey::new(algorithm, key.key()).ok()?);
    let mut data = sealed.ciphertext().to_vec();
    let plain = key
        .open_in_place(
            Nonce::assume_unique_for_key(*sealed.nonce()),
            Aad::from(sealed.additional_data()),
            &mut data,
        )
        .ok()?
        .len();
    data.truncate(plain);
    Some(data)
}
