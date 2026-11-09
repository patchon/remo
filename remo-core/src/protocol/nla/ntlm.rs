//! NTLMv2 (MS-NLMP), client side.
//!
//! Negotiate, Challenge and Authenticate, plus the session security that
//! CredSSP layers on top: the NTLMv2 response and its proof, the exported
//! session key, and the RC4/HMAC-MD5 sealing and signing of the messages that
//! follow. The primitives all come from RustCrypto crates; nothing here is
//! hand-rolled.

use crate::error::RdpError;
use hmac::{Hmac, Mac};
use md4::{Digest as Md4Digest, Md4};
use md5::Md5;
use rc4::{Rc4, StreamCipher};
use std::time::Duration;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

type HmacMd5 = Hmac<Md5>;

/// NTLMSSP_NEGOTIATE_VERSION (MS-NLMP 2.2.2.5): the 8-byte Version field of
/// CHALLENGE and AUTHENTICATE is present only when this flag is set.
const NTLMSSP_NEGOTIATE_VERSION: u32 = 0x0200_0000;

// MS-NLMP 2.2.2.1 AV_PAIR identifiers used when building the AUTHENTICATE
// AV pair list, plus the MsvAvFlags bit of the same section that tells the
// server a MIC is present.
const MSV_AV_EOL: u16 = 0x0000;
const MSV_AV_FLAGS: u16 = 0x0006;
const MSV_AV_TIMESTAMP: u16 = 0x0007;
const MSV_AV_CHANNEL_BINDINGS: u16 = 0x000A;
const MSV_AV_FLAGS_MIC_PRESENT: u32 = 0x0000_0002;

/// MsvAvChannelBindings' value from a client with no
/// ClientChannelBindingsUnhashed (MS-NLMP 3.1.1.2): Z(16), which 2.2.2.1
/// defines as the absence of channel bindings (3.1.5.1.2).
const NO_CHANNEL_BINDINGS: [u8; 16] = [0; 16];

/// The NegotiateFlags this client cannot do without: the response is always
/// NTLMv2 with extended session security, the keys are always the full 128
/// bits, the exported session key is always sent encrypted, the pubKeyAuth
/// is always sealed and every string is UTF-16LE (see `NtlmSecurity::new`,
/// `gss_encrypt` and `compute_response_v2`). MS-NLMP 3.1.5.1.2 has the
/// client check the CHALLENGE against what it requires; echoing the server's
/// flags instead would claim a mode this code does not implement and fail
/// later with an opaque transport error (SEC-12).
const NTLM_REQUIRED_CHALLENGE_FLAGS: [(u32, &str); 5] = [
    (0x0000_0001, "NTLMSSP_NEGOTIATE_UNICODE"),
    (0x0000_0020, "NTLMSSP_NEGOTIATE_SEAL"),
    (0x0008_0000, "NTLMSSP_NEGOTIATE_EXTENDED_SESSIONSECURITY"),
    (0x2000_0000, "NTLMSSP_NEGOTIATE_128"),
    (0x4000_0000, "NTLMSSP_NEGOTIATE_KEY_EXCH"),
];

/// The CHALLENGE flags that put the client in a mode it does not implement:
/// NTLMSSP_NEGOTIATE_DATAGRAM changes sealing and the sequence number
/// (MS-NLMP 3.4.3, 3.4.5.3), NTLMSSP_NEGOTIATE_LM_KEY derives the key
/// exchange key from the LM response and NTLMSSP_REQUEST_NON_NT_SESSION_KEY
/// asks for an LM session key (3.4.5.1). Clearing them silently would leave
/// the server in that mode with no way to learn this client is not, so the
/// login stops here with the flag named (SEC-12). MS-NLMP 3.2.5.1.1 lets the
/// server keep only flags the NEGOTIATE offered and `NTLM_NEGOTIATE_FLAGS`
/// offers none of these, so no conformant server loses a login to this.
const NTLM_UNSUPPORTED_MODE_FLAGS: [(u32, &str); 3] = [
    (0x0000_0040, "NTLMSSP_NEGOTIATE_DATAGRAM"),
    (0x0000_0080, "NTLMSSP_NEGOTIATE_LM_KEY"),
    (0x0040_0000, "NTLMSSP_REQUEST_NON_NT_SESSION_KEY"),
];

/// Everything this client understands well enough to claim in AUTHENTICATE:
/// the flags of `NTLM_NEGOTIATE_FLAGS` plus the four a server adds on its own
/// (NTLMSSP_TARGET_TYPE_SERVER, NTLMSSP_NEGOTIATE_TARGET_INFO,
/// NTLMSSP_NEGOTIATE_VERSION, NTLMSSP_NEGOTIATE_56) and NTLM_NEGOTIATE_OEM,
/// which costs nothing next to the required NTLMSSP_NEGOTIATE_UNICODE. The
/// AUTHENTICATE NegotiateFlags is the CHALLENGE's intersected with this set,
/// so a flag the client never offered is dropped rather than echoed back as
/// a mode it is in (SEC-12, MS-NLMP 2.2.2.5), and then
/// NTLMSSP_NEGOTIATE_VERSION is set on top, because that one describes this
/// message's own layout rather than a negotiated mode (NLMP-MIC). This is a
/// superset of the 4.2.4.3 CHALLENGE flags, so that vector's AUTHENTICATE is
/// unchanged.
const NTLM_SUPPORTED_FLAGS: u32 = 0x0000_0001 | // NEGOTIATE_UNICODE
    0x0000_0002 | // NEGOTIATE_OEM
    0x0000_0004 | // REQUEST_TARGET
    0x0000_0010 | // NEGOTIATE_SIGN
    0x0000_0020 | // NEGOTIATE_SEAL
    0x0000_0200 | // NEGOTIATE_NTLM
    0x0000_8000 | // NEGOTIATE_ALWAYS_SIGN
    0x0002_0000 | // TARGET_TYPE_SERVER
    0x0008_0000 | // NEGOTIATE_EXTENDED_SESSIONSECURITY
    0x0080_0000 | // NEGOTIATE_TARGET_INFO
    0x0200_0000 | // NEGOTIATE_VERSION
    0x2000_0000 | // NEGOTIATE_128
    0x4000_0000 | // NEGOTIATE_KEY_EXCH
    0x8000_0000; // NEGOTIATE_56

// NegotiateFlags of the NEGOTIATE_MESSAGE (MS-NLMP 2.2.1.1, flags 2.2.2.5):
// no NEGOTIATE_56 and no NEGOTIATE_VERSION, since this message carries no
// Version field.
const NTLM_NEGOTIATE_FLAGS: u32 = 0x40000000 | // NEGOTIATE_KEY_EXCH
    0x20000000 | // NEGOTIATE_128
    0x00080000 | // NEGOTIATE_EXTENDED_SESSIONSECURITY
    0x00008000 | // NEGOTIATE_ALWAYS_SIGN
    0x00000200 | // NEGOTIATE_NTLM
    0x00000020 | // NEGOTIATE_SEAL
    0x00000010 | // NEGOTIATE_SIGN
    0x00000004 | // REQUEST_TARGET
    0x00000001; // NEGOTIATE_UNICODE

/// RC4 as MS-NLMP uses it: sealing (3.4.5.2) and the key exchange of
/// 3.1.5.1.2. The handle is stateful because the keystream has to run on
/// across messages in one direction (3.4.3) -- the 4.2.4.4 vector only comes
/// out right if the message and the 8-byte checksum are taken from the same
/// stream, in that order.
///
/// Every key here is an MD5 or HMAC-MD5 output and the client requires
/// NTLMSSP_NEGOTIATE_128, so the key size is fixed at 128 bits. `rc4` 0.2
/// keys from a slice of 1 to 256 bytes and no longer carries the size in the
/// type, so the two constructors below are the check: `new` takes a
/// `[u8; 16]` and `from_slice` refuses any other length, so a wrong length
/// still cannot reach the key schedule.
pub struct Rc4Cipher(Rc4);

// The `rc4` crate's `zeroize` feature wipes the 256-byte permutation and the
// two indices when the cipher is dropped, so the newtype inherits the promise
// (SEC-18): the RC4 state is the sealing key in expanded form.
impl ZeroizeOnDrop for Rc4Cipher {}

impl Rc4Cipher {
    /// A cipher keyed with a 128-bit key. The array type is the check: a key
    /// of any other length cannot be passed.
    ///
    /// The returned cipher is *stateful*. RC4 is a stream cipher, so the
    /// keystream continues from wherever the last call left it; one handle
    /// belongs to one direction of one session and must never be reused for
    /// another.
    pub fn new(key: &[u8; 16]) -> Self {
        use rc4::KeyInit;
        // `rc4` takes any key of 1 to 256 bytes, so 16 cannot be refused.
        Rc4Cipher(Rc4::new_from_slice(key).expect("a 16-byte RC4 key"))
    }

    /// Same cipher for a key that arrives as a slice, such as the HMAC-MD5
    /// `Vec` the key exchange keys its RC4 with. A length other than 16 is a
    /// typed error here; the hand-rolled key schedule this replaces divided by
    /// the key length and panicked on an empty key (RA-02).
    pub(crate) fn from_slice(key: &[u8]) -> Result<Self, RdpError> {
        let key: &[u8; 16] = key
            .try_into()
            .map_err(|_| RdpError::Auth(format!("RC4 key is {} bytes, expected 16", key.len())))?;
        Ok(Self::new(key))
    }

    /// Apply the next `data.len()` bytes of keystream, advancing the cipher
    /// state. Encryption and decryption are the same operation, so a
    /// round trip only works if both ends consumed the keystream in the same
    /// order — which is why a dropped or reordered message desynchronises the
    /// direction for good.
    pub fn process(&mut self, data: &[u8]) -> Vec<u8> {
        let mut out = data.to_vec();
        self.0.apply_keystream(&mut out);
        out
    }
}

/// The NTLM session security context (MS-NLMP 3.4) for sealing and signing.
/// The RC4 state is initialized once and maintained across all gss_encrypt() calls.
///
/// Each direction has its own sealing key, signing key, RC4 handle and
/// sequence number (MS-NLMP 3.4.5.2, 3.4.5.3); mixing them would desync the
/// RC4 streams, so the two halves never share state.
/// The signing keys are HMAC keys derived from the ExportedSessionKey, so they
/// are wiped when the context is dropped and the two RC4 handles wipe their own
/// state (SEC-18).
pub struct NtlmSecurity {
    encrypt_rc4: Rc4Cipher,
    signing_key: Zeroizing<Vec<u8>>,
    seq_num: u32,
    decrypt_rc4: Rc4Cipher,
    verify_key: Zeroizing<Vec<u8>>,
    peer_seq_num: u32,
}

// Every field that holds key material wipes itself: the two `Zeroizing` keys
// and the two RC4 handles above.
impl ZeroizeOnDrop for NtlmSecurity {}

/// Fixed prefix of a sealed message (MS-NLMP 3.4.4.1 NTLMSSP_MESSAGE_SIGNATURE
/// with NTLMSSP_NEGOTIATE_EXTENDED_SESSIONSECURITY): Version(4) ||
/// Checksum(8) || SeqNum(4).
const GSS_HEADER_LEN: usize = 16;

/// The only NTLMSSP_MESSAGE_SIGNATURE Version this client produces or accepts.
const GSS_SIGNATURE_VERSION: [u8; 4] = [0x01, 0x00, 0x00, 0x00];

impl NtlmSecurity {
    /// Derive the four per-direction keys from the ExportedSessionKey
    /// (MS-NLMP 3.4.5.2, 3.4.5.3) and start both RC4 streams.
    ///
    /// Call this exactly once per session, with the key the Authenticate
    /// message established. Calling it again would restart both keystreams
    /// from the beginning and reuse keystream, which is the classic way to
    /// break a stream cipher.
    ///
    /// The derived keys never leave this function's stack in the clear: they
    /// are `Zeroizing`, and the RC4 handles wipe their own expanded state on
    /// drop (SEC-18).
    pub fn new(exported_session_key: &[u8]) -> Self {
        use md5::Digest;
        // MS-NLMP 3.4.5.2/3.4.5.3: every one of these is a 128-bit MD5 digest,
        // which is exactly the key `Rc4Cipher` takes.
        // `Zeroizing` so the derived keys do not outlive this function in the
        // caller's stack frame; the two RC4 handles keep their own copy and
        // wipe it themselves (SEC-18). The concatenation is a copy of the
        // ExportedSessionKey itself, so it is wiped too -- one per derived
        // key, on the heap, and four times as long-lived as the digest.
        let derive = |magic: &[u8]| -> Zeroizing<[u8; 16]> {
            let input = Zeroizing::new([exported_session_key, magic].concat());
            Zeroizing::new(Md5::digest(&*input).into())
        };
        let sealing_key = derive(b"session key to client-to-server sealing key magic constant\0");
        let signing_key = derive(b"session key to client-to-server signing key magic constant\0");
        let peer_sealing_key =
            derive(b"session key to server-to-client sealing key magic constant\0");
        let peer_signing_key =
            derive(b"session key to server-to-client signing key magic constant\0");
        NtlmSecurity {
            encrypt_rc4: Rc4Cipher::new(&sealing_key),
            signing_key: Zeroizing::new(signing_key.to_vec()),
            seq_num: 0,
            decrypt_rc4: Rc4Cipher::new(&peer_sealing_key),
            verify_key: Zeroizing::new(peer_signing_key.to_vec()),
            peer_seq_num: 0,
        }
    }

