//! The policy frame: the first message the proxy sends the browser, saying
//! how to verify the RDP server the browser is about to do TLS with
//! (`docs/design/2026-10-09-browser-tls.md`, "The policy frame").
//!
//! The proxy no longer terminates the server's TLS, so the check its flags
//! set (`--server-ca`, `--server-pin`, `--insecure-server-tls`) has to reach
//! the browser, which has no flags to read: the name the proxy dialed, and
//! the pins, the trust anchors the proxy itself would have trusted, or the
//! word that there is no check. The one writer ([`ServerTls::policy_frame`])
//! and the one reader ([`PolicyFrame::parse`]) live here, in the base every
//! target builds, so the proxy and the browser cannot drift apart the way two
//! copies of a wire format have before in this tree (SEC-11).
//!
//! Version 1, every integer big-endian:
//!
//! | field       | size | contents                                        |
//! |-------------|------|-------------------------------------------------|
//! | magic       | 4    | ASCII `rrpf`                                    |
//! | version     | 1    | `1`                                             |
//! | name length | 2    | 1 to 255                                        |
//! | name        | n    | UTF-8: the host part of `?target=`, as dialed   |
//! | kind        | 1    | `0` roots, `1` pins, `2` insecure               |
//! | count       | 2    | roots 1 to 1,024; pins 1 to 64; insecure 0      |
//! | entries     |      | per kind, below                                 |
//!
//! A pin entry is 32 bytes, the SHA-256 of the server's DER
//! SubjectPublicKeyInfo (RFC 7469 section 2.4). A trust-anchor entry is
//! three fields, each a 2-byte length and then the bytes webpki's
//! `TrustAnchor` holds for it, which are the contents of the DER SEQUENCE
//! with its tag and length stripped: subject (1 to 16,384 bytes),
//! subjectPublicKeyInfo (1 to 16,384) and nameConstraints (0 to 16,384, 0
//! meaning none, which RFC 5280 section 4.2.1.10 forbids encoding anyway).

use crate::{root_store, system_roots, ServerTls};
use remo_spki as spki;
use rustls::pki_types::{Der, ServerName, TrustAnchor};
use std::fmt;

/// The first four bytes of every frame: ASCII `rrpf`. Its first byte can
/// never be a TPKT's `0x03` (RFC 1006 section 6), so a page newer than its
/// proxy, whose first message is the Connection Confirm, fails at that
/// message instead of one PDU later with an unrelated X.224 error. A page
/// older than its proxy never reads one: the proxy refuses it first, by the
/// version marker it does not send ([`VERSION`]).
pub const MAGIC: [u8; 4] = *b"rrpf";

/// The one version of the frame this crate writes and reads, and the value
/// of the version marker a page puts on its WebSocket URL, `policy=`, which
/// the proxy holds a socket to before it dials, so that a page from an older
/// build is refused in words it shows rather than reading a frame it does
/// not know (BT-W3 of `docs/audit/2026-10-10-browser-tls.md`).
pub const VERSION: u8 = 1;

/// The whole frame's cap, checked against the message's length before a
/// byte of it is read. The per-field caps alone would allow about 48 MiB;
/// the largest frame measured is 60 KB (S3 in the design's Step 0 findings:
/// 128 anchors), and 1 MiB still fits 1,024 anchors of the largest size
/// seen there.
pub const MAX_FRAME: usize = 1 << 20;

/// The largest websocket message the relay reads from a browser, once the
/// browser does the TLS: one PDU's TLS records. A TPKT frame is at most
/// 65,535 bytes, the most its 16-bit length carries (MS-RDPBCGR 2.2.1, RFC
/// 1006 section 6), so one PDU is at most four TLS records of 16,384 bytes,
/// each with at most 29 bytes of TLS 1.2 GCM framing (a 5-byte header, an
/// 8-byte explicit nonce and a 16-byte tag), plus the 64 bytes of slack the
/// relay always had. It lives here, and not in the proxy, because the wasm's
/// test that one PDU's records fit cannot see the proxy's crate.
pub const MAX_RELAY_MESSAGE: usize = 65_535 + 4 * 29 + 64;

/// The design's caps, as the 16-bit fields that carry them. The name's is
/// the length field's: rustls takes no DNS name over 253 bytes
/// (`server_name.rs` in rustls-pki-types), so a name of 254 or 255 bytes
/// passes the length check and fails the `ServerName` check behind it.
const MAX_NAME: u16 = 255;
const MAX_ROOTS: u16 = 1024;
const MAX_PINS: u16 = 64;
const MAX_ANCHOR_FIELD: u16 = 16_384;
/// A pin entry: the SHA-256 digest, whole.
const PIN_LEN: usize = 32;

