//! MS-NLMP 4.2.4 known-answer tests through the crate's public API.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod nla_support;

use nla_support::*;
use remo_core::protocol::nla::ntlm::{
    hmac_md5, md4_hash, ntowfv2, rc4_crypt, to_utf16_le, Ntlm, NtlmSecurity,
};

fn spec_ntlm() -> Ntlm {
    Ntlm::with_rng_and_clock(
        "Domain",
        "User",
        "Password",
        Box::new(FixedRng(
            [&CLIENT_CHALLENGE[..], &RANDOM_SESSION_KEY[..]].concat(),
        )),
        Box::new(|| [0; 8]),
    )
}

#[test]
fn ntowfv2_and_session_base_key_match_4_2_4_1() {
    let key = ntowfv2("Password", "User", "Domain");
    assert_eq!(key.as_slice(), hex("0c868a403bfd7a93a3001ef22ef02e3f"));
    assert_eq!(
        hmac_md5(&key, &hex("68cd0ab851e51c96aabc927bebef6a1c")),
        hex("8de40ccadbc14a82f15cb0ad0de95ca3")
    );
    assert_eq!(
        md4_hash(&to_utf16_le("Password")),
        hex("a4f49c406510bdcab6824ee7c30fd852")
    );
}

#[test]
fn lmv2_response_matches_4_2_4_2_1() {
    let key = ntowfv2("Password", "User", "Domain");
    let lm = hmac_md5(
        &key,
        &[&SERVER_CHALLENGE[..], &CLIENT_CHALLENGE[..]].concat(),
    );
    assert_eq!(lm, hex("86c35097ac9cec102554764a57cccc19"));
}

#[test]
fn rc4_key_exchange_matches_4_2_4_2_3() {
    assert_eq!(
        rc4_crypt(
            &hex("8de40ccadbc14a82f15cb0ad0de95ca3"),
            &RANDOM_SESSION_KEY
        )
        .unwrap(),
        hex("c5dad2544fc9799094ce1ce90bc9d03e")
    );
}

#[test]
fn gss_wrap_matches_4_2_4_4() {
    let mut security = NtlmSecurity::new(&RANDOM_SESSION_KEY);
    assert_eq!(
        security.gss_encrypt(&to_utf16_le("Plaintext")),
        hex("01000000 7fb38ec5c55d4976 00000000 54e50165bf1936dc996020c1811b0f06fb5f")
    );
}

#[test]
fn negotiate_message_is_the_fixed_32_bytes() {
    let mut ntlm = spec_ntlm();
    assert_eq!(
        ntlm.get_negotiate_message(),
        hex("4e544c4d53535000 01000000 35820860 0000000000000000 0000000000000000")
    );
}

/// AUTHENTICATE for the 4.2.4.3 CHALLENGE with the 4.2.1 random values
/// (see the unit test of the same name for the field-by-field derivation).
#[test]
fn authenticate_message_is_byte_exact_for_the_4_2_4_3_challenge() {
    let mut ntlm = spec_ntlm();
    let (msg, mut security) = ntlm.get_authenticate_message(&challenge_4_2_4_3()).unwrap();
    let mut expected = hex(
        "4e544c4d53535000 03000000 18001800 58000000 54005400 70000000 0c000c00 c4000000 \
         08000800 d0000000 00000000 d8000000 10001000 d8000000 33828ae2 0600721700 00000f \
         00000000000000000000000000000000 \
         86c35097ac9cec102554764a57cccc19 aaaaaaaaaaaaaaaa \
         68cd0ab851e51c96aabc927bebef6a1c 0101000000000000 0000000000000000 aaaaaaaaaaaaaaaa 00000000 \
         02000c0044006f006d00610069006e00 01000c00530065007200760065007200 00000000 00000000",
    );
    expected.extend_from_slice(&to_utf16_le("Domain"));
    expected.extend_from_slice(&to_utf16_le("User"));
    expected.extend_from_slice(&hex("c5dad2544fc9799094ce1ce90bc9d03e"));
    assert_eq!(msg, expected);
    // the security context returned seals with the exported session key
    let mut expected_security = NtlmSecurity::new(&RANDOM_SESSION_KEY);
    assert_eq!(
        security.gss_encrypt(b"abc"),
        expected_security.gss_encrypt(b"abc")
    );
}

