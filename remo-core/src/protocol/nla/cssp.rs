//! CredSSP (MS-CSSP): the TSRequest exchange that carries NTLM and then the
//! credentials themselves.
//!
//! Five TSRequests over the TLS session: the NTLM negotiate and challenge
//! inside `negoTokens`, the authenticate with `pubKeyAuth` (a hash over the
//! server's public key, sealed under the NTLM session) and the server's own
//! `pubKeyAuth` back, sealed the other way, and finally the encrypted
//! `authInfo` holding the password (MS-CSSP 3.1.5). The public-key
//! step is what stops a proxy that terminated the TLS from replaying the
//! authentication elsewhere, so the key the transport returns from
//! `start_tls` has to be the one the peer actually presented.

use super::ntlm::{Ntlm, NtlmSecurity};
use crate::error::RdpError;
use crate::protocol::t125::ber;
use crate::protocol::Transport;
use zeroize::Zeroizing;

const APP_0: u8 = 0xA0;
const APP_1: u8 = 0xA1;
const APP_2: u8 = 0xA2;
const APP_3: u8 = 0xA3;
const APP_4: u8 = 0xA4;
const APP_5: u8 = 0xA5;
const SEQ: u8 = 0x30;
const OCTET_STRING: u8 = 0x04;
const INTEGER: u8 = 0x02;

/// Largest TSRequest (MS-CSSP 2.2.1) the client reads from the server. A
/// real one is a few hundred bytes (an NTLM CHALLENGE plus a sealed public
/// key); the largest legitimate CredSSP payload is the TSCredentials the
/// client itself sends. Without this cap one length header commits the
/// client to buffering whatever the server streams (SEC-07).
const MAX_TS_REQUEST_LEN: usize = 64 * 1024;

/// Most length octets accepted in the X.690 8.1.3.5 long form. Four octets
/// already reach 4 GiB, so a longer encoding can only announce something
/// above [`MAX_TS_REQUEST_LEN`] or be padded; rejecting it up front also
/// keeps the shift below into a `usize` exact on 32-bit targets.
const MAX_TS_REQUEST_LEN_OCTETS: usize = 4;

/// Highest TSRequest version this client implements (MS-CSSP 2.2.1). It is
/// advertised in every TSRequest the client sends; the exchange then runs at
/// the lower of the two advertised versions.
const CLIENT_VERSION: u8 = 6;

/// First version whose pubKeyAuth carries the SHA-256 binding hash over a
/// client nonce instead of the sealed public key itself (MS-CSSP 3.1.5). That
/// hash is the fix for CVE-2018-0886, where the sealed key doubled as a
/// message a MITM could have the server sign, so it is also the lowest
/// version this client runs: a server below it is refused rather than given
/// the public key sealed bare (CL-2). Every server patched since 2018 speaks
/// version 6, gnome-remote-desktop included.
const MIN_VERSION: u32 = 5;

/// Length of the `[5] clientNonce` OCTET STRING (MS-CSSP 2.2.1).
const CLIENT_NONCE_LEN: usize = 32;

/// Labels of the two binding hashes (MS-CSSP 3.1.5), terminating NUL included.
const CLIENT_TO_SERVER_LABEL: &[u8] = b"CredSSP Client-To-Server Binding Hash\0";
const SERVER_TO_CLIENT_LABEL: &[u8] = b"CredSSP Server-To-Client Binding Hash\0";

/// The CredSSP client: runs the whole TSRequest exchange over a transport
/// that has already been upgraded to TLS.
///
/// Owns the [`Ntlm`] context for the duration, which is what keeps the
/// password in one place that wipes itself. Take the transport back with
/// [`into_transport`](Self::into_transport) once
/// [`authenticate`](Self::authenticate) has succeeded.
pub struct Cssp<T: Transport> {
    transport: T,
    ntlm: Ntlm,
}

impl<T: Transport> Cssp<T> {
    /// A CredSSP client for these credentials, with the platform CSPRNG and
    /// the real clock.
    pub fn new(transport: T, domain: &str, user: &str, password: &str) -> Self {
        Self::with_ntlm(transport, Ntlm::new(domain, user, password))
    }

    /// Same as [`Cssp::new`] with an [`Ntlm`] the caller built, so a test can
    /// inject its random source and clock.
    pub fn with_ntlm(transport: T, ntlm: Ntlm) -> Self {
        Cssp { transport, ntlm }
    }

    /// Run the exchange to completion: NTLM negotiate, challenge, then
    /// `pubKeyAuth` and the encrypted credentials.
    ///
    /// `pub_key` must be the `subjectPublicKey` of the certificate the peer
    /// presented on *this* TLS connection — the value
    /// [`Transport::start_tls`] returns. It is what binds the authentication to the channel
    /// (MS-CSSP 3.1.5): passing a key from anywhere else would let a party
    /// that terminated the TLS relay the authentication onwards.
    ///
    /// # Errors
    ///
    /// [`RdpError::Auth`] if the server rejects the credentials, sends a
    /// TSRequest with an errorCode, omits `pubKeyAuth`, or returns a
    /// `pubKeyAuth` that does not match the key that was sent — the last of
    /// which means the channel binding failed and the connection must not be
    /// used. [`RdpError::Protocol`] for an empty `pub_key`, which binds
    /// nothing, before anything is sent; for a TSRequest that does not
    /// decode; and whatever the transport returns.
    pub async fn authenticate(&mut self, pub_key: &[u8]) -> Result<(), RdpError> {
        // An empty key is no binding at all: whoever terminated the TLS would
        // get the credentials (MS-CSSP 3.1.5). `login` checks it too; this
        // is the check every caller gets (CL-32).
        if pub_key.is_empty() {
            return Err(RdpError::Protocol(
                "CredSSP: no server public key to bind the login to".into(),
            ));
        }
        let negotiate = self.ntlm.get_negotiate_message();
        let token1 = build_ts_request(CLIENT_VERSION, &negotiate, &[], &[]);
        self.transport.send(&token1).await?;
        log::debug!("[CredSSP] NTLM NEGOTIATE sent ({} bytes)", negotiate.len());

        let challenge_data = self.recv_ts_request().await?;
        reject_error_code(&challenge_data, Answering::Negotiate)?;
        let version = negotiated_version(&challenge_data)?;
        let challenge = extract_token_from_ts_request(&challenge_data)?;
        log::debug!(
            "[CredSSP] NTLM CHALLENGE received ({} bytes), CredSSP version {version}",
            challenge.len()
        );

        let (authenticate, mut security) = self.ntlm.get_authenticate_message(&challenge)?;
        // Drawn after the AUTHENTICATE so the nonce cannot displace the client
        // challenge and the ExportedSessionKey in the random stream.
        let mut nonce = [0u8; CLIENT_NONCE_LEN];
        self.ntlm.fill_random(&mut nonce)?;
        let pub_key_auth =
            security.gss_encrypt(&binding_hash(CLIENT_TO_SERVER_LABEL, &nonce, pub_key));
        let token3 =
            build_ts_request_with_nonce(CLIENT_VERSION, &authenticate, &pub_key_auth, &[], &nonce);
        self.transport.send(&token3).await?;
        log::debug!(
            "[CredSSP] NTLM AUTHENTICATE sent ({} bytes), with pubKeyAuth ({} bytes) binding it to the server's key",
            authenticate.len(),
            pub_key_auth.len()
        );

        let server_reply = self.recv_ts_request().await?;
        reject_error_code(&server_reply, Answering::Authenticate)?;
        let server_pub_key_auth = extract_pub_key_auth_from_ts_request(&server_reply)?;
        verify_server_pub_key_auth(&mut security, &server_pub_key_auth, pub_key, &nonce)?;
        log::debug!(
            "[CredSSP] the server answered the AUTHENTICATE with a pubKeyAuth that verifies, so it holds the key TLS was given"
        );

        let credentials =
            build_ts_credentials(&self.ntlm.domain, &self.ntlm.user, &self.ntlm.password);
        let auth_info = security.gss_encrypt(&credentials);
        let token5 = build_ts_request(CLIENT_VERSION, &[], &[], &auth_info);
        self.transport.send(&token5).await?;
        log::debug!("[CredSSP] credentials sent, CredSSP done");

        Ok(())
    }

    async fn recv_ts_request(&mut self) -> Result<Vec<u8>, RdpError> {
        let tag = self.transport.recv_exact(1).await?[0];
        if tag != SEQ {
            return Err(RdpError::Protocol(format!(
                "CredSSP: expected SEQUENCE (0x30), got 0x{:02x}",
                tag
            )));
        }
        let b0 = self.transport.recv_exact(1).await?[0];
        let (total_len, mut header) = if b0 & 0x80 == 0 {
            (b0 as usize, vec![tag, b0])
        } else {
            let n = (b0 & 0x7F) as usize;
            // The indefinite form (X.690 8.1.3.6), which DER does not allow
            // and `ber::decode_length`, the field reader's, refuses: read
            // here as a TSRequest of no bytes, it was refused a step later.
            if n == 0 {
                return Err(RdpError::Protocol(
                    "CredSSP: TSRequest length: BER: indefinite length is not supported".into(),
                ));
            }
            if n > MAX_TS_REQUEST_LEN_OCTETS {
                return Err(RdpError::Protocol(format!(
                    "CredSSP: TSRequest length uses {} octets, at most {} allowed",
                    n, MAX_TS_REQUEST_LEN_OCTETS
                )));
            }
            let len_bytes = self.transport.recv_exact(n).await?;
            let len = len_bytes
                .iter()
                .fold(0usize, |len, &b| (len << 8) | b as usize);
            log::trace!("[CredSSP] TSRequest length in {n} octets: {len}");
            let mut hdr = vec![tag, b0];
            hdr.extend_from_slice(&len_bytes);
            (len, hdr)
        };
        if total_len > MAX_TS_REQUEST_LEN {
            return Err(RdpError::Protocol(format!(
                "CredSSP: TSRequest length {} exceeds the {} byte cap",
                total_len, MAX_TS_REQUEST_LEN
            )));
        }
        let body = self.transport.recv_exact(total_len).await?;
        log::trace!(
            "[CredSSP] TSRequest received, {} bytes",
            header.len() + body.len()
        );
        header.extend_from_slice(&body);
        Ok(header)
    }