/// The longest name a frame can carry, which the reader takes: 253 bytes,
/// the longest DNS name rustls takes (`server_name.rs` in rustls-pki-types;
/// RFC 1035 section 2.3.4's 255 octets less the first label's length byte
/// and the root's), whatever the 16-bit length field would hold. For a
/// caller that must know a policy fits a frame for every name a session
/// may bring, which is the proxy's start-up check: a bundle that fits with
/// a short name may not with this one, 244 bytes longer than `localhost`.
pub fn longest_frame_name() -> String {
    // Four labels, each at most 63 bytes (RFC 1035 section 2.3.4), and the
    // last not all digits, which rustls takes for no name.
    [
        "a".repeat(63),
        "a".repeat(63),
        "a".repeat(63),
        "a".repeat(61),
    ]
    .join(".")
}

/// How the browser is to verify the server: the proxy's policy, as one of
/// its three flags set it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyKind {
    /// Against the trust anchors the frame carries, the proxy's system
    /// roots plus its `--server-ca`.
    Roots,
    /// Against the pins the frame carries (`--server-pin`).
    Pins,
    /// No check of the certificate (`--insecure-server-tls`); the handshake
    /// signature is still checked, as it is natively (TLS-01).
    Insecure,
}

impl PolicyKind {
    fn byte(self) -> u8 {
        match self {
            PolicyKind::Roots => 0,
            PolicyKind::Pins => 1,
            PolicyKind::Insecure => 2,
        }
    }

    fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(PolicyKind::Roots),
            1 => Some(PolicyKind::Pins),
            2 => Some(PolicyKind::Insecure),
            _ => None,
        }
    }
}

/// A policy as one of the three flags resolved it: what the proxy writes
/// into a frame, what the browser reads out of one, and what the native
/// client builds its check from, since [`ServerTls::policy`] is the one
/// place the three flags are ranked.
pub(crate) enum FramePolicy {
    Roots(Vec<TrustAnchor<'static>>),
    Pins(Vec<spki::Pin>),
    Insecure,
}

impl FramePolicy {
    pub(crate) fn kind(&self) -> PolicyKind {
        match self {
            FramePolicy::Roots(_) => PolicyKind::Roots,
            FramePolicy::Pins(_) => PolicyKind::Pins,
            FramePolicy::Insecure => PolicyKind::Insecure,
        }
    }

