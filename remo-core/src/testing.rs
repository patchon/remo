//! A scripted RDP server peer: the wire a test needs when it has to get
//! *through* the connection sequence rather than test it.
//!
//! Compiled for this crate's own tests, and behind the off-by-default
//! `testing` feature for other crates. The wasm runs a session loop of its
//! own, `remo_wasm::session::run`, which cannot be reached past its first
//! statement without a peer that logs a client in. The fixture lives here rather than in a crate of
//! its own because it answers CredSSP, which needs this crate's NTLM and BER
//! internals; those stay private, only the peer is exposed.
//!
//! This is test scaffolding, not part of the supported API. Nothing here has
//! a stability guarantee, the builders panic on inputs a real peer would
//! never produce, and enabling `testing` in production code is not intended:
//! it compiles a fake server into the binary and nothing needs one at run
//! time.
//!
//! `tests/core_client_login.rs` deliberately keeps a copy of this
//! scaffolding rather than using it. That test's subject is the crate's
//! public API as a frontend sees it with default features, which is exactly
//! what this module is not part of.
//!
//! # Example
//!
//! ```ignore
//! let (server, transport) = Harness::new(&Script::default().complete());
//! let session = RdpSession::login(transport, &options()).await?;
//! server.push(&fastpath_bitmap());
//! ```

use crate::client::channel::{virtual_channel_chunks, ShowProtocol};
use crate::client::{Credentials, LoginOptions};
use crate::core::io::{write_u16_le, write_u32_le};
use crate::error::RdpError;
use crate::protocol::autodetect::SEC_AUTODETECT_REQ;
use crate::protocol::nla::fake_server;
use crate::protocol::pdu::{
    ShareControlHeader, ShareDataHeader, PDUTYPE2_FONTMAP, PDUTYPE_DATAPDU,
    PDUTYPE_DEACTIVATEALLPDU, PDUTYPE_DEMANDACTIVEPDU, PDUTYPE_SERVER_REDIR_PKT,
};
use crate::protocol::rdpgfx::MonitorArea;
use crate::protocol::rdstls::{AuthResponse, Capabilities};
use crate::protocol::redirection::{
    LB_LOAD_BALANCE_INFO, LB_PASSWORD, LB_REDIRECTION_GUID, LB_USERNAME, SEC_REDIRECTION_PKT,
};
use crate::protocol::t125::ber;
use crate::protocol::x224::{PROTOCOL_HYBRID, PROTOCOL_RDSTLS, PROTOCOL_SSL};
use crate::protocol::Transport;
use async_trait::async_trait;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::Future;
use std::num::NonZeroUsize;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

/// The credentials every scripted login runs with. The NLA side of the
/// scripted server needs the same password the client authenticates with,
/// so they are named rather than spelled out twice.
pub const DOMAIN: &str = "CORP";
/// See [`DOMAIN`].
pub const USER: &str = "alice";
/// See [`DOMAIN`].
pub const PASSWORD: &str = "secret";

/// The SPKI DER the scripted transport hands back from `start_tls`.
pub const FAKE_PUB_KEY: [u8; 4] = [0x30, 0x02, 0x05, 0x00];

/// The MCS channel ids the scripted server hands out: the io channel, the
/// client's user channel, the two static channels `ClientData::default()`
/// asks for (rdpsnd, drdynvc) and the message channel. One id per channel
/// requested, which is what a server does.
pub const IO_CHANNEL: u16 = 1003;
/// See [`IO_CHANNEL`].
pub const USER_CHANNEL: u16 = 1004;
/// See [`IO_CHANNEL`].
pub const CHANNELS: [u16; 2] = [1005, 1006];
/// See [`IO_CHANNEL`].
pub const MSG_CHANNEL: u16 = 1009;
/// The id the scripted server gives the `cliprdr` static channel, which a
/// login names after the other two when `LoginOptions::clipboard` asks for
/// it ([`Script::with_clipboard`]).
pub const CLIPRDR_CHANNEL: u16 = 1007;

/// Bytes the client has not read yet, in the order the server queued them.
pub type Inbox = Rc<RefCell<VecDeque<u8>>>;
/// Every frame the client sent, in order.
pub type Sent = Rc<RefCell<Vec<Vec<u8>>>>;

/// [`LoginOptions`] for [`DOMAIN`]/[`USER`]/[`PASSWORD`] at 1280x800.
pub fn options() -> LoginOptions {
    let mut o = LoginOptions::new(
        Credentials {
            domain: DOMAIN.into(),
            user: USER.into(),
            password: PASSWORD.into(),
        },
        1280,
        800,
    );
    o.kbd_layout = 0x041d;
    o
}

// ── the transport ───────────────────────────────────────────────────────

/// One send cut back into the frames it carries, so a test reads what the
/// client sent a frame at a time however the frames were gathered: TPKT
/// frames (RFC 1006) one by one while the send is made of whole ones, and
/// anything else, a fast-path PDU or CredSSP's TSRequest, whole.
fn frames_of(data: &[u8]) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    let mut rest = data;
    while let [0x03, 0x00, hi, lo, ..] = *rest {
        let len = usize::from(u16::from_be_bytes([hi, lo]));
        if len < 4 || len > rest.len() {
            break;
        }
        let (frame, after) = rest.split_at(len);
        frames.push(frame.to_vec());
        rest = after;
    }
    if rest.is_empty() {
        frames
    } else {
        vec![data.to_vec()]
    }
}

/// The client's side of a scripted connection: server bytes are appended to
/// `inbox`, every send is recorded in `sent`.
///
/// `recv_exact` pends (without a waker) until the requested bytes are all
/// there, so a dropped future loses nothing and one poll runs the client as
/// far as the script goes. Build one through [`Harness`], or through
/// [`Scripted::new`] where only the client's side is needed.
pub struct Scripted {
    /// Bytes the client still has to read.
    pub inbox: Inbox,
    /// Frames the client sent, one TPKT frame an entry however many a send
    /// carried (`Tpkt::send_all` gathers a message's frames into one).
    pub sent: Sent,
    /// How many times the client called `send`.
    pub sends: Rc<Cell<usize>>,
    /// How many times `start_tls` was called.
    pub tls_starts: Rc<Cell<u32>>,
    /// When set, every `send` fails with an I/O error.
    pub broken: Rc<Cell<bool>>,
    /// When set, a read that runs out of script fails with
    /// [`RdpError::Closed`] instead of parking: the peer hung up.
    pub closed: Rc<Cell<bool>>,
    /// The SPKI DER `start_tls` hands back. Empty models a certificate that
    /// carried no key the transport could extract.
    pub tls_pub_key: Vec<u8>,
    /// The CredSSP side of the scripted server. It only ever fires on a
    /// script that selects PROTOCOL_HYBRID, since no other frame carries an
    /// NTLM AUTHENTICATE.
    pub nla: Option<Nla>,
}

impl Scripted {
    /// A transport reading `script`: counters at zero, [`FAKE_PUB_KEY`] from
    /// `start_tls`, no CredSSP server, and a read past the script parking,
    /// as a server still to answer does. The fuzz targets build theirs
    /// here, so a field added to this harness has its default in one place
    /// and does not break a crate the workspace never compiles (TEST-005,
    /// D-16 in `docs/audit/2026-10-30-full-review/`).
    pub fn new(script: &[u8]) -> Self {
        Self::over(
            Rc::new(RefCell::new(script.iter().copied().collect())),
            Rc::default(),
        )
    }

    /// The same over an inbox and a sent list the caller keeps a handle on,
    /// to queue server bytes behind what the client has not read and to
    /// read what it sent, as [`Harness`] does.
    pub fn over(inbox: Inbox, sent: Sent) -> Self {
        Self {
            inbox,
            sent,
            sends: Rc::default(),
            tls_starts: Rc::default(),
            broken: Rc::default(),
            closed: Rc::default(),
            tls_pub_key: FAKE_PUB_KEY.to_vec(),
            nla: None,
        }
    }

    /// A read past the script fails with [`RdpError::Closed`] instead of
    /// parking: the peer hung up. A fuzz target's input cut short is then
    /// the end of its run, where a parked future would be a panic on the
    /// harness rather than on anything the library did.
    #[must_use]
    pub fn hung_up(self) -> Self {
        self.closed.set(true);
        self
    }

    /// With `key` as the SPKI DER `start_tls` hands back in place of
    /// [`FAKE_PUB_KEY`]; empty models a certificate whose key the transport
    /// could not read.
    #[must_use]
    pub fn with_pub_key(mut self, key: &[u8]) -> Self {
        self.tls_pub_key = key.to_vec();
        self
    }
}

/// The CredSSP side of the scripted server. `login` draws its
/// ExportedSessionKey from the OS CSPRNG, so the pubKeyAuth the client
/// requires before it sends TSCredentials (SEC-02, MS-CSSP 3.1.5 step 4)
/// cannot be queued up front: it is built when the AUTHENTICATE goes out and
/// put in front of whatever the script still holds, which is where the
/// client reads it next.
pub struct Nla {
    /// The same inbox the transport reads from.
    pub inbox: Inbox,
    /// The credentials the server checks the AUTHENTICATE against.
    pub domain: String,
    /// See [`Nla::domain`].
    pub user: String,
    /// See [`Nla::domain`].
    pub password: String,
    /// The public key the pubKeyAuth binds to.
    pub pub_key: Vec<u8>,
    /// What the client sent, where its NEGOTIATE is found.
    pub sent: Sent,
    /// Everything the client has read, where the CHALLENGE it answered is
    /// found: the MIC covers the messages exactly as they crossed the wire.
    pub received: Rc<RefCell<Vec<u8>>>,
}

impl Nla {
    /// Answer `frame` if it carries the AUTHENTICATE, and say whether it
    /// did.
    fn answer(&self, frame: &[u8]) -> bool {
        let Some(authenticate) = fake_server::message_in(frame, 3) else {
            return false;
        };
        let session_key = fake_server::exported_session_key(
            authenticate,
            &self.domain,
            &self.user,
            &self.password,
        )
        .expect("AUTHENTICATE carries an NT response and a session key");
        // The check gnome-remote-desktop makes, so every NLA login in the
        // suite makes it too: the NLMP-MIC regression passed every test here
        // and failed every login against grd
        // (docs/audit/2026-09-21-nla-mic-regression.md).
        let negotiate = self
            .sent
            .borrow()
            .iter()
            .find_map(|f| fake_server::message_in(f, 1).map(<[u8]>::to_vec))
            .expect("the client sent a NEGOTIATE before its AUTHENTICATE");
        let received = self.received.borrow();
        let challenge = fake_server::message_in(&received, 2)
            .expect("the client read a CHALLENGE before its AUTHENTICATE");
        if let Err(why) = fake_server::verify_mic(&negotiate, challenge, authenticate, &session_key)
        {
            panic!(
                "scripted server: {why}; gnome-remote-desktop fails this login with \
                 SEC_E_MESSAGE_ALTERED (docs/audit/2026-09-21-nla-mic-regression.md)"
            );
        }
        drop(received);
        let nonce = fake_server::client_nonce(frame)
            .expect("a version 6 client sends its clientNonce with the AUTHENTICATE");
        let reply = fake_server::ts_request(
            fake_server::VERSION,
            &[],
            &fake_server::pub_key_auth(&session_key, &self.pub_key, nonce),
        );
        let mut inbox = self.inbox.borrow_mut();
        let mut rest = std::mem::take(&mut *inbox);
        inbox.extend(reply);
        inbox.append(&mut rest);
        true
    }
}

