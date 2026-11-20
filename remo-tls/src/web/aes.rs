//! The AES-GCM suites the browser's client offers, ring's with their AEAD
//! wrapped so that a record's decryption can be the browser's own
//! (`docs/design/2026-11-20-records-decrypted-by-the-browser.md`, section 4,
//! steps 1, 4 and 5). A Windows server takes AES-GCM whatever the client
//! offers first, and ring has no AES instructions on wasm32; the Web
//! Cryptography API's AES-GCM runs in the browser's native code.
//!
//! Encryption, the keys' lengths and their extraction stay ring's. What
//! changes is the decrypter rustls makes for each key it installs: it keeps
//! ring's decrypter for that key, and answers a record with the plaintext
//! the browser made of that very record, at that very sequence number under
//! that very key, when one was offered ([`super::Client::offer`]); every
//! other record is ring's, as before. So what rustls is handed is always
//! what AES-GCM, its tag checked, made of the record rustls is reading, by
//! the browser or by ring, and a record that fails both is the
//! bad_record_mac it always was.
//!
//! rustls hands a decrypter its key in the middle of a feed, with no word of
//! which connection it is for, so the client says so for the length of each
//! feed ([`Feeding`]), and a decrypter made outside one is ring's alone.

use super::records::Opened;
use rustls::crypto::cipher::{
    AeadKey, InboundOpaqueMessage, InboundPlainMessage, Iv, KeyBlockShape, MessageDecrypter,
    MessageEncrypter, Tls12AeadAlgorithm, Tls13AeadAlgorithm, UnsupportedOperationError,
};
use rustls::crypto::ring::cipher_suite;
use rustls::{
    CipherSuiteCommon, ConnectionTrafficSecrets, SupportedCipherSuite, Tls12CipherSuite,
    Tls13CipherSuite,
};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use zeroize::Zeroizing;

/// AES-GCM's tag (RFC 5116 sections 5.1 and 5.2).
const TAG: usize = 16;
/// TLS 1.2 GCM's explicit nonce (RFC 5288 section 3).
const EXPLICIT_NONCE: usize = 8;
/// TLS 1.2 GCM's salt, the key block's fixed IV (RFC 5288 section 3).
const SALT: usize = 4;
/// The most plaintext a TLS 1.2 record holds, 2^14 bytes (RFC 5246 section
/// 6.2.1), past which ring's decrypter refuses the record.
const MAX_PLAIN: usize = 1 << 14;
/// The most plaintexts the client keeps unread: a websocket message's
/// records are offered just before it is fed, and taken by its feed, so
/// this is a bound for a server's flood of tiny records, never reached by
/// one that behaves (a message of 65,715 bytes holds at most 3,000 records).
const MAX_OPENED: usize = 4096;

/// A key rustls installed for the server's records, numbered in the order
/// the client's connection installed them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyId(pub(crate) u64);

impl KeyId {
    /// The `n`th key of a connection, for a key known by other means than
    /// rustls's: a test vector's.
    pub const fn new(n: u64) -> Self {
        Self(n)
    }
}

/// How a key protects a record: which version's nonce and additional data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protection {
    /// RFC 8446 sections 5.2 and 5.3.
    Tls13,
    /// RFC 5288 section 3, over RFC 5246 section 6.2.3.3.
    Tls12,
}

impl Protection {
    /// Whether `plain` bytes are what AES-GCM opens a fragment of `payload`
    /// bytes to, and what ring would hand rustls: TLS 1.3 takes the tag
    /// off; TLS 1.2 the explicit nonce and the tag, and refuses a plaintext
    /// past 2^14 bytes, which ring is then left to refuse.
    fn fits(self, plain: usize, payload: usize) -> bool {
        match self {
            Protection::Tls13 => payload.checked_sub(TAG) == Some(plain),
            Protection::Tls12 => {
                payload.checked_sub(EXPLICIT_NONCE + TAG) == Some(plain) && plain <= MAX_PLAIN
            }
        }
    }
}

/// Where rustls's reading of the server's records stands: the key it reads
/// with and the sequence number of the next record it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    /// The key the decrypter holds.
    pub key: KeyId,
    /// The next record's sequence number under it.
    pub next: u64,
}