    fn entries(&self) -> usize {
        match self {
            FramePolicy::Roots(anchors) => anchors.len(),
            FramePolicy::Pins(pins) => pins.len(),
            FramePolicy::Insecure => 0,
        }
    }
}

/// A policy frame as read. The anchors stay inside the crate: the public
/// API names no rustls type, so the next change of TLS stack is this crate's
/// alone.
pub struct PolicyFrame {
    name: String,
    policy: FramePolicy,
}

impl PolicyFrame {
    /// Reads one frame, refusing anything the design's table does not
    /// describe: a wrong magic or version, a frame over [`MAX_FRAME`], a
    /// length or count out of range, an unknown kind, a name that is not
    /// UTF-8 or that rustls takes as no server name, a field cut short, and
    /// bytes past the last entry.
    ///
    /// Allocation is bounded by construction: the whole frame is checked
    /// against [`MAX_FRAME`] first, and every declared length is checked
    /// against the bytes still unread before the bytes are copied, so no
    /// buffer made here is larger than the input. The entries are pushed one
    /// by one, never reserved by the declared count, so a count of 1,024
    /// anchors with two bytes behind it is refused at the first anchor's
    /// subject and reserves nothing for the other 1,023.
    ///
    /// # Errors
    ///
    /// A message naming the field at fault and the sizes involved, never
    /// the bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_FRAME {
            return Err(over_cap(bytes.len()));
        }
        let mut cursor = Cursor::new(bytes);
        if cursor.array::<4>("magic")? != MAGIC {
            return Err("policy frame: wrong magic, not a policy frame".to_string());
        }
        let version = cursor.u8("version")?;
        if version != VERSION {
            return Err(format!("policy frame: version {version} is not {VERSION}"));
        }
        let name_len = bounded("name length", cursor.u16("name length")?, 1, MAX_NAME)?;
        let name = cursor.take("name", usize::from(name_len))?;
        let name = std::str::from_utf8(name)
            .map_err(|_| format!("policy frame: name of {name_len} bytes is not UTF-8"))?;
        server_name(name)?;
        let kind = cursor.u8("kind")?;
        let kind = PolicyKind::from_byte(kind).ok_or_else(|| {
            format!("policy frame: kind {kind} is not roots (0), pins (1) or insecure (2)")
        })?;
        let count = cursor.u16("count")?;
        let policy = match kind {
            PolicyKind::Roots => {
                let count = bounded("root count", count, 1, MAX_ROOTS)?;
                let mut anchors = Vec::new();
                for i in 0..count {
                    anchors.push(read_anchor(&mut cursor, i)?);
                }
                FramePolicy::Roots(anchors)
            }
            PolicyKind::Pins => {
                let count = bounded("pin count", count, 1, MAX_PINS)?;
                let mut pins = Vec::new();
                for i in 0..count {
                    let digest = cursor.array::<PIN_LEN>(format_args!("pin {i}"))?;
                    pins.push(spki::Pin::from_sha256(digest));
                }
                FramePolicy::Pins(pins)
            }
            PolicyKind::Insecure => {
                if count != 0 {
                    return Err(format!("policy frame: insecure count {count} is not 0"));
                }
                FramePolicy::Insecure
            }
        };
        let remaining = cursor.remaining();
        if remaining > 0 {
            return Err(format!(
                "policy frame: {remaining} bytes past the last entry"
            ));
        }
        Ok(Self {
            name: name.to_owned(),
            policy,
        })
    }

    /// The host the proxy dialed, bare: a DNS name or an address literal.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// How the browser is to verify the server.
    pub fn kind(&self) -> PolicyKind {
        self.policy.kind()
    }

    /// How many pins or anchors the frame carries; 0 for insecure.
    pub fn entries(&self) -> usize {
        self.policy.entries()
    }

    /// The pins, for [`PolicyKind::Pins`]; empty for every other kind.
    pub fn pins(&self) -> &[spki::Pin] {
        match &self.policy {
            FramePolicy::Pins(pins) => pins,
            FramePolicy::Roots(_) | FramePolicy::Insecure => &[],
        }
    }

    /// What the browser's client checks the server against: the frame's
    /// policy, by the same `From` the native client's `check()` goes
    /// through, so the two clients install the same verifier for the same
    /// flags.
    #[cfg(feature = "web")]
    pub(crate) fn check(self) -> crate::verify::Check {
        self.policy.into()
    }
}

// By hand, so that a frame in a log line is its name, its kind and a count,
// and never the anchors' bytes.
impl fmt::Debug for PolicyFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PolicyFrame")
            .field("name", &self.name)
            .field("kind", &self.kind())
            .field("entries", &self.entries())
            .finish()
    }
}

/// Why [`ServerTls::policy_frame`] wrote no frame, in the three kinds the
/// proxy answers differently (BT-P5 of `docs/audit/2026-10-10-browser-tls.md`).
/// `Display` gives the writer's message, which names the field and the sizes
/// and never the bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameError {
    /// Verification is on, no pin is given, and no root certificate could
    /// be loaded, so the frame would tell the browser to check the server
    /// against nothing. The message names `--server-ca`, as a native
    /// connection's does.
    NoRoots(String),
    /// The policy is more than the frame carries: more pins or anchors than
    /// its count caps, an anchor field over its cap, or a frame over
    /// [`MAX_FRAME`]. The configuration's fault, not a session's.
    Unwritable(String),
    /// The name is not one rustls takes as a TLS server name, such as
    /// `127.1`, which a resolver dials and is neither an address literal nor
    /// a DNS name, or a scoped IPv6 literal. The fault of the target asked
    /// for, not of the policy.
    Name(String),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrameError::NoRoots(message)
            | FrameError::Unwritable(message)
            | FrameError::Name(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for FrameError {}

/// A frame as written, with what the proxy's one debug line says about it,
/// so the proxy need not parse what it just wrote.
pub struct WrittenFrame {
    /// The frame, to send as one binary websocket message.
    pub bytes: Vec<u8>,
    /// The policy it carries.
    pub kind: PolicyKind,
    /// How many pins or anchors it carries; 0 for insecure.
    pub entries: usize,
}

// By hand, for the same reason as `PolicyFrame`'s: the length, not the bytes.
impl fmt::Debug for WrittenFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WrittenFrame")
            .field("len", &self.bytes.len())
            .field("kind", &self.kind)
            .field("entries", &self.entries)
            .finish()
    }
}

