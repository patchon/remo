//! The server's records cut from the stream ahead of rustls, so that the
//! browser's own AES-GCM can decrypt each one before rustls reads it
//! (`docs/design/2026-11-20-records-decrypted-by-the-browser.md`, section 4,
//! steps 2 and 5). Pure: bytes go in as the socket hands them over, and out
//! come the records the browser can open, each with the nonce and the
//! additional data its version gives it, made by rustls's own functions
//! where rustls has them.
//!
//! Nothing here decides what rustls is handed. A record's plaintext is used
//! only by the decrypter of its own key, at its own sequence number, for its
//! own bytes (`aes.rs`), so a record cut here under a key a KeyUpdate has
//! replaced, or under a number that is off, finds no match and is ring's, as
//! every record was before.

use super::aes::{KeyId, Position, Protection, ReadKey};
use rustls::crypto::cipher::{make_tls12_aad, make_tls13_aad, Iv, Nonce, NONCE_LEN};
use rustls::{ContentType, ProtocolVersion};
use std::collections::VecDeque;
use std::fmt;
use zeroize::Zeroizing;

/// A record's header: its content type, legacy version and length (RFC 8446
/// section 5.1, RFC 5246 section 6.2.1).
const HEADER: usize = 5;
/// The longest fragment either version allows: TLS 1.2's TLSCiphertext,
/// 2^14 + 2048 bytes (RFC 5246 section 6.2.3); TLS 1.3's is 2^14 + 256
/// (RFC 8446 section 5.2). rustls refuses a longer one and ends the
/// connection there.
const MAX_FRAGMENT: usize = (1 << 14) + 2048;
/// The one record type no key protects and no sequence number counts in
/// either version: TLS 1.2's ChangeCipherSpec, which comes before the
/// server's first protected record and starts its count (RFC 5246 sections
/// 6.1 and 7.1), and TLS 1.3's compatibility one, which is dropped unread
/// (RFC 8446 section 5).
const CHANGE_CIPHER_SPEC: u8 = 20;
/// The records the browser opens: the session's own data, and every
/// protected record of TLS 1.3, whose outer type is always this (RFC 8446
/// section 5.2).
const APPLICATION_DATA: u8 = 23;
/// AES-GCM's tag, the ciphertext's last 16 bytes (RFC 5116 sections 5.1 and
/// 5.2).
const TAG: usize = 16;
/// TLS 1.2 GCM's explicit nonce, a record's first 8 bytes (RFC 5288 section
/// 3).
const EXPLICIT_NONCE: usize = 8;

/// What the framer keeps of a key: what each record's nonce is made of.
#[derive(Clone)]
struct Base {
    id: KeyId,
    protection: Protection,
    /// TLS 1.3's 12-byte IV, or TLS 1.2's 4-byte salt.
    fixed: Zeroizing<Vec<u8>>,
}

impl Base {
    fn of(key: &ReadKey) -> Self {
        Self {
            id: key.id(),
            protection: key.protection(),
            fixed: Zeroizing::new(key.fixed().to_vec()),
        }
    }
}

/// The framer: the server's byte stream in, the records the browser can
/// open out, each named by the key and the sequence number it is taken to
/// be under.
///
/// What it takes them to be under is set after every feed by what rustls
/// says it reads with ([`Records::fed`]): the key it holds and the next
/// record's number, past the records cut and not yet fed. So the guess runs
/// ahead of rustls by the records in flight, and is right whenever no key
/// changed among them.
#[derive(Default)]
pub struct Records {
    /// The record being cut while it spans the bytes handed over, header
    /// first; at most a header and [`MAX_FRAGMENT`] bytes.
    partial: Vec<u8>,
    /// Every byte of the stream taken so far.
    taken: u64,
    /// Where each whole record not yet fed to rustls ends in the stream, and
    /// whether it takes a sequence number.
    unfed: VecDeque<(u64, bool)>,
    /// The key the next record is taken to be under, and that record's
    /// sequence number; none while rustls reads with no key of the
    /// browser's.
    key: Option<Base>,
    next: u64,
    /// The key rustls installed last, which a position names.
    installed: Option<Base>,
    /// A header past anything TLS allows: rustls ends the connection there,
    /// and nothing after it is cut.
    lost: bool,
}