#[async_trait(?Send)]
impl Transport for Scripted {
    async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
        if self.broken.get() {
            return Err(RdpError::Io("boom".into()));
        }
        self.sends.set(self.sends.get() + 1);
        self.sent.borrow_mut().extend(frames_of(data));
        // Once it has answered the AUTHENTICATE the CredSSP side has nothing
        // left to do, and it lets go of what it recorded: otherwise every
        // byte the session reads afterwards is kept here too, and a test of
        // what the session holds (`tests/cliprdr_allocs.rs`) measures the
        // recording.
        if self.nla.as_ref().is_some_and(|nla| nla.answer(data)) {
            self.nla = None;
        }
        Ok(())
    }

    async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
        let inbox = self.inbox.clone();
        let closed = self.closed.clone();
        let received = self.nla.as_ref().map(|nla| nla.received.clone());
        std::future::poll_fn(move |_cx| {
            let mut inbox = inbox.borrow_mut();
            if inbox.len() >= n {
                let bytes: Vec<u8> = inbox.drain(..n).collect();
                if let Some(received) = &received {
                    received.borrow_mut().extend_from_slice(&bytes);
                }
                Poll::Ready(Ok(bytes))
            } else if closed.get() {
                Poll::Ready(Err(RdpError::Closed))
            } else {
                Poll::Pending
            }
        })
        .await
    }

    async fn close(&mut self) {}

    async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
        self.tls_starts.set(self.tls_starts.get() + 1);
        Ok(self.tls_pub_key.clone())
    }
}

// ── the server side ─────────────────────────────────────────────────────

/// The server's side of one scripted connection: what the client will read,
/// and what it sent.
pub struct Harness {
    /// The queue [`Harness::push`] appends to.
    pub inbox: Inbox,
    sent: Sent,
    sends: Rc<Cell<usize>>,
    tls_starts: Rc<Cell<u32>>,
    broken: Rc<Cell<bool>>,
    closed: Rc<Cell<bool>>,
}

impl Harness {
    /// A peer whose script is `script` and its transport.
    pub fn new(script: &[u8]) -> (Self, Scripted) {
        Self::with_pub_key(script, &FAKE_PUB_KEY)
    }

    /// Same, with the SPKI DER both the transport's `start_tls` and the
    /// scripted CredSSP server use.
    pub fn with_pub_key(script: &[u8], pub_key: &[u8]) -> (Self, Scripted) {
        let inbox: Inbox = Rc::new(RefCell::new(script.iter().copied().collect()));
        let sent: Sent = Rc::default();
        let mut transport = Scripted::over(inbox.clone(), sent.clone()).with_pub_key(pub_key);
        // Harmless when the script selects no CredSSP: no other frame holds
        // an NTLM AUTHENTICATE.
        transport.nla = Some(Nla {
            inbox: inbox.clone(),
            domain: DOMAIN.into(),
            user: USER.into(),
            password: PASSWORD.into(),
            pub_key: pub_key.to_vec(),
            sent: sent.clone(),
            received: Rc::default(),
        });
        (
            Harness {
                inbox,
                sent,
                sends: transport.sends.clone(),
                tls_starts: transport.tls_starts.clone(),
                broken: transport.broken.clone(),
                closed: transport.closed.clone(),
            },
            transport,
        )
    }

    /// Queue more server bytes behind whatever the client has not read.
    pub fn push(&self, bytes: &[u8]) {
        self.inbox.borrow_mut().extend(bytes.iter().copied());
    }

    /// Every frame the client sent so far.
    pub fn sent(&self) -> Vec<Vec<u8>> {
        self.sent.borrow().clone()
    }

    /// Every frame the client sent so far, clearing the record.
    pub fn drain_sent(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.sent.borrow_mut())
    }

    /// How many sends the client made: fewer than [`sent`](Self::sent)'s
    /// frames when it gathered several into one.
    pub fn sends(&self) -> usize {
        self.sends.get()
    }

    /// How many times the client started TLS on this leg.
    pub fn tls_starts(&self) -> u32 {
        self.tls_starts.get()
    }

    /// Hang up: the next read that runs out of script fails with
    /// [`RdpError::Closed`] rather than parking.
    pub fn hang_up(&self) {
        self.closed.set(true);
    }

    /// Break the write half: every further send fails with an I/O error.
    pub fn break_sends(&self) {
        self.broken.set(true);
    }
}

// ── the wire the server speaks ──────────────────────────────────────────

/// A TPKT frame (MS-RDPBCGR 2.2.1.1) around `payload`.
///
/// # Panics
///
/// On a frame past the 65,535 bytes TPKT's length field can say.
pub fn tpkt(payload: &[u8]) -> Vec<u8> {
    let len = u16::try_from(payload.len() + 4).expect("a TPKT length within a UINT16");
    let mut frame = vec![0x03, 0x00];
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(payload);
    frame
}

/// An X.224 Data TPDU carrying `mcs`.
pub fn x224_data(mcs: &[u8]) -> Vec<u8> {
    tpkt(&[&[0x02, 0xF0, 0x80], mcs].concat())
}

/// A Connection Confirm selecting `protocol`, or a bare one (no RDP_NEG_RSP)
/// for `None`.
pub fn connection_confirm(protocol: Option<u32>) -> Vec<u8> {
    let mut cc = vec![0x06, 0xD0, 0x00, 0x00, 0x12, 0x34, 0x00];
    if let Some(p) = protocol {
        cc[0] = 0x0E;
        cc.extend_from_slice(&[0x02, 0x00, 0x08, 0x00]);
        cc.extend_from_slice(&p.to_le_bytes());
    }
    tpkt(&cc)
}

/// A CredSSP TSRequest (MS-CSSP 2.2.1) carrying the fake server's version
/// and, when `token` is not empty, one negoToken.
pub fn ts_request(token: &[u8]) -> Vec<u8> {
    fake_server::ts_request(fake_server::VERSION, token, &[])
}

/// An MCS Connect Response (T.125 7.2) whose user data holds the GCC server
/// blocks: SC_CORE, SC_NET with `channels`, and SC_MCS_MSGCHANNEL when
/// `msg_channel` is set.
pub fn connect_response(result: i32, channels: &[u16], msg_channel: Option<u16>) -> Vec<u8> {
    connect_response_echoing(result, channels, msg_channel, None)
}

/// [`connect_response`] whose SC_CORE carries `echoed` as its optional
/// clientRequestedProtocols (MS-RDPBCGR 2.2.1.4.2), or stops after its
/// version when `None`.
pub fn connect_response_echoing(
    result: i32,
    channels: &[u16],
    msg_channel: Option<u16>,
    echoed: Option<u32>,
) -> Vec<u8> {
    let mut gcc = Vec::new();
    match echoed {
        None => gcc.extend_from_slice(&[0x01, 0x0C, 0x08, 0x00, 0x04, 0x00, 0x08, 0x00]), // SC_CORE
        Some(requested) => {
            gcc.extend_from_slice(&[0x01, 0x0C, 0x0C, 0x00, 0x04, 0x00, 0x08, 0x00]);
            gcc.extend_from_slice(&requested.to_le_bytes());
        }
    }
    let mut net = vec![0x03, 0x0C];
    let count = u16::try_from(channels.len()).expect("a channelCount within a UINT16");
    // An odd channelCount is followed by two bytes of Pad, which the
    // block's length counts (MS-RDPBCGR 2.2.1.4.4).
    let pad = 2 * (channels.len() % 2);
    let block = u16::try_from(8 + 2 * channels.len() + pad).expect("an SC_NET within a UINT16");
    net.extend_from_slice(&block.to_le_bytes());
    net.extend_from_slice(&IO_CHANNEL.to_le_bytes());
    net.extend_from_slice(&count.to_le_bytes());
    for ch in channels {
        net.extend_from_slice(&ch.to_le_bytes());
    }
    net.resize(net.len() + pad, 0);
    gcc.extend_from_slice(&net);
    if let Some(ch) = msg_channel {
        gcc.extend_from_slice(&[0x04, 0x0C, 0x06, 0x00]);
        gcc.extend_from_slice(&ch.to_le_bytes());
    }
    let mut inner = ber::encode_integer(result);
    inner.extend_from_slice(&ber::encode_integer(0)); // calledConnectId
    inner.extend_from_slice(&ber::encode_sequence(&[])); // domain parameters
    inner.extend_from_slice(&ber::encode_octet_string(&gcc));
    let mut mcs = vec![0x7F, 0x66];
    mcs.extend_from_slice(&ber::encode_length(inner.len()));
    mcs.extend_from_slice(&inner);
    x224_data(&mcs)
}

/// An MCS Attach User Confirm naming `initiator` (T.125 7.6). The choice
/// byte has the bit for the optional initiator set, as servers send it
/// (0x2E, not 0x2C).
pub fn attach_user_confirm(initiator: u16) -> Vec<u8> {
    let mut mcs = vec![(11 << 2) | 0x02, 0x00];
    mcs.extend_from_slice(&initiator.to_be_bytes());
    x224_data(&mcs)
}

/// An MCS Channel Join Confirm (T.125 7.8) of the join of `channel`, the
/// optional channelId's bit set as servers send it (0x3E, not 0x3C): core
/// holds each confirm to the channel its join asked for
/// (`recv_channel_join_confirm`).
pub fn channel_join_confirm(channel: u16) -> Vec<u8> {
    let [hi, lo] = channel.to_be_bytes();
    x224_data(&[(15 << 2) | 0x02, 0x00, 0x00, 0x00, hi, lo, hi, lo])
}

/// A New License Information (MS-RDPELE 2.2.2.6.1): a licence for `version`
/// of the product MS-RDPELE 4.1's request is about, by `issuer`.
pub fn license_information(version: u32, issuer: &[u8], license: &[u8]) -> Vec<u8> {
    let utf16 = |text: &str| -> Vec<u8> {
        text.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    };
    let mut out = version.to_le_bytes().to_vec();
    let (company, product) = (utf16("Microsoft Corporation"), utf16("A02"));
    for field in [issuer, &company, &product, license] {
        out.extend_from_slice(&u32::try_from(field.len()).expect("short").to_le_bytes());
        out.extend_from_slice(field);
    }
    out
}

/// A server->client MCS Send Data Indication on `channel`, TPKT framed.
///
/// # Panics
///
/// On a payload of 16,384 bytes or more, past the two-byte PER length
/// (X.691 10.9, the two-octet form) and so needing a fragmented form a server would send
/// and this builder does not write.
pub fn mcs_indication(channel: u16, payload: &[u8]) -> Vec<u8> {
    let mut mcs = vec![26 << 2, 0x00, 0x01];
    mcs.extend_from_slice(&channel.to_be_bytes());
    mcs.push(0x70);
    let len = u16::try_from(payload.len())
        .ok()
        .filter(|&len| len < 0x4000)
        .expect("a PER length under 16,384");
    match u8::try_from(len) {
        Ok(short) if short < 0x80 => mcs.push(short),
        _ => mcs.extend_from_slice(&(len | 0x8000).to_be_bytes()),
    }
    mcs.extend_from_slice(payload);
    x224_data(&mcs)
}

/// A licensing PDU on the io channel: SEC_LICENSE_PKT header then the
/// ERROR_ALERT / STATUS_VALID_CLIENT message, ST_NO_TRANSITION and an empty
/// bbErrorInfo whose wBlobType is BB_ERROR_BLOB (MS-RDPBCGR 2.2.1.12.1.3).
pub fn license_valid_client() -> Vec<u8> {
    let mut pdu = vec![0x80, 0x00, 0x00, 0x00];
    pdu.extend_from_slice(&[0xFF, 0x03, 0x10, 0x00, 0x07, 0x00, 0x00, 0x00]);
    pdu.extend_from_slice(&[0x02, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00]);
    mcs_indication(IO_CHANNEL, &pdu)
}