/// A key rustls installed for the server's records, for the browser to
/// import and to cut the records it protects ([`super::Records`]): the
/// AES key, and what each record's nonce is made of, TLS 1.3's IV or TLS
/// 1.2's salt. Wiped when let go, every copy; prints its number and its
/// length alone.
#[derive(Clone)]
pub struct ReadKey {
    id: KeyId,
    protection: Protection,
    key: Zeroizing<Vec<u8>>,
    fixed: Zeroizing<Vec<u8>>,
}

impl ReadKey {
    /// A key from its parts: the AES key, and TLS 1.3's 12-byte IV or TLS
    /// 1.2's 4-byte salt. The client makes its own as rustls installs them
    /// ([`super::Client::installed_keys`]); this is for a key known by other
    /// means, a test vector's.
    pub fn new(id: KeyId, protection: Protection, key: &[u8], fixed: &[u8]) -> Self {
        Self {
            id,
            protection,
            key: Zeroizing::new(key.to_vec()),
            fixed: Zeroizing::new(fixed.to_vec()),
        }
    }

    /// Which key it is.
    pub fn id(&self) -> KeyId {
        self.id
    }

    /// Which version's records it protects.
    pub fn protection(&self) -> Protection {
        self.protection
    }

    /// The AES key, 16 or 32 bytes: what the Web Cryptography API imports
    /// in its `raw` format for AES-GCM.
    pub fn key(&self) -> &[u8] {
        &self.key
    }

    /// TLS 1.3's 12-byte IV or TLS 1.2's 4-byte salt.
    pub(crate) fn fixed(&self) -> &[u8] {
        &self.fixed
    }
}

impl fmt::Debug for ReadKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReadKey")
            .field("id", &self.id)
            .field("protection", &self.protection)
            .field("key_len", &self.key.len())
            .finish_non_exhaustive()
    }
}

/// How many of the server's records under the browser's AES-GCM suites were
/// decrypted by the browser, and how many by ring.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Decrypted {
    /// Records rustls was handed the browser's plaintext of.
    pub by_browser: u64,
    /// Records ring decrypted, for want of one.
    pub by_ring: u64,
}

/// What a client and the decrypters rustls made for it share: the keys
/// installed and not yet handed out, where reading stands, and the
/// browser's plaintexts waiting for their records. One thread touches it
/// in the browser; rustls asks a decrypter to be `Send` and `Sync`, so it
/// is behind a mutex, which costs nothing there.
#[derive(Default)]
pub(crate) struct Shared {
    next_key: u64,
    installed: Vec<ReadKey>,
    position: Option<Position>,
    opened: VecDeque<Opened>,
    decrypted: Decrypted,
}

impl Shared {
    /// A key rustls has just installed: numbered, kept for the browser, and
    /// read with from its first record on.
    fn install(&mut self, protection: Protection, key: &[u8], fixed: &[u8]) -> KeyId {
        let id = KeyId(self.next_key);
        self.next_key = self.next_key.saturating_add(1);
        self.installed
            .push(ReadKey::new(id, protection, key, fixed));
        self.position = Some(Position { key: id, next: 0 });
        id
    }

    pub(crate) fn take_installed(&mut self) -> Vec<ReadKey> {
        std::mem::take(&mut self.installed)
    }

    pub(crate) fn position(&self) -> Option<Position> {
        self.position
    }

    pub(crate) fn decrypted(&self) -> Decrypted {
        self.decrypted
    }

    /// Keeps a plaintext for its record, after letting go of those rustls
    /// can no longer read: of another key, or numbered before the next
    /// record it reads.
    pub(crate) fn offer(&mut self, opened: Opened) {
        let position = self.position;
        self.opened
            .retain(|o| position.is_some_and(|p| o.key == p.key && o.seq >= p.next));
        if self.opened.len() >= MAX_OPENED {
            self.opened.pop_front();
        }
        self.opened.push_back(opened);
    }

