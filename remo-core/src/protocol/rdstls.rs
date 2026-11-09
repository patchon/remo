//! RDSTLS (MS-RDPBCGR 5.4.5.3): user authentication by three PDUs straight
//! after the TLS handshake, in place of CredSSP, for a login that follows a
//! Server Redirection PDU.
//!
//! The sequence (5.4.5.3.1): the server sends the Capabilities PDU
//! (2.2.17.1), the client the Authentication Request with Password
//! Credentials (2.2.17.2) carrying what the redirect handed it, and the
//! server the Authentication Response (2.2.17.4) with a result code. After
//! that the connection goes on to MCS as it would after CredSSP. Every
//! integer is little-endian.
//!
//! The request carries a password, so nothing here prints one: the builder
//! hands its bytes back in a buffer that wipes itself, and no error or log
//! line names a field's contents, only lengths and the result code.

use crate::core::io::read_u16_le;
use crate::core::io::read_u32_le;
use crate::error::RdpError;
use zeroize::Zeroizing;

/// `RDSTLS_VERSION_1`, the one version MS-RDPBCGR 2.2.17 defines and the
/// one this client speaks.
pub(crate) const RDSTLS_VERSION_1: u16 = 0x0001;
/// `RDSTLS_TYPE_CAPABILITIES` (2.2.17.1).
pub(crate) const RDSTLS_TYPE_CAPABILITIES: u16 = 0x0001;
/// `RDSTLS_TYPE_AUTHREQ` (2.2.17.2).
pub(crate) const RDSTLS_TYPE_AUTHREQ: u16 = 0x0002;
/// `RDSTLS_TYPE_AUTHRSP` (2.2.17.4).
pub(crate) const RDSTLS_TYPE_AUTHRSP: u16 = 0x0004;
/// `RDSTLS_DATA_CAPABILITIES` (2.2.17.1).
pub(crate) const RDSTLS_DATA_CAPABILITIES: u16 = 0x0001;
/// `RDSTLS_DATA_PASSWORD_CREDS` (2.2.17.2).
pub(crate) const RDSTLS_DATA_PASSWORD_CREDS: u16 = 0x0001;
/// `RDSTLS_DATA_RESULT_CODE` (2.2.17.4).
pub(crate) const RDSTLS_DATA_RESULT_CODE: u16 = 0x0001;
/// `RDSTLS_RESULT_SUCCESS` (2.2.17.4).
pub(crate) const RDSTLS_RESULT_SUCCESS: u32 = 0x0000_0000;

/// The Capabilities PDU's length: four fields of two bytes (2.2.17.1).
pub(crate) const CAPABILITIES_LEN: usize = 8;
/// The Authentication Response PDU's length: three fields of two bytes and
/// the four-byte ResultCode (2.2.17.4).
pub(crate) const RESPONSE_LEN: usize = 10;

/// The RDSTLS Capabilities PDU (MS-RDPBCGR 2.2.17.1), server to client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Capabilities {
    /// SupportedVersions: a bit for each version the server speaks. The spec
    /// says it MUST be `RDSTLS_VERSION_1`; grd 51.0 sent `0x0003`, version 2
    /// beside it, so any value with version 1's bit is taken.
    pub supported_versions: u16,
}

impl Capabilities {
    /// Read the PDU from exactly [`CAPABILITIES_LEN`] bytes.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] naming the field at fault: a length other than
    /// eight, a Version, PduType or DataType other than the spec's, or
    /// SupportedVersions without version 1.
    pub fn parse(bytes: &[u8]) -> Result<Self, RdpError> {
        let mut pos = header(bytes, CAPABILITIES_LEN, "Capabilities")?;
        expect(
            bytes,
            &mut pos,
            "Capabilities",
            "PduType",
            RDSTLS_TYPE_CAPABILITIES,
        )?;
        expect(
            bytes,
            &mut pos,
            "Capabilities",
            "DataType",
            RDSTLS_DATA_CAPABILITIES,
        )?;
        let supported_versions = read_u16_le(bytes, &mut pos);
        if supported_versions & RDSTLS_VERSION_1 == 0 {
            return Err(RdpError::Protocol(format!(
                "RDSTLS Capabilities PDU: SupportedVersions 0x{supported_versions:04x} lacks version 1"
            )));
        }
        Ok(Capabilities { supported_versions })
    }

