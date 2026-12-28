//! The licensing phase of the login (MS-RDPELE): this client's end of it.
//!
//! Most servers end it in one message, STATUS_VALID_CLIENT, and need nothing
//! of the client: a Windows computer that is no session host, GNOME Remote
//! Desktop, xrdp. A Remote Desktop Session Host asks for a client access
//! licence instead: it sends a Server License Request, the client answers
//! with the licence it holds or asks for one, answers a Platform Challenge,
//! and gets a licence, or the server's word that it needs none (1.3.3).
//!
//! [`Licensing`] is that exchange with no I/O of its own: a licensing PDU in,
//! a [`Step`] out. `wire` reads and builds the messages, `keys` is the
//! cryptography they are made with, `certificate` the key a server sends for
//! it.
//!
//! What a licence and the hardware identification say is this device's
//! identity to a licence server, so neither is logged, and the types that
//! hold them print their lengths alone.

mod certificate;
mod keys;
mod wire;

use std::fmt;

use zeroize::Zeroizing;

use self::certificate::ServerKey;
use self::keys::{Keys, PREMASTER_LEN, RANDOM_LEN};
use self::wire::{
    Device, Issued, LicenseRequest, ERROR_ALERT, HARDWARE_LEN, LICENSE_REQUEST, NEW_LICENSE,
    PLATFORM_CHALLENGE, UPGRADE_LICENSE,
};
use crate::error::RdpError;
use crate::protocol::sec::SEC_LICENSE_PKT;

/// `ERROR_CODE` STATUS_VALID_CLIENT in a Licensing Error Message
/// (MS-RDPBCGR 2.2.1.12.1.3): the server is saying no licence is needed and
/// the connection sequence continues. It arrives as an *error* PDU, which is
/// why the licensing phase treats this one code as success.
pub const STATUS_VALID_CLIENT: u32 = 0x0000_0007;

/// The one error this client has to say (MS-RDPELE 3.3.5.1).
const ERR_INVALID_SERVER_CERTIFICATE: u32 = 0x0000_0001;

// LICENSE_ERROR_MESSAGE.dwStateTransition: the values are listed in
// MS-RDPBCGR 2.2.1.12.1.3 and what they mean in MS-RDPELE 3.1.5.3.
const ST_TOTAL_ABORT: u32 = 0x0000_0001;
const ST_NO_TRANSITION: u32 = 0x0000_0002;
const ST_RESET_PHASE_TO_START: u32 = 0x0000_0003;
const ST_RESEND_LAST_MESSAGE: u32 = 0x0000_0004;

/// PlatformId (MS-RDPELE 2.2.2.2): CLIENT_OS_ID_WINNT_POST_100, the system
/// the client's General Capability Set announces too (`caps.rs`), with no
/// vendor and no build. The vendors the specification names are Microsoft and
/// Citrix, and this client is neither's.
const PLATFORM_ID: u32 = 0x0800_0000;

/// How often a server may ask for the last message again, or for the whole
/// exchange, before the login gives up: the specification names no number,
/// and a server that never stops asking would hold the login for ever.
const MAX_REPEATS: u8 = 3;

/// How many licences a frontend keeps ([`License::kept_with`]): one for each
/// product and issuer, so for each company whose session hosts this device
/// signs in to and each version of Windows Server they run. This client's own
/// number, the specification naming none.
pub const MAX_LICENSES: usize = 16;

/// What this client is to a licence server, which knows a device by it
/// (MS-RDPELE 2.2.2.3.1).
///
/// A licence server hands a device its licence once and finds it again by
/// `hardware`, so it must be the same at the next connection: a client that
/// made it up anew each time would use a licence up each time.
#[derive(Clone, PartialEq, Eq)]
pub struct LicenseDevice {
    /// The 16 bytes that tell this device from every other.
    pub hardware: [u8; HARDWARE_LEN],
    /// The name the licence server lists its licence under.
    pub name: String,
}

/// The name alone: the hardware's bytes are this device's identity.
impl fmt::Debug for LicenseDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LicenseDevice")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// A licence a server issued to this device: the New License Information it
/// came in (MS-RDPELE 2.2.2.6.1), which says what it is for as well as what
/// it is. A frontend keeps it as the bytes it is and hands it to the next
/// login; [`kept_with`](Self::kept_with) says which others it keeps.
#[derive(Clone, PartialEq, Eq)]
pub struct License(Vec<u8>);

