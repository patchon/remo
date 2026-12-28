//! The licensing messages themselves (MS-RDPELE 2.2.2, over the preamble and
//! the BLOB of MS-RDPBCGR 2.2.1.12.1): what the server's are read into, and
//! what the client's are built from.
//!
//! Everything read here is the server's word and untrusted: a length is held
//! to the bytes there are before anything is taken by it, and a message that
//! does not hold what it says is an error naming the field, never its bytes.

use zeroize::Zeroizing;

use super::keys::{Keys, MAC_LEN, RANDOM_LEN};
use crate::error::RdpError;

/// `bMsgType` of the Licensing Preamble (MS-RDPBCGR 2.2.1.12.1.1).
pub(super) const LICENSE_REQUEST: u8 = 0x01;
pub(super) const PLATFORM_CHALLENGE: u8 = 0x02;
pub(super) const NEW_LICENSE: u8 = 0x03;
pub(super) const UPGRADE_LICENSE: u8 = 0x04;
const LICENSE_INFO: u8 = 0x12;
const NEW_LICENSE_REQUEST: u8 = 0x13;
const PLATFORM_CHALLENGE_RESPONSE: u8 = 0x15;
pub(super) const ERROR_ALERT: u8 = 0xFF;

/// The preamble's bVersion: PREAMBLE_VERSION_3_0, with
/// EXTENDED_ERROR_MSG_SUPPORTED, under which the server may say more of a
/// refusal.
const VERSION: u8 = 0x03 | 0x80;

/// `wBlobType` of a LICENSE_BINARY_BLOB (MS-RDPBCGR 2.2.1.12.1.2).
const BB_DATA_BLOB: u16 = 0x0001;
const BB_RANDOM_BLOB: u16 = 0x0002;
const BB_ENCRYPTED_DATA_BLOB: u16 = 0x0009;
const BB_CLIENT_USER_NAME_BLOB: u16 = 0x000F;
const BB_CLIENT_MACHINE_NAME_BLOB: u16 = 0x0010;

/// PreferredKeyExchangeAlg, the one there is (MS-RDPELE 2.2.2.2).
const KEY_EXCHANGE_ALG_RSA: u32 = 0x0000_0001;

/// The bytes of a Client Hardware Identification after its PlatformId
/// (2.2.2.3.1: Data1 to Data4).
pub(super) const HARDWARE_LEN: usize = 16;

/// The most entities a Scope List may name before it is no scope list: a
/// Microsoft server names one (2.2.2.1.2, note 7).
const MAX_SCOPES: u32 = 32;

/// The bytes of one message or structure, taken from the front.
pub(super) struct Reader<'a> {
    left: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self { left: bytes }
    }

    /// How many bytes are still to be read.
    pub(super) fn left(&self) -> usize {
        self.left.len()
    }

    pub(super) fn take(&mut self, len: usize, what: &str) -> Result<&'a [u8], RdpError> {
        let Some((taken, left)) = self.left.split_at_checked(len) else {
            return Err(short(what, len, self.left.len()));
        };
        self.left = left;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self, what: &str) -> Result<[u8; N], RdpError> {
        let have = self.left.len();
        let taken = self.take(N, what)?;
        taken.try_into().map_err(|_| short(what, N, have))
    }

    fn u16(&mut self, what: &str) -> Result<u16, RdpError> {
        self.array(what).map(u16::from_le_bytes)
    }

    pub(super) fn u32(&mut self, what: &str) -> Result<u32, RdpError> {
        self.array(what).map(u32::from_le_bytes)
    }

    /// Bytes behind a 32-bit count of them (PRODUCT_INFO, NEW_LICENSE_INFO).
    pub(super) fn counted(&mut self, what: &str) -> Result<&'a [u8], RdpError> {
        let len = self.u32(what)?;
        self.take(usize::try_from(len).unwrap_or(usize::MAX), what)
    }

    /// The data of a LICENSE_BINARY_BLOB. Its type is not read: "unused" in
    /// the server's encrypted ones, whose example says 0xF750 (MS-RDPELE
    /// notes 12 and 15), and in the rest the message says what a field is.
    pub(super) fn blob(&mut self, what: &str) -> Result<&'a [u8], RdpError> {
        self.u16(what)?;
        let len = self.u16(what)?;
        self.take(usize::from(len), what)
    }
}

