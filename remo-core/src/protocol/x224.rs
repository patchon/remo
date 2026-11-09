//! X.224 connection negotiation (MS-RDPBCGR 2.2.1.1 and 2.2.1.2).
//!
//! The first exchange of a connection: the client asks for a set of security
//! protocols in an RDP_NEG_REQ and the server answers with the one it picked,
//! or with an RDP_NEG_FAILURE. After that the layer is a thin wrapper that
//! prefixes the three-byte X.224 Data TPDU header to every slow-path PDU and
//! strips it again on the way in.

use crate::error::RdpError;
use crate::protocol::sec::{
    mcs_pdu_carries_client_info, x224_data_payload, OutFrame, X224_DATA_HEADER,
};
use crate::protocol::tpkt::{traced_bytes, Tpkt};
use crate::protocol::Transport;

const TPDU_CONNECTION_REQUEST: u8 = 0xE0;
const TPDU_CONNECTION_CONFIRM: u8 = 0xD0;

const TYPE_RDP_NEG_REQ: u8 = 0x01;
const TYPE_RDP_NEG_RSP: u8 = 0x02;
const TYPE_RDP_NEG_FAILURE: u8 = 0x03;

/// `EXTENDED_CLIENT_DATA_SUPPORTED` in the RDP_NEG_RSP flags (MS-RDPBCGR
/// 2.2.1.2.1): the server takes Extended Client Data Blocks.
const EXTENDED_CLIENT_DATA_SUPPORTED: u8 = 0x01;

/// Standard RDP security: no TLS, the legacy RC4 layer. Not implemented here
/// and never requested: the client asks for TLS and CredSSP, and RDSTLS on a
/// redirected login.
pub const PROTOCOL_RDP: u32 = 0x00000000;
/// TLS 1.x with no network-level authentication: the server's certificate
/// protects the stream and the password still goes in the Client Info PDU.
pub const PROTOCOL_SSL: u32 = 0x00000001;
/// CredSSP over TLS ("NLA"): the client authenticates before the RDP
/// connection sequence proper, so a wrong password is refused at the door.
pub const PROTOCOL_HYBRID: u32 = 0x00000002;
/// RDSTLS (MS-RDPBCGR 5.4.5.3): TLS, and then the client signs in with the
/// credentials a Server Redirection PDU handed it, by the RDSTLS PDUs
/// (`protocol::rdstls`) rather than CredSSP. Asked for only by a login whose
/// options carry them (`LoginOptions::rdstls`).
pub const PROTOCOL_RDSTLS: u32 = 0x00000004;

/// The `requestedProtocols` of our RDP_NEG_REQ (MS-RDPBCGR 2.2.1.1.1): TLS
/// and CredSSP, and RDSTLS too when `rdstls`, for a redirected login that has
/// the redirect's credentials. Standard RDP security (`PROTOCOL_RDP`) is
/// deliberately absent: this client does not implement it (`sec.rs` has no
/// RC4 layer), so every PDU after the Connection Confirm would go out in
/// plain text, including the password in Client Info. `recv_confirm` holds
/// the server to what the request asked for.
#[must_use]
pub fn requested_protocols(rdstls: bool) -> u32 {
    let tls_and_credssp = PROTOCOL_SSL | PROTOCOL_HYBRID;
    if rdstls {
        tls_and_credssp | PROTOCOL_RDSTLS
    } else {
        tls_and_credssp
    }
}

/// `requested`'s protocols by [`protocol_name`], for the line that says
/// what a Connection Request asked for: `SSL (TLS) or HYBRID (CredSSP)`.
pub(crate) fn requested_names(requested: u32) -> String {
    let names: Vec<&str> = [PROTOCOL_SSL, PROTOCOL_HYBRID, PROTOCOL_RDSTLS]
        .into_iter()
        .filter(|p| requested & p != 0)
        .map(protocol_name)
        .collect();
    match names.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => "nothing".to_owned(),
    }
}

/// A protocol of MS-RDPBCGR 2.2.1.1.1 by its name there and what it means,
/// for the log lines a person reads: `HYBRID (CredSSP)` rather than
/// `0x00000002`.
pub(crate) fn protocol_name(protocol: u32) -> &'static str {
    match protocol {
        PROTOCOL_RDP => "standard RDP security",
        PROTOCOL_SSL => "SSL (TLS)",
        PROTOCOL_HYBRID => "HYBRID (CredSSP)",
        PROTOCOL_RDSTLS => "RDSTLS",
        _ => "a protocol this client does not know",
    }
}

/// Where a Connection Request TPDU's variable part, the cookie or the
/// routing token [`build_connection_request`] writes, lies: its offset and
/// its length, the RDP_NEG_REQ (MS-RDPBCGR 2.2.1.1.1) after it left out.
/// The cookie names the user it is sent with, after a redirect with no
/// routing token the redirect's user, half of grd's one-time credential,
/// so the trace dumps leave it out (CLAUDE.md, Logging conventions).
/// `None` for any other TPDU.
pub(crate) fn connection_request_variable(tpdu: &[u8]) -> Option<(usize, usize)> {
    // LI, the code, DST-REF, SRC-REF and the class (X.224 13.3).
    const FIXED: usize = 7;
    if tpdu.get(1)? & 0xF0 != TPDU_CONNECTION_REQUEST {
        return None;
    }
    let rest = tpdu.len().checked_sub(FIXED)?;
    let neg_req = tpdu
        .len()
        .checked_sub(8)
        .filter(|&at| at >= FIXED)
        .and_then(|at| tpdu.get(at..at + 4))
        .is_some_and(|n| n == [TYPE_RDP_NEG_REQ, n[1], 0x08, 0x00]);
    Some((FIXED, rest - if neg_req { 8 } else { 0 }))
}

/// The most bytes a Connection Request's cookie or routing token can take,
/// its CR LF included: LI is one octet and 255 is reserved (X.224 13.2.1),
/// and it counts the six fixed bytes and RDP_NEG_REQ's eight besides.
pub const MAX_CONNECTION_REQUEST_VARIABLE: usize = 254 - 6 - 8;

/// Whether `token` fits a Connection Request as its routing token, counting
/// the CR LF [`build_connection_request`] adds when it is missing: the
/// builder's own rule, for a token that comes from elsewhere than this
/// side's redirect, as a rejoin's does from the page, to be checked before a
/// socket opens.
#[must_use]
pub fn routing_token_fits(token: &[u8]) -> bool {
    routing_token_variable(token).len() <= MAX_CONNECTION_REQUEST_VARIABLE
}

/// `token` as a Connection Request carries it: verbatim, with a CR LF after
/// it unless it already ends with one.
fn routing_token_variable(token: &[u8]) -> Vec<u8> {
    let mut v = token.to_vec();
    if !v.ends_with(b"\r\n") {
        v.extend_from_slice(b"\r\n");
    }
    v
}