    /// The PDU as a server sends it, for the scripted server and the round
    /// trip.
    #[cfg(any(test, feature = "testing"))]
    #[must_use]
    pub fn build(&self) -> [u8; CAPABILITIES_LEN] {
        let mut out = [0u8; CAPABILITIES_LEN];
        for (at, field) in [
            RDSTLS_VERSION_1,
            RDSTLS_TYPE_CAPABILITIES,
            RDSTLS_DATA_CAPABILITIES,
            self.supported_versions,
        ]
        .into_iter()
        .enumerate()
        {
            out[at * 2..at * 2 + 2].copy_from_slice(&field.to_le_bytes());
        }
        out
    }
}

/// The RDSTLS Authentication Response PDU (MS-RDPBCGR 2.2.17.4), server to
/// client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AuthResponse {
    /// ResultCode: [`RDSTLS_RESULT_SUCCESS`], or why the server refused.
    pub result_code: u32,
}

impl AuthResponse {
    /// Read the PDU from exactly [`RESPONSE_LEN`] bytes.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] naming the field at fault: a length other than
    /// ten, or a Version, PduType or DataType other than the spec's. A
    /// refusal is a PDU that parses; [`AuthResponse::accepted`] says so.
    pub fn parse(bytes: &[u8]) -> Result<Self, RdpError> {
        let mut pos = header(bytes, RESPONSE_LEN, "Authentication Response")?;
        expect(
            bytes,
            &mut pos,
            "Authentication Response",
            "PduType",
            RDSTLS_TYPE_AUTHRSP,
        )?;
        expect(
            bytes,
            &mut pos,
            "Authentication Response",
            "DataType",
            RDSTLS_DATA_RESULT_CODE,
        )?;
        Ok(AuthResponse {
            result_code: read_u32_le(bytes, &mut pos),
        })
    }

    /// The PDU as a server sends it, for the scripted server and the round
    /// trip.
    #[cfg(any(test, feature = "testing"))]
    #[must_use]
    pub fn build(&self) -> [u8; RESPONSE_LEN] {
        let mut out = [0u8; RESPONSE_LEN];
        out[0..2].copy_from_slice(&RDSTLS_VERSION_1.to_le_bytes());
        out[2..4].copy_from_slice(&RDSTLS_TYPE_AUTHRSP.to_le_bytes());
        out[4..6].copy_from_slice(&RDSTLS_DATA_RESULT_CODE.to_le_bytes());
        out[6..10].copy_from_slice(&self.result_code.to_le_bytes());
        out
    }

    /// `Ok` for `RDSTLS_RESULT_SUCCESS`; any other code is the server's no.
    ///
    /// # Errors
    ///
    /// [`RdpError::Auth`] naming the code by the spec's name and its value,
    /// as MS-RDPBCGR 5.4.5.3.1 has the client drop the connection.
    pub fn accepted(&self) -> Result<(), RdpError> {
        match self.result_code {
            RDSTLS_RESULT_SUCCESS => Ok(()),
            code => Err(RdpError::Auth(format!(
                "the server refused the RDSTLS sign-in: {} (0x{code:08x})",
                result_code_name(code)
            ))),
        }
    }
}

/// A ResultCode by its name in MS-RDPBCGR 2.2.17.4, or what it is when the
/// spec names it not.
#[must_use]
pub(crate) fn result_code_name(code: u32) -> &'static str {
    match code {
        0x0000_0000 => "RDSTLS_RESULT_SUCCESS",
        0x0000_0005 => "RDSTLS_RESULT_ACCESS_DENIED",
        0x0000_052e => "RDSTLS_RESULT_LOGON_FAILURE",
        0x0000_0530 => "RDSTLS_RESULT_INVALID_LOGON_HOURS",
        0x0000_0532 => "RDSTLS_RESULT_PASSWORD_EXPIRED",
        0x0000_0533 => "RDSTLS_RESULT_ACCOUNT_DISABLED",
        0x0000_0773 => "RDSTLS_RESULT_PASSWORD_MUST_CHANGE",
        0x0000_0775 => "RDSTLS_RESULT_ACCOUNT_LOCKED_OUT",
        _ => "a result code the spec does not name",
    }
}