impl Records {
    /// A framer at the stream's start, under no key.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many bytes of the stream it has taken.
    pub fn taken(&self) -> u64 {
        self.taken
    }

    /// Tells the framer of a key rustls installed for the server's records,
    /// which a later [`Records::fed`] names once rustls reads with it.
    pub fn installed(&mut self, key: &ReadKey) {
        self.installed = Some(Base::of(key));
    }

    /// Takes the next bytes of the server's stream, any size, and hands
    /// back the records they complete that the browser can open: those of
    /// type application_data cut under a key, long enough to hold a tag.
    pub fn push(&mut self, mut bytes: &[u8]) -> Vec<Sealed> {
        let mut sealed = Vec::new();
        while !bytes.is_empty() {
            if self.lost {
                self.taken = self.taken.saturating_add(as_u64(bytes.len()));
                break;
            }
            // A whole record with nothing before it is cut where it lies,
            // the usual case, which copies it once, into its `Sealed`.
            if self.partial.is_empty() {
                if let Some(len) = fragment_len(bytes) {
                    if len > MAX_FRAGMENT {
                        self.lose();
                        continue;
                    }
                    if let Some((record, rest)) = bytes.split_at_checked(HEADER + len) {
                        self.taken = self.taken.saturating_add(as_u64(record.len()));
                        sealed.extend(self.record(record));
                        bytes = rest;
                        continue;
                    }
                }
            }
            // Otherwise the header first, then the fragment its length gives,
            // into a buffer the size of the record and no larger.
            let need = match fragment_len(&self.partial) {
                Some(len) => {
                    let need = HEADER + len - self.partial.len();
                    self.partial.reserve_exact(need);
                    need
                }
                None => HEADER - self.partial.len(),
            };
            let (now, rest) = bytes.split_at(need.min(bytes.len()));
            self.partial.extend_from_slice(now);
            self.taken = self.taken.saturating_add(as_u64(now.len()));
            bytes = rest;
            match fragment_len(&self.partial) {
                Some(len) if len > MAX_FRAGMENT => self.lose(),
                Some(len) if self.partial.len() == HEADER + len => {
                    let record = std::mem::take(&mut self.partial);
                    sealed.extend(self.record(&record));
                    // The buffer is kept for the next record that spans.
                    self.partial = record;
                    self.partial.clear();
                }
                _ => {}
            }
        }
        sealed
    }

    /// What rustls says once it has read the stream up to `upto`: the key
    /// it reads with now and the next record's number (`position`, none
    /// for a key that is not the browser's to open). The next record cut
    /// is taken to be under that key, numbered past those cut and not yet
    /// fed; a key the framer was not told of opens nothing.
    pub fn fed(&mut self, upto: u64, position: Option<Position>) {
        while self.unfed.front().is_some_and(|&(end, _)| end <= upto) {
            self.unfed.pop_front();
        }
        let base = match (&self.installed, position) {
            (Some(base), Some(position)) if base.id == position.key => {
                let ahead = self.unfed.iter().filter(|&&(_, counts)| counts).count();
                self.next = position.next.saturating_add(as_u64(ahead));
                Some(base.clone())
            }
            _ => None,
        };
        self.key = base;
    }

    /// A header past what TLS allows: rustls refuses that record and ends
    /// the connection, so the stream is not cut any further.
    fn lose(&mut self) {
        self.lost = true;
        self.partial = Vec::new();
    }

    /// One whole record, header first, ending where the stream's count is
    /// now: noted as cut, numbered, and sealed for the browser if it can
    /// open it.
    fn record(&mut self, record: &[u8]) -> Option<Sealed> {
        let (&typ, rest) = record.split_first()?;
        let counts = typ != CHANGE_CIPHER_SPEC;
        self.unfed.push_back((self.taken, counts));
        if !counts {
            return None;
        }
        let base = self.key.as_ref()?;
        let seq = self.next;
        self.next = self.next.saturating_add(1);
        if typ != APPLICATION_DATA {
            return None;
        }
        let (version, rest) = rest.split_first_chunk::<2>()?;
        let payload = rest.get(2..)?;
        Sealed::new(base, seq, self.taken, typ, *version, payload)
    }
}