impl ServerTls {
    /// The policy the three flags resolve to, with the roots read now, so a
    /// CA added to the system bundle needs no restart: insecure first, then
    /// pins, then roots. The one place that order is spelled; `check()`, the
    /// frame writer and the frame reader's `check` all take it from here, so
    /// the native client, the proxy and the browser cannot rank the flags
    /// apart.
    ///
    /// `counts` is the level the roots' counts are logged at, the caller's
    /// to choose (`root_store`).
    ///
    /// # Errors
    ///
    /// Verifying with no root at all, with the message naming `--server-ca`.
    pub(crate) fn policy(&self, counts: log::Level) -> Result<FramePolicy, String> {
        if !self.verify {
            return Ok(FramePolicy::Insecure);
        }
        if !self.pins.is_empty() {
            return Ok(FramePolicy::Pins(self.pins.clone()));
        }
        Ok(FramePolicy::Roots(
            root_store(&self.roots, system_roots(), counts)?.roots,
        ))
    }

    /// The frame the proxy sends for one connection: the policy as the three
    /// flags resolve it (`ServerTls::policy`, insecure first, then pins, then
    /// roots) as the table above writes it. `name` is the host the proxy
    /// dialed, bare.
    ///
    /// # Errors
    ///
    /// [`FrameError::Name`] for a name the reader would refuse, checked
    /// first, before any root is read. [`FrameError::NoRoots`] for verifying
    /// with no root at all, worded as a native connection's refusal, with the
    /// message naming `--server-ca`, so the proxy closes rather than send a
    /// frame that can verify nothing. [`FrameError::Unwritable`] for a policy
    /// the frame cannot carry: more pins or anchors than the count field's
    /// cap, an anchor field over its cap, or a frame over [`MAX_FRAME`].
    pub fn policy_frame(&self, name: &str) -> Result<WrittenFrame, FrameError> {
        check_frame_name(name)?;
        // Per session in the proxy, which names the count it sends itself.
        let policy = self
            .policy(log::Level::Trace)
            .map_err(FrameError::NoRoots)?;
        write(name, &policy)
    }
}

/// The name rule, on its own: what the reader takes, a length of 1 to 255
/// and a name rustls takes as a server name. Public so that the proxy can
/// refuse a target no frame can name before it dials one, by this rule and
/// not a copy of it.
///
/// # Errors
///
/// [`FrameError::Name`], its message naming the length, never the bytes.
pub fn check_frame_name(name: &str) -> Result<(), FrameError> {
    bounded("name length", name.len(), 1, MAX_NAME).map_err(FrameError::Name)?;
    server_name(name).map_err(FrameError::Name)
}

/// The one writer: the table above, in order.
fn write(name: &str, policy: &FramePolicy) -> Result<WrittenFrame, FrameError> {
    check_frame_name(name)?;
    write_checked(name, policy).map_err(FrameError::Unwritable)
}

/// `write` for a name already checked: every refusal left is the policy's.
fn write_checked(name: &str, policy: &FramePolicy) -> Result<WrittenFrame, String> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&MAGIC);
    bytes.push(VERSION);
    put_u16(&mut bytes, "name length", name.len(), 1, MAX_NAME)?;
    bytes.extend_from_slice(name.as_bytes());
    bytes.push(policy.kind().byte());
    let (field, min, max) = match policy {
        FramePolicy::Roots(_) => ("root count", 1, MAX_ROOTS),
        FramePolicy::Pins(_) => ("pin count", 1, MAX_PINS),
        FramePolicy::Insecure => ("insecure count", 0, 0),
    };
    put_u16(&mut bytes, field, policy.entries(), min, max)?;
    match policy {
        FramePolicy::Roots(anchors) => {
            for (i, anchor) in anchors.iter().enumerate() {
                put_anchor_field(&mut bytes, i, "subject", anchor.subject.as_ref(), 1)?;
                put_anchor_field(
                    &mut bytes,
                    i,
                    "subjectPublicKeyInfo",
                    anchor.subject_public_key_info.as_ref(),
                    1,
                )?;
                let constraints = match anchor.name_constraints.as_ref().map(AsRef::as_ref) {
                    // Written as length 0 it would read back as none. RFC
                    // 5280 section 4.2.1.10 forbids an empty NameConstraints
                    // and webpki never produces one, so it is refused rather
                    // than quietly changed.
                    Some([]) => {
                        return Err(format!(
                            "policy frame: anchor {i} nameConstraints is present but empty"
                        ))
                    }
                    Some(constraints) => constraints,
                    None => &[],
                };
                put_anchor_field(&mut bytes, i, "nameConstraints", constraints, 0)?;
            }
        }
        FramePolicy::Pins(pins) => {
            for pin in pins {
                bytes.extend_from_slice(&pin.sha256());
            }
        }
        FramePolicy::Insecure => {}
    }
    if bytes.len() > MAX_FRAME {
        return Err(over_cap(bytes.len()));
    }
    Ok(WrittenFrame {
        bytes,
        kind: policy.kind(),
        entries: policy.entries(),
    })
}