/// Build the X.224 Connection Request TPDU (MS-RDPBCGR 2.2.1.1) without the
/// TPKT header: LI, CR code, DST-REF, SRC-REF, class, then either the routing
/// token or the `Cookie: mstshash=` cookie (mutually exclusive per 2.2.1.1),
/// then RDP_NEG_REQ asking for `requested`, which [`requested_protocols`]
/// makes.
///
/// The routing token is the LoadBalanceInfo of a Server Redirection PDU and is
/// written verbatim (gnome-remote-desktop peeks for the exact
/// `Cookie: msts=<token>\r\n` bytes); a CRLF is appended only when missing.
/// LI is a single byte, so an oversized token is an error rather than a
/// silently truncated length. A CR or LF in `username` is left out of the
/// cookie, which it would otherwise end early.
pub fn build_connection_request(
    username: &str,
    routing_token: Option<&[u8]>,
    requested: u32,
) -> Result<Vec<u8>, RdpError> {
    let variable: Vec<u8> = match routing_token {
        Some(token) => routing_token_variable(token),
        // The cookie ends at its CR LF, so one inside the name (user input)
        // would end it early; the name is only a hint, so they are left out.
        None => {
            let name: String = username
                .chars()
                .filter(|c| !matches!(c, '\r' | '\n'))
                .collect();
            format!("Cookie: mstshash={name}\r\n").into_bytes()
        }
    };
    let [p0, p1, p2, p3] = requested.to_le_bytes();
    let neg_req = [TYPE_RDP_NEG_REQ, 0x00, 0x08, 0x00, p0, p1, p2, p3];

    // LI = bytes after LI field to end of TPDU header
    //    = code(1) + dst-ref(2) + src-ref(2) + class(1) + variable + neg_req
    let li = 6 + variable.len() + neg_req.len();
    // X.224 13.2.1: LI is one octet and 255 is reserved.
    let li = u8::try_from(li)
        .ok()
        .filter(|&li| li < 255)
        .ok_or_else(|| {
            RdpError::Protocol(format!(
                "X.224 connection request too long ({li} bytes after LI)"
            ))
        })?;

    let mut buf = Vec::with_capacity(1 + usize::from(li));
    buf.push(li);
    buf.push(TPDU_CONNECTION_REQUEST);
    buf.extend_from_slice(&[0x00, 0x00]); // DST-REF
    buf.extend_from_slice(&[0x00, 0x00]); // SRC-REF
    buf.push(0x00); // class
    buf.extend_from_slice(&variable);
    buf.extend_from_slice(&neg_req);
    Ok(buf)
}

/// The X.224 layer over a [`Tpkt`], and the negotiation result it carries.
pub struct X224<T: Transport> {
    tpkt: Tpkt<T>,
    /// The protocol the server chose in its RDP_NEG_RSP, one of the
    /// `PROTOCOL_*` constants. [`PROTOCOL_RDP`] until
    /// [`recv_confirm`](Self::recv_confirm) has run; the caller uses it to
    /// decide whether to start TLS and whether to run CredSSP. Private, so
    /// nothing outside the crate can set a protocol `recv_confirm` did not
    /// accept (SEC-01).
    selected_protocol: u32,
    /// The RDP_NEG_RSP `flags`, 0 until a response has been read.
    neg_flags: u8,
    /// The `requestedProtocols` the Connection Request asked for, which
    /// `recv_confirm` holds the server's choice to: TLS and CredSSP until
    /// [`connect`](Self::connect) has said otherwise.
    requested: u32,
}

/// What one connection's X.224 negotiation settled: the request, the
/// protocol the server selected from it and its RDP_NEG_RSP flags.
#[derive(Clone, Copy)]
pub(crate) struct Negotiation {
    selected_protocol: u32,
    neg_flags: u8,
    requested: u32,
}

/// `data`, an MCS PDU, behind the X.224 Data header (LI=2, DT, EOT): the one
/// writer of that header, traced, the trace dumps showing user data only on
/// `io_channel`.
fn data_tpdu(data: &[u8], io_channel: u16) -> OutFrame {
    let client_info = mcs_pdu_carries_client_info(data);
    let total = X224_DATA_HEADER.len() + data.len();
    let mut buf = OutFrame::new(total, client_info);
    buf.extend_from_slice(&X224_DATA_HEADER);
    buf.extend_from_slice(data);
    debug_assert_eq!(
        buf.len(),
        total,
        "the X.224 Data TPDU outgrew the buffer reserved for it"
    );

    if log::log_enabled!(log::Level::Trace) {
        log::trace!(
            "[X224] send MCS len={} {}",
            buf.len(),
            traced_bytes(&buf, 0, client_info, io_channel)
        );
    }
    buf
}

impl<T: Transport> X224<T> {
    /// Wrap a framing layer. Nothing is negotiated until
    /// [`connect`](Self::connect) and [`recv_confirm`](Self::recv_confirm)
    /// have both run.
    pub fn new(tpkt: Tpkt<T>) -> Self {
        X224 {
            tpkt,
            selected_protocol: PROTOCOL_RDP,
            neg_flags: 0,
            requested: requested_protocols(false),
        }
    }

    /// Send the Connection Request asking for `requested`, which
    /// [`requested_protocols`] makes and [`recv_confirm`](Self::recv_confirm)
    /// then holds the server to. `routing_token` (from a Server Redirection
    /// PDU, or a rejoin's) replaces the mstshash cookie when present.
    pub async fn connect(
        &mut self,
        username: &str,
        routing_token: Option<&[u8]>,
        requested: u32,
    ) -> Result<(), RdpError> {
        let buf = build_connection_request(username, routing_token, requested)?;
        self.requested = requested;
        if let Some(token) = routing_token {
            log::debug!(
                "[X224] connection request carries a routing token ({} bytes)",
                token.len()
            );
        }

        if log::log_enabled!(log::Level::Trace) {
            log::trace!(
                "[X224] send CR  li=0x{:02x} len={} {}",
                buf[0],
                buf.len(),
                traced_bytes(&buf, 0, false, self.tpkt.io_channel())
            );
        }

        self.tpkt.send(&buf).await
    }

    /// Read the Connection Confirm (MS-RDPBCGR 2.2.1.2) and return the
    /// `selectedProtocol` of its RDP_NEG_RSP.
    ///
    /// The confirm arrives before TLS, so nothing authenticates it: an on-path
    /// peer can rewrite the response or drop it. Per 3.2.5.3.2 a confirm
    /// without RDP_NEG_RSP means the server runs standard RDP security, and a
    /// server may only select one of the protocols we requested. Both cases
    /// are errors here rather than a fallback to `PROTOCOL_RDP`, because this
    /// client has no standard RDP security and would otherwise continue in
    /// the clear (SEC-01).
    pub async fn recv_confirm(&mut self) -> Result<u32, RdpError> {
        let (_, data) = self.tpkt.recv().await?;

        if log::log_enabled!(log::Level::Trace) {
            log::trace!(
                "[X224] recv CC  len={} {}",
                data.len(),
                traced_bytes(&data, 0, false, self.tpkt.io_channel())
            );
        }

        if data.len() < 7 {
            return Err(RdpError::Protocol("X224 confirm too short".into()));
        }
        let tpdu_code = data[1];
        if tpdu_code != TPDU_CONNECTION_CONFIRM {
            return Err(RdpError::Protocol(format!(
                "Expected CC, got {:02x}",
                tpdu_code
            )));
        }
        // LI counts the bytes after itself; a negotiation response makes it
        // 14 (6 fixed + 8 for RDP_NEG_RSP / RDP_NEG_FAILURE).
        let li = data[0] as usize;
        if li < 7 || data.len() < 15 {
            return Err(RdpError::Protocol(
                "X224 confirm carries no RDP_NEG_RSP: the server selected standard RDP security, which this client does not implement"
                    .into(),
            ));
        }
        // The response is read only where the LI covers it and its own
        // length field says 8 (2.2.1.2.1, 2.2.1.2.2), so bytes past the
        // TPDU are never taken for one (CL-12).
        if li < 14 || data.len() < li + 1 || data[9..11] != [0x08, 0x00] {
            return Err(RdpError::Protocol(format!(
                "X224 confirm: malformed negotiation response (LI {li}, {} bytes, length field {})",
                data.len(),
                u16::from_le_bytes([data[9], data[10]])
            )));
        }
        let neg_type = data[7];
        // data[8]=flags, data[9..11]=length, data[11..15]=selectedProtocol / failureCode
        let value = u32::from_le_bytes([data[11], data[12], data[13], data[14]]);
        match neg_type {
            TYPE_RDP_NEG_RSP => {
                // A single protocol out of what the request asked for
                // (2.2.1.2.1); RDP (0) and any bit we did not ask for are
                // downgrades, or a protocol this login has nothing for.
                let requested = value != PROTOCOL_RDP
                    && value.is_power_of_two()
                    && (value & self.requested) == value;
                if !requested {
                    return Err(RdpError::Protocol(format!(
                        "X224 confirm selected protocol 0x{:08x}, which is not one of the requested 0x{:08x}",
                        value, self.requested
                    )));
                }
                self.selected_protocol = value;
                self.neg_flags = data[8];
                log::debug!(
                    "[X224] the server selected {}, selectedProtocol 0x{value:08x}, flags 0x{:02x}",
                    protocol_name(value),
                    data[8]
                );
                Ok(value)
            }
            TYPE_RDP_NEG_FAILURE => Err(RdpError::Protocol(format!(
                "RDP negotiation failure code=0x{:08x}",
                value
            ))),
            other => Err(RdpError::Protocol(format!(
                "X224 confirm carries an unknown negotiation type 0x{:02x}",
                other
            ))),
        }
    }