/// A record's fragment length, once `bytes` holds its whole header.
fn fragment_len(bytes: &[u8]) -> Option<usize> {
    let &[high, low] = bytes.get(3..HEADER)? else {
        return None;
    };
    Some(usize::from(u16::from_be_bytes([high, low])))
}

/// A count of bytes as the stream's offsets keep them.
fn as_u64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// A record of the server's, cut ahead of rustls, with what the browser's
/// AES-GCM opens it with: the nonce and additional data of the key and
/// sequence number it was cut under.
pub struct Sealed {
    key: KeyId,
    seq: u64,
    end: u64,
    typ: u8,
    version: [u8; 2],
    /// The record's fragment: under TLS 1.2 the explicit nonce first, then
    /// the ciphertext and its tag.
    payload: Vec<u8>,
    nonce: [u8; NONCE_LEN],
    aad: [u8; 13],
    aad_len: usize,
    /// Where the ciphertext starts in the payload: past TLS 1.2's explicit
    /// nonce, at 0 under TLS 1.3.
    from: usize,
}

impl Sealed {
    /// The nonce and additional data as the record's version has them, or
    /// none for a payload too short to hold a tag, which ring refuses as it
    /// always has. TLS 1.3: the key's IV with the sequence number XORed in,
    /// over the record's header with the outer type and legacy version
    /// fixed (RFC 8446 sections 5.2 and 5.3), as ring's decrypter makes
    /// both (`Nonce::new`, `make_tls13_aad`). TLS 1.2: the key's salt and
    /// the record's explicit nonce (RFC 5288 section 3), over the sequence
    /// number, the type, the version and the plaintext's length (RFC 5246
    /// section 6.2.3.3, `make_tls12_aad`).
    fn new(
        base: &Base,
        seq: u64,
        end: u64,
        typ: u8,
        version: [u8; 2],
        payload: &[u8],
    ) -> Option<Self> {
        let mut aad = [0; 13];
        let (nonce, aad_len, from) = match base.protection {
            Protection::Tls13 => {
                if payload.len() < TAG {
                    return None;
                }
                let iv = Iv::new(<[u8; NONCE_LEN]>::try_from(base.fixed.as_slice()).ok()?);
                aad.get_mut(..HEADER)?
                    .copy_from_slice(&make_tls13_aad(payload.len()));
                (Nonce::new(&iv, seq).0, HEADER, 0)
            }
            Protection::Tls12 => {
                let plain = payload.len().checked_sub(EXPLICIT_NONCE + TAG)?;
                let salt = <[u8; 4]>::try_from(base.fixed.as_slice()).ok()?;
                let explicit = payload.first_chunk::<EXPLICIT_NONCE>()?;
                let mut nonce = [0; NONCE_LEN];
                nonce.get_mut(..4)?.copy_from_slice(&salt);
                nonce.get_mut(4..)?.copy_from_slice(explicit);
                aad = make_tls12_aad(
                    seq,
                    ContentType::from(typ),
                    ProtocolVersion::from(u16::from_be_bytes(version)),
                    plain,
                );
                (nonce, aad.len(), EXPLICIT_NONCE)
            }
        };
        Some(Self {
            key: base.id,
            seq,
            end,
            typ,
            version,
            payload: payload.to_vec(),
            nonce,
            aad,
            aad_len,
            from,
        })
    }

    /// The key it was cut under.
    pub fn key(&self) -> KeyId {
        self.key
    }

    /// The sequence number it was cut under.
    pub fn seq(&self) -> u64 {
        self.seq
    }

    /// Where it ends in the stream: rustls reads it once it has been fed
    /// that far.
    pub fn end(&self) -> u64 {
        self.end
    }

    /// AES-GCM's nonce (the Web Cryptography API's `iv`).
    pub fn nonce(&self) -> &[u8; NONCE_LEN] {
        &self.nonce
    }

    /// AES-GCM's additional data.
    pub fn additional_data(&self) -> &[u8] {
        self.aad.get(..self.aad_len).unwrap_or_default()
    }

    /// What AES-GCM opens: the ciphertext, its 16-byte tag at the end.
    pub fn ciphertext(&self) -> &[u8] {
        self.payload.get(self.from..).unwrap_or_default()
    }