/// One of an anchor's three fields: its length, held to `min..=16,384`, and
/// its bytes.
fn put_anchor_field(
    bytes: &mut Vec<u8>,
    anchor: usize,
    name: &str,
    field: &[u8],
    min: u16,
) -> Result<(), String> {
    put_u16(
        bytes,
        format_args!("anchor {anchor} {name} length"),
        field.len(),
        min,
        MAX_ANCHOR_FIELD,
    )?;
    bytes.extend_from_slice(field);
    Ok(())
}

/// A 16-bit field, written only if its value is within `min..=max`.
fn put_u16(
    bytes: &mut Vec<u8>,
    field: impl fmt::Display,
    value: usize,
    min: u16,
    max: u16,
) -> Result<(), String> {
    let value = bounded(field, value, min, max)?;
    bytes.extend_from_slice(&value.to_be_bytes());
    Ok(())
}

/// One anchor's three fields, each read behind its length.
fn read_anchor(cursor: &mut Cursor<'_>, anchor: u16) -> Result<TrustAnchor<'static>, String> {
    let subject = read_anchor_field(cursor, anchor, "subject", 1)?;
    let subject_public_key_info = read_anchor_field(cursor, anchor, "subjectPublicKeyInfo", 1)?;
    let name_constraints = read_anchor_field(cursor, anchor, "nameConstraints", 0)?;
    Ok(TrustAnchor {
        subject: Der::from(subject),
        subject_public_key_info: Der::from(subject_public_key_info),
        name_constraints: (!name_constraints.is_empty()).then(|| Der::from(name_constraints)),
    })
}

/// One of an anchor's three fields: its length, held to `min..=16,384` and
/// to the bytes still unread, and then a copy of its bytes.
fn read_anchor_field(
    cursor: &mut Cursor<'_>,
    anchor: u16,
    name: &str,
    min: u16,
) -> Result<Vec<u8>, String> {
    let len = cursor.u16(format_args!("anchor {anchor} {name} length"))?;
    let len = bounded(
        format_args!("anchor {anchor} {name} length"),
        len,
        min,
        MAX_ANCHOR_FIELD,
    )?;
    Ok(cursor
        .take(format_args!("anchor {anchor} {name}"), usize::from(len))?
        .to_vec())
}

/// `value` as the 16-bit field it is written as, if it is within
/// `min..=max`; the error names the field, the value and the range.
fn bounded(
    field: impl fmt::Display,
    value: impl Into<usize>,
    min: u16,
    max: u16,
) -> Result<u16, String> {
    let value = value.into();
    match u16::try_from(value) {
        Ok(v) if (min..=max).contains(&v) => Ok(v),
        _ => Err(format!(
            "policy frame: {field} {value} is outside {min}..={max}"
        )),
    }
}

/// The one rule for the name, on both sides: what rustls takes as a server
/// name, a DNS name or an address literal (never the bytes in the error, as
/// they came off the wire).
fn server_name(name: &str) -> Result<(), String> {
    ServerName::try_from(name.to_owned())
        .map(drop)
        .map_err(|_| {
            format!(
                "policy frame: name of {} bytes is not a DNS name or an IP address",
                name.len()
            )
        })
}

fn over_cap(len: usize) -> String {
    format!("policy frame: {len} bytes is over the cap of {MAX_FRAME}")
}

/// The reader's one view of the bytes: every read is checked against what
/// is left, so nothing here indexes past the input, and a field cut short
/// is an error naming the field.
struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.at)
    }

    /// The next `n` bytes, or the error that they are not all there.
    fn take(&mut self, field: impl fmt::Display, n: usize) -> Result<&'a [u8], String> {
        let remaining = self.remaining();
        // Copied out so that the slice carries the input's lifetime and not
        // this borrow's.
        let bytes = self.bytes;
        let taken = self
            .at
            .checked_add(n)
            .and_then(|end| bytes.get(self.at..end));
        match taken {
            Some(taken) => {
                self.at += n;
                Ok(taken)
            }
            None => Err(format!(
                "policy frame: {field} cut short: needs {n} bytes, {remaining} remain"
            )),
        }
    }

    fn array<const N: usize>(&mut self, field: impl fmt::Display) -> Result<[u8; N], String> {
        let taken = self.take(&field, N)?;
        // `take` gave exactly N bytes, so this cannot fail; the error is
        // spelled out rather than unwrapped, as every read of wire bytes is.
        <[u8; N]>::try_from(taken).map_err(|_| {
            format!(
                "policy frame: {field} cut short: needs {N} bytes, {} remain",
                taken.len()
            )
        })
    }

    fn u8(&mut self, field: impl fmt::Display) -> Result<u8, String> {
        let [byte] = self.array::<1>(field)?;
        Ok(byte)
    }

    fn u16(&mut self, field: impl fmt::Display) -> Result<u16, String> {
        Ok(u16::from_be_bytes(self.array::<2>(field)?))
    }
}