fn short(what: &str, need: usize, have: usize) -> RdpError {
    RdpError::Protocol(format!(
        "licensing: {what} needs {need} bytes and the message has {have} left"
    ))
}

/// What a licence is for: the Product Information of a request (MS-RDPELE
/// 2.2.2.1.1), as the server spells it, which is what a stored licence is
/// found by (3.3.1.8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Product {
    /// `dwVersion`: the server's Windows version, major in the high half.
    pub(super) version: u32,
    /// `pbCompanyName`, UTF-16LE with its NUL.
    pub(super) company: Vec<u8>,
    /// `pbProductId`, UTF-16LE with its NUL: `A02`.
    pub(super) id: Vec<u8>,
}

/// A Server License Request (2.2.2.1), without its preamble.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct LicenseRequest {
    pub(super) server_random: [u8; RANDOM_LEN],
    pub(super) product: Product,
    /// The entities a licence may be from, each with its NUL
    /// (2.2.2.1.2): `microsoft.com`.
    pub(super) scopes: Vec<Vec<u8>>,
    /// The SERVER_CERTIFICATE, for `ServerKey::of`: read apart, since one
    /// that will not do has an answer of its own (3.3.5.1).
    pub(super) certificate: Vec<u8>,
}

impl LicenseRequest {
    pub(super) fn parse(body: &[u8]) -> Result<Self, RdpError> {
        let mut r = Reader::new(body);
        let server_random = r.array("the server's random")?;
        let product = Product {
            version: r.u32("the product's version")?,
            company: r.counted("the product's company")?.to_vec(),
            id: r.counted("the product's id")?.to_vec(),
        };
        r.blob("the key exchange list")?;
        let certificate = r.blob("the licensing certificate")?.to_vec();
        let count = r.u32("the scope list")?;
        if count > MAX_SCOPES {
            return Err(RdpError::Protocol(format!(
                "licensing: a scope list of {count} entities, more than {MAX_SCOPES}"
            )));
        }
        let mut scopes = Vec::new();
        for _ in 0..count {
            scopes.push(r.blob("a scope")?.to_vec());
        }
        Ok(Self {
            server_random,
            product,
            scopes,
            certificate,
        })
    }
}

/// What this client says of itself to a licence server.
pub(super) struct Device<'a> {
    /// The operating system and its vendor (MS-RDPELE 2.2.2.2).
    pub(super) platform: u32,
    /// What tells this client from every other (2.2.2.3.1).
    pub(super) hardware: &'a [u8; HARDWARE_LEN],
}

impl Device<'_> {
    /// CLIENT_HARDWARE_ID (2.2.2.3.1).
    fn hardware_id(&self) -> [u8; 4 + HARDWARE_LEN] {
        let mut out = [0; 4 + HARDWARE_LEN];
        out[..4].copy_from_slice(&self.platform.to_le_bytes());
        out[4..].copy_from_slice(self.hardware);
        out
    }
}

/// A message behind its preamble, whose wMsgSize counts the whole of it.
fn message(kind: u8, body: &[u8]) -> Result<Vec<u8>, RdpError> {
    let size = u16::try_from(body.len() + 4).map_err(|_| {
        RdpError::Protocol(format!(
            "licensing: an answer of {} bytes, more than a message holds",
            body.len()
        ))
    })?;
    let mut out = vec![kind, VERSION];
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(body);
    Ok(out)
}

fn write_blob(out: &mut Vec<u8>, kind: u16, data: &[u8]) -> Result<(), RdpError> {
    let len = u16::try_from(data.len()).map_err(|_| {
        RdpError::Protocol(format!(
            "licensing: a field of {} bytes, more than a BLOB holds",
            data.len()
        ))
    })?;
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(data);
    Ok(())
}

