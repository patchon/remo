//! Browser tests for `webcrypto.rs`: the Web Cryptography API's AES-GCM as
//! the opener of the server's records, which `cargo test` has no browser to
//! run. Held to records whose plaintext another implementation gave, cut by
//! the framer as the page cuts them: RFC 8448's TLS 1.3 records and a TLS
//! 1.2 record sealed by Python's `cryptography`, the same that
//! `remo-tls/src/web/records.rs` holds ring to. The command is in the
//! crate's module docs, under "Browser tests".
#![cfg(target_arch = "wasm32")]

use js_sys::Promise;
use remo_tls::web::{KeyId, Position, Protection, ReadKey, Records, Sealed};
use remo_wasm::ahead::Opener;
use remo_wasm::webcrypto::WebCrypto;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

// RFC 8448 section 3, "Simple 1-RTT Handshake": the server's application
// traffic key and IV, its NewSessionTicket at sequence number 0 and its
// application data at 1, with what each carries (TLS_AES_128_GCM_SHA256).
const RFC8448_KEY: &[&str] = &["9f02283b6c9c07efc26bb9f2ac92e356"];
const RFC8448_IV: &[&str] = &["cf782b88dd83549aadf1e984"];
const RFC8448_TICKET: &[&str] = &[
    "17030300de3a6b8f90414a97d6959c3487680de5134a2b240e6cffac116e95d4",
    "1d6af8f6b580dcf3d11d63c758db289a015940252f55713e061dc13e078891a3",
    "8efbcf5753ad8ef170ad3c7353d16d9da773b9ca7f2b9fa1b6c0d4a3d03f75e0",
    "9c30ba1e62972ac46f75f7b981be63439b2999ce13064615139891d5e4c5b406",
    "f16e3fc181a77ca475840025db2f0a77f81b5ab05b94c01346755f69232c8651",
    "9d86cbeeac87aac347d143f9605d64f650db4d023e70e952ca49fe5137121c74",
    "bc2697687e248746d6df353005f3bce18696129c8153556b3b6c6779b37bf159",
    "85684f",
];
const RFC8448_TICKET_PLAIN: &[&str] = &[
    "040000c90000001efad6aac502000000b22c035d829359ee5ff7af4ec9000000",
    "00262a6494dc486d2c8a34cb33fa90bf1b0070ad3c498883c9367c09a2be785a",
    "bc55cd226097a3a982117283f82a03a143efd3ff5dd36d64e861be7fd61d2827",
    "db279cce145077d454a3664d4e6da4d29ee03725a6a4dafcd0fc67d2aea70529",
    "513e3da2677fa5906c5b3f7d8f92f228bda40dda721470f9fbf297b5aea61764",
    "6fac5c03272e970727c621a79141ef5f7de6505e5bfbc388e93343694093934a",
    "e4d3570008002a000400000400",
];
const RFC8448_APP: &[&str] = &[
    "17030300432e937e11ef4ac740e538ad36005fc4a46932fc3225d05f82aa1b36",
    "e30efaf97d90e6dffc602dcb501a59a8fcc49c4bf2e5f0a21c0047c2abf33254",
    "0dd032e167c2955d",
];
const RFC8448_APP_PLAIN: &[&str] = &[
    "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
    "202122232425262728292a2b2c2d2e2f3031",
];

// A TLS 1.2 record of AES-128-GCM sealed at sequence number 5 by Python's
// `cryptography` (AESGCM), under the key 10..1f, the salt a0a1a2a3 and the
// explicit nonce 5.
const TLS12_KEY: &[&str] = &["101112131415161718191a1b1c1d1e1f"];
const TLS12_SALT: &[&str] = &["a0a1a2a3"];
const TLS12_RECORD: &[&str] = &[
    "17030300460000000000000005e55fbe3841cc5bb65d0e15c46ec10ffd280da8",
    "642dce4d172f4fe1fab973990e9ad7b3719fff34e1d7b2934d5c55482bd453bd",
    "26c02c4a5df996f95a60b7",
];
const TLS12_PLAIN: &[&str] = &[
    "72656d6f3a206120544c5320312e32207265636f7264207365616c6564207769",
    "7468204145532d3132382d47434d",
];