// The reader's anchors have no public reader: the browser's client checks
// against them inside the crate (`web::Client`), and the writer's anchors
// are this machine's roots. So what the public API cannot reach is held
// here: the writer against the hand-written one-anchor fixture, and the
// anchors the reader builds, field by field, name constraints included.
#[cfg(test)]
mod tests {
    use super::{write, FrameError, FramePolicy, PolicyFrame, PolicyKind, MAX_FRAME};
    use proptest::prelude::*;
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, Der, TrustAnchor};
    use rustls::RootCertStore;

    /// The roots frame for `localhost` and one anchor, header by hand from
    /// the table; `tests/frame.rs` has the same bytes for the reader.
    const ONE_ROOT_HEADER: [u8; 19] = [
        b'r', b'r', b'p', b'f', // magic
        1,    // version
        0, 9, // name length
        b'l', b'o', b'c', b'a', b'l', b'h', b'o', b's', b't', // name
        0,    // kind: roots
        0, 1, // count
    ];

    fn ca_anchor() -> TrustAnchor<'static> {
        let pem = include_bytes!("../tests/fixtures/ca_cert.pem");
        let cert = CertificateDer::from_pem_slice(pem).expect("the CA fixture");
        let mut store = RootCertStore::empty();
        store.add(cert).expect("a root rustls takes");
        store.roots.remove(0)
    }

    fn be16(value: usize) -> [u8; 2] {
        u16::try_from(value).unwrap().to_be_bytes()
    }

    fn one_root_frame(anchor: &TrustAnchor<'static>) -> Vec<u8> {
        let mut frame = ONE_ROOT_HEADER.to_vec();
        for field in [
            anchor.subject.as_ref(),
            anchor.subject_public_key_info.as_ref(),
            anchor
                .name_constraints
                .as_ref()
                .map_or(&[][..], |d| d.as_ref()),
        ] {
            frame.extend_from_slice(&be16(field.len()));
            frame.extend_from_slice(field);
        }
        frame
    }

    fn anchors_of(frame: PolicyFrame) -> Vec<TrustAnchor<'static>> {
        match frame.policy {
            FramePolicy::Roots(anchors) => anchors,
            FramePolicy::Pins(_) | FramePolicy::Insecure => panic!("not a roots frame"),
        }
    }

    #[test]
    fn the_writer_produces_the_one_root_fixture() {
        let anchor = ca_anchor();
        let written = write("localhost", &FramePolicy::Roots(vec![anchor.clone()])).unwrap();
        assert_eq!(written.bytes, one_root_frame(&anchor));
        assert_eq!(written.kind, PolicyKind::Roots);
        assert_eq!(written.entries, 1);
    }

    #[test]
    fn the_reader_builds_the_anchor_rustls_made() {
        let anchor = ca_anchor();
        let frame = PolicyFrame::parse(&one_root_frame(&anchor)).unwrap();
        assert_eq!(anchors_of(frame), vec![anchor]);
    }

    fn synthetic(subject: &[u8], spki: &[u8], constraints: Option<&[u8]>) -> TrustAnchor<'static> {
        TrustAnchor {
            subject: Der::from(subject.to_vec()),
            subject_public_key_info: Der::from(spki.to_vec()),
            name_constraints: constraints.map(|c| Der::from(c.to_vec())),
        }
    }

    #[test]
    fn the_writer_refuses_what_the_frame_cannot_carry() {
        let anchor = ca_anchor();
        let error = write("x", &FramePolicy::Roots(vec![anchor.clone(); 1025])).unwrap_err();
        assert!(matches!(error, FrameError::Unwritable(_)), "{error:?}");
        let message = error.to_string();
        assert!(message.contains("root count 1025"), "{message}");
        assert!(message.contains("1..=1024"), "{message}");
        assert_eq!(
            write("x", &FramePolicy::Roots(vec![anchor; 1024]))
                .unwrap()
                .entries,
            1024
        );

        let big = vec![0x31; 16_385];
        let cases = [
            (
                synthetic(&big, &[0x30], None),
                "anchor 0 subject length 16385",
            ),
            (
                synthetic(&[0x31], &big, None),
                "anchor 0 subjectPublicKeyInfo length 16385",
            ),
            (
                synthetic(&[0x31], &[0x30], Some(&big)),
                "anchor 0 nameConstraints length 16385",
            ),
            // Written as length 0 it would read back as none, so an empty
            // constraints is refused rather than quietly changed.
            (
                synthetic(&[0x31], &[0x30], Some(&[])),
                "anchor 0 nameConstraints is present but empty",
            ),
            (synthetic(&[], &[0x30], None), "anchor 0 subject length 0"),
            (
                synthetic(&[0x31], &[], None),
                "anchor 0 subjectPublicKeyInfo length 0",
            ),
        ];
        for (anchor, expected) in cases {
            let error = write("x", &FramePolicy::Roots(vec![anchor])).unwrap_err();
            assert!(matches!(error, FrameError::Unwritable(_)), "{error:?}");
            let message = error.to_string();
            assert!(message.contains(expected), "{message}");
        }

        // Every field within its cap and still over the whole frame's.
        let full = vec![0x31; 16_384];
        let anchor = synthetic(&full, &full, Some(&full));
        let error = write("x", &FramePolicy::Roots(vec![anchor; 22])).unwrap_err();
        assert!(matches!(error, FrameError::Unwritable(_)), "{error:?}");
        let message = error.to_string();
        assert!(message.contains(&MAX_FRAME.to_string()), "{message}");
        assert!(message.contains("over the cap"), "{message}");
    }

    fn anchor_strategy() -> impl Strategy<Value = TrustAnchor<'static>> {
        (
            prop::collection::vec(any::<u8>(), 1..=48),
            prop::collection::vec(any::<u8>(), 1..=600),
            prop::option::of(prop::collection::vec(any::<u8>(), 1..=48)),
        )
            .prop_map(|(subject, spki, constraints)| TrustAnchor {
                subject: Der::from(subject),
                subject_public_key_info: Der::from(spki),
                name_constraints: constraints.map(Der::from),
            })
    }

    proptest! {
        /// Anchors of any shape, name constraints included, come back as
        /// they went in, in order: the fields are opaque bytes to the frame.
        #[test]
        fn anchors_round_trip(
            anchors in prop::collection::vec(anchor_strategy(), 1..=12),
            name in "[a-z][a-z0-9]{0,20}",
        ) {
            let written = write(&name, &FramePolicy::Roots(anchors.clone())).unwrap();
            prop_assert_eq!(written.entries, anchors.len());
            let frame = PolicyFrame::parse(&written.bytes).unwrap();
            prop_assert_eq!(frame.name(), name.as_str());
            prop_assert_eq!(anchors_of(frame), anchors);
        }
    }
}