/// What a Client New License Request and a Client License Information begin
/// with (2.2.2.2, 2.2.2.3). `sealed` is the encrypted premaster secret.
fn opening(platform: u32, random: &[u8; RANDOM_LEN], sealed: &[u8]) -> Result<Vec<u8>, RdpError> {
    let mut out = KEY_EXCHANGE_ALG_RSA.to_le_bytes().to_vec();
    out.extend_from_slice(&platform.to_le_bytes());
    out.extend_from_slice(random);
    write_blob(&mut out, BB_RANDOM_BLOB, sealed)?;
    Ok(out)
}

/// A Client New License Request (2.2.2.2): this client holds no licence for
/// the product and asks for one. The names are in the server's record of
/// what it issues, in an ANSI character set, so what is outside ASCII, which
/// every such set has in common, goes as a question mark.
pub(super) fn new_license_request(
    device: &Device<'_>,
    random: &[u8; RANDOM_LEN],
    sealed: &[u8],
    user: &str,
    machine: &str,
) -> Result<Vec<u8>, RdpError> {
    let mut body = opening(device.platform, random, sealed)?;
    write_blob(&mut body, BB_CLIENT_USER_NAME_BLOB, &ansi(user))?;
    write_blob(&mut body, BB_CLIENT_MACHINE_NAME_BLOB, &ansi(machine))?;
    message(NEW_LICENSE_REQUEST, &body)
}

/// A name with its NUL, in the characters every ANSI set has.
fn ansi(name: &str) -> Vec<u8> {
    name.chars()
        .filter(|&c| c != '\0')
        .map(|c| u8::try_from(c).ok().filter(u8::is_ascii).unwrap_or(b'?'))
        .chain([0])
        .collect()
}

/// A Client License Information (2.2.2.3): the licence this client holds for
/// the product, and the hardware it was issued to.
pub(super) fn license_information(
    device: &Device<'_>,
    random: &[u8; RANDOM_LEN],
    sealed: &[u8],
    license: &[u8],
    keys: &Keys,
) -> Result<Vec<u8>, RdpError> {
    let hardware = device.hardware_id();
    let mut body = opening(device.platform, random, sealed)?;
    write_blob(&mut body, BB_DATA_BLOB, license)?;
    write_blob(&mut body, BB_ENCRYPTED_DATA_BLOB, &keys.crypt(&hardware))?;
    body.extend_from_slice(&keys.mac(&hardware));
    message(LICENSE_INFO, &body)
}

