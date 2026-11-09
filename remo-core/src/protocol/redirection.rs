//! Server Redirection PDU (MS-RDPBCGR 2.2.13.1).
//!
//! The Enhanced Security variant (2.2.13.3.1) arrives on the IO channel as a
//! ShareControlHeader with pduType PDUTYPE_SERVER_REDIR_PKT, then pad2Octets,
//! then the RDP_SERVER_REDIRECTION_PACKET: Flags (0x0400), Length, SessionID,
//! RedirFlags and, for every set LB_* flag, a u32 length plus that many bytes in
//! the order TargetNetAddress, LoadBalanceInfo, UserName, Domain, Password,
//! TargetFQDN, TargetNetBiosName, TsvUrl, RedirectionGuid, TargetCertificate,
//! TargetNetAddresses, followed by an optional pad.
//!
//! gnome-remote-desktop uses this PDU to hand a client from its system daemon
//! to the per-user session daemon: the client reconnects to the same host with
//! the LoadBalanceInfo bytes as the X.224 routing token and signs in with the
//! one-time username/password from the PDU over RDSTLS, or with the person's
//! own over CredSSP ([`REDIRECT_CREDENTIALS`]). It sets LB_PASSWORD_IS_PK_ENCRYPTED
//! for every non-mobile client while still sending the plaintext UTF-16
//! password, so the flag is kept in `flags` but otherwise ignored. The
//! password is read as text, for a login over CredSSP, and kept as the bytes
//! it arrived as, which an RDSTLS sign-in hands back unchanged
//! (`protocol::rdstls`).
//!
//! The password and the user must never be logged, the user since it is the
//! other half of grd's one-time credential; `ServerRedirection`'s `Debug`
//! prints each as a character count and the opaque blobs as byte counts.

use crate::core::io::{read_u16_le, read_u32_le};
use crate::error::RdpError;
use std::fmt;
use zeroize::Zeroize;

/// Flags field of the RDP_SERVER_REDIRECTION_PACKET.
pub const SEC_REDIRECTION_PKT: u16 = 0x0400;

// The RedirFlags bits of RDP_SERVER_REDIRECTION_PACKET. Most of them say that
// the field of the same name is present, and the fields follow in the fixed
// order the module docs list -- not in flag order, and with no field for a
// flag that is clear. 0x0400 is not assigned.

/// TargetNetAddress is present: an IP address, or a name, as text.
pub(crate) const LB_TARGET_NET_ADDRESS: u32 = 0x0000_0001;
/// LoadBalanceInfo is present. Its bytes become the X.224 routing token of
/// the reconnect, which is what routes it, so a PDU carrying this needs no
/// target address at all.
pub const LB_LOAD_BALANCE_INFO: u32 = 0x0000_0002;
/// UserName is present: the account the reconnect must log in as, overriding
/// the one the first login used.
pub const LB_USERNAME: u32 = 0x0000_0004;
/// Domain is present.
pub(crate) const LB_DOMAIN: u32 = 0x0000_0008;
/// Password is present. Usually a one-time secret for this reconnect only,
/// and it must never be logged.
pub const LB_PASSWORD: u32 = 0x0000_0010;
/// The client is asked not to cache the username it was given.
pub const LB_DONTSTOREUSERNAME: u32 = 0x0000_0020;
/// The reconnect is expected to use smart-card logon. Not implemented here.
pub const LB_SMARTCARD_LOGON: u32 = 0x0000_0040;
/// No reconnect at all: the PDU only carries information, such as the session
/// id. See [`ServerRedirection::is_informational`].
pub const LB_NOREDIRECT: u32 = 0x0000_0080;
/// TargetFQDN is present. Preferred over the other target fields when
/// choosing where to reconnect.
pub const LB_TARGET_FQDN: u32 = 0x0000_0100;
/// TargetNetBiosName is present.
pub(crate) const LB_TARGET_NETBIOS_NAME: u32 = 0x0000_0200;
/// TargetNetAddresses is present: a counted list of addresses to try in
/// order, for a target reachable on more than one.
pub(crate) const LB_TARGET_NET_ADDRESSES: u32 = 0x0000_0800;
/// TsvUrl is present, an opaque blob the client echoes back to the gateway.
pub(crate) const LB_CLIENT_TSV_URL: u32 = 0x0000_1000;
/// The server understands the TsvUrl field. Carries no field of its own.
pub const LB_SERVER_TSV_CAPABLE: u32 = 0x0000_2000;
/// The Password field is said to be public-key encrypted, for RDSTLS.
/// gnome-remote-desktop sets this for every non-mobile client while still
/// sending the password as plain UTF-16, so this crate keeps the flag in
/// [`ServerRedirection::flags`] and ignores it.
pub const LB_PASSWORD_IS_PK_ENCRYPTED: u32 = 0x0000_4000;
/// RedirectionGuid is present, identifying this redirection to the target.
pub(crate) const LB_REDIRECTION_GUID: u32 = 0x0000_8000;
/// TargetCertificate is present: the certificate the target will show, so the
/// client can pin it across the reconnect.
pub(crate) const LB_TARGET_CERTIFICATE: u32 = 0x0001_0000;

/// Which credentials a redirected reconnect authenticates with.
///
/// gnome-remote-desktop decides from the FIRST connection's General Capability
/// Set (osMajorType/osMinorType) whether the client is mstsc. For an mstsc-looking
/// client it overwrites the user daemon's one-time credentials with the system
/// ones and expects the original username/password on the reconnect; for any
/// other client the reconnect must use the one-time credentials carried by the
/// Server Redirection PDU. The two halves must stay consistent, so both the
/// advertised OS type and `LoginOptions::follow` derive from the one constant
/// [`REDIRECT_CREDENTIALS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RedirectCredentials {
    /// Advertise a Unix client (OSMAJORTYPE_UNIX / OSMINORTYPE_NATIVE_XSERVER,
    /// what FreeRDP sends) and log in again with the one-time username and
    /// password from the PDU.
    OneTime,
    /// Advertise a Windows NT client (OSMAJORTYPE_WINDOWS / OSMINORTYPE_WINDOWS_NT,
    /// what mstsc sends) and keep the credentials of the first login.
    Original,
}