/// A Data PDU (MS-RDPBCGR 2.2.8.1.1.1.2) from the io channel: share control
/// header, share data header, body.
pub fn data_pdu(share_id: u32, pdu_type2: u8, body: &[u8]) -> Vec<u8> {
    let inner = [
        ShareDataHeader::build(share_id, pdu_type2, body.len()),
        body.to_vec(),
    ]
    .concat();
    [
        ShareControlHeader::build(PDUTYPE_DATAPDU, IO_CHANNEL, inner.len()),
        inner,
    ]
    .concat()
}

/// The Font Map PDU (MS-RDPBCGR 2.2.1.22) that ends the connection sequence.
pub fn fontmap(share_id: u32) -> Vec<u8> {
    mcs_indication(IO_CHANNEL, &data_pdu(share_id, PDUTYPE2_FONTMAP, &[0u8; 8]))
}

/// A Demand Active whose Input Capability Set advertises fast-path input,
/// with the `inputFlags` value from MS-RDPBCGR 2.2.1.13.1's annotated dump
/// (`0x0035` = FASTPATH_INPUT2 | UNICODE | MOUSEX | SCANCODES).
pub fn demand_active_with_fastpath(share_id: u32) -> Vec<u8> {
    demand_active_with_input(share_id, 0x0035)
}

/// A Demand Active whose one capability set is an Input Capability Set
/// advertising `input_flags` (grd's are `0x013D`).
pub fn demand_active_with_input(share_id: u32, input_flags: u16) -> Vec<u8> {
    let mut caps = 0x000Du16.to_le_bytes().to_vec(); // CAPSTYPE_INPUT
    caps.extend_from_slice(&88u16.to_le_bytes()); // lengthCapability
    caps.extend_from_slice(&input_flags.to_le_bytes()); // inputFlags
    caps.extend_from_slice(&[0u8; 82]); // the rest, uninitialised as a server leaves it
    demand_active_with_caps(share_id, &caps, 1)
}

/// A Demand Active whose one capability set is a Bitmap Capability Set
/// (2.2.7.1.2) naming a `width` by `height` desktop: how a server tells the
/// client the session's size, at the login and at a reactivation.
pub fn demand_active_with_desktop(share_id: u32, width: u16, height: u16) -> Vec<u8> {
    let mut inner = Vec::new();
    write_u16_le(&mut inner, 32); // preferredBitsPerPixel
    for _ in 0..3 {
        write_u16_le(&mut inner, 1); // receive1BitPerPixel, 4, 8
    }
    write_u16_le(&mut inner, width);
    write_u16_le(&mut inner, height);
    write_u16_le(&mut inner, 0); // pad2octets
    write_u16_le(&mut inner, 1); // desktopResizeFlag
    write_u16_le(&mut inner, 1); // bitmapCompressionFlag
    inner.extend_from_slice(&[0, 0]); // highColorFlags, drawingFlags
    write_u16_le(&mut inner, 1); // multipleRectangleSupport
    write_u16_le(&mut inner, 0); // pad2octetsB
    let mut caps = 0x0002u16.to_le_bytes().to_vec(); // CAPSTYPE_BITMAP
    caps.extend_from_slice(&u16::try_from(4 + inner.len()).unwrap().to_le_bytes());
    caps.extend_from_slice(&inner);
    demand_active_with_caps(share_id, &caps, 1)
}

/// A Demand Active with the two capability sets of a server that opens
/// single programs (MS-RDPERP 2.2.1.1), as Windows Server 2025's say it but
/// for `level`, the RailSupportLevel.
pub fn demand_active_with_programs(share_id: u32, level: u32) -> Vec<u8> {
    let mut caps = vec![0x17, 0, 8, 0]; // CAPSTYPE_RAIL
    caps.extend_from_slice(&level.to_le_bytes());
    // CAPSTYPE_WINDOW: TS_WINDOW_LEVEL_SUPPORTED_EX, 3 icon caches of 12.
    caps.extend_from_slice(&[0x18, 0, 11, 0, 2, 0, 0, 0, 3, 12, 0]);
    demand_active_with_caps(share_id, &caps, 2)
}

/// A Demand Active carrying `caps`, `count` capability sets already framed.
fn demand_active_with_caps(share_id: u32, caps: &[u8], count: u16) -> Vec<u8> {
    let mut body = Vec::new();
    write_u32_le(&mut body, share_id);
    write_u16_le(&mut body, 4); // lengthSourceDescriptor
    write_u16_le(&mut body, u16::try_from(4 + caps.len()).unwrap());
    body.extend_from_slice(b"RDP\0");
    write_u16_le(&mut body, count); // numberCapabilities
    write_u16_le(&mut body, 0); // pad2Octets
    body.extend_from_slice(caps);
    write_u32_le(&mut body, 0); // sessionId
    [
        ShareControlHeader::build(PDUTYPE_DEMANDACTIVEPDU, IO_CHANNEL, body.len()),
        body,
    ]
    .concat()
}

/// A Demand Active PDU (MS-RDPBCGR 2.2.1.13.1) with an empty capability set.
pub fn demand_active(share_id: u32) -> Vec<u8> {
    let mut body = Vec::new();
    write_u32_le(&mut body, share_id);
    write_u16_le(&mut body, 4); // lengthSourceDescriptor
    write_u16_le(&mut body, 4); // lengthCombinedCapabilities
    body.extend_from_slice(b"RDP\0");
    write_u16_le(&mut body, 0); // numberCapabilities
    write_u16_le(&mut body, 0); // pad2Octets
    [
        ShareControlHeader::build(PDUTYPE_DEMANDACTIVEPDU, IO_CHANNEL, body.len()),
        body,
    ]
    .concat()
}

/// A Deactivate All PDU (MS-RDPBCGR 2.2.3.1), which opens a
/// deactivation-reactivation sequence.
pub fn deactivate_all(share_id: u32) -> Vec<u8> {
    let mut body = Vec::new();
    write_u32_le(&mut body, share_id);
    write_u16_le(&mut body, 1); // lengthSourceDescriptor
    body.push(0);
    [
        ShareControlHeader::build(PDUTYPE_DEACTIVATEALLPDU, IO_CHANNEL, body.len()),
        body,
    ]
    .concat()
}

/// A FastPath update frame (MS-RDPBCGR 2.2.9.1.2) carrying one update of
/// `update_code`. FastPath frames carry no TPKT header.
///
/// The frame's length takes `length1` alone up to 127 and `length2` too
/// from there (2.2.9.1.2).
///
/// # Panics
///
/// On a frame past the 32,767 bytes the two-byte length can say.
fn fastpath_update(update_code: u8, payload: &[u8]) -> Vec<u8> {
    let mut update = vec![update_code]; // single fragment, uncompressed
    let size = u16::try_from(payload.len()).expect("an update size within a UINT16");
    update.extend_from_slice(&size.to_le_bytes());
    update.extend_from_slice(payload);
    let mut frame = vec![0x00];
    match u8::try_from(update.len() + 2) {
        Ok(short) if short < 0x80 => frame.push(short),
        _ => {
            let long = u16::try_from(update.len() + 3)
                .ok()
                .filter(|&len| len < 0x8000)
                .expect("a fast-path length under 32,768");
            frame.extend_from_slice(&(long | 0x8000).to_be_bytes());
        }
    }
    frame.extend_from_slice(&update);
    frame
}

/// A FASTPATH_UPDATETYPE_PTR_NULL update (MS-RDPBCGR 2.2.9.1.2.1.5): the
/// server hid the pointer.
pub fn fastpath_pointer_hide() -> Vec<u8> {
    fastpath_update(0x05, &[])
}

/// A FastPath bitmap update with one 1x1 uncompressed 32-bpp rect,
/// TPKT-less as FastPath frames are (MS-RDPBCGR 2.2.9.1.2).
///
/// One of these is what makes a session count as used:
/// [`crate::RdpEvent::is_session_output`] holds for the `Bitmap` event it
/// produces, so it clears a [`crate::RedirectBudget`].
pub fn fastpath_bitmap() -> Vec<u8> {
    let mut rect: Vec<u8> = [0u16, 0, 0, 0, 1, 1, 32, 0, 4]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    rect.extend_from_slice(&[1, 2, 3, 4]);
    let mut payload = vec![0x01, 0x00, 0x01, 0x00]; // updateType BITMAP, 1 rect
    payload.extend_from_slice(&rect);
    fastpath_update(0x01, &payload) // FASTPATH_UPDATETYPE_BITMAP
}

// ── the static channels a session plays and draws from ──────────────────

/// The rdpsnd static channel the scripted server advertises: the first of
/// [`CHANNELS`].
pub const RDPSND_CHANNEL: u16 = CHANNELS[0];

/// The audio format [`rdpsnd_formats`] offers and [`rdpsnd_wave`] plays.
pub const AUDIO_SAMPLE_RATE: u32 = 44_100;
/// See [`AUDIO_SAMPLE_RATE`].
pub const AUDIO_CHANNELS: u16 = 2;
/// See [`AUDIO_SAMPLE_RATE`].
pub const AUDIO_BITS_PER_SAMPLE: u16 = 16;

/// An RDPSND PDU (MS-RDPEA 2.2.1): SNDPROLOG then `body`.
fn rdpsnd_pdu(msg_type: u8, body: &[u8]) -> Vec<u8> {
    let mut p = vec![msg_type, 0];
    let size = u16::try_from(body.len()).expect("a BodySize within a UINT16");
    p.extend_from_slice(&size.to_le_bytes());
    p.extend_from_slice(body);
    p
}

/// Server Audio Formats (MS-RDPEA 2.2.2.1) offering one PCM format, which
/// is the one the client keeps and then addresses as format 0. A WAVE2 that
/// arrives before this one names a format the client does not have.
pub fn rdpsnd_formats() -> Vec<u8> {
    let mut body = vec![0u8; 14]; // dwFlags, dwVolume, dwPitch, wDGramPort
    body.extend_from_slice(&1u16.to_le_bytes()); // wNumberOfFormats
    body.push(0); // cLastBlockConfirmed
    body.extend_from_slice(&2u16.to_le_bytes()); // wVersion
    body.push(0); // bPad
                  // WAVEFORMATEX (2.2.2.1.1), WAVE_FORMAT_PCM.
    body.extend_from_slice(&1u16.to_le_bytes());
    body.extend_from_slice(&AUDIO_CHANNELS.to_le_bytes());
    body.extend_from_slice(&AUDIO_SAMPLE_RATE.to_le_bytes());
    let block_align = AUDIO_CHANNELS * AUDIO_BITS_PER_SAMPLE / 8;
    body.extend_from_slice(&(AUDIO_SAMPLE_RATE * u32::from(block_align)).to_le_bytes());
    body.extend_from_slice(&block_align.to_le_bytes());
    body.extend_from_slice(&AUDIO_BITS_PER_SAMPLE.to_le_bytes());
    body.extend_from_slice(&0u16.to_le_bytes()); // cbSize
    static_channel(RDPSND_CHANNEL, &rdpsnd_pdu(0x07, &body))
}

/// A WAVE2 PDU (MS-RDPEA 2.2.3.10) playing `audio` in the format
/// [`rdpsnd_formats`] offered.
pub fn rdpsnd_wave(audio: &[u8]) -> Vec<u8> {
    let mut body = 0u16.to_le_bytes().to_vec(); // wTimeStamp
    body.extend_from_slice(&0u16.to_le_bytes()); // wFormatNo
    body.push(0); // cBlockNo
    body.extend_from_slice(&[0, 0, 0]); // bPad
    body.extend_from_slice(&0u32.to_le_bytes()); // dwAudioTimeStamp
    body.extend_from_slice(audio);
    static_channel(RDPSND_CHANNEL, &rdpsnd_pdu(0x0D, &body))
}