    /// GSS_WrapEx (MS-NLMP 3.4.3, signature 2.2.2.9.1) with extended session
    /// security: the message sealed, then the sealed checksum.
    /// Returns: `[0x01000000][encrypted_checksum(8)][seqNum(4)][encrypted_message]`
    pub fn gss_encrypt(&mut self, message: &[u8]) -> Vec<u8> {
        let encrypted_msg = self.encrypt_rc4.process(message);

        // the MAC input is a second cleartext copy of the whole message, and
        // on token5 that message is the TSCredentials: `Zeroizing` wipes it,
        // and the capacity is reserved up front so no growth can leave an
        // unwiped copy behind in the old allocation (SEC-18). The ciphertext
        // above needs none of this -- `Rc4Cipher::process` encrypts its copy
        // of the message in place.
        let mut mac_input = Zeroizing::new(Vec::with_capacity(4 + message.len()));
        mac_input.extend_from_slice(&self.seq_num.to_le_bytes());
        mac_input.extend_from_slice(message);
        let s1 = hmac_md5(&self.signing_key, &mac_input);
        let encrypted_checksum = self.encrypt_rc4.process(&s1[..8]);

        let seq_bytes = self.seq_num.to_le_bytes();
        // SeqNum is a 32-bit field (MS-NLMP 2.2.2.9.1); CredSSP seals two
        // messages, so the wrap is never reached, but it is the field's own.
        self.seq_num = self.seq_num.wrapping_add(1);

        let mut result = GSS_SIGNATURE_VERSION.to_vec();
        result.extend_from_slice(&encrypted_checksum);
        result.extend_from_slice(&seq_bytes);
        result.extend_from_slice(&encrypted_msg);
        result
    }

    /// GSS_UnwrapEx (MS-NLMP 3.4.4.2, 3.4.3) for a message the server sealed:
    /// RC4-decrypt the payload, then the checksum -- the sender's keystream ran
    /// in that order -- and check the signature before the plaintext is used.
    ///
    /// The comparison is constant time even though the only thing a server can
    /// time here is whether the client keeps talking: it costs nothing and the
    /// key it protects is the session key.
    pub(crate) fn gss_decrypt(&mut self, wrapped: &[u8]) -> Result<Vec<u8>, RdpError> {
        use subtle::ConstantTimeEq;

        let (header, sealed) = wrapped.split_at_checked(GSS_HEADER_LEN).ok_or_else(|| {
            RdpError::Auth("NTLM sealed message shorter than its signature".into())
        })?;
        if header[..4] != GSS_SIGNATURE_VERSION {
            return Err(RdpError::Auth(format!(
                "NTLM message signature version {:02x?}, expected {:02x?}",
                &header[..4],
                GSS_SIGNATURE_VERSION
            )));
        }
        let seq_bytes = self.peer_seq_num.to_le_bytes();
        if header[12..16] != seq_bytes {
            return Err(RdpError::Auth(format!(
                "NTLM sealed message seqNum {:02x?}, expected {:02x?}",
                &header[12..16],
                seq_bytes
            )));
        }

        let plain = self.decrypt_rc4.process(sealed);
        let checksum = self.decrypt_rc4.process(&header[4..12]);
        let expected = hmac_md5(&self.verify_key, &[&seq_bytes[..], &plain].concat());
        // On a mismatch the RC4 stream has already moved past this message
        // while peer_seq_num has not, so this end can unseal nothing after
        // it; that is fine, since a refused pubKeyAuth ends the login.
        if bool::from(checksum.ct_eq(&expected[..8])) {
            self.peer_seq_num = self.peer_seq_num.wrapping_add(1);
            Ok(plain)
        } else {
            Err(RdpError::Auth(
                "NTLM sealed message checksum mismatch".into(),
            ))
        }
    }
}

/// Source of the client challenge and the ExportedSessionKey
/// (MS-NLMP 3.1.5.1.2). Injectable so the MS-NLMP 4.2.4 known-answer tests
/// can fix the bytes the protocol otherwise draws at random.
pub trait NtlmRng {
    /// Fill `buf` with cryptographically strong random bytes.
    ///
    /// All or nothing: on `Err` the caller abandons the exchange rather than
    /// using whatever was written, since a partially filled client challenge
    /// would be a predictable one.
    ///
    /// # Errors
    ///
    /// [`RdpError::Crypto`] when the platform has no entropy to give. That
    /// ends the login: there is no weaker fallback.
    fn fill(&mut self, buf: &mut [u8]) -> Result<(), RdpError>;
}

/// The platform CSPRNG through `getrandom` (`crypto.getRandomValues` on
/// wasm32, `getrandom(2)` or `/dev/urandom` on native).
pub(crate) struct OsRng;

impl NtlmRng for OsRng {
    fn fill(&mut self, buf: &mut [u8]) -> Result<(), RdpError> {
        getrandom::fill(buf).map_err(|e| RdpError::Crypto(format!("getrandom failed: {e}")))
    }
}

/// Windows FILETIME (100 ns ticks since 1601-01-01, little-endian) used as
/// the NTLMv2 timestamp when the server sends no MsvAvTimestamp
/// (MS-NLMP 3.3.2). Injectable for the same reason as [`NtlmRng`].
pub type Clock = Box<dyn FnMut() -> [u8; 8]>;

/// The password lives here for as long as the CredSSP exchange runs, so it is
/// wiped when the context is dropped (SEC-18). `Zeroizing` rather than a wipe
/// in `Drop` because it also covers the replacement when the field is assigned.
pub struct Ntlm {
    /// Domain to authenticate against, uppercased into NTOWFv2 exactly as
    /// given. Empty for a local account.
    pub domain: String,
    /// Account name. NTOWFv2 uppercases it (MS-NLMP 3.3.2), so its case here
    /// does not affect the result, but it is sent as written in the
    /// Authenticate message.
    pub user: String,
    /// Cleartext password. `Zeroizing` rather than a wipe in `Drop` so that
    /// assigning over the field also wipes what was there (SEC-18).
    pub password: Zeroizing<String>,
    negotiate_bytes: Vec<u8>,
    rng: Box<dyn NtlmRng>,
    clock: Clock,
}

impl Drop for Ntlm {
    fn drop(&mut self) {
        // `password` wipes itself; the account name is not a secret but costs
        // nothing to clear, and `negotiate_bytes` is plain protocol text.
        self.domain.zeroize();
        self.user.zeroize();
    }
}

impl ZeroizeOnDrop for Ntlm {}

impl Ntlm {
    /// A context using the platform CSPRNG and the real clock. This is what
    /// a session uses; [`with_rng_and_clock`](Self::with_rng_and_clock)
    /// exists for the MS-NLMP 4.2.4 known-answer tests.
    pub fn new(domain: &str, user: &str, password: &str) -> Self {
        Self::with_rng_and_clock(
            domain,
            user,
            password,
            Box::new(OsRng),
            Box::new(current_windows_timestamp),
        )
    }

    /// Same as [`Ntlm::new`] with the random source and the clock supplied
    /// by the caller.
    pub fn with_rng_and_clock(
        domain: &str,
        user: &str,
        password: &str,
        rng: Box<dyn NtlmRng>,
        clock: Clock,
    ) -> Self {
        Ntlm {
            domain: domain.to_string(),
            user: user.to_string(),
            password: Zeroizing::new(password.to_string()),
            negotiate_bytes: Vec::new(),
            rng,
            clock,
        }
    }

    /// Random bytes from the same injectable source as the client challenge,
    /// for the CredSSP clientNonce (MS-CSSP 3.1.5), which the NLA layer draws
    /// once the NTLM exchange has taken what it needs.
    pub(crate) fn fill_random(&mut self, buf: &mut [u8]) -> Result<(), RdpError> {
        self.rng.fill(buf)
    }

    /// The NEGOTIATE_MESSAGE (MS-NLMP 2.2.1.1): 32 bytes, no Version, empty
    /// DomainName and Workstation.
    pub fn get_negotiate_message(&mut self) -> Vec<u8> {
        let mut msg = Vec::new();
        msg.extend_from_slice(b"NTLMSSP\0");
        msg.extend_from_slice(&1u32.to_le_bytes());
        msg.extend_from_slice(&NTLM_NEGOTIATE_FLAGS.to_le_bytes());
        // DomainName: len=0, maxLen=0, offset=0
        msg.extend_from_slice(&[0u8; 8]);
        // Workstation: len=0, maxLen=0, offset=0
        msg.extend_from_slice(&[0u8; 8]);
        // No Version field (NTLMSSP_NEGOTIATE_VERSION not set)
        self.negotiate_bytes = msg.clone();
        msg
    }

    /// Build NTLM AUTHENTICATE message, returning (message_bytes, NtlmSecurity).
    /// MS-NLMP 2.2.1.3, computed as 3.1.5.1.2 and 3.3.2 say.
    ///
    /// # Errors
    ///
    /// [`RdpError::Auth`] for a CHALLENGE_MESSAGE (2.2.1.2) that is short,
    /// lacks its signature or MessageType, promises a Version it does not
    /// carry, drops a flag this client requires or sets one it does not
    /// implement, or whose TargetInfo lies outside it, for a response too
    /// long for the AUTHENTICATE's length fields, and for a CHALLENGE that
    /// asks for a MIC (an MsvAvTimestamp) when
    /// [`get_negotiate_message`](Self::get_negotiate_message) was never
    /// called, since the MIC covers the NEGOTIATE (3.1.5.1.2); [`RdpError::Crypto`]
    /// when the random source fails.
    pub fn get_authenticate_message(
        &mut self,
        challenge: &[u8],
    ) -> Result<(Vec<u8>, NtlmSecurity), RdpError> {
        // MS-NLMP 2.2.1.2: the fixed fields end at byte 48 and the Version
        // field only follows when the server set NTLMSSP_NEGOTIATE_VERSION,
        // so a 48-byte CHALLENGE without the flag is well-formed.
        if challenge.len() < 48 {
            return Err(RdpError::Auth("NTLM challenge too short".into()));
        }
        // Signature and MessageType of a CHALLENGE_MESSAGE (2.2.1.2).
        if challenge[..12] != *b"NTLMSSP\0\x02\0\0\0" {
            return Err(RdpError::Auth(
                "NTLM CHALLENGE lacks its NTLMSSP signature or MessageType 2".into(),
            ));
        }

        let challenge_flags =
            u32::from_le_bytes([challenge[20], challenge[21], challenge[22], challenge[23]]);
        if challenge_flags & NTLMSSP_NEGOTIATE_VERSION != 0 && challenge.len() < 56 {
            return Err(RdpError::Auth(
                "NTLM challenge announces a Version field it does not carry".into(),
            ));
        }
        if let Some((_, name)) = NTLM_REQUIRED_CHALLENGE_FLAGS
            .iter()
            .find(|(mask, _)| challenge_flags & mask == 0)
        {
            return Err(RdpError::Auth(format!("server dropped {name}")));
        }
        if let Some((_, name)) = NTLM_UNSUPPORTED_MODE_FLAGS
            .iter()
            .find(|(mask, _)| challenge_flags & mask != 0)
        {
            return Err(RdpError::Auth(format!("server set {name}")));
        }
        // MS-NLMP 3.1.5.1.2: NegotiateFlags of AUTHENTICATE says what the
        // client will do, so it is the CHALLENGE's flags narrowed to what
        // this code implements. Echoing the rest would claim modes the
        // client never offered and cannot enter (SEC-12).
        // NTLMSSP_NEGOTIATE_VERSION is not echoed but set: MS-NLMP 2.2.2.5
        // has it say that this message carries the Version field, which it
        // always does, so it describes our own layout rather than a mode the
        // server offered. A receiver locates the MIC at 64 plus that field
        // (2.2.1.3), so claiming the field only when the CHALLENGE happened
        // to offer it made winpr read the MIC 8 bytes early (NLMP-MIC).
        let authenticate_flags =
            (challenge_flags & NTLM_SUPPORTED_FLAGS) | NTLMSSP_NEGOTIATE_VERSION;
        let dropped = challenge_flags & !NTLM_SUPPORTED_FLAGS;
        if dropped != 0 {
            log::debug!("[NTLM] CHALLENGE flags {dropped:#010x} not implemented, not echoed");
        }
        let server_challenge = &challenge[24..32];

        let target_info_len = u16::from_le_bytes([challenge[40], challenge[41]]) as usize;
        let target_info_offset =
            u32::from_le_bytes([challenge[44], challenge[45], challenge[46], challenge[47]])
                as usize;
        // The offset is a full u32 and usize is 32 bits on wasm32, so the
        // plain sum wraps there and the slice below would panic; a TargetInfo
        // outside the message is a malformed CHALLENGE, not an empty one
        // (SEC-06, MS-NLMP 2.2.1.2 TargetInfoFields).
        let target_info_end = target_info_offset
            .checked_add(target_info_len)
            .filter(|end| *end <= challenge.len())
            .ok_or_else(|| RdpError::Auth("CHALLENGE TargetInfo out of range".into()))?;
        let target_info = challenge[target_info_offset..target_info_end].to_vec();

        // MS-NLMP 3.1.5.1.2 ties the MIC to MsvAvTimestamp: with it, the MIC
        // is computed and MsvAvFlags announces it; without it there is no
        // timestamp to bind the response to, so say so instead of dropping
        // the protection silently (SEC-09). The same timestamp decides the
        // LmChallengeResponse below, and the MsvAvChannelBindings pair:
        // 3.1.5.1.2 asks for it whenever there is a TargetInfo, but a Windows
        // server sending no MsvAvTimestamp predates Vista (product note
        // <16>) and the pair came with Windows 7 (<19>), and the 4.2.4.3
        // AUTHENTICATE, answering such a CHALLENGE, carries the server's
        // pairs unchanged. So without a timestamp they go back as they came.
        let (target_info, timestamp, stamped) = match get_timestamp_from_target_info(&target_info) {
            Some(ts) => (authenticate_av_pairs(&target_info), ts, true),
            None => {
                log::warn!("[NTLM] CHALLENGE carries no MsvAvTimestamp, sending no MIC");
                (target_info, (self.clock)(), false)
            }
        };

        // Both random values must come from the CSPRNG: an all-zero client
        // challenge makes the NTLMv2 response replayable and an all-zero
        // ExportedSessionKey lets anyone unseal the pubKeyAuth and the
        // TSCredentials, so an RNG failure aborts the login instead
        // (MS-NLMP 3.1.5.1.2).
        let mut client_challenge = [0u8; 8];
        self.rng.fill(&mut client_challenge)?;
        let response_key_nt = ntowfv2(&self.password, &self.user, &self.domain);

        // temp of MS-NLMP 3.3.2: Responserversion(1) ‖ HiResponserversion(1)
        // ‖ Z(6) ‖ Time(8) ‖ ClientChallenge(8) ‖ Z(4) ‖ ServerName ‖ Z(4).
        // The trailing Z(4) is part of the bytes the spec HMACs, so without
        // it NTProofStr misses the MS-NLMP 4.2.4.2.2 vector (NLMP-VECTORS).
        let mut blob = Vec::new();
        blob.extend_from_slice(&[0x01, 0x01]);
        blob.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        blob.extend_from_slice(&timestamp);
        blob.extend_from_slice(&client_challenge);
        blob.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
        blob.extend_from_slice(&target_info);
        blob.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);