impl RedirectCredentials {
    /// (osMajorType, osMinorType) for the General Capability Set (MS-RDPBCGR 2.2.7.1.1).
    pub const fn os_type(self) -> (u16, u16) {
        match self {
            RedirectCredentials::OneTime => (4, 7),
            RedirectCredentials::Original => (1, 3),
        }
    }

    /// Whether a redirected login replaces the username and password with
    /// the ones carried by the Server Redirection PDU.
    pub const fn uses_one_time_credentials(self) -> bool {
        matches!(self, RedirectCredentials::OneTime)
    }
}

/// The one toggle that couples the advertised OS type to the credentials used
/// after a Server Redirection.
///
/// `Original`, a Windows NT client (decided 2026-10-21, D1 and D2 of
/// docs/design/2026-10-21-rejoin-after-a-drop.md). grd reads the OS type
/// once, from the first connection, and lets a reconnect it routes by its
/// token sign in with the person's own credential only for a Windows NT
/// client that did not ask for RDSTLS: that is what lets a session lost to a
/// drop be rejoined without the greeter (`LoginOptions::rejoin`). The cost
/// is that grd's greeter asks a Windows NT client signing in with the system
/// credential to "Continue With Insecure Connection?", which a redirected
/// login avoids by signing in with RDSTLS and the one-time credential the
/// redirect carried (`LoginOptions::rdstls`). A redirected login the server
/// takes over CredSSP instead keeps the person's credential, as this mode
/// says.
pub const REDIRECT_CREDENTIALS: RedirectCredentials = RedirectCredentials::Original;

/// Parsed RDP_SERVER_REDIRECTION_PACKET (MS-RDPBCGR 2.2.13.1).
///
/// Every optional field is `Some` exactly when its LB_* flag is set. Unicode
/// fields are decoded up to their NUL terminator; LoadBalanceInfo, TsvUrl,
/// RedirectionGuid and TargetCertificate are kept as the raw bytes.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ServerRedirection {
    /// SessionID: the session to rejoin on the target. Echoed back in Client
    /// Cluster Data on the reconnect, which is how the target knows this is a
    /// handover and not a fresh login.
    pub session_id: u32,
    /// The raw RedirFlags word. Kept whole so a caller can test an `LB_*` bit
    /// this crate does not act on, such as
    /// [`LB_PASSWORD_IS_PK_ENCRYPTED`].
    pub flags: u32,
    /// TargetNetAddress: an address, as text, for the reconnect.
    pub target_net_address: Option<String>,
    /// LoadBalanceInfo, verbatim. Sent as the X.224 routing token of the
    /// reconnect, byte for byte — gnome-remote-desktop matches on the exact
    /// `Cookie: msts=<token>` bytes, so nothing may be re-encoded. It is
    /// also what a rejoin after a drop routes by (`LoginOptions::rejoin`),
    /// so never log it: the `Debug` impl prints only its length.
    pub load_balance_info: Option<Vec<u8>>,
    /// UserName for the reconnect. Never log it: after gnome-remote-desktop's
    /// handover it is a name generated for that one login, half of a
    /// one-time credential, and the `Debug` impl prints only its length.
    pub username: Option<String>,
    /// Domain for the reconnect. Applied whenever present, whichever
    /// credential mode is in force.
    pub domain: Option<String>,
    /// Password for the reconnect, in the clear. Never log it: the `Debug`
    /// impl deliberately prints only its length.
    ///
    /// Read as NUL-terminated UTF-16, which is what gnome-remote-desktop
    /// sends. MS-RDPBCGR 2.2.13.1 also lets the field be an opaque cookie
    /// (or a blob encrypted to the client) to hand back unchanged: such a
    /// value that is not valid UTF-16 fails [`parse`](Self::parse), and one
    /// with an embedded NUL is cut there, so a Connection Broker's cookie is
    /// not supported (CL-27).
    pub password: Option<String>,
    /// The Password field's bytes exactly as they arrived, terminator and
    /// all: what an RDSTLS sign-in hands back (MS-RDPBCGR 2.2.17.2 calls it
    /// "an encrypted password blob" acquired from this PDU), never
    /// re-encoded from [`password`](Self::password). `Some` exactly when
    /// `password` is. Never log it: the `Debug` impl prints only its length.
    pub password_blob: Option<Vec<u8>>,
    /// TargetFQDN, the first choice of [`target_host`](Self::target_host).
    pub target_fqdn: Option<String>,
    /// TargetNetBiosName, the last of the single-address choices.
    pub target_netbios_name: Option<String>,
    /// TsvUrl, opaque to this crate.
    pub tsv_url: Option<Vec<u8>>,
    /// RedirectionGuid, opaque to this crate.
    pub redirection_guid: Option<Vec<u8>>,
    /// TargetCertificate as sent: a base64-encoded
    /// TARGET_CERTIFICATE_CONTAINER (MS-RDPBCGR 2.2.13.1, 2.2.13.1.2), not
    /// DER. A client that wants to pin the target's certificate across the
    /// reconnect would decode it; this crate only carries it.
    pub target_certificate: Option<Vec<u8>>,
    /// TargetNetAddresses, in the order the server listed them. Empty rather
    /// than absent when the flag is clear.
    pub target_net_addresses: Vec<String>,
}