// ── the dynamic channel a browser really draws from ─────────────────────

/// The drdynvc static channel the scripted server advertises: the second of
/// [`CHANNELS`], which is the order `ClientData::default()` asks for them in
/// (rdpsnd, drdynvc).
pub const DRDYNVC_CHANNEL: u16 = CHANNELS[1];

/// Wrap a static virtual channel payload in its CHANNEL_PDU_HEADER
/// (MS-RDPBCGR 2.2.6.1.1) as one unfragmented chunk, and send it on
/// `channel`.
///
/// # Panics
///
/// On a payload [`mcs_indication`] cannot carry.
pub fn static_channel(channel: u16, payload: &[u8]) -> Vec<u8> {
    let length = u32::try_from(payload.len()).expect("a length within a UINT32");
    let mut pdu = length.to_le_bytes().to_vec();
    pdu.extend_from_slice(&0x0000_0003u32.to_le_bytes()); // FIRST | LAST
    pdu.extend_from_slice(payload);
    mcs_indication(channel, &pdu)
}

/// A static channel message as the server sends it in chunks of at most
/// `chunk_len` bytes of data, each an MCS Send Data Indication on `channel`:
/// written by the client's own chunker, then with the SHOW_PROTOCOL flag it
/// puts on every chunk of a message it cuts (MS-RDPBCGR 3.1.5.2.1) taken off
/// again, since gnome-remote-desktop's chunks never carry it. grd cuts at
/// the 16,256 bytes its VCChunkSize advertises
/// (docs/design/2026-09-28-clipboard.md, spike A's "Sizes").
///
/// # Panics
///
/// On a `chunk_len` of 0, or a message past a UINT32.
pub fn server_chunks(channel: u16, payload: &[u8], chunk_len: usize) -> Vec<u8> {
    let chunk_len = NonZeroUsize::new(chunk_len).expect("a chunk holds at least one byte");
    virtual_channel_chunks(payload, chunk_len, ShowProtocol::Chunked)
        .expect("a message within a UINT32")
        .into_iter()
        .flat_map(|mut chunk| {
            // CHANNEL_PDU_HEADER's flags are the little-endian UINT32 after
            // its length, and CHANNEL_FLAG_SHOW_PROTOCOL is 0x10 in their
            // first byte (MS-RDPBCGR 2.2.6.1.1).
            chunk[4] &= !0x10;
            mcs_indication(channel, &chunk)
        })
        .collect()
}

/// One CHANNEL_PDU_HEADER chunk (MS-RDPBCGR 2.2.6.1.1) the client sent on a
/// static channel, as [`sent_on_channel`] reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentChunk {
    /// The whole message's length, which every chunk of it repeats.
    pub length: u32,
    /// CHANNEL_FLAG_FIRST (0x01), LAST (0x02) and SHOW_PROTOCOL (0x10).
    pub flags: u32,
    /// The part of the message this chunk carries.
    pub data: Vec<u8>,
}

/// The chunks the client sent on static channel `channel`, in order, out of
/// `frames` as [`Harness::sent`] records them: every MCS Send Data Request
/// on that channel, read by the one reader of its header
/// (`sec::tpdu_send_data`). Fast-path frames and every other channel's are
/// left out.
///
/// # Panics
///
/// On a Send Data Request on `channel` too short for its CHANNEL_PDU_HEADER,
/// which this client never sends.
pub fn sent_on_channel(frames: &[Vec<u8>], channel: u16) -> Vec<SentChunk> {
    frames
        .iter()
        .filter(|frame| frame.first() == Some(&0x03))
        .filter_map(|frame| {
            let tpdu = frame.get(4..)?;
            let found = crate::protocol::sec::tpdu_send_data(tpdu)?;
            (found.channel == channel).then(|| tpdu[found.user_data_at..].to_vec())
        })
        .map(|user_data| {
            let (header, data) = user_data
                .split_first_chunk::<8>()
                .expect("a chunk has its CHANNEL_PDU_HEADER");
            SentChunk {
                length: u32::from_le_bytes([header[0], header[1], header[2], header[3]]),
                flags: u32::from_le_bytes([header[4], header[5], header[6], header[7]]),
                data: data.to_vec(),
            }
        })
        .collect()
}

/// The dynamic channel id the scripted server opens RDPGFX on, in the
/// one-byte form of the DVC header's cbChanId (MS-RDPEDYC 2.2.1).
const GFX_DVC_ID: u8 = 4;

/// A DVC Create Request (MS-RDPEDYC 2.2.2.1) for the graphics pipeline. The
/// client answers it with a Create Response and a CAPS_ADVERTISE, and every
/// RDPGFX PDU after it reaches the session.
pub fn gfx_channel_open() -> Vec<u8> {
    let mut p = vec![0x10, GFX_DVC_ID]; // Create, cbChanId = 1 byte
    p.extend_from_slice(b"Microsoft::Windows::RDS::Graphics\0");
    static_channel(DRDYNVC_CHANNEL, &p)
}

/// The dynamic channel id the scripted server opens display control on: one
/// byte, as [`GFX_DVC_ID`] is, and a different id, so both can be open.
const DISPLAY_DVC_ID: u8 = 3;

/// A DVC Create Request (MS-RDPEDYC 2.2.2.1) for display control
/// (MS-RDPEDISP). The session then answers
/// [`DisplayControl::CapsPending`](crate::DisplayControl::CapsPending) until
/// [`display_control_caps`] arrives.
pub fn display_control_open() -> Vec<u8> {
    let mut p = vec![0x10, DISPLAY_DVC_ID]; // Create, cbChId = 1 byte
    p.extend_from_slice(b"Microsoft::Windows::RDS::DisplayControl\0");
    static_channel(DRDYNVC_CHANNEL, &p)
}

/// A DISPLAYCONTROL_CAPS_PDU (MS-RDPEDISP 2.2.2.1) in a DYNVC_DATA
/// (MS-RDPEDYC 2.2.3.2) on the channel [`display_control_open`] opened:
/// `MaxNumMonitors`, `MaxMonitorAreaFactorA` and `MaxMonitorAreaFactorB`.
/// The test server's are 16 monitors and 2^30 square pixels
/// (`docs/testing/test-server.md`), which 16, 8192 and 8192 give. After it the
/// session can send a layout (`RdpSession::request_monitor_layout`).
pub fn display_control_caps(max_monitors: u32, area_a: u32, area_b: u32) -> Vec<u8> {
    // DISPLAYCONTROL_HEADER (2.2.1.1): Type CAPS, then a Length that counts
    // the header's 8 bytes and the three fields.
    let mut pdu = Vec::with_capacity(20);
    for v in [0x0000_0005, 20, max_monitors, area_a, area_b] {
        pdu.extend_from_slice(&u32::to_le_bytes(v));
    }
    display_control_data(&pdu)
}

/// A DYNVC_DATA (MS-RDPEDYC 2.2.3.2) carrying `pdu` on the channel
/// [`display_control_open`] opened, as [`display_control_caps`] is one: what
/// the `rdpedisp` fuzz target and its seeds hand a session.
pub fn display_control_data(pdu: &[u8]) -> Vec<u8> {
    let mut p = vec![0x30, DISPLAY_DVC_ID]; // Data, cbChId = 1 byte
    p.extend_from_slice(pdu);
    static_channel(DRDYNVC_CHANNEL, &p)
}

/// A network auto-detect request (MS-RDPBCGR 2.2.14.1) behind its security
/// header: `requestType` with `sequenceNumber`, and, with `payload_len`,
/// the 8-byte header's `payloadLength` and that many bytes of zeros after
/// it, as a Bandwidth Measure Payload or a connect-time Stop carries them.
pub fn autodetect_request(seq: u16, request_type: u16, payload_len: Option<u16>) -> Vec<u8> {
    let mut pdu = SEC_AUTODETECT_REQ.to_le_bytes().to_vec();
    pdu.extend_from_slice(&[0, 0]);
    pdu.push(if payload_len.is_some() { 8 } else { 6 });
    pdu.push(0);
    pdu.extend_from_slice(&seq.to_le_bytes());
    pdu.extend_from_slice(&request_type.to_le_bytes());
    if let Some(n) = payload_len {
        pdu.extend_from_slice(&n.to_le_bytes());
        pdu.resize(12 + usize::from(n), 0);
    }
    pdu
}

/// What a frontend's session test needs of the two builders above: the
/// channel opens beside the graphics channel, and then the caps make a layout
/// request possible, with the caps given, while graphics still reach the
/// session. A server opens both, and a DVC Create Request on an id already
/// open replaces that channel (`handle_create`), so display control on the
/// graphics channel's id would take RDPGFX's place and no Resize would come
/// out. The three factors differ so that two of them swapped are seen. A
/// function rather than a test module, which clippy wants at the end of the
/// file, so that it stays beside what it tests.
#[test]
fn display_control_opens_beside_graphics_and_is_ready_with_the_caps_sent() {
    use crate::client::{RdpEvent, RdpSession};
    use crate::protocol::rdpedisp::{DisplayCaps, DisplayControl};

    // Everything the script holds until a read parks on the empty inbox.
    let read_all = |session: &mut RdpSession<Scripted>| {
        let mut events = Vec::new();
        loop {
            let mut read = Box::pin(session.recv_event());
            match poll_once(&mut read) {
                Poll::Pending => break events,
                Poll::Ready(Ok(event)) => events.push(event),
                Poll::Ready(Err(e)) => panic!("the session failed: {e}"),
            }
        }
    };
    let resized = |events: &[RdpEvent]| {
        events.iter().find_map(|e| match e {
            RdpEvent::Resize { width, height, .. } => Some((*width, *height)),
            _ => None,
        })
    };
    let (server, transport) = Harness::new(&Script::default().complete());
    let mut session = block_on(RdpSession::login(transport, &options())).expect("login");
    server.push(&gfx_channel_open());
    read_all(&mut session);
    assert_eq!(session.display_control(), DisplayControl::NotOpened);

    server.push(&display_control_open());
    read_all(&mut session);
    assert_eq!(session.display_control(), DisplayControl::CapsPending);

    server.push(&display_control_caps(3, 4096, 2048));
    read_all(&mut session);
    assert_eq!(
        session.display_control(),
        DisplayControl::Ready(DisplayCaps {
            max_monitors: 3,
            max_area_a: 4096,
            max_area_b: 2048,
        })
    );

    server.push(&gfx_reset_graphics(1280, 800));
    assert_eq!(
        resized(&read_all(&mut session)),
        Some((1280, 800)),
        "the graphics channel is still open beside display control"
    );
}

/// A DVC Data PDU (MS-RDPEDYC 2.2.3.2) carrying `rdpgfx` in one
/// uncompressed ZGFX segment (MS-RDPEGFX 2.2.5.1).
fn gfx_data(rdpgfx: &[u8]) -> Vec<u8> {
    let mut p = vec![0x30, GFX_DVC_ID]; // Data, cbChanId = 1 byte
                                        // A single segment (RDP_SEGMENTED_DATA, MS-RDPEGFX 2.2.5.1) whose bulk
                                        // header is PACKET_COMPR_TYPE_RDP8 without PACKET_COMPRESSED, as
                                        // FreeRDP's ZGFX writes an uncompressed segment (2.2.5.3).
    p.extend_from_slice(&[0xE0, 0x04]);
    p.extend_from_slice(rdpgfx);
    static_channel(DRDYNVC_CHANNEL, &p)
}