/// The RDSTLS Authentication Request PDU with Password Credentials
/// (MS-RDPBCGR 2.2.17.2), client to server, in a buffer that wipes itself
/// when dropped, since it holds the password.
///
/// `guid` and `password` are the Server Redirection PDU's RedirectionGuid
/// and Password fields (2.2.13.1) as they arrived, byte for byte: 2.2.17.2
/// calls the password "an encrypted password blob" acquired from that PDU,
/// so it goes back as it came and is never re-encoded from its text.
/// `user` and `domain` go as UTF-16LE with a terminating NUL, an empty
/// domain as the NUL alone.
///
/// # Errors
///
/// [`RdpError::Protocol`] naming the field whose length does not fit the
/// two-byte length before it, and nothing of its contents.
pub fn build_authentication_request(
    guid: &[u8],
    user: &str,
    domain: &str,
    password: &[u8],
) -> Result<Zeroizing<Vec<u8>>, RdpError> {
    let user = utf16z(user);
    let domain = utf16z(domain);
    let mut out = Zeroizing::new(Vec::with_capacity(
        6 + 8 + guid.len() + user.len() + domain.len() + password.len(),
    ));
    for field in [
        RDSTLS_VERSION_1,
        RDSTLS_TYPE_AUTHREQ,
        RDSTLS_DATA_PASSWORD_CREDS,
    ] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    for (name, bytes) in [
        ("RedirectionGuid", guid),
        ("UserName", user.as_slice()),
        ("Domain", domain.as_slice()),
        ("Password", password),
    ] {
        let len = u16::try_from(bytes.len()).map_err(|_| {
            RdpError::Protocol(format!(
                "RDSTLS Authentication Request: {name} of {} bytes does not fit its 16-bit length",
                bytes.len()
            ))
        })?;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(bytes);
    }
    Ok(out)
}

/// `s` as UTF-16LE with its terminating NUL, in a buffer that wipes itself:
/// the user name is half of grd's one-time credential.
fn utf16z(s: &str) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(
        s.encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect(),
    )
}

/// Check that `bytes` is `len` long and opens with `RDSTLS_VERSION_1`, and
/// answer the position after the Version field.
fn header(bytes: &[u8], len: usize, pdu: &str) -> Result<usize, RdpError> {
    if bytes.len() != len {
        return Err(RdpError::Protocol(format!(
            "RDSTLS {pdu} PDU of {} bytes, not {len}",
            bytes.len()
        )));
    }
    let mut pos = 0;
    expect(bytes, &mut pos, pdu, "Version", RDSTLS_VERSION_1)?;
    Ok(pos)
}