/// SEC-022 (docs/audit/2026-10-30-full-review/): the PDU carries grd's
/// one-time credential, the generated user name and its password as text
/// and as the bytes RDSTLS hands back, and the routing token a rejoin
/// routes by. `RdstlsCredentials` wipes its copy on drop, as
/// `Credentials` does; the box they were copied from was freed with them
/// readable. Every field is named, so one added later is wiped or does not
/// compile.
impl Zeroize for ServerRedirection {
    fn zeroize(&mut self) {
        let Self {
            session_id,
            flags,
            target_net_address,
            load_balance_info,
            username,
            domain,
            password,
            password_blob,
            target_fqdn,
            target_netbios_name,
            tsv_url,
            redirection_guid,
            target_certificate,
            target_net_addresses,
        } = self;
        session_id.zeroize();
        flags.zeroize();
        target_net_address.zeroize();
        load_balance_info.zeroize();
        username.zeroize();
        domain.zeroize();
        password.zeroize();
        password_blob.zeroize();
        target_fqdn.zeroize();
        target_netbios_name.zeroize();
        tsv_url.zeroize();
        redirection_guid.zeroize();
        target_certificate.zeroize();
        target_net_addresses.zeroize();
    }
}

impl Drop for ServerRedirection {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl zeroize::ZeroizeOnDrop for ServerRedirection {}

impl ServerRedirection {
    /// Parse the bytes that follow the 6-byte ShareControlHeader: pad2Octets,
    /// then the RDP_SERVER_REDIRECTION_PACKET.
    ///
    /// Fields are bounded by the slice, not by the packet's Length field; bytes
    /// after the last flagged field (the optional pad) are ignored.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] if the body is shorter than the fixed header, if
    /// the Flags field is not [`SEC_REDIRECTION_PKT`], if Length is below the
    /// twelve bytes it must count, if a flagged field's length runs past the
    /// end of the body, or if a Unicode field is not valid UTF-16. Nothing
    /// here allocates on a length it has not first checked against the slice.
    pub fn parse(body: &[u8]) -> Result<Self, RdpError> {
        if body.len() < 14 {
            return Err(RdpError::Protocol(
                "server redirection packet too short".into(),
            ));
        }
        let mut pos = 2; // pad2Octets
        let flags = read_u16_le(body, &mut pos);
        if flags != SEC_REDIRECTION_PKT {
            return Err(RdpError::Protocol(format!(
                "server redirection packet flags 0x{flags:04x}"
            )));
        }
        let length = read_u16_le(body, &mut pos);
        if length < 12 {
            return Err(RdpError::Protocol(
                "server redirection packet length too small".into(),
            ));
        }
        let session_id = read_u32_le(body, &mut pos);
        let redir_flags = read_u32_le(body, &mut pos);

        // Field by field, not `..default()`: a `Drop` type cannot be moved
        // out of, and the struct update syntax moves the rest (SEC-022).
        let mut r = ServerRedirection::default();
        r.session_id = session_id;
        r.flags = redir_flags;
        let present = |flag: u32| redir_flags & flag != 0;

        if present(LB_TARGET_NET_ADDRESS) {
            r.target_net_address = Some(decode_utf16z(take_field(body, &mut pos)?)?);
        }
        if present(LB_LOAD_BALANCE_INFO) {
            r.load_balance_info = Some(take_field(body, &mut pos)?.to_vec());
        }
        if present(LB_USERNAME) {
            r.username = Some(decode_utf16z(take_field(body, &mut pos)?)?);
        }
        if present(LB_DOMAIN) {
            r.domain = Some(decode_utf16z(take_field(body, &mut pos)?)?);
        }
        if present(LB_PASSWORD) {
            let field = take_field(body, &mut pos)?;
            r.password = Some(decode_utf16z(field)?);
            r.password_blob = Some(field.to_vec());
        }
        if present(LB_TARGET_FQDN) {
            r.target_fqdn = Some(decode_utf16z(take_field(body, &mut pos)?)?);
        }
        if present(LB_TARGET_NETBIOS_NAME) {
            r.target_netbios_name = Some(decode_utf16z(take_field(body, &mut pos)?)?);
        }
        if present(LB_CLIENT_TSV_URL) {
            r.tsv_url = Some(take_field(body, &mut pos)?.to_vec());
        }
        if present(LB_REDIRECTION_GUID) {
            r.redirection_guid = Some(take_field(body, &mut pos)?.to_vec());
        }
        if present(LB_TARGET_CERTIFICATE) {
            r.target_certificate = Some(take_field(body, &mut pos)?.to_vec());
        }
        if present(LB_TARGET_NET_ADDRESSES) {
            // Target Net Addresses (2.2.13.1.1): count, then count length-prefixed strings.
            let inner = take_field(body, &mut pos)?;
            if inner.len() < 4 {
                return Err(RdpError::Protocol(
                    "server redirection field truncated".into(),
                ));
            }
            let mut ipos = 0;
            let count = read_u32_le(inner, &mut ipos);
            for _ in 0..count {
                r.target_net_addresses
                    .push(decode_utf16z(take_field(inner, &mut ipos)?)?);
            }
        }
        Ok(r)
    }

    /// The host a reconnect should go to, or `None` when the routing token
    /// (LoadBalanceInfo) routes the reconnect and the same host must be used.
    pub fn target_host(&self) -> Option<&str> {
        if self.load_balance_info.is_some() {
            return None;
        }
        self.target_fqdn
            .as_deref()
            .or(self.target_net_address.as_deref())
            .or(self.target_netbios_name.as_deref())
            .or(self.target_net_addresses.first().map(String::as_str))
    }

    /// LB_NOREDIRECT: the PDU is informational and no reconnect is required.
    pub fn is_informational(&self) -> bool {
        self.flags & LB_NOREDIRECT != 0
    }
}

/// One optional field: u32 LE length followed by that many bytes.
fn take_field<'a>(data: &'a [u8], pos: &mut usize) -> Result<&'a [u8], RdpError> {
    let truncated = || RdpError::Protocol("server redirection field truncated".into());
    if *pos + 4 > data.len() {
        return Err(truncated());
    }
    let len = read_u32_le(data, pos) as usize;
    let end = pos.checked_add(len).ok_or_else(truncated)?;
    if end > data.len() {
        return Err(truncated());
    }
    let bytes = &data[*pos..end];
    *pos = end;
    Ok(bytes)
}