impl License {
    /// A licence out of a frontend's store. `None` for bytes that are none,
    /// which a store that something else wrote to can hold.
    pub fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        Issued::parse(&bytes).ok()?;
        Some(Self(bytes))
    }

    /// What a frontend stores.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// The licences to keep once `self` was issued, of the ones `held`: it
    /// "replaces the binary data of any previously held CAL" for its product
    /// and issuer (3.3.5.6), and of the others the [`MAX_LICENSES`] issued
    /// last stay, since any server signed in to can issue one. The one
    /// issued last is last.
    #[must_use]
    pub fn kept_with(self, held: Vec<Self>) -> Vec<Self> {
        let mut kept: Vec<Self> = held
            .into_iter()
            .filter(|old| !old.is_for_the_same(&self))
            .collect();
        kept.push(self);
        kept.drain(..kept.len().saturating_sub(MAX_LICENSES));
        kept
    }

    /// Whether the two are for one product and one issuer.
    fn is_for_the_same(&self, other: &Self) -> bool {
        match (Issued::parse(&self.0), Issued::parse(&other.0)) {
            (Ok(a), Ok(b)) => a.product == b.product && a.scope == b.scope,
            _ => false,
        }
    }

    /// The licence itself, if it is one for what `request` asks about: its
    /// product, and one of the issuers it takes (3.3.1.8).
    fn matching(&self, request: &LicenseRequest) -> Option<Vec<u8>> {
        Issued::parse(&self.0)
            .ok()
            .filter(|held| held.product == request.product && request.scopes.contains(&held.scope))
            .map(|held| held.license)
    }
}

/// Its length alone.
impl fmt::Debug for License {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "License({} bytes)", self.0.len())
    }
}

/// What a frontend hears of a login's licensing
/// (`LoginOptions::license_sink`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LicenseNews {
    /// The server asks for a licence and is about to be told this device's
    /// identity: the moment for a frontend that made it up to keep it. Said
    /// once a login, before anything of the device is sent.
    Asked,
    /// The server issued this licence.
    Issued(License),
}

/// What a licensing PDU calls for.
#[derive(Debug)]
pub enum Step {
    /// Nothing: read on.
    Wait,
    /// Send this licensing message and read on.
    Answer(Vec<u8>),
    /// The server lets this client in: a Demand Active follows. With the
    /// licence it issued, if it issued one, for the frontend to keep.
    Done(Option<License>),
    /// The exchange is over and the login with it. The server is owed this
    /// message first.
    Refuse(Vec<u8>, RdpError),
}

/// Where the exchange stands (MS-RDPELE 3.3.1.11).
enum State {
    /// "Client Licensing Await".
    Await,
    /// "Client Process Licensing", with the keys of this exchange.
    Process(Keys),
    /// "Client Licensing Completed".
    Completed,
}

/// Where the exchange's random bytes come from: the platform, or a test.
type Random = fn(&mut [u8]) -> Result<(), RdpError>;

/// This client's end of one login's licensing.
pub struct Licensing<'a> {
    device: Option<&'a LicenseDevice>,
    held: &'a [License],
    user: &'a str,
    random: Random,
    state: State,
    /// The message sent last, for a server that asks for it again.
    last: Option<Vec<u8>>,
    repeats: u8,
}

impl<'a> Licensing<'a> {
    /// `user` is who signs in, for the licence server's own record, and
    /// `held` the licences this device was issued before. With no `device` a
    /// server that asks for a licence is refused, since nothing could be told
    /// it that would be true at the next connection.
    pub fn new(device: Option<&'a LicenseDevice>, held: &'a [License], user: &'a str) -> Self {
        Self {
            device,
            held,
            user,
            random: |bytes| {
                getrandom::fill(bytes)
                    .map_err(|e| RdpError::Crypto(format!("getrandom failed: {e}")))
            },
            state: State::Await,
            last: None,
            repeats: 0,
        }
    }