/// Read the two-byte field `field` at `pos` and check it says `want`.
fn expect(
    bytes: &[u8],
    pos: &mut usize,
    pdu: &str,
    field: &str,
    want: u16,
) -> Result<(), RdpError> {
    let got = read_u16_le(bytes, pos);
    if got != want {
        return Err(RdpError::Protocol(format!(
            "RDSTLS {pdu} PDU: {field} 0x{got:04x}, not 0x{want:04x}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// What grd 51.0 sent on each RDSTLS hop of the spike of 2026-10-21
    /// (docs/design/2026-10-21-rejoin-after-a-drop.md).
    const GRD_CAPABILITIES: [u8; 8] = [0x01, 0x00, 0x01, 0x00, 0x01, 0x00, 0x03, 0x00];

    /// A request read back the way a server reads it (2.2.17.2): the fixed
    /// header, then four length-prefixed fields. The client never parses
    /// one, so this lives with the tests that hold the builder to it.
    fn decode_request(bytes: &[u8]) -> Option<([u16; 3], Vec<Vec<u8>>)> {
        let mut pos = 0;
        let fixed = [
            read_u16_le(bytes, &mut pos),
            read_u16_le(bytes, &mut pos),
            read_u16_le(bytes, &mut pos),
        ];
        let mut fields = Vec::new();
        for _ in 0..4 {
            let len = usize::from(read_u16_le(bytes, &mut pos));
            fields.push(bytes.get(pos..pos + len)?.to_vec());
            pos += len;
        }
        (pos == bytes.len()).then_some((fixed, fields))
    }

    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn grds_capabilities_parse_and_offer_version_1() {
        let caps = Capabilities::parse(&GRD_CAPABILITIES).unwrap();
        assert_eq!(caps.supported_versions, 0x0003);
        assert_eq!(caps.build(), GRD_CAPABILITIES);
    }

    #[test]
    fn capabilities_without_version_1_or_of_another_shape_are_refused() {
        let cases: [(&[u8], &str); 6] = [
            (
                &[1, 0, 1, 0, 1, 0, 2, 0],
                "RDSTLS Capabilities PDU: SupportedVersions 0x0002 lacks version 1",
            ),
            (
                &[2, 0, 1, 0, 1, 0, 1, 0],
                "RDSTLS Capabilities PDU: Version 0x0002, not 0x0001",
            ),
            (
                &[1, 0, 4, 0, 1, 0, 1, 0],
                "RDSTLS Capabilities PDU: PduType 0x0004, not 0x0001",
            ),
            (
                &[1, 0, 1, 0, 2, 0, 1, 0],
                "RDSTLS Capabilities PDU: DataType 0x0002, not 0x0001",
            ),
            (
                &[1, 0, 1, 0, 1, 0, 1],
                "RDSTLS Capabilities PDU of 7 bytes, not 8",
            ),
            (&[], "RDSTLS Capabilities PDU of 0 bytes, not 8"),
        ];
        for (bytes, message) in cases {
            assert!(
                matches!(Capabilities::parse(bytes), Err(RdpError::Protocol(m)) if m == message),
                "{bytes:02x?}"
            );
        }
    }

    #[test]
    fn a_success_response_is_accepted() {
        let bytes = [1, 0, 4, 0, 1, 0, 0, 0, 0, 0];
        let response = AuthResponse::parse(&bytes).unwrap();
        assert_eq!(response, AuthResponse { result_code: 0 });
        assert!(response.accepted().is_ok());
        assert_eq!(response.build(), bytes);
    }

    #[test]
    fn a_refusal_names_the_code_by_the_specs_name() {
        let response = AuthResponse::parse(&[1, 0, 4, 0, 1, 0, 0x2e, 0x05, 0, 0]).unwrap();
        assert!(matches!(
            response.accepted(),
            Err(RdpError::Auth(m)) if m == "the server refused the RDSTLS sign-in: \
                RDSTLS_RESULT_LOGON_FAILURE (0x0000052e)"
        ));
        let unnamed = AuthResponse {
            result_code: 0x1234,
        }
        .accepted();
        assert!(matches!(
            unnamed,
            Err(RdpError::Auth(m)) if m.ends_with("a result code the spec does not name (0x00001234)")
        ));
    }

    #[test]
    fn every_result_code_of_the_spec_has_its_name() {
        for (code, name) in [
            (0x0, "RDSTLS_RESULT_SUCCESS"),
            (0x5, "RDSTLS_RESULT_ACCESS_DENIED"),
            (0x52e, "RDSTLS_RESULT_LOGON_FAILURE"),
            (0x530, "RDSTLS_RESULT_INVALID_LOGON_HOURS"),
            (0x532, "RDSTLS_RESULT_PASSWORD_EXPIRED"),
            (0x533, "RDSTLS_RESULT_ACCOUNT_DISABLED"),
            (0x773, "RDSTLS_RESULT_PASSWORD_MUST_CHANGE"),
            (0x775, "RDSTLS_RESULT_ACCOUNT_LOCKED_OUT"),
        ] {
            assert_eq!(result_code_name(code), name);
        }
    }

    #[test]
    fn a_response_of_another_shape_is_refused() {
        for bytes in [
            &[1u8, 0, 1, 0, 1, 0, 0, 0, 0, 0][..],
            &[1, 0, 4, 0, 2, 0, 0, 0, 0, 0],
            &[2, 0, 4, 0, 1, 0, 0, 0, 0, 0],
            &[1, 0, 4, 0, 1, 0, 0, 0, 0],
            &[1, 0, 4, 0, 1, 0, 0, 0, 0, 0, 0],
        ] {
            assert!(
                matches!(AuthResponse::parse(bytes), Err(RdpError::Protocol(_))),
                "{bytes:02x?}"
            );
        }
    }

    /// The request's bytes, laid out by hand from 2.2.17.2: the password and
    /// GUID exactly as given, the user and domain as UTF-16LE with a NUL, an
    /// empty domain as the NUL alone.
    #[test]
    fn the_request_carries_the_redirects_bytes_as_they_came() {
        let guid = utf16("{AAAA}\0");
        let password = [0xde, 0xad, 0xbe, 0xef, 0x00, 0x00];
        let built = build_authentication_request(&guid, "otu", "", &password).unwrap();
        let mut expected = vec![0x01, 0x00, 0x02, 0x00, 0x01, 0x00];
        expected.extend_from_slice(&(guid.len() as u16).to_le_bytes());
        expected.extend_from_slice(&guid);
        expected.extend_from_slice(&[8, 0, b'o', 0, b't', 0, b'u', 0, 0, 0]);
        expected.extend_from_slice(&[2, 0, 0, 0]);
        expected.extend_from_slice(&[6, 0]);
        expected.extend_from_slice(&password);
        assert_eq!(built.as_slice(), expected.as_slice());
    }

    #[test]
    fn a_field_past_16_bits_is_refused_by_name_alone() {
        let big = vec![0x41u8; 65_536];
        assert!(matches!(
            build_authentication_request(&big, "u", "", b"p"),
            Err(RdpError::Protocol(m)) if m == "RDSTLS Authentication Request: \
                RedirectionGuid of 65536 bytes does not fit its 16-bit length"
        ));
        let err = build_authentication_request(b"g", "u", "", &big).unwrap_err();
        assert!(matches!(&err, RdpError::Protocol(m) if m.contains("Password of 65536 bytes")));
        assert!(!err.to_string().contains("AAAA"));
        // 32,767 characters and the NUL are 65,536 bytes.
        let long_user = "u".repeat(32_767);
        assert!(matches!(
            build_authentication_request(b"g", &long_user, "", b"p"),
            Err(RdpError::Protocol(m)) if m.contains("UserName of 65536 bytes")
        ));
        assert!(build_authentication_request(b"g", &"u".repeat(32_766), "", b"p").is_ok());
        assert!(build_authentication_request(&big[1..], "u", "", b"p").is_ok());
    }

    proptest! {
        #[test]
        fn capabilities_never_panic_and_round_trip(bytes in proptest::collection::vec(any::<u8>(), 0..16)) {
            if let Ok(caps) = Capabilities::parse(&bytes) {
                prop_assert_eq!(&caps.build()[..], &bytes[..]);
            }
        }

        #[test]
        fn responses_never_panic_and_round_trip(bytes in proptest::collection::vec(any::<u8>(), 0..16)) {
            if let Ok(response) = AuthResponse::parse(&bytes) {
                prop_assert_eq!(&response.build()[..], &bytes[..]);
                prop_assert_eq!(response.accepted().is_ok(), response.result_code == 0);
            }
        }

        #[test]
        fn built_capabilities_and_responses_parse_back(versions in any::<u16>(), code in any::<u32>()) {
            let caps = Capabilities { supported_versions: versions | RDSTLS_VERSION_1 };
            prop_assert_eq!(Capabilities::parse(&caps.build()).unwrap(), caps);
            let response = AuthResponse { result_code: code };
            prop_assert_eq!(AuthResponse::parse(&response.build()).unwrap(), response);
        }

        /// Whatever the redirect handed over, the request reads back as a
        /// server reads it: the fixed header, the GUID and password as they
        /// were, the user and domain as UTF-16LE with their NUL.
        #[test]
        fn requests_read_back_field_for_field(
            guid in proptest::collection::vec(any::<u8>(), 0..80),
            user in "\\PC{0,20}",
            domain in "\\PC{0,20}",
            password in proptest::collection::vec(any::<u8>(), 0..80),
        ) {
            let built = build_authentication_request(&guid, &user, &domain, &password).unwrap();
            let (fixed, fields) = decode_request(&built).expect("the request reads back");
            prop_assert_eq!(fixed, [RDSTLS_VERSION_1, RDSTLS_TYPE_AUTHREQ, RDSTLS_DATA_PASSWORD_CREDS]);
            let mut user16 = utf16(&user);
            user16.extend_from_slice(&[0, 0]);
            let mut domain16 = utf16(&domain);
            domain16.extend_from_slice(&[0, 0]);
            prop_assert_eq!(fields, vec![guid, user16, domain16, password]);
        }
    }
}