    /// The record with the plaintext the browser opened it to, for the
    /// client's decrypter ([`super::Client::offer`]).
    pub fn opened(self, plaintext: Vec<u8>) -> Opened {
        Opened {
            key: self.key,
            seq: self.seq,
            typ: self.typ,
            version: self.version,
            payload: self.payload,
            plaintext: Zeroizing::new(plaintext),
        }
    }
}

// By hand: where it lies and its sizes, never its bytes.
impl fmt::Debug for Sealed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sealed")
            .field("key", &self.key)
            .field("seq", &self.seq)
            .field("end", &self.end)
            .field("typ", &self.typ)
            .field("payload_len", &self.payload.len())
            .finish_non_exhaustive()
    }
}

/// A record and the plaintext the browser's AES-GCM opened it to, under the
/// key and sequence number it was cut under. The plaintext is the session's
/// own data, a password or a clipboard among it: it prints as its length,
/// and is wiped when let go.
pub struct Opened {
    pub(crate) key: KeyId,
    pub(crate) seq: u64,
    pub(crate) typ: u8,
    pub(crate) version: [u8; 2],
    pub(crate) payload: Vec<u8>,
    pub(crate) plaintext: Zeroizing<Vec<u8>>,
}

impl fmt::Debug for Opened {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Opened")
            .field("key", &self.key)
            .field("seq", &self.seq)
            .field("typ", &self.typ)
            .field("payload_len", &self.payload.len())
            .field("plaintext_len", &self.plaintext.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::{Records, Sealed, HEADER, MAX_FRAGMENT};
    use crate::web::aes::{KeyId, Position, Protection, ReadKey};
    use proptest::prelude::*;
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_128_GCM};

    // RFC 8448 section 3, "Simple 1-RTT Handshake": the server's application
    // traffic key and IV, and the two records it sends under them, its
    // NewSessionTicket at sequence number 0 and application data at 1, with
    // what each carries (TLS_AES_128_GCM_SHA256).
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

    // A TLS 1.2 record of AES-128-GCM sealed at sequence number 5 by
    // another implementation (Python's `cryptography`, AESGCM), under the
    // key 10..1f, the salt a0a1a2a3 and the explicit nonce 5, over RFC 5246
    // section 6.2.3.3's additional data.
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