/// A DVC Data PDU (MS-RDPEDYC 2.2.3.2) carrying `zgfx` on the graphics
/// channel exactly as given, its RDP_SEGMENTED_DATA descriptor included
/// (MS-RDPEGFX 2.2.5.1): for a payload the client cannot read whole, which
/// loses the ZGFX stream and ends the session (DEC-REQ-004).
pub fn gfx_zgfx_payload(zgfx: &[u8]) -> Vec<u8> {
    let mut p = vec![0x30, GFX_DVC_ID]; // Data, cbChanId = 1 byte
    p.extend_from_slice(zgfx);
    static_channel(DRDYNVC_CHANNEL, &p)
}

/// RDPGFX_HEADER (MS-RDPEGFX 2.2.1.5) in front of `body`.
fn gfx_pdu(cmd_id: u16, body: &[u8]) -> Vec<u8> {
    let mut v = cmd_id.to_le_bytes().to_vec();
    v.extend_from_slice(&0u16.to_le_bytes()); // flags
    let pdu_length = u32::try_from(8 + body.len()).expect("a pduLength within a UINT32");
    v.extend_from_slice(&pdu_length.to_le_bytes());
    v.extend_from_slice(body);
    v
}

/// A RESET_GRAPHICS (MS-RDPEGFX 2.2.2.14) for a one-monitor desktop: the
/// server changed the size the client draws at.
///
/// Its one monitor is a TS_MONITOR_DEF of zeros: inclusive bounds (0, 0) to
/// (0, 0), one pixel, and no flags, so not the primary. That is what it has
/// always listed and what the scripts built on it are pinned to; a test that
/// needs the monitors to mean something uses [`gfx_reset_graphics_with`].
pub fn gfx_reset_graphics(width: u16, height: u16) -> Vec<u8> {
    let one_pixel = MonitorArea {
        left: 0,
        top: 0,
        width: 1,
        height: 1,
        primary: false,
    };
    gfx_reset_graphics_with(u32::from(width), u32::from(height), &[one_pixel])
}

/// A RESET_GRAPHICS (MS-RDPEGFX 2.2.2.14) of a `width` x `height` graphics
/// output buffer whose `monitorDefArray` lists `monitors`, in that order:
/// the server's layout, which a frontend matches its own monitors to.
///
/// Each monitor goes out as a TS_MONITOR_DEF (MS-RDPBCGR 2.2.1.3.6.1): four
/// signed 32-bit bounds, of which `right` and `bottom` are inclusive, then a
/// flags word carrying TS_MONITOR_PRIMARY (1) for the primary. `width` and
/// `height` are the wire's UINT32s, unchecked against the spec's 32766
/// ("the maximum allowed width"), so a test can send one past it.
///
/// Shorter than the spec's PDU: 2.2.2.14 says it "MUST be 340 bytes", with a
/// `pad` after the array and a `pduLength` of 340, and this sends no pad and
/// a `pduLength` of what is there. The client reads nothing after the array
/// (`rdpgfx::reset`), and every script built on [`gfx_reset_graphics`] has
/// always had these bytes.
///
/// # Panics
///
/// On a monitor whose size or inclusive corner does not fit an `i32`, which
/// no real server sends.
pub fn gfx_reset_graphics_with(width: u32, height: u32, monitors: &[MonitorArea]) -> Vec<u8> {
    let last = |first: i32, len: u32| {
        i32::try_from(len)
            .ok()
            .and_then(|len| first.checked_add(len - 1))
            .expect("a TS_MONITOR_DEF bound fits an i32")
    };
    let mut b = width.to_le_bytes().to_vec();
    b.extend_from_slice(&height.to_le_bytes());
    let count = u32::try_from(monitors.len()).expect("a monitorCount within a UINT32");
    b.extend_from_slice(&count.to_le_bytes()); // monitorCount
    for m in monitors {
        let (right, bottom) = (last(m.left, m.width), last(m.top, m.height));
        for bound in [m.left, m.top, right, bottom] {
            b.extend_from_slice(&bound.to_le_bytes());
        }
        b.extend_from_slice(&u32::from(m.primary).to_le_bytes()); // flags
    }
    gfx_data(&gfx_pdu(0x000E, &b))
}

/// The Annex B H.264 key frame [`gfx_h264_key_frame`] carries.
pub const H264_KEY_FRAME: [u8; 8] = [0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00];

/// Where [`gfx_h264_key_frame`]'s surface is mapped on the desktop, which is
/// where the frame is drawn.
pub const H264_FRAME_ORIGIN: (u16, u16) = (30, 40);

/// One AVC420 key frame (MS-RDPEGFX 2.2.2.1, codec 0x000B): a 64x64 surface
/// mapped to [`H264_FRAME_ORIGIN`], then [`H264_KEY_FRAME`] wired to it.
///
/// Core links no codec, so this comes out of `recv_event` as
/// [`crate::RdpEvent::H264Nal`], for the browser to decode with WebCodecs.
pub fn gfx_h264_key_frame() -> Vec<u8> {
    let mut stream = gfx_pdu(
        0x0009,
        &[
            &1u16.to_le_bytes()[..],
            &64u16.to_le_bytes(),
            &64u16.to_le_bytes(),
            &[0x20],
        ]
        .concat(),
    );
    let mut map = 1u16.to_le_bytes().to_vec();
    map.extend_from_slice(&0u16.to_le_bytes()); // reserved
    map.extend_from_slice(&u32::from(H264_FRAME_ORIGIN.0).to_le_bytes());
    map.extend_from_slice(&u32::from(H264_FRAME_ORIGIN.1).to_le_bytes());
    stream.extend(gfx_pdu(0x000F, &map));

    // RDPGFX_AVC420_BITMAP_STREAM (2.2.4.4): one region, its quantization
    // and quality byte pair, then the NAL units.
    let region = (16u16, 16u16, 48u16, 48u16);
    let mut avc = 1u32.to_le_bytes().to_vec();
    for v in [region.0, region.1, region.2, region.3] {
        avc.extend_from_slice(&v.to_le_bytes());
    }
    avc.extend_from_slice(&[0x16, 0x64]);
    avc.extend_from_slice(&H264_KEY_FRAME);

    let mut wts1 = 1u16.to_le_bytes().to_vec(); // surfaceId
    wts1.extend_from_slice(&0x000Bu16.to_le_bytes()); // codecId AVC420
    wts1.push(0x20); // PIXEL_FORMAT_XRGB_8888
    for v in [region.0, region.1, region.2, region.3] {
        wts1.extend_from_slice(&v.to_le_bytes());
    }
    let avc_len = u32::try_from(avc.len()).expect("a bitmapDataLength within a UINT32");
    wts1.extend_from_slice(&avc_len.to_le_bytes());
    wts1.extend_from_slice(&avc);
    stream.extend(gfx_pdu(0x0001, &wts1));
    gfx_data(&stream)
}

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// A Server Redirection PDU (MS-RDPBCGR 2.2.13.1) carrying a LoadBalanceInfo
/// routing token and one-time credentials, on the io channel.
pub fn redirection(session_id: u32, token: &[u8], user: &str, password: &str) -> Vec<u8> {
    redirection_pdu(session_id, token, user, password, None)
}

/// [`redirection`] with a RedirectionGuid too, as grd's handover carries:
/// what a redirected login signs in with over RDSTLS (MS-RDPBCGR 5.4.5.3).
pub fn redirection_with_guid(
    session_id: u32,
    token: &[u8],
    user: &str,
    password: &str,
    guid: &[u8],
) -> Vec<u8> {
    redirection_pdu(session_id, token, user, password, Some(guid))
}

/// The RDSTLS Capabilities PDU grd 51.0 sent (MS-RDPBCGR 2.2.17.1): version
/// 1 and 2 supported, `01 00 01 00 01 00 03 00`.
pub fn rdstls_capabilities() -> Vec<u8> {
    Capabilities {
        supported_versions: 0x0003,
    }
    .build()
    .to_vec()
}

/// An RDSTLS Authentication Response PDU (MS-RDPBCGR 2.2.17.4) with
/// `result_code`, 0 for success.
pub fn rdstls_response(result_code: u32) -> Vec<u8> {
    AuthResponse { result_code }.build().to_vec()
}

fn redirection_pdu(
    session_id: u32,
    token: &[u8],
    user: &str,
    password: &str,
    guid: Option<&[u8]>,
) -> Vec<u8> {
    let mut flags = LB_LOAD_BALANCE_INFO | LB_USERNAME | LB_PASSWORD;
    if guid.is_some() {
        flags |= LB_REDIRECTION_GUID;
    }
    let mut rest = session_id.to_le_bytes().to_vec();
    rest.extend_from_slice(&flags.to_le_bytes());
    // In the order 2.2.13.1 lists them: RedirectionGuid comes after the
    // Password (TargetFQDN, TargetNetBiosName and TsvUrl are absent).
    let (user, password) = (utf16z(user), utf16z(password));
    for field in [token, &user, &password].into_iter().chain(guid) {
        let len = u32::try_from(field.len()).expect("a field length within a UINT32");
        rest.extend_from_slice(&len.to_le_bytes());
        rest.extend_from_slice(field);
    }
    let mut body = vec![0, 0]; // pad2Octets
    body.extend_from_slice(&SEC_REDIRECTION_PKT.to_le_bytes());
    let length = u16::try_from(rest.len() + 4).expect("a redirection length within a UINT16");
    body.extend_from_slice(&length.to_le_bytes());
    body.extend_from_slice(&rest);
    mcs_indication(
        IO_CHANNEL,
        &[
            ShareControlHeader::build(PDUTYPE_SERVER_REDIR_PKT, IO_CHANNEL, body.len()),
            body,
        ]
        .concat(),
    )
}

// ── one program in place of a desktop (MS-RDPERP) ───────────────────────

/// The channel id a script gives `rail`: past the ids of a login's others.
pub const RAIL_CHANNEL: u16 = 1010;

/// The server's Handshake PDU on `rail` (MS-RDPERP 2.2.2.2.1), as 4.2.1
/// captured it.
pub fn rail_handshake() -> Vec<u8> {
    static_channel(RAIL_CHANNEL, &[0x05, 0, 8, 0, 0x71, 0x17, 0, 0])
}

/// A Server Execute Result PDU on `rail` (2.2.2.3.2) with `result` as its
/// ExecResult.
pub fn program_result(result: u16) -> Vec<u8> {
    let mut pdu = vec![0x80, 0, 0x10, 0, 0, 0];
    pdu.extend_from_slice(&result.to_le_bytes());
    pdu.extend_from_slice(&[0; 8]);
    static_channel(RAIL_CHANNEL, &pdu)
}

/// The windows there are, as a server lists them from the start (1.3.2.3):
/// each `id` an ordinary program's window, on screen, that can be made to
/// fill the desktop. One fast-path orders update (MS-RDPEGDI 2.2.2.2).
pub fn program_windows(ids: &[u32]) -> Vec<u8> {
    let (number, orders) = window_list(ids);
    fastpath_update(0x00, &[number.to_le_bytes().as_slice(), &orders].concat())
}

/// [`program_windows`] as a slow-path Update PDU (MS-RDPEGDI 2.2.2.1).
pub fn program_windows_slow_path(ids: &[u32]) -> Vec<u8> {
    let (number, orders) = window_list(ids);
    // updateType, pad2OctetsA, numberOrders, pad2OctetsB.
    let mut body = vec![0, 0, 0, 0];
    body.extend_from_slice(&number.to_le_bytes());
    body.extend_from_slice(&[0, 0]);
    body.extend_from_slice(&orders);
    mcs_indication(IO_CHANNEL, &data_pdu(0x0003_0003, 2, &body))
}