/// A LICENSE_ERROR_MESSAGE of this client's (MS-RDPBCGR 2.2.1.12.1.3), its
/// bbErrorInfo an empty BB_ERROR_BLOB.
pub(super) fn error_message(code: u32, transition: u32) -> Vec<u8> {
    const SIZE: u16 = 16;
    const BB_ERROR_BLOB: u16 = 0x0004;
    let mut out = vec![ERROR_ALERT, VERSION];
    out.extend_from_slice(&SIZE.to_le_bytes());
    out.extend_from_slice(&code.to_le_bytes());
    out.extend_from_slice(&transition.to_le_bytes());
    out.extend_from_slice(&BB_ERROR_BLOB.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// The challenge of a Server Platform Challenge (2.2.2.4), decrypted.
pub(super) fn platform_challenge(body: &[u8], keys: &Keys) -> Result<Zeroizing<Vec<u8>>, RdpError> {
    let mut r = Reader::new(body);
    r.u32("the platform challenge")?; // ConnectFlags, reserved
    let sealed = r.blob("the platform challenge")?;
    let mac = r.array::<MAC_LEN>("the platform challenge's MAC")?;
    keys.open(sealed, &mac, "platform challenge")
}

/// A Client Platform Challenge Response (2.2.2.5): the challenge given back
/// with what this client is (2.2.2.5.1), and its hardware, one MAC over both.
pub(super) fn platform_challenge_response(
    device: &Device<'_>,
    challenge: &[u8],
    keys: &Keys,
) -> Result<Vec<u8>, RdpError> {
    let mut answer = challenge_answer(challenge)?;
    let hardware = device.hardware_id();
    let mut body = Vec::new();
    write_blob(&mut body, BB_ENCRYPTED_DATA_BLOB, &keys.crypt(&answer))?;
    write_blob(&mut body, BB_ENCRYPTED_DATA_BLOB, &keys.crypt(&hardware))?;
    answer.extend_from_slice(&hardware);
    body.extend_from_slice(&keys.mac(&answer));
    message(PLATFORM_CHALLENGE_RESPONSE, &body)
}

/// PLATFORM_CHALLENGE_RESPONSE_DATA (2.2.2.5.1): OTHER_PLATFORMCHALLENGE_TYPE,
/// since a browser is none of the Windows kinds, and LICENSE_DETAIL_DETAIL,
/// which RDP 5.0 and later clients SHOULD say they take.
fn challenge_answer(challenge: &[u8]) -> Result<Zeroizing<Vec<u8>>, RdpError> {
    const VERSION: u16 = 0x0100;
    const OTHER_PLATFORMCHALLENGE_TYPE: u16 = 0xFF00;
    const LICENSE_DETAIL_DETAIL: u16 = 0x0003;
    let len = u16::try_from(challenge.len()).map_err(|_| {
        RdpError::Protocol(format!(
            "licensing: a platform challenge of {} bytes",
            challenge.len()
        ))
    })?;
    let mut out = Zeroizing::new(Vec::with_capacity(8 + challenge.len() + 4 + HARDWARE_LEN));
    for field in [
        VERSION,
        OTHER_PLATFORMCHALLENGE_TYPE,
        LICENSE_DETAIL_DETAIL,
        len,
    ] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(challenge);
    Ok(out)
}

/// The licence of a Server New License or a Server Upgrade License (2.2.2.6,
/// 2.2.2.7), decrypted, as the New License Information it comes in.
pub(super) fn issued(body: &[u8], keys: &Keys) -> Result<Zeroizing<Vec<u8>>, RdpError> {
    let mut r = Reader::new(body);
    let sealed = r.blob("the licence")?;
    let mac = r.array::<MAC_LEN>("the licence's MAC")?;
    keys.open(sealed, &mac, "licence")
}

/// A New License Information (2.2.2.6.1), read.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Issued {
    pub(super) product: Product,
    /// Who issued it, with its NUL.
    pub(super) scope: Vec<u8>,
    /// The licence, opaque to a client, which gives it back as it came.
    pub(super) license: Vec<u8>,
}

impl Issued {
    pub(super) fn parse(info: &[u8]) -> Result<Self, RdpError> {
        let mut r = Reader::new(info);
        let version = r.u32("the licence's version")?;
        let scope = r.counted("the licence's scope")?.to_vec();
        let company = r.counted("the licence's company")?.to_vec();
        let id = r.counted("the licence's product id")?.to_vec();
        let license = r.counted("the licence's data")?.to_vec();
        Ok(Self {
            product: Product {
                version,
                company,
                id,
            },
            scope,
            license,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// The messages of MS-RDPELE 4.1 to 4.5, which are "not generated as
    /// part of the same protocol run" (section 4), so their encrypted fields
    /// open under no key the examples give.
    const REQUEST: &[u8] = include_bytes!("spec/server_license_request.bin");
    const NEW_REQUEST: &[u8] = include_bytes!("spec/client_new_license_request.bin");
    const INFORMATION: &[u8] = include_bytes!("spec/client_license_information.bin");
    const CHALLENGE: &[u8] = include_bytes!("spec/server_platform_challenge.bin");
    const RESPONSE: &[u8] = include_bytes!("spec/client_platform_challenge_response.bin");

    /// PlatformId and hardware as 4.5's decrypted example has them.
    const PLATFORM: u32 = 0x0000_0002;
    const HARDWARE: [u8; HARDWARE_LEN] = [
        0xf1, 0x59, 0x87, 0x3e, 0xc9, 0xd8, 0x98, 0xaf, 0x24, 0x02, 0xf8, 0xf3, 0x29, 0x3a, 0xf0,
        0x26,
    ];
    const DEVICE: Device<'static> = Device {
        platform: PLATFORM,
        hardware: &HARDWARE,
    };

    fn keys() -> Keys {
        Keys::derive(&[1; 48], &[2; 32], &[3; 32])
    }

    fn utf16z(text: &str) -> Vec<u8> {
        text.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    fn product() -> Product {
        Product {
            version: 0x0006_0000,
            company: utf16z("Microsoft Corporation"),
            id: utf16z("A02"),
        }
    }

    #[test]
    fn the_specifications_request_is_read_whole() {
        let request = LicenseRequest::parse(&REQUEST[4..]).unwrap();
        assert_eq!(request.server_random[..4], [0x84, 0xef, 0xae, 0x20]);
        assert_eq!(request.server_random[28..], [0xc2, 0x3c, 0x3f, 0x61]);
        assert_eq!(request.product, product());
        assert_eq!(request.scopes, [b"microsoft.com\0"]);
        assert_eq!(request.certificate, REQUEST[0x70..0x70 + 0x0812]);
    }

    #[test]
    fn a_request_for_a_new_licence_is_the_specifications_byte_for_byte() {
        let random: [u8; 32] = NEW_REQUEST[12..44].try_into().unwrap();
        let sealed = &NEW_REQUEST[0x30..0x30 + 0x108];
        let device = Device {
            platform: 0x0401_0000,
            hardware: &HARDWARE,
        };
        assert_eq!(
            new_license_request(&device, &random, sealed, "Administrator", "RODENT").unwrap(),
            NEW_REQUEST
        );
    }

    #[test]
    fn a_name_goes_in_the_characters_every_ansi_set_has() {
        for (name, sent) in [
            ("alice", &b"alice\0"[..]),
            ("", b"\0"),
            ("\u{e5}sa@desk", b"?sa@desk\0"),
            ("a\0b", b"ab\0"),
        ] {
            assert_eq!(ansi(name), sent, "{name:?}");
        }
    }

    #[test]
    fn a_licence_is_given_back_as_the_specification_has_it() {
        let random: [u8; 32] = INFORMATION[12..44].try_into().unwrap();
        let sealed = &INFORMATION[0x30..0x30 + 0x108];
        let at = 0x30 + 0x108;
        let len = usize::from(u16::from_le_bytes([
            INFORMATION[at + 2],
            INFORMATION[at + 3],
        ]));
        let license = &INFORMATION[at + 4..at + 4 + len];
        let device = Device {
            platform: u32::from_le_bytes(INFORMATION[8..12].try_into().unwrap()),
            hardware: &HARDWARE,
        };
        let keys = keys();
        let built = license_information(&device, &random, sealed, license, &keys).unwrap();
        // All but the hardware's encrypted octets and the MAC, which no key
        // the examples give makes.
        let hardware = at + 4 + len;
        assert_eq!(built.len(), INFORMATION.len());
        assert_eq!(built[..hardware], INFORMATION[..hardware]);
        assert_eq!(built[hardware + 2..hardware + 4], [20, 0]);
        let id = keys.crypt(&built[hardware + 4..hardware + 24]);
        assert_eq!(id[..4], INFORMATION[8..12]);
        assert_eq!(id[4..], HARDWARE);
        assert_eq!(built[hardware + 24..], keys.mac(&id));
    }

    #[test]
    fn the_specifications_challenge_is_found_and_its_mac_held_to() {
        // Under any key but its own the MAC is what fails, so the field and
        // the MAC were both found where they are.
        let error = platform_challenge(&CHALLENGE[4..], &keys()).unwrap_err();
        assert!(error.to_string().contains("MAC"), "{error}");
        assert!(
            platform_challenge(&CHALLENGE[4..CHALLENGE.len() - 1], &keys())
                .unwrap_err()
                .to_string()
                .contains("needs 16 bytes and the message has 15 left")
        );

        let keys = keys();
        let mut body = vec![0xFF; 4];
        write_blob(&mut body, 0xF750, &keys.crypt(b"TEST")).unwrap();
        body.extend_from_slice(&keys.mac(b"TEST"));
        assert_eq!(*platform_challenge(&body, &keys).unwrap(), b"TEST");
    }

    #[test]
    fn a_challenge_is_answered_in_the_specifications_shape() {
        let keys = keys();
        let challenge = utf16z("TEST");
        let built = platform_challenge_response(&DEVICE, &challenge, &keys).unwrap();
        assert_eq!(built.len(), RESPONSE.len());
        assert_eq!(built[..4], RESPONSE[..4], "the preamble");
        // The lengths of the two BLOBs, whose types a server ignores.
        assert_eq!(built[6..8], RESPONSE[6..8]);
        assert_eq!(built[28..30], RESPONSE[28..30]);

        let answer = keys.crypt(&built[8..26]);
        // 4.5's own, but for its client type, which is Windows', and its
        // version, which the example prints the other way round.
        assert_eq!(
            answer[..8],
            [0x00, 0x01, 0x00, 0xFF, 0x03, 0x00, 0x0a, 0x00]
        );
        assert_eq!(answer[8..], challenge);
        let hardware = keys.crypt(&built[30..50]);
        assert_eq!(hardware[..4], PLATFORM.to_le_bytes());
        assert_eq!(hardware[4..], HARDWARE);
        assert_eq!(built[50..], keys.mac(&[answer, hardware].concat()));
    }

    /// A New License Information (2.2.2.6.1), its fields in the order the
    /// decrypted example of 4.6 has them.
    fn info(product: &Product, scope: &[u8], license: &[u8]) -> Vec<u8> {
        let mut out = product.version.to_le_bytes().to_vec();
        for field in [scope, &product.company, &product.id, license] {
            out.extend_from_slice(&u32::try_from(field.len()).unwrap().to_le_bytes());
            out.extend_from_slice(field);
        }
        out
    }

    #[test]
    fn a_licence_issued_is_read_and_held_to_its_mac() {
        let keys = keys();
        let info = info(&product(), b"microsoft.com\0", b"the licence");
        let mut body = Vec::new();
        write_blob(&mut body, BB_ENCRYPTED_DATA_BLOB, &keys.crypt(&info)).unwrap();
        body.extend_from_slice(&keys.mac(&info));
        let plain = issued(&body, &keys).unwrap();
        assert_eq!(*plain, info);
        let issued_to = Issued::parse(&plain).unwrap();
        assert_eq!(issued_to.product, product());
        assert_eq!(issued_to.scope, b"microsoft.com\0");
        assert_eq!(issued_to.license, b"the licence");

        let last = body.len() - 1;
        body[last] ^= 1;
        assert!(issued(&body, &keys).is_err());
    }

    #[test]
    fn a_scope_list_past_its_bound_is_refused_unread() {
        let mut body = REQUEST[4..].to_vec();
        let count = body.len() - 22;
        body[count..count + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        let error = LicenseRequest::parse(&body).unwrap_err().to_string();
        assert!(
            error.contains("a scope list of 4294967295 entities"),
            "{error}"
        );
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..600)) {
            let keys = keys();
            let _ = LicenseRequest::parse(&bytes);
            let _ = platform_challenge(&bytes, &keys);
            let _ = issued(&bytes, &keys);
            let _ = Issued::parse(&bytes);
        }

        #[test]
        fn a_licence_issued_reads_as_it_was_built(
            version in any::<u32>(),
            fields in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..80), 4),
        ) {
            let product = Product {
                version,
                company: fields[0].clone(),
                id: fields[1].clone(),
            };
            let built = info(&product, &fields[2], &fields[3]);
            let issued = Issued::parse(&built).unwrap();
            prop_assert_eq!(&issued.product, &product);
            prop_assert_eq!(&issued.scope, &fields[2]);
            prop_assert_eq!(&issued.license, &fields[3]);
            for cut in 0..built.len() {
                prop_assert!(Issued::parse(&built[..cut]).is_err());
            }
        }

        #[test]
        fn a_request_cut_short_is_refused(cut in any::<prop::sample::Index>()) {
            let body = &REQUEST[4..];
            prop_assert!(LicenseRequest::parse(&body[..cut.index(body.len())]).is_err());
        }
    }
}