    /// Give the transport back for the RDP connection sequence to continue
    /// on. The NTLM context, and with it the password, is dropped and wiped
    /// here.
    pub fn into_transport(self) -> T {
        self.transport
    }
}

/// TSRequest (MS-CSSP 2.2.1) without a clientNonce, which is every message
/// that carries no pubKeyAuth.
fn build_ts_request(version: u8, token: &[u8], pub_key_auth: &[u8], auth_info: &[u8]) -> Vec<u8> {
    build_ts_request_with_nonce(version, token, pub_key_auth, auth_info, &[])
}

/// TSRequest (MS-CSSP 2.2.1). The context tags are written in tag order,
/// `[0] version`, `[1] negoTokens`, `[2] authInfo`, `[3] pubKeyAuth`,
/// `[5] clientNonce`; `[4] errorCode` is a server-only field.
fn build_ts_request_with_nonce(
    version: u8,
    token: &[u8],
    pub_key_auth: &[u8],
    auth_info: &[u8],
    client_nonce: &[u8],
) -> Vec<u8> {
    let mut fields = Vec::new();

    // MS-CSSP 2.2.1 version, a BER INTEGER: from 0x80 on it takes a leading
    // zero octet, or it would read as negative (X.690 8.3.3).
    let ver_inner = ber::encode_integer(i32::from(version));
    fields.extend_from_slice(&ber::encode_tag_len(APP_0, &ver_inner));

    if !token.is_empty() {
        let token_data = ber::encode_tag_len(OCTET_STRING, token);
        let nego_data = ber::encode_tag_len(SEQ, &ber::encode_tag_len(APP_0, &token_data));
        let nego_tokens = ber::encode_tag_len(SEQ, &nego_data);
        fields.extend_from_slice(&ber::encode_tag_len(APP_1, &nego_tokens));
    }

    if !auth_info.is_empty() {
        let auth = ber::encode_tag_len(OCTET_STRING, auth_info);
        fields.extend_from_slice(&ber::encode_tag_len(APP_2, &auth));
    }

    if !pub_key_auth.is_empty() {
        let pka = ber::encode_tag_len(OCTET_STRING, pub_key_auth);
        fields.extend_from_slice(&ber::encode_tag_len(APP_3, &pka));
    }

    if !client_nonce.is_empty() {
        let nonce = ber::encode_tag_len(OCTET_STRING, client_nonce);
        fields.extend_from_slice(&ber::encode_tag_len(APP_5, &nonce));
    }

    ber::encode_tag_len(SEQ, &fields)
}

/// Pulls the NTLM token out of a TSRequest (MS-CSSP 2.2.1): the first
/// `negoTokens[0].negoToken` OCTET STRING inside context tag `[1]`.
///
/// Every DER length is checked against the bytes actually present before it
/// is used to slice, because the server controls them and a slice-index
/// panic would trap the browser (SEC-03).
fn extract_token_from_ts_request(data: &[u8]) -> Result<Vec<u8>, RdpError> {
    // negoTokens: SEQUENCE OF SEQUENCE { [0] OCTET STRING }. Each level is
    // read inside the one around it, so a length that runs past its parent
    // is refused rather than read into what follows.
    let mut inner = ts_request_field(data, APP_1)?;
    for level_tag in [SEQ, SEQ, APP_0, OCTET_STRING] {
        inner = match inner {
            Some(level) => first_tlv(level, level_tag)?,
            None => None,
        };
    }
    inner
        .map(<[u8]>::to_vec)
        .ok_or_else(|| RdpError::Protocol("CredSSP: token not found".into()))
}

/// The content of the TLV at the start of `data` when its tag is `tag`, or
/// `None` for another tag; its length is bounded by `data`.
fn first_tlv(data: &[u8], tag: u8) -> Result<Option<&[u8]>, RdpError> {
    if data.first() != Some(&tag) {
        return Ok(None);
    }
    let mut pos = 1;
    let len = decode_ber_length_bounded(data, &mut pos)?;
    Ok(Some(&data[pos..pos + len]))
}

/// [`ber::decode_length`] plus the check that the announced content fits in
/// what is left of `data`, so callers can slice `data[*pos..*pos + len]`
/// without a bounds panic. The subtraction cannot underflow because
/// `ber::decode_length` only succeeds with `*pos <= data.len()`.
fn decode_ber_length_bounded(data: &[u8], pos: &mut usize) -> Result<usize, RdpError> {
    let len = ber::decode_length(data, pos)?;
    if len > data.len() - *pos {
        return Err(RdpError::Protocol(format!(
            "CredSSP: BER length {len} exceeds the {} remaining bytes",
            data.len() - *pos
        )));
    }
    Ok(len)
}

/// The `[3] pubKeyAuth` OCTET STRING of a TSRequest (MS-CSSP 2.2.1).
///
/// Bounds-checked the same way as [`extract_token_from_ts_request`], since the
/// lengths come from the server.
fn extract_pub_key_auth_from_ts_request(data: &[u8]) -> Result<Vec<u8>, RdpError> {
    let Some(field) = ts_request_field(data, APP_3)? else {
        return Err(RdpError::Auth("CredSSP: server sent no pubKeyAuth".into()));
    };
    first_tlv(field, OCTET_STRING)?
        .map(<[u8]>::to_vec)
        .ok_or_else(|| RdpError::Protocol("CredSSP: pubKeyAuth is not an OCTET STRING".into()))
}

/// The version both peers run: the lower of what the server advertised and
/// what this client implements (MS-CSSP 3.1.5).
///
/// # Errors
///
/// [`RdpError::Protocol`] for a TSRequest with no readable version, and for
/// a server below [`MIN_VERSION`], which would get the public key sealed
/// with no clientNonce (CVE-2018-0886).
fn negotiated_version(data: &[u8]) -> Result<u32, RdpError> {
    let field = ts_request_field(data, APP_0)?
        .ok_or_else(|| RdpError::Protocol("CredSSP: TSRequest carries no version".into()))?;
    let server = read_der_integer(field, "version")?;
    // read_der_integer reads unsigned, for NTSTATUS; a version with its top
    // bit set is a negative INTEGER (X.690 8.3.3), no version at all.
    let mut pos = 1;
    if ber::decode_length(field, &mut pos).is_ok()
        && field.get(pos).is_some_and(|octet| octet & 0x80 != 0)
    {
        return Err(RdpError::Protocol(
            "CredSSP: the server's version is a negative INTEGER".into(),
        ));
    }
    if server < MIN_VERSION {
        return Err(RdpError::Protocol(format!(
            "CredSSP: the server speaks version {server}; versions below {MIN_VERSION} \
             lack the CVE-2018-0886 binding hash, so the login is refused"
        )));
    }
    Ok(server.min(u32::from(CLIENT_VERSION)))
}

/// `[4] errorCode` of a TSRequest (MS-CSSP 2.2.1): the NTSTATUS the server
/// failed the authentication with, sent only by servers at version 3 and
/// above, so no version check is needed -- a version 2 server never writes
/// the field. Only a non-zero code is a failure; servers that carry the field
/// through a successful exchange send STATUS_SUCCESS in it.
///
/// Every code maps to the same error text: which of wrong password, unknown
/// account or locked account it was is exactly what an attacker probing the
/// server would want, so it stays out of what the caller can show. The code
/// itself is logged at debug for troubleshooting.
///
/// The text says what the client actually knows, which is less than "the
/// password is wrong": a server that could not verify the message answers
/// with the same status. gnome-remote-desktop sent STATUS_LOGON_FAILURE for
/// the NLMP-MIC regression, whose real cause, SEC_E_MESSAGE_ALTERED, was only
/// in its own log, and the text used to send whoever read it off to doubt the
/// password (`docs/audit/2026-09-21-nla-mic-regression.md`). So it names both
/// and says where the difference is written down.
///
/// That is the text for the reply to the AUTHENTICATE. The reply to the
/// NEGOTIATE comes before any user name or password has crossed (the
/// NEGOTIATE carries neither, MS-NLMP 2.2.1.1), so its text says that
/// instead, and the page does not tell the person to check them (audit
/// 2026-10-22, `cssp-error-code-on-first-leg-blames-the-password`).
fn reject_error_code(data: &[u8], answering: Answering) -> Result<(), RdpError> {
    let Some(field) = ts_request_field(data, APP_4)? else {
        return Ok(());
    };
    let code = read_der_integer(field, "errorCode")?;
    log::debug!("[CredSSP] the server's errorCode is 0x{code:08x}");
    if code == 0 {
        return Ok(());
    }
    const REFUSED: &str = "the server refused the login: a wrong user name or password, \
                           or a message it could not verify; the server's own log says which";
    const REFUSED_FIRST: &str =
        "the server refused NLA before any user name or password was sent: its own log says why";
    let refused = match answering {
        Answering::Negotiate => REFUSED_FIRST,
        Answering::Authenticate => REFUSED,
    };
    log::error!("[CredSSP] {refused}");
    Err(RdpError::Auth(format!("CredSSP: {refused}")))
}

