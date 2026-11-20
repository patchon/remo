//! The browser's own AES-GCM through the Web Cryptography API (W3C, "Web
//! Cryptography Level 2", the AES-GCM algorithm), as the opener of the
//! server's records (`ahead.rs`), which the browser runs in its native code
//! where ring decrypts in software on wasm32
//! (`docs/design/2026-11-20-records-decrypted-by-the-browser.md`).
//!
//! Each key rustls installs is imported as a non-extractable key for
//! decryption alone, and the page's copy of its bytes is wiped as soon as
//! the import has taken its own. A record's decrypt starts as it is cut,
//! once its key's import has settled, and otherwise as soon as it has.

use crate::ahead::{Opener, Opening};
use js_sys::{Array, ArrayBuffer, Promise, Uint8Array};
use remo_tls::web::{KeyId, ReadKey, Sealed};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{AesGcmParams, CryptoKey, SubtleCrypto};

/// The keys kept: the one rustls reads with, and the one before it, whose
/// records may still be on their way when a KeyUpdate installs the next.
const KEYS_KEPT: usize = 2;

/// AES-GCM's tag, in bits (RFC 5116 sections 5.1 and 5.2: 16 octets), as
/// the Web Cryptography API's `tagLength` takes it.
const TAG_BITS: u8 = 128;

/// The longest additional data a record has: TLS 1.2's 13 bytes (RFC 5246
/// section 6.2.3.3); TLS 1.3's is its 5-byte header.
const AAD_MAX: usize = 13;

/// A key being imported, or imported.
struct Imported {
    id: KeyId,
    /// The import, for a record cut before it has settled.
    import: Promise,
    /// The key, once the import has settled.
    key: Rc<RefCell<Option<CryptoKey>>>,
}

/// The page's Web Cryptography API.
pub struct WebCrypto {
    /// None where the page has none: outside a secure context, which the
    /// page refuses to connect from in any case (`wsUrlFor`).
    subtle: Option<SubtleCrypto>,
    keys: Vec<Imported>,
}

impl WebCrypto {
    /// The page's window's.
    pub fn new() -> Self {
        Self {
            subtle: web_sys::window()
                .and_then(|window| window.crypto().ok())
                .map(|crypto| crypto.subtle()),
            keys: Vec::new(),
        }
    }
}

impl WebCrypto {
    /// Whether the key `id`'s import has settled with a key, after which a
    /// record's decrypt starts as it is cut.
    pub fn key_ready(&self, id: KeyId) -> bool {
        self.keys
            .iter()
            .any(|k| k.id == id && k.key.borrow().is_some())
    }
}

impl Default for WebCrypto {
    fn default() -> Self {
        Self::new()
    }
}

impl Opener for WebCrypto {
    fn import(&mut self, key: &ReadKey) -> bool {
        let Some(subtle) = &self.subtle else {
            return false;
        };
        let raw = Uint8Array::from(key.key());
        let usages = Array::of1(&JsValue::from_str("decrypt"));
        let import = subtle.import_key_with_str("raw", &raw, "AES-GCM", false, &usages);
        // importKey takes its own copy of the bytes before it returns ("get
        // a copy of the bytes held by the keyData parameter"), so the
        // page's goes at once; the key's own wipes itself when let go.
        raw.fill(0, 0, raw.length());
        let Ok(import) = import else {
            return false;
        };
        let slot: Rc<RefCell<Option<CryptoKey>>> = Rc::default();
        let settled = JsFuture::from(import.clone());
        let fill = Rc::clone(&slot);
        // A refused import leaves the slot empty, and every decrypt that
        // waits for it fails with it: those records are ring's.
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(key) = settled.await {
                *fill.borrow_mut() = key.dyn_into::<CryptoKey>().ok();
            }
        });
        self.keys.push(Imported {
            id: key.id(),
            import,
            key: slot,
        });
        if self.keys.len() > KEYS_KEPT {
            self.keys.remove(0);
        }
        true
    }

    fn open(&mut self, sealed: &Sealed) -> Option<Opening> {
        let subtle = self.subtle.clone()?;
        let imported = self.keys.iter().find(|k| k.id == sealed.key())?;
        let ready = imported.key.borrow().clone();
        if let Some(key) = ready {
            // decrypt takes its own copies of the nonce, the additional data
            // and the ciphertext before it returns ("normalize an
            // algorithm"; "get a copy of the bytes held by the data
            // parameter"), so it is handed views of this memory, made with
            // nothing allocated between them and the call, which leaves the
            // views whole: three copies and three buffers fewer a record,
            // where Windows sends a record a websocket message.
            let mut nonce = *sealed.nonce();
            let mut aad = [0u8; AAD_MAX];
            let aad = aad.get_mut(..sealed.additional_data().len())?;
            aad.copy_from_slice(sealed.additional_data());
            let params = AesGcmParams::new_with_u8_slice("AES-GCM", &mut nonce);
            params.set_additional_data_u8_slice(aad);
            params.set_tag_length(TAG_BITS);
            let decrypt = subtle
                .decrypt_with_object_and_u8_array(&params, &key, sealed.ciphertext())
                .ok()?;
            let decrypted = JsFuture::from(decrypt);
            return Some(Box::pin(async move { plaintext(decrypted.await) }));
        }
        // The key is still being imported: the decrypt runs once it is, so
        // what it is handed must outlive this call and is copied out.
        let params =
            AesGcmParams::new_with_u8_array("AES-GCM", &Uint8Array::from(&sealed.nonce()[..]));
        params.set_additional_data_u8_array(&Uint8Array::from(sealed.additional_data()));
        params.set_tag_length(TAG_BITS);
        let data = Uint8Array::from(sealed.ciphertext());
        let import = JsFuture::from(imported.import.clone());
        Some(Box::pin(async move {
            let key = import.await.ok()?.dyn_into::<CryptoKey>().ok()?;
            let decrypt = subtle
                .decrypt_with_object_and_js_u8_array(&params, &key, &data)
                .ok()?;
            plaintext(JsFuture::from(decrypt).await)
        }))
    }
}

/// The plaintext a decrypt resolved with, or `None` where it was refused:
/// an `OperationError` for a tag that does not check out.
fn plaintext(decrypted: Result<JsValue, JsValue>) -> Option<Vec<u8>> {
    let buffer = decrypted.ok()?.dyn_into::<ArrayBuffer>().ok()?;
    Some(Uint8Array::new(&buffer).to_vec())
}