    /// Reads one licensing PDU, its security header taken off.
    ///
    /// # Errors
    ///
    /// The licensing phase has nowhere left to go and the login ends: the
    /// server refused this client, or sent a message that is malformed, not
    /// one of the protocol's or not the one that comes next, after each of
    /// which the client MUST disconnect (MS-RDPELE 3.3.5.8, 3.3.5.9).
    pub fn receive(&mut self, pdu: &[u8]) -> Result<Step, RdpError> {
        let (kind, body) = preamble(pdu)?;
        match kind {
            ERROR_ALERT => self.error_alert(body),
            LICENSE_REQUEST if matches!(self.state, State::Await) => self.request(body),
            PLATFORM_CHALLENGE => {
                let State::Process(keys) = &self.state else {
                    return Err(self.out_of_sequence(kind));
                };
                let challenge = wire::platform_challenge(body, keys)?;
                let answer =
                    wire::platform_challenge_response(&self.wire_device()?, &challenge, keys)?;
                log::debug!("[lic] answering the server's platform challenge");
                Ok(self.answer(answer))
            }
            NEW_LICENSE | UPGRADE_LICENSE => {
                let State::Process(keys) = &self.state else {
                    return Err(self.out_of_sequence(kind));
                };
                let info = wire::issued(body, keys)?.to_vec();
                let size = Issued::parse(&info)?.license.len();
                log::info!(
                    "[lic] the server {} this client a licence of {size} bytes",
                    if kind == NEW_LICENSE {
                        "issued"
                    } else {
                        "gave back or renewed"
                    }
                );
                self.state = State::Completed;
                Ok(Step::Done(Some(License(info))))
            }
            _ => Err(self.out_of_sequence(kind)),
        }
    }

    /// A Server License Request (3.3.5.1): asked for a licence.
    fn request(&mut self, body: &[u8]) -> Result<Step, RdpError> {
        let request = LicenseRequest::parse(body)?;
        log::debug!(
            "[lic] the server asks for a licence, for version {}.{} of its product",
            request.product.version >> 16,
            request.product.version & 0xFFFF
        );
        let key = match ServerKey::of(&request.certificate) {
            Ok(key) => key,
            Err(error) => {
                return Ok(Step::Refuse(
                    wire::error_message(ERR_INVALID_SERVER_CERTIFICATE, ST_TOTAL_ABORT),
                    error,
                ))
            }
        };
        let device = self.wire_device()?;
        let mut client_random = [0; RANDOM_LEN];
        let mut premaster = Zeroizing::new([0; PREMASTER_LEN]);
        (self.random)(&mut client_random)?;
        (self.random)(&mut premaster[..])?;
        let sealed = keys::encrypt_premaster(&premaster, &key.modulus, key.exponent)?;
        let keys = Keys::derive(&premaster, &client_random, &request.server_random);
        let held = self.held.iter().find_map(|l| l.matching(&request));
        let answer = match &held {
            Some(license) => {
                wire::license_information(&device, &client_random, &sealed, license, &keys)?
            }
            None => {
                let name = self.device.map_or("", |device| &device.name);
                wire::new_license_request(&device, &client_random, &sealed, self.user, name)?
            }
        };
        log::debug!(
            "[lic] {}, with the {}-bit key of {} certificate",
            if held.is_some() {
                "giving the server the licence it issued before"
            } else {
                "asking the server for a licence"
            },
            key.modulus.len() * 8,
            key.kind
        );
        self.state = State::Process(keys);
        Ok(self.answer(answer))
    }