/// Which of the client's messages a server's TSRequest answers, for the
/// words of a refusal.
#[derive(Clone, Copy)]
enum Answering {
    /// The NEGOTIATE, which carries no credential.
    Negotiate,
    /// The AUTHENTICATE, which carries the user name and the proof of the
    /// password.
    Authenticate,
}

/// Content of the first top-level `[n]` field of a TSRequest, or `None` when
/// the field is absent. The one walk of the TSRequest's fields: the token,
/// the pubKeyAuth, the version and the errorCode are each read through it
/// (audit 2026-10-22, REF-006). Bounds-checked like the other TSRequest readers,
/// because the lengths come from the server (SEC-03).
fn ts_request_field(data: &[u8], tag: u8) -> Result<Option<&[u8]>, RdpError> {
    let mut pos = 0;
    if data.first() != Some(&SEQ) {
        return Err(RdpError::Protocol("CredSSP: expected SEQUENCE".into()));
    }
    pos += 1;
    let seq_len = decode_ber_length_bounded(data, &mut pos)?;
    // cannot overflow: decode_ber_length_bounded proved pos + seq_len <= data.len()
    let end = pos + seq_len;

    while pos < end {
        let field_tag = data[pos];
        pos += 1;
        let field_len = decode_ber_length_bounded(data, &mut pos)?;
        if field_tag == tag {
            return Ok(Some(&data[pos..pos + field_len]));
        }
        pos += field_len;
    }
    Ok(None)
}

/// A DER INTEGER (X.690 8.3) read as an unsigned value. The only INTEGERs a
/// server sends in a TSRequest are the version and an NTSTATUS, so anything
/// wider than four content octets is malformed; an NTSTATUS such as
/// 0xC000006D has its high bit set and is still read as unsigned, which is
/// how MS-CSSP 2.2.1 uses the field.
fn read_der_integer(data: &[u8], what: &str) -> Result<u32, RdpError> {
    let mut pos = 0;
    if data.first() != Some(&INTEGER) {
        return Err(RdpError::Protocol(format!(
            "CredSSP: {what} is not an INTEGER"
        )));
    }
    pos += 1;
    let len = decode_ber_length_bounded(data, &mut pos)?;
    let content = &data[pos..pos + len];
    // X.690 8.3.2: a leading zero octet only keeps the value non-negative.
    let value = match content {
        [0, rest @ ..] if !rest.is_empty() => rest,
        other => other,
    };
    if value.is_empty() || value.len() > 4 {
        return Err(RdpError::Protocol(format!(
            "CredSSP: {what} INTEGER is {len} octets"
        )));
    }
    Ok(value.iter().fold(0u32, |acc, &b| (acc << 8) | u32::from(b)))
}

/// SHA-256 over a label, the clientNonce and the public key (MS-CSSP 3.1.5).
fn binding_hash(label: &[u8], nonce: &[u8], pub_key: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    hasher.update(label);
    hasher.update(nonce);
    hasher.update(pub_key);
    hasher.finalize().to_vec()
}

/// MS-CSSP 3.1.5 step 4: the server answers with the Server-To-Client
/// binding hash over the client's nonce and public key, sealed under the
/// server-to-client keys.
/// Checking it is the only proof the client gets that the peer holds the
/// account's key material, so a mismatch aborts before TSCredentials -- which
/// carries the cleartext password -- goes out.
fn verify_server_pub_key_auth(
    security: &mut NtlmSecurity,
    pub_key_auth: &[u8],
    pub_key: &[u8],
    nonce: &[u8],
) -> Result<(), RdpError> {
    use subtle::ConstantTimeEq;

    let plain = security.gss_decrypt(pub_key_auth)?;
    let expected = binding_hash(SERVER_TO_CLIENT_LABEL, nonce, pub_key);
    if bool::from(plain.ct_eq(&expected)) {
        Ok(())
    } else {
        Err(RdpError::Auth(
            "CredSSP: server pubKeyAuth does not match the TLS public key".into(),
        ))
    }
}