/// The bytes a vector's lines of hex spell.
fn hex(lines: &[&str]) -> Vec<u8> {
    let text = lines.concat();
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

/// `stream`'s records cut by the page's framer under `key`, numbered from
/// `next`.
fn cut(key: &ReadKey, next: u64, stream: &[u8]) -> Vec<Sealed> {
    let mut records = Records::new();
    records.installed(key);
    records.fed(
        0,
        Some(Position {
            key: key.id(),
            next,
        }),
    );
    records.push(stream)
}

fn with_type(mut plain: Vec<u8>, typ: u8) -> Vec<u8> {
    plain.push(typ);
    plain
}

#[wasm_bindgen_test]
async fn the_browser_opens_rfc_8448s_records_before_and_after_its_key_settles() {
    let key = ReadKey::new(
        KeyId::new(0),
        Protection::Tls13,
        &hex(RFC8448_KEY),
        &hex(RFC8448_IV),
    );
    let mut sealed = cut(&key, 0, &[hex(RFC8448_TICKET), hex(RFC8448_APP)].concat());
    let app = sealed.pop().unwrap();
    let ticket = sealed.pop().unwrap();
    let mut browser = WebCrypto::new();
    assert!(
        browser.import(&key),
        "a secure context has the Web Cryptography API"
    );
    // Opened before the import has settled: the decrypt waits for it.
    let opened = browser.open(&ticket).expect("its key is imported").await;
    assert_eq!(opened, Some(with_type(hex(RFC8448_TICKET_PLAIN), 22)));
    // Once the import's own wait has had its turn, a decrypt starts as the
    // record is cut, handed views of the page's memory.
    for _ in 0..10 {
        if browser.key_ready(key.id()) {
            break;
        }
        let _ = JsFuture::from(Promise::resolve(&JsValue::NULL)).await;
    }
    assert!(browser.key_ready(key.id()), "the import settled");
    let opened = browser.open(&app).expect("its key is imported").await;
    assert_eq!(opened, Some(with_type(hex(RFC8448_APP_PLAIN), 23)));
}

#[wasm_bindgen_test]
async fn the_browser_opens_a_tls12_record_another_implementation_sealed() {
    let key = ReadKey::new(
        KeyId::new(0),
        Protection::Tls12,
        &hex(TLS12_KEY),
        &hex(TLS12_SALT),
    );
    let sealed = cut(&key, 5, &hex(TLS12_RECORD)).pop().unwrap();
    let mut browser = WebCrypto::new();
    assert!(browser.import(&key));
    // Before the import settles, and after.
    assert_eq!(
        browser.open(&sealed).expect("its key is imported").await,
        Some(hex(TLS12_PLAIN))
    );
    for _ in 0..10 {
        if browser.key_ready(key.id()) {
            break;
        }
        let _ = JsFuture::from(Promise::resolve(&JsValue::NULL)).await;
    }
    assert!(browser.key_ready(key.id()), "the import settled");
    assert_eq!(
        browser.open(&sealed).expect("its key is imported").await,
        Some(hex(TLS12_PLAIN))
    );
}

/// The Web Cryptography API refuses what does not check out, and the
/// opener says so as `None`, which leaves the record to ring: a record cut
/// under the wrong number, a record changed by a bit, and a key it never
/// imported.
#[wasm_bindgen_test]
async fn what_does_not_check_out_opens_to_nothing() {
    let key = ReadKey::new(
        KeyId::new(0),
        Protection::Tls13,
        &hex(RFC8448_KEY),
        &hex(RFC8448_IV),
    );
    let mut browser = WebCrypto::new();
    assert!(browser.import(&key));
    let numbered_wrong = cut(&key, 2, &hex(RFC8448_APP)).pop().unwrap();
    assert_eq!(browser.open(&numbered_wrong).unwrap().await, None);
    let mut changed = hex(RFC8448_APP);
    let last = changed.len() - 1;
    changed[last] ^= 1;
    let changed = cut(&key, 1, &changed).pop().unwrap();
    assert_eq!(browser.open(&changed).unwrap().await, None);
    let other = ReadKey::new(KeyId::new(1), Protection::Tls13, &[0; 16], &[0; 12]);
    let not_imported = cut(&other, 1, &hex(RFC8448_APP)).pop().unwrap();
    assert!(browser.open(&not_imported).is_none());
}