/// Decode a UTF-16LE string field up to its first NUL (the terminator is
/// optional: some writers omit it).
fn decode_utf16z(bytes: &[u8]) -> Result<String, RdpError> {
    let (units, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return Err(RdpError::Protocol(
            "odd-length UTF-16 field in server redirection".into(),
        ));
    }
    let units: Vec<u16> = units
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16(&units)
        .map_err(|_| RdpError::Protocol("invalid UTF-16 in server redirection".into()))
}

impl fmt::Debug for ServerRedirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn chars(s: Option<&str>) -> Redacted {
            Redacted(s.map(|s| (s.chars().count(), "chars")))
        }
        fn bytes(b: Option<&[u8]>) -> Redacted {
            Redacted(b.map(|b| (b.len(), "bytes")))
        }
        f.debug_struct("ServerRedirection")
            .field("session_id", &self.session_id)
            .field("flags", &format_args!("0x{:08x}", self.flags))
            .field("target_net_address", &self.target_net_address)
            .field(
                "load_balance_info",
                &bytes(self.load_balance_info.as_deref()),
            )
            .field("username", &chars(self.username.as_deref()))
            .field("domain", &self.domain)
            .field("password", &chars(self.password.as_deref()))
            .field("password_blob", &bytes(self.password_blob.as_deref()))
            .field("target_fqdn", &self.target_fqdn)
            .field("target_netbios_name", &self.target_netbios_name)
            .field("tsv_url", &bytes(self.tsv_url.as_deref()))
            .field("redirection_guid", &bytes(self.redirection_guid.as_deref()))
            .field(
                "target_certificate",
                &bytes(self.target_certificate.as_deref()),
            )
            .field("target_net_addresses", &self.target_net_addresses)
            .finish()
    }
}