        let mut nt_proof_input = server_challenge.to_vec();
        nt_proof_input.extend_from_slice(&blob);
        let nt_proof_str = hmac_md5(&response_key_nt, &nt_proof_input);
        let nt_challenge_response = [nt_proof_str.clone(), blob].concat();

        // MS-NLMP 3.1.5.1.2: after an MsvAvTimestamp the client SHOULD NOT
        // send the LmChallengeResponse and SHOULD send Z(24) instead. The
        // LMv2 response covers less than the NTLMv2 one, NTLMv2's KXKEY never
        // reads it (3.4.5.1) and a server looks at it only once the NT
        // response has failed (3.2.5.1.2), so all it adds is one more value
        // keyed by the password for a listener to attack offline. Without a
        // timestamp the spec asks nothing of it, and the 4.2.4.3
        // AUTHENTICATE, answering such a CHALLENGE, carries LMv2 (4.2.4.2.1):
        // HMAC_MD5(ResponseKeyLM, ServerChallenge || ClientChallenge) ||
        // ClientChallenge (3.3.2), with ResponseKeyLM = LMOWFv2 = NTOWFv2.
        // 24 bytes either way, so the layout does not move.
        let lm_challenge_response = if stamped {
            vec![0u8; 24]
        } else {
            let lm_input = [server_challenge, &client_challenge[..]].concat();
            let lm_hash = hmac_md5(&response_key_nt, &lm_input);
            [&lm_hash[..], &client_challenge[..]].concat()
        };

        // Both keys unseal everything this session sends, so neither is left
        // in the frame after the AUTHENTICATE is built (SEC-18).
        let session_base_key = Zeroizing::new(hmac_md5(&response_key_nt, &nt_proof_str));
        let mut exported_session_key = Zeroizing::new([0u8; 16]);
        self.rng.fill(exported_session_key.as_mut_slice())?;
        let encrypted_random_session_key =
            rc4_crypt(&session_base_key, exported_session_key.as_slice())?;

        let domain_utf16 = to_utf16_le(&self.domain);
        let user_utf16 = to_utf16_le(&self.user);
        // Workstation is empty (2.2.1.3: the field may be zero length)

        // AUTHENTICATE header (2.2.1.3) = 88 bytes: 64 fixed, 8 Version, 16
        // MIC, the MIC always reserved
        let fixed_size = 88usize;
        let lm_offset = fixed_size;
        let nt_offset = lm_offset + lm_challenge_response.len();
        let domain_offset = nt_offset + nt_challenge_response.len();
        let user_offset = domain_offset + domain_utf16.len();
        let workstation_offset = user_offset + user_utf16.len();
        let session_key_offset = workstation_offset; // workstation is empty

        let mut msg = Vec::new();
        msg.extend_from_slice(b"NTLMSSP\0");
        msg.extend_from_slice(&3u32.to_le_bytes());
        msg.extend_from_slice(&payload_field(
            "LmChallengeResponse",
            lm_challenge_response.len(),
            lm_offset,
        )?);
        msg.extend_from_slice(&payload_field(
            "NtChallengeResponse",
            nt_challenge_response.len(),
            nt_offset,
        )?);
        msg.extend_from_slice(&payload_field(
            "DomainName",
            domain_utf16.len(),
            domain_offset,
        )?);
        msg.extend_from_slice(&payload_field("UserName", user_utf16.len(), user_offset)?);
        msg.extend_from_slice(&payload_field("Workstation", 0, workstation_offset)?);
        msg.extend_from_slice(&payload_field(
            "EncryptedRandomSessionKey",
            encrypted_random_session_key.len(),
            session_key_offset,
        )?);
        msg.extend_from_slice(&authenticate_flags.to_le_bytes());

        // Version (8 bytes): Windows 6.0.6002, always present, which is the
        // other half of always claiming NTLMSSP_NEGOTIATE_VERSION above. The
        // two have to agree or the MIC below is not where the receiver looks.
        msg.push(6);
        msg.push(0);
        msg.extend_from_slice(&6002u16.to_le_bytes());
        msg.push(0);
        msg.push(0);
        msg.push(0);
        msg.push(0x0F);

        // MIC placeholder at offset 72 (16 zero bytes)
        let mic_offset = msg.len();
        msg.extend_from_slice(&[0u8; 16]);

        // Payload
        msg.extend_from_slice(&lm_challenge_response);
        msg.extend_from_slice(&nt_challenge_response);
        msg.extend_from_slice(&domain_utf16);
        msg.extend_from_slice(&user_utf16);
        // workstation: empty
        msg.extend_from_slice(&encrypted_random_session_key);

        // Compute and inject MIC when server provided timestamp, over the
        // AUTHENTICATE as built above, its Z(24) LmChallengeResponse
        // included. It covers the NEGOTIATE this client sent (MS-NLMP
        // 3.1.5.1.2), so without one there is no MIC to sign: a caller that
        // skipped `get_negotiate_message` gets an error, not a MIC over two
        // messages that no server checks against (audit 2026-10-22, TST-010).
        if stamped {
            if self.negotiate_bytes.is_empty() {
                return Err(RdpError::Auth(
                    "NTLM: an AUTHENTICATE with a MIC answers this client's NEGOTIATE, and none \
                     was made"
                        .into(),
                ));
            }
            let mut mic_input = self.negotiate_bytes.clone();
            mic_input.extend_from_slice(challenge);
            mic_input.extend_from_slice(&msg);
            let mic = hmac_md5(exported_session_key.as_slice(), &mic_input);
            msg[mic_offset..mic_offset + 16].copy_from_slice(&mic[..16]);
        }

        let security = NtlmSecurity::new(exported_session_key.as_slice());
        Ok((msg, security))
    }
}

/// One payload descriptor of the AUTHENTICATE message: `Len`, `MaxLen` and
/// `BufferOffset` as MS-NLMP 2.2.1.3 lays them out, two 16-bit lengths and a
/// 32-bit offset, all little-endian.
///
/// The lengths are the reason this is a function. NtChallengeResponse is the
/// server's TargetInfo plus the 48 fixed bytes of `temp` (MS-NLMP 3.3.2),
/// and TargetInfo is whatever the CHALLENGE carried, up to the 0xFFFF its
/// own length field can hold. Casting the sum to u16 wrapped it: a CHALLENGE
/// with a 65535-byte TargetInfo produced an AUTHENTICATE that announced 47
/// bytes of a response 65583 bytes long. A payload that does not fit the
/// field that describes it is not a message this client can send, so it is
/// refused here rather than sent malformed.
fn payload_field(name: &str, len: usize, offset: usize) -> Result<[u8; 8], RdpError> {
    let field_len = u16::try_from(len).map_err(|_| {
        RdpError::Auth(format!(
            "NTLM {name} is {len} bytes, past the 16-bit length field"
        ))
    })?;
    let field_offset = u32::try_from(offset).map_err(|_| {
        RdpError::Auth(format!(
            "NTLM {name} starts at {offset}, past the 32-bit offset field"
        ))
    })?;
    let mut out = [0u8; 8];
    out[0..2].copy_from_slice(&field_len.to_le_bytes());
    out[2..4].copy_from_slice(&field_len.to_le_bytes());
    out[4..8].copy_from_slice(&field_offset.to_le_bytes());
    Ok(out)
}

/// UTF-16LE encoding, which is how MS-NLMP 2.2.1.3 and MS-CSSP 2.2.1.2.1
/// carry the account name and the password.
///
/// The buffer is sized up front and never grows (SEC-18): `collect` from a
/// `flat_map` reallocates as it fills, and every block it abandons on the way
/// is freed with a partial copy of the cleartext in it, which no `Zeroizing`
/// around the finished value can reach. UTF-8 spends at least one byte per
/// UTF-16 code unit -- a code point below U+10000 is 1 to 3 bytes for one
/// unit, one above it is 4 bytes for the two units of a surrogate pair -- so
/// `2 * s.len()` is an upper bound on the output and the capacity holds.
pub fn to_utf16_le(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 2);
    for unit in s.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    debug_assert!(
        out.len() <= s.len() * 2,
        "UTF-16 output outgrew its capacity"
    );
    out
}

/// MD4 of `data`, 16 bytes. NTLM's password hash is MD4 of the UTF-16LE
/// password; the algorithm is broken for every other purpose and is here
/// only because MS-NLMP specifies it.
pub fn md4_hash(data: &[u8]) -> Vec<u8> {
    let mut hasher = Md4::new();
    hasher.update(data);
    hasher.finalize().to_vec()
}

/// HMAC-MD5 of `data` under `key`, 16 bytes. The workhorse of NTLMv2: the
/// response, the proof and the session key derivations are all built from it.
///
/// Any key length is accepted — HMAC pads or hashes the key to the block
/// size — so this cannot fail.
pub fn hmac_md5(key: &[u8], data: &[u8]) -> Vec<u8> {
    use hmac::KeyInit;
    let mut mac = HmacMd5::new_from_slice(key).expect("HMAC-MD5");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// One-shot RC4 of `data` under `key`, for the places MS-NLMP encrypts a
/// single value with a fresh cipher — the EncryptedRandomSessionKey above
/// all. Not for a stream: use [`Rc4Cipher`] where the state has to persist.
///
/// # Errors
///
/// [`RdpError::Auth`] if `key` is not 16 bytes. This client negotiates
/// NTLMSSP_NEGOTIATE_128, so every key it handles is.
pub fn rc4_crypt(key: &[u8], data: &[u8]) -> Result<Vec<u8>, RdpError> {
    Ok(Rc4Cipher::from_slice(key)?.process(data))
}

/// NTOWFv2 of MS-NLMP 3.3.2. The result is a password equivalent, so it comes
/// back in `Zeroizing`; so are the UTF-16 copy of the password and the MD4
/// hash this builds it from, and both are wiped here (SEC-18).
pub fn ntowfv2(password: &str, user: &str, domain: &str) -> Zeroizing<Vec<u8>> {
    let pass_utf16 = Zeroizing::new(to_utf16_le(password));
    let pass_hash = Zeroizing::new(md4_hash(&pass_utf16));
    let mut input = to_utf16_le(&upper_case_user(user));
    input.extend_from_slice(&to_utf16_le(domain));
    Zeroizing::new(hmac_md5(&pass_hash, &input))
}

/// `Uppercase(UserName)` of NTOWFv2 (MS-NLMP 3.3.2) as Windows computes it,
/// one UTF-16 code unit for one: a character whose Unicode upper case is
/// several (`ß`, ligatures), or one outside the Basic Multilingual Plane, is
/// left as it is rather than expanded as `str::to_uppercase` does.
fn upper_case_user(user: &str) -> String {
    user.chars()
        .map(|c| {
            if c.len_utf16() != 1 {
                return c;
            }
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(u), None) if u.len_utf16() == 1 => u,
                _ => c,
            }
        })
        .collect()
}

/// One AV_PAIR (MS-NLMP 2.2.2.1) of a TargetInfo.
pub(crate) struct AvPair<'a> {
    /// AvId.
    pub(crate) id: u16,
    /// Value, AvLen bytes.
    pub(crate) value: &'a [u8],
    /// The whole pair as it was on the wire, header included.
    pub(crate) raw: &'a [u8],
}

/// The AV_PAIRs of a TargetInfo (MS-NLMP 2.2.2.1), in order, up to MsvAvEOL
/// or the first pair whose AvLen runs past the buffer, whichever comes
/// first. The one walker of AV pairs: the server's TargetInfo is untrusted,
/// and two walkers with different stop rules read one list two ways (CL-31).
pub(crate) fn av_pairs(target_info: &[u8]) -> impl Iterator<Item = AvPair<'_>> {
    let mut rest = target_info;
    std::iter::from_fn(move || {
        let header = rest.get(..4)?;
        let id = u16::from_le_bytes([header[0], header[1]]);
        let av_len = usize::from(u16::from_le_bytes([header[2], header[3]]));
        if id == MSV_AV_EOL {
            return None;
        }
        let raw = rest.get(..4 + av_len)?;
        rest = &rest[raw.len()..];
        Some(AvPair {
            id,
            value: &raw[4..],
            raw,
        })
    })
}

