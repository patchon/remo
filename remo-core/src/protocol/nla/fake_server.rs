//! The NLA peer a test needs when it has to get *through* CredSSP rather
//! than test it: the CHALLENGE, the session key recovery and the pubKeyAuth
//! a conformant server answers with.
//!
//! `cssp::tests` and `ntlm::tests` keep their own peer implementations on
//! purpose -- a test that builds the server's answer with the same code the
//! client verifies it with passes whatever that code does. The scripted
//! server in `client::tests::login` has the opposite job: it only has to
//! satisfy [`Cssp::authenticate`](super::cssp::Cssp::authenticate) so
//! `login` reaches the MCS phase, and takes its material from here instead
//! of growing another copy of it.

use super::ntlm::{av_pairs, hmac_md5, ntowfv2, rc4_crypt, to_utf16_le, Rc4Cipher};
use crate::protocol::t125::ber::encode_tag_len as tlv;

/// The TSRequest version the fake server advertises (MS-CSSP 2.2.1): 6, as
/// gnome-remote-desktop does, so every login-level test runs the binding
/// hash over the client's nonce. The client refuses anything below 5 (CL-2).
pub(crate) const VERSION: u8 = 6;

/// Field headers of an AUTHENTICATE_MESSAGE (MS-NLMP 2.2.1.3): each is
/// Len(2) || MaxLen(2) || BufferOffset(4).
const NT_CHALLENGE_RESPONSE_FIELDS: usize = 20;
const ENCRYPTED_RANDOM_SESSION_KEY_FIELDS: usize = 52;

/// Length of NTProofStr, which opens NTLMv2_RESPONSE (MS-NLMP 2.2.2.8).
const NT_PROOF_STR_LEN: usize = 16;

/// TSRequest as a server builds it (MS-CSSP 2.2.1): `[0] version`, and the
/// `[1] negoTokens` and `[3] pubKeyAuth` that are not empty.
pub(crate) fn ts_request(version: u8, token: &[u8], pub_key_auth: &[u8]) -> Vec<u8> {
    let mut fields = tlv(0xA0, &tlv(0x02, &[version]));
    if !token.is_empty() {
        let nego = tlv(0x30, &tlv(0x30, &tlv(0xA0, &tlv(0x04, token))));
        fields.extend_from_slice(&tlv(0xA1, &nego));
    }
    if !pub_key_auth.is_empty() {
        fields.extend_from_slice(&tlv(0xA3, &tlv(0x04, pub_key_auth)));
    }
    tlv(0x30, &fields)
}

/// NegotiateFlags of the CHALLENGE gnome-remote-desktop sends, as measured
/// (`docs/testing/test-server.md`): the server this tree is tested against, and one
/// that does not set NTLMSSP_NEGOTIATE_VERSION. That is the case the NLMP-MIC
/// regression needed to show (`docs/audit/2026-09-21-nla-mic-regression.md`)
/// and the spec's 4.2.4.3 flags, which set it, could not; those stay covered
/// by `ntlm::tests`.
pub(crate) const GRD_CHALLENGE_FLAGS: u32 = 0x6088_8235;

/// AvId values of an AV_PAIR (MS-NLMP 2.2.2.1).
const MSV_AV_EOL: u16 = 0x0000;
const MSV_AV_NB_COMPUTER_NAME: u16 = 0x0001;
const MSV_AV_NB_DOMAIN_NAME: u16 = 0x0002;
const MSV_AV_FLAGS: u16 = 0x0006;
const MSV_AV_TIMESTAMP: u16 = 0x0007;