#[test]
fn ntlmv2_response_matches_4_2_4_2_2() {
    let mut ntlm = spec_ntlm();
    let (msg, _) = ntlm.get_authenticate_message(&challenge_4_2_4_3()).unwrap();
    let nt = ntlm_payload(&msg, 20);
    assert_eq!(&nt[..16], &hex("68cd0ab851e51c96aabc927bebef6a1c")[..]);
    assert_eq!(
        ntlm_payload(&msg, 52),
        hex("c5dad2544fc9799094ce1ce90bc9d03e")
    );
}

/// The 4.2.4.3 CHALLENGE with an MsvAvTimestamp added before its MsvAvEOL,
/// the pair every server this client meets sends and the vector lacks.
fn stamped_challenge_4_2_4_3(timestamp: [u8; 8]) -> Vec<u8> {
    let mut challenge = challenge_4_2_4_3();
    challenge.truncate(challenge.len() - 4); // its MsvAvEOL
    challenge.extend_from_slice(&hex("07000800"));
    challenge.extend_from_slice(&timestamp);
    challenge.extend_from_slice(&hex("00000000"));
    // TargetInfoLen and MaxLen: the 36 bytes of 4.2.4.3 plus the 12 added
    challenge[40..44].copy_from_slice(&hex("30003000"));
    challenge
}

/// AUTHENTICATE for the stamped 4.2.4.3 CHALLENGE with the 4.2.1 random
/// values, byte for byte, as MS-NLMP 3.1.5.1.2 has a client answer an
/// MsvAvTimestamp: Z(24) for the LmChallengeResponse (CL-28); the server's
/// pairs, MsvAvFlags with the MIC bit and MsvAvChannelBindings of Z(16)
/// (CL-29), then MsvAvEOL, as the NTLMv2_CLIENT_CHALLENGE's AvPairs
/// (2.2.2.7); the timestamp as Time; and the MIC over the three messages as
/// sent. The spec gives no vector for this, so NTProofStr, the session key
/// and the MIC are derived here from 3.3.2's and 3.1.5.1.2's formulas over
/// the bytes this test writes out, with the primitives the 4.2.4 vectors
/// above pin.
#[test]
fn authenticate_message_is_byte_exact_for_a_stamped_4_2_4_3_challenge() {
    let timestamp = hex("0090d336b734c301").try_into().unwrap();
    let challenge = stamped_challenge_4_2_4_3(timestamp);
    let mut ntlm = spec_ntlm();
    let negotiate = ntlm.get_negotiate_message();
    let (msg, mut security) = ntlm.get_authenticate_message(&challenge).unwrap();

    let mut temp = hex("0101 000000000000");
    temp.extend_from_slice(&timestamp);
    temp.extend_from_slice(&CLIENT_CHALLENGE);
    temp.extend_from_slice(&hex("00000000 \
         02000c0044006f006d00610069006e00 01000c00530065007200760065007200 \
         07000800 0090d336b734c301 \
         06000400 02000000 \
         0a001000 00000000000000000000000000000000 \
         00000000 \
         00000000"));
    let key = ntowfv2("Password", "User", "Domain");
    let nt_proof_str = hmac_md5(&key, &[&SERVER_CHALLENGE[..], &temp].concat());
    let session_base_key = hmac_md5(&key, &nt_proof_str);
    let encrypted_session_key = rc4_crypt(&session_base_key, &RANDOM_SESSION_KEY).unwrap();

    let mut expected = hex(
        "4e544c4d53535000 03000000 18001800 58000000 7c007c00 70000000 0c000c00 ec000000 \
         08000800 f8000000 00000000 00010000 10001000 00010000 33828ae2 0600721700 00000f \
         00000000000000000000000000000000 \
         000000000000000000000000000000000000000000000000",
    );
    expected.extend_from_slice(&nt_proof_str);
    expected.extend_from_slice(&temp);
    expected.extend_from_slice(&to_utf16_le("Domain"));
    expected.extend_from_slice(&to_utf16_le("User"));
    expected.extend_from_slice(&encrypted_session_key);
    let mic = hmac_md5(
        &RANDOM_SESSION_KEY,
        &[&negotiate[..], &challenge, &expected].concat(),
    );
    expected[72..88].copy_from_slice(&mic);
    assert_eq!(msg, expected);
    let mut expected_security = NtlmSecurity::new(&RANDOM_SESSION_KEY);
    assert_eq!(
        security.gss_encrypt(b"abc"),
        expected_security.gss_encrypt(b"abc")
    );
}