// The policy is resolved once, in `ServerTls::policy`, and `check()` (the
// native client's), `policy_frame()` (the proxy's) and `PolicyFrame::check`
// (the browser's) each take it from there; this holds the three to one
// answer, so a fourth spelling of the insecure-then-pins-then-roots order
// cannot drift from the others. The two readings belong to the two clients,
// so the test needs both features.
#[cfg(test)]
mod cap_boundary {
    use super::{write_checked, FramePolicy, MAX_FRAME};
    use rustls::pki_types::{Der, TrustAnchor};

    /// Anchors whose fields are `sizes` bytes long each (subject, then
    /// subjectPublicKeyInfo), no name constraints.
    fn anchors(sizes: &[(usize, usize)]) -> FramePolicy {
        FramePolicy::Roots(
            sizes
                .iter()
                .map(|&(subject, spki)| TrustAnchor {
                    subject: Der::from(vec![0x30; subject]),
                    subject_public_key_info: Der::from(vec![0x30; spki]),
                    name_constraints: None,
                })
                .collect(),
        )
    }

    #[test]
    fn a_frame_of_exactly_the_cap_is_written_and_one_byte_more_is_not() {
        // The header is 11 bytes with a one-byte name (magic, version, the
        // name's length and bytes, the kind, the count); each anchor is its
        // three fields, each a two-byte length and the bytes, the
        // constraints absent and so two bytes. Thirty-one anchors of two
        // 16,384-byte fields and one of 16,384 and 16,181 make 1,048,576.
        let mut sizes = vec![(16_384, 16_384); 31];
        sizes.push((16_384, 16_181));
        let frame = write_checked("a", &anchors(&sizes)).expect("at the cap it is written");
        assert_eq!(frame.bytes.len(), MAX_FRAME);
        sizes[31].1 += 1;
        let err = write_checked("a", &anchors(&sizes)).expect_err("one byte over is not");
        assert!(err.contains("over the cap of 1048576"), "{err}");
    }
}