/// A CHALLENGE_MESSAGE (MS-NLMP 2.2.1.2): the ServerChallenge and TargetName
/// of the 4.2.4.3 vector, the NegotiateFlags grd sends
/// ([`GRD_CHALLENGE_FLAGS`]), and a TargetInfo that, unlike that vector's, carries an MsvAvTimestamp --
/// the pair a server sends in practice and the one whose absence makes the
/// client log that it sends no MIC.
pub(crate) fn challenge() -> Vec<u8> {
    fn av_pair(id: u16, value: &[u8]) -> Vec<u8> {
        let mut pair = id.to_le_bytes().to_vec();
        pair.extend_from_slice(&(value.len() as u16).to_le_bytes());
        pair.extend_from_slice(value);
        pair
    }

    let target_name = to_utf16_le("Server");
    // A fixed FILETIME (MS-DTYP 2.3.3); only its presence matters here.
    let timestamp = 0x01D5_0000_0000_0000u64.to_le_bytes();
    let target_info = [
        av_pair(MSV_AV_NB_DOMAIN_NAME, &to_utf16_le("Domain")),
        av_pair(MSV_AV_NB_COMPUTER_NAME, &to_utf16_le("Server")),
        av_pair(MSV_AV_TIMESTAMP, &timestamp),
        av_pair(MSV_AV_EOL, &[]),
    ]
    .concat();

    let header_len = 56;
    let target_name_offset = header_len as u32;
    let target_info_offset = target_name_offset + target_name.len() as u32;
    let field = |payload: &[u8], offset: u32| -> Vec<u8> {
        let len = (payload.len() as u16).to_le_bytes();
        [&len[..], &len[..], &offset.to_le_bytes()[..]].concat()
    };

    let mut msg = b"NTLMSSP\0".to_vec();
    msg.extend_from_slice(&2u32.to_le_bytes()); // MessageType
    msg.extend_from_slice(&field(&target_name, target_name_offset));
    msg.extend_from_slice(&GRD_CHALLENGE_FLAGS.to_le_bytes());
    msg.extend_from_slice(&SERVER_CHALLENGE);
    msg.extend_from_slice(&[0u8; 8]); // Reserved
    msg.extend_from_slice(&field(&target_info, target_info_offset));
    // Version (MS-NLMP 2.2.2.10) as the 4.2.4.3 vector spells it: 6.0.6000,
    // NTLMSSP_REVISION_W2K3.
    msg.extend_from_slice(&[0x06, 0x00, 0x70, 0x17, 0x00, 0x00, 0x00, 0x0f]);
    debug_assert_eq!(msg.len(), header_len);
    msg.extend_from_slice(&target_name);
    msg.extend_from_slice(&target_info);
    msg
}

/// The ServerChallenge of MS-NLMP 4.2.1.
pub(crate) const SERVER_CHALLENGE: [u8; 8] = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];

/// The NTLM message of `message_type` (1 NEGOTIATE, 2 CHALLENGE,
/// 3 AUTHENTICATE) inside a TSRequest, exactly: found by its signature, and
/// cut to the length of the negoToken OCTET STRING that holds it (MS-CSSP
/// 2.2.1), read from the DER length right in front of the signature. The MIC
/// is computed over the three messages as sent, so "the rest of the frame"
/// would not do: a pubKeyAuth follows the AUTHENTICATE.
pub(crate) fn message_in(frame: &[u8], message_type: u8) -> Option<&[u8]> {
    let signature = [b"NTLMSSP\0".as_slice(), &[message_type, 0, 0, 0]].concat();
    let at = frame
        .windows(signature.len())
        .position(|w| w == signature.as_slice())?;
    // The long forms first: a two-octet length whose high octet is 0x04
    // would otherwise read as a short-form OCTET STRING.
    let before = |n: usize| at.checked_sub(n).and_then(|i| frame.get(i)).copied();
    let len = if before(4) == Some(0x04) && before(3) == Some(0x82) {
        (usize::from(before(2)?) << 8) | usize::from(before(1)?)
    } else if (before(3) == Some(0x04) && before(2) == Some(0x81))
        || (before(2) == Some(0x04) && before(1)? < 0x80)
    {
        // One length octet either way: after 0x81, or as the short form.
        usize::from(before(1)?)
    } else {
        return None;
    };
    frame.get(at..at.checked_add(len)?)
}

/// What gnome-remote-desktop's winpr does with the MIC of an AUTHENTICATE
/// (MS-NLMP 3.2.5.1.2, 3.1.5.1.2): when the client's MsvAvFlags say it sent
/// one, find it where the message's own NegotiateFlags put it (offset 72
/// after a claimed Version, 64 without, 2.2.1.3), and compare it with
/// HMAC_MD5(ExportedSessionKey, NEGOTIATE || CHALLENGE || AUTHENTICATE with
/// the MIC zeroed). A mismatch is what grd answered with
/// SEC_E_MESSAGE_ALTERED and the client saw as a bad password.
///
/// # Errors
///
/// Why the MIC does not verify, or why it could not be found.
pub(crate) fn verify_mic(
    negotiate: &[u8],
    challenge: &[u8],
    authenticate: &[u8],
    exported_session_key: &[u8],
) -> Result<(), String> {
    if !claims_mic(authenticate) {
        return Ok(());
    }
    let flags = authenticate
        .get(60..64)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or("AUTHENTICATE too short for its NegotiateFlags")?;
    let at = if flags & 0x0200_0000 != 0 { 72 } else { 64 };
    let mic = authenticate
        .get(at..at + 16)
        .ok_or("AUTHENTICATE too short for its MIC")?;
    let mut zeroed = authenticate.to_vec();
    zeroed[at..at + 16].fill(0);
    let expected = hmac_md5(
        exported_session_key,
        &[negotiate, challenge, &zeroed].concat(),
    );
    if expected.get(..16) == Some(mic) {
        Ok(())
    } else {
        Err(format!(
            "the AUTHENTICATE's MIC at offset {at}, where its NegotiateFlags {flags:#010x} put it, \
             does not verify"
        ))
    }
}