/// TSCredentials with a TSPasswordCreds (MS-CSSP 2.2.1.2, 2.2.1.2.1). Every
/// buffer from the UTF-16 password on carries it in the clear, so each one is
/// `Zeroizing` and the encoding reaches the caller that way too: the
/// TSCredentials only stops being a password once it is sealed (SEC-18).
fn build_ts_credentials(domain: &str, user: &str, password: &str) -> Zeroizing<Vec<u8>> {
    use super::ntlm::to_utf16_le;

    let domain_utf16 = to_utf16_le(domain);
    let user_utf16 = to_utf16_le(user);
    let pass_utf16 = Zeroizing::new(to_utf16_le(password));

    let domain_field =
        ber::encode_tag_len(APP_0, &ber::encode_tag_len(OCTET_STRING, &domain_utf16));
    let user_field = ber::encode_tag_len(APP_1, &ber::encode_tag_len(OCTET_STRING, &user_utf16));
    let pass_octets = Zeroizing::new(ber::encode_tag_len(OCTET_STRING, &pass_utf16));
    let pass_field = Zeroizing::new(ber::encode_tag_len(APP_2, &pass_octets));

    let mut pw_creds_inner = Zeroizing::new(Vec::new());
    pw_creds_inner.extend_from_slice(&domain_field);
    pw_creds_inner.extend_from_slice(&user_field);
    pw_creds_inner.extend_from_slice(&pass_field);
    let pw_creds = Zeroizing::new(ber::encode_tag_len(SEQ, &pw_creds_inner));

    let cred_type = ber::encode_tag_len(APP_0, &ber::encode_tag_len(INTEGER, &[1u8]));
    let pw_creds_octets = Zeroizing::new(ber::encode_tag_len(OCTET_STRING, &pw_creds));
    let credentials_field = Zeroizing::new(ber::encode_tag_len(APP_1, &pw_creds_octets));

    let mut ts_creds_inner = Zeroizing::new(Vec::new());
    ts_creds_inner.extend_from_slice(&cred_type);
    ts_creds_inner.extend_from_slice(&credentials_field);
    Zeroizing::new(ber::encode_tag_len(SEQ, &ts_creds_inner))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::nla::ntlm::{hmac_md5, to_utf16_le, NtlmRng, NtlmSecurity, Rc4Cipher};
    use async_trait::async_trait;
    use proptest::prelude::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::future::Future;
    use std::pin::Pin;
    use std::rc::Rc;
    use std::task::{Context, Poll, Waker};

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    // ── Scripted transport: server bytes queued in `inbox`, client sends
    // recorded in `sent`; recv_exact pends until the bytes are all there.

    type Inbox = Rc<RefCell<VecDeque<u8>>>;
    type Sent = Rc<RefCell<Vec<Vec<u8>>>>;

    struct Scripted {
        inbox: Inbox,
        sent: Sent,
    }

    #[async_trait(?Send)]
    impl Transport for Scripted {
        async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
            self.sent.borrow_mut().push(data.to_vec());
            Ok(())
        }

        async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
            let inbox = self.inbox.clone();
            std::future::poll_fn(move |_cx| {
                let mut inbox = inbox.borrow_mut();
                if inbox.len() >= n {
                    Poll::Ready(Ok(inbox.drain(..n).collect()))
                } else {
                    Poll::Pending
                }
            })
            .await
        }

        async fn close(&mut self) {}

        async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
            Ok(Vec::new())
        }
    }

    struct FixedRng(Vec<u8>);

    impl NtlmRng for FixedRng {
        fn fill(&mut self, buf: &mut [u8]) -> Result<(), RdpError> {
            let take: Vec<u8> = self.0.drain(..buf.len()).collect();
            buf.copy_from_slice(&take);
            Ok(())
        }
    }

    const CLIENT_CHALLENGE: [u8; 8] = [0xaa; 8];
    const SESSION_KEY: [u8; 16] = [0x55; 16];
    const PUB_KEY: [u8; 20] = [0xC0; 20];

    /// CredSSP client with the MS-NLMP 4.2.1 credentials and random bytes,
    /// a zero clock, and 32 extra RNG bytes for a clientNonce (SEC-10).
    fn client() -> (Cssp<Scripted>, Inbox, Sent) {
        let inbox: Inbox = Rc::default();
        let sent: Sent = Rc::default();
        let transport = Scripted {
            inbox: inbox.clone(),
            sent: sent.clone(),
        };
        let rng = FixedRng([&CLIENT_CHALLENGE[..], &SESSION_KEY[..], &[0x77; 32]].concat());
        let ntlm = Ntlm::with_rng_and_clock(
            "Domain",
            "User",
            "Password",
            Box::new(rng),
            Box::new(|| [0; 8]),
        );
        (Cssp::with_ntlm(transport, ntlm), inbox, sent)
    }

    fn feed(inbox: &Inbox, bytes: &[u8]) {
        inbox.borrow_mut().extend(bytes.iter().copied());
    }

    fn poll_once<F: Future>(fut: &mut Pin<Box<F>>) -> Poll<F::Output> {
        fut.as_mut().poll(&mut Context::from_waker(Waker::noop()))
    }

    fn block_on<F: Future>(fut: F) -> F::Output {
        let mut fut = Box::pin(fut);
        match poll_once(&mut fut) {
            Poll::Ready(v) => v,
            Poll::Pending => panic!("future pended: scripted bytes missing"),
        }
    }

    /// The CHALLENGE_MESSAGE of MS-NLMP 4.2.4.3.
    fn challenge() -> Vec<u8> {
        hex(
            "4e544c4d53535000 02000000 0c000c00 38000000 33828ae2 0123456789abcdef \
             0000000000000000 24002400 44000000 0600701700 00000f \
             530065007200760065007200 \
             02000c0044006f006d00610069006e00 01000c00530065007200760065007200 00000000",
        )
    }

    /// GSS_WrapEx as the server does it: `plain` sealed under the
    /// server-to-client keys (MS-NLMP 3.4.5.2, 3.4.5.3) at sequence number 0.
    /// Written out here rather than reusing [`NtlmSecurity`] so the test is an
    /// independent implementation of the peer.
    fn server_seal(session_key: &[u8], plain: &[u8]) -> Vec<u8> {
        use md5::Digest;
        let derive =
            |magic: &[u8]| -> [u8; 16] { md5::Md5::digest([session_key, magic].concat()).into() };
        let seal_key = derive(b"session key to server-to-client sealing key magic constant\0");
        let sign_key = derive(b"session key to server-to-client signing key magic constant\0");
        let mut rc4 = Rc4Cipher::new(&seal_key);
        let sealed = rc4.process(plain);
        let checksum = hmac_md5(&sign_key, &[&0u32.to_le_bytes()[..], plain].concat());
        let sealed_checksum = rc4.process(&checksum[..8]);
        let mut out = vec![0x01u8, 0x00, 0x00, 0x00];
        out.extend_from_slice(&sealed_checksum);
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&sealed);
        out
    }

    /// What a server below version 5 answered at MS-CSSP 3.1.5 step 4: the
    /// client's public key with the first byte incremented, sealed. Kept to
    /// show a version 6 client refuses it.
    fn server_pub_key_auth(session_key: &[u8], pub_key: &[u8]) -> Vec<u8> {
        let mut plain = pub_key.to_vec();
        if let Some(first) = plain.first_mut() {
            *first = first.wrapping_add(1);
        }
        server_seal(session_key, &plain)
    }

    /// The two binding-hash labels of MS-CSSP 3.1.5 spelled out instead of
    /// taken from the module: a test that builds the server's answer with the
    /// same constant the client checks against passes whatever the constant
    /// says, and a wrong Server-To-Client label breaks every real version 6
    /// login. Each is 37 characters and the terminating NUL, the length
    /// FreeRDP's ClientServerHashMagic and ServerClientHashMagic have.
    const CLIENT_LABEL: &[u8] = b"CredSSP Client-To-Server Binding Hash\0";
    const SERVER_LABEL: &[u8] = b"CredSSP Server-To-Client Binding Hash\0";

    /// SHA-256 over label, clientNonce and public key (MS-CSSP 3.1.5), spelled
    /// out here so it stays an independent implementation of the peer.
    fn expected_binding_hash(label: &[u8], nonce: &[u8], pub_key: &[u8]) -> Vec<u8> {
        use sha2::{Digest, Sha256};

        assert_eq!(label.len(), 38, "37 characters and the terminating NUL");
        let mut hasher = Sha256::new();
        hasher.update(label);
        hasher.update(nonce);
        hasher.update(pub_key);
        hasher.finalize().to_vec()
    }

    /// The nonce [`client`]'s random source hands out after the NTLM randoms.
    const NONCE: [u8; 32] = [0x77; 32];

    /// What a version 5 or 6 server answers at MS-CSSP 3.1.5 step 4: the
    /// Server-To-Client binding hash over [`NONCE`] and the key, sealed.
    fn server_binding_reply(session_key: &[u8], pub_key: &[u8]) -> Vec<u8> {
        server_seal(
            session_key,
            &expected_binding_hash(SERVER_LABEL, &NONCE, pub_key),
        )
    }

    /// A server TSRequest carrying `[4] errorCode` (MS-CSSP 2.2.1), optionally
    /// beside a `[3] pubKeyAuth`. [`build_ts_request`] cannot make one: the
    /// errorCode is a server-only field.
    fn server_ts_request_with_error_code(version: u8, pub_key_auth: &[u8], code: u32) -> Vec<u8> {
        let mut fields = ber::encode_tag_len(APP_0, &ber::encode_tag_len(INTEGER, &[version]));
        if !pub_key_auth.is_empty() {
            let pka = ber::encode_tag_len(OCTET_STRING, pub_key_auth);
            fields.extend_from_slice(&ber::encode_tag_len(APP_3, &pka));
        }
        let error = ber::encode_tag_len(INTEGER, &code.to_be_bytes());
        fields.extend_from_slice(&ber::encode_tag_len(APP_4, &error));
        ber::encode_tag_len(SEQ, &fields)
    }

    // ── test-side DER walker

    /// (tag, content) of every TLV directly inside `data`.
    fn tlvs(data: &[u8]) -> Vec<(u8, Vec<u8>)> {
        let mut out = Vec::new();
        let mut pos = 0;
        while pos < data.len() {
            let tag = data[pos];
            pos += 1;
            let len = ber::decode_length(data, &mut pos).unwrap();
            out.push((tag, data[pos..pos + len].to_vec()));
            pos += len;
        }
        out
    }

    /// The children of a TSRequest SEQUENCE.
    fn ts_request_fields(data: &[u8]) -> Vec<(u8, Vec<u8>)> {
        let outer = tlvs(data);
        assert_eq!(outer.len(), 1, "one top-level TLV");
        assert_eq!(outer[0].0, SEQ);
        tlvs(&outer[0].1)
    }

    fn field(fields: &[(u8, Vec<u8>)], tag: u8) -> Option<Vec<u8>> {
        fields
            .iter()
            .find(|(t, _)| *t == tag)
            .map(|(_, v)| v.clone())
    }

    fn version_of(data: &[u8]) -> u8 {
        let ver = field(&ts_request_fields(data), APP_0).unwrap();
        assert_eq!(&ver[..2], &[INTEGER, 0x01]);
        ver[2]
    }

    /// `[n] OCTET STRING` content.
    fn octet_string_in(fields: &[(u8, Vec<u8>)], tag: u8) -> Option<Vec<u8>> {
        field(fields, tag).map(|v| {
            let inner = tlvs(&v);
            assert_eq!(inner.len(), 1);
            assert_eq!(inner[0].0, OCTET_STRING);
            inner[0].1.clone()
        })
    }

    // ── build_ts_request

    #[test]
    fn ts_request_with_a_token_is_byte_exact() {
        let token = [0x11u8; 32];
        let out = build_ts_request(2, &token, &[], &[]);
        let mut expected = hex("30 2F A0 03 02 01 02 A1 28 30 26 30 24 A0 22 04 20");
        expected.extend_from_slice(&token);
        assert_eq!(out, expected);
    }

    #[test]
    fn ts_request_with_version_only() {
        assert_eq!(
            build_ts_request(2, &[], &[], &[]),
            hex("30 05 A0 03 02 01 02")
        );
        assert_eq!(
            build_ts_request(6, &[], &[], &[]),
            hex("30 05 A0 03 02 01 06")
        );
    }

    #[test]
    fn ts_request_orders_fields_as_nego_tokens_auth_info_pub_key_auth() {
        let out = build_ts_request(2, &[1, 2], &[3, 4, 5], &[6]);
        let fields = ts_request_fields(&out);
        let tags: Vec<u8> = fields.iter().map(|(t, _)| *t).collect();
        assert_eq!(tags, vec![APP_0, APP_1, APP_2, APP_3]);
        assert_eq!(field(&fields, APP_2).unwrap(), hex("04 01 06"));
        assert_eq!(field(&fields, APP_3).unwrap(), hex("04 03 03 04 05"));
        assert_eq!(extract_token_from_ts_request(&out).unwrap(), vec![1, 2]);

        let out = build_ts_request(2, &[], &[9], &[]);
        let tags: Vec<u8> = ts_request_fields(&out).iter().map(|(t, _)| *t).collect();
        assert_eq!(tags, vec![APP_0, APP_3]);
    }

    #[test]
    fn ts_request_uses_long_length_forms_for_large_tokens() {
        let token = vec![0x22u8; 0x100];
        let out = build_ts_request(2, &token, &[], &[]);
        assert_eq!(&out[..4], &[0x30, 0x82, 0x01, 0x19]);
        assert_eq!(out.len(), 4 + 0x119);
        assert_eq!(extract_token_from_ts_request(&out).unwrap(), token);
    }

    // ── extract_token_from_ts_request

    #[test]
    fn extract_token_requires_a_sequence_and_a_nego_token() {
        assert!(matches!(
            extract_token_from_ts_request(&[]),
            Err(RdpError::Protocol(_))
        ));
        assert!(matches!(
            extract_token_from_ts_request(&hex("A0 03 02 01 02")),
            Err(RdpError::Protocol(_))
        ));
        assert!(matches!(
            extract_token_from_ts_request(&hex("30 05 A0 03 02 01 02")),
            Err(RdpError::Protocol(_))
        ));
        // [1] present but not the SEQUENCE OF SEQUENCE nesting
        assert!(matches!(
            extract_token_from_ts_request(&hex("30 09 A0 03 02 01 02 A1 02 04 00")),
            Err(RdpError::Protocol(_))
        ));
        assert!(matches!(
            extract_token_from_ts_request(&hex("30 0B A0 03 02 01 02 A1 04 30 02 30 00")),
            Err(RdpError::Protocol(_))
        ));
    }

    #[test]
    fn extract_token_finds_the_token_after_other_fields() {
        let mut fields = hex("A0 03 02 01 02 A3 02 04 00");
        fields.extend_from_slice(&hex("A1 0A 30 08 30 06 A0 04 04 02 BE EF"));
        let req = ber::encode_tag_len(SEQ, &fields);
        assert_eq!(
            extract_token_from_ts_request(&req).unwrap(),
            vec![0xBE, 0xEF]
        );
        // trailing bytes after the SEQUENCE are ignored
        let mut with_trailer = req;
        with_trailer.extend_from_slice(&[0xFF; 4]);
        assert_eq!(
            extract_token_from_ts_request(&with_trailer).unwrap(),
            vec![0xBE, 0xEF]
        );
        assert_eq!(
            extract_token_from_ts_request(&build_ts_request(2, &[0], &[], &[])).unwrap(),
            vec![0]
        );
    }

    #[test]
    fn cssp_extract_token_rejects_overlong_field_length() {
        assert!(matches!(
            extract_token_from_ts_request(&hex("30 04 A1 10 00 00")),
            Err(RdpError::Protocol(_))
        ));
    }

    #[test]
    fn cssp_extract_token_rejects_overlong_token_length() {
        let req = hex("30 0C A1 0A 30 08 30 06 A0 04 04 10 BE EF");
        assert!(matches!(
            extract_token_from_ts_request(&req),
            Err(RdpError::Protocol(_))
        ));
        let req = hex("30 20 A1 0A 30 08 30 06 A0 04 04 02 BE EF");
        assert!(matches!(
            extract_token_from_ts_request(&req),
            Err(RdpError::Protocol(_))
        ));
    }

    #[test]
    fn cssp_extract_token_survives_truncation_and_length_mutation() {
        let full = build_ts_request(2, &[0x11; 40], &[0x22; 8], &[0x33; 16]);
        for cut in 0..full.len() {
            let _ = extract_token_from_ts_request(&full[..cut]);
        }
        // every length byte in the nested chain off by one, and at maximum
        for at in [1usize, 8, 10, 12, 14, 16] {
            for v in [full[at].wrapping_sub(1), full[at] + 1, 0x7F, 0x84] {
                let mut mutated = full.clone();
                mutated[at] = v;
                let _ = extract_token_from_ts_request(&mutated);
            }
        }
    }

    /// CL-56 (inventory 2026-10-17): each nested negoTokens length is read
    /// inside its parent. Here the outer SEQUENCE holds two bytes, and the
    /// token it would reach lies past them, inside `[1]` but not inside it.
    #[test]
    fn a_nested_nego_token_length_past_its_parent_is_refused() {
        let good = hex("30 0C A1 0A 30 08 30 06 A0 04 04 02 BE EF");
        assert_eq!(extract_token_from_ts_request(&good).unwrap(), [0xBE, 0xEF]);
        let past_parent = hex("30 0C A1 0A 30 02 30 06 A0 04 04 02 BE EF");
        assert!(matches!(
            extract_token_from_ts_request(&past_parent),
            Err(RdpError::Protocol(_))
        ));
    }

    #[test]
    fn cssp_extract_token_never_panics_on_arbitrary_bytes() {
        let mut runner = proptest::test_runner::TestRunner::default();
        // Up to 200 bytes, past the 127 at which a length takes its long
        // form (CL-46).
        let strategy = prop::collection::vec(any::<u8>(), 0..200);
        runner
            .run(&strategy, |data| {
                let _ = extract_token_from_ts_request(&data);
                let mut with_seq = vec![0x30, 0x81, data.len() as u8];
                with_seq.extend_from_slice(&data);
                let _ = extract_token_from_ts_request(&with_seq);
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn cssp_parse_ts_request_surfaces_error_code() {
        let (mut cssp, inbox, sent) = client();
        feed(&inbox, &hex("30 0D A0 03 02 01 06 A4 06 02 04 C0 00 00 6D"));
        let result = block_on(cssp.authenticate(&PUB_KEY));
        let Err(RdpError::Auth(message)) = &result else {
            panic!("{result:?}");
        };
        // Only the NEGOTIATE has gone, which carries no user name and no
        // password (MS-NLMP 2.2.1.1), so the text does not send the person
        // off to doubt them (audit 2026-10-22,
        // `cssp-error-code-on-first-leg-blames-the-password`).
        assert!(
            message.contains("before any user name or password was sent"),
            "{message}"
        );
        assert!(!message.contains("refused the login"), "{message}");
        assert!(message.contains("own log"), "{message}");
        assert!(!message.to_lowercase().contains("c000006d"), "{message}");
        assert_eq!(sent.borrow().len(), 1);
    }

    // ── build_ts_credentials (MS-CSSP 2.2.1.2, 2.2.1.2.1)

    #[test]
    fn ts_credentials_are_byte_exact_for_the_spec_credentials() {
        let out = build_ts_credentials("Domain", "User", "Password");
        let mut expected = hex("30 3B A0 03 02 01 01 A1 34 04 32 30 30");
        expected.extend_from_slice(&hex("A0 0E 04 0C"));
        expected.extend_from_slice(&to_utf16_le("Domain"));
        expected.extend_from_slice(&hex("A1 0A 04 08"));
        expected.extend_from_slice(&to_utf16_le("User"));
        expected.extend_from_slice(&hex("A2 12 04 10"));
        expected.extend_from_slice(&to_utf16_le("Password"));
        assert_eq!(out.as_slice(), expected);
    }

    #[test]
    fn ts_credentials_with_empty_fields() {
        assert_eq!(
            build_ts_credentials("", "", "").as_slice(),
            hex("30 17 A0 03 02 01 01 A1 10 04 0E 30 0C A0 02 04 00 A1 02 04 00 A2 02 04 00")
        );
    }

    /// A password over 32768 characters makes the TSPasswordCreds password
    /// OCTET STRING 0x10000 bytes or more, which needs the three-octet long
    /// form (X.690 8.1.3.5). SEC-16: the two-octet-only encoder truncated the
    /// length and produced a TSCredentials no server can parse.
    #[test]
    fn ts_credentials_with_a_long_password_encode_the_long_length_form() {
        let password = "p".repeat(0x9000);
        let password_utf16 = to_utf16_le(&password);
        let out = build_ts_credentials("Domain", "User", &password);

        // [2] password, its tag and the 24-bit length of the OCTET STRING,
        // which is itself wrapped in a 5-octet tag-length header
        let len = password_utf16.len();
        let inner = len + 5;
        let header = [
            APP_2,
            0x83,
            (inner >> 16) as u8,
            (inner >> 8) as u8,
            inner as u8,
            OCTET_STRING,
            0x83,
            (len >> 16) as u8,
            (len >> 8) as u8,
            len as u8,
        ];
        let at = out.len() - len - header.len();
        assert_eq!(&out[at..at + header.len()], &header);

        let (domain, user, pass) = password_creds(&out);
        assert_eq!(domain, to_utf16_le("Domain"));
        assert_eq!(user, to_utf16_le("User"));
        assert!(pass == password_utf16, "password survives the round trip");
    }

    /// TSPasswordCreds fields back out of a TSCredentials.
    fn password_creds(ts_credentials: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let outer = tlvs(ts_credentials);
        assert_eq!(outer[0].0, SEQ);
        let fields = tlvs(&outer[0].1);
        assert_eq!(field(&fields, APP_0).unwrap(), hex("02 01 01"));
        let creds = octet_string_in(&fields, APP_1).unwrap();
        let pw = tlvs(&creds);
        assert_eq!(pw[0].0, SEQ);
        let pw = tlvs(&pw[0].1);
        (
            octet_string_in(&pw, APP_0).unwrap(),
            octet_string_in(&pw, APP_1).unwrap(),
            octet_string_in(&pw, APP_2).unwrap(),
        )
    }

    // ── recv_ts_request

    #[test]
    fn recv_ts_request_returns_the_whole_der_for_short_and_long_lengths() {
        let (mut cssp, inbox, _) = client();
        let short = build_ts_request(2, &[0x11; 32], &[], &[]);
        let long1 = build_ts_request(2, &[0x22; 0x90], &[], &[]);
        let long2 = build_ts_request(2, &[0x33; 0x200], &[], &[]);
        feed(&inbox, &short);
        feed(&inbox, &long1);
        feed(&inbox, &long2);
        assert_eq!(block_on(cssp.recv_ts_request()).unwrap(), short);
        assert_eq!(block_on(cssp.recv_ts_request()).unwrap(), long1);
        assert_eq!(block_on(cssp.recv_ts_request()).unwrap(), long2);
        assert!(inbox.borrow().is_empty());
    }

    #[test]
    fn recv_ts_request_rejects_a_non_sequence_tag() {
        let (mut cssp, inbox, _) = client();
        feed(&inbox, &[0x03, 0x00, 0x00, 0x0B]);
        assert!(matches!(
            block_on(cssp.recv_ts_request()),
            Err(RdpError::Protocol(_))
        ));
    }

    #[test]
    fn recv_ts_request_pends_until_the_body_arrived() {
        let (mut cssp, inbox, _) = client();
        feed(&inbox, &hex("30 05 A0 03 02"));
        let mut fut = Box::pin(cssp.recv_ts_request());
        assert!(poll_once(&mut fut).is_pending());
        drop(fut);
        let (mut cssp, inbox, _) = client();
        feed(&inbox, &hex("30 05 A0 03 02 01 02"));
        assert_eq!(
            block_on(cssp.recv_ts_request()).unwrap(),
            hex("30 05 A0 03 02 01 02")
        );
    }

    /// `30 80` is BER's indefinite length, which DER does not allow and
    /// `ber::decode_length` refuses. The frame reader took it as a whole
    /// TSRequest of no bytes and left the refusal to the field reader a step
    /// later (audit 2026-10-22, REF-006): it is refused where it is read,
    /// in the words the field reader uses.
    #[test]
    fn cssp_recv_ts_request_refuses_the_indefinite_length() {
        let (mut cssp, inbox, _) = client();
        feed(&inbox, &hex("30 80 01 02"));
        let mut fut = Box::pin(cssp.recv_ts_request());
        let Poll::Ready(Err(RdpError::Protocol(message))) = poll_once(&mut fut) else {
            panic!("the indefinite form refused");
        };
        assert!(message.contains("indefinite"), "{message}");
        drop(fut);
        assert_eq!(inbox.borrow().iter().copied().collect::<Vec<_>>(), [1, 2]);
    }

    /// SEC-07: an oversized length or an over-long length encoding is an
    /// error as soon as the header is in, before any recv_exact for the
    /// body, so the bytes that follow the header stay in the transport.
    #[test]
    fn cssp_recv_ts_request_rejects_oversized_length() {
        let (mut cssp, inbox, _) = client();
        feed(&inbox, &hex("30 84 FF FF FF FF 01 02 03"));
        let mut fut = Box::pin(cssp.recv_ts_request());
        assert!(matches!(
            poll_once(&mut fut),
            Poll::Ready(Err(RdpError::Protocol(_)))
        ));
        drop(fut);
        assert_eq!(
            inbox.borrow().iter().copied().collect::<Vec<_>>(),
            [1, 2, 3]
        );

        // Five length octets are refused without reading them.
        let (mut cssp, inbox, _) = client();
        feed(&inbox, &hex("30 85 00 00 00 00 10"));
        let mut fut = Box::pin(cssp.recv_ts_request());
        assert!(matches!(
            poll_once(&mut fut),
            Poll::Ready(Err(RdpError::Protocol(_)))
        ));
        drop(fut);
        assert_eq!(inbox.borrow().len(), 5);
    }

    /// The cap is inclusive: exactly 64 KiB of content is still read, one
    /// byte more is refused, and a non-minimal 4-octet length under the cap
    /// is accepted like any BER reader would.
    #[test]
    fn recv_ts_request_cap_boundary() {
        let (mut cssp, inbox, _) = client();
        let mut at_cap = hex("30 83 01 00 00");
        at_cap.extend(std::iter::repeat_n(0x44, MAX_TS_REQUEST_LEN));
        feed(&inbox, &at_cap);
        assert_eq!(block_on(cssp.recv_ts_request()).unwrap(), at_cap);

        let (mut cssp, inbox, _) = client();
        feed(&inbox, &hex("30 83 01 00 01"));
        let mut fut = Box::pin(cssp.recv_ts_request());
        assert!(matches!(
            poll_once(&mut fut),
            Poll::Ready(Err(RdpError::Protocol(_)))
        ));
        drop(fut);

        let (mut cssp, inbox, _) = client();
        let padded = hex("30 84 00 00 00 05 A0 03 02 01 02");
        feed(&inbox, &padded);
        assert_eq!(block_on(cssp.recv_ts_request()).unwrap(), padded);
    }

    // ── authenticate: the three-message exchange (MS-CSSP 3.1.5)

    #[test]
    fn authenticate_sends_negotiate_authenticate_with_pub_key_auth_then_credentials() {
        let (mut cssp, inbox, sent) = client();
        feed(&inbox, &build_ts_request(6, &challenge(), &[], &[]));
        let reply = server_binding_reply(&SESSION_KEY, &PUB_KEY);
        feed(&inbox, &build_ts_request(6, &[], &reply, &[]));
        block_on(cssp.authenticate(&PUB_KEY)).unwrap();
        let sent = sent.borrow();
        assert_eq!(sent.len(), 3);

        // 1: version 6, NTLM NEGOTIATE
        let f1 = ts_request_fields(&sent[0]);
        assert_eq!(version_of(&sent[0]), 6);
        assert_eq!(
            extract_token_from_ts_request(&sent[0]).unwrap(),
            hex("4e544c4d53535000 01000000 35820860 0000000000000000 0000000000000000")
        );
        assert!(field(&f1, APP_2).is_none() && field(&f1, APP_3).is_none());

        // 2: AUTHENTICATE + pubKeyAuth = GSS_Wrap(binding hash), seq 0,
        // and the clientNonce the hash is over
        let f2 = ts_request_fields(&sent[1]);
        assert_eq!(version_of(&sent[1]), 6);
        let authenticate = extract_token_from_ts_request(&sent[1]).unwrap();
        assert_eq!(&authenticate[..12], b"NTLMSSP\0\x03\0\0\0");
        assert_eq!(authenticate.len(), 232);
        let mut expected_security = NtlmSecurity::new(&SESSION_KEY);
        assert_eq!(
            octet_string_in(&f2, APP_3).unwrap(),
            expected_security.gss_encrypt(&expected_binding_hash(CLIENT_LABEL, &NONCE, &PUB_KEY))
        );
        assert_eq!(octet_string_in(&f2, APP_5).unwrap(), NONCE);
        assert!(field(&f2, APP_2).is_none());

        // 3: authInfo = GSS_Wrap(TSCredentials), seq 1, nothing else
        let f3 = ts_request_fields(&sent[2]);
        let tags: Vec<u8> = f3.iter().map(|(t, _)| *t).collect();
        assert_eq!(tags, vec![APP_0, APP_2]);
        let creds = build_ts_credentials("Domain", "User", "Password");
        assert_eq!(
            octet_string_in(&f3, APP_2).unwrap(),
            expected_security.gss_encrypt(&creds)
        );
        assert!(inbox.borrow().is_empty());
    }

    /// The server proves it holds the session key by sealing the
    /// Server-To-Client binding hash back (MS-CSSP 3.1.5); only then do the
    /// credentials go out. Version 5 is the floor and runs the same exchange.
    #[test]
    fn authenticate_accepts_the_sealed_server_pub_key_auth() {
        let (mut cssp, inbox, sent) = client();
        feed(&inbox, &build_ts_request(5, &challenge(), &[], &[]));
        let reply = server_binding_reply(&SESSION_KEY, &PUB_KEY);
        feed(&inbox, &build_ts_request(5, &[], &reply, &[]));
        block_on(cssp.authenticate(&PUB_KEY)).unwrap();
        assert_eq!(sent.borrow().len(), 3);
    }

    /// Rejected too (SEC-02): the client's own binding hash sealed back,
    /// which is a replay; a correct reply sealed under a session key the
    /// peer made up; and no pubKeyAuth at all.
    #[test]
    fn cssp_authenticate_rejects_a_pub_key_auth_that_is_not_the_server_binding() {
        for reply in [
            server_seal(
                &SESSION_KEY,
                &expected_binding_hash(CLIENT_LABEL, &NONCE, &PUB_KEY),
            ),
            server_binding_reply(&[0x11; 16], &PUB_KEY),
            Vec::new(),
        ] {
            let (mut cssp, inbox, sent) = client();
            feed(&inbox, &build_ts_request(6, &challenge(), &[], &[]));
            feed(&inbox, &build_ts_request(6, &[], &reply, &[]));
            assert!(matches!(
                block_on(cssp.authenticate(&PUB_KEY)),
                Err(RdpError::Auth(_))
            ));
            assert_eq!(sent.borrow().len(), 2);
        }
    }

    #[test]
    fn cssp_authenticate_rejects_wrong_server_pub_key_auth() {
        let (mut cssp, inbox, sent) = client();
        feed(&inbox, &build_ts_request(6, &challenge(), &[], &[]));
        feed(&inbox, &build_ts_request(6, &[], &[0x99; 32], &[]));
        assert!(matches!(
            block_on(cssp.authenticate(&PUB_KEY)),
            Err(RdpError::Auth(_))
        ));
        assert_eq!(sent.borrow().len(), 2);
    }

    #[test]
    fn cssp_authenticate_advertises_version_6() {
        let (mut cssp, inbox, sent) = client();
        feed(&inbox, &build_ts_request(6, &challenge(), &[], &[]));
        let mut fut = Box::pin(cssp.authenticate(&PUB_KEY));
        let _ = poll_once(&mut fut);
        assert_eq!(version_of(&sent.borrow()[0]), 6);
    }

    #[test]
    fn cssp_pub_key_auth_v6_uses_sha256_binding_hash() {
        let (mut cssp, inbox, sent) = client();
        feed(&inbox, &build_ts_request(6, &challenge(), &[], &[]));
        let mut fut = Box::pin(cssp.authenticate(&PUB_KEY));
        let _ = poll_once(&mut fut);
        let f2 = ts_request_fields(&sent.borrow()[1]);
        let nonce = octet_string_in(&f2, APP_5).expect("[5] clientNonce");
        assert_eq!(nonce.len(), 32);
        let mut security = NtlmSecurity::new(&SESSION_KEY);
        assert_eq!(
            octet_string_in(&f2, APP_3).unwrap(),
            security.gss_encrypt(&expected_binding_hash(CLIENT_LABEL, &nonce, &PUB_KEY))
        );
    }

    /// Version 5 is the first version with a clientNonce and the binding hash
    /// (MS-CSSP 3.1.5), and the lowest this client runs (version 4 is
    /// refused: `cssp_refuses_a_server_below_version_5`). A server at exactly
    /// the boundary is the one a wrong constant would turn away or downgrade.
    #[test]
    fn cssp_version_5_is_the_first_with_a_client_nonce() {
        let (mut cssp, inbox, sent) = client();
        feed(&inbox, &build_ts_request(5, &challenge(), &[], &[]));
        let mut fut = Box::pin(cssp.authenticate(&PUB_KEY));
        let _ = poll_once(&mut fut);
        let f2 = ts_request_fields(&sent.borrow()[1]);
        let nonce = octet_string_in(&f2, APP_5).expect("[5] clientNonce at v5");
        assert_eq!(nonce.len(), CLIENT_NONCE_LEN);
        let mut security = NtlmSecurity::new(&SESSION_KEY);
        assert_eq!(
            octet_string_in(&f2, APP_3).unwrap(),
            security.gss_encrypt(&expected_binding_hash(CLIENT_LABEL, &nonce, &PUB_KEY))
        );
    }

    /// The whole version 6 exchange: the server answers the binding hash with
    /// the Server-To-Client hash over the same nonce, and only then do the
    /// credentials go out.
    #[test]
    fn cssp_v6_accepts_the_server_to_client_binding_hash() {
        let (mut cssp, inbox, sent) = client();
        feed(&inbox, &build_ts_request(6, &challenge(), &[], &[]));
        feed(
            &inbox,
            &build_ts_request(6, &[], &server_binding_reply(&SESSION_KEY, &PUB_KEY), &[]),
        );
        block_on(cssp.authenticate(&PUB_KEY)).unwrap();
        let sent = sent.borrow();
        assert_eq!(sent.len(), 3);
        // the client sealed the binding hash first, so the RC4 stream and the
        // sequence number have to be advanced past it before the credentials
        let mut security = NtlmSecurity::new(&SESSION_KEY);
        let _ = security.gss_encrypt(&expected_binding_hash(CLIENT_LABEL, &[0x77; 32], &PUB_KEY));
        assert_eq!(
            octet_string_in(&ts_request_fields(&sent[2]), APP_2).unwrap(),
            security.gss_encrypt(&build_ts_credentials("Domain", "User", "Password"))
        );
    }

    /// Under version 6 the pre-CVE-2018-0886 answer -- the public key with the
    /// first byte incremented -- is not the binding hash and is rejected.
    #[test]
    fn cssp_v6_rejects_the_incremented_pub_key() {
        let (mut cssp, inbox, sent) = client();
        feed(&inbox, &build_ts_request(6, &challenge(), &[], &[]));
        feed(
            &inbox,
            &build_ts_request(6, &[], &server_pub_key_auth(&SESSION_KEY, &PUB_KEY), &[]),
        );
        assert!(matches!(
            block_on(cssp.authenticate(&PUB_KEY)),
            Err(RdpError::Auth(_))
        ));
        assert_eq!(sent.borrow().len(), 2);
    }

    /// A server that fails the credential check after the AUTHENTICATE answers
    /// with a non-zero `[4] errorCode` (MS-CSSP 2.2.1), with or without a
    /// pubKeyAuth beside it. The first shape is the one that pins the check on
    /// this second reply: its pubKeyAuth is the correct Server-To-Client hash,
    /// so without the errorCode the client would verify it and send the
    /// password to a server that has already refused the login. The error text
    /// is asserted because "no pubKeyAuth" is an RdpError::Auth too.
    #[test]
    fn cssp_error_code_after_the_authenticate_is_an_auth_error() {
        let hash = expected_binding_hash(SERVER_LABEL, &[0x77; 32], &PUB_KEY);
        let sealed = server_seal(&SESSION_KEY, &hash);
        for pub_key_auth in [&sealed[..], &[][..]] {
            let (mut cssp, inbox, sent) = client();
            feed(&inbox, &build_ts_request(6, &challenge(), &[], &[]));
            feed(
                &inbox,
                &server_ts_request_with_error_code(6, pub_key_auth, 0xC000_006D),
            );
            let result = block_on(cssp.authenticate(&PUB_KEY));
            let Err(RdpError::Auth(message)) = &result else {
                panic!("{result:?}");
            };
            // What the client knows: the server refused, which a wrong
            // password and a message it could not verify both look like
            // (grd sent 0xc000006d for the NLMP-MIC failure), and where the
            // difference is written down.
            assert!(message.contains("refused the login"), "{message}");
            assert!(message.contains("could not verify"), "{message}");
            assert!(message.contains("server's own log"), "{message}");
            // Not which status: wrong password, unknown or locked account is
            // what someone probing the server wants to tell apart.
            assert!(!message.to_lowercase().contains("c000006d"), "{message}");
            assert_eq!(sent.borrow().len(), 2);
        }
    }

    /// CL-2 (inventory 2026-10-17): a server below version 5 would get the
    /// public key sealed with no clientNonce, the CVE-2018-0886 shape, so it
    /// is refused before the AUTHENTICATE goes out; 5 is the floor.
    #[test]
    fn cssp_refuses_a_server_below_version_5() {
        for version in [0u8, 1, 2, 3, 4] {
            let (mut cssp, inbox, sent) = client();
            feed(&inbox, &build_ts_request(version, &challenge(), &[], &[]));
            let result = block_on(cssp.authenticate(&PUB_KEY));
            let Err(RdpError::Protocol(message)) = &result else {
                panic!("v{version}: {result:?}");
            };
            assert!(message.contains("version"), "v{version}: {message}");
            assert_eq!(sent.borrow().len(), 1, "v{version}: only the NEGOTIATE");
        }
        let (mut cssp, inbox, sent) = client();
        feed(&inbox, &build_ts_request(5, &challenge(), &[], &[]));
        let mut fut = Box::pin(cssp.authenticate(&PUB_KEY));
        assert!(poll_once(&mut fut).is_pending(), "v5 goes on");
        assert_eq!(sent.borrow().len(), 2);
    }

    /// A TSRequest with no version at all, and one whose version is not a
    /// readable INTEGER, are protocol errors rather than a silent version 2.
    #[test]
    fn cssp_rejects_a_ts_request_without_a_usable_version() {
        for reply in [
            hex("30 0C A1 0A 30 08 30 06 A0 04 04 02 BE EF"),
            hex("30 09 A0 07 02 05 01 02 03 04 05"),
            hex("30 05 A0 03 04 01 06"),
        ] {
            let (mut cssp, inbox, sent) = client();
            feed(&inbox, &reply);
            assert!(matches!(
                block_on(cssp.authenticate(&PUB_KEY)),
                Err(RdpError::Protocol(_))
            ));
            assert_eq!(sent.borrow().len(), 1);
        }
    }

    /// STATUS_SUCCESS in the field is not a rejection (MS-CSSP 2.2.1).
    #[test]
    fn cssp_error_code_is_a_rejection_only_when_it_is_non_zero() {
        assert!(matches!(
            reject_error_code(
                &hex("30 0D A0 03 02 01 06 A4 06 02 04 C0 00 00 6D"),
                Answering::Authenticate
            ),
            Err(RdpError::Auth(_))
        ));
        for answering in [Answering::Negotiate, Answering::Authenticate] {
            assert!(
                reject_error_code(&hex("30 0A A0 03 02 01 06 A4 03 02 01 00"), answering).is_ok()
            );
            assert!(reject_error_code(&build_ts_request(6, &[1], &[], &[]), answering).is_ok());
        }
    }

    /// CL-32 (inventory 2026-10-17): `authenticate` itself refuses an empty
    /// key, before anything is sent.
    #[test]
    fn authenticate_refuses_an_empty_public_key() {
        let (mut cssp, _inbox, sent) = client();
        assert!(matches!(
            block_on(cssp.authenticate(&[])),
            Err(RdpError::Protocol(m)) if m.contains("public key")
        ));
        assert!(sent.borrow().is_empty());
    }

    /// CL-55 (inventory 2026-10-17): an INTEGER with its high bit set is
    /// negative (X.690 8.3.3), no version at all, where it used to read as
    /// 255 and run at version 6.
    #[test]
    fn a_negative_version_is_refused() {
        for reply in [
            hex("30 05 A0 03 02 01 FF"),
            hex("30 08 A0 06 02 04 80 00 00 06"),
        ] {
            assert!(matches!(
                negotiated_version(&reply),
                Err(RdpError::Protocol(m)) if m.contains("negative")
            ));
        }
        assert_eq!(
            negotiated_version(&hex("30 06 A0 04 02 02 00 FF")).unwrap(),
            6
        );
    }

    /// CL-55 (inventory 2026-10-17): the version is a BER INTEGER whatever
    /// its value, never a truncated or negative octet.
    #[test]
    fn the_version_is_written_as_a_ber_integer() {
        let version = |v| {
            ts_request_fields(&build_ts_request(v, &[], &[], &[]))[0]
                .1
                .clone()
        };
        assert_eq!(version(6), hex("02 01 06"));
        assert_eq!(version(0x80), hex("02 02 00 80"));
        assert_eq!(version(0xFF), hex("02 02 00 FF"));
    }

    #[test]
    fn cssp_read_der_integer_forms() {
        assert_eq!(read_der_integer(&hex("02 01 06"), "version").unwrap(), 6);
        assert_eq!(read_der_integer(&hex("02 01 00"), "version").unwrap(), 0);
        assert_eq!(
            read_der_integer(&hex("02 04 C0 00 00 6D"), "errorCode").unwrap(),
            0xC000_006D
        );
        assert_eq!(
            read_der_integer(&hex("02 05 00 C0 00 00 6D"), "errorCode").unwrap(),
            0xC000_006D
        );
        for bad in ["02 00", "02 05 01 02 03 04 05", "04 01 06", "02 02 01"] {
            assert!(matches!(
                read_der_integer(&hex(bad), "version"),
                Err(RdpError::Protocol(_))
            ));
        }
    }

    #[test]
    fn authenticate_fails_on_a_non_sequence_reply_after_one_send() {
        let (mut cssp, inbox, sent) = client();
        feed(&inbox, &[0x03, 0x00, 0x00, 0x0B, 0, 0, 0, 0, 0, 0, 0]);
        assert!(matches!(
            block_on(cssp.authenticate(&PUB_KEY)),
            Err(RdpError::Protocol(_))
        ));
        assert_eq!(sent.borrow().len(), 1);
    }

    #[test]
    fn authenticate_fails_when_the_reply_carries_no_token() {
        let (mut cssp, inbox, sent) = client();
        feed(&inbox, &build_ts_request(6, &[], &[], &[]));
        assert!(matches!(
            block_on(cssp.authenticate(&PUB_KEY)),
            Err(RdpError::Protocol(_))
        ));
        assert_eq!(sent.borrow().len(), 1);
    }

    #[test]
    fn authenticate_fails_on_a_short_challenge() {
        let (mut cssp, inbox, sent) = client();
        feed(&inbox, &build_ts_request(6, &[0; 40], &[], &[]));
        assert!(matches!(
            block_on(cssp.authenticate(&PUB_KEY)),
            Err(RdpError::Auth(_))
        ));
        assert_eq!(sent.borrow().len(), 1);
    }

    #[test]
    fn authenticate_pends_for_the_challenge_and_for_the_final_reply() {
        let (mut cssp, inbox, sent) = client();
        let mut fut = Box::pin(cssp.authenticate(&PUB_KEY));
        assert!(poll_once(&mut fut).is_pending());
        assert_eq!(sent.borrow().len(), 1);
        feed(&inbox, &build_ts_request(6, &challenge(), &[], &[]));
        assert!(poll_once(&mut fut).is_pending());
        assert_eq!(sent.borrow().len(), 2);
        let reply = server_binding_reply(&SESSION_KEY, &PUB_KEY);
        feed(&inbox, &build_ts_request(6, &[], &reply, &[]));
        assert!(matches!(poll_once(&mut fut), Poll::Ready(Ok(()))));
        assert_eq!(sent.borrow().len(), 3);
    }

    #[test]
    fn into_transport_hands_back_the_same_transport() {
        let (cssp, _, sent) = client();
        let mut transport = cssp.into_transport();
        block_on(transport.send(&[1, 2, 3])).unwrap();
        assert_eq!(sent.borrow()[0], vec![1, 2, 3]);
    }

    #[test]
    fn new_builds_an_ntlm_from_the_credentials() {
        let sent: Sent = Rc::default();
        let transport = Scripted {
            inbox: Rc::default(),
            sent,
        };
        let cssp = Cssp::new(transport, "D", "U", "P");
        assert_eq!(cssp.ntlm.domain, "D");
        assert_eq!(cssp.ntlm.user, "U");
        assert_eq!(cssp.ntlm.password.as_str(), "P");
    }

    // ── proptest round trips

    proptest! {
        /// CL-46 (inventory 2026-10-17): the TSRequest readers other than
        /// the token's take arbitrary bytes, inside a SEQUENCE or not,
        /// without a panic, and slice only what is there.
        #[test]
        fn ts_request_readers_never_panic(data in prop::collection::vec(any::<u8>(), 0..200)) {
            let mut with_seq = vec![0x30, 0x81, u8::try_from(data.len()).unwrap()];
            with_seq.extend_from_slice(&data);
            for input in [&data, &with_seq] {
                if let Ok(pka) = extract_pub_key_auth_from_ts_request(input) {
                    prop_assert!(pka.len() <= input.len());
                }
                for tag in [APP_0, APP_1, APP_2, APP_3, APP_4, APP_5] {
                    if let Ok(Some(field)) = ts_request_field(input, tag) {
                        let (inside, part) = (input.as_ptr_range(), field.as_ptr_range());
                        prop_assert!(inside.start <= part.start && part.end <= inside.end);
                    }
                }
                let _ = negotiated_version(input);
                let _ = reject_error_code(input, Answering::Negotiate);
                let _ = reject_error_code(input, Answering::Authenticate);
                let _ = read_der_integer(input, "version");
            }
        }

        /// CL-46: every field the builder writes reads back, the `[0]`
        /// version and the `[5]` clientNonce included.
        #[test]
        fn ts_request_fields_round_trip(
            version in 5u8..=6,
            token in prop::collection::vec(any::<u8>(), 0..300),
            pka in prop::collection::vec(any::<u8>(), 0..300),
            nonce in prop::collection::vec(any::<u8>(), 0..40),
        ) {
            let req = build_ts_request_with_nonce(version, &token, &pka, &[], &nonce);
            prop_assert_eq!(negotiated_version(&req).unwrap(), u32::from(version));
            if !token.is_empty() {
                prop_assert_eq!(extract_token_from_ts_request(&req).unwrap(), token);
            }
            if pka.is_empty() {
                prop_assert!(extract_pub_key_auth_from_ts_request(&req).is_err());
            } else {
                prop_assert_eq!(extract_pub_key_auth_from_ts_request(&req).unwrap(), pka);
            }
            let fields = ts_request_fields(&req);
            prop_assert_eq!(octet_string_in(&fields, APP_5), Some(nonce).filter(|v| !v.is_empty()));
        }

        /// CL-46: an INTEGER of one to four content octets reads back
        /// unsigned, whatever its top bit; longer ones are refused.
        #[test]
        fn read_der_integer_reads_what_it_is_given(value in any::<u32>(), extra in 0usize..3) {
            let content = value.to_be_bytes();
            let mut der = vec![INTEGER, 4];
            der.extend_from_slice(&content);
            prop_assert_eq!(read_der_integer(&der, "errorCode").unwrap(), value);
            let mut longer = vec![INTEGER, u8::try_from(5 + extra).unwrap(), 1];
            longer.extend(std::iter::repeat_n(0, extra));
            longer.extend_from_slice(&content);
            prop_assert!(read_der_integer(&longer, "errorCode").is_err());
        }
        #[test]
        fn ts_request_token_round_trips(
            token in prop::collection::vec(any::<u8>(), 1..700),
            pka in prop::collection::vec(any::<u8>(), 0..40),
            auth in prop::collection::vec(any::<u8>(), 0..40),
        ) {
            let req = build_ts_request(2, &token, &pka, &auth);
            prop_assert_eq!(extract_token_from_ts_request(&req).unwrap(), token);
            let fields = ts_request_fields(&req);
            prop_assert_eq!(octet_string_in(&fields, APP_3), Some(pka).filter(|v| !v.is_empty()));
            prop_assert_eq!(octet_string_in(&fields, APP_2), Some(auth).filter(|v| !v.is_empty()));
        }

        #[test]
        fn ts_credentials_round_trip(
            domain in "\\PC{0,12}",
            user in "\\PC{0,12}",
            password in "\\PC{0,24}",
        ) {
            let creds = build_ts_credentials(&domain, &user, &password);
            let (d, u, p) = password_creds(&creds);
            prop_assert_eq!(d, to_utf16_le(&domain));
            prop_assert_eq!(u, to_utf16_le(&user));
            prop_assert_eq!(p, to_utf16_le(&password));
        }

        /// The server side of authenticate: the sealed TSCredentials carry
        /// the password the client was given, under the key it exported.
        #[test]
        fn authenticate_seals_the_given_password(
            password in "\\PC{0,16}",
            pub_key in prop::collection::vec(any::<u8>(), 1..300),
        ) {
            let inbox: Inbox = Rc::default();
            let sent: Sent = Rc::default();
            let transport = Scripted { inbox: inbox.clone(), sent: sent.clone() };
            let ntlm = Ntlm::with_rng_and_clock(
                "Domain",
                "User",
                &password,
                Box::new(FixedRng([&CLIENT_CHALLENGE[..], &SESSION_KEY[..], &NONCE[..]].concat())),
                Box::new(|| [0; 8]),
            );
            let mut cssp = Cssp::with_ntlm(transport, ntlm);
            feed(&inbox, &build_ts_request(6, &challenge(), &[], &[]));
            let reply = server_binding_reply(&SESSION_KEY, &pub_key);
            feed(&inbox, &build_ts_request(6, &[], &reply, &[]));
            block_on(cssp.authenticate(&pub_key)).unwrap();
            let sent = sent.borrow();

            // unseal with the client-to-server keys of MS-NLMP 3.4.5.2/3.4.5.3
            use md5::Digest;
            let seal_key: [u8; 16] = md5::Md5::digest(
                [&SESSION_KEY[..], b"session key to client-to-server sealing key magic constant\0"].concat(),
            )
            .into();
            let sign_key = md5::Md5::digest(
                [&SESSION_KEY[..], b"session key to client-to-server signing key magic constant\0"].concat(),
            );
            let mut rc4 = crate::protocol::nla::ntlm::Rc4Cipher::new(&seal_key);
            let mut unseal = |wrapped: &[u8], seq: u32| -> Result<Vec<u8>, TestCaseError> {
                prop_assert_eq!(&wrapped[..4], &[1, 0, 0, 0]);
                prop_assert_eq!(&wrapped[12..16], &seq.to_le_bytes());
                let plain = rc4.process(&wrapped[16..]);
                let checksum = hmac_md5(&sign_key, &[&seq.to_le_bytes()[..], &plain].concat());
                prop_assert_eq!(&wrapped[4..12], &rc4.process(&checksum[..8])[..]);
                Ok(plain)
            };
            let f2 = ts_request_fields(&sent[1]);
            let bound = unseal(&octet_string_in(&f2, APP_3).unwrap(), 0)?;
            prop_assert_eq!(bound, expected_binding_hash(CLIENT_LABEL, &NONCE, &pub_key));
            let f3 = ts_request_fields(&sent[2]);
            let creds = unseal(&octet_string_in(&f3, APP_2).unwrap(), 1)?;
            let (_, _, p) = password_creds(&creds);
            prop_assert_eq!(p, to_utf16_le(&password));
        }
    }
}