/// Prints as `Some(<N chars>)` / `Some(<N bytes>)` or `None`.
struct Redacted(Option<(usize, &'static str)>);

impl fmt::Debug for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some((n, unit)) => write!(f, "Some(<{n} {unit}>)"),
            None => write!(f, "None"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// u32 LE length + bytes, the shape of every optional field.
    fn field(bytes: &[u8]) -> Vec<u8> {
        let mut out = (bytes.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(bytes);
        out
    }

    /// UTF-16LE with a NUL terminator.
    fn utf16z(s: &str) -> Vec<u8> {
        let mut out: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        out.extend_from_slice(&[0, 0]);
        out
    }

    /// UTF-16LE without a terminator.
    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
    }

    /// pad2Octets, Flags, Length, SessionID, RedirFlags, then the fields.
    fn body(session_id: u32, flags: u32, fields: &[Vec<u8>]) -> Vec<u8> {
        let fields_len: usize = fields.iter().map(Vec::len).sum();
        let mut out = vec![0, 0];
        out.extend_from_slice(&SEC_REDIRECTION_PKT.to_le_bytes());
        out.extend_from_slice(&((12 + fields_len) as u16).to_le_bytes());
        out.extend_from_slice(&session_id.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        for f in fields {
            out.extend_from_slice(f);
        }
        out
    }

    const CAPTURED_FLAGS: u32 = 0x0001_c016;
    const CAPTURED_TOKEN: &[u8] = b"Cookie: msts=123456789\r\n";
    const CAPTURED_USER: &str = "qM0<=i/r>'&a~BuS";
    const CAPTURED_PASSWORD: &str = "p4ssw0rd!p4ssw0r";

    /// Shaped like the PDU gnome-remote-desktop sent (flags 0x0001c016): a
    /// 24-byte routing token, 16-char user and password, a base64 GUID and a
    /// base64 certificate without a NUL.
    fn captured_body() -> Vec<u8> {
        let cert_b64: String = "A".repeat(100);
        body(
            0,
            CAPTURED_FLAGS,
            &[
                field(CAPTURED_TOKEN),
                field(&utf16z(CAPTURED_USER)),
                field(&utf16z(CAPTURED_PASSWORD)),
                field(&utf16z("AAAAAAAAAAAAAAAAAAAAAA==")),
                field(&utf16(&cert_b64)),
            ],
        )
    }

    #[test]
    fn parses_the_captured_gnome_remote_desktop_handover() {
        let r = ServerRedirection::parse(&captured_body()).unwrap();
        assert_eq!(r.session_id, 0);
        assert_eq!(r.flags, CAPTURED_FLAGS);
        assert_eq!(r.load_balance_info.as_deref(), Some(CAPTURED_TOKEN));
        assert_eq!(r.load_balance_info.as_ref().map(Vec::len), Some(24));
        assert_eq!(r.username.as_deref(), Some(CAPTURED_USER));
        assert_eq!(r.password.as_deref(), Some(CAPTURED_PASSWORD));
        // RDSTLS hands the field back as it came (MS-RDPBCGR 2.2.17.2), so
        // its bytes are kept beside the text, terminator and all.
        assert_eq!(r.password_blob, Some(utf16z(CAPTURED_PASSWORD)));
        assert_eq!(r.domain, None);
        assert_eq!(r.redirection_guid.as_ref().map(Vec::len), Some(50));
        assert_eq!(r.target_certificate.as_ref().map(Vec::len), Some(200));
        assert_eq!(r.target_net_address, None);
        assert_eq!(r.tsv_url, None);
        assert!(r.target_net_addresses.is_empty());
        assert_eq!(r.target_host(), None);
        assert!(!r.is_informational());
    }

    #[test]
    fn tolerates_the_optional_trailing_pad() {
        let plain = ServerRedirection::parse(&captured_body()).unwrap();
        let mut padded = captured_body();
        padded.extend_from_slice(&[0u8; 8]);
        assert_eq!(ServerRedirection::parse(&padded).unwrap(), plain);
    }

    #[test]
    fn reads_every_target_field_in_wire_order() {
        let mut addresses = 2u32.to_le_bytes().to_vec();
        addresses.extend_from_slice(&field(&utf16z("10.0.0.5")));
        addresses.extend_from_slice(&field(&utf16z("fe80::1")));
        let flags = LB_TARGET_NET_ADDRESS
            | LB_USERNAME
            | LB_DOMAIN
            | LB_PASSWORD
            | LB_TARGET_FQDN
            | LB_TARGET_NETBIOS_NAME
            | LB_TARGET_NET_ADDRESSES;
        let b = body(
            0x42,
            flags,
            &[
                field(&utf16z("10.0.0.5")),
                field(&utf16z("u")),
                field(&utf16z("D")),
                field(&utf16z("p")),
                field(&utf16z("host.example")),
                field(&utf16z("HOST")),
                field(&addresses),
            ],
        );
        let r = ServerRedirection::parse(&b).unwrap();
        assert_eq!(r.session_id, 0x42);
        assert_eq!(r.target_net_address.as_deref(), Some("10.0.0.5"));
        assert_eq!(r.username.as_deref(), Some("u"));
        assert_eq!(r.domain.as_deref(), Some("D"));
        assert_eq!(r.password.as_deref(), Some("p"));
        assert_eq!(r.target_fqdn.as_deref(), Some("host.example"));
        assert_eq!(r.target_netbios_name.as_deref(), Some("HOST"));
        assert_eq!(r.target_net_addresses, vec!["10.0.0.5", "fe80::1"]);
        assert_eq!(r.load_balance_info, None);
        assert_eq!(r.target_host(), Some("host.example"));
    }

    #[test]
    fn target_host_falls_back_from_fqdn_to_address_to_netbios_and_is_none_with_a_routing_token() {
        let b = body(
            0,
            LB_TARGET_NET_ADDRESS | LB_TARGET_NETBIOS_NAME,
            &[field(&utf16z("10.0.0.5")), field(&utf16z("HOST"))],
        );
        assert_eq!(
            ServerRedirection::parse(&b).unwrap().target_host(),
            Some("10.0.0.5")
        );

        let b = body(0, LB_TARGET_NETBIOS_NAME, &[field(&utf16z("HOST"))]);
        assert_eq!(
            ServerRedirection::parse(&b).unwrap().target_host(),
            Some("HOST")
        );

        let mut addresses = 1u32.to_le_bytes().to_vec();
        addresses.extend_from_slice(&field(&utf16z("10.0.0.9")));
        let b = body(0, LB_TARGET_NET_ADDRESSES, &[field(&addresses)]);
        assert_eq!(
            ServerRedirection::parse(&b).unwrap().target_host(),
            Some("10.0.0.9")
        );

        let b = body(
            0,
            LB_LOAD_BALANCE_INFO | LB_TARGET_FQDN,
            &[field(CAPTURED_TOKEN), field(&utf16z("host.example"))],
        );
        let r = ServerRedirection::parse(&b).unwrap();
        assert_eq!(r.target_fqdn.as_deref(), Some("host.example"));
        assert_eq!(r.target_host(), None);
    }

    #[test]
    fn noredirect_flag_is_informational() {
        let b = body(0, LB_NOREDIRECT | LB_USERNAME, &[field(&utf16z("u"))]);
        let r = ServerRedirection::parse(&b).unwrap();
        assert!(r.is_informational());
        assert_eq!(r.username.as_deref(), Some("u"));
    }

    #[test]
    fn rejects_a_packet_without_the_redirection_flag() {
        let mut b = captured_body();
        b[2] = 0;
        b[3] = 0;
        assert!(matches!(
            ServerRedirection::parse(&b),
            Err(RdpError::Protocol(_))
        ));

        let mut b = captured_body();
        b[4] = 4;
        b[5] = 0;
        assert!(matches!(
            ServerRedirection::parse(&b),
            Err(RdpError::Protocol(_))
        ));

        assert!(matches!(
            ServerRedirection::parse(&captured_body()[..13]),
            Err(RdpError::Protocol(_))
        ));
    }

    #[test]
    fn rejects_a_truncated_field() {
        let b = captured_body();
        assert!(matches!(
            ServerRedirection::parse(&b[..b.len() - 10]),
            Err(RdpError::Protocol(_))
        ));

        let mut huge = 0xffff_ffffu32.to_le_bytes().to_vec();
        huge.extend_from_slice(&utf16z("u"));
        let b = body(0, LB_USERNAME, &[huge]);
        assert!(matches!(
            ServerRedirection::parse(&b),
            Err(RdpError::Protocol(_))
        ));
    }

    #[test]
    fn rejects_odd_length_or_invalid_utf16_strings() {
        let b = body(0, LB_USERNAME, &[field(&[0x61, 0x00, 0x62])]);
        assert!(matches!(
            ServerRedirection::parse(&b),
            Err(RdpError::Protocol(_))
        ));

        // lone high surrogate
        let b = body(0, LB_PASSWORD, &[field(&[0x00, 0xD8, 0x00, 0x00])]);
        assert!(matches!(
            ServerRedirection::parse(&b),
            Err(RdpError::Protocol(_))
        ));
    }

    #[test]
    fn decodes_strings_without_a_nul_terminator() {
        let b = body(0, LB_PASSWORD, &[field(&utf16("abc"))]);
        assert_eq!(
            ServerRedirection::parse(&b).unwrap().password.as_deref(),
            Some("abc")
        );

        let b = body(0, LB_USERNAME, &[field(&utf16("ab\0cd"))]);
        assert_eq!(
            ServerRedirection::parse(&b).unwrap().username.as_deref(),
            Some("ab")
        );
    }

    #[test]
    fn debug_output_redacts_the_password_and_blobs() {
        let r = ServerRedirection::parse(&captured_body()).unwrap();
        let s = format!("{:?}", r);
        assert!(!s.contains(CAPTURED_USER), "{s}");
        let user = format!("username: Some(<{} chars>)", CAPTURED_USER.chars().count());
        assert!(s.contains(&user), "{s}");
        assert!(s.contains("password: Some(<16 chars>)"), "{s}");
        assert!(s.contains("password_blob: Some(<34 bytes>)"), "{s}");
        let blob_hex: Vec<String> = utf16z(CAPTURED_PASSWORD)
            .iter()
            .map(|b| format!("{b}"))
            .collect();
        assert!(!s.contains(&blob_hex[..6].join(", ")), "{s}");
        assert!(s.contains("target_certificate: Some(<200 bytes>)"), "{s}");
        assert!(s.contains("redirection_guid: Some(<50 bytes>)"), "{s}");
        assert!(!s.contains("p4ssw0rd"), "{s}");
        // The routing token is what a rejoin routes by, so it is named by its
        // length alone (D6 of docs/design/2026-10-21-rejoin-after-a-drop.md).
        assert!(s.contains("load_balance_info: Some(<24 bytes>)"), "{s}");
        let token: Vec<String> = CAPTURED_TOKEN[..6].iter().map(|b| format!("{b}")).collect();
        assert!(!s.contains(&token.join(", ")), "{s}");

        let s = format!("{:?}", ServerRedirection::default());
        assert!(s.contains("password: None"), "{s}");
        assert!(s.contains("password_blob: None"), "{s}");
    }

    #[test]
    fn the_credential_toggle_couples_os_type_and_credential_source() {
        assert_eq!(RedirectCredentials::OneTime.os_type(), (4, 7));
        assert!(RedirectCredentials::OneTime.uses_one_time_credentials());
        assert_eq!(RedirectCredentials::Original.os_type(), (1, 3));
        assert!(!RedirectCredentials::Original.uses_one_time_credentials());
        // D1 of docs/design/2026-10-21-rejoin-after-a-drop.md: a Windows NT
        // client, so that grd takes a routed reconnect with the person's own
        // credential.
        assert_eq!(REDIRECT_CREDENTIALS, RedirectCredentials::Original);
        assert_eq!(REDIRECT_CREDENTIALS.os_type(), (1, 3));
    }

    // ── characterization ────────────────────────────────────────────────

    use proptest::prelude::*;

    /// Encode a parsed packet back to the wire (2.2.13.1 field order); the
    /// parser must invert it. Every `Some` field gets its LB_* flag, and
    /// `flags` may carry other bits (LB_NOREDIRECT, LB_SMARTCARD_LOGON...)
    /// that have no field.
    fn encode(r: &ServerRedirection) -> Vec<u8> {
        fn string(flags: &mut u32, fields: &mut Vec<Vec<u8>>, flag: u32, s: Option<&str>) {
            if let Some(s) = s {
                *flags |= flag;
                fields.push(field(&utf16z(s)));
            }
        }
        fn blob(flags: &mut u32, fields: &mut Vec<Vec<u8>>, flag: u32, b: Option<&[u8]>) {
            if let Some(b) = b {
                *flags |= flag;
                fields.push(field(b));
            }
        }
        let mut fields = Vec::new();
        let mut flags = r.flags;
        let (fl, fi) = (&mut flags, &mut fields);
        string(
            fl,
            fi,
            LB_TARGET_NET_ADDRESS,
            r.target_net_address.as_deref(),
        );
        blob(fl, fi, LB_LOAD_BALANCE_INFO, r.load_balance_info.as_deref());
        string(fl, fi, LB_USERNAME, r.username.as_deref());
        string(fl, fi, LB_DOMAIN, r.domain.as_deref());
        string(fl, fi, LB_PASSWORD, r.password.as_deref());
        string(fl, fi, LB_TARGET_FQDN, r.target_fqdn.as_deref());
        string(
            fl,
            fi,
            LB_TARGET_NETBIOS_NAME,
            r.target_netbios_name.as_deref(),
        );
        blob(fl, fi, LB_CLIENT_TSV_URL, r.tsv_url.as_deref());
        blob(fl, fi, LB_REDIRECTION_GUID, r.redirection_guid.as_deref());
        blob(
            fl,
            fi,
            LB_TARGET_CERTIFICATE,
            r.target_certificate.as_deref(),
        );
        if !r.target_net_addresses.is_empty() {
            flags |= LB_TARGET_NET_ADDRESSES;
            let mut inner = (r.target_net_addresses.len() as u32).to_le_bytes().to_vec();
            for a in &r.target_net_addresses {
                inner.extend_from_slice(&field(&utf16z(a)));
            }
            fields.push(field(&inner));
        }
        body(r.session_id, flags, &fields)
    }

    /// A string a UTF-16 field can carry: no NUL (the terminator).
    fn text() -> impl Strategy<Value = String> {
        "[^\x00]{0,12}"
    }

    fn blob() -> impl Strategy<Value = Vec<u8>> {
        proptest::collection::vec(any::<u8>(), 0..24)
    }

    /// Flag bits that carry no field.
    const BARE_FLAGS: u32 = LB_DONTSTOREUSERNAME
        | LB_SMARTCARD_LOGON
        | LB_NOREDIRECT
        | LB_SERVER_TSV_CAPABLE
        | LB_PASSWORD_IS_PK_ENCRYPTED;

    fn redirection_strategy() -> impl Strategy<Value = ServerRedirection> {
        (
            (
                any::<u32>(),
                any::<u32>().prop_map(|f| f & BARE_FLAGS),
                proptest::option::of(text()),
                proptest::option::of(blob()),
                proptest::option::of(text()),
                proptest::option::of(text()),
                proptest::option::of(text()),
                proptest::option::of(text()),
                proptest::option::of(text()),
            ),
            (
                proptest::option::of(blob()),
                proptest::option::of(blob()),
                proptest::option::of(blob()),
                proptest::collection::vec(text(), 0..3),
            ),
        )
            .prop_map(
                |((sid, flags, tna, lbi, user, dom, pw, fqdn, nb), (tsv, guid, cert, addrs))| {
                    ServerRedirection {
                        session_id: sid,
                        flags,
                        target_net_address: tna,
                        load_balance_info: lbi,
                        username: user,
                        domain: dom,
                        password_blob: pw.as_deref().map(utf16z),
                        password: pw,
                        target_fqdn: fqdn,
                        target_netbios_name: nb,
                        tsv_url: tsv,
                        redirection_guid: guid,
                        target_certificate: cert,
                        target_net_addresses: addrs,
                    }
                },
            )
    }

    /// The flags `encode` derives for `r`.
    fn flags_of(r: &ServerRedirection) -> u32 {
        let parsed = ServerRedirection::parse(&encode(r)).unwrap();
        parsed.flags
    }

    #[test]
    fn default_has_no_fields_and_no_target() {
        let r = ServerRedirection::default();
        assert_eq!(r.session_id, 0);
        assert_eq!(r.flags, 0);
        assert_eq!(r.target_host(), None);
        assert!(!r.is_informational());
        assert_eq!(ServerRedirection::parse(&body(0, 0, &[])).unwrap(), r);
    }

    #[test]
    fn a_set_flag_without_its_field_is_a_truncation_error() {
        for flag in [
            LB_TARGET_NET_ADDRESS,
            LB_LOAD_BALANCE_INFO,
            LB_USERNAME,
            LB_DOMAIN,
            LB_PASSWORD,
            LB_TARGET_FQDN,
            LB_TARGET_NETBIOS_NAME,
            LB_CLIENT_TSV_URL,
            LB_REDIRECTION_GUID,
            LB_TARGET_CERTIFICATE,
            LB_TARGET_NET_ADDRESSES,
        ] {
            assert!(
                matches!(
                    ServerRedirection::parse(&body(0, flag, &[])),
                    Err(RdpError::Protocol(_))
                ),
                "flag {flag:#x}"
            );
        }
    }

    #[test]
    fn the_length_field_is_not_used_to_bound_the_fields() {
        let mut b = body(0, LB_USERNAME, &[field(&utf16z("user"))]);
        b[4] = 12;
        b[5] = 0;
        assert_eq!(
            ServerRedirection::parse(&b).unwrap().username.as_deref(),
            Some("user")
        );
        b[4] = 0xff;
        b[5] = 0xff;
        assert!(ServerRedirection::parse(&b).is_ok());
    }

    #[test]
    fn target_net_addresses_needs_a_count_and_every_entry() {
        let b = body(0, LB_TARGET_NET_ADDRESSES, &[field(&[1, 0, 0])]);
        assert!(matches!(
            ServerRedirection::parse(&b),
            Err(RdpError::Protocol(_))
        ));
        let mut inner = 2u32.to_le_bytes().to_vec();
        inner.extend_from_slice(&field(&utf16z("a")));
        let b = body(0, LB_TARGET_NET_ADDRESSES, &[field(&inner)]);
        assert!(matches!(
            ServerRedirection::parse(&b),
            Err(RdpError::Protocol(_))
        ));
        let b = body(0, LB_TARGET_NET_ADDRESSES, &[field(&0u32.to_le_bytes())]);
        let r = ServerRedirection::parse(&b).unwrap();
        assert!(r.target_net_addresses.is_empty());
        assert_eq!(r.target_host(), None);
    }

    #[test]
    fn empty_strings_and_blobs_are_kept_as_present() {
        let b = body(
            0,
            LB_USERNAME | LB_LOAD_BALANCE_INFO | LB_PASSWORD,
            &[field(&[]), field(&[]), field(&[0, 0])],
        );
        let r = ServerRedirection::parse(&b).unwrap();
        assert_eq!(r.username.as_deref(), Some(""));
        assert_eq!(r.load_balance_info.as_deref(), Some(&[][..]));
        assert_eq!(r.password.as_deref(), Some(""));
    }

    #[test]
    fn redacted_debug_prints_counts_or_none() {
        assert_eq!(format!("{:?}", Redacted(None)), "None");
        assert_eq!(
            format!("{:?}", Redacted(Some((3, "chars")))),
            "Some(<3 chars>)"
        );
        assert_eq!(
            format!("{:?}", Redacted(Some((0, "bytes")))),
            "Some(<0 bytes>)"
        );
    }

    proptest! {
        #[test]
        fn packets_round_trip_through_encode_and_parse(r in redirection_strategy()) {
            let parsed = ServerRedirection::parse(&encode(&r)).unwrap();
            prop_assert_eq!(parsed.flags & BARE_FLAGS, r.flags);
            let mut with_flags = r;
            with_flags.flags = parsed.flags;
            prop_assert_eq!(parsed, with_flags);
        }

        #[test]
        fn every_present_field_sets_exactly_its_flag(r in redirection_strategy()) {
            let flags = flags_of(&r);
            let expect = |flag: u32, present: bool| {
                prop_assert_eq!(flags & flag != 0, present, "flag {:#x}", flag);
                Ok(())
            };
            expect(LB_TARGET_NET_ADDRESS, r.target_net_address.is_some())?;
            expect(LB_LOAD_BALANCE_INFO, r.load_balance_info.is_some())?;
            expect(LB_USERNAME, r.username.is_some())?;
            expect(LB_DOMAIN, r.domain.is_some())?;
            expect(LB_PASSWORD, r.password.is_some())?;
            expect(LB_TARGET_FQDN, r.target_fqdn.is_some())?;
            expect(LB_TARGET_NETBIOS_NAME, r.target_netbios_name.is_some())?;
            expect(LB_CLIENT_TSV_URL, r.tsv_url.is_some())?;
            expect(LB_REDIRECTION_GUID, r.redirection_guid.is_some())?;
            expect(LB_TARGET_CERTIFICATE, r.target_certificate.is_some())?;
            expect(LB_TARGET_NET_ADDRESSES, !r.target_net_addresses.is_empty())?;
        }

        #[test]
        fn target_host_prefers_fqdn_then_address_then_netbios_then_the_list(
            r in redirection_strategy(),
        ) {
            let expected = if r.load_balance_info.is_some() {
                None
            } else {
                r.target_fqdn
                    .as_deref()
                    .or(r.target_net_address.as_deref())
                    .or(r.target_netbios_name.as_deref())
                    .or(r.target_net_addresses.first().map(String::as_str))
            };
            prop_assert_eq!(r.target_host(), expected);
            prop_assert_eq!(r.is_informational(), r.flags & LB_NOREDIRECT != 0);
        }

        #[test]
        fn debug_never_leaks_the_password_or_blobs(r in redirection_strategy()) {
            let s = format!("{r:?}");
            if let Some(pw) = &r.password {
                if pw.chars().count() >= 4 {
                    prop_assert!(!s.contains(pw.as_str()), "{s}");
                }
                let redacted = format!("password: Some(<{} chars>)", pw.chars().count());
                prop_assert!(s.contains(&redacted), "{s}");
            } else {
                prop_assert!(s.contains("password: None"));
            }
            // The user too: after grd's handover it is half of a one-time
            // credential (CLAUDE.md, Logging conventions).
            if let Some(user) = &r.username {
                if user.chars().count() >= 4 {
                    prop_assert!(!s.contains(user.as_str()), "{s}");
                }
                let redacted = format!("username: Some(<{} chars>)", user.chars().count());
                prop_assert!(s.contains(&redacted), "{s}");
            }
            if let Some(blob) = &r.password_blob {
                let redacted = format!("password_blob: Some(<{} bytes>)", blob.len());
                prop_assert!(s.contains(&redacted), "{s}");
            }
            if let Some(cert) = &r.target_certificate {
                let redacted = format!("target_certificate: Some(<{} bytes>)", cert.len());
                prop_assert!(s.contains(&redacted), "{s}");
            }
            let flags = format!("flags: {:#010x}", r.flags);
            prop_assert!(s.contains(&flags), "{s}");
        }

        #[test]
        fn utf16_fields_decode_up_to_the_first_nul(
            head in text(),
            tail in text(),
        ) {
            let mut bytes = utf16z(&head);
            bytes.extend_from_slice(&utf16(&tail));
            prop_assert_eq!(&decode_utf16z(&bytes).unwrap(), &head);
            prop_assert_eq!(decode_utf16z(&utf16(&head)).unwrap(), head);
        }

        #[test]
        fn take_field_returns_exactly_the_declared_bytes(
            prefix in blob(),
            payload in blob(),
            suffix in blob(),
        ) {
            let mut data = prefix.clone();
            data.extend_from_slice(&field(&payload));
            data.extend_from_slice(&suffix);
            let mut pos = prefix.len();
            prop_assert_eq!(take_field(&data, &mut pos).unwrap(), &payload[..]);
            prop_assert_eq!(pos, prefix.len() + 4 + payload.len());
        }

        #[test]
        fn arbitrary_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..80)) {
            if let Ok(r) = ServerRedirection::parse(&data) {
                prop_assert!(data.len() >= 14);
                prop_assert_eq!(r.flags, u32::from_le_bytes([data[10], data[11], data[12], data[13]]));
                let _ = r.target_host();
                let _ = format!("{r:?}");
            }
        }

        #[test]
        fn one_flipped_byte_in_the_captured_packet_never_panics(
            index in 0usize..400,
            value in any::<u8>(),
        ) {
            let mut b = captured_body();
            let index = index % b.len();
            b[index] = value;
            if let Ok(r) = ServerRedirection::parse(&b) {
                let _ = format!("{r:?}");
            }
        }
    }

    #[test]
    fn the_captured_packet_truncated_at_every_offset_never_panics() {
        let b = captured_body();
        for n in 0..b.len() {
            let result = ServerRedirection::parse(&b[..n]);
            assert!(result.is_err(), "{n} bytes is missing a field");
        }
    }

    #[test]
    fn field_lengths_off_by_one_and_at_maximum_are_truncation_errors() {
        let mut addresses = 1u32.to_le_bytes().to_vec();
        addresses.extend_from_slice(&field(&utf16z("h")));
        let fields = [
            field(CAPTURED_TOKEN),
            field(&utf16z(CAPTURED_USER)),
            field(&addresses),
        ];
        let flags = LB_LOAD_BALANCE_INFO | LB_USERNAME | LB_TARGET_NET_ADDRESSES;
        let plain = ServerRedirection::parse(&body(0, flags, &fields)).unwrap();
        let mut offset = 14;
        for f in &fields {
            let declared = f.len() as u32 - 4;
            for len in [declared + 1, u32::MAX, u32::MAX - 3] {
                let mut b = body(0, flags, &fields);
                b[offset..offset + 4].copy_from_slice(&len.to_le_bytes());
                assert!(
                    matches!(ServerRedirection::parse(&b), Err(RdpError::Protocol(_))),
                    "length {len:#x} at {offset}"
                );
            }
            // One byte short makes the field odd or shifts the next length.
            let mut b = body(0, flags, &fields);
            b[offset..offset + 4].copy_from_slice(&(declared - 1).to_le_bytes());
            assert_ne!(ServerRedirection::parse(&b).ok(), Some(plain.clone()));
            offset += f.len();
        }
        // The inner count at its maximum runs out of entries.
        let mut b = body(0, flags, &fields);
        let count_at = 14 + fields[0].len() + fields[1].len() + 4;
        b[count_at..count_at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            ServerRedirection::parse(&b),
            Err(RdpError::Protocol(_))
        ));
    }
}