    /// The plaintext offered for the record of these bytes, at this number
    /// under this key, if there is one; taken either way.
    fn take(
        &mut self,
        key: KeyId,
        seq: u64,
        typ: u8,
        version: [u8; 2],
        payload: &[u8],
    ) -> Option<Zeroizing<Vec<u8>>> {
        let at = self
            .opened
            .iter()
            .position(|o| o.key == key && o.seq == seq)?;
        let opened = self.opened.remove(at)?;
        (opened.typ == typ && opened.version == version && opened.payload == payload)
            .then_some(opened.plaintext)
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

thread_local! {
    /// The client whose feed is running on this thread, if one is.
    static FEEDING: RefCell<Option<Arc<Mutex<Shared>>>> = const { RefCell::new(None) };
}

/// For the length of a client's feed, the client a decrypter rustls makes
/// is for.
pub(crate) struct Feeding;

impl Feeding {
    pub(crate) fn start(shared: &Arc<Mutex<Shared>>) -> Self {
        let _ = FEEDING.try_with(|feeding| {
            if let Ok(mut feeding) = feeding.try_borrow_mut() {
                *feeding = Some(Arc::clone(shared));
            }
        });
        Feeding
    }
}

impl Drop for Feeding {
    fn drop(&mut self) {
        let _ = FEEDING.try_with(|feeding| {
            if let Ok(mut feeding) = feeding.try_borrow_mut() {
                *feeding = None;
            }
        });
    }
}

fn feeding() -> Option<Arc<Mutex<Shared>>> {
    FEEDING
        .try_with(|feeding| feeding.try_borrow().ok().and_then(|f| f.clone()))
        .ok()
        .flatten()
}

/// A decrypter for one key: the browser's plaintext where one was offered
/// for the record, ring's decryption otherwise.
struct BrowserDecrypter {
    ring: Box<dyn MessageDecrypter>,
    shared: Arc<Mutex<Shared>>,
    key: KeyId,
    protection: Protection,
}

impl MessageDecrypter for BrowserDecrypter {
    fn decrypt<'a>(
        &mut self,
        mut msg: InboundOpaqueMessage<'a>,
        seq: u64,
    ) -> Result<InboundPlainMessage<'a>, rustls::Error> {
        let plain = {
            let mut shared = lock(&self.shared);
            shared.position = Some(Position {
                key: self.key,
                next: seq.saturating_add(1),
            });
            let plain = shared
                .take(
                    self.key,
                    seq,
                    u8::from(msg.typ),
                    u16::from(msg.version).to_be_bytes(),
                    &msg.payload,
                )
                .filter(|plain| self.protection.fits(plain.len(), msg.payload.len()));
            let decrypted = &mut shared.decrypted;
            if plain.is_some() {
                decrypted.by_browser = decrypted.by_browser.saturating_add(1);
            } else {
                decrypted.by_ring = decrypted.by_ring.saturating_add(1);
            }
            plain
        };
        let Some(plain) = plain else {
            return self.ring.decrypt(msg, seq);
        };
        // What ring leaves in the payload after it opens the record in
        // place: the plaintext from its first byte, the rest cut off.
        match msg.payload.get_mut(..plain.len()) {
            Some(start) => start.copy_from_slice(&plain),
            None => return self.ring.decrypt(msg, seq),
        }
        msg.payload.truncate(plain.len());
        match self.protection {
            // The content type and padding inside, as ring reads them.
            Protection::Tls13 => msg.into_tls13_unpadded_message(),
            Protection::Tls12 => Ok(msg.into_plain_message()),
        }
    }
}

/// A TLS 1.3 AES-GCM AEAD, ring's but for the decrypter.
struct BrowserAead13 {
    ring: &'static dyn Tls13AeadAlgorithm,
}

impl Tls13AeadAlgorithm for BrowserAead13 {
    fn encrypter(&self, key: AeadKey, iv: Iv) -> Box<dyn MessageEncrypter> {
        self.ring.encrypter(key, iv)
    }

    fn decrypter(&self, key: AeadKey, iv: Iv) -> Box<dyn MessageDecrypter> {
        let Some(shared) = feeding() else {
            return self.ring.decrypter(key, iv);
        };
        let id = lock(&shared).install(Protection::Tls13, key.as_ref(), iv.as_ref());
        Box::new(BrowserDecrypter {
            ring: self.ring.decrypter(key, iv),
            shared,
            key: id,
            protection: Protection::Tls13,
        })
    }

    fn key_len(&self) -> usize {
        self.ring.key_len()
    }

    fn extract_keys(
        &self,
        key: AeadKey,
        iv: Iv,
    ) -> Result<ConnectionTrafficSecrets, UnsupportedOperationError> {
        self.ring.extract_keys(key, iv)
    }

    fn fips(&self) -> bool {
        self.ring.fips()
    }
}

/// A TLS 1.2 AES-GCM AEAD, ring's but for the decrypter.
struct BrowserAead12 {
    ring: &'static dyn Tls12AeadAlgorithm,
}