/// Whether the client's NTLMv2 response carries an MsvAvFlags AV_PAIR with
/// the MIC bit (0x2, MS-NLMP 2.2.2.1). The AV pairs follow the 16-byte
/// NTProofStr and the 28 fixed bytes of NTLMv2_CLIENT_CHALLENGE (2.2.2.7).
fn claims_mic(authenticate: &[u8]) -> bool {
    let Some(response) = payload(authenticate, NT_CHALLENGE_RESPONSE_FIELDS) else {
        return false;
    };
    let Some(pairs) = response.get(NT_PROOF_STR_LEN + 28..) else {
        return false;
    };
    av_pairs(pairs)
        .find(|pair| pair.id == MSV_AV_FLAGS && pair.value.len() == 4)
        .is_some_and(|pair| pair.value[0] & 0x2 != 0)
}

/// What the server does with an AUTHENTICATE (MS-NLMP 3.3.2): recompute the
/// SessionBaseKey from the password and the NTProofStr the message carries,
/// then RC4-decrypt the ExportedSessionKey the client key-exchanged with it
/// (3.1.5.1.2). `None` when the message is too short to hold either field.
pub(crate) fn exported_session_key(
    authenticate: &[u8],
    domain: &str,
    user: &str,
    password: &str,
) -> Option<Vec<u8>> {
    let response_key_nt = ntowfv2(password, user, domain);
    let nt_proof_str = payload(authenticate, NT_CHALLENGE_RESPONSE_FIELDS)?
        .get(..NT_PROOF_STR_LEN)?
        .to_vec();
    let session_base_key = hmac_md5(&response_key_nt, &nt_proof_str);
    let encrypted = payload(authenticate, ENCRYPTED_RANDOM_SESSION_KEY_FIELDS)?;
    rc4_crypt(&session_base_key, encrypted).ok()
}

/// The payload a message field header at `at` points at, or `None` when it
/// points outside the message.
fn payload(msg: &[u8], at: usize) -> Option<&[u8]> {
    let header = msg.get(at..at.checked_add(8)?)?;
    let len = u16::from_le_bytes([header[0], header[1]]) as usize;
    let offset = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    msg.get(offset..offset.checked_add(len)?)
}

/// The `[5] clientNonce` of the client's TSRequest `frame` (MS-CSSP 2.2.1):
/// 32 bytes, the last field the client writes, so found by its header
/// `A5 22 04 20`.
pub(crate) fn client_nonce(frame: &[u8]) -> Option<&[u8]> {
    const HEADER: [u8; 4] = [0xA5, 0x22, 0x04, 0x20];
    let at = frame.windows(HEADER.len()).position(|w| w == HEADER)?;
    frame.get(at + HEADER.len()..at + HEADER.len() + 32)
}

/// MS-CSSP 3.1.5 step 4 from version 5 on: SHA-256 over the Server-To-Client
/// label, the client's `nonce` and its public key, GSS_WrapEx'd under the
/// server-to-client keys (MS-NLMP 3.4.5.2, 3.4.5.3) at sequence number 0.
/// The layout matches `NtlmSecurity::gss_decrypt`: Version(4) ||
/// Checksum(8) || SeqNum(4) || sealed message, with the message sealed before
/// the checksum because both come off the same RC4 keystream in that order
/// (MS-NLMP 3.4.3).
pub(crate) fn pub_key_auth(exported_session_key: &[u8], pub_key: &[u8], nonce: &[u8]) -> Vec<u8> {
    use md5::{Digest, Md5};
    use sha2::Sha256;

    let derive =
        |magic: &[u8]| -> [u8; 16] { Md5::digest([exported_session_key, magic].concat()).into() };
    let seal_key = derive(b"session key to server-to-client sealing key magic constant\0");
    let sign_key = derive(b"session key to server-to-client signing key magic constant\0");

    let mut hash = Sha256::new();
    hash.update(b"CredSSP Server-To-Client Binding Hash\0");
    hash.update(nonce);
    hash.update(pub_key);
    let plain = hash.finalize().to_vec();
    let mut rc4 = Rc4Cipher::new(&seal_key);
    let sealed = rc4.process(&plain);
    let checksum = hmac_md5(&sign_key, &[&0u32.to_le_bytes()[..], &plain].concat());
    let sealed_checksum = rc4.process(checksum.get(..8).unwrap_or_default());
    [
        &[0x01u8, 0x00, 0x00, 0x00][..],
        &sealed_checksum,
        &0u32.to_le_bytes(),
        &sealed,
    ]
    .concat()
}