/// The first well-formed MsvAvTimestamp (eight bytes) of a TargetInfo.
fn get_timestamp_from_target_info(target_info: &[u8]) -> Option<[u8; 8]> {
    av_pairs(target_info)
        .find(|pair| pair.id == MSV_AV_TIMESTAMP && pair.value.len() == 8)
        .and_then(|pair| pair.value.try_into().ok())
}

/// The AvPairs of the client's NTLMv2_CLIENT_CHALLENGE (MS-NLMP 2.2.2.7)
/// after a CHALLENGE with an MsvAvTimestamp, built from the server's pairs as
/// 3.1.5.1.2 says.
///
/// A client that sends a MIC has to announce it, by setting bit 0x00000002
/// of MsvAvFlags. Windows and winpr-based servers skip the MIC check when
/// that bit is clear, so a MIC without it is dead weight. Copy the server's
/// pairs and set the bit in an existing MsvAvFlags rather than appending a
/// second one. An MsvAvFlags whose AvLen is not four is malformed (2.2.2.1)
/// and dropped, as is any MsvAvFlags after the first, so the list carries
/// exactly one (CL-30).
///
/// Then the MsvAvChannelBindings the client SHOULD send, Z(16): this client
/// has no channel binding hash to give NTLM, since CredSSP binds the login to
/// the server's TLS key itself, through pubKeyAuth (MS-CSSP 3.1.5). The pair
/// speaks for the client, so one the server put in its CHALLENGE is dropped
/// rather than copied back beside it (CL-29). It follows the server's pairs
/// and MsvAvFlags, the order FreeRDP's client writes them in, and MsvAvEOL
/// ends the list (2.2.2.1: last, the others in any order). The copy ends
/// where [`av_pairs`] does.
fn authenticate_av_pairs(target_info: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(target_info.len() + 8 + 4 + NO_CHANNEL_BINDINGS.len());
    let mut flag_written = false;
    for pair in av_pairs(target_info) {
        if pair.id == MSV_AV_CHANNEL_BINDINGS {
            continue;
        }
        if pair.id != MSV_AV_FLAGS {
            out.extend_from_slice(pair.raw);
            continue;
        }
        if let (false, Ok(bytes)) = (flag_written, <[u8; 4]>::try_from(pair.value)) {
            out.extend_from_slice(&av_pair_header(MSV_AV_FLAGS, 4));
            out.extend_from_slice(
                &(u32::from_le_bytes(bytes) | MSV_AV_FLAGS_MIC_PRESENT).to_le_bytes(),
            );
            flag_written = true;
        }
    }
    if !flag_written {
        out.extend_from_slice(&av_pair_header(MSV_AV_FLAGS, 4));
        out.extend_from_slice(&MSV_AV_FLAGS_MIC_PRESENT.to_le_bytes());
    }
    out.extend_from_slice(&av_pair_header(MSV_AV_CHANNEL_BINDINGS, 16));
    out.extend_from_slice(&NO_CHANNEL_BINDINGS);
    out.extend_from_slice(&av_pair_header(MSV_AV_EOL, 0));
    out
}

/// AvId and AvLen of an AV_PAIR (MS-NLMP 2.2.2.1).
fn av_pair_header(av_id: u16, av_len: u16) -> [u8; 4] {
    let [id_lo, id_hi] = av_id.to_le_bytes();
    let [len_lo, len_hi] = av_len.to_le_bytes();
    [id_lo, id_hi, len_lo, len_hi]
}

/// FILETIME ticks between 1601-01-01 and the Unix epoch (MS-DTYP 2.3.3).
const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;

/// FILETIME ticks (100 ns units since 1601-01-01, MS-DTYP 2.3.3) for a
/// duration measured from the Unix epoch.
///
/// Saturating at every step, not only the multiplication: the clock below is
/// `Date.now()` on wasm32, so a clock set far enough into the future reaches
/// ticks that leave u64, and one plain `+` in the chain turns that into a
/// panic under debug assertions and a garbage FILETIME in release. A
/// timestamp pinned to u64::MAX is outside any server's freshness window,
/// which is the honest outcome for a clock that far off.
///
/// Only the forward direction is covered here, because a `Duration` cannot
/// carry the other one; `unix_duration_from_millis` clamps the backward one
/// away before a reading reaches this.
fn windows_ticks(since_epoch: Duration) -> u64 {
    since_epoch
        .as_secs()
        .saturating_mul(10_000_000)
        .saturating_add(u64::from(since_epoch.subsec_nanos() / 100))
        .saturating_add(FILETIME_UNIX_EPOCH)
}

/// A `Date.now()`-style reading (milliseconds since the Unix epoch) as a
/// `Duration`, for every value an f64 can hold.
///
/// The browser hands out an f64 the page can drive anywhere, and a
/// `Duration` only measures forward from the epoch, so both ends are clamped
/// here rather than left to a conversion that traps. A reading at or below
/// zero -- a machine clock set before 1970, or a page that has replaced
/// `Date.now` -- and a NaN reading both become the epoch, which stamps the
/// FILETIME epoch: stale, refused by any server that enforces a freshness
/// window, and not a trap (SEC-13). The f64 -> u64 cast saturates at
/// u64::MAX, and `windows_ticks` saturates that into a FILETIME.
fn unix_duration_from_millis(millis: f64) -> Duration {
    if millis.is_nan() || millis <= 0.0 {
        return Duration::ZERO;
    }
    // The two ends this conversion could get wrong are handled above and by
    // the saturating cast itself, as the doc comment sets out: NaN and
    // everything at or below zero became the epoch, and a reading past
    // u64::MAX saturates there rather than trapping.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the saturating f64 -> u64 cast is the clamp this function documents"
    )]
    Duration::from_millis(millis as u64)
}

/// Milliseconds since the Unix epoch, as the platform reports them: what the
/// browser's `Date.now()` returns, and the same reading from std's clock on
/// every other target.
///
/// This is the only thing in the crate that branches on the target, and it
/// branches on nothing but where the number comes from. std has no clock on
/// wasm32; `web_time::SystemTime::now()`, which does, reads
/// `js_sys::Date::now() as i64` and unwraps the i64 -> u64 conversion
/// (web-time 1.1.0, src/time/system_time.rs:19-25), so a negative reading
/// panics inside the dependency and traps the module before a clamp of ours
/// could run. Reading the JS clock here keeps every decision either arm
/// makes in `unix_duration_from_millis`, on the path the native tests run.
/// Milliseconds are the resolution `Date.now()` has, and are far finer than
/// any server's freshness window.
#[cfg(not(target_arch = "wasm32"))]
fn unix_millis_now() -> f64 {
    // A clock set before 1970 makes `duration_since` report Err here and
    // makes `Date.now()` negative on the other arm, so report it the way the
    // browser does and let the one clamp handle both.
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(-1.0, |since_epoch| since_epoch.as_millis() as f64)
}

#[cfg(target_arch = "wasm32")]
fn unix_millis_now() -> f64 {
    js_sys::Date::now()
}

/// The wall clock as a duration since the Unix epoch. Never an error, never
/// a panic, on either target.
fn unix_time_now() -> Duration {
    unix_duration_from_millis(unix_millis_now())
}