impl Tls12AeadAlgorithm for BrowserAead12 {
    fn encrypter(&self, key: AeadKey, iv: &[u8], extra: &[u8]) -> Box<dyn MessageEncrypter> {
        self.ring.encrypter(key, iv, extra)
    }

    fn decrypter(&self, key: AeadKey, iv: &[u8]) -> Box<dyn MessageDecrypter> {
        let Some(shared) = feeding().filter(|_| iv.len() == SALT) else {
            return self.ring.decrypter(key, iv);
        };
        let id = lock(&shared).install(Protection::Tls12, key.as_ref(), iv);
        Box::new(BrowserDecrypter {
            ring: self.ring.decrypter(key, iv),
            shared,
            key: id,
            protection: Protection::Tls12,
        })
    }

    fn key_block_shape(&self) -> KeyBlockShape {
        self.ring.key_block_shape()
    }

    fn extract_keys(
        &self,
        key: AeadKey,
        iv: &[u8],
        explicit: &[u8],
    ) -> Result<ConnectionTrafficSecrets, UnsupportedOperationError> {
        self.ring.extract_keys(key, iv, explicit)
    }

    fn fips(&self) -> bool {
        self.ring.fips()
    }
}

fn common(ring: &CipherSuiteCommon) -> CipherSuiteCommon {
    CipherSuiteCommon {
        suite: ring.suite,
        hash_provider: ring.hash_provider,
        confidentiality_limit: ring.confidentiality_limit,
    }
}

/// `suite`, ring's, with its AEAD wrapped. Made once for the process, so
/// both are leaked, as rustls's own suites are statics.
fn wrapped(suite: SupportedCipherSuite) -> SupportedCipherSuite {
    match suite {
        SupportedCipherSuite::Tls13(ring) => {
            let aead: &'static BrowserAead13 = Box::leak(Box::new(BrowserAead13 {
                ring: ring.aead_alg,
            }));
            SupportedCipherSuite::Tls13(Box::leak(Box::new(Tls13CipherSuite {
                common: common(&ring.common),
                hkdf_provider: ring.hkdf_provider,
                aead_alg: aead,
                quic: ring.quic,
            })))
        }
        SupportedCipherSuite::Tls12(ring) => {
            let aead: &'static BrowserAead12 = Box::leak(Box::new(BrowserAead12 {
                ring: ring.aead_alg,
            }));
            SupportedCipherSuite::Tls12(Box::leak(Box::new(Tls12CipherSuite {
                common: common(&ring.common),
                prf_provider: ring.prf_provider,
                kx: ring.kx,
                sign: ring.sign,
                aead_alg: aead,
            })))
        }
    }
}

/// The six AES-GCM suites the browser offers, in the order it offers them:
/// TLS 1.3's AES-256 and AES-128, then TLS 1.2's AES-256 and AES-128 for an
/// ECDSA and an RSA certificate each.
static SUITES: LazyLock<[SupportedCipherSuite; 6]> = LazyLock::new(|| {
    [
        wrapped(cipher_suite::TLS13_AES_256_GCM_SHA384),
        wrapped(cipher_suite::TLS13_AES_128_GCM_SHA256),
        wrapped(cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384),
        wrapped(cipher_suite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384),
        wrapped(cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256),
        wrapped(cipher_suite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256),
    ]
});

/// [`SUITES`].
pub(crate) fn suites() -> [SupportedCipherSuite; 6] {
    *SUITES
}

#[cfg(test)]
mod tests {
    use super::{suites, Feeding, KeyId, Position, Protection, Shared};
    use crate::web::records::Records;
    use crate::web::ReadKey;
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
    use rustls::crypto::cipher::{AeadKey, InboundOpaqueMessage, Iv, MessageDecrypter};
    use rustls::{ContentType, ProtocolVersion, SupportedCipherSuite};
    use std::sync::{Arc, Mutex};

    const KEY: [u8; 32] = [0x42; 32];
    const IV: [u8; 12] = [0x24; 12];

    /// A TLS 1.3 decrypter for KEY and IV made as rustls makes one during a
    /// client's feed, with the state it shares.
    fn decrypter13() -> (Box<dyn MessageDecrypter>, Arc<Mutex<Shared>>) {
        let SupportedCipherSuite::Tls13(suite) = suites()[0] else {
            panic!("the first suite is TLS 1.3's AES-256-GCM");
        };
        let shared = Arc::new(Mutex::new(Shared::default()));
        let decrypter = {
            let _feeding = Feeding::start(&shared);
            suite.aead_alg.decrypter(AeadKey::from(KEY), Iv::new(IV))
        };
        (decrypter, shared)
    }