    fn wire_device(&self) -> Result<Device<'a>, RdpError> {
        let device = self.device.ok_or_else(|| {
            RdpError::Protocol(
                "licensing: the server asks for a licence and this login has no device to ask for one with"
                    .into(),
            )
        })?;
        Ok(Device {
            platform: PLATFORM_ID,
            hardware: &device.hardware,
        })
    }

    fn answer(&mut self, message: Vec<u8>) -> Step {
        self.last = Some(message.clone());
        Step::Answer(message)
    }

    fn out_of_sequence(&self, kind: u8) -> RdpError {
        let state = match self.state {
            State::Await => "a request for a licence",
            State::Process(_) => "an answer about a licence",
            State::Completed => "nothing more",
        };
        RdpError::Protocol(format!(
            "licensing: the server sent message type 0x{kind:02x} where {state} comes"
        ))
    }

    /// Reads a LICENSE_ERROR_MESSAGE (MS-RDPELE 2.2.2.8, laid out in
    /// MS-RDPBCGR 2.2.1.12.1.3): dwErrorCode, dwStateTransition and what more
    /// the server has to say, which is not read.
    fn error_alert(&mut self, body: &[u8]) -> Result<Step, RdpError> {
        let mut r = wire::Reader::new(body);
        let code = r.u32("the error message")?;
        if code == STATUS_VALID_CLIENT {
            self.state = State::Completed;
            return Ok(Step::Done(None));
        }
        let transition = r.u32("the error message")?;
        let failed = |why: &str| {
            RdpError::Protocol(format!(
                "licensing failed: dwErrorCode=0x{code:08x} dwStateTransition=0x{transition:08x}{why}"
            ))
        };
        // dwStateTransition, not dwErrorCode, says whether the login can go on.
        match transition {
            // The server reports a problem but changes no state of its own
            // (3.1.5.3) and goes on to the Demand Active, as one reporting
            // ERR_NO_LICENSE_SERVER does; ending the login here would break a
            // session that works.
            ST_NO_TRANSITION => {
                log::warn!(
                    "[lic] server error alert dwErrorCode=0x{code:08x} dwStateTransition=0x{transition:08x}, licensing continues"
                );
                Ok(Step::Wait)
            }
            ST_RESET_PHASE_TO_START | ST_RESEND_LAST_MESSAGE => {
                self.repeats += 1;
                if self.repeats > MAX_REPEATS {
                    return Err(failed(", asked for too often"));
                }
                log::warn!(
                    "[lic] server error alert dwErrorCode=0x{code:08x} dwStateTransition=0x{transition:08x}, starting that part again"
                );
                if transition == ST_RESET_PHASE_TO_START {
                    self.state = State::Await;
                    self.last = None;
                    return Ok(Step::Wait);
                }
                match &self.last {
                    Some(last) => Ok(Step::Answer(last.clone())),
                    None => Err(failed(", with no message to send again")),
                }
            }
            // ST_TOTAL_ABORT, or a transition no spec section names: the
            // phase cannot go on, so fail rather than wait for a Demand
            // Active.
            _ => {
                if transition != ST_TOTAL_ABORT {
                    log::warn!(
                        "[lic] dwStateTransition=0x{transition:08x} is not one of MS-RDPELE 3.1.5.3, treating it as ST_TOTAL_ABORT"
                    );
                }
                Err(failed(""))
            }
        }
    }
}

/// Whether `user_data`, a PDU of the I/O channel, is a licensing PDU: one
/// whose TS_SECURITY_HEADER (MS-RDPBCGR 2.2.8.1.1.2.1) sets SEC_LICENSE_PKT,
/// as 2.2.1.12 requires, whatever other flags it sets. A share control PDU
/// has no security header here, and its first two bytes are a totalLength
/// that can have the same bit set; its next two are a pduType carrying
/// TS_PROTOCOL_VERSION (2.2.8.1.1.1.1), where a security header has flagsHi,
/// which licensing leaves zero (CL-13).
pub(crate) fn is_licensing_pdu(user_data: &[u8]) -> bool {
    let Some(&[f0, f1]) = user_data.get(..2) else {
        return false;
    };
    let share_type = user_data
        .get(2..4)
        .is_some_and(|t| u16::from_le_bytes([t[0], t[1]]) & 0xFFF0 == 0x0010);
    u16::from_le_bytes([f0, f1]) & SEC_LICENSE_PKT != 0 && !share_type
}

/// A licensing message of this client's as it goes on the I/O channel: behind
/// a basic security header with SEC_LICENSE_PKT (MS-RDPELE 2.2.2).
pub(crate) fn secured(message: &[u8]) -> Vec<u8> {
    let mut out = u32::from(SEC_LICENSE_PKT).to_le_bytes().to_vec();
    out.extend_from_slice(message);
    out
}

/// How much of `user_data` a trace dump shows when it is a licensing message:
/// its two headers. `None` for any other PDU and for an error message, which
/// holds two numbers and is what a refused login is read by.
pub(crate) fn shown_of(user_data: &[u8]) -> Option<usize> {
    let headers = user_data.first_chunk::<8>()?;
    (is_licensing_pdu(user_data) && headers[2..4] == [0, 0] && headers[4] != ERROR_ALERT)
        .then_some(headers.len())
}