    /// What ring's AES-128-GCM opens `sealed` to under `key`, over the
    /// framer's own nonce and additional data alone.
    fn opened_by_ring(key: &ReadKey, sealed: &Sealed) -> Option<Vec<u8>> {
        let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, key.key()).unwrap());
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

    /// A record of `typ` whose fragment is `len` bytes of `fill`.
    fn record(typ: u8, len: usize, fill: u8) -> Vec<u8> {
        let mut r = vec![typ, 3, 3];
        r.extend_from_slice(&u16::try_from(len).unwrap().to_be_bytes());
        r.extend(std::iter::repeat_n(fill, len));
        r
    }

    fn key13(id: u64) -> ReadKey {
        ReadKey::new(KeyId(id), Protection::Tls13, &[7; 32], &[9; 12])
    }

    fn key12(id: u64) -> ReadKey {
        ReadKey::new(KeyId(id), Protection::Tls12, &[7; 16], &[1, 2, 3, 4])
    }

    /// A framer told of `key` and reading with it from sequence number
    /// `next` once the stream's first `fed` bytes are fed.
    fn under(key: &ReadKey, fed: u64, next: u64) -> Records {
        let mut records = Records::new();
        records.installed(key);
        records.fed(
            fed,
            Some(Position {
                key: key.id(),
                next,
            }),
        );
        records
    }

    fn seqs(sealed: &[Sealed]) -> Vec<u64> {
        sealed.iter().map(Sealed::seq).collect()
    }

    #[test]
    fn records_under_no_key_are_cut_and_counted_but_none_is_sealed() {
        let mut records = Records::new();
        let stream = [record(22, 40, 1), record(23, 30, 2)].concat();
        assert!(records.push(&stream).is_empty());
        assert_eq!(records.taken(), u64::try_from(stream.len()).unwrap());
    }

    #[test]
    fn a_tls13_record_has_the_ivs_nonce_and_its_headers_additional_data() {
        let mut records = under(&key13(1), 0, 5);
        let sealed = records.push(&record(23, 40, 0xAA));
        assert_eq!(sealed.len(), 1);
        let one = &sealed[0];
        assert_eq!((one.key(), one.seq(), one.end()), (KeyId(1), 5, 45));
        // RFC 8446 section 5.3: the IV with the sequence number, as a
        // 64-bit big-endian value padded on the left, XORed in.
        let mut nonce = [9u8; 12];
        nonce[11] ^= 5;
        assert_eq!(one.nonce(), &nonce);
        // Section 5.2: the outer type, the legacy version and the length.
        assert_eq!(one.additional_data(), &[23, 3, 3, 0, 40]);
        assert_eq!(one.ciphertext(), &[0xAA; 40]);
    }

    #[test]
    fn a_tls12_record_has_the_salt_and_explicit_nonce_and_the_sequence_numbers_additional_data() {
        let mut records = under(&key12(2), 0, 1);
        let mut r = record(23, 8 + 30 + 16, 0x55);
        r[HEADER..HEADER + 8].copy_from_slice(&[10, 11, 12, 13, 14, 15, 16, 17]);
        let sealed = records.push(&r);
        assert_eq!(sealed.len(), 1);
        let one = &sealed[0];
        assert_eq!(one.nonce(), &[1, 2, 3, 4, 10, 11, 12, 13, 14, 15, 16, 17]);
        // RFC 5246 section 6.2.3.3: seq_num, type, version, the plaintext's
        // length.
        assert_eq!(
            one.additional_data(),
            &[0, 0, 0, 0, 0, 0, 0, 1, 23, 3, 3, 0, 30]
        );
        assert_eq!(one.ciphertext(), &r[HEADER + 8..]);
    }

    #[test]
    fn only_application_data_long_enough_for_a_tag_is_sealed_and_every_protected_record_is_counted()
    {
        let mut records = under(&key13(1), 0, 0);
        let stream = [
            record(23, 20, 1),
            // Too short for a tag: counted, ring's.
            record(23, 15, 2),
            // A protected alert under TLS 1.2 or an unknown type: counted.
            record(21, 20, 3),
            // ChangeCipherSpec takes no number.
            record(20, 1, 1),
            record(23, 20, 4),
        ]
        .concat();
        assert_eq!(seqs(&records.push(&stream)), [0, 3]);
    }

    #[test]
    fn a_record_split_anywhere_is_cut_as_one() {
        let stream = [record(23, 300, 1), record(23, 17, 2), record(23, 4000, 3)].concat();
        let whole = seqs(&under(&key13(1), 0, 0).push(&stream));
        for cut in 0..stream.len() {
            let mut records = under(&key13(1), 0, 0);
            let mut sealed = records.push(&stream[..cut]);
            sealed.extend(records.push(&stream[cut..]));
            assert_eq!(seqs(&sealed), whole, "cut at {cut}");
        }
    }

    #[test]
    fn after_a_feed_the_next_record_is_numbered_past_those_in_flight() {
        let key = key13(1);
        let mut records = Records::new();
        records.installed(&key);
        // Three records arrive before rustls has read any: none is sealed.
        let three = [record(23, 20, 1), record(20, 1, 1), record(23, 20, 2)].concat();
        assert!(records.push(&three).is_empty());
        // rustls read the first one, under the key, at number 4: the two
        // in flight are the CCS, which takes no number, and number 5.
        records.fed(
            25,
            Some(Position {
                key: KeyId(1),
                next: 5,
            }),
        );
        assert_eq!(seqs(&records.push(&record(23, 20, 3))), [6]);
    }

    #[test]
    fn a_key_rustls_reads_with_that_the_framer_was_not_told_of_opens_nothing() {
        let mut records = under(&key13(1), 0, 0);
        records.fed(
            0,
            Some(Position {
                key: KeyId(2),
                next: 0,
            }),
        );
        assert!(records.push(&record(23, 20, 1)).is_empty());
        records.fed(0, None);
        assert!(records.push(&record(23, 20, 1)).is_empty());
    }

    #[test]
    fn a_header_past_what_tls_allows_stops_the_cutting_and_the_count_goes_on() {
        let mut records = under(&key13(1), 0, 0);
        let mut stream = vec![23, 3, 3];
        stream.extend_from_slice(&u16::try_from(MAX_FRAGMENT + 1).unwrap().to_be_bytes());
        stream.extend(record(23, 20, 1));
        assert!(records.push(&stream).is_empty());
        assert!(records.push(&record(23, 20, 1)).is_empty());
        assert_eq!(records.taken(), u64::try_from(stream.len() + 25).unwrap());
    }

    #[test]
    fn neither_prints_a_byte() {
        let mut records = under(&key13(1), 0, 0);
        let sealed = records.push(&record(23, 20, 0xAB)).pop().unwrap();
        let shown = format!("{sealed:?}");
        assert!(!shown.contains("171") && !shown.contains("ab"), "{shown}");
        let opened = sealed.opened(vec![0xCD; 4]);
        let shown = format!("{opened:?}");
        assert!(shown.contains("plaintext_len: 4"), "{shown}");
        assert!(!shown.contains("205") && !shown.contains("cd"), "{shown}");
    }

    /// RFC 8448's records, cut under its key: each opens to what the RFC
    /// says it carries, its inner content type last (RFC 8446 section 5.2).
    #[test]
    fn rfc_8448s_records_are_cut_with_the_nonce_and_additional_data_that_open_them() {
        let key = ReadKey::new(
            KeyId(0),
            Protection::Tls13,
            &hex(RFC8448_KEY),
            &hex(RFC8448_IV),
        );
        let mut records = under(&key, 0, 0);
        let sealed = records.push(&[hex(RFC8448_TICKET), hex(RFC8448_APP)].concat());
        assert_eq!(seqs(&sealed), [0, 1]);
        let mut ticket = hex(RFC8448_TICKET_PLAIN);
        ticket.push(22);
        assert_eq!(opened_by_ring(&key, &sealed[0]), Some(ticket));
        let mut app = hex(RFC8448_APP_PLAIN);
        app.push(23);
        assert_eq!(opened_by_ring(&key, &sealed[1]), Some(app));
        // Numbered wrong, the record does not open.
        let mut records = under(&key, 0, 2);
        let wrong = records.push(&hex(RFC8448_APP));
        assert_eq!(opened_by_ring(&key, &wrong[0]), None);
    }

    /// A TLS 1.2 record another implementation sealed opens as cut.
    #[test]
    fn a_tls12_record_another_implementation_sealed_is_cut_to_open() {
        let key = ReadKey::new(
            KeyId(0),
            Protection::Tls12,
            &hex(TLS12_KEY),
            &hex(TLS12_SALT),
        );
        let mut records = under(&key, 0, 5);
        let sealed = records.push(&hex(TLS12_RECORD));
        assert_eq!(opened_by_ring(&key, &sealed[0]), Some(hex(TLS12_PLAIN)));
        let mut records = under(&key, 0, 4);
        let wrong = records.push(&hex(TLS12_RECORD));
        assert_eq!(opened_by_ring(&key, &wrong[0]), None);
    }

    proptest! {
        /// Arbitrary bytes split anywhere: no panic, the same records
        /// whatever the split, a count of every byte, and a buffer no larger
        /// than one record.
        #[test]
        fn any_stream_split_anyhow_is_cut_the_same(
            stream in proptest::collection::vec(any::<u8>(), 0..6000),
            cuts in proptest::collection::vec(any::<usize>(), 0..8),
        ) {
            let key = key13(1);
            let whole = under(&key, 0, 0).push(&stream);
            let mut records = under(&key, 0, 0);
            let mut points: Vec<usize> = cuts.iter().map(|c| c % (stream.len() + 1)).collect();
            points.sort_unstable();
            let mut from = 0;
            let mut sealed = Vec::new();
            for point in points.into_iter().chain([stream.len()]) {
                sealed.extend(records.push(&stream[from..point]));
                prop_assert!(records.partial.capacity() <= HEADER + MAX_FRAGMENT + 64);
                from = point;
            }
            prop_assert_eq!(seqs(&sealed), seqs(&whole));
            prop_assert_eq!(records.taken(), u64::try_from(stream.len()).unwrap());
        }
    }
}