    /// A TLS 1.3 record of `inner` (the content and its type, RFC 8446
    /// section 5.2) sealed at `seq` under KEY and IV, by ring's own AEAD.
    fn sealed13(seq: u64, inner: &[u8]) -> Vec<u8> {
        let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &KEY).unwrap());
        let mut nonce = IV;
        for (n, s) in nonce[4..].iter_mut().zip(seq.to_be_bytes()) {
            *n ^= s;
        }
        let len = u16::try_from(inner.len() + 16).unwrap();
        let mut record = vec![23, 3, 3];
        record.extend_from_slice(&len.to_be_bytes());
        let mut body = inner.to_vec();
        key.seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(&record[..5]),
            &mut body,
        )
        .unwrap();
        record.extend(body);
        record
    }

    /// What a decrypter hands rustls for `record`: its type and plaintext.
    fn open(
        decrypter: &mut dyn MessageDecrypter,
        record: &[u8],
        seq: u64,
    ) -> Result<(ContentType, Vec<u8>), rustls::Error> {
        let mut payload = record[5..].to_vec();
        let msg = InboundOpaqueMessage::new(
            ContentType::from(record[0]),
            ProtocolVersion::from(u16::from_be_bytes([record[1], record[2]])),
            &mut payload,
        );
        decrypter
            .decrypt(msg, seq)
            .map(|plain| (plain.typ, plain.payload.to_vec()))
    }

    /// The browser's opening of `record`, cut by the framer under key 0 at
    /// `seq`, with `plaintext` as what it opened to.
    fn offered(shared: &Mutex<Shared>, record: &[u8], seq: u64, plaintext: Vec<u8>) {
        offered_under(shared, KeyId(0), record, seq, plaintext);
    }

    fn offered_under(
        shared: &Mutex<Shared>,
        id: KeyId,
        record: &[u8],
        seq: u64,
        plaintext: Vec<u8>,
    ) {
        let key = ReadKey::new(id, Protection::Tls13, &KEY, &IV);
        let mut records = Records::new();
        records.installed(&key);
        records.fed(0, Some(Position { key: id, next: seq }));
        let sealed = records
            .push(record)
            .pop()
            .expect("a record the browser opens");
        shared.lock().unwrap().offer(sealed.opened(plaintext));
    }

    #[test]
    fn a_decrypter_made_in_a_feed_installs_its_key_and_reads_with_it_from_zero() {
        let (_, shared) = decrypter13();
        let mut shared = shared.lock().unwrap();
        assert_eq!(
            shared.position(),
            Some(Position {
                key: KeyId(0),
                next: 0
            })
        );
        let keys = shared.take_installed();
        assert_eq!(keys.len(), 1);
        assert_eq!((keys[0].key(), keys[0].fixed()), (&KEY[..], &IV[..]));
        assert!(shared.take_installed().is_empty());
    }

    #[test]
    fn a_decrypter_made_outside_a_feed_is_rings_and_installs_nothing() {
        let SupportedCipherSuite::Tls13(suite) = suites()[0] else {
            panic!("TLS 1.3 first");
        };
        let mut decrypter = suite.aead_alg.decrypter(AeadKey::from(KEY), Iv::new(IV));
        let record = sealed13(0, b"hello\x17");
        assert_eq!(
            open(decrypter.as_mut(), &record, 0).unwrap(),
            (ContentType::ApplicationData, b"hello".to_vec())
        );
    }

    #[test]
    fn the_browsers_plaintext_is_what_rustls_gets_unpadded_and_counted() {
        let (mut decrypter, shared) = decrypter13();
        // Content, its inner type (handshake), and two bytes of padding.
        let record = sealed13(3, b"tickets\x16\0\0");
        offered(&shared, &record, 3, b"tickets\x16\0\0".to_vec());
        assert_eq!(
            open(decrypter.as_mut(), &record, 3).unwrap(),
            (ContentType::Handshake, b"tickets".to_vec())
        );
        let shared = shared.lock().unwrap();
        assert_eq!(
            (shared.decrypted.by_browser, shared.decrypted.by_ring),
            (1, 0)
        );
        assert_eq!(
            shared.position(),
            Some(Position {
                key: KeyId(0),
                next: 4
            })
        );
    }

    /// The decrypter trusts no plaintext but the one for the very record it
    /// reads: a plaintext offered at another number, or for other bytes,
    /// leaves the record to ring, which opens it as it always did.
    #[test]
    fn a_plaintext_for_another_number_or_other_bytes_is_not_used() {
        let (mut decrypter, shared) = decrypter13();
        let record = sealed13(7, b"real\x17");
        // Offered at number 8, and read at 7.
        offered(&shared, &sealed13(8, b"real\x17"), 8, b"fake\x17".to_vec());
        assert_eq!(
            open(decrypter.as_mut(), &record, 7).unwrap().1,
            b"real".to_vec()
        );
        // Offered at 8 for bytes that differ from the record read at 8.
        let at8 = sealed13(8, b"also\x17");
        let mut other = at8.clone();
        let last = other.len() - 1;
        other[last] ^= 1;
        offered(&shared, &other, 8, b"fake\x17".to_vec());
        assert_eq!(
            open(decrypter.as_mut(), &at8, 8).unwrap().1,
            b"also".to_vec()
        );
        let shared = shared.lock().unwrap();
        assert_eq!(
            (shared.decrypted.by_browser, shared.decrypted.by_ring),
            (0, 2)
        );
    }

    #[test]
    fn a_record_neither_opens_is_the_decrypt_error_it_always_was() {
        let (mut decrypter, shared) = decrypter13();
        let mut record = sealed13(0, b"data\x17");
        let last = record.len() - 1;
        record[last] ^= 1;
        assert!(open(decrypter.as_mut(), &record, 0).is_err());
        // A plaintext of the wrong length for the record is no match either.
        let record = sealed13(1, b"data\x17");
        offered(&shared, &record, 1, b"data\x17extra".to_vec());
        assert_eq!(
            open(decrypter.as_mut(), &record, 1).unwrap().1,
            b"data".to_vec()
        );
    }

    /// Records in flight under a key when a KeyUpdate installs the next one
    /// are never read under it: the next offer lets go of their plaintexts,
    /// and so of any numbered before the record rustls reads next.
    #[test]
    fn an_offer_lets_go_of_plaintexts_rustls_can_no_longer_read() {
        let (mut decrypter, shared) = decrypter13();
        offered(&shared, &sealed13(0, b"one\x17"), 0, b"one\x17".to_vec());
        offered(&shared, &sealed13(1, b"two\x17"), 1, b"two\x17".to_vec());
        open(decrypter.as_mut(), &sealed13(0, b"one\x17"), 0).unwrap();
        offered(&shared, &sealed13(5, b"old\x17"), 5, b"old\x17".to_vec());
        assert_eq!(shared.lock().unwrap().opened.len(), 2);
        let SupportedCipherSuite::Tls13(suite) = suites()[0] else {
            panic!("TLS 1.3 first");
        };
        let _next = {
            let _feeding = Feeding::start(&shared);
            suite.aead_alg.decrypter(AeadKey::from(KEY), Iv::new(IV))
        };
        assert_eq!(
            shared.lock().unwrap().position(),
            Some(Position {
                key: KeyId(1),
                next: 0
            })
        );
        offered_under(
            &shared,
            KeyId(1),
            &sealed13(0, b"new\x17"),
            0,
            b"new\x17".to_vec(),
        );
        let shared = shared.lock().unwrap();
        assert_eq!(shared.opened.len(), 1);
        assert_eq!(shared.opened[0].key, KeyId(1));
    }

    #[test]
    fn the_suites_are_rings_by_their_names_and_lengths() {
        let ids: Vec<_> = suites().iter().map(|s| s.suite()).collect();
        let ring: Vec<_> = [
            rustls::crypto::ring::cipher_suite::TLS13_AES_256_GCM_SHA384,
            rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256,
            rustls::crypto::ring::cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
            rustls::crypto::ring::cipher_suite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
            rustls::crypto::ring::cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
            rustls::crypto::ring::cipher_suite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
        ]
        .iter()
        .map(|s| s.suite())
        .collect();
        assert_eq!(ids, ring);
    }

    #[test]
    fn a_key_prints_its_number_and_length_alone() {
        let key = ReadKey::new(KeyId(3), Protection::Tls12, &[0xEE; 16], &[0xDD; 4]);
        let shown = format!("{key:?}");
        assert!(shown.contains("key_len: 16"), "{shown}");
        assert!(!shown.contains("238") && !shown.contains("ee"), "{shown}");
    }
}
