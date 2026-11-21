//! The X.509 walker: `remo_spki`'s `subject_public_key`,
//! `subject_public_key_info` and `not_after`, and its readings of an RSA key,
//! `rsa_modulus_bits` and `rsa_public_exponent` (Q1-08 and T1-03 of
//! docs/audit/2026-11-06-release-review/: the CA check's pin hint reads them
//! off the server's certificate).
//!
//! inventory.md section 4 lists this as `fuzz_extract_rsa_pubkey`, against two
//! copies of the walk that had already drifted apart; SEC-11 replaced both
//! with this one crate, which is what the table's note on it records. The
//! certificate is whatever the RDP server presented, so every length in it is
//! hostile. The walk runs in `remo-tls`'s verifier (the pin's SPKI and the
//! past-not-after warning) and in the CredSSP channel binding, the browser's
//! inside its wasm and the live harness's through core.

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    if let Some(key) = remo_spki::subject_public_key(data) {
        // The key is a slice of the certificate minus at least the outer
        // SEQUENCE header and the unused-bits octet, so it can never be as
        // long as the bytes it came from.
        assert!(
            key.len() < data.len(),
            "walked a {}-byte key out of {} bytes",
            key.len(),
            data.len()
        );
        modulus_fits(&key);
    }
    if let Some(spki) = remo_spki::subject_public_key_info(data) {
        // A pin hashes this element, so it must be a slice of the input, not
        // a copy that could differ from what was sent.
        let range = data.as_ptr_range();
        assert!(
            range.contains(&spki.as_ptr()) && spki.len() < data.len(),
            "the SPKI element is not inside the certificate"
        );
    }
    let _ = remo_spki::not_after(data);
    modulus_fits(data);
}

/// A modulus read out of `key` has no more bits than `key` has bytes to hold
/// them.
fn modulus_fits(key: &[u8]) {
    // The exponent shares the modulus's reading of the RSAPublicKey; it has
    // no bound of its own to hold beyond not panicking.
    let _ = remo_spki::rsa_public_exponent(key);
    if let Some(bits) = remo_spki::rsa_modulus_bits(key) {
        assert!(
            bits <= key.len() * 8,
            "a {bits}-bit modulus read out of {} bytes",
            key.len()
        );
    }
}