fn current_windows_timestamp() -> [u8; 8] {
    windows_ticks(unix_time_now()).to_le_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::cell::Cell;
    use std::rc::Rc;

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// A 128-bit RC4 key written as hex.
    fn key16(s: &str) -> [u8; 16] {
        hex(s).try_into().unwrap()
    }

    // ── MS-NLMP 4.2.1 common values

    const SERVER_CHALLENGE: [u8; 8] = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
    const CLIENT_CHALLENGE: [u8; 8] = [0xaa; 8];
    const RANDOM_SESSION_KEY: [u8; 16] = [0x55; 16];
    const NTOWFV2_4_2_4_1_1: &str = "0c868a403bfd7a93a3001ef22ef02e3f";
    /// TargetInfo of the 4.2.4.3 CHALLENGE: NbDomainName "Domain",
    /// NbComputerName "Server", EOL.
    const TARGET_INFO: &str =
        "02000c0044006f006d00610069006e00 01000c00530065007200760065007200 00000000";

    /// The MS-NLMP 4.2.4.3 CHALLENGE NegotiateFlags minus
    /// NTLMSSP_NEGOTIATE_VERSION: everything the client requires, and
    /// nothing that promises trailing bytes.
    const SPEC_FLAGS_WITHOUT_VERSION: u32 = 0xE28A_8233 & !NTLMSSP_NEGOTIATE_VERSION;

    /// The CHALLENGE_MESSAGE of MS-NLMP 4.2.4.3 (104 bytes).
    fn challenge_4_2_4_3() -> Vec<u8> {
        hex(
            "4e544c4d53535000 02000000 0c000c00 38000000 33828ae2 0123456789abcdef \
             0000000000000000 24002400 44000000 0600701700 00000f \
             530065007200760065007200 \
             02000c0044006f006d00610069006e00 01000c00530065007200760065007200 00000000",
        )
    }

    /// A CHALLENGE with only a TargetInfo (no TargetName), Version present.
    fn challenge_with_target_info(flags: u32, target_info: &[u8]) -> Vec<u8> {
        let mut msg = b"NTLMSSP\0".to_vec();
        msg.extend_from_slice(&2u32.to_le_bytes());
        msg.extend_from_slice(&[0, 0, 0, 0, 56, 0, 0, 0]); // TargetName: empty at 56
        msg.extend_from_slice(&flags.to_le_bytes());
        msg.extend_from_slice(&SERVER_CHALLENGE);
        msg.extend_from_slice(&[0u8; 8]); // Reserved
        msg.extend_from_slice(&(target_info.len() as u16).to_le_bytes());
        msg.extend_from_slice(&(target_info.len() as u16).to_le_bytes());
        msg.extend_from_slice(&56u32.to_le_bytes());
        msg.extend_from_slice(&[0x06, 0x00, 0x70, 0x17, 0x00, 0x00, 0x00, 0x0f]);
        msg.extend_from_slice(target_info);
        msg
    }

    fn av_pair(id: u16, value: &[u8]) -> Vec<u8> {
        let mut out = id.to_le_bytes().to_vec();
        out.extend_from_slice(&(value.len() as u16).to_le_bytes());
        out.extend_from_slice(value);
        out
    }

    // ── scripted RNG and clock

    struct FixedRng(Vec<u8>);

    impl NtlmRng for FixedRng {
        fn fill(&mut self, buf: &mut [u8]) -> Result<(), RdpError> {
            let take: Vec<u8> = self.0.drain(..buf.len()).collect();
            buf.copy_from_slice(&take);
            Ok(())
        }
    }

    struct FailingRng;

    impl NtlmRng for FailingRng {
        fn fill(&mut self, _buf: &mut [u8]) -> Result<(), RdpError> {
            Err(RdpError::Crypto("no entropy".into()))
        }
    }

    fn spec_rng() -> Box<dyn NtlmRng> {
        Box::new(FixedRng(
            [&CLIENT_CHALLENGE[..], &RANDOM_SESSION_KEY[..]].concat(),
        ))
    }

    /// Ntlm with the 4.2.1 credentials, client challenge, session key and a
    /// zero Time.
    fn spec_ntlm() -> Ntlm {
        Ntlm::with_rng_and_clock(
            "Domain",
            "User",
            "Password",
            spec_rng(),
            Box::new(|| [0u8; 8]),
        )
    }

    /// (len, offset) of an AUTHENTICATE field header at `at`.
    fn field(msg: &[u8], at: usize) -> (usize, usize) {
        let len = u16::from_le_bytes([msg[at], msg[at + 1]]) as usize;
        let off = u32::from_le_bytes([msg[at + 4], msg[at + 5], msg[at + 6], msg[at + 7]]) as usize;
        (len, off)
    }

    fn payload(msg: &[u8], at: usize) -> Vec<u8> {
        let (len, off) = field(msg, at);
        msg[off..off + len].to_vec()
    }

    // ── primitives against published vectors

    #[test]
    fn md4_matches_rfc_1320_vectors() {
        assert_eq!(md4_hash(b""), hex("31d6cfe0d16ae931b73c59d7e0c089c0"));
        assert_eq!(md4_hash(b"abc"), hex("a448017aaf21d8525fc10ae87aa6729d"));
    }

    #[test]
    fn hmac_md5_matches_rfc_2202_vector_1() {
        assert_eq!(
            hmac_md5(&[0x0b; 16], b"Hi There"),
            hex("9294727a3638bb1c13f48ef8158bfc9d")
        );
    }

    #[test]
    fn to_utf16_le_encodes_bmp_and_surrogate_pairs() {
        assert_eq!(to_utf16_le(""), Vec::<u8>::new());
        assert_eq!(to_utf16_le("Ab"), vec![0x41, 0x00, 0x62, 0x00]);
        assert_eq!(to_utf16_le("é"), vec![0xE9, 0x00]);
        assert_eq!(to_utf16_le("😀"), vec![0x3D, 0xD8, 0x00, 0xDE]);
    }

    #[test]
    fn ntlm_ntowfv2_matches_ms_nlmp_4_2_4_1_1() {
        assert_eq!(
            ntowfv2("Password", "User", "Domain").as_slice(),
            hex(NTOWFV2_4_2_4_1_1)
        );
    }

    /// NTOWFv2 upper-cases the user name only (MS-NLMP 3.3.2).
    #[test]
    fn ntowfv2_uppercases_the_user_but_not_the_domain() {
        let spec = hex(NTOWFV2_4_2_4_1_1);
        assert_eq!(ntowfv2("Password", "user", "Domain").as_slice(), spec);
        assert_eq!(ntowfv2("Password", "USER", "Domain").as_slice(), spec);
        assert_ne!(ntowfv2("Password", "User", "DOMAIN").as_slice(), spec);
        assert_ne!(ntowfv2("password", "User", "Domain").as_slice(), spec);
    }

    /// CL-15 (inventory 2026-10-17): Windows upper-cases a name character
    /// by character, one for one, so a character whose Unicode upper case is
    /// several (`ß` to `SS`, `ﬁ` to `FI`) stays as it is; full Unicode case
    /// mapping gave another NTOWFv2 and a login refused as a wrong password.
    #[test]
    fn ntowfv2_upper_cases_one_character_for_one() {
        assert_eq!(upper_case_user("straße"), "STRAßE");
        assert_eq!(upper_case_user("ﬁx"), "ﬁX");
        assert_eq!(upper_case_user("åker"), "ÅKER");
        assert_eq!(upper_case_user("\u{10428}"), "\u{10428}");
        assert_eq!(
            ntowfv2("Password", "straße", "Domain").as_slice(),
            ntowfv2("Password", "STRAßE", "Domain").as_slice()
        );
        assert_ne!(
            ntowfv2("Password", "straße", "Domain").as_slice(),
            ntowfv2("Password", "STRASSE", "Domain").as_slice()
        );
    }

    #[test]
    fn ntlm_session_base_key_matches_ms_nlmp_4_2_4_1_3() {
        let ntproof = hex("68cd0ab851e51c96aabc927bebef6a1c");
        assert_eq!(
            hmac_md5(&hex(NTOWFV2_4_2_4_1_1), &ntproof),
            hex("8de40ccadbc14a82f15cb0ad0de95ca3")
        );
    }

    #[test]
    fn ntlm_rc4_matches_ms_nlmp_4_2_4_2_3() {
        let session_base_key = hex("8de40ccadbc14a82f15cb0ad0de95ca3");
        assert_eq!(
            rc4_crypt(&session_base_key, &RANDOM_SESSION_KEY).unwrap(),
            hex("c5dad2544fc9799094ce1ce90bc9d03e")
        );
    }

    #[test]
    fn rc4_rejects_a_key_that_is_not_128_bits() {
        // every NTLM key is a 128-bit MD5/HMAC-MD5 output (MS-NLMP 3.1.5.1.2,
        // 3.4.5.2); anything else comes back as an error, not a panic
        assert!(rc4_crypt(&[], b"Plaintext").is_err());
        assert!(rc4_crypt(&[0x55; 8], b"Plaintext").is_err());
        assert!(rc4_crypt(&[0x55; 16], b"Plaintext").is_ok());
    }

    #[test]
    fn rc4_cipher_continues_its_keystream_across_calls() {
        let key = key16("59f600973cc4960a25480a7c196e4c58");
        let mut cipher = Rc4Cipher::new(&key);
        let a = cipher.process(&[1, 2, 3, 4, 5]);
        let b = cipher.process(&[6, 7, 8]);
        assert_eq!(
            [a, b].concat(),
            rc4_crypt(&key, &[1, 2, 3, 4, 5, 6, 7, 8]).unwrap()
        );
    }

    // ── NtlmSecurity: MS-NLMP 4.2.4.4 GSS_WrapEx

    #[test]
    fn ntlm_security_derives_the_client_to_server_keys_of_ms_nlmp_4_2_4_4() {
        let security = NtlmSecurity::new(&RANDOM_SESSION_KEY);
        assert_eq!(
            security.signing_key.as_slice(),
            hex("4788dc861b4782f35d43fd98fe1a2d39")
        );
        assert_eq!(security.seq_num, 0);
        // the sealing key is only observable through the keystream
        let mut probe = Rc4Cipher::new(&key16("59f600973cc4960a25480a7c196e4c58"));
        let mut security = security;
        assert_eq!(
            security.gss_encrypt(&[0; 4])[16..],
            probe.process(&[0; 4])[..]
        );
    }

    #[test]
    fn ntlm_gss_wrap_matches_ms_nlmp_4_2_4_4() {
        let mut security = NtlmSecurity::new(&RANDOM_SESSION_KEY);
        let wrapped = security.gss_encrypt(&to_utf16_le("Plaintext"));
        assert_eq!(
            wrapped,
            hex("01000000 7fb38ec5c55d4976 00000000 54e50165bf1936dc996020c1811b0f06fb5f")
        );
        assert_eq!(security.seq_num, 1);
    }

    #[test]
    fn gss_encrypt_increments_the_sequence_and_keeps_the_rc4_state() {
        let mut security = NtlmSecurity::new(&RANDOM_SESSION_KEY);
        let first = security.gss_encrypt(&to_utf16_le("Plaintext"));
        let second = security.gss_encrypt(b"second");
        assert_eq!(&second[..4], &[1, 0, 0, 0]);
        assert_eq!(&second[12..16], &[1, 0, 0, 0]);

        // same keystream as one RC4 handle that already produced the first
        // message and its 8-byte checksum
        let mut stream = Rc4Cipher::new(&key16("59f600973cc4960a25480a7c196e4c58"));
        stream.process(&[0; 18]);
        stream.process(&[0; 8]);
        assert_eq!(&second[16..], &stream.process(b"second")[..]);

        // signature = RC4(HMAC_MD5(signkey, seq || plaintext)[..8]) with the same stream
        let signing_key = hex("4788dc861b4782f35d43fd98fe1a2d39");
        let mut expected_input = 1u32.to_le_bytes().to_vec();
        expected_input.extend_from_slice(b"second");
        let checksum = hmac_md5(&signing_key, &expected_input);
        assert_eq!(&second[4..12], &stream.process(&checksum[..8])[..]);
        assert_ne!(&first[4..12], &second[4..12]);
    }

    /// The server's end of a session keyed by `esk`: it seals with the
    /// server-to-client keys the client unseals with (MS-NLMP 3.4.5.2,
    /// 3.4.5.3), so its `gss_encrypt` is the server's GSS_WrapEx.
    fn server_side(esk: &[u8]) -> NtlmSecurity {
        let mut server = NtlmSecurity::new(esk);
        std::mem::swap(&mut server.encrypt_rc4, &mut server.decrypt_rc4);
        std::mem::swap(&mut server.signing_key, &mut server.verify_key);
        server
    }

    /// CL-44 (inventory 2026-10-17): `gss_decrypt` reads wire bytes; each
    /// of its refusals is reached, and the sequence number moves only on a
    /// message that verified.
    #[test]
    fn gss_decrypt_refuses_short_foreign_and_out_of_sequence_messages() {
        let esk = RANDOM_SESSION_KEY;
        let mut server = server_side(&esk);
        let first = server.gss_encrypt(b"one");
        let second = server.gss_encrypt(b"two");

        let mut client = NtlmSecurity::new(&esk);
        for short in [&first[..0], &first[..15]] {
            assert!(matches!(client.gss_decrypt(short), Err(RdpError::Auth(_))));
        }
        let mut version = first.clone();
        version[0] = 2;
        assert!(
            matches!(client.gss_decrypt(&version), Err(RdpError::Auth(m)) if m.contains("version"))
        );
        assert!(
            matches!(client.gss_decrypt(&second), Err(RdpError::Auth(m)) if m.contains("seqNum"))
        );
        assert_eq!(client.peer_seq_num, 0);
        assert_eq!(client.gss_decrypt(&first).unwrap(), b"one");
        assert_eq!(client.peer_seq_num, 1);

        let mut tampered = second.clone();
        *tampered.last_mut().unwrap() ^= 1;
        let mut fresh = NtlmSecurity::new(&esk);
        fresh.gss_decrypt(&first).unwrap();
        assert!(
            matches!(fresh.gss_decrypt(&tampered), Err(RdpError::Auth(m)) if m.contains("checksum"))
        );
        assert_eq!(fresh.peer_seq_num, 1);
        assert_eq!(client.gss_decrypt(&second).unwrap(), b"two");
    }

    #[test]
    fn gss_encrypt_of_an_empty_message_is_the_16_byte_signature() {
        let mut security = NtlmSecurity::new(&RANDOM_SESSION_KEY);
        let wrapped = security.gss_encrypt(&[]);
        assert_eq!(wrapped.len(), 16);
        assert_eq!(&wrapped[..4], &[1, 0, 0, 0]);
    }

    // ── NEGOTIATE_MESSAGE (MS-NLMP 2.2.1.1)

    #[test]
    fn negotiate_message_is_32_bytes_with_the_fixed_flags() {
        let mut ntlm = Ntlm::new("d", "u", "p");
        let msg = ntlm.get_negotiate_message();
        assert_eq!(
            msg,
            hex("4e544c4d53535000 01000000 35820860 0000000000000000 0000000000000000")
        );
        assert_eq!(NTLM_NEGOTIATE_FLAGS, 0x6008_8235);
        assert_eq!(ntlm.negotiate_bytes, msg);
    }

    // ── AUTHENTICATE_MESSAGE (MS-NLMP 2.2.1.3, 4.2.4.3)

    /// MS-NLMP 2.2.1.2: the fixed fields end at 48 bytes; without
    /// NTLMSSP_NEGOTIATE_VERSION nothing follows them. The accepted message
    /// still has to carry the flags the client requires (SEC-12), so only
    /// the NegotiateFlags field of the 48-byte form is filled in.
    #[test]
    fn authenticate_rejects_a_challenge_shorter_than_48_bytes() {
        let mut ntlm = spec_ntlm();
        assert!(matches!(
            ntlm.get_authenticate_message(&[0; 47]),
            Err(RdpError::Auth(_))
        ));
        let mut fixed_fields_only = [0u8; 48];
        fixed_fields_only[..12].copy_from_slice(b"NTLMSSP\0\x02\0\0\0");
        fixed_fields_only[20..24].copy_from_slice(&SPEC_FLAGS_WITHOUT_VERSION.to_le_bytes());
        assert!(ntlm.get_authenticate_message(&fixed_fields_only).is_ok());
        assert!(matches!(
            spec_ntlm().get_authenticate_message(&[]),
            Err(RdpError::Auth(_))
        ));
    }

    /// CL-16 (inventory 2026-10-17): a CHALLENGE_MESSAGE starts with
    /// Signature `NTLMSSP\0` and MessageType 2 (MS-NLMP 2.2.1.2); anything
    /// else is not one, however well its flags read.
    #[test]
    fn authenticate_refuses_a_challenge_without_its_signature_or_type() {
        let good = challenge_4_2_4_3();
        assert!(spec_ntlm().get_authenticate_message(&good).is_ok());
        for (at, value) in [(0, b'n'), (7, 1), (8, 3), (11, 1)] {
            let mut bad = good.clone();
            bad[at] = value;
            match spec_ntlm().get_authenticate_message(&bad) {
                Err(RdpError::Auth(m)) => assert!(m.contains("CHALLENGE"), "{m}"),
                Err(e) => panic!("byte {at}: {e:?}"),
                Ok(_) => panic!("byte {at}: accepted"),
            }
        }
    }

    /// A CHALLENGE that sets NTLMSSP_NEGOTIATE_VERSION promises the 8-byte
    /// Version field (MS-NLMP 2.2.1.2); 48 bytes is then truncated.
    #[test]
    fn authenticate_rejects_a_48_byte_challenge_that_announces_a_version() {
        let mut ntlm = spec_ntlm();
        let mut challenge = challenge_with_target_info(0xE28A_8233, &[]);
        challenge.truncate(48);
        challenge[44..48].copy_from_slice(&48u32.to_le_bytes());
        assert!(matches!(
            ntlm.get_authenticate_message(&challenge),
            Err(RdpError::Auth(_))
        ));
    }

    /// SEC-06 (second half): the 48-byte CHALLENGE without Version.
    #[test]
    fn ntlm_challenge_without_version_field_is_accepted() {
        let mut ntlm = spec_ntlm();
        let mut challenge = challenge_with_target_info(0xE28A_8233 & !0x0200_0000, &[]);
        challenge.truncate(48);
        challenge[44..48].copy_from_slice(&48u32.to_le_bytes());
        assert!(ntlm.get_authenticate_message(&challenge).is_ok());
    }

    /// Byte-exact AUTHENTICATE for the 4.2.4.3 CHALLENGE with the 4.2.1
    /// client challenge, session key and Time = 0: the layout this client
    /// emits (88-byte header, MIC field, empty workstation) around the
    /// MS-NLMP 4.2.4.2 responses.
    #[test]
    fn authenticate_message_is_byte_exact_for_the_4_2_4_3_challenge() {
        let mut ntlm = spec_ntlm();
        let (msg, _) = ntlm.get_authenticate_message(&challenge_4_2_4_3()).unwrap();

        let mut expected = hex("4e544c4d53535000 03000000 \
             18001800 58000000 \
             54005400 70000000 \
             0c000c00 c4000000 \
             08000800 d0000000 \
             00000000 d8000000 \
             10001000 d8000000 \
             33828ae2 \
             0600721700 00000f \
             00000000000000000000000000000000");
        assert_eq!(expected.len(), 88);
        // LMv2 response (4.2.4.2.1)
        expected.extend_from_slice(&hex("86c35097ac9cec102554764a57cccc19 aaaaaaaaaaaaaaaa"));
        // NTLMv2 response: NTProofStr (4.2.4.2.2) over temp (3.3.2)
        expected.extend_from_slice(&hex("68cd0ab851e51c96aabc927bebef6a1c"));
        expected.extend_from_slice(&hex(
            "0101000000000000 0000000000000000 aaaaaaaaaaaaaaaa 00000000",
        ));
        expected.extend_from_slice(&hex(TARGET_INFO));
        expected.extend_from_slice(&[0; 4]);
        expected.extend_from_slice(&to_utf16_le("Domain"));
        expected.extend_from_slice(&to_utf16_le("User"));
        // EncryptedRandomSessionKey (4.2.4.2.3)
        expected.extend_from_slice(&hex("c5dad2544fc9799094ce1ce90bc9d03e"));
        assert_eq!(expected.len(), 232);
        assert_eq!(msg, expected);
    }

    #[test]
    fn ntlm_compute_response_v2_matches_ms_nlmp_4_2_4_2() {
        let mut ntlm = spec_ntlm();
        let (msg, _) = ntlm.get_authenticate_message(&challenge_4_2_4_3()).unwrap();
        let nt = payload(&msg, 20);
        assert_eq!(&nt[..16], &hex("68cd0ab851e51c96aabc927bebef6a1c")[..]);
        let mut temp = hex("0101000000000000 0000000000000000 aaaaaaaaaaaaaaaa 00000000");
        temp.extend_from_slice(&hex(TARGET_INFO));
        temp.extend_from_slice(&[0; 4]);
        assert_eq!(&nt[16..], &temp[..]);
        assert_eq!(payload(&msg, 52), hex("c5dad2544fc9799094ce1ce90bc9d03e"));
    }

    #[test]
    fn authenticate_layout_matches_ms_nlmp_2_2_1_3() {
        let mut ntlm = spec_ntlm();
        let (msg, _) = ntlm.get_authenticate_message(&challenge_4_2_4_3()).unwrap();
        assert_eq!(&msg[..12], b"NTLMSSP\0\x03\0\0\0");
        let (lm_len, lm_off) = field(&msg, 12);
        let (nt_len, nt_off) = field(&msg, 20);
        let (dom_len, dom_off) = field(&msg, 28);
        let (user_len, user_off) = field(&msg, 36);
        let (ws_len, ws_off) = field(&msg, 44);
        let (key_len, key_off) = field(&msg, 52);
        assert_eq!((lm_len, lm_off), (24, 88));
        assert_eq!((nt_len, nt_off), (16 + 28 + 36 + 4, 112));
        assert_eq!((dom_len, dom_off), (12, 196));
        assert_eq!((user_len, user_off), (8, 208));
        assert_eq!((ws_len, ws_off), (0, 216));
        assert_eq!((key_len, key_off), (16, 216));
        assert_eq!(msg.len(), 232);
        // maxLen always equals len
        for at in [12, 20, 28, 36, 44, 52] {
            assert_eq!(&msg[at..at + 2], &msg[at + 2..at + 4]);
        }
    }

    #[test]
    fn authenticate_always_carries_the_version_field_and_claims_it() {
        // Whatever the CHALLENGE offered: the field and the flag have to
        // agree, because a receiver reads the MIC at 64 plus this field only
        // when the flag is set. A populated field under a clear flag put the
        // MIC 8 bytes past where gnome-remote-desktop looked (NLMP-MIC).
        for challenge in [
            challenge_4_2_4_3(),
            challenge_with_target_info(SPEC_FLAGS_WITHOUT_VERSION, &[]),
        ] {
            let mut ntlm = spec_ntlm();
            let (msg, _) = ntlm.get_authenticate_message(&challenge).unwrap();
            assert_eq!(&msg[64..72], &hex("0600721700 00000f")[..]);
            let flags = u32::from_le_bytes([msg[60], msg[61], msg[62], msg[63]]);
            assert_ne!(flags & NTLMSSP_NEGOTIATE_VERSION, 0);
        }
    }

    #[test]
    fn authenticate_without_server_timestamp_uses_the_clock_and_no_mic() {
        let ts = [0x80, 0x64, 0x39, 0x3F, 0x8A, 0x1D, 0xD7, 0x01];
        let mut ntlm = Ntlm::with_rng_and_clock(
            "Domain",
            "User",
            "Password",
            spec_rng(),
            Box::new(move || ts),
        );
        ntlm.get_negotiate_message();
        let (msg, _) = ntlm.get_authenticate_message(&challenge_4_2_4_3()).unwrap();
        let nt = payload(&msg, 20);
        assert_eq!(&nt[24..32], &ts);
        assert_eq!(&msg[72..88], &[0; 16]);
    }

    #[test]
    fn authenticate_with_server_timestamp_uses_it_and_sets_the_mic() {
        let ts = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
        let target_info = [
            av_pair(1, &to_utf16_le("S")),
            av_pair(7, &ts),
            av_pair(0, &[]),
        ]
        .concat();
        let challenge = challenge_with_target_info(0xE28A_8233, &target_info);
        let clock_calls = Rc::new(Cell::new(0));
        let counter = clock_calls.clone();
        let mut ntlm = Ntlm::with_rng_and_clock(
            "Domain",
            "User",
            "Password",
            spec_rng(),
            Box::new(move || {
                counter.set(counter.get() + 1);
                [0xEE; 8]
            }),
        );
        let negotiate = ntlm.get_negotiate_message();
        let (msg, _) = ntlm.get_authenticate_message(&challenge).unwrap();
        assert_eq!(clock_calls.get(), 0);
        let nt = payload(&msg, 20);
        assert_eq!(&nt[24..32], &ts);
        // the server's pairs in order, then the MsvAvFlags this client adds
        // to announce the MIC (SEC-09), the MsvAvChannelBindings of a client
        // with no channel binding hash (CL-29), then MsvAvEOL
        let expected_av = [
            av_pair(1, &to_utf16_le("S")),
            av_pair(7, &ts),
            av_pair(6, &2u32.to_le_bytes()),
            av_pair(10, &[0; 16]),
            av_pair(0, &[]),
        ]
        .concat();
        // the AV pairs, then the Z(4) that ends temp (MS-NLMP 3.3.2)
        assert_eq!(&nt[44..], &[&expected_av[..], &[0; 4][..]].concat()[..]);

        // MIC = HMAC_MD5(ExportedSessionKey, NEGOTIATE || CHALLENGE || AUTHENTICATE with a zero MIC)
        let mut zeroed = msg.clone();
        zeroed[72..88].fill(0);
        let mic_input = [negotiate, challenge, zeroed].concat();
        let mic = hmac_md5(&RANDOM_SESSION_KEY, &mic_input);
        assert_eq!(&msg[72..88], &mic[..]);
        assert_ne!(&msg[72..88], &[0; 16]);
    }

    /// CL-28: MS-NLMP 3.1.5.1.2 has a client answering a CHALLENGE whose
    /// TargetInfo carries an MsvAvTimestamp send Z(24) instead of the
    /// LmChallengeResponse. The field keeps its 24 bytes and its place, and
    /// the MIC covers the zeroes as sent. Without the timestamp the LMv2
    /// response of 4.2.4.2.1 stays, as the 4.2.4.3 AUTHENTICATE carries it.
    #[test]
    fn authenticate_sends_z24_for_the_lm_response_after_a_server_timestamp() {
        let target_info = [
            av_pair(1, &to_utf16_le("S")),
            av_pair(7, &[1; 8]),
            av_pair(0, &[]),
        ]
        .concat();
        let challenge = challenge_with_target_info(0xE28A_8233, &target_info);
        let mut ntlm = spec_ntlm();
        let negotiate = ntlm.get_negotiate_message();
        let (msg, _) = ntlm.get_authenticate_message(&challenge).unwrap();
        assert_eq!(field(&msg, 12), (24, 88));
        assert_eq!(payload(&msg, 12), [0u8; 24]);
        let mut zeroed = msg.clone();
        zeroed[72..88].fill(0);
        let mic = hmac_md5(
            &RANDOM_SESSION_KEY,
            &[negotiate, challenge, zeroed].concat(),
        );
        assert_eq!(&msg[72..88], &mic[..]);

        let (msg, _) = spec_ntlm()
            .get_authenticate_message(&challenge_4_2_4_3())
            .unwrap();
        assert_eq!(
            payload(&msg, 12),
            hex("86c35097ac9cec102554764a57cccc19 aaaaaaaaaaaaaaaa")
        );
    }

    /// The MIC has to sit where the message's own NegotiateFlags say it does.
    /// MS-NLMP 2.2.1.3 puts the payload at 64 plus the Version field, and a
    /// receiver locates the MIC the same way: winpr, and so
    /// gnome-remote-desktop, reads it at 64 when the flags do not claim
    /// NTLMSSP_NEGOTIATE_VERSION. This client wrote the 8 Version bytes
    /// unconditionally but only claimed the flag when the CHALLENGE offered
    /// it, so against grd's CHALLENGE flags (0x60888235, no Version bit) the
    /// server read eight zeroes and half a MIC and failed the login with
    /// SEC_E_MESSAGE_ALTERED (NLMP-MIC).
    #[test]
    fn authenticate_mic_sits_where_its_own_flags_say_without_a_version_challenge() {
        let ts = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
        let target_info = [
            av_pair(1, &to_utf16_le("S")),
            av_pair(7, &ts),
            av_pair(0, &[]),
        ]
        .concat();
        // The flags gnome-remote-desktop actually sends.
        let challenge = challenge_with_target_info(0x6088_8235, &target_info);
        let mut ntlm = spec_ntlm();
        let negotiate = ntlm.get_negotiate_message();
        let (msg, _) = ntlm.get_authenticate_message(&challenge).unwrap();

        // Locate the MIC from the message alone, as a receiver has to.
        let flags = u32::from_le_bytes([msg[60], msg[61], msg[62], msg[63]]);
        let mic_offset = 64 + usize::from(flags & NTLMSSP_NEGOTIATE_VERSION != 0) * 8;

        let mut zeroed = msg.clone();
        zeroed[mic_offset..mic_offset + 16].fill(0);
        let expected = hmac_md5(
            &RANDOM_SESSION_KEY,
            &[negotiate, challenge, zeroed].concat(),
        );
        assert_eq!(&msg[mic_offset..mic_offset + 16], &expected[..]);
    }

    /// The MIC covers the NEGOTIATE, the CHALLENGE and the AUTHENTICATE
    /// (MS-NLMP 3.1.5.1.2); with no NEGOTIATE sent there is no MIC to sign,
    /// so an AUTHENTICATE that needs one is refused rather than signed over
    /// the last two messages, which no server checks against (audit
    /// 2026-10-22, TST-010). One that needs no MIC, with no MsvAvTimestamp,
    /// is made as before.
    #[test]
    fn authenticate_with_a_mic_needs_the_negotiate_first() {
        let target_info = [av_pair(7, &[1; 8]), av_pair(0, &[])].concat();
        let challenge = challenge_with_target_info(0xE28A_8233, &target_info);
        let mut ntlm = spec_ntlm();
        let Err(RdpError::Auth(message)) = ntlm.get_authenticate_message(&challenge) else {
            panic!("an AUTHENTICATE with a MIC and no NEGOTIATE");
        };
        assert!(message.contains("NEGOTIATE"), "{message}");

        let no_timestamp = challenge_with_target_info(0xE28A_8233, &av_pair(0, &[]));
        assert!(spec_ntlm().get_authenticate_message(&no_timestamp).is_ok());
    }

    /// MS-NLMP 2.2.1.3 gives NtChallengeResponseLen 16 bits, and the
    /// response is the server's TargetInfo plus 48 fixed bytes (3.3.2), so a
    /// TargetInfo near the 16-bit maximum the CHALLENGE can carry makes the
    /// response longer than the field that describes it. Truncating there
    /// sent an AUTHENTICATE claiming 47 bytes of a 65583-byte response.
    #[test]
    fn authenticate_refuses_a_target_info_that_overflows_the_response_length() {
        let target_info = av_pair(1, &vec![0u8; 65531]);
        assert_eq!(target_info.len(), 0xFFFF);
        let challenge = challenge_with_target_info(SPEC_FLAGS_WITHOUT_VERSION, &target_info);
        let mut ntlm = spec_ntlm();
        let Err(err) = ntlm.get_authenticate_message(&challenge) else {
            panic!("a response that does not fit its length field must be refused");
        };
        assert!(
            format!("{err}").contains("NtChallengeResponse"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn ntlm_authenticate_sets_mic_flag_in_av_pairs() {
        let target_info = [av_pair(7, &[1; 8]), av_pair(0, &[])].concat();
        let challenge = challenge_with_target_info(0xE28A_8233, &target_info);
        let mut ntlm = spec_ntlm();
        ntlm.get_negotiate_message();
        let (msg, _) = ntlm.get_authenticate_message(&challenge).unwrap();
        let nt = payload(&msg, 20);
        let av = &nt[44..];
        let mut pos = 0;
        let mut flags = None;
        while pos + 4 <= av.len() {
            let id = u16::from_le_bytes([av[pos], av[pos + 1]]);
            let len = u16::from_le_bytes([av[pos + 2], av[pos + 3]]) as usize;
            pos += 4;
            if id == 6 && len == 4 {
                flags = Some(u32::from_le_bytes([
                    av[pos],
                    av[pos + 1],
                    av[pos + 2],
                    av[pos + 3],
                ]));
            }
            if id == 0 {
                break;
            }
            pos += len;
        }
        assert_eq!(flags.map(|f| f & 0x2), Some(0x2));
        assert_ne!(&msg[72..88], &[0; 16]);
    }

    /// SEC-09, MS-NLMP 3.1.5.1.2 first branch: a server that already sent
    /// MsvAvFlags gets that value back with bit 0x2 added, not a second pair.
    #[test]
    fn ntlm_authenticate_sets_the_mic_bit_in_the_server_msv_av_flags() {
        let target_info = [
            av_pair(6, &1u32.to_le_bytes()),
            av_pair(7, &[1; 8]),
            av_pair(0, &[]),
        ]
        .concat();
        let challenge = challenge_with_target_info(0xE28A_8233, &target_info);
        let mut ntlm = spec_ntlm();
        ntlm.get_negotiate_message();
        let (msg, _) = ntlm.get_authenticate_message(&challenge).unwrap();
        let nt = payload(&msg, 20);
        let expected_av = [
            av_pair(6, &3u32.to_le_bytes()),
            av_pair(7, &[1; 8]),
            av_pair(10, &[0; 16]),
            av_pair(0, &[]),
        ]
        .concat();
        // the AV pairs, then the Z(4) that ends temp (MS-NLMP 3.3.2)
        assert_eq!(&nt[44..], &[&expected_av[..], &[0; 4][..]].concat()[..]);
    }

    /// CL-29, MS-NLMP 3.1.5.1.2: a client with no
    /// ClientChannelBindingsUnhashed (3.1.1.2) sends MsvAvChannelBindings
    /// with Z(16), which 2.2.2.1 defines as "no channel bindings". The pair
    /// is the client's to make: one a server put in its CHALLENGE is not
    /// copied back, so the response carries exactly one, before MsvAvEOL.
    #[test]
    fn authenticate_sends_one_zero_msv_av_channel_bindings() {
        let target_info = [
            av_pair(10, &[0x5a; 16]),
            av_pair(7, &[1; 8]),
            av_pair(10, &[0xa5; 16]),
            av_pair(0, &[]),
        ]
        .concat();
        let challenge = challenge_with_target_info(0xE28A_8233, &target_info);
        let mut ntlm = spec_ntlm();
        ntlm.get_negotiate_message();
        let (msg, _) = ntlm.get_authenticate_message(&challenge).unwrap();
        let nt = payload(&msg, 20);
        let expected_av = [
            av_pair(7, &[1; 8]),
            av_pair(6, &2u32.to_le_bytes()),
            av_pair(10, &[0; 16]),
            av_pair(0, &[]),
        ]
        .concat();
        assert_eq!(&nt[44..], &[&expected_av[..], &[0; 4][..]].concat()[..]);
    }

    /// SEC-06: a TargetInfo outside the CHALLENGE is an error, both for the
    /// offset that wraps a 32-bit usize (0xFFFF_FFF0 + 0x20 on wasm32) and
    /// for a plain out-of-range one; neither is silently treated as empty.
    #[test]
    fn ntlm_challenge_out_of_range_target_info_is_error() {
        for (len, offset) in [
            (0x20u16, 0xFFFF_FFF0u32),
            (0x20, 0x40),
            (0, 0x39),
            (1, 0x38),
        ] {
            let mut challenge = challenge_with_target_info(0xE28A_8233, &[]);
            challenge[40..42].copy_from_slice(&len.to_le_bytes());
            challenge[42..44].copy_from_slice(&len.to_le_bytes());
            challenge[44..48].copy_from_slice(&offset.to_le_bytes());
            let mut ntlm = spec_ntlm();
            assert!(
                matches!(
                    ntlm.get_authenticate_message(&challenge),
                    Err(RdpError::Auth(_))
                ),
                "len={len:#x} offset={offset:#x}"
            );
        }
    }

    /// The boundary that SEC-06 must not break: an empty TargetInfo at the
    /// very end of the message, which is what real servers send.
    #[test]
    fn ntlm_challenge_empty_target_info_at_the_end_is_accepted() {
        let mut challenge = challenge_with_target_info(0xE28A_8233, &[]);
        let end = challenge.len() as u32;
        challenge[44..48].copy_from_slice(&end.to_le_bytes());
        assert!(spec_ntlm().get_authenticate_message(&challenge).is_ok());
    }

    #[test]
    fn ntlm_authenticate_fails_when_rng_fails() {
        let mut ntlm = Ntlm::with_rng_and_clock(
            "Domain",
            "User",
            "Password",
            Box::new(FailingRng),
            Box::new(|| [0; 8]),
        );
        assert!(matches!(
            ntlm.get_authenticate_message(&challenge_4_2_4_3()),
            Err(RdpError::Crypto(_))
        ));
    }

    #[test]
    fn ntlm_challenge_without_extended_session_security_is_error() {
        let challenge = challenge_with_target_info(0xE28A_8233 & !0x0008_0000, &[]);
        let mut ntlm = spec_ntlm();
        assert!(matches!(
            ntlm.get_authenticate_message(&challenge),
            Err(RdpError::Auth(_))
        ));
    }

    /// SEC-12: a CHALLENGE that selects an NTLM mode this client does not
    /// implement is an error naming the flag, not an AUTHENTICATE that
    /// claims the mode back. MS-NLMP 3.2.5.1.1 lets the server keep only
    /// flags the NEGOTIATE offered, and NTLM_NEGOTIATE_FLAGS offers none of
    /// these, so a server setting one is talking to a client it cannot have.
    #[test]
    fn ntlm_challenge_with_unsupported_flags_is_error() {
        for (flag, name) in NTLM_UNSUPPORTED_MODE_FLAGS {
            let challenge = challenge_with_target_info(0xE28A_8233 | flag, &[]);
            let mut ntlm = spec_ntlm();
            match ntlm.get_authenticate_message(&challenge) {
                Err(RdpError::Auth(text)) => assert!(text.contains(name), "{name}: {text}"),
                other => panic!("{name} accepted: {:?}", other.map(|(msg, _)| msg.len())),
            }
        }
    }

    /// SEC-12: a flag the client neither offered nor implements is dropped
    /// from the AUTHENTICATE NegotiateFlags instead of being echoed, so the
    /// server is never told this client is in a mode it is not. The two
    /// shapes are a defined flag this code ignores
    /// (NTLMSSP_NEGOTIATE_IDENTIFY) and a bit with no meaning at all (r4 of
    /// MS-NLMP 2.2.2.5).
    #[test]
    fn authenticate_drops_challenge_flags_the_client_does_not_implement() {
        const NTLMSSP_NEGOTIATE_IDENTIFY: u32 = 0x0010_0000;
        const RESERVED_R4: u32 = 0x0100_0000;
        let challenge =
            challenge_with_target_info(0xE28A_8233 | NTLMSSP_NEGOTIATE_IDENTIFY | RESERVED_R4, &[]);
        let mut ntlm = spec_ntlm();
        let (msg, _) = ntlm.get_authenticate_message(&challenge).unwrap();
        assert_eq!(&msg[60..64], &0xE28A_8233u32.to_le_bytes());
    }

    #[test]
    fn ntlm_default_constructor_draws_fresh_random_bytes() {
        let mut a = Ntlm::new("Domain", "User", "Password");
        let mut b = Ntlm::new("Domain", "User", "Password");
        let (ma, _) = a.get_authenticate_message(&challenge_4_2_4_3()).unwrap();
        let (mb, _) = b.get_authenticate_message(&challenge_4_2_4_3()).unwrap();
        assert_ne!(payload(&ma, 12)[16..], payload(&mb, 12)[16..]);
        assert_ne!(payload(&ma, 52), payload(&mb, 52));
        assert_eq!(a.domain, "Domain");
        assert_eq!(a.user, "User");
        assert_eq!(a.password.as_str(), "Password");
    }

    // ── av_pairs

    /// CL-30 (inventory 2026-10-17): an MsvAvFlags whose AvLen is not four
    /// is dropped rather than copied beside the one this client appends, so
    /// the response carries one MsvAvFlags, with the MIC bit.
    #[test]
    fn a_malformed_server_msv_av_flags_is_dropped() {
        let info = [
            av_pair(6, &[1, 0, 0]),
            av_pair(1, &to_utf16_le("Srv")),
            av_pair(0, &[]),
        ]
        .concat();
        let out = authenticate_av_pairs(&info);
        let flags: Vec<&[u8]> = av_pairs(&out)
            .filter(|p| p.id == 6)
            .map(|p| p.value)
            .collect();
        assert_eq!(flags, [&MSV_AV_FLAGS_MIC_PRESENT.to_le_bytes()[..]]);
        assert!(out.ends_with(&[0, 0, 0, 0]));
        // a well-formed one keeps its bits and its place; a second is dropped
        let info = [av_pair(6, &[0x10, 0, 0, 0]), av_pair(6, &[1, 0, 0, 0])].concat();
        assert_eq!(
            authenticate_av_pairs(&info),
            [
                av_pair(6, &[0x12, 0, 0, 0]),
                av_pair(10, &[0; 16]),
                av_pair(0, &[])
            ]
            .concat()
        );
    }

    // ── get_timestamp_from_target_info

    #[test]
    fn timestamp_is_found_after_other_pairs_and_before_eol() {
        let ts = [9u8; 8];
        let info = [
            av_pair(2, &to_utf16_le("Dom")),
            av_pair(1, &to_utf16_le("Srv")),
            av_pair(7, &ts),
            av_pair(0, &[]),
        ]
        .concat();
        assert_eq!(get_timestamp_from_target_info(&info), Some(ts));
    }

    #[test]
    fn timestamp_search_stops_at_eol_and_needs_length_8() {
        let ts = [9u8; 8];
        let after_eol = [av_pair(0, &[]), av_pair(7, &ts)].concat();
        assert_eq!(get_timestamp_from_target_info(&after_eol), None);
        let wrong_len = [av_pair(7, &ts[..4]), av_pair(0, &[])].concat();
        assert_eq!(get_timestamp_from_target_info(&wrong_len), None);
        let truncated = &av_pair(7, &ts)[..10];
        assert_eq!(get_timestamp_from_target_info(truncated), None);
        assert_eq!(get_timestamp_from_target_info(&[]), None);
        // a wrong-length MsvAvTimestamp is skipped, a later well-formed one found
        let second = [av_pair(7, &[1; 3]), av_pair(7, &ts)].concat();
        assert_eq!(get_timestamp_from_target_info(&second), Some(ts));
    }

    #[test]
    fn ntlm_current_timestamp_is_after_2020() {
        let ft = u64::from_le_bytes(current_windows_timestamp());
        assert!(
            ft > 132_223_104_000_000_000,
            "FILETIME {ft} is before 2020-01-01"
        );
        assert!(
            ft < 157_469_184_000_000_000,
            "FILETIME {ft} is after 2100-01-01"
        );
    }

    /// A hostile or broken page clock hands the stamp a reading whose tick
    /// count leaves u64 (year 60400 and beyond).
    #[test]
    fn ntlm_windows_ticks_saturate_on_a_far_future_clock() {
        assert_eq!(windows_ticks(unix_duration_from_millis(f64::MAX)), u64::MAX);
        assert_eq!(windows_ticks(Duration::MAX), u64::MAX);
        // the reading a saturating `Date.now() as i64` used to produce
        assert_eq!(
            windows_ticks(Duration::from_millis(i64::MAX.unsigned_abs())),
            u64::MAX
        );
    }

    /// The direction `Duration` cannot carry. `Date.now()` is an f64 the page
    /// controls, and web-time's wasm32 clock panics on a negative one, so the
    /// reading is clamped before it becomes a `Duration`: a pre-1970 clock
    /// stamps the FILETIME epoch instead of trapping the module (SEC-13).
    #[test]
    fn ntlm_clock_clamps_a_pre_1970_reading_to_the_filetime_epoch() {
        for reading in [-1.0, -1_000_000_000.0, f64::MIN, f64::NEG_INFINITY, -0.0] {
            assert_eq!(
                unix_duration_from_millis(reading),
                Duration::ZERO,
                "reading {reading} must clamp to the Unix epoch"
            );
            assert_eq!(
                windows_ticks(unix_duration_from_millis(reading)),
                FILETIME_UNIX_EPOCH
            );
        }
    }

    /// A page that has replaced `Date.now` can also return a non-number,
    /// which arrives here as NaN; it has no place on the timeline, so it
    /// takes the same stale-but-harmless reading as a pre-1970 clock.
    #[test]
    fn ntlm_clock_clamps_a_nan_reading_to_the_filetime_epoch() {
        assert_eq!(unix_duration_from_millis(f64::NAN), Duration::ZERO);
    }

    /// An ordinary reading keeps its milliseconds, and one past u64 saturates
    /// rather than wrapping or trapping on the cast.
    #[test]
    fn ntlm_clock_keeps_an_ordinary_reading_and_saturates_a_huge_one() {
        assert_eq!(
            unix_duration_from_millis(1_758_412_800_123.0),
            Duration::from_millis(1_758_412_800_123)
        );
        assert_eq!(
            unix_duration_from_millis(f64::INFINITY),
            Duration::from_millis(u64::MAX)
        );
    }

    /// The native arm of the clock, which the browser arm mirrors: a real
    /// reading, not a constant.
    #[test]
    fn ntlm_unix_time_now_reads_a_clock_after_2020() {
        assert!(unix_time_now() > Duration::from_secs(1_577_836_800));
    }

    /// The Unix epoch is the FILETIME epoch offset, and the tick is 100 ns.
    #[test]
    fn ntlm_windows_ticks_count_hundred_nanoseconds_from_1601() {
        assert_eq!(windows_ticks(Duration::ZERO), FILETIME_UNIX_EPOCH);
        assert_eq!(
            windows_ticks(Duration::new(1, 100)),
            FILETIME_UNIX_EPOCH + 10_000_001
        );
    }

    // ── proptest: round trip through a server-side verifier and fuzz-style properties

    /// Server-side check of an AUTHENTICATE as MS-NLMP 3.3.2 describes it:
    /// recompute NTProofStr and the LMv2 response from the password, then
    /// recover the ExportedSessionKey. After a CHALLENGE with an
    /// MsvAvTimestamp (`stamped`) the LmChallengeResponse is Z(24) instead
    /// (3.1.5.1.2).
    fn verify_authenticate(
        msg: &[u8],
        domain: &str,
        user: &str,
        password: &str,
        client_challenge: &[u8; 8],
        stamped: bool,
    ) -> Vec<u8> {
        let key = ntowfv2(password, user, domain);
        let lm = payload(msg, 12);
        if stamped {
            assert_eq!(lm, [0u8; 24]);
        } else {
            assert_eq!(
                lm,
                [
                    &hmac_md5(&key, &[&SERVER_CHALLENGE[..], client_challenge].concat())[..],
                    client_challenge
                ]
                .concat()
            );
        }
        let nt = payload(msg, 20);
        let (proof, temp) = nt.split_at(16);
        assert_eq!(
            proof,
            &hmac_md5(&key, &[&SERVER_CHALLENGE[..], temp].concat())[..]
        );
        assert_eq!(&temp[16..24], client_challenge);
        assert_eq!(payload(msg, 28), to_utf16_le(domain));
        assert_eq!(payload(msg, 36), to_utf16_le(user));
        assert_eq!(payload(msg, 44), Vec::<u8>::new());
        let session_base_key = hmac_md5(&key, proof);
        rc4_crypt(&session_base_key, &payload(msg, 52)).unwrap()
    }

    proptest! {
        #[test]
        fn authenticate_verifies_server_side_for_any_credentials(
            domain in "[A-Za-z0-9 .\\-]{0,12}",
            user in "\\PC{1,12}",
            password in "\\PC{0,20}",
            client_challenge in any::<[u8; 8]>(),
            session_key in any::<[u8; 16]>(),
            with_timestamp in any::<bool>(),
        ) {
            let target_info = if with_timestamp {
                [av_pair(1, &to_utf16_le("S")), av_pair(7, &[3; 8]), av_pair(0, &[])].concat()
            } else {
                hex(TARGET_INFO)
            };
            let challenge = challenge_with_target_info(0xE28A_8233, &target_info);
            let mut ntlm = Ntlm::with_rng_and_clock(
                &domain,
                &user,
                &password,
                Box::new(FixedRng([&client_challenge[..], &session_key[..]].concat())),
                Box::new(|| [7; 8]),
            );
            ntlm.get_negotiate_message();
            let (msg, mut security) = ntlm.get_authenticate_message(&challenge).unwrap();
            let recovered = verify_authenticate(
                &msg,
                &domain,
                &user,
                &password,
                &client_challenge,
                with_timestamp,
            );
            prop_assert_eq!(&recovered[..], &session_key[..]);
            // the returned security context seals with the same key
            let mut expected = NtlmSecurity::new(&session_key);
            prop_assert_eq!(security.gss_encrypt(b"x"), expected.gss_encrypt(b"x"));
        }

        /// A CHALLENGE is accepted exactly when it carries every flag the
        /// client requires and none it does not implement; the AUTHENTICATE
        /// then claims those of the server's flags this code implements,
        /// plus NTLMSSP_NEGOTIATE_VERSION for the Version field it always
        /// carries (SEC-12, NLMP-MIC, MS-NLMP 3.1.5.1.2).
        #[test]
        fn authenticate_flags_are_the_challenge_flags_this_client_implements(flags in any::<u32>()) {
            let challenge = challenge_with_target_info(flags, &[]);
            let mut ntlm = spec_ntlm();
            let acceptable = NTLM_REQUIRED_CHALLENGE_FLAGS
                .iter()
                .all(|(mask, _)| flags & mask != 0)
                && NTLM_UNSUPPORTED_MODE_FLAGS
                    .iter()
                    .all(|(mask, _)| flags & mask == 0);
            match ntlm.get_authenticate_message(&challenge) {
                Ok((msg, _)) => {
                    prop_assert!(acceptable);
                    let expected_flags =
                        (flags & NTLM_SUPPORTED_FLAGS) | NTLMSSP_NEGOTIATE_VERSION;
                    prop_assert_eq!(&msg[60..64], &expected_flags.to_le_bytes());
                    // the field the flag promises, whatever the CHALLENGE said
                    prop_assert_eq!(msg[64], 6);
                }
                Err(RdpError::Auth(_)) => prop_assert!(!acceptable),
                Err(e) => prop_assert!(false, "unexpected error {e}"),
            }
        }

        /// Fuzz-style: an arbitrary CHALLENGE never panics, and an Auth
        /// error only ever means a short header, a missing Version field or
        /// a TargetInfo outside the message (SEC-06).
        #[test]
        fn authenticate_never_panics_on_arbitrary_challenge(
            challenge in prop::collection::vec(any::<u8>(), 0..200),
        ) {
            let mut ntlm = spec_ntlm();
            match ntlm.get_authenticate_message(&challenge) {
                Ok((msg, _)) => prop_assert!(msg.len() >= 88 + 24 + 16 + 28),
                Err(RdpError::Auth(_)) => prop_assert!(!challenge_is_well_formed(&challenge)),
                Err(e) => prop_assert!(false, "unexpected error {e}"),
            }
        }

        /// CL-45 (inventory 2026-10-17): a well-formed CHALLENGE with any
        /// TargetInfo is answered, and the AV pairs the NTLMv2 response
        /// carries (MS-NLMP 2.2.2.7) end with MsvAvEOL and, when the server
        /// sent an MsvAvTimestamp, hold one MsvAvFlags with the MIC bit and
        /// one MsvAvChannelBindings of Z(16) (CL-29); with none, the server's
        /// pairs go back unchanged and no MIC is claimed.
        /// Random bytes almost never reach `Ok`, which is what the
        /// arbitrary-challenge property below exercises.
        #[test]
        fn authenticate_answers_any_target_info(
            info in prop::collection::vec(any::<u8>(), 0..64),
            stamped in any::<bool>(),
        ) {
            let mut target_info = Vec::new();
            if stamped {
                target_info.extend(av_pair(7, &[3; 8]));
            }
            target_info.extend(&info);
            let challenge = challenge_with_target_info(SPEC_FLAGS_WITHOUT_VERSION, &target_info);
            let mut ntlm = spec_ntlm();
            ntlm.get_negotiate_message();
            let (msg, _) = ntlm.get_authenticate_message(&challenge).unwrap();
            let nt = payload(&msg, 20);
            let pairs = &nt[16 + 28..nt.len() - 4];
            let mic_flags: Vec<AvPair<'_>> = av_pairs(pairs).filter(|p| p.id == 6).collect();
            let bindings: Vec<&[u8]> =
                av_pairs(pairs).filter(|p| p.id == 10).map(|p| p.value).collect();
            if stamped {
                prop_assert!(pairs.ends_with(&[0, 0, 0, 0]));
                prop_assert_eq!(mic_flags.len(), 1);
                prop_assert!(mic_flags[0].value[0] & 2 != 0);
                prop_assert_eq!(bindings, [&[0u8; 16][..]]);
            } else {
                prop_assert_eq!(pairs, &target_info[..]);
            }
        }

        /// CL-44: what the server seals, in order, the client unseals.
        #[test]
        fn gss_decrypt_round_trips_what_the_server_seals(
            esk in any::<[u8; 16]>(),
            messages in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..48), 1..4),
        ) {
            let mut server = server_side(&esk);
            let mut client = NtlmSecurity::new(&esk);
            for message in &messages {
                let sealed = server.gss_encrypt(message);
                prop_assert_eq!(&client.gss_decrypt(&sealed).unwrap(), message);
            }
        }

        /// CL-44: arbitrary bytes are refused as `Auth`, never a panic.
        #[test]
        fn gss_decrypt_never_panics(wrapped in prop::collection::vec(any::<u8>(), 0..48)) {
            let mut client = NtlmSecurity::new(&RANDOM_SESSION_KEY);
            match client.gss_decrypt(&wrapped) {
                Ok(_) | Err(RdpError::Auth(_)) => {}
                Err(e) => prop_assert!(false, "unexpected error {e}"),
            }
        }

        /// The one AV pair walker: every pair it yields lies, header and
        /// value, inside the input in order, none is MsvAvEOL, and the MIC
        /// list built from them carries exactly one MsvAvFlags, with the MIC
        /// bit, exactly one MsvAvChannelBindings, of Z(16), and ends with
        /// MsvAvEOL (CL-31, CL-29).
        #[test]
        fn av_pairs_stay_inside_the_input(info in prop::collection::vec(any::<u8>(), 0..64)) {
            let mut at = 0;
            for pair in av_pairs(&info) {
                prop_assert_eq!(pair.raw, &info[at..at + pair.raw.len()]);
                prop_assert_eq!(pair.value, &pair.raw[4..]);
                prop_assert_ne!(pair.id, 0);
                at += pair.raw.len();
            }
            let out = authenticate_av_pairs(&info);
            prop_assert!(out.ends_with(&[0, 0, 0, 0]));
            let flags: Vec<AvPair<'_>> = av_pairs(&out).filter(|p| p.id == 6).collect();
            prop_assert_eq!(flags.len(), 1);
            prop_assert_eq!(flags[0].value.len(), 4);
            prop_assert!(flags[0].value[0] & 2 != 0);
            let bindings: Vec<&[u8]> =
                av_pairs(&out).filter(|p| p.id == 10).map(|p| p.value).collect();
            prop_assert_eq!(bindings, [&[0u8; 16][..]]);
            let walked: usize = av_pairs(&out).map(|p| p.raw.len()).sum();
            prop_assert_eq!(walked + 4, out.len());
        }

        /// Fuzz-style: TargetInfo walking never panics and only ever returns
        /// eight bytes that are in the input.
        #[test]
        fn timestamp_search_never_panics(info in prop::collection::vec(any::<u8>(), 0..64)) {
            if let Some(ts) = get_timestamp_from_target_info(&info) {
                prop_assert!(info.windows(8).any(|w| w == ts));
            }
        }

        #[test]
        // 128-bit keys only: that is every key MS-NLMP hands this cipher
        fn rc4_is_an_involution(key in any::<[u8; 16]>(), data in prop::collection::vec(any::<u8>(), 0..64)) {
            let once = rc4_crypt(&key, &data).unwrap();
            prop_assert_eq!(rc4_crypt(&key, &once).unwrap(), data);
        }

        #[test]
        fn utf16_round_trips(s in "\\PC{0,16}") {
            let bytes = to_utf16_le(&s);
            prop_assert_eq!(bytes.len() % 2, 0);
            // the bound `to_utf16_le` reserves up front, so it never grows
            // and never frees a partial copy of what it encodes (SEC-18)
            prop_assert!(bytes.len() <= 2 * s.len());
            let units: Vec<u16> = bytes.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            prop_assert_eq!(String::from_utf16(&units).unwrap(), s);
        }
    }

    /// The parser's own contract, spelled out independently of the code:
    /// 48 bytes of fixed fields, 8 more when NTLMSSP_NEGOTIATE_VERSION is set,
    /// a TargetInfo that lies inside the message (MS-NLMP 2.2.1.2), every flag
    /// the client requires and none it does not implement (SEC-12).
    fn challenge_is_well_formed(challenge: &[u8]) -> bool {
        if challenge.len() < 48 || challenge[..12] != *b"NTLMSSP\0\x02\0\0\0" {
            return false;
        }
        let flags =
            u32::from_le_bytes([challenge[20], challenge[21], challenge[22], challenge[23]]);
        if flags & NTLMSSP_NEGOTIATE_VERSION != 0 && challenge.len() < 56 {
            return false;
        }
        if NTLM_REQUIRED_CHALLENGE_FLAGS
            .iter()
            .any(|(mask, _)| flags & mask == 0)
        {
            return false;
        }
        if NTLM_UNSUPPORTED_MODE_FLAGS
            .iter()
            .any(|(mask, _)| flags & mask != 0)
        {
            return false;
        }
        let len = u64::from(u16::from_le_bytes([challenge[40], challenge[41]]));
        let offset = u64::from(u32::from_le_bytes([
            challenge[44],
            challenge[45],
            challenge[46],
            challenge[47],
        ]));
        offset + len <= challenge.len() as u64
    }

    /// Structural mutation: the 4.2.4.3 CHALLENGE truncated at every offset
    /// and with TargetInfo length/offset off by one or at their maximum is
    /// accepted exactly when the TargetInfo stays inside the message.
    #[test]
    fn authenticate_survives_structural_mutation_of_the_challenge() {
        let full = challenge_4_2_4_3();
        for cut in 0..=full.len() {
            let mut ntlm = spec_ntlm();
            let result = ntlm.get_authenticate_message(&full[..cut]);
            assert_eq!(
                result.is_ok(),
                challenge_is_well_formed(&full[..cut]),
                "cut={cut}"
            );
        }
        for (at, values) in [
            (40usize, vec![0x23u16, 0x25, 0xFFFF, 0]),
            (44, vec![0x43, 0x45, 0xFFFF, 0]),
        ] {
            for v in values {
                let mut mutated = full.clone();
                mutated[at..at + 2].copy_from_slice(&v.to_le_bytes());
                let mut ntlm = spec_ntlm();
                let result = ntlm.get_authenticate_message(&mutated);
                assert_eq!(
                    result.is_ok(),
                    challenge_is_well_formed(&mutated),
                    "at={at} v={v:#x}"
                );
            }
        }
    }
}