#[cfg(test)]
mod tests {
    use super::{
        challenge, exported_session_key, message_in, ts_request, verify_mic, GRD_CHALLENGE_FLAGS,
        VERSION,
    };
    use crate::protocol::nla::ntlm::Ntlm;

    /// NTLMSSP_NEGOTIATE_VERSION (MS-NLMP 2.2.2.5).
    const NEGOTIATE_VERSION: u32 = 0x0200_0000;

    /// The client's half of one exchange against `challenge`: its NEGOTIATE,
    /// its AUTHENTICATE, and the ExportedSessionKey the server recovers.
    fn exchange(challenge: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let mut ntlm = Ntlm::new("Domain", "User", "Password");
        let negotiate = ntlm.get_negotiate_message();
        let (authenticate, _) = ntlm.get_authenticate_message(challenge).unwrap();
        let key = exported_session_key(&authenticate, "Domain", "User", "Password").unwrap();
        (negotiate, authenticate, key)
    }

    fn flags(msg: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([msg[at], msg[at + 1], msg[at + 2], msg[at + 3]])
    }

    #[test]
    fn the_scripted_challenge_carries_the_flags_grd_sends() {
        // Measured (docs/testing/test-server.md): no NTLMSSP_NEGOTIATE_VERSION, which
        // is the case the NLMP-MIC regression needed to show.
        let msg = challenge();
        assert_eq!(flags(&msg, 20), GRD_CHALLENGE_FLAGS);
        assert_eq!(GRD_CHALLENGE_FLAGS, 0x6088_8235);
        assert_eq!(GRD_CHALLENGE_FLAGS & NEGOTIATE_VERSION, 0);
    }

    #[test]
    fn a_conformant_mic_verifies() {
        let challenge = challenge();
        let (negotiate, authenticate, key) = exchange(&challenge);
        assert_eq!(
            verify_mic(&negotiate, &challenge, &authenticate, &key),
            Ok(())
        );
    }

    #[test]
    fn a_mic_that_does_not_match_is_refused() {
        let challenge = challenge();
        let (negotiate, mut authenticate, key) = exchange(&challenge);
        let at = if flags(&authenticate, 60) & NEGOTIATE_VERSION != 0 {
            72
        } else {
            64
        };
        authenticate[at] ^= 0x01;
        assert!(verify_mic(&negotiate, &challenge, &authenticate, &key).is_err());
    }

    /// The NLMP-MIC regression (docs/audit/2026-09-21-nla-mic-regression.md):
    /// the Version bytes written but the flag not claimed, so a server that
    /// finds the MIC from the flags, as grd's winpr does, reads it at 64 and
    /// gets eight zeroes and half a MIC.
    #[test]
    fn the_nlmp_mic_layout_is_refused_as_grd_refused_it() {
        let challenge = challenge();
        let (negotiate, mut authenticate, key) = exchange(&challenge);
        assert_ne!(
            flags(&authenticate, 60) & NEGOTIATE_VERSION,
            0,
            "the fix claims Version"
        );
        let unclaimed = flags(&authenticate, 60) & !NEGOTIATE_VERSION;
        authenticate[60..64].copy_from_slice(&unclaimed.to_le_bytes());
        let err = verify_mic(&negotiate, &challenge, &authenticate, &key).unwrap_err();
        assert!(err.contains("MIC"), "{err}");
    }

    #[test]
    fn a_message_is_read_out_of_its_octet_string() {
        // Short, 0x81 and 0x82 length forms, and whatever follows the token
        // in the TSRequest (a pubKeyAuth) is not part of it.
        for len in [40usize, 200, 1200] {
            let mut token = b"NTLMSSP\0\x03\0\0\0".to_vec();
            token.resize(len, 0x5a);
            let frame = ts_request(VERSION, &token, &[1, 2, 3]);
            assert_eq!(message_in(&frame, 3), Some(&token[..]), "{len} bytes");
            assert_eq!(message_in(&frame, 1), None);
        }
    }
}