    /// Send a fast-path PDU, which replaces this layer as well as TPKT:
    /// there is no X.224 Data TPDU in front of it (MS-RDPBCGR 2.2.8.1.2).
    ///
    /// # Errors
    ///
    /// [`Tpkt::send_fastpath`]'s.
    pub async fn send_fastpath(&mut self, pdu: &[u8]) -> Result<(), RdpError> {
        self.tpkt.send_fastpath(pdu).await
    }

    /// Wrap `data`, an MCS PDU, in an X.224 Data TPDU (LI=2, DT, EOT) and
    /// send it.
    ///
    /// The buffer is sized up front and wipes itself on drop when `data`
    /// carries the Client Info PDU, whose password this copy would otherwise
    /// leave on the free list (SEC-18); see `sec::OutFrame`.
    pub async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
        let buf = data_tpdu(data, self.tpkt.io_channel());
        self.tpkt.send(&buf).await
    }

    /// Wrap each of `mcs_pdus` in an X.224 Data TPDU, traced one by one as
    /// [`send`](Self::send) traces it, as [`Tpkt::send_all`] takes them: one
    /// at a time, so no layer holds the whole message.
    ///
    /// # Errors
    ///
    /// [`Tpkt::send_all`]'s.
    pub async fn send_all<P: AsRef<[u8]>>(
        &mut self,
        mcs_pdus: impl IntoIterator<Item = Result<P, RdpError>>,
    ) -> Result<(), RdpError> {
        let io_channel = self.tpkt.io_channel();
        self.tpkt
            .send_all(
                mcs_pdus
                    .into_iter()
                    .map(|pdu| pdu.map(|pdu| data_tpdu(pdu.as_ref(), io_channel))),
            )
            .await
    }

    /// Read one PDU, stripping the X.224 Data TPDU header from a slow-path
    /// one: its three bytes, whatever they say (`sec::x224_data_payload`).
    /// The bool is [`Tpkt::recv`]'s: `true` means a fast-path update, which
    /// has no X.224 header and is passed through untouched.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] if a slow-path PDU is shorter than its X.224
    /// header, plus everything [`Tpkt::recv`] can return.
    pub async fn recv(&mut self) -> Result<(bool, Vec<u8>), RdpError> {
        let (is_fp, mut data) = self.tpkt.recv().await?;

        if log::log_enabled!(log::Level::Trace) {
            if is_fp {
                log::trace!("[X224] recv FastPath len={}", data.len());
            } else {
                log::trace!(
                    "[X224] recv MCS  len={} {}",
                    data.len(),
                    traced_bytes(&data, 0, false, self.tpkt.io_channel())
                );
            }
        }

        if is_fp {
            return Ok((true, data));
        }
        // The dumps above found the MCS PDU with the same reader, so a
        // static channel's user data they redacted is what goes on here.
        // The header is moved off the front in place rather than the MCS
        // PDU copied out: the buffer is the PDU's own from TPKT on.
        let Some(header) = x224_data_payload(&data).map(|mcs| data.len() - mcs.len()) else {
            return Err(RdpError::Protocol("X224 data too short".into()));
        };
        data.drain(..header);
        Ok((false, data))
    }

    /// The negotiated protocol, one of the `PROTOCOL_*` constants.
    pub fn selected_protocol(&self) -> u32 {
        self.selected_protocol
    }

    /// What [`connect`](Self::connect) asked and
    /// [`recv_confirm`](Self::recv_confirm) accepted, for
    /// [`resume`](Self::resume) to carry to a new layer.
    pub(crate) fn negotiation(&self) -> Negotiation {
        Negotiation {
            selected_protocol: self.selected_protocol,
            neg_flags: self.neg_flags,
            requested: self.requested,
        }
    }

    /// A layer around the same connection as the one `negotiation` was
    /// read from, as login builds after CredSSP. It carries all of it, so
    /// [`extended_client_data`](Self::extended_client_data) answers as the
    /// first layer did.
    pub(crate) fn resume(tpkt: Tpkt<T>, negotiation: Negotiation) -> Self {
        X224 {
            tpkt,
            selected_protocol: negotiation.selected_protocol,
            neg_flags: negotiation.neg_flags,
            requested: negotiation.requested,
        }
    }

    /// Whether the server's RDP_NEG_RSP said it takes Extended Client Data
    /// Blocks, without which the client MUST NOT send monitor data
    /// (MS-RDPBCGR 2.2.1.2.1, 2.2.1.3.6). `false` until
    /// [`recv_confirm`](Self::recv_confirm) has read a response.
    pub(crate) fn extended_client_data(&self) -> bool {
        self.neg_flags & EXTENDED_CLIENT_DATA_SUPPORTED != 0
    }

    /// Tell this layer's trace dumps, and the TPKT layer's, which channel is
    /// the I/O channel: the one whose user data they may show.
    pub(crate) fn set_io_channel(&mut self, channel: u16) {
        self.tpkt.set_io_channel(channel);
    }

    /// Give the framing layer back, for the MCS layer to take over.
    pub fn into_tpkt(self) -> Tpkt<T> {
        self.tpkt
    }

    /// Borrow the framing layer, so the caller can reach
    /// [`Transport::start_tls`] through it once the negotiation has chosen a
    /// TLS protocol.
    pub(crate) fn tpkt_mut(&mut self) -> &mut Tpkt<T> {
        &mut self.tpkt
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use proptest::prelude::*;
    use std::collections::VecDeque;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};

    const NEG_REQ: [u8; 8] = [0x01, 0x00, 0x08, 0x00, 0x03, 0x00, 0x00, 0x00];

    /// What every login but a redirected one with RDSTLS credentials asks
    /// for.
    const TLS_AND_CREDSSP: u32 = PROTOCOL_SSL | PROTOCOL_HYBRID;

    #[test]
    fn rdstls_is_asked_for_only_when_told() {
        assert_eq!(requested_protocols(false), 0x0000_0003);
        assert_eq!(requested_protocols(true), 0x0000_0007);
        assert_eq!(protocol_name(PROTOCOL_RDSTLS), "RDSTLS");
        // Every name of 2.2.1.1.1, the one this client never asks for too,
        // since the server's choice is logged by it (cargo-mutants, 2026-10-30).
        assert_eq!(protocol_name(PROTOCOL_RDP), "standard RDP security");
        assert_eq!(protocol_name(PROTOCOL_SSL), "SSL (TLS)");
        assert_eq!(protocol_name(PROTOCOL_HYBRID), "HYBRID (CredSSP)");
        assert_eq!(protocol_name(0x40), "a protocol this client does not know");
        assert_eq!(requested_names(0x3), "SSL (TLS) or HYBRID (CredSSP)");
        assert_eq!(
            requested_names(0x7),
            "SSL (TLS), HYBRID (CredSSP) or RDSTLS"
        );
        assert_eq!(requested_names(0x1), "SSL (TLS)");
        let out = build_connection_request("alice", None, requested_protocols(true)).unwrap();
        assert_eq!(
            &out[out.len() - 8..],
            &[0x01, 0x00, 0x08, 0x00, 0x07, 0x00, 0x00, 0x00]
        );
        let out = build_connection_request("alice", None, requested_protocols(false)).unwrap();
        assert_eq!(&out[out.len() - 8..], &NEG_REQ);
    }

    /// MS-RDPBCGR 2.2.1.2.1: the server selects one protocol out of what the
    /// request asked for, so RDSTLS is taken after a request that named it
    /// and refused after one that did not, which is every login without the
    /// redirect's credentials.
    #[test]
    fn a_confirm_may_select_rdstls_only_after_a_request_for_it() {
        let mut x = x224(&[tpkt(&confirm_with_neg_rsp(PROTOCOL_RDSTLS))]);
        block_on(x.connect("alice", None, requested_protocols(true))).unwrap();
        assert_eq!(x.requested, 0x7);
        assert_eq!(block_on(x.recv_confirm()).unwrap(), PROTOCOL_RDSTLS);
        assert_eq!(x.selected_protocol(), PROTOCOL_RDSTLS);

        let mut x = x224(&[tpkt(&confirm_with_neg_rsp(PROTOCOL_RDSTLS))]);
        block_on(x.connect("alice", None, requested_protocols(false))).unwrap();
        assert!(matches!(
            block_on(x.recv_confirm()),
            Err(RdpError::Protocol(m))
                if m == "X224 confirm selected protocol 0x00000004, which is not one of the requested 0x00000003"
        ));
        assert_eq!(x.selected_protocol(), PROTOCOL_RDP);

        // Still one protocol, never two at once.
        let mut x = x224(&[tpkt(&confirm_with_neg_rsp(
            PROTOCOL_RDSTLS | PROTOCOL_HYBRID,
        ))]);
        block_on(x.connect("alice", None, requested_protocols(true))).unwrap();
        assert!(matches!(
            block_on(x.recv_confirm()),
            Err(RdpError::Protocol(_))
        ));
    }

    /// Scripted transport: `inbox` holds the server's bytes, `sent` records
    /// every frame the client wrote; an empty inbox reads as `Closed`.
    struct Scripted {
        inbox: VecDeque<u8>,
        sent: Vec<Vec<u8>>,
    }

    #[async_trait(?Send)]
    impl Transport for Scripted {
        async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
            self.sent.push(data.to_vec());
            Ok(())
        }

        async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
            if self.inbox.len() < n {
                return Err(RdpError::Closed);
            }
            Ok(self.inbox.drain(..n).collect())
        }

        async fn close(&mut self) {}

        async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
            Ok(Vec::new())
        }
    }

    fn block_on<F: Future>(fut: F) -> F::Output {
        let mut fut = Box::pin(fut);
        match fut.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(v) => v,
            Poll::Pending => panic!("scripted transport never pends"),
        }
    }

    fn tpkt(payload: &[u8]) -> Vec<u8> {
        let len = (payload.len() + 4) as u16;
        let mut frame = vec![0x03, 0x00, (len >> 8) as u8, len as u8];
        frame.extend_from_slice(payload);
        frame
    }

    /// An X224 over a transport whose inbox holds `frames` (already TPKT framed).
    fn x224(frames: &[Vec<u8>]) -> X224<Scripted> {
        X224::new(Tpkt::new(Scripted {
            inbox: frames.concat().into_iter().collect(),
            sent: Vec::new(),
        }))
    }

    fn sent(x224: X224<Scripted>) -> Vec<Vec<u8>> {
        x224.into_tpkt().into_transport().sent
    }

    /// A Connection Confirm TPDU (MS-RDPBCGR 2.2.1.2) with an RDP_NEG_RSP
    /// selecting `protocol`.
    fn confirm_with_neg_rsp(protocol: u32) -> Vec<u8> {
        let mut cc = vec![0x0E, TPDU_CONNECTION_CONFIRM, 0x00, 0x00, 0x12, 0x34, 0x00];
        cc.extend_from_slice(&[TYPE_RDP_NEG_RSP, 0x00, 0x08, 0x00]);
        cc.extend_from_slice(&protocol.to_le_bytes());
        cc
    }

    fn confirm_with_neg_failure(code: u32) -> Vec<u8> {
        let mut cc = vec![0x0E, TPDU_CONNECTION_CONFIRM, 0x00, 0x00, 0x12, 0x34, 0x00];
        cc.extend_from_slice(&[TYPE_RDP_NEG_FAILURE, 0x00, 0x08, 0x00]);
        cc.extend_from_slice(&code.to_le_bytes());
        cc
    }

    /// A Connection Confirm without any negotiation response (a legacy
    /// server, or an attacker who dropped the last 8 bytes).
    const CONFIRM_WITHOUT_NEG_RSP: [u8; 7] = [0x06, TPDU_CONNECTION_CONFIRM, 0, 0, 0, 0, 0];

    #[test]
    fn a_new_x224_has_selected_standard_rdp() {
        let x = x224(&[]);
        assert_eq!(x.selected_protocol(), PROTOCOL_RDP);
        assert_eq!(x.selected_protocol, 0);
    }

    /// CL-33 (inventory 2026-10-17): the cookie ends at its CR LF
    /// (MS-RDPBCGR 2.2.1.1), so one inside the user name ended it early and
    /// the server read the rest, and RDP_NEG_REQ, as something else. The
    /// cookie is only a hint, so the name goes in without them.
    #[test]
    fn a_user_name_with_cr_or_lf_cannot_end_the_cookie() {
        let tpdu = build_connection_request("ali\r\nce\n", None, TLS_AND_CREDSSP).unwrap();
        assert_eq!(
            tpdu,
            build_connection_request("alice", None, TLS_AND_CREDSSP).unwrap(),
        );
    }

    #[test]
    fn connect_sends_the_connection_request_in_a_tpkt_frame() {
        let mut x = x224(&[]);
        block_on(x.connect("alice", None, TLS_AND_CREDSSP)).unwrap();
        let frames = sent(x);
        assert_eq!(frames.len(), 1);
        assert_eq!(
            frames[0],
            tpkt(&build_connection_request("alice", None, TLS_AND_CREDSSP).unwrap())
        );
    }

    #[test]
    fn connect_with_a_routing_token_logs_its_length_at_debug() {
        crate::test_log::install();
        let mut x = x224(&[]);
        block_on(x.connect("alice", Some(b"Cookie: msts=42\r\n"), TLS_AND_CREDSSP)).unwrap();
        let frames = sent(x);
        assert_eq!(
            frames[0],
            tpkt(
                &build_connection_request("alice", Some(b"Cookie: msts=42\r\n"), TLS_AND_CREDSSP)
                    .unwrap()
            )
        );
        let debug: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(level, _)| *level == log::Level::Debug)
            .map(|(_, m)| m)
            .collect();
        assert_eq!(
            debug,
            ["[X224] connection request carries a routing token (17 bytes)"]
        );
    }

    /// A Connection Request's cookie carries the user it is sent with, and
    /// after a redirect with no routing token that is the redirect's user,
    /// half of grd's one-time credential (CLAUDE.md, Logging conventions).
    /// So neither dump prints its variable part, at `trace` either: the fixed
    /// header in hex and the cookie's or token's length (found by review,
    /// 2026-10-02).
    #[test]
    fn a_connection_requests_cookie_is_in_no_dump() {
        crate::test_log::install();
        let mut x = x224(&[]);
        block_on(x.connect("otu-zq7x", None, TLS_AND_CREDSSP)).unwrap();
        let user = "otu-zq7x";
        let hex: Vec<String> = user.bytes().map(|b| format!("{b:02x}")).collect();
        let traced: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(level, _)| *level == log::Level::Trace)
            .map(|(_, m)| m)
            .collect();
        assert_eq!(
            traced.len(),
            2,
            "the CR is traced by X224 and by TPKT: {traced:?}"
        );
        for line in &traced {
            assert!(
                !line.contains(user) && !line.contains(&hex.join(" ")),
                "{line}"
            );
            assert!(
                line.contains("cookie or token 27 bytes, redacted"),
                "{line}"
            );
        }
    }

    #[test]
    fn connect_rejects_an_oversized_routing_token_without_sending() {
        let mut x = x224(&[]);
        let token = vec![b'x'; 250];
        assert!(matches!(
            block_on(x.connect("alice", Some(&token), TLS_AND_CREDSSP)),
            Err(RdpError::Protocol(_))
        ));
        assert!(sent(x).is_empty());
    }

    #[test]
    fn recv_confirm_returns_the_selected_protocol_of_the_neg_rsp() {
        crate::test_log::install();
        let mut x = x224(&[tpkt(&confirm_with_neg_rsp(PROTOCOL_HYBRID))]);
        assert_eq!(block_on(x.recv_confirm()).unwrap(), PROTOCOL_HYBRID);
        assert_eq!(x.selected_protocol(), PROTOCOL_HYBRID);
        assert!(crate::test_log::records()
            .iter()
            .any(|(l, m)| *l == log::Level::Debug
                && m == "[X224] the server selected HYBRID (CredSSP), selectedProtocol 0x00000002, flags 0x00"));

        let mut x = x224(&[tpkt(&confirm_with_neg_rsp(PROTOCOL_SSL))]);
        assert_eq!(block_on(x.recv_confirm()).unwrap(), PROTOCOL_SSL);
        assert_eq!(x.selected_protocol(), PROTOCOL_SSL);
    }

    /// Login rebuilds this layer around the same connection after CredSSP;
    /// the new one carries everything the negotiation said, not only the
    /// protocol, so a reading of the flags or the request after the
    /// re-wrap is not a default (audit 2026-10-22,
    /// `x224-requested-getter-dead-and-neg-flags-lost-on-rewrap`).
    #[test]
    fn a_resumed_layer_keeps_what_the_negotiation_said() {
        let mut cc = confirm_with_neg_rsp(PROTOCOL_RDSTLS);
        cc[8] = EXTENDED_CLIENT_DATA_SUPPORTED;
        let mut x = x224(&[tpkt(&cc)]);
        block_on(x.connect("alice", None, requested_protocols(true))).unwrap();
        block_on(x.recv_confirm()).unwrap();
        let negotiation = x.negotiation();
        let resumed = X224::resume(x.into_tpkt(), negotiation);
        assert_eq!(resumed.selected_protocol(), PROTOCOL_RDSTLS);
        assert!(resumed.extended_client_data());
        assert_eq!(resumed.requested, requested_protocols(true));
    }

    #[test]
    fn extended_client_data_is_what_the_neg_rsp_flags_say() {
        // MS-RDPBCGR 2.2.1.2.1: EXTENDED_CLIENT_DATA_SUPPORTED (0x01) in the
        // RDP_NEG_RSP flags, without which the Client Monitor Data blocks
        // MUST NOT be sent (2.2.1.3.6, 2.2.1.3.10).
        assert!(!x224(&[]).extended_client_data(), "nothing negotiated yet");
        for (flags, supported) in [(0x00, false), (0x01, true), (0x1F, true), (0x1E, false)] {
            let mut cc = confirm_with_neg_rsp(PROTOCOL_HYBRID);
            cc[8] = flags;
            let mut x = x224(&[tpkt(&cc)]);
            block_on(x.recv_confirm()).unwrap();
            assert_eq!(x.extended_client_data(), supported, "flags {flags:#04x}");
        }
    }

    #[test]
    fn recv_confirm_reports_a_negotiation_failure_code() {
        let mut x = x224(&[tpkt(&confirm_with_neg_failure(0x0000_0005))]);
        let err = block_on(x.recv_confirm()).unwrap_err();
        assert_eq!(
            err.to_string(),
            "Protocol error: RDP negotiation failure code=0x00000005"
        );
        assert_eq!(x.selected_protocol(), PROTOCOL_RDP);
    }

    #[test]
    fn recv_confirm_rejects_a_short_or_foreign_tpdu() {
        let mut x = x224(&[tpkt(&[0x05, TPDU_CONNECTION_CONFIRM, 0, 0, 0, 0])]);
        assert!(matches!(
            block_on(x.recv_confirm()),
            Err(RdpError::Protocol(m)) if m == "X224 confirm too short"
        ));
        let mut x = x224(&[tpkt(&[0x06, TPDU_CONNECTION_REQUEST, 0, 0, 0, 0, 0])]);
        assert!(matches!(
            block_on(x.recv_confirm()),
            Err(RdpError::Protocol(m)) if m == "Expected CC, got e0"
        ));
        let mut x = x224(&[]);
        assert!(matches!(block_on(x.recv_confirm()), Err(RdpError::Closed)));
    }

    #[test]
    fn recv_confirm_tells_no_response_from_a_malformed_one_at_the_lengths_boundaries() {
        // cargo-mutants (2026-10-30): the two length checks' `<` read as
        // `==`, `<=` and `>` lived. LI 6 is a confirm with no negotiation
        // response at all (standard RDP security, refused as such); LI 7 is
        // a response too short to be one (malformed); a response followed
        // by bytes the LI does not count is read whole; one byte short of
        // its LI is malformed.
        let mut no_response = confirm_with_neg_rsp(PROTOCOL_HYBRID);
        no_response[0] = 6;
        let mut x = x224(&[tpkt(&no_response)]);
        assert!(matches!(
            block_on(x.recv_confirm()),
            Err(RdpError::Protocol(m)) if m.contains("carries no RDP_NEG_RSP")
        ));
        let mut too_short = confirm_with_neg_rsp(PROTOCOL_HYBRID);
        too_short[0] = 7;
        let mut x = x224(&[tpkt(&too_short)]);
        assert!(matches!(
            block_on(x.recv_confirm()),
            Err(RdpError::Protocol(m)) if m.contains("malformed negotiation response")
        ));
        let mut trailing = confirm_with_neg_rsp(PROTOCOL_HYBRID);
        trailing.extend_from_slice(&[0xAA, 0xBB]);
        let mut x = x224(&[tpkt(&trailing)]);
        assert_eq!(block_on(x.recv_confirm()).unwrap(), PROTOCOL_HYBRID);
        let mut one_short = confirm_with_neg_rsp(PROTOCOL_HYBRID);
        one_short[0] = 15;
        let mut x = x224(&[tpkt(&one_short)]);
        assert!(matches!(
            block_on(x.recv_confirm()),
            Err(RdpError::Protocol(m)) if m.contains("malformed negotiation response")
        ));
    }

    #[test]
    fn recv_confirm_rejects_an_unknown_or_truncated_neg_rsp() {
        // SEC-01: an unknown negotiation type, a truncated response or an LI
        // that does not cover one are refused rather than read as standard
        // RDP security, and `selected_protocol` stays untouched.
        let mut unknown_type = confirm_with_neg_rsp(PROTOCOL_HYBRID);
        unknown_type[7] = 0x04;
        let mut x = x224(&[tpkt(&unknown_type)]);
        assert!(matches!(
            block_on(x.recv_confirm()),
            Err(RdpError::Protocol(m)) if m == "X224 confirm carries an unknown negotiation type 0x04"
        ));
        assert_eq!(x.selected_protocol(), PROTOCOL_RDP);

        let truncated = &confirm_with_neg_rsp(PROTOCOL_HYBRID)[..14];
        let mut x = x224(&[tpkt(truncated)]);
        assert!(matches!(
            block_on(x.recv_confirm()),
            Err(RdpError::Protocol(_))
        ));
        assert_eq!(x.selected_protocol(), PROTOCOL_RDP);

        let mut short_li = confirm_with_neg_rsp(PROTOCOL_HYBRID);
        short_li[0] = 6;
        let mut x = x224(&[tpkt(&short_li)]);
        assert!(matches!(
            block_on(x.recv_confirm()),
            Err(RdpError::Protocol(_))
        ));
        assert_eq!(x.selected_protocol(), PROTOCOL_RDP);
    }

    /// CL-12 (inventory 2026-10-17): the RDP_NEG_RSP is read only when the
    /// LI covers it and its own length field says 8 (MS-RDPBCGR 2.2.1.2.1).
    #[test]
    fn recv_confirm_refuses_a_neg_rsp_its_li_or_length_does_not_cover() {
        for (at, value) in [(0, 0x07), (0, 0x0D), (9, 0x07), (9, 0x10), (10, 0x01)] {
            let mut cc = confirm_with_neg_rsp(PROTOCOL_HYBRID);
            cc[at] = value;
            let mut x = x224(&[tpkt(&cc)]);
            assert!(
                matches!(block_on(x.recv_confirm()), Err(RdpError::Protocol(_))),
                "byte {at} = {value:#04x}"
            );
            assert_eq!(x.selected_protocol(), PROTOCOL_RDP);
        }
    }

    #[test]
    fn x224_recv_confirm_without_neg_rsp_is_error() {
        // SEC-01: the 7-byte confirm of a legacy server, or of an attacker who
        // dropped the RDP_NEG_RSP, must not put the client on plain RDP.
        let mut x = x224(&[tpkt(&CONFIRM_WITHOUT_NEG_RSP)]);
        assert!(matches!(
            block_on(x.recv_confirm()),
            Err(RdpError::Protocol(m)) if m.starts_with("X224 confirm carries no RDP_NEG_RSP")
        ));
        assert_eq!(x.selected_protocol(), PROTOCOL_RDP);
    }

    #[test]
    fn x224_recv_confirm_selected_protocol_rdp_is_error() {
        let mut x = x224(&[tpkt(&confirm_with_neg_rsp(PROTOCOL_RDP))]);
        assert!(matches!(
            block_on(x.recv_confirm()),
            Err(RdpError::Protocol(m))
                if m == "X224 confirm selected protocol 0x00000000, which is not one of the requested 0x00000003"
        ));
        assert_eq!(x.selected_protocol(), PROTOCOL_RDP);
    }

    #[test]
    fn x224_recv_confirm_rejects_a_protocol_outside_the_requested_set() {
        // RDSTLS (0x04), an unknown bit, and "both at once" are not answers to
        // a request for TLS|CredSSP (MS-RDPBCGR 2.2.1.2.1: one selection),
        // which is what an X224 asks for until `connect` says otherwise.
        for proto in [0x04u32, 0x08, 0x8000_0000, PROTOCOL_SSL | PROTOCOL_HYBRID] {
            let mut x = x224(&[tpkt(&confirm_with_neg_rsp(proto))]);
            assert!(
                matches!(block_on(x.recv_confirm()), Err(RdpError::Protocol(_))),
                "protocol 0x{proto:08x} accepted"
            );
            assert_eq!(x.selected_protocol(), PROTOCOL_RDP);
        }
    }

    #[test]
    fn send_prefixes_the_data_tpdu_header() {
        let mut x = x224(&[]);
        block_on(x.send(&[0xAA, 0xBB])).unwrap();
        assert_eq!(
            sent(x)[0],
            [0x03, 0x00, 0x00, 0x09, 0x02, 0xF0, 0x80, 0xAA, 0xBB]
        );
    }

    #[test]
    fn recv_strips_the_data_tpdu_header_and_passes_fastpath_through() {
        let mut x = x224(&[
            tpkt(&[0x02, 0xF0, 0x80, 0x11, 0x22]),
            tpkt(&[0x02, 0xF0, 0x80]),
            vec![0x00, 0x04, 0xEE, 0xFF],
            tpkt(&[0x02, 0xF0]),
        ]);
        assert_eq!(block_on(x.recv()).unwrap(), (false, vec![0x11, 0x22]));
        assert_eq!(block_on(x.recv()).unwrap(), (false, vec![]));
        assert_eq!(block_on(x.recv()).unwrap(), (true, vec![0xEE, 0xFF]));
        assert!(matches!(
            block_on(x.recv()),
            Err(RdpError::Protocol(m)) if m == "X224 data too short"
        ));
        assert!(matches!(block_on(x.recv()), Err(RdpError::Closed)));
    }

    #[test]
    fn tpkt_mut_and_into_tpkt_reach_the_transport() {
        let mut x = x224(&[]);
        block_on(x.tpkt_mut().send(&[0x01])).unwrap();
        assert_eq!(sent(x)[0], [0x03, 0x00, 0x00, 0x05, 0x01]);
    }

    #[test]
    fn every_step_is_traced_with_a_hex_dump() {
        crate::test_log::install();
        let mut x = x224(&[
            tpkt(&confirm_with_neg_rsp(PROTOCOL_SSL)),
            tpkt(&[0x02, 0xF0, 0x80, 0x11]),
            vec![0x00, 0x03, 0xEE],
        ]);
        block_on(x.connect("a", None, TLS_AND_CREDSSP)).unwrap();
        block_on(x.recv_confirm()).unwrap();
        block_on(x.send(&[0x22])).unwrap();
        block_on(x.recv()).unwrap();
        block_on(x.recv()).unwrap();
        let trace: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(level, msg)| *level == log::Level::Trace && msg.starts_with("[X224]"))
            .map(|(_, m)| m)
            .collect();
        assert_eq!(
            trace,
            [
                "[X224] send CR  li=0x22 len=35 hex=22 e0 00 00 00 00 00 cookie or token 20 bytes, redacted, then hex=01 00 08 00 03 00 00 00",
                "[X224] recv CC  len=15 hex=0e d0 00 00 12 34 00 02 00 08 00 01 00 00 00",
                "[X224] send MCS len=4 hex=02 f0 80 22",
                "[X224] recv MCS  len=4 hex=02 f0 80 11",
                "[X224] recv FastPath len=1",
            ]
        );
    }

    /// An MCS Send Data Request carrying a ClientInfo PDU (SEC_INFO_PKT,
    /// empty domain, user "u") with `password`, as `McsClient::send_data`
    /// hands it to `X224::send` in step 7 of `RdpSession::login`.
    fn client_info_mcs_pdu(password: &str) -> Vec<u8> {
        let pass: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut info = vec![0x40, 0x00, 0x00, 0x00];
        info.extend_from_slice(&[0u8; 4]);
        info.extend_from_slice(&0x0001_0000u32.to_le_bytes());
        info.extend_from_slice(&[0, 0, 2, 0]);
        info.extend_from_slice(&(pass.len() as u16).to_le_bytes());
        info.extend_from_slice(&[0, 0, 0, 0]);
        info.extend_from_slice(&[0, 0, b'u', 0, 0, 0]);
        info.extend_from_slice(&pass);
        info.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut pdu = vec![0x64, 0x00, 0x03, 0x03, 0xEB, 0x70, info.len() as u8];
        pdu.extend_from_slice(&info);
        pdu
    }

    #[test]
    fn x224_trace_dump_redacts_client_info() {
        crate::test_log::install();
        let mut x = x224(&[]);
        block_on(x.send(&client_info_mcs_pdu("S3cretPassw0rd"))).unwrap();
        let records = crate::test_log::records();
        assert!(!records.is_empty(), "the send is still traced");
        for (_, msg) in records {
            assert!(
                !msg.contains("53 00 33 00 63 00"),
                "trace line leaks the password prefix: {msg}"
            );
        }
    }

    /// An MCS Send Data Request (`kind` 25) or Indication (26), initiator
    /// 1007, on `channel`, carrying `user`: what `X224::send` is handed, and
    /// what `X224::recv` reads behind the X.224 Data header.
    fn send_data_mcs(kind: u8, channel: u16, user: &[u8]) -> Vec<u8> {
        let mut mcs = vec![kind << 2, 0x00, 0x06];
        mcs.extend_from_slice(&channel.to_be_bytes());
        mcs.push(0x70);
        if user.len() < 128 {
            mcs.push(user.len() as u8);
        } else {
            mcs.extend_from_slice(&(user.len() as u16 | 0x8000).to_be_bytes());
        }
        mcs.extend_from_slice(user);
        mcs
    }

    /// Send `mcs` and read it back as the server's: the two X.224 dumps of
    /// one PDU.
    fn both_dumps(mcs: &[u8], io_channel: Option<u16>) -> Vec<String> {
        crate::test_log::install();
        let mut tpdu = vec![0x02, 0xF0, 0x80];
        tpdu.extend_from_slice(mcs);
        let mut x = x224(&[tpkt(&tpdu)]);
        if let Some(io_channel) = io_channel {
            x.set_io_channel(io_channel);
        }
        block_on(x.send(mcs)).unwrap();
        block_on(x.recv()).unwrap();
        crate::test_log::records()
            .into_iter()
            .filter(|(_, msg)| msg.starts_with("[X224]"))
            .map(|(_, msg)| msg)
            .collect()
    }

    /// CLAUDE.md, "Working rules": a Send Data PDU on any channel but the I/O
    /// channel shows its headers, its channel id and its length, never its
    /// user data, in both PER length forms and both directions.
    #[test]
    fn static_channel_user_data_is_redacted_in_both_dumps() {
        let secret: Vec<u8> = "SECRET"
            .repeat(30)
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let cases = [
            (25, 20, "len=30 hex=02 f0 80 64 00 06 03 ee 70 14 channel=1006 user data 20 bytes, redacted"),
            (25, 300, "len=311 hex=02 f0 80 64 00 06 03 ee 70 81 2c channel=1006 user data 300 bytes, redacted"),
            (26, 20, "len=30 hex=02 f0 80 68 00 06 03 ee 70 14 channel=1006 user data 20 bytes, redacted"),
            (26, 300, "len=311 hex=02 f0 80 68 00 06 03 ee 70 81 2c channel=1006 user data 300 bytes, redacted"),
        ];
        for (kind, len, line) in cases {
            let lines = both_dumps(&send_data_mcs(kind, 1006, &secret[..len]), None);
            assert_eq!(
                lines,
                [
                    format!("[X224] send MCS {line}"),
                    format!("[X224] recv MCS  {line}")
                ],
                "kind {kind}, {len} bytes"
            );
        }
    }

    /// `recv` takes whatever three bytes open a TPDU as its X.224 Data
    /// header (MS-RDPBCGR 2.2.6.1: `x224Data`, 3 bytes) and hands on what
    /// follows, so its dump redacts a static channel's user data behind the
    /// same three bytes, whatever they are.
    #[test]
    fn user_data_behind_any_x224_header_is_redacted() {
        let secret: Vec<u8> = "SECRET"
            .repeat(2)
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let mcs = send_data_mcs(26, 1006, &secret[..20]);
        for header in [[0x02, 0xF0, 0x00], [0x02, 0xF0, 0x81], [0x03, 0xF0, 0x80]] {
            crate::test_log::install();
            let mut tpdu = header.to_vec();
            tpdu.extend_from_slice(&mcs);
            let mut x = x224(&[tpkt(&tpdu)]);
            assert_eq!(block_on(x.recv()).unwrap(), (false, mcs.clone()));
            let [h0, h1, h2] = header;
            let lines: Vec<String> = crate::test_log::records()
                .into_iter()
                .filter(|(_, msg)| msg.starts_with("[X224]"))
                .map(|(_, msg)| msg)
                .collect();
            assert_eq!(
                lines,
                [format!(
                    "[X224] recv MCS  len=30 hex={h0:02x} {h1:02x} {h2:02x} 68 00 06 03 ee 70 14 channel=1006 user data 20 bytes, redacted"
                )],
                "header {header:02x?}"
            );
        }
    }

    /// Both kinds, both PER length forms, and the spec's own PDUs on 1003
    /// (MS-RDPBCGR 4.1.9 and 4.1.11) dump whole on the I/O channel, as every
    /// PDU did before the redaction; so does one on another channel once
    /// the Connect Response has named that one the I/O channel.
    #[test]
    fn io_channel_pdus_dump_as_they_always_have() {
        use crate::protocol::sec::spec_dumps::{frame, LICENSE_ERROR, SECURITY_EXCHANGE};
        let line = "len=14 hex=02 f0 80 68 00 06 03 eb 70 04 ab ab ab ab";
        assert_eq!(
            both_dumps(&send_data_mcs(26, 1003, &[0xAB; 4]), None),
            [
                format!("[X224] send MCS {line}"),
                format!("[X224] recv MCS  {line}")
            ]
        );
        let built = [25, 26]
            .into_iter()
            .flat_map(|kind| [20, 300].map(|len| send_data_mcs(kind, 1003, &vec![0xAB; len])));
        let spec = [SECURITY_EXCHANGE, LICENSE_ERROR].map(|dump| frame(dump)[7..].to_vec());
        for mcs in built.chain(spec) {
            let mut tpdu = X224_DATA_HEADER.to_vec();
            tpdu.extend_from_slice(&mcs);
            let hex: Vec<String> = tpdu.iter().take(64).map(|b| format!("{b:02x}")).collect();
            let more = if tpdu.len() > 64 {
                format!("...({}bytes)", tpdu.len())
            } else {
                String::new()
            };
            let line = format!("len={} hex={}{more}", tpdu.len(), hex.join(" "));
            assert_eq!(
                both_dumps(&mcs, None),
                [
                    format!("[X224] send MCS {line}"),
                    format!("[X224] recv MCS  {line}")
                ]
            );
        }
        let line = "len=14 hex=02 f0 80 68 00 06 03 f2 70 04 ab ab ab ab";
        assert_eq!(
            both_dumps(&send_data_mcs(26, 1010, &[0xAB; 4]), Some(1010)),
            [
                format!("[X224] send MCS {line}"),
                format!("[X224] recv MCS  {line}")
            ]
        );
    }

    /// Split a Connection Request back into (li, cookie-or-token, neg_req).
    fn split_request(out: &[u8]) -> (usize, &[u8], &[u8]) {
        let li = out[0] as usize;
        assert_eq!(out.len(), 1 + li);
        assert_eq!(&out[1..7], &[TPDU_CONNECTION_REQUEST, 0, 0, 0, 0, 0]);
        let (variable, neg) = out[7..].split_at(out.len() - 7 - 8);
        (li, variable, neg)
    }

    proptest! {
        /// Any bytes, a server's included: the reader of a Connection
        /// Request's variable part never panics, its span is inside the
        /// TPDU, and the dump that uses it never panics either.
        #[test]
        fn any_bytes_are_dumped_without_a_panic(
            tpdu in proptest::collection::vec(any::<u8>(), 0..300),
            cr in any::<bool>(),
        ) {
            let mut tpdu = tpdu;
            if cr && tpdu.len() > 1 {
                tpdu[1] = TPDU_CONNECTION_REQUEST;
            }
            if let Some((at, len)) = connection_request_variable(&tpdu) {
                prop_assert!(at + len <= tpdu.len());
            }
            let _ = traced_bytes(&tpdu, 0, false, 1003);
        }

        /// What the reader finds is what the builder wrote between the fixed
        /// header and the RDP_NEG_REQ: the cookie for any user, or the token.
        #[test]
        fn the_reader_finds_the_cookie_or_token_the_builder_wrote(
            user in "[a-zA-Z0-9._-]{0,40}",
            token in proptest::option::of("Cookie: msts=[0-9]{1,30}"),
        ) {
            let built = build_connection_request(
                &user,
                token.as_deref().map(str::as_bytes),
                TLS_AND_CREDSSP,
            )
            .unwrap();
            let (at, len) = connection_request_variable(&built).expect("a Connection Request");
            let variable = match &token {
                Some(token) => format!("{token}\r\n"),
                None => format!("Cookie: mstshash={user}\r\n"),
            };
            prop_assert_eq!(&built[at..at + len], variable.as_bytes());
        }
    }

    proptest! {
        #[test]
        fn connection_request_round_trips_the_username(
            username in "[A-Za-z0-9_.@-]{0,200}",
        ) {
            let out = build_connection_request(&username, None, TLS_AND_CREDSSP).unwrap();
            let (li, cookie, neg) = split_request(&out);
            prop_assert_eq!(li, 6 + 19 + username.len() + 8);
            let expected = format!("Cookie: mstshash={username}\r\n");
            prop_assert_eq!(cookie, expected.as_bytes());
            prop_assert_eq!(neg, &NEG_REQ);
        }

        #[test]
        fn connection_request_round_trips_a_routing_token(
            token in proptest::collection::vec(any::<u8>(), 0..250),
        ) {
            match build_connection_request("x", Some(&token), TLS_AND_CREDSSP) {
                Ok(out) => {
                    let (_, variable, neg) = split_request(&out);
                    prop_assert_eq!(neg, &NEG_REQ);
                    if token.ends_with(b"\r\n") {
                        prop_assert_eq!(variable, &token[..]);
                    } else {
                        prop_assert_eq!(&variable[..token.len()], &token[..]);
                        prop_assert_eq!(&variable[token.len()..], b"\r\n");
                    }
                    prop_assert!(out.len() <= 255);
                }
                Err(RdpError::Protocol(_)) => {
                    // Only a token that no longer fits the one-byte LI is refused.
                    let with_crlf = token.len() + if token.ends_with(b"\r\n") { 0 } else { 2 };
                    prop_assert!(6 + with_crlf + 8 > 254);
                }
                Err(e) => prop_assert!(false, "unexpected error {e}"),
            }
        }

        /// `routing_token_fits` is the builder's rule, not a second one.
        #[test]
        fn a_token_fits_exactly_when_the_builder_takes_it(
            token in proptest::collection::vec(any::<u8>(), 0..300),
            crlf in any::<bool>(),
        ) {
            let mut token = token;
            if crlf {
                token.extend_from_slice(b"\r\n");
            }
            prop_assert_eq!(
                routing_token_fits(&token),
                build_connection_request("x", Some(&token), TLS_AND_CREDSSP).is_ok()
            );
        }

        #[test]
        fn a_username_that_does_not_fit_the_li_byte_is_refused(len in 222usize..400) {
            let username = "a".repeat(len);
            prop_assert!(matches!(
                build_connection_request(&username, None, TLS_AND_CREDSSP),
                Err(RdpError::Protocol(_))
            ));
        }

        #[test]
        fn recv_confirm_never_panics_on_arbitrary_payloads(
            payload in proptest::collection::vec(any::<u8>(), 0..40),
        ) {
            let mut x = x224(&[tpkt(&payload)]);
            match block_on(x.recv_confirm()) {
                Ok(p) => {
                    // Ok needs a well-formed NEG_RSP selecting TLS or CredSSP.
                    prop_assert!(p == PROTOCOL_SSL || p == PROTOCOL_HYBRID);
                    prop_assert!(payload.len() >= 15 && payload[7] == TYPE_RDP_NEG_RSP);
                    prop_assert_eq!(x.selected_protocol(), p);
                }
                Err(RdpError::Protocol(_)) => prop_assert_eq!(x.selected_protocol(), PROTOCOL_RDP),
                Err(e) => prop_assert!(false, "unexpected error {e}"),
            }
        }

        #[test]
        fn a_neg_rsp_confirm_truncated_anywhere_never_selects_a_protocol(
            cut in 0usize..15,
        ) {
            let full = confirm_with_neg_rsp(PROTOCOL_HYBRID);
            let mut x = x224(&[tpkt(&full[..cut])]);
            prop_assert!(matches!(
                block_on(x.recv_confirm()),
                Err(RdpError::Protocol(_))
            ));
            prop_assert_eq!(x.selected_protocol(), PROTOCOL_RDP);
        }

        #[test]
        fn recv_never_panics_on_arbitrary_payloads(
            payload in proptest::collection::vec(any::<u8>(), 0..16),
        ) {
            let mut x = x224(&[tpkt(&payload)]);
            match block_on(x.recv()) {
                Ok((false, data)) => prop_assert_eq!(&data[..], &payload[3..]),
                Ok((true, _)) => prop_assert!(false, "a TPKT frame is never fastpath"),
                Err(RdpError::Protocol(_)) => prop_assert!(payload.len() < 3),
                Err(e) => prop_assert!(false, "unexpected error {e}"),
            }
        }
    }

    #[test]
    fn connection_request_carries_the_mstshash_cookie() {
        let out = build_connection_request("alice", None, TLS_AND_CREDSSP).unwrap();
        let mut expected = vec![0x26, 0xE0, 0x00, 0x00, 0x00, 0x00, 0x00];
        expected.extend_from_slice(b"Cookie: mstshash=alice\r\n");
        expected.extend_from_slice(&NEG_REQ);
        assert_eq!(out, expected);
    }

    #[test]
    fn routing_token_replaces_the_cookie_verbatim() {
        let token = b"Cookie: msts=123456789\r\n";
        let out = build_connection_request("alice", Some(token), TLS_AND_CREDSSP).unwrap();
        assert_eq!(out[0], 0x26);
        assert_eq!(out.len(), 39);
        assert_eq!(&out[7..31], token);
        assert!(!out.windows(8).any(|w| w == b"mstshash"));
        assert_eq!(&out[31..], &NEG_REQ);
    }

    #[test]
    fn routing_token_gets_a_crlf_when_missing() {
        let out =
            build_connection_request("alice", Some(b"Cookie: msts=1"), TLS_AND_CREDSSP).unwrap();
        assert_eq!(&out[7..23], b"Cookie: msts=1\r\n");
        assert_eq!(out[0], 30);
        assert_eq!(&out[23..], &NEG_REQ);
    }

    #[test]
    fn a_token_of_240_bytes_with_its_crlf_fits_and_one_more_does_not() {
        assert_eq!(MAX_CONNECTION_REQUEST_VARIABLE, 240);
        assert!(routing_token_fits(&[b'x'; 238]));
        assert!(!routing_token_fits(&[b'x'; 239]));
        let mut with_crlf = vec![b'x'; 238];
        with_crlf.extend_from_slice(b"\r\n");
        assert!(routing_token_fits(&with_crlf));
        with_crlf.insert(0, b'x');
        assert!(!routing_token_fits(&with_crlf));
    }

    #[test]
    fn oversized_routing_token_is_rejected() {
        let mut token = vec![b'x'; 238];
        token.extend_from_slice(b"\r\n");
        let out = build_connection_request("alice", Some(&token), TLS_AND_CREDSSP).unwrap();
        assert_eq!(out[0], 254);

        let mut token = vec![b'x'; 239];
        token.extend_from_slice(b"\r\n");
        assert!(matches!(
            build_connection_request("alice", Some(&token), TLS_AND_CREDSSP),
            Err(RdpError::Protocol(_))
        ));
    }
}