fn window_list(ids: &[u32]) -> (u16, Vec<u8>) {
    use crate::protocol::rail::orders::{build_desktop, build_window, Desktop, Fields};
    let window = Fields {
        owner: Some(0),
        style: Some((0x000F_0000, 0)),
        show: Some(5),
        size: Some((946, 572)),
    };
    let mut orders = build_desktop(Desktop {
        hooked: true,
        list_began: true,
        ..Desktop::default()
    });
    for id in ids {
        orders.extend(build_window(*id, true, &window));
    }
    orders.extend(build_desktop(Desktop {
        list_completed: true,
        ..Desktop::default()
    }));
    let number = u16::try_from(ids.len() + 2).expect("a few windows");
    (number, orders)
}

/// The server's side of a whole connection sequence, in the order the client
/// reads it.
pub struct Script {
    /// What the Connection Confirm selects; `None` sends no RDP_NEG_RSP.
    /// [`PROTOCOL_HYBRID`] runs the client through CredSSP against [`Nla`].
    pub protocol: Option<u32>,
    /// The MCS message channel the Connect Response advertises, if any.
    pub msg_channel: Option<u16>,
    /// The share id the server activates with.
    pub share_id: u32,
    /// Whether the Demand Active advertises `INPUT_FLAG_FASTPATH_INPUT2`,
    /// which is what decides the form the client's input goes out in. Off by
    /// default so the scripts a test writes keep their old shape; a real
    /// server says yes.
    pub fastpath_input: bool,
    /// Whether the Demand Active advertises `INPUT_FLAG_UNICODE`, as grd's
    /// does: the server takes characters. Off by default, as above; the
    /// fast-path set says it whatever this is.
    pub unicode_input: bool,
    /// The static channel ids the Connect Response hands out, in the order
    /// the client names its channels: login pairs the two by position
    /// (MS-RDPBCGR 2.2.1.4.4), and one join confirm follows for each.
    /// [`CHANNELS`] by default, for the rdpsnd and drdynvc a default login
    /// names.
    pub channels: Vec<u16>,
    /// The ResultCode of the RDSTLS Authentication Response a script that
    /// selects [`PROTOCOL_RDSTLS`] answers with: 0, success, by default.
    pub rdstls_result: u32,
    /// The clientRequestedProtocols the Server Core Data echoes (MS-RDPBCGR
    /// 2.2.1.4.2): `None`, the field left out, by default.
    pub echoed_protocols: Option<u32>,
    /// The RailSupportLevel of the two capability sets of a server that
    /// opens single programs (MS-RDPERP 2.2.1.1), or `None` for a Demand
    /// Active without them, by default.
    pub programs: Option<u32>,
}

impl Default for Script {
    fn default() -> Self {
        Script {
            protocol: Some(PROTOCOL_SSL),
            msg_channel: None,
            share_id: 0x0003_0003,
            fastpath_input: false,
            unicode_input: false,
            channels: CHANNELS.to_vec(),
            rdstls_result: 0,
            echoed_protocols: None,
            programs: None,
        }
    }
}

impl Script {
    /// The sequence a browser session really runs: CredSSP over the proxy's
    /// TLS leg.
    pub fn with_nla() -> Self {
        Script {
            protocol: Some(PROTOCOL_HYBRID),
            ..Script::default()
        }
    }

    /// [`Script::with_nla`] for a login that names `cliprdr`, which it does
    /// after rdpsnd, when `audio` is on, and drdynvc: [`RDPSND_CHANNEL`],
    /// [`DRDYNVC_CHANNEL`] and [`CLIPRDR_CHANNEL`], or the last two with
    /// audio off.
    pub fn with_clipboard(audio: bool) -> Self {
        let channels = if audio {
            vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, CLIPRDR_CHANNEL]
        } else {
            vec![DRDYNVC_CHANNEL, CLIPRDR_CHANNEL]
        };
        Script {
            channels,
            ..Script::with_nla()
        }
    }

    /// Everything up to and including the channel join confirms.
    pub fn until_joined(&self) -> Vec<u8> {
        let mut bytes = connection_confirm(self.protocol);
        if self.protocol == Some(PROTOCOL_HYBRID) {
            // Only the CHALLENGE: the TSRequest that answers the AUTHENTICATE
            // has to seal the public key under the session key that
            // AUTHENTICATE carries (SEC-02), so `Nla` builds it when the
            // AUTHENTICATE goes out.
            bytes.extend(ts_request(&fake_server::challenge()));
        }
        if self.protocol == Some(PROTOCOL_RDSTLS) {
            // Inside the TLS, before MCS: the server's capabilities, then its
            // answer to the client's request (MS-RDPBCGR 5.4.5.3.1).
            bytes.extend(rdstls_capabilities());
            bytes.extend(rdstls_response(self.rdstls_result));
            if self.rdstls_result != 0 {
                // A server that refuses drops the connection.
                return bytes;
            }
        }
        bytes.extend(connect_response_echoing(
            0,
            &self.channels,
            self.msg_channel,
            self.echoed_protocols,
        ));
        bytes.extend(attach_user_confirm(USER_CHANNEL - 1001));
        // In the order login joins: the user channel, the I/O channel, the
        // message channel, then the static channels as the server listed
        // them.
        let joins = [USER_CHANNEL, IO_CHANNEL]
            .into_iter()
            .chain(self.msg_channel)
            .chain(self.channels.iter().copied());
        for channel in joins {
            bytes.extend(channel_join_confirm(channel));
        }
        bytes
    }

    /// Up to and including the Demand Active.
    pub fn until_demand_active(&self) -> Vec<u8> {
        let mut bytes = self.until_joined();
        bytes.extend(license_valid_client());
        // The spec's 0x0035 has UNICODE among its bits already; without
        // fast-path, SCANCODES | UNICODE.
        let active = match (self.fastpath_input, self.unicode_input) {
            _ if self.programs.is_some() => {
                demand_active_with_programs(self.share_id, self.programs.unwrap_or_default())
            }
            (true, _) => demand_active_with_fastpath(self.share_id),
            (false, true) => demand_active_with_input(self.share_id, 0x0011),
            (false, false) => demand_active(self.share_id),
        };
        bytes.extend(mcs_indication(IO_CHANNEL, &active));
        bytes
    }

    /// The whole sequence, ending with the FontMap: a script that takes
    /// `RdpSession::login` to a ready session.
    pub fn complete(&self) -> Vec<u8> {
        let mut bytes = self.until_demand_active();
        bytes.extend(fontmap(self.share_id));
        bytes
    }
}

// ── the clipboard channel's fixtures (MS-RDPECLIP) ──────────────────────
//
// Section 4's annotated dumps as the literal bytes the specification prints,
// which the clipboard's builders and parsers are held to: CLAUDE.md trusts
// the dumps over the diagrams, and the bytes over the annotations beside
// them. Each is one whole clipboard PDU, CLIPRDR_HEADER first, and laid out
// sixteen bytes a row as the specification prints it, so that it can be
// checked against the page line by line; hence `rustfmt::skip`.

/// MS-RDPECLIP 4.1.1, a server's Clipboard Capabilities PDU: one General
/// set, version 2, generalFlags `0x0E` (long format names, stream file
/// copy, no file paths).
#[rustfmt::skip]
pub const RDPECLIP_4_1_1: [u8; 24] = [
    0x07, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x0c, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x0e, 0x00, 0x00, 0x00,
];