/// The type and the body of a licensing PDU, behind its Licensing Preamble
/// (MS-RDPBCGR 2.2.1.12.1.1). bVersion and wMsgSize are read, not trusted: the
/// message's own fields say where it ends.
fn preamble(pdu: &[u8]) -> Result<(u8, &[u8]), RdpError> {
    let Some((&[kind, version, low, high], body)) = pdu.split_first_chunk() else {
        return Err(RdpError::Protocol(format!(
            "licensing: a PDU of {} bytes, too short for its preamble",
            pdu.len()
        )));
    };
    let version = version & 0x0F;
    if version != 0x02 && version != 0x03 {
        log::warn!(
            "[lic] preamble bVersion 0x{version:02x} is neither PREAMBLE_VERSION_2_0 nor 3_0"
        );
    }
    let size = usize::from(u16::from_le_bytes([low, high]));
    if size != pdu.len() {
        log::warn!(
            "[lic] preamble wMsgSize {size} but the PDU holds {} bytes",
            pdu.len()
        );
    }
    Ok((kind, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const REQUEST: &[u8] = include_bytes!("spec/server_license_request.bin");

    fn device() -> LicenseDevice {
        LicenseDevice {
            hardware: *b"0123456789abcdef",
            name: "remo".into(),
        }
    }

    /// The exchange with random bytes a test knows: 7, all of them.
    fn licensing(device: &LicenseDevice) -> Licensing<'_> {
        Licensing {
            random: |bytes| {
                bytes.fill(7);
                Ok(())
            },
            ..Licensing::new(Some(device), &[], "alice")
        }
    }

    /// The keys the server of the specification's request makes of it.
    fn server_keys() -> Keys {
        Keys::derive(&[7; 48], &[7; 32], REQUEST[4..36].try_into().unwrap())
    }

    /// A server's message whose one encrypted field is `plain`, after `lead`.
    fn sealed(kind: u8, lead: &[u8], plain: &[u8]) -> Vec<u8> {
        let keys = server_keys();
        let mut body = lead.to_vec();
        body.extend_from_slice(&[9, 0]);
        body.extend_from_slice(&u16::try_from(plain.len()).unwrap().to_le_bytes());
        body.extend_from_slice(&keys.crypt(plain));
        body.extend_from_slice(&keys.mac(plain));
        pdu(kind, &body)
    }

    fn pdu(kind: u8, body: &[u8]) -> Vec<u8> {
        let size = u16::try_from(body.len() + 4).unwrap();
        [&[kind, 0x03], &size.to_le_bytes()[..], body].concat()
    }

    fn challenge() -> Vec<u8> {
        sealed(PLATFORM_CHALLENGE, &[0xFF; 4], b"TEST")
    }

    fn licence(kind: u8) -> Vec<u8> {
        let mut info = 0x000A_0000u32.to_le_bytes().to_vec();
        for field in [&b"microsoft.com\0"[..], b"M\0\0\0", b"A\0\0\0", b"licence"] {
            info.extend_from_slice(&u32::try_from(field.len()).unwrap().to_le_bytes());
            info.extend_from_slice(field);
        }
        sealed(kind, &[], &info)
    }

    /// A LICENSE_ERROR_MESSAGE with an empty bbErrorInfo.
    fn alert(code: u32, transition: u32) -> Vec<u8> {
        wire::error_message(code, transition)
    }

    fn answer(step: Step) -> Vec<u8> {
        match step {
            Step::Answer(message) => message,
            other => panic!("no answer: {other:?}"),
        }
    }

    fn warnings() -> Vec<String> {
        crate::test_log::records()
            .into_iter()
            .filter(|(level, _)| *level == log::Level::Warn)
            .map(|(_, message)| message)
            .collect()
    }

    #[test]
    fn a_server_that_needs_no_licence_ends_it_at_once() {
        let mut l = Licensing::new(None, &[], "alice");
        let step = l.receive(&alert(STATUS_VALID_CLIENT, ST_NO_TRANSITION));
        assert!(matches!(step, Ok(Step::Done(None))));
    }

    #[test]
    fn a_session_host_is_asked_answered_and_gives_a_licence() {
        for kind in [NEW_LICENSE, UPGRADE_LICENSE] {
            let device = device();
            let mut l = licensing(&device);
            let request = answer(l.receive(REQUEST).unwrap());
            assert_eq!(request[0], 0x13, "a Client New License Request");
            assert_eq!(request[8..12], PLATFORM_ID.to_le_bytes());
            assert_eq!(request[12..44], [7; 32]);
            assert!(request.ends_with(b"\x0f\x00\x06\x00alice\0\x10\x00\x05\x00remo\0"));

            let response = answer(l.receive(&challenge()).unwrap());
            assert_eq!(response[0], 0x15, "a Client Platform Challenge Response");
            let hardware = server_keys().crypt(&response[response.len() - 36..][..20]);
            assert_eq!(hardware[..4], PLATFORM_ID.to_le_bytes());
            assert_eq!(hardware[4..], device.hardware);

            assert!(matches!(l.receive(&licence(kind)), Ok(Step::Done(Some(_)))));
        }
    }

    /// What the server of the specification's request issues, for its product.
    fn held(version: u32, scope: &[u8]) -> License {
        let info = crate::testing::license_information(version, scope, b"the licence");
        License::from_bytes(info).unwrap()
    }

    /// MS-RDPELE 3.3.5.1: a client holding a licence for the product MUST
    /// answer with it, and one that does not MUST ask for one.
    #[test]
    fn a_licence_held_for_the_product_is_given_back_and_no_other_is() {
        let device = device();
        let theirs = held(0x0006_0000, b"microsoft.com\0");
        for (held, given) in [
            (vec![theirs.clone()], true),
            (vec![held(0x0006_0001, b"microsoft.com\0"), theirs], true),
            (vec![held(0x0006_0001, b"microsoft.com\0")], false),
            (vec![held(0x0006_0000, b"example.net\0")], false),
        ] {
            let mut l = licensing(&device);
            l.held = &held;
            let answer = answer(l.receive(REQUEST).unwrap());
            assert_eq!(answer[0], if given { 0x12 } else { 0x13 });
            let licence = b"\x01\0\x0b\0the licence";
            assert_eq!(answer.windows(15).any(|w| w == licence), given);
            // And the exchange goes on as it does without one.
            assert_eq!(
                super::tests::answer(l.receive(&challenge()).unwrap())[0],
                0x15
            );
        }
    }

    #[test]
    fn a_licence_comes_out_to_be_kept_as_it_was_issued() {
        let device = device();
        let mut l = licensing(&device);
        answer(l.receive(REQUEST).unwrap());
        let Step::Done(Some(kept)) = l.receive(&licence(NEW_LICENSE)).unwrap() else {
            panic!("no licence");
        };
        assert_eq!(
            License::from_bytes(kept.as_bytes().to_vec()).as_ref(),
            Some(&kept)
        );
        assert_eq!(
            format!("{kept:?}"),
            format!("License({} bytes)", kept.as_bytes().len())
        );
        assert_eq!(License::from_bytes(b"no licence".to_vec()), None);
        let theirs = held(0x0006_0000, b"microsoft.com\0");
        assert!(kept.is_for_the_same(&kept) && !kept.is_for_the_same(&theirs));
    }

    /// 3.3.5.6: a licence takes the place of the one held for its product and
    /// issuer, and of no other; past the bound the oldest goes.
    #[test]
    fn a_new_licence_replaces_the_one_for_its_product_alone() {
        let (a, b) = (held(1, b"a\0"), held(2, b"a\0"));
        let other_issuer = held(1, b"b\0");
        let mut newer = a.as_bytes().to_vec();
        *newer.last_mut().unwrap() ^= 1;
        let newer = License::from_bytes(newer).unwrap();
        assert_eq!(
            newer
                .clone()
                .kept_with(vec![a.clone(), b.clone(), other_issuer.clone()]),
            [b, other_issuer, newer]
        );
        assert_eq!(a.clone().kept_with(Vec::new()), [a]);

        let many = |n: u32| (0..n).map(|v| held(v, b"a\0")).collect::<Vec<_>>();
        let full = u32::try_from(MAX_LICENSES).unwrap();
        let kept = held(full, b"a\0").kept_with(many(full));
        assert_eq!(kept, many(full + 1)[1..]);
    }

    /// A server whose licensing lets the client in without one ends the
    /// exchange wherever it is (MS-RDPELE 3.2.5.2).
    #[test]
    fn a_server_may_let_the_client_in_at_any_step() {
        let device = device();
        let valid = alert(STATUS_VALID_CLIENT, ST_NO_TRANSITION);
        for steps in [vec![], vec![challenge()]] {
            let mut l = licensing(&device);
            answer(l.receive(REQUEST).unwrap());
            for step in steps {
                answer(l.receive(&step).unwrap());
            }
            assert!(matches!(l.receive(&valid), Ok(Step::Done(None))));
        }
    }

    #[test]
    fn a_certificate_with_no_key_is_refused_and_the_server_told() {
        let device = device();
        let mut request = REQUEST.to_vec();
        request[0x70] = 9;
        match licensing(&device).receive(&request).unwrap() {
            Step::Refuse(message, error) => {
                assert_eq!(
                    message,
                    [0xFF, 0x83, 16, 0, 1, 0, 0, 0, 1, 0, 0, 0, 4, 0, 0, 0]
                );
                assert!(error.to_string().ends_with("its version is 9"), "{error}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_login_with_no_device_is_not_licensed_under_a_made_up_one() {
        let error = Licensing::new(None, &[], "alice")
            .receive(REQUEST)
            .unwrap_err();
        assert!(error.to_string().contains("no device"), "{error}");
    }

    /// MS-RDPELE 3.3.5.8: the client MUST disconnect.
    #[test]
    fn a_message_out_of_its_turn_or_of_no_known_type_ends_the_login() {
        let device = device();
        let error = |l: &mut Licensing<'_>, pdu: &[u8]| l.receive(pdu).unwrap_err().to_string();

        let mut l = licensing(&device);
        for early in [challenge(), licence(NEW_LICENSE), pdu(0x55, &[0; 8])] {
            let said = error(&mut l, &early);
            assert!(
                said.ends_with("where a request for a licence comes"),
                "{said}"
            );
        }
        answer(l.receive(REQUEST).unwrap());
        let said = error(&mut l, REQUEST);
        assert_eq!(
            said,
            "Protocol error: licensing: the server sent message type 0x01 where an answer about a licence comes"
        );
        l.receive(&licence(NEW_LICENSE)).unwrap();
        assert!(error(&mut l, &challenge()).ends_with("where nothing more comes"));
        for short in [&[][..], &[ERROR_ALERT, 3, 4]] {
            assert!(error(&mut l, short).contains("too short for its preamble"));
        }
    }

    /// MS-RDPELE 3.3.5.9: the client MUST disconnect.
    #[test]
    fn a_challenge_or_a_licence_with_a_wrong_mac_ends_the_login() {
        let device = device();
        for mut message in [challenge(), licence(NEW_LICENSE)] {
            let mut l = licensing(&device);
            answer(l.receive(REQUEST).unwrap());
            *message.last_mut().unwrap() ^= 1;
            let error = l.receive(&message).unwrap_err().to_string();
            assert!(error.contains("MAC"), "{error}");
        }
    }

    /// CL-54 (inventory 2026-10-17): the Licensing Preamble's bVersion and
    /// wMsgSize (MS-RDPBCGR 2.2.1.12.1.1) are checked, and a PDU that
    /// disagrees with them is warned about and read on.
    #[test]
    fn a_preamble_that_disagrees_with_its_pdu_is_warned_about() {
        crate::test_log::install();
        let mut pdu = alert(STATUS_VALID_CLIENT, ST_NO_TRANSITION);
        Licensing::new(None, &[], "").receive(&pdu).unwrap();
        assert!(warnings().is_empty(), "{:?}", warnings());
        pdu[2] = 0x20;
        pdu[1] = 0x01;
        let step = Licensing::new(None, &[], "").receive(&pdu);
        assert!(matches!(step, Ok(Step::Done(None))));
        assert_eq!(
            warnings(),
            [
                "[lic] preamble bVersion 0x01 is neither PREAMBLE_VERSION_2_0 nor 3_0",
                "[lic] preamble wMsgSize 32 but the PDU holds 16 bytes",
            ]
        );
    }

    #[test]
    fn a_refusal_names_the_error_and_the_transition() {
        let error = Licensing::new(None, &[], "")
            .receive(&alert(6, ST_TOTAL_ABORT))
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Protocol error: licensing failed: dwErrorCode=0x00000006 dwStateTransition=0x00000001"
        );
    }

    /// ERR_NO_LICENSE_SERVER with ST_NO_TRANSITION (SEC-14,
    /// `docs/audit/inventory.md`): the server reports a problem but does not
    /// end the phase, so the login goes on to the Demand Active.
    #[test]
    fn an_error_without_a_transition_keeps_the_login_going() {
        crate::test_log::install();
        let step = Licensing::new(None, &[], "").receive(&alert(6, ST_NO_TRANSITION));
        assert!(matches!(step, Ok(Step::Wait)));
        assert_eq!(
            warnings(),
            ["[lic] server error alert dwErrorCode=0x00000006 dwStateTransition=0x00000002, licensing continues"]
        );
    }

    /// Nothing says the phase survives a transition we cannot name, so the
    /// login stops rather than waiting for a Demand Active that may never
    /// come.
    #[test]
    fn an_unknown_transition_ends_the_login() {
        crate::test_log::install();
        let error = Licensing::new(None, &[], "")
            .receive(&alert(6, 9))
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Protocol error: licensing failed: dwErrorCode=0x00000006 dwStateTransition=0x00000009"
        );
        assert_eq!(
            warnings(),
            ["[lic] dwStateTransition=0x00000009 is not one of MS-RDPELE 3.1.5.3, treating it as ST_TOTAL_ABORT"]
        );
    }

    #[test]
    fn a_server_may_ask_for_the_last_message_again_but_not_for_ever() {
        let device = device();
        let mut l = licensing(&device);
        let again = alert(8, ST_RESEND_LAST_MESSAGE);
        let error = l.receive(&again).unwrap_err().to_string();
        assert!(error.ends_with("with no message to send again"), "{error}");

        let mut l = licensing(&device);
        let request = answer(l.receive(REQUEST).unwrap());
        for _ in 0..MAX_REPEATS {
            assert_eq!(answer(l.receive(&again).unwrap()), request);
        }
        let error = l.receive(&again).unwrap_err().to_string();
        assert!(error.ends_with("asked for too often"), "{error}");
    }

    #[test]
    fn a_server_may_start_the_exchange_over() {
        let device = device();
        let mut l = licensing(&device);
        answer(l.receive(REQUEST).unwrap());
        let step = l.receive(&alert(8, ST_RESET_PHASE_TO_START));
        assert!(matches!(step, Ok(Step::Wait)));
        answer(l.receive(REQUEST).unwrap());
        answer(l.receive(&challenge()).unwrap());
    }

    #[test]
    fn an_error_message_cut_short_ends_the_login() {
        for len in 4..12 {
            let cut = &alert(6, ST_NO_TRANSITION)[..len];
            assert!(Licensing::new(None, &[], "").receive(cut).is_err(), "{len}");
        }
        // The verdict that needs no transition is read without one.
        let step = Licensing::new(None, &[], "").receive(&alert(7, 2)[..8]);
        assert!(matches!(step, Ok(Step::Done(None))));
    }

    /// Neither the hardware, the user nor a licence is in a line or a Debug.
    #[test]
    fn nothing_of_the_device_or_the_licence_is_printed() {
        crate::test_log::install();
        let device = device();
        let mut l = licensing(&device);
        for message in [REQUEST, &challenge(), &licence(NEW_LICENSE)] {
            l.receive(message).unwrap();
        }
        let lines: Vec<String> = crate::test_log::records()
            .into_iter()
            .map(|(_, line)| line)
            .chain([format!("{device:?}")])
            .collect();
        assert!(lines
            .iter()
            .any(|line| line.contains("a licence of 7 bytes")));
        for line in &lines {
            for secret in ["0123456789abcdef", "48, 49, 50", "30313233", "alice"] {
                assert!(!line.contains(secret), "{line}");
            }
        }
    }

    proptest! {
        #[test]
        fn no_message_panics_in_any_state(
            messages in prop::collection::vec(
                (any::<u8>(), prop::collection::vec(any::<u8>(), 0..80), 0u8..5),
                0..6,
            ),
        ) {
            let device = device();
            let mut l = licensing(&device);
            for (kind, body, which) in messages {
                let _ = match which {
                    0 => l.receive(REQUEST),
                    1 => l.receive(&challenge()),
                    2 => l.receive(&licence(NEW_LICENSE)),
                    3 => l.receive(&pdu(kind % 6, &body)),
                    _ => l.receive(&[&[kind][..], &body].concat()),
                };
            }
        }
    }
}