#[cfg(all(test, feature = "native", feature = "web"))]
mod policy_tests {
    use super::{FramePolicy, PolicyFrame, PolicyKind};
    use crate::verify::Check;
    use crate::ServerTls;
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::CertificateDer;
    use rustls::RootCertStore;
    use std::path::{Path, PathBuf};

    const CERT_PIN: &str = "sha256//OCb11GIc+1SIVxVV04cFH91Q/8kaIfkukj+HOF00j0I=";

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    fn kind_of(check: &Check) -> PolicyKind {
        match check {
            Check::Insecure => PolicyKind::Insecure,
            Check::Pins(_) => PolicyKind::Pins,
            Check::Roots(_) => PolicyKind::Roots,
        }
    }

    /// Each policy, and the kind both readings of it must give.
    fn policies() -> Vec<(ServerTls, PolicyKind)> {
        vec![
            (ServerTls::insecure(), PolicyKind::Insecure),
            (
                ServerTls::pinning(&[CERT_PIN.to_string()]).unwrap(),
                PolicyKind::Pins,
            ),
            // `--server-ca` alone is enough for a store, so the roots policy
            // needs no system bundle on the machine running this.
            (
                ServerTls::verifying(&[fixture("ca_cert.pem")]).unwrap(),
                PolicyKind::Roots,
            ),
        ]
    }

    #[test]
    fn check_and_the_frame_agree_in_kind_for_each_policy() {
        assert_eq!(
            policies().len(),
            3,
            "one of each kind, or the loop proves nothing"
        );
        for (policy, kind) in policies() {
            let check = policy.check().unwrap();
            let frame = policy.policy_frame("localhost").unwrap();
            assert_eq!(kind_of(&check), kind, "{policy:?}");
            assert_eq!(frame.kind, kind, "{policy:?}");
            assert_eq!(
                policy.policy(log::Level::Debug).unwrap().kind(),
                kind,
                "{policy:?}"
            );
        }
    }

    /// What the browser checks against is what the proxy's policy resolved
    /// to: the same pins, the same anchors, in the same order.
    #[test]
    fn a_parsed_frame_gives_the_check_the_policy_resolved_to() {
        let pinned = ServerTls::pinning(&[CERT_PIN.to_string()]).unwrap();
        let frame = PolicyFrame::parse(&pinned.policy_frame("localhost").unwrap().bytes).unwrap();
        match frame.check() {
            Check::Pins(pins) => assert_eq!(pins, vec![CERT_PIN.parse().unwrap()]),
            Check::Insecure | Check::Roots(_) => panic!("not a pin check"),
        }

        let insecure = ServerTls::insecure();
        let frame = PolicyFrame::parse(&insecure.policy_frame("localhost").unwrap().bytes).unwrap();
        assert!(matches!(frame.check(), Check::Insecure));

        let pem = std::fs::read(fixture("ca_cert.pem")).unwrap();
        let cert = CertificateDer::from_pem_slice(&pem).unwrap();
        let mut expected = RootCertStore::empty();
        expected.add(cert).unwrap();
        let written =
            super::write("localhost", &FramePolicy::Roots(expected.roots.clone())).unwrap();
        match PolicyFrame::parse(&written.bytes).unwrap().check() {
            Check::Roots(store) => assert_eq!(store.roots, expected.roots),
            Check::Insecure | Check::Pins(_) => panic!("not a roots check"),
        }
    }
}