/// MS-RDPECLIP 4.1.2, the Monitor Ready PDU: a header and nothing else.
#[rustfmt::skip]
pub const RDPECLIP_4_1_2: [u8; 8] = [
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// MS-RDPECLIP 4.1.3, a client's Clipboard Capabilities PDU, the same bytes
/// as 4.1.1's. This client sends `0x02` or `0x00` where it has `0x0E`.
#[rustfmt::skip]
pub const RDPECLIP_4_1_3: [u8; 24] = [
    0x07, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x0c, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x0e, 0x00, 0x00, 0x00,
];

/// MS-RDPECLIP 4.1.5, a long-name Format List of four entries: `0xC004`
/// "Native", then 3, 8 and 17 unnamed.
#[rustfmt::skip]
pub const RDPECLIP_4_1_5: [u8; 44] = [
    0x02, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x04, 0xc0, 0x00, 0x00, 0x4e, 0x00, 0x61, 0x00,
    0x74, 0x00, 0x69, 0x00, 0x76, 0x00, 0x65, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// MS-RDPECLIP 4.1.6, the Format List Response PDU with CB_RESPONSE_OK.
#[rustfmt::skip]
pub const RDPECLIP_4_1_6: [u8; 8] = [
    0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// MS-RDPECLIP 4.2.1, a long-name Format List of ten entries: `0xC08A`
/// "Rich Text Format", `0xC145` "Rich Text Format Without Objects", `0xC143`
/// "RTF As Text", 1, 13, `0xC004` "Native", `0xC00E` "Object Descriptor",
/// 3, 16 and 7.
#[rustfmt::skip]
pub const RDPECLIP_4_2_1: [u8; 232] = [
    0x02, 0x00, 0x00, 0x00, 0xe0, 0x00, 0x00, 0x00, 0x8a, 0xc0, 0x00, 0x00, 0x52, 0x00, 0x69, 0x00,
    0x63, 0x00, 0x68, 0x00, 0x20, 0x00, 0x54, 0x00, 0x65, 0x00, 0x78, 0x00, 0x74, 0x00, 0x20, 0x00,
    0x46, 0x00, 0x6f, 0x00, 0x72, 0x00, 0x6d, 0x00, 0x61, 0x00, 0x74, 0x00, 0x00, 0x00, 0x45, 0xc1,
    0x00, 0x00, 0x52, 0x00, 0x69, 0x00, 0x63, 0x00, 0x68, 0x00, 0x20, 0x00, 0x54, 0x00, 0x65, 0x00,
    0x78, 0x00, 0x74, 0x00, 0x20, 0x00, 0x46, 0x00, 0x6f, 0x00, 0x72, 0x00, 0x6d, 0x00, 0x61, 0x00,
    0x74, 0x00, 0x20, 0x00, 0x57, 0x00, 0x69, 0x00, 0x74, 0x00, 0x68, 0x00, 0x6f, 0x00, 0x75, 0x00,
    0x74, 0x00, 0x20, 0x00, 0x4f, 0x00, 0x62, 0x00, 0x6a, 0x00, 0x65, 0x00, 0x63, 0x00, 0x74, 0x00,
    0x73, 0x00, 0x00, 0x00, 0x43, 0xc1, 0x00, 0x00, 0x52, 0x00, 0x54, 0x00, 0x46, 0x00, 0x20, 0x00,
    0x41, 0x00, 0x73, 0x00, 0x20, 0x00, 0x54, 0x00, 0x65, 0x00, 0x78, 0x00, 0x74, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0d, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0xc0, 0x00, 0x00,
    0x4e, 0x00, 0x61, 0x00, 0x74, 0x00, 0x69, 0x00, 0x76, 0x00, 0x65, 0x00, 0x00, 0x00, 0x0e, 0xc0,
    0x00, 0x00, 0x4f, 0x00, 0x62, 0x00, 0x6a, 0x00, 0x65, 0x00, 0x63, 0x00, 0x74, 0x00, 0x20, 0x00,
    0x44, 0x00, 0x65, 0x00, 0x73, 0x00, 0x63, 0x00, 0x72, 0x00, 0x69, 0x00, 0x70, 0x00, 0x74, 0x00,
    0x6f, 0x00, 0x72, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// MS-RDPECLIP 4.2.2, the Format List Response PDU with CB_RESPONSE_OK: the
/// same bytes as 4.1.6's.
#[rustfmt::skip]
pub const RDPECLIP_4_2_2: [u8; 8] = [
    0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// MS-RDPECLIP 4.4.1, a Format Data Request for CF_UNICODETEXT (13).
#[rustfmt::skip]
pub const RDPECLIP_4_4_1: [u8; 12] = [
    0x04, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x0d, 0x00, 0x00, 0x00,
];

/// MS-RDPECLIP 4.4.2, the Format Data Response with CB_RESPONSE_OK that
/// answers it: "hello world" as CF_UNICODETEXT, 24 bytes with its NUL. The
/// specification prints it from offset `0x10`; these are its bytes.
#[rustfmt::skip]
pub const RDPECLIP_4_4_2: [u8; 32] = [
    0x05, 0x00, 0x01, 0x00, 0x18, 0x00, 0x00, 0x00, 0x68, 0x00, 0x65, 0x00, 0x6c, 0x00, 0x6c, 0x00,
    0x6f, 0x00, 0x20, 0x00, 0x77, 0x00, 0x6f, 0x00, 0x72, 0x00, 0x6c, 0x00, 0x64, 0x00, 0x00, 0x00,
];

/// MS-RDPECLIP 4.5.1, a long-name Format List of one entry, `0xC079`
/// "FileGroupDescriptorW": files, which a text-only client parses and
/// ignores. Its annotation gives dataLen as `7a 00 00 00`; the dump's bytes,
/// `2e 00 00 00`, are right, since 46 bytes follow the header.
#[rustfmt::skip]
pub const RDPECLIP_4_5_1: [u8; 54] = [
    0x02, 0x00, 0x00, 0x00, 0x2e, 0x00, 0x00, 0x00, 0x79, 0xc0, 0x00, 0x00, 0x46, 0x00, 0x69, 0x00,
    0x6c, 0x00, 0x65, 0x00, 0x47, 0x00, 0x72, 0x00, 0x6f, 0x00, 0x75, 0x00, 0x70, 0x00, 0x44, 0x00,
    0x65, 0x00, 0x73, 0x00, 0x63, 0x00, 0x72, 0x00, 0x69, 0x00, 0x70, 0x00, 0x74, 0x00, 0x6f, 0x00,
    0x72, 0x00, 0x57, 0x00, 0x00, 0x00,
];

/// MS-RDPECLIP 4.4.3.1, a File Contents Request for the size of the file at
/// index 1, stream 2: FILECONTENTS_SIZE, positions 0, cbRequested 8.
#[rustfmt::skip]
pub const RDPECLIP_4_4_3_1: [u8; 32] = [
    0x08, 0x00, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00,
];

/// MS-RDPECLIP 4.4.3.2, a File Contents Request for 65,536 bytes of the file
/// at index 1 from position 0, stream 2: FILECONTENTS_RANGE.
#[rustfmt::skip]
pub const RDPECLIP_4_4_3_2: [u8; 32] = [
    0x08, 0x00, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
];

/// MS-RDPECLIP 4.4.4.1, a File Contents Response to 4.4.3.1: OK, stream 2,
/// the size 44 as a u64.
#[rustfmt::skip]
pub const RDPECLIP_4_4_4_1: [u8; 20] = [
    0x09, 0x00, 0x01, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00,
];

/// MS-RDPECLIP 4.4.4.2, a File Contents Response to 4.4.3.2: OK, stream 2,
/// the 44 bytes "The quick brown fox jumps over the lazy dog.".
#[rustfmt::skip]
pub const RDPECLIP_4_4_4_2: [u8; 56] = [
    0x09, 0x00, 0x01, 0x00, 0x30, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x54, 0x68, 0x65, 0x20,
    0x71, 0x75, 0x69, 0x63, 0x6b, 0x20, 0x62, 0x72, 0x6f, 0x77, 0x6e, 0x20, 0x66, 0x6f, 0x78, 0x20,
    0x6a, 0x75, 0x6d, 0x70, 0x73, 0x20, 0x6f, 0x76, 0x65, 0x72, 0x20, 0x74, 0x68, 0x65, 0x20, 0x6c,
    0x61, 0x7a, 0x79, 0x20, 0x64, 0x6f, 0x67, 0x2e,
];

/// gnome-remote-desktop 51.0's Clipboard Capabilities PDU, **measured**, not
/// specified: the same bytes on all 15 greeter and 3 user-session
/// connections of spike A (`docs/design/2026-09-28-clipboard.md`). One
/// General set, version 2, generalFlags `0x3E`: long format names and the
/// four file bits, as `grd-clipboard-rdp.c` sets them.
#[rustfmt::skip]
pub const GRD_CLIPRDR_CAPS: [u8; 24] = [
    0x07, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x0c, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x3e, 0x00, 0x00, 0x00,
];

/// Every form in which a log line could carry the clipboard text `marker`,
/// for the tests that hold "never log clipboard contents": the text itself;
/// then its UTF-8 and its UTF-16LE encodings, the first eight bytes of each,
/// as a transport's hex dump prints them (`6d 00 61 00`), and as `{:02x?}`
/// (`6d, 00, 61, 00`), `{:?}` (`109, 0, 97, 0`), `{:x?}` (`6d, 0, 61, 0`),
/// `{:X?}` (`6D, 0, 61, 0`) and `{:02X?}` (`6D, 00, 61, 00`) print them;
/// then those UTF-16LE bytes decoded lossily as text, as `{}` prints them,
/// with a NUL after each ASCII character, and as `{:?}` does (`m\0a\0`). In
/// that order, each form once: for UTF-8, whose bytes are under 0x10 only in
/// a control character, `{:x?}` is `{:02x?}` and `{:X?}` is `{:02X?}`.
///
/// A no-log test searches every record for all of them, after showing that
/// the records it searches were captured at all. Use a marker that starts
/// with eight ASCII characters or more and that nothing else in the session
/// spells, so that each form is specific to it, and so that its UTF-16 code
/// units printed as numbers, which are its first characters' bytes, are
/// among the forms too.
///
/// `remo-proxy/tests/clipboard_marker` writes these out again, since the
/// proxy does not depend on core; a test on each side pins the same list for
/// the proxy's marker.
///
/// # Panics
///
/// On an empty marker, whose forms would match every line.
pub fn marker_forms(marker: &str) -> Vec<String> {
    assert!(!marker.is_empty(), "an empty marker matches every line");
    // What a printer writes of the bytes alone, without the brackets it puts
    // around a whole slice: the marker's bytes sit among others in a buffer.
    let listed = |rendered: String| rendered[1..rendered.len() - 1].to_string();
    let utf16: Vec<u8> = marker.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut forms = vec![marker.to_string()];
    for encoding in [marker.as_bytes(), &utf16[..]] {
        let head = &encoding[..encoding.len().min(8)];
        let dump: Vec<String> = head.iter().map(|b| format!("{b:02x}")).collect();
        forms.push(dump.join(" "));
        forms.push(listed(format!("{head:02x?}")));
        forms.push(listed(format!("{head:?}")));
        forms.push(listed(format!("{head:x?}")));
        forms.push(listed(format!("{head:X?}")));
        forms.push(listed(format!("{head:02X?}")));
    }
    let text = String::from_utf8_lossy(&utf16[..utf16.len().min(8)]);
    forms.push(text.to_string());
    let quoted = format!("{text:?}");
    forms.push(quoted[1..quoted.len() - 1].to_string());
    let mut seen = std::collections::HashSet::new();
    forms.retain(|form| seen.insert(form.clone()));
    forms
}

// ── driving futures without a runtime ───────────────────────────────────

/// Poll `fut` once with a no-op waker. Every read the script covers is ready
/// in that poll, so one poll runs the client as far as the script goes.
pub fn poll_once<F: Future>(fut: &mut Pin<Box<F>>) -> Poll<F::Output> {
    fut.as_mut().poll(&mut Context::from_waker(Waker::noop()))
}

/// [`poll_once`] on a fresh future, panicking if it parks.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = Box::pin(fut);
    match poll_once(&mut fut) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("future pended on a synchronous transport"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le16(b: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([b[at], b[at + 1]])
    }

    fn le32(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    /// CH-62: a builder handed a payload its length field cannot say panics
    /// rather than writing a length that wrapped.
    #[test]
    #[should_panic(expected = "a TPKT length")]
    fn a_tpkt_past_its_length_field_panics() {
        tpkt(&vec![0; 70_000]);
    }

    #[test]
    #[should_panic(expected = "a PER length")]
    fn an_mcs_indication_past_the_per_length_panics() {
        mcs_indication(IO_CHANNEL, &[0; 0x4000]);
    }

    /// CH-62: from 126 bytes of update a fast-path frame's length takes the
    /// two-byte form (MS-RDPBCGR 2.2.9.1.2, `length1` and `length2`).
    #[test]
    fn a_long_fastpath_update_uses_the_two_byte_length() {
        for payload_len in [0, 124, 125, 200, 10_000] {
            let frame = fastpath_update(0x01, &vec![0; payload_len]);
            let total = if frame[1] & 0x80 == 0 {
                usize::from(frame[1])
            } else {
                (usize::from(frame[1] & 0x7F) << 8) | usize::from(frame[2])
            };
            assert_eq!(total, frame.len(), "a payload of {payload_len} bytes");
        }
    }

    /// Each dump is one whole clipboard PDU: its CLIPRDR_HEADER names the
    /// type the section says and counts every byte after the header, so a
    /// row dropped or doubled in transcription fails here rather than in a
    /// parser test that would blame the parser.
    #[test]
    fn every_clipboard_dump_is_one_whole_pdu() {
        for (section, dump, msg_type, flags) in [
            ("4.1.1", &RDPECLIP_4_1_1[..], 7, 0),
            ("4.1.2", &RDPECLIP_4_1_2[..], 1, 0),
            ("4.1.3", &RDPECLIP_4_1_3[..], 7, 0),
            ("4.1.5", &RDPECLIP_4_1_5[..], 2, 0),
            ("4.1.6", &RDPECLIP_4_1_6[..], 3, 1),
            ("4.2.1", &RDPECLIP_4_2_1[..], 2, 0),
            ("4.2.2", &RDPECLIP_4_2_2[..], 3, 1),
            ("4.4.1", &RDPECLIP_4_4_1[..], 4, 0),
            ("4.4.2", &RDPECLIP_4_4_2[..], 5, 1),
            ("4.4.3.1", &RDPECLIP_4_4_3_1[..], 8, 0),
            ("4.4.3.2", &RDPECLIP_4_4_3_2[..], 8, 0),
            ("4.4.4.1", &RDPECLIP_4_4_4_1[..], 9, 1),
            ("4.4.4.2", &RDPECLIP_4_4_4_2[..], 9, 1),
            ("4.5.1", &RDPECLIP_4_5_1[..], 2, 0),
            ("grd", &GRD_CLIPRDR_CAPS[..], 7, 0),
        ] {
            assert_eq!(le16(dump, 0), msg_type, "{section} msgType");
            assert_eq!(le16(dump, 2), flags, "{section} msgFlags");
            assert_eq!(le32(dump, 4) as usize, dump.len() - 8, "{section} dataLen");
        }
    }

    /// The sizes the design quotes, so a fixture and the text that cites it
    /// agree.
    #[test]
    fn the_dumps_have_the_sizes_the_design_quotes() {
        assert_eq!(RDPECLIP_4_1_5.len(), 44);
        assert_eq!(RDPECLIP_4_2_1.len(), 232);
        assert_eq!(RDPECLIP_4_4_2.len(), 32);
        // 4.5.1's annotation reads `7a 00 00 00 -> dataLen = 0x2e`; the dump's
        // bytes are `2e 00 00 00`, and 46 = 4 + 42 is what follows them.
        assert_eq!(le32(&RDPECLIP_4_5_1, 4), 0x2e);
    }

    /// The forms of a short marker, each printer's once: `{:x?}` and
    /// `{:02x?}` part only on a byte under 0x10, which UTF-8 text has only
    /// for a control character, so for the UTF-8 encoding they are one form,
    /// and so are `{:X?}` and `{:02X?}`.
    #[test]
    fn a_markers_forms_are_the_text_and_its_bytes_as_each_printer_writes_them() {
        assert_eq!(
            marker_forms("ma"),
            [
                "ma",
                "6d 61",
                "6d, 61",
                "109, 97",
                "6D, 61",
                "6d 00 61 00",
                "6d, 00, 61, 00",
                "109, 0, 97, 0",
                "6d, 0, 61, 0",
                "6D, 0, 61, 0",
                "6D, 00, 61, 00",
                "m\0a\0",
                "m\\0a\\0",
            ]
        );
    }

    /// The proxy's marker, whose forms `remo-proxy/tests/clipboard_marker`
    /// writes out again, since the proxy does not depend on core: the same
    /// list is pinned there, so that neither copy drifts from it. Only the
    /// first eight bytes of each encoding are looked for.
    #[test]
    fn the_proxys_marker_has_the_forms_its_copy_pins() {
        assert_eq!(
            marker_forms("clip-marker åäö 🦀 7f3a"),
            [
                "clip-marker åäö 🦀 7f3a",
                "63 6c 69 70 2d 6d 61 72",
                "63, 6c, 69, 70, 2d, 6d, 61, 72",
                "99, 108, 105, 112, 45, 109, 97, 114",
                "63, 6C, 69, 70, 2D, 6D, 61, 72",
                "63 00 6c 00 69 00 70 00",
                "63, 00, 6c, 00, 69, 00, 70, 00",
                "99, 0, 108, 0, 105, 0, 112, 0",
                "63, 0, 6c, 0, 69, 0, 70, 0",
                "63, 0, 6C, 0, 69, 0, 70, 0",
                "63, 00, 6C, 00, 69, 00, 70, 00",
                "c\0l\0i\0p\0",
                "c\\0l\\0i\\0p\\0",
            ]
        );
    }

    /// `rendered` without the brackets or quotes its printer puts around a
    /// whole value, which a value holding the marker's bytes among others
    /// does not have around them.
    fn inner(rendered: &str) -> &str {
        rendered
            .strip_prefix(['[', '"'])
            .and_then(|r| r.strip_suffix([']', '"']))
            .unwrap_or(rendered)
    }

    proptest::proptest! {
        /// Wherever the marker's bytes sit in a buffer, what each printer
        /// writes of the buffer holds what it writes of the marker's first
        /// eight bytes, and that is one of the marker's forms, so a no-log
        /// test that finds none of them has really looked: a transport's hex
        /// dump, `{:02x?}`, `{:?}`, `{:x?}`, `{:X?}` and `{:02X?}` of either
        /// encoding, and the UTF-16LE bytes decoded lossily as text and
        /// printed with `{}` and with `{:?}` (the review's privacy-2).
        #[test]
        fn each_form_is_found_in_what_its_printer_writes(
            marker in "[a-zåäö😀]{8,12}",
            before in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..16),
            after in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..16),
        ) {
            let forms = marker_forms(&marker);
            let utf16: Vec<u8> = marker.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let printers: [fn(&[u8]) -> String; 6] = [
                |b| b.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "),
                |b| format!("{b:02x?}"),
                |b| format!("{b:?}"),
                |b| format!("{b:x?}"),
                |b| format!("{b:X?}"),
                |b| format!("{b:02X?}"),
            ];
            for encoding in [marker.as_bytes(), &utf16[..]] {
                let buffer = [&before[..], encoding, &after[..]].concat();
                for print in printers {
                    let form = print(&encoding[..8]);
                    let form = inner(&form);
                    proptest::prop_assert!(forms.iter().any(|f| f == form), "{form:?} missing");
                    proptest::prop_assert!(print(&buffer).contains(form), "{form:?} not found");
                }
            }
            // None of these markers starts with a UTF-8 continuation byte, so
            // nothing before it can take its first byte into a character.
            let buffer = [&before[..], &utf16[..], &after[..]].concat();
            let text = String::from_utf8_lossy(&buffer);
            let head = String::from_utf8_lossy(&utf16[..8]);
            for (whole, form) in [
                (format!("{text}"), format!("{head}")),
                (format!("{text:?}"), format!("{head:?}")),
            ] {
                let form = inner(&form);
                proptest::prop_assert!(forms.iter().any(|f| f == form), "{form:?} missing");
                proptest::prop_assert!(whole.contains(form), "{form:?} not found");
            }
        }
    }

    /// The TPKT frames (RFC 1006, a big-endian length at bytes 2 and 3) of
    /// a stream the scripted server would send.
    fn tpkt_frames(mut stream: &[u8]) -> Vec<Vec<u8>> {
        let mut frames = Vec::new();
        while !stream.is_empty() {
            let len = usize::from(u16::from_be_bytes([stream[2], stream[3]]));
            frames.push(stream[..len].to_vec());
            stream = &stream[len..];
        }
        frames
    }

    /// The replay writes gnome-remote-desktop's chunks, as spike A measured
    /// them (docs/design/2026-09-28-clipboard.md, "Sizes"): 19,766 bytes in
    /// two chunks of 16,256 and 3,510, flagged FIRST (0x01) and LAST (0x02),
    /// "never SHOW_PROTOCOL" (0x10, MS-RDPBCGR 2.2.6.1.1), and a message that
    /// fits one chunk flagged 0x03, as its Clipboard Capabilities and Monitor
    /// Ready were. A chunk between the two carries no flag at all.
    #[test]
    fn the_server_replay_chunks_a_message_as_grd_does() {
        let payload: Vec<u8> = (0..60_000u32).map(|i| i as u8).collect();
        for (len, expected) in [
            (19_766, &[(0x01, 16_256), (0x02, 3_510)][..]),
            (40_000, &[(0x01, 16_256), (0x00, 16_256), (0x02, 7_488)][..]),
            (9_890, &[(0x03, 9_890)][..]),
        ] {
            let message = &payload[..len];
            let frames = tpkt_frames(&server_chunks(CLIPRDR_CHANNEL, message, 16_256));
            let chunks = sent_on_channel(&frames, CLIPRDR_CHANNEL);
            let got: Vec<(u32, u32, usize)> = chunks
                .iter()
                .map(|c| (c.length, c.flags, c.data.len()))
                .collect();
            let want: Vec<(u32, u32, usize)> = expected
                .iter()
                .map(|&(flags, data)| (len as u32, flags, data))
                .collect();
            assert_eq!(got, want, "a message of {len} bytes");
            let whole: Vec<u8> = chunks.into_iter().flat_map(|c| c.data).collect();
            assert_eq!(whole, message, "a message of {len} bytes");
        }
    }

    /// grd sets the long names and the four file bits (0x04, 0x08, 0x10 and
    /// 0x20), as its source predicts, where the specification's example
    /// sets 0x0E.
    #[test]
    fn grds_capabilities_differ_from_the_specs_only_in_their_flags() {
        assert_eq!(le32(&GRD_CLIPRDR_CAPS, 20), 0x3E);
        assert_eq!(le32(&RDPECLIP_4_1_1, 20), 0x0E);
        assert_eq!(GRD_CLIPRDR_CAPS[..20], RDPECLIP_4_1_1[..20]);
    }

    /// The one DYNVC_DATA builder for display control: the caps PDU is
    /// `display_control_data` of its 20 bytes, so a target's data goes on
    /// the channel the caps went on.
    #[test]
    fn display_control_data_frames_the_caps_as_display_control_caps_does() {
        let mut caps = Vec::new();
        for v in [5u32, 20, 16, 8192, 8192] {
            caps.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(
            display_control_data(&caps),
            display_control_caps(16, 8192, 8192)
        );
        let frame = display_control_data(&[0xAB; 3]);
        assert!(frame.ends_with(&[0x30, DISPLAY_DVC_ID, 0xAB, 0xAB, 0xAB]));
    }

    /// 2.2.14.1: six bytes of header without a payload length, eight with
    /// one and the payload's zeros after it, behind the security header.
    #[test]
    fn an_autodetect_request_has_the_specs_two_header_lengths() {
        let rtt = autodetect_request(7, 0x1001, None);
        assert_eq!(rtt.len(), 10);
        assert_eq!(le16(&rtt, 0), SEC_AUTODETECT_REQ);
        assert_eq!(
            (rtt[4], rtt[5], le16(&rtt, 6), le16(&rtt, 8)),
            (6, 0, 7, 0x1001)
        );
        let payload = autodetect_request(8, 0x0002, Some(5));
        assert_eq!(payload.len(), 12 + 5);
        assert_eq!((payload[4], le16(&payload, 10)), (8, 5));
        assert!(payload[12..].iter().all(|&b| b == 0));
    }

    /// TEST-005 (D-16): the fuzz targets build their transport through
    /// `Scripted::new`, so a field added to the harness has its default
    /// there instead of breaking a crate the workspace never compiles. A
    /// fresh one reads its script, counts nothing yet, hands `FAKE_PUB_KEY`
    /// back from `start_tls`, has no CredSSP server, and parks on a read
    /// past its script, as `Harness::new`'s does.
    #[test]
    fn a_scripted_transport_from_a_script_starts_fresh_and_parks_past_it() {
        let mut t = Scripted::new(&[1, 2, 3]);
        assert_eq!(block_on(t.recv_exact(2)).unwrap(), [1, 2]);
        assert_eq!(t.sends.get(), 0);
        assert_eq!(t.tls_starts.get(), 0);
        assert!(!t.broken.get());
        assert!(!t.closed.get());
        assert!(t.nla.is_none());
        assert_eq!(block_on(t.start_tls()).unwrap(), FAKE_PUB_KEY);
        assert_eq!(t.tls_starts.get(), 1);
        assert!(poll_once(&mut Box::pin(t.recv_exact(2))).is_pending());
    }

    /// The two things a target sets on top: the peer hanging up at the
    /// script's end, so a cut-short input ends the run instead of parking
    /// it, and the key `start_tls` hands back.
    #[test]
    fn a_scripted_transport_takes_a_hang_up_and_a_key_of_its_own() {
        let mut t = Scripted::new(&[1]).hung_up().with_pub_key(&[0x30, 0x00]);
        assert_eq!(block_on(t.recv_exact(1)).unwrap(), [1]);
        assert!(matches!(block_on(t.recv_exact(1)), Err(RdpError::Closed)));
        assert_eq!(block_on(t.start_tls()).unwrap(), [0x30, 0x00]);
    }

    /// `Scripted::over` shares the inbox and the sent list with its caller,
    /// which is how a test pushes server bytes behind what the client has
    /// not read and reads what it sent, as `Harness` does.
    #[test]
    fn a_scripted_transport_over_shared_handles_reads_and_records_through_them() {
        let inbox: Inbox = Rc::default();
        let sent: Sent = Rc::default();
        let mut t = Scripted::over(inbox.clone(), sent.clone());
        inbox.borrow_mut().extend([7, 8]);
        assert_eq!(block_on(t.recv_exact(2)).unwrap(), [7, 8]);
        block_on(t.send(&tpkt(&[9]))).unwrap();
        assert_eq!(sent.borrow().as_slice(), [tpkt(&[9])]);
        assert_eq!(t.sends.get(), 1);
    }
}
