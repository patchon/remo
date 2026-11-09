//! MCS (T.125): the channel layer every slow-path PDU travels on.
//!
//! Connect Initial and Connect Response carry the GCC user data
//! ([`gcc`](super::gcc)); then Erect Domain, Attach User and a Channel Join
//! for each channel the server named. After that the layer is Send Data
//! Request and Send Data Indication, which prefix a channel id to the PDU
//! above.

use super::ber;
use super::gcc::{parse_gcc_response, ServerData};
use super::per;
use crate::error::RdpError;
use crate::protocol::sec::{
    send_data_channel, user_data_is_client_info, OutFrame, DEFAULT_IO_CHANNEL,
};
use crate::protocol::x224::X224;
use crate::protocol::Transport;

const MCS_CONNECT_INITIAL: u8 = 0x65;
const MCS_CONNECT_RESPONSE: u8 = 0x66;
const MCS_ERECT_DOMAIN_REQUEST: u8 = 1;
const MCS_DISCONNECT_PROVIDER_ULTIMATUM: u8 = 8;
const MCS_ATTACH_USER_REQUEST: u8 = 10;
const MCS_ATTACH_USER_CONFIRM: u8 = 11;
const MCS_CHANNEL_JOIN_REQUEST: u8 = 14;
const MCS_CHANNEL_JOIN_CONFIRM: u8 = 15;
const MCS_SEND_DATA_REQUEST: u8 = 25;
const MCS_SEND_DATA_INDICATION: u8 = 26;

/// The channel id [`McsClient::recv_data`] hands a fast-path PDU under: such
/// a PDU has no MCS framing and so no channel of its own, and no real
/// channel may be this one (a Connect Response naming it as the I/O channel
/// is refused; login takes a static channel given it as none).
pub(crate) const FAST_PATH_CHANNEL: u16 = 0xFFFF;

/// The MCS layer: channel setup, then Send Data in both directions.
///
/// The methods are meant to be called in the order of the connection
/// sequence: [`connect`](Self::connect),
/// [`recv_connect_response`](Self::recv_connect_response),
/// [`erect_domain`](Self::erect_domain), [`attach_user`](Self::attach_user),
/// [`recv_attach_user_confirm`](Self::recv_attach_user_confirm), then a
/// [`channel_join`](Self::channel_join) and
/// [`recv_channel_join_confirm`](Self::recv_channel_join_confirm) pair for the
/// user channel, the IO channel, the message channel when the server named
/// one, and each static channel the server assigned.
/// Only after that do [`send_data`](Self::send_data) and
/// [`recv_data`](Self::recv_data) work.
pub struct McsClient<T: Transport> {
    /// The layer below. Public because the connection sequence has to reach
    /// past MCS for the TLS upgrade and the X.224 negotiation result.
    pub x224: X224<T>,
    /// This client's MCS user id, from the Attach User Confirm. Zero until
    /// that has arrived, and a channel join sent before then is a bug — see
    /// [`channel_join`](Self::channel_join).
    pub user_channel: u16,
    /// The channel every share-level PDU travels on, from Server Network
    /// Data; 1003 until then. Private, and written only by
    /// [`set_io_channel`](Self::set_io_channel), because the trace dumps
    /// below show user data on this channel alone and have to hold the same
    /// id: a field written by hand reached this layer and not the dumps,
    /// which would then show the user data of whatever channel had the old
    /// id, a clipboard's included, and redact the real I/O channel's.
    io_channel: u16,
}

/// One T.125 DomainParameters set (section 7, part 7), in the order the
/// SEQUENCE encodes them.
///
/// A Connect Initial carries three of these — target, minimum and maximum —
/// and as eight positional integers they read as `(34, 2, 0, 1, 0, 1, 65535,
/// 2)`, where nothing says which 1 is `numPriorities` and which is
/// `maxHeight`. The field names are the spec's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DomainParameters {
    max_channel_ids: i32,
    max_user_ids: i32,
    max_token_ids: i32,
    num_priorities: i32,
    min_throughput: i32,
    max_height: i32,
    max_mcs_pdu_size: i32,
    protocol_version: i32,
}

impl DomainParameters {
    /// What this client asks for. These are the fixed triple a Windows client
    /// sends; nothing about them is negotiable in practice.
    const TARGET: Self = Self {
        max_channel_ids: 34,
        max_user_ids: 2,
        max_token_ids: 0,
        num_priorities: 1,
        min_throughput: 0,
        max_height: 1,
        max_mcs_pdu_size: 65535,
        protocol_version: 2,
    };
    /// The least this client will accept.
    const MIN: Self = Self {
        max_channel_ids: 1,
        max_user_ids: 1,
        max_token_ids: 1,
        num_priorities: 1,
        min_throughput: 0,
        max_height: 1,
        max_mcs_pdu_size: 1056,
        protocol_version: 2,
    };
    /// The most it will accept.
    const MAX: Self = Self {
        max_channel_ids: 65535,
        max_user_ids: 64535,
        max_token_ids: 0,
        num_priorities: 1,
        min_throughput: 0,
        max_height: 1,
        max_mcs_pdu_size: 65535,
        protocol_version: 2,
    };
}

fn encode_domain_params(p: DomainParameters) -> Vec<u8> {
    let mut seq = Vec::new();
    for field in [
        p.max_channel_ids,
        p.max_user_ids,
        p.max_token_ids,
        p.num_priorities,
        p.min_throughput,
        p.max_height,
        p.max_mcs_pdu_size,
        p.protocol_version,
    ] {
        seq.extend_from_slice(&ber::encode_integer(field));
    }
    ber::encode_sequence(&seq)
}

/// `data` on `channel_id` as an MCS Send Data Request from `user_channel`:
/// the one writer of its header, for a request sent alone or with others.
///
/// # Errors
///
/// [`RdpError::Protocol`] for `data` past the PER length determinant.
fn send_data_request(
    user_channel: u16,
    channel_id: u16,
    data: &[u8],
) -> Result<OutFrame, RdpError> {
    // The header is built apart from the user data, so the frame below
    // is sized once and the Client Info's copy wiped (SEC-18). A Send
    // Data Request past the PER determinant's range is refused rather
    // than sent with a wrapped length.
    let mut header = vec![MCS_SEND_DATA_REQUEST << 2];
    per::write_integer_16(&mut header, user_channel, 1001); // initiator
    per::write_integer_16(&mut header, channel_id, 0);
    header.push(0x70); // dataPriority high, segmentation begin|end
    per::write_length(&mut header, data.len()).map_err(|_| {
        RdpError::Protocol(format!(
            "MCS Send Data Request of {} bytes is past the PER length determinant",
            data.len()
        ))
    })?;
    let total = header.len() + data.len();
    let mut buf = OutFrame::new(total, user_data_is_client_info(data));
    buf.extend_from_slice(&header);
    buf.extend_from_slice(data);
    debug_assert_eq!(
        buf.len(),
        total,
        "the Send Data Request outgrew the buffer reserved for it"
    );
    Ok(buf)
}

impl<T: Transport> McsClient<T> {
    /// Wrap an X.224 layer whose negotiation has already completed. Nothing
    /// is connected yet.
    pub fn new(x224: X224<T>) -> Self {
        McsClient {
            x224,
            user_channel: 0,
            io_channel: DEFAULT_IO_CHANNEL,
        }
    }

    /// The channel every share-level PDU travels on (MS-RDPBCGR 2.2.1.4.4's
    /// MCSChannelId): what the Connect Response named, or 1003 before it.
    pub(crate) fn io_channel(&self) -> u16 {
        self.io_channel
    }

    /// Make `channel` the I/O channel, here and in the trace dumps below,
    /// which print a Send Data PDU's user data for the I/O channel alone
    /// (CLAUDE.md, "Working rules"). The one writer of it, so the two cannot
    /// disagree; [`recv_connect_response`](Self::recv_connect_response)
    /// calls it with the channel the server named.
    pub fn set_io_channel(&mut self, channel: u16) {
        self.io_channel = channel;
        self.x224.set_io_channel(channel);
    }

    /// Send the MCS Connect Initial PDU (T.125 11.1) carrying `gcc_data` as
    /// its user data — the GCC Conference Create Request from
    /// `gcc::create_gcc_data`.
    ///
    /// The domain parameters are the fixed target/minimum/maximum triple a
    /// Windows client sends; nothing about them is negotiable in practice.
    ///
    /// # Errors
    ///
    /// Whatever the transport returns; the PDU itself is built from values
    /// this side owns and cannot fail to encode.
    pub async fn connect(&mut self, gcc_data: &[u8]) -> Result<(), RdpError> {
        let calling_domain = ber::encode_octet_string(&[0x01]);
        let called_domain = ber::encode_octet_string(&[0x01]);
        let upward_flag = ber::encode_bool(true);

        let target_params = encode_domain_params(DomainParameters::TARGET);
        let min_params = encode_domain_params(DomainParameters::MIN);
        let max_params = encode_domain_params(DomainParameters::MAX);
        let user_data = ber::encode_octet_string(gcc_data);

        let mut inner = Vec::new();
        inner.extend_from_slice(&calling_domain);
        inner.extend_from_slice(&called_domain);
        inner.extend_from_slice(&upward_flag);
        inner.extend_from_slice(&target_params);
        inner.extend_from_slice(&min_params);
        inner.extend_from_slice(&max_params);
        inner.extend_from_slice(&user_data);

        let mut buf = Vec::new();
        buf.push(0x7F);
        buf.push(MCS_CONNECT_INITIAL);
        buf.extend_from_slice(&ber::encode_length(inner.len()));
        buf.extend_from_slice(&inner);

        self.x224.send(&buf).await
    }

    /// Read the MCS Connect Response (T.125 11.2) and return the server's GCC
    /// data from inside it. Also sets `io_channel` from
    /// what the server assigned.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] if the PDU is not a Connect Response, if its BER
    /// structure does not decode, or if the GCC user data inside it names no
    /// I/O channel (see [`parse_gcc_response`]). Plus whatever the transport
    /// returns.
    pub async fn recv_connect_response(&mut self) -> Result<ServerData, RdpError> {
        let (_, data) = self.x224.recv().await?;
        let mut pos = 0;

        if data.len() < 2 || data[0] != 0x7F || data[1] != MCS_CONNECT_RESPONSE {
            return Err(RdpError::Protocol("Expected MCS Connect Response".into()));
        }
        pos += 2;
        let _len = ber::decode_length(&data, &mut pos)?;

        let result = ber::decode_integer(&data, &mut pos)?;
        if result != 0 {
            return Err(RdpError::Protocol(format!(
                "MCS Connect Response failed: {}",
                result
            )));
        }

        let _connect_id = ber::decode_integer(&data, &mut pos)?;

        if pos >= data.len() || data[pos] != 0x30 {
            return Err(RdpError::Protocol("Expected domain params SEQUENCE".into()));
        }
        pos += 1;
        // The DomainParameters content is skipped, not parsed; the skip
        // must not carry pos past the end (T.125 11.2, MS-RDPBCGR 2.2.1.4).
        let dp_len = ber::decode_length(&data, &mut pos)?;
        pos = pos
            .checked_add(dp_len)
            .filter(|end| *end <= data.len())
            .ok_or_else(|| {
                RdpError::Protocol("MCS Connect Response: domain params exceed PDU".into())
            })?;

        let user_data = ber::decode_octet_string(&data, &mut pos)?;

        let gcc_resp = parse_gcc_response(&user_data)?;
        // An I/O channel that is the fast-path sentinel would have every
        // share PDU on it read as a fast-path update, and the login wait out
        // its deadline saying nothing (audit 2026-10-22).
        if gcc_resp.io_channel == FAST_PATH_CHANNEL {
            return Err(RdpError::Protocol(format!(
                "MCS Connect Response names I/O channel {FAST_PATH_CHANNEL}, the id this client \
                 reads fast-path updates under"
            )));
        }
        // The dumps below show user data on this channel alone, so they
        // have to know which one it is before any user data travels.
        self.set_io_channel(gcc_resp.io_channel);

        Ok(gcc_resp)
    }

    /// Send Erect Domain Request (T.125 11.7), which has no confirm: the next
    /// step follows immediately.
    ///
    /// # Errors
    ///
    /// Whatever the transport returns.
    pub async fn erect_domain(&mut self) -> Result<(), RdpError> {
        let mut buf = vec![MCS_ERECT_DOMAIN_REQUEST << 2];
        per::write_integer(&mut buf, 0); // subHeight
        per::write_integer(&mut buf, 0); // subInterval
        self.x224.send(&buf).await
    }

    /// Send Attach User Request (T.125 11.17), asking the server for this
    /// client's user id. Pair it with
    /// [`recv_attach_user_confirm`](Self::recv_attach_user_confirm).
    ///
    /// # Errors
    ///
    /// Whatever the transport returns.
    pub async fn attach_user(&mut self) -> Result<(), RdpError> {
        let buf = vec![(MCS_ATTACH_USER_REQUEST << 2)];
        self.x224.send(&buf).await
    }

    /// Read the Attach User Confirm and store the user id in
    /// [`user_channel`](Self::user_channel).
    ///
    /// The wire carries the id minus 1001 (T.125 7.1 constrains user ids to
    /// 1001..=65535), and the initiator field is formally optional, but every
    /// later request has to carry it — so a confirm without one ends the
    /// login rather than continuing with a user id of zero.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] if the PDU is not an Attach User Confirm, if its
    /// result is not rt-successful (0), if it carries no initiator, or if the
    /// encoded id plus 1001 does not fit a `u16`. [`RdpError::Closed`] for a
    /// Disconnect Provider Ultimatum, as in [`recv_data`](Self::recv_data).
    /// Plus whatever the transport returns.
    pub async fn recv_attach_user_confirm(&mut self) -> Result<(), RdpError> {
        let (_, data) = self.x224.recv().await?;
        let data = expect_confirm(&data, MCS_ATTACH_USER_CONFIRM, "Attach User Confirm")?;
        // Layout: [type] [result: ENUMERATED] [initiator: UserId]. T.125 makes
        // the initiator optional (absent unless result is rt-successful), but
        // every later request carries it, so a confirm without one ends the
        // login. UserId is 1001..65535 (T.125 7.1) sent minus 1001; a raw
        // value that does not fit back into that range is malformed.
        let mut pos = 1;
        let result = per::read_enumerated(data, &mut pos)
            .map_err(|_| RdpError::Protocol("MCS Attach User Confirm without a result".into()))?;
        if result != 0 {
            return Err(RdpError::Protocol(format!(
                "MCS Attach User Confirm: the server refused the attach, result {result}"
            )));
        }
        // The choice octet's six bits name the PDU and the next bit says
        // whether the OPTIONAL initiator is present (X.691 18.2); with it
        // clear, bytes after the result are not an initiator.
        let present = data.first().is_some_and(|b| b & INITIATOR_PRESENT != 0);
        if !present || data.len() < pos + 2 {
            return Err(RdpError::Protocol(
                "MCS Attach User Confirm without initiator".into(),
            ));
        }
        self.user_channel = per::read_integer_16(data, &mut pos, 1001).map_err(|_| {
            RdpError::Protocol("MCS Attach User Confirm initiator out of range".into())
        })?;
        Ok(())
    }

    /// Send Channel Join Request (T.125 11.21) for `channel_id`. Every
    /// channel, including the user channel and the IO channel, has to be
    /// joined before data may travel on it.
    ///
    /// # Errors
    ///
    /// Whatever the transport returns.
    ///
    /// # Panics
    ///
    /// On a debug build, if called before
    /// [`recv_attach_user_confirm`](Self::recv_attach_user_confirm) has set
    /// [`user_channel`](Self::user_channel): the request encodes
    /// `user_channel - 1001`, which underflows from the initial zero. It is a
    /// sequencing bug in the caller, not something a server can cause.
    pub async fn channel_join(&mut self, channel_id: u16) -> Result<(), RdpError> {
        let mut buf = vec![MCS_CHANNEL_JOIN_REQUEST << 2];
        per::write_integer_16(&mut buf, self.user_channel, 1001); // initiator
        per::write_integer_16(&mut buf, channel_id, 0);
        self.x224.send(&buf).await
    }

    /// Read the Channel Join Confirm of the join of `channel_id` and check
    /// it (T.125 ChannelJoinConfirm: result, initiator, requested, channelId
    /// OPTIONAL): its result is rt-successful (0) and its `requested` is the
    /// channel asked for, since joins are confirmed one at a time and a
    /// confirm of another channel is not this join's (audit 2026-10-22,
    /// PROTO-008; FreeRDP's client likewise tracks joins by the confirmed
    /// channel).
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] if the PDU is not a Channel Join Confirm, its
    /// result is not rt-successful, or it names no channel or another one;
    /// [`RdpError::Closed`] for a Disconnect Provider Ultimatum, plus
    /// whatever the transport returns.
    pub async fn recv_channel_join_confirm(&mut self, channel_id: u16) -> Result<(), RdpError> {
        let (_, data) = self.x224.recv().await?;
        let data = expect_confirm(&data, MCS_CHANNEL_JOIN_CONFIRM, "Channel Join Confirm")?;
        let mut pos = 1;
        match per::read_enumerated(data, &mut pos) {
            Ok(0) => {}
            Ok(result) => {
                return Err(RdpError::Protocol(format!(
                    "MCS Channel Join Confirm: the server refused the join, result {result}"
                )))
            }
            Err(_) => {
                return Err(RdpError::Protocol(
                    "MCS Channel Join Confirm without a result".into(),
                ))
            }
        }
        // initiator (UserId, 1001..), then requested (ChannelId, from 0).
        let requested = per::read_integer_16(data, &mut pos, 1001)
            .and_then(|_| per::read_integer_16(data, &mut pos, 0))
            .map_err(|_| {
                RdpError::Protocol(format!(
                    "MCS Channel Join Confirm for channel {channel_id} names no channel"
                ))
            })?;
        if requested != channel_id {
            return Err(RdpError::Protocol(format!(
                "MCS Channel Join Confirm for channel {requested}, where channel {channel_id} \
                 was asked"
            )));
        }
        Ok(())
    }

    /// Send a fast-path PDU, which replaces this layer too: no Send Data
    /// Request, no channel id, no X.224 and no TPKT (MS-RDPBCGR 2.2.8.1.2).
    /// The server routes it by its event codes alone.
    ///
    /// # Errors
    ///
    /// [`X224::send_fastpath`]'s.
    pub async fn send_fastpath(&mut self, pdu: &[u8]) -> Result<(), RdpError> {
        self.x224.send_fastpath(pdu).await
    }

    /// Send `data` on `channel_id` as an MCS Send Data Request.
    ///
    /// The buffer is sized up front and wipes itself on drop when `data` is
    /// the Client Info PDU, whose password this copy would otherwise leave on
    /// the free list (SEC-18); see `sec::OutFrame`.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] for `data` longer than the PER length
    /// determinant takes (`per::MAX_LENGTH`), plus whatever the transport
    /// returns.
    ///
    /// # Panics
    ///
    /// On a debug build, if called before
    /// [`recv_attach_user_confirm`](Self::recv_attach_user_confirm) has set
    /// [`user_channel`](Self::user_channel), as [`channel_join`](Self::channel_join).
    pub async fn send_data(&mut self, channel_id: u16, data: &[u8]) -> Result<(), RdpError> {
        let buf = send_data_request(self.user_channel, channel_id, data)?;
        self.x224.send(&buf).await
    }

    /// Send the chunks of one static channel message on `channel_id`, in
    /// order and back to back (MS-RDPBCGR 3.1.5.2.1), each its own Send Data
    /// Request, as `virtual_channel_chunks` cut them, and the requests
    /// together ([`X224::send_all`]): a 128 KiB file range answer is 82
    /// chunks and 3 sends, where a send a chunk made 82 websocket messages
    /// in the browser.
    ///
    /// # Errors
    ///
    /// [`send_data`](Self::send_data)'s, before anything is sent for a chunk
    /// past the PER determinant, and [`X224::send_all`]'s.
    pub async fn send_data_chunks(
        &mut self,
        channel_id: u16,
        chunks: &[Vec<u8>],
    ) -> Result<(), RdpError> {
        // Every chunk's length is held to the PER determinant before the
        // first goes, so a message is never sent in part for a chunk past
        // it; the requests are then built one at a time as they are sent.
        if let Some(chunk) = chunks.iter().find(|chunk| chunk.len() > per::MAX_LENGTH) {
            return Err(RdpError::Protocol(format!(
                "MCS Send Data Request of {} bytes is past the PER length determinant",
                chunk.len()
            )));
        }
        let user_channel = self.user_channel;
        self.x224
            .send_all(
                chunks
                    .iter()
                    .map(|chunk| send_data_request(user_channel, channel_id, chunk)),
            )
            .await
    }

    /// Read the next PDU and return the channel it arrived on with its
    /// payload.
    ///
    /// A fast-path update has no MCS framing at all, so it comes back under
    /// the sentinel channel id **`0xFFFF`**, which is not a real MCS channel.
    /// Callers must test for it before matching the id against
    /// `io_channel` or a static channel's.
    ///
    /// # Errors
    ///
    /// [`RdpError::Closed`] when the PDU is a Disconnect Provider Ultimatum,
    /// which is how a server ends an MCS connection cleanly.
    /// [`RdpError::Protocol`] for an empty PDU, one that is not a Send Data
    /// Indication, or one too short for its own header. Plus whatever the
    /// transport returns.
    pub async fn recv_data(&mut self) -> Result<(u16, Vec<u8>), RdpError> {
        let (is_fp, mut data) = self.x224.recv().await?;
        if is_fp {
            return Ok((FAST_PATH_CHANNEL, data));
        }
        if data.is_empty() {
            return Err(RdpError::Protocol("MCS recv_data: empty".into()));
        }
        let pdu_type = data[0] >> 2;
        if pdu_type == MCS_DISCONNECT_PROVIDER_ULTIMATUM {
            return Err(RdpError::Closed);
        }
        if pdu_type != MCS_SEND_DATA_INDICATION {
            return Err(RdpError::Protocol(format!(
                "MCS recv_data: unexpected type {}",
                pdu_type
            )));
        }
        // The header is read where the trace dumps read it, so what is
        // routed as a channel's user data is what they redact as one; then
        // it is moved off the front in place, the buffer staying the PDU's
        // own from TPKT on rather than the user data copied out.
        let found = send_data_channel(&data).filter(|found| found.user_data_at <= data.len());
        let Some(found) = found else {
            return Err(RdpError::Protocol(format!(
                "MCS recv_data: Send Data Indication of {} bytes is shorter than its header",
                data.len()
            )));
        };
        data.drain(..found.user_data_at);
        Ok((found.channel, data))
    }
}

/// `data` if it is the confirm `pdu_type`, [`RdpError::Closed`] if it is a
/// Disconnect Provider Ultimatum (the server hung up, as `recv_data` reads
/// it), a protocol error naming `what` otherwise.
/// Attach User Confirm's presence bit for its OPTIONAL initiator: the bit
/// after the six of the DomainMCSPDU choice in the first octet (T.125 7,
/// X.691 18.2), set in the 0x2E servers send.
const INITIATOR_PRESENT: u8 = 0x02;

fn expect_confirm<'a>(data: &'a [u8], pdu_type: u8, what: &str) -> Result<&'a [u8], RdpError> {
    match data.first().map(|b| b >> 2) {
        Some(t) if t == pdu_type => Ok(data),
        Some(MCS_DISCONNECT_PROVIDER_ULTIMATUM) => Err(RdpError::Closed),
        _ => Err(RdpError::Protocol(format!("Expected {what}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::io::*;
    use crate::protocol::tpkt::Tpkt;
    use async_trait::async_trait;
    use proptest::prelude::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::future::Future;
    use std::pin::Pin;
    use std::rc::Rc;
    use std::task::{Context, Poll, Waker};

    // ── Scripted transport: server bytes are queued in `inbox`, every send is
    // recorded in `sent`; `recv_exact` pends until the bytes are all there.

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

    fn client() -> (McsClient<Scripted>, Inbox, Sent) {
        let inbox: Inbox = Rc::default();
        let sent: Sent = Rc::default();
        let transport = Scripted {
            inbox: inbox.clone(),
            sent: sent.clone(),
        };
        let mcs = McsClient::new(X224::new(Tpkt::new(transport)));
        (mcs, inbox, sent)
    }

    fn block_on<F: Future>(fut: F) -> F::Output {
        let mut fut = Box::pin(fut);
        match fut.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(v) => v,
            Poll::Pending => panic!("future pended: scripted bytes missing"),
        }
    }

    fn poll_once<F: Future>(fut: &mut Pin<Box<F>>) -> Poll<F::Output> {
        fut.as_mut().poll(&mut Context::from_waker(Waker::noop()))
    }

    /// TPKT + X.224 Data header around an MCS PDU, as the server sends it.
    fn framed(mcs: &[u8]) -> Vec<u8> {
        let mut frame = vec![0x03, 0x00, 0, 0, 0x02, 0xF0, 0x80];
        frame.extend_from_slice(mcs);
        let len = frame.len() as u16;
        frame[2..4].copy_from_slice(&len.to_be_bytes());
        frame
    }

    fn feed(inbox: &Inbox, bytes: &[u8]) {
        inbox.borrow_mut().extend(bytes.iter().copied());
    }

    /// The MCS bytes of the n-th recorded client frame (TPKT and X.224
    /// headers stripped and checked).
    fn sent_mcs(sent: &Sent, n: usize) -> Vec<u8> {
        let frame = sent.borrow()[n].clone();
        assert_eq!(&frame[..2], &[0x03, 0x00]);
        assert_eq!(
            u16::from_be_bytes([frame[2], frame[3]]) as usize,
            frame.len()
        );
        assert_eq!(&frame[4..7], &[0x02, 0xF0, 0x80]);
        frame[7..].to_vec()
    }

    fn is_protocol_err<T>(r: &Result<T, RdpError>) -> bool {
        matches!(r, Err(RdpError::Protocol(_)))
    }

    // ── server-side builders for the connect response

    fn server_block(block_type: u16, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        write_u16_le(&mut out, block_type);
        write_u16_le(&mut out, (payload.len() + 4) as u16);
        out.extend_from_slice(payload);
        out
    }

    fn sc_net(io_channel: u16, channels: &[u16]) -> Vec<u8> {
        let mut p = Vec::new();
        write_u16_le(&mut p, io_channel);
        write_u16_le(&mut p, channels.len() as u16);
        for ch in channels {
            write_u16_le(&mut p, *ch);
        }
        if channels.len() % 2 == 1 {
            write_u16_le(&mut p, 0);
        }
        server_block(0x0C03, &p)
    }

    fn sc_security(method: u32, random: &[u8], cert: &[u8]) -> Vec<u8> {
        let mut p = Vec::new();
        write_u32_le(&mut p, method);
        write_u32_le(&mut p, 1);
        if method != 0 {
            write_u32_le(&mut p, random.len() as u32);
            write_u32_le(&mut p, cert.len() as u32);
            p.extend_from_slice(random);
            p.extend_from_slice(cert);
        }
        server_block(0x0C02, &p)
    }

    /// T.124 ConferenceCreateResponse around the server blocks.
    fn gcc_response(blocks: &[u8]) -> Vec<u8> {
        let mut out = vec![
            0x00, 0x05, 0x00, 0x14, 0x7c, 0x00, 0x01, 0x2a, 0x14, 0x76, 0x0a, 0x01, 0x01, 0x00,
            0x01, 0xc0, 0x00, 0x4d, 0x63, 0x44, 0x6e,
        ];
        if blocks.len() < 0x80 {
            out.push(blocks.len() as u8);
        } else {
            out.push(0x80 | (blocks.len() >> 8) as u8);
            out.push(blocks.len() as u8);
        }
        out.extend_from_slice(blocks);
        out
    }

    /// MCS Connect Response (T.125 11.2, MS-RDPBCGR 2.2.1.4) with the given
    /// result and user data.
    fn connect_response(result: i32, user_data: &[u8]) -> Vec<u8> {
        let mut inner = Vec::new();
        inner.extend_from_slice(&ber::encode_tag_len(0x0A, &[result as u8]));
        inner.extend_from_slice(&ber::encode_integer(0));
        inner.extend_from_slice(&ber::encode_sequence(&[
            0x02, 0x01, 0x22, 0x02, 0x01, 0x03, 0x02, 0x01, 0x00, 0x02, 0x01, 0x01, 0x02, 0x01,
            0x00, 0x02, 0x01, 0x01, 0x02, 0x03, 0x00, 0xff, 0xf8, 0x02, 0x01, 0x02,
        ]));
        inner.extend_from_slice(&ber::encode_octet_string(user_data));
        let mut out = vec![0x7F, MCS_CONNECT_RESPONSE];
        out.extend_from_slice(&ber::encode_length(inner.len()));
        out.extend_from_slice(&inner);
        out
    }

    fn typical_response() -> Vec<u8> {
        let blocks = [
            server_block(0x0C01, &[0x04, 0x00, 0x08, 0x00, 0x02, 0, 0, 0]),
            sc_net(1003, &[1004, 1005, 1006, 1007]),
            sc_security(0, &[], &[]),
            server_block(0x0C04, &[0xF0, 0x03]),
        ]
        .concat();
        connect_response(0, &gcc_response(&blocks))
    }

    // ── constructor and connect

    #[test]
    fn new_starts_with_user_channel_0_and_io_channel_1003() {
        let (mcs, _, _) = client();
        assert_eq!(mcs.user_channel, 0);
        assert_eq!(mcs.io_channel(), 1003);
    }

    #[test]
    fn connect_sends_an_mcs_connect_initial_with_fixed_domain_parameters() {
        let (mut mcs, _, sent) = client();
        block_on(mcs.connect(&[0xAA, 0xBB, 0xCC])).unwrap();
        let pdu = sent_mcs(&sent, 0);

        let target = [
            0x30, 0x1A, 0x02, 0x01, 0x22, 0x02, 0x01, 0x02, 0x02, 0x01, 0x00, 0x02, 0x01, 0x01,
            0x02, 0x01, 0x00, 0x02, 0x01, 0x01, 0x02, 0x03, 0x00, 0xFF, 0xFF, 0x02, 0x01, 0x02,
        ];
        let min = [
            0x30, 0x19, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01,
            0x02, 0x01, 0x00, 0x02, 0x01, 0x01, 0x02, 0x02, 0x04, 0x20, 0x02, 0x01, 0x02,
        ];
        let max = [
            0x30, 0x1E, 0x02, 0x03, 0x00, 0xFF, 0xFF, 0x02, 0x03, 0x00, 0xFC, 0x17, 0x02, 0x01,
            0x00, 0x02, 0x01, 0x01, 0x02, 0x01, 0x00, 0x02, 0x01, 0x01, 0x02, 0x03, 0x00, 0xFF,
            0xFF, 0x02, 0x01, 0x02,
        ];
        let mut expected = vec![0x7F, 0x65];
        let mut inner = vec![0x04, 0x01, 0x01, 0x04, 0x01, 0x01, 0x01, 0x01, 0xFF];
        inner.extend_from_slice(&target);
        inner.extend_from_slice(&min);
        inner.extend_from_slice(&max);
        inner.extend_from_slice(&[0x04, 0x03, 0xAA, 0xBB, 0xCC]);
        expected.push(inner.len() as u8);
        expected.extend_from_slice(&inner);
        assert_eq!(pdu, expected);
    }

    #[test]
    fn connect_uses_the_long_length_form_for_real_gcc_data() {
        let (mut mcs, _, sent) = client();
        let gcc = vec![0x5A; 318];
        block_on(mcs.connect(&gcc)).unwrap();
        let pdu = sent_mcs(&sent, 0);
        assert_eq!(&pdu[..5], &[0x7F, 0x65, 0x82, 0x01, 0xA2]);
        assert_eq!(pdu.len(), 5 + 0x1A2);
        assert_eq!(&pdu[pdu.len() - 318..], &gcc[..]);
        assert_eq!(
            &pdu[pdu.len() - 322..pdu.len() - 318],
            &[0x04, 0x82, 0x01, 0x3E]
        );
    }

    // ── recv_connect_response

    #[test]
    fn recv_connect_response_reads_channels_and_message_channel() {
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &framed(&typical_response()));
        let sd = block_on(mcs.recv_connect_response()).unwrap();
        assert_eq!(sd.io_channel, 1003);
        assert_eq!(sd.channels, vec![1004, 1005, 1006, 1007]);
        assert_eq!(sd.msg_channel, Some(1008));
        assert_eq!(mcs.io_channel(), 1003);
    }

    /// The trace dumps below MCS show user data only for the I/O channel
    /// (CLAUDE.md, "Working rules"), and which channel that is comes from the
    /// Connect Response (MS-RDPBCGR 2.2.1.4.4), not from the 1003 they start
    /// with.
    #[test]
    fn the_connect_response_hands_its_io_channel_to_the_dumps() {
        crate::test_log::install();
        let (mut mcs, inbox, _) = client();
        let blocks = [sc_net(1010, &[1003]), sc_security(0, &[], &[])].concat();
        feed(
            &inbox,
            &framed(&connect_response(0, &gcc_response(&blocks))),
        );
        block_on(mcs.recv_connect_response()).unwrap();
        mcs.user_channel = 1007;
        block_on(mcs.send_data(1010, &[0xAB; 4])).unwrap();
        block_on(mcs.send_data(1003, &[0xAB; 4])).unwrap();
        let sends: Vec<String> = crate::test_log::records()
            .into_iter()
            .map(|(_, msg)| msg)
            .filter(|msg| msg.starts_with("[TPKT] send"))
            .collect();
        assert_eq!(
            sends,
            [
                "[TPKT] send total=18 hex=03 00 00 12 02 f0 80 64 00 06 03 f2 70 04 ab ab ab ab",
                "[TPKT] send total=18 hex=03 00 00 12 02 f0 80 64 00 06 03 eb 70 04 channel=1003 user data 4 bytes, redacted",
            ]
        );
    }

    /// An I/O channel id of 65535 is `recv_data`'s fast-path sentinel, so
    /// every share PDU on it would be read as a fast-path update and the
    /// login would wait out its deadline with no line naming why (found
    /// twice, audit 2026-10-22): the Connect Response is refused.
    #[test]
    fn an_io_channel_that_is_the_fast_path_sentinel_is_refused() {
        let (mut mcs, inbox, _) = client();
        feed(
            &inbox,
            &framed(&connect_response(
                0,
                &gcc_response(&sc_net(0xFFFF, &[1004])),
            )),
        );
        match block_on(mcs.recv_connect_response()) {
            Err(RdpError::Protocol(why)) => assert!(why.contains("65535"), "{why}"),
            Err(other) => panic!("expected a protocol refusal, got {other:?}"),
            Ok(_) => panic!("an I/O channel of 65535 was taken"),
        }
        assert_eq!(mcs.io_channel(), 1003, "nothing set");
    }

    /// The I/O channel is written in one place, which hands it to the dumps
    /// too: after `set_io_channel(1010)`, user data on 1010 dumps whole and
    /// on 1003, the default, is redacted as a static channel's. A field
    /// written by hand reached the MCS layer and not the dumps, which would
    /// then show the user data of whatever channel still had the old id.
    #[test]
    fn set_io_channel_hands_the_channel_to_the_dumps() {
        crate::test_log::install();
        let (mut mcs, _, _) = client();
        mcs.user_channel = 1007;
        mcs.set_io_channel(1010);
        assert_eq!(mcs.io_channel(), 1010);
        block_on(mcs.send_data(1010, &[0xAB; 4])).unwrap();
        block_on(mcs.send_data(1003, &[0xAB; 4])).unwrap();
        let sends: Vec<String> = crate::test_log::records()
            .into_iter()
            .map(|(_, msg)| msg)
            .filter(|msg| msg.starts_with("[TPKT] send"))
            .collect();
        assert_eq!(
            sends,
            [
                "[TPKT] send total=18 hex=03 00 00 12 02 f0 80 64 00 06 03 f2 70 04 ab ab ab ab",
                "[TPKT] send total=18 hex=03 00 00 12 02 f0 80 64 00 06 03 eb 70 04 channel=1003 user data 4 bytes, redacted",
            ]
        );
    }

    /// Server Security Data is checked for lengths that overrun it (CL-1)
    /// and otherwise skipped: under TLS and CredSSP nothing reads it (CL-41).
    #[test]
    fn recv_connect_response_skips_a_well_formed_security_block() {
        let (mut mcs, inbox, _) = client();
        let blocks = [sc_security(2, &[0x11; 32], &[0x22; 16]), sc_net(1003, &[])].concat();
        feed(
            &inbox,
            &framed(&connect_response(0, &gcc_response(&blocks))),
        );
        let sd = block_on(mcs.recv_connect_response()).unwrap();
        assert_eq!(sd.io_channel, 1003);
    }

    #[test]
    fn recv_connect_response_rejects_a_response_without_server_network_data() {
        let (mut mcs, inbox, _) = client();
        let blocks = [
            server_block(0x0C01, &[0x04, 0x00, 0x08, 0x00, 0x02, 0, 0, 0]),
            sc_security(0, &[], &[]),
        ]
        .concat();
        feed(
            &inbox,
            &framed(&connect_response(0, &gcc_response(&blocks))),
        );
        assert!(is_protocol_err(&block_on(mcs.recv_connect_response())));
    }

    #[test]
    fn recv_connect_response_rejects_empty_user_data() {
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &framed(&connect_response(0, &[])));
        assert!(is_protocol_err(&block_on(mcs.recv_connect_response())));
    }

    #[test]
    fn recv_connect_response_rejects_a_non_zero_result() {
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &framed(&connect_response(1, &[])));
        assert!(is_protocol_err(&block_on(mcs.recv_connect_response())));
    }

    /// The Connect Response's two tag octets are checked before anything
    /// after them is read: two octets alone pass the tag and fail in the BER
    /// behind it, and a wrong tag is refused in the tag's own words
    /// (cargo-mutants, 2026-10-30: `< 2` read as `<= 2` and `||` as `&&`
    /// lived).
    #[test]
    fn recv_connect_response_checks_its_tag_before_its_body() {
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &framed(&[0x7F, MCS_CONNECT_RESPONSE]));
        match block_on(mcs.recv_connect_response()) {
            Err(RdpError::Protocol(m)) => {
                assert!(
                    m.starts_with("BER"),
                    "{m}: the tag passed, the body did not"
                );
            }
            Err(other) => panic!("{other:?}"),
            Ok(_) => panic!("accepted two octets"),
        }
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &framed(&[0x7E, MCS_CONNECT_RESPONSE, 0x00]));
        match block_on(mcs.recv_connect_response()) {
            Err(RdpError::Protocol(m)) => assert_eq!(m, "Expected MCS Connect Response"),
            Err(other) => panic!("{other:?}"),
            Ok(_) => panic!("accepted a wrong tag"),
        }
    }

    #[test]
    fn recv_connect_response_rejects_other_pdus() {
        for pdu in [vec![0x7F, 0x65, 0x00], vec![0x28], vec![0x7F], Vec::new()] {
            let (mut mcs, inbox, _) = client();
            feed(&inbox, &framed(&pdu));
            assert!(is_protocol_err(&block_on(mcs.recv_connect_response())));
        }
    }

    #[test]
    fn recv_connect_response_requires_the_domain_parameters_sequence() {
        let (mut mcs, inbox, _) = client();
        let mut inner = ber::encode_tag_len(0x0A, &[0]);
        inner.extend_from_slice(&ber::encode_integer(0));
        inner.extend_from_slice(&ber::encode_octet_string(&[]));
        let mut pdu = vec![0x7F, 0x66];
        pdu.extend_from_slice(&ber::encode_length(inner.len()));
        pdu.extend_from_slice(&inner);
        feed(&inbox, &framed(&pdu));
        assert!(is_protocol_err(&block_on(mcs.recv_connect_response())));
    }

    #[test]
    fn recv_connect_response_pends_until_the_whole_frame_arrived() {
        let (mut mcs, inbox, _) = client();
        let frame = framed(&typical_response());
        feed(&inbox, &frame[..frame.len() - 1]);
        let mut fut = Box::pin(mcs.recv_connect_response());
        assert!(poll_once(&mut fut).is_pending());
        drop(fut);
        feed(&inbox, &frame[frame.len() - 1..]);
        assert!(block_on(mcs.recv_connect_response()).is_ok());
    }

    // ── SEC-04: BER decoders reached through recv_connect_response

    #[test]
    fn mcs_connect_response_truncated_integer_is_error() {
        // audit trigger: INTEGER claims 4 octets, 2 present
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &framed(&[0x7F, 0x66, 0x05, 0x02, 0x04, 0x00, 0x01]));
        assert!(is_protocol_err(&block_on(mcs.recv_connect_response())));
    }

    #[test]
    fn mcs_connect_response_survives_truncation_at_every_offset() {
        let full = typical_response();
        for cut in 0..full.len() {
            let (mut mcs, inbox, _) = client();
            feed(&inbox, &framed(&full[..cut]));
            let _ = block_on(mcs.recv_connect_response());
        }
    }

    #[test]
    fn mcs_connect_response_never_panics_on_arbitrary_bytes() {
        let mut runner = proptest::test_runner::TestRunner::default();
        let strategy = prop::collection::vec(any::<u8>(), 0..48);
        runner
            .run(&strategy, |data| {
                let mut pdu = vec![0x7F, 0x66];
                pdu.extend_from_slice(&data);
                let (mut mcs, inbox, _) = client();
                feed(&inbox, &framed(&pdu));
                let _ = block_on(mcs.recv_connect_response());
                Ok(())
            })
            .unwrap();
    }

    // ── erect domain, attach user, channel join

    #[test]
    fn erect_domain_sends_the_fixed_request() {
        let (mut mcs, _, sent) = client();
        block_on(mcs.erect_domain()).unwrap();
        assert_eq!(sent_mcs(&sent, 0), vec![0x04, 0x01, 0x00, 0x01, 0x00]);
    }

    #[test]
    fn attach_user_sends_a_single_byte() {
        let (mut mcs, _, sent) = client();
        block_on(mcs.attach_user()).unwrap();
        assert_eq!(sent_mcs(&sent, 0), vec![0x28]);
    }

    #[test]
    fn recv_attach_user_confirm_sets_the_user_channel() {
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &framed(&[0x2E, 0x00, 0x00, 0x06]));
        block_on(mcs.recv_attach_user_confirm()).unwrap();
        assert_eq!(mcs.user_channel, 1007);
    }

    #[test]
    fn recv_attach_user_confirm_rejects_other_pdus() {
        for pdu in [vec![0x3E, 0x00, 0x00, 0x06], vec![0x28], Vec::new()] {
            let (mut mcs, inbox, _) = client();
            feed(&inbox, &framed(&pdu));
            assert!(is_protocol_err(&block_on(mcs.recv_attach_user_confirm())));
        }
    }

    /// The initiator is the two octets after the result: a confirm whose
    /// presence bit is set but which ends before them is refused as one
    /// without an initiator, and octets after the initiator are not read
    /// (cargo-mutants, 2026-10-30: `len < pos + 2` read as `len > pos + 2`
    /// and as `len < pos - 2` lived).
    #[test]
    fn recv_attach_user_confirm_needs_the_initiators_two_octets_and_no_more() {
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &framed(&[0x2E, 0x00]));
        match block_on(mcs.recv_attach_user_confirm()) {
            Err(RdpError::Protocol(m)) => {
                assert_eq!(m, "MCS Attach User Confirm without initiator");
            }
            other => panic!("{other:?}"),
        }
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &framed(&[0x2E, 0x00, 0x00, 0x05, 0xAA, 0xBB]));
        block_on(mcs.recv_attach_user_confirm()).unwrap();
        assert_eq!(mcs.user_channel, 1006);
    }

    /// UserId is 1001..65535 (T.125 7.1) and is carried minus 1001, so a raw
    /// value above 64534 cannot be a valid initiator.
    #[test]
    fn recv_attach_user_confirm_rejects_an_initiator_above_the_channel_range() {
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &framed(&[0x2E, 0x00, 0xFC, 0x18]));
        assert!(is_protocol_err(&block_on(mcs.recv_attach_user_confirm())));
        assert_eq!(mcs.user_channel, 0);
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &framed(&[0x2E, 0x00, 0xFC, 0x16]));
        block_on(mcs.recv_attach_user_confirm()).unwrap();
        assert_eq!(mcs.user_channel, 65535);
    }

    /// A confirm without the initiator (result != rt-successful) leaves the
    /// client without a user id to join channels with. Whether it has one is
    /// the choice octet's presence bit for the OPTIONAL field (X.691 18.2,
    /// T.125's AttachUserConfirm), not the bytes after the result: with the
    /// bit clear, two bytes there are not an initiator (audit 2026-10-22,
    /// `attach-user-confirm-initiator-presence-bit-unread`).
    #[test]
    fn recv_attach_user_confirm_without_initiator_is_error() {
        for pdu in [
            vec![0x2C, 0x01],
            vec![0x2E, 0x00, 0x00],
            vec![0x2E],
            vec![0x2C, 0x00, 0x00, 0x06],
        ] {
            let (mut mcs, inbox, _) = client();
            feed(&inbox, &framed(&pdu));
            assert!(is_protocol_err(&block_on(mcs.recv_attach_user_confirm())));
            assert_eq!(mcs.user_channel, 0);
        }
    }

    /// Fuzz-style: no confirm the server can send panics the client, and an
    /// accepted one always yields a usable user id.
    #[test]
    fn recv_attach_user_confirm_never_panics() {
        let mut runner = proptest::test_runner::TestRunner::default();
        let strategy = prop::collection::vec(any::<u8>(), 0..8);
        runner
            .run(&strategy, |mut pdu| {
                if let Some(b) = pdu.first_mut() {
                    *b = (MCS_ATTACH_USER_CONFIRM << 2) | (*b & 0x03);
                }
                let (mut mcs, inbox, _) = client();
                feed(&inbox, &framed(&pdu));
                if block_on(mcs.recv_attach_user_confirm()).is_ok() {
                    prop_assert!(mcs.user_channel >= 1001);
                }
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn channel_join_sends_user_id_and_channel() {
        let (mut mcs, _, sent) = client();
        mcs.user_channel = 1007;
        block_on(mcs.channel_join(1003)).unwrap();
        assert_eq!(sent_mcs(&sent, 0), vec![0x38, 0x00, 0x06, 0x03, 0xEB]);
    }

    #[test]
    fn recv_channel_join_confirm_accepts_the_confirm_and_rejects_others() {
        let (mut mcs, inbox, _) = client();
        feed(
            &inbox,
            &framed(&[0x3E, 0x00, 0x00, 0x06, 0x03, 0xEB, 0x03, 0xEB]),
        );
        block_on(mcs.recv_channel_join_confirm(1003)).unwrap();
        // CL-6: a bare type byte carries no result, so it is not a confirm
        for pdu in [vec![0x3C], vec![0x2E, 0x00, 0x00, 0x06], Vec::new()] {
            feed(&inbox, &framed(&pdu));
            assert!(is_protocol_err(&block_on(
                mcs.recv_channel_join_confirm(1003)
            )));
        }
    }

    /// T.125's ChannelJoinConfirm names the channel the request asked for
    /// (`requested`); a confirm of another channel is not this join's, and a
    /// confirm too short to name one confirms nothing (audit 2026-10-22,
    /// PROTO-008; CL-6, inventory 2026-10-17).
    #[test]
    fn recv_channel_join_confirm_is_for_the_channel_asked() {
        let (mut mcs, inbox, _) = client();
        feed(
            &inbox,
            &framed(&[0x3E, 0x00, 0x00, 0x06, 0x03, 0xEB, 0x03, 0xEB]),
        );
        let err = block_on(mcs.recv_channel_join_confirm(1004)).unwrap_err();
        assert!(matches!(err, RdpError::Protocol(_)), "{err}");
        assert!(err.to_string().contains("1003"), "{err}");
        assert!(err.to_string().contains("1004"), "{err}");
        feed(&inbox, &framed(&[0x3E, 0x00, 0x00, 0x06]));
        assert!(is_protocol_err(&block_on(
            mcs.recv_channel_join_confirm(1003)
        )));
    }

    /// CL-6 (inventory 2026-10-17): a refused join (here rt-no-such-channel,
    /// 14 in T.125's Result) ends the login rather than going on as joined.
    #[test]
    fn recv_channel_join_confirm_refuses_a_failed_join() {
        let (mut mcs, inbox, _) = client();
        feed(
            &inbox,
            &framed(&[0x3E, 0x0E, 0x00, 0x06, 0x03, 0xEB, 0x03, 0xEB]),
        );
        let err = block_on(mcs.recv_channel_join_confirm(1003)).unwrap_err();
        assert!(err.to_string().contains("result 14"), "{err}");
    }

    /// CL-5 (inventory 2026-10-17): a failed attach (here
    /// rt-unspecified-failure, 14) is refused, not taken for a user id.
    #[test]
    fn recv_attach_user_confirm_refuses_a_failed_attach() {
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &framed(&[0x2E, 0x0E, 0x00, 0x06]));
        let err = block_on(mcs.recv_attach_user_confirm()).unwrap_err();
        assert!(err.to_string().contains("result 14"), "{err}");
        assert_eq!(mcs.user_channel, 0);
    }

    /// CL-59: a Disconnect Provider Ultimatum during attach or join is the
    /// server hanging up, as it is in `recv_data`.
    #[test]
    fn a_disconnect_provider_ultimatum_during_attach_or_join_is_closed() {
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &framed(&[0x21, 0x80]));
        assert!(matches!(
            block_on(mcs.recv_attach_user_confirm()),
            Err(RdpError::Closed)
        ));
        feed(&inbox, &framed(&[0x21, 0x80]));
        assert!(matches!(
            block_on(mcs.recv_channel_join_confirm(1003)),
            Err(RdpError::Closed)
        ));
    }

    // ── send_data / recv_data

    /// A static channel message's chunks leave as few sends as hold them
    /// (CLAUDE.md, "A static channel message's chunks leave together"), with
    /// the bytes each chunk's own Send Data Request would have put on the
    /// wire, in order.
    #[test]
    fn send_data_chunks_sends_the_chunks_frames_together() {
        let chunks: Vec<Vec<u8>> = (0..82u8).map(|n| vec![n; 1608]).collect();
        let (mut together, _, sent_together) = client();
        together.user_channel = 1007;
        block_on(together.send_data_chunks(1006, &chunks)).unwrap();
        let (mut one_by_one, _, sent_one_by_one) = client();
        one_by_one.user_channel = 1007;
        for chunk in &chunks {
            block_on(one_by_one.send_data(1006, chunk)).unwrap();
        }
        let together = sent_together.borrow();
        assert_eq!(together.len(), 3, "82 chunks of 1,608 bytes");
        assert_eq!(together.concat(), sent_one_by_one.borrow().concat());
    }

    /// Every chunk is held to the PER determinant before the first goes
    /// (cargo-mutants, 2026-10-30: `>` read as `>=` and as `==` lived):
    /// exactly 16,383 bytes go, one more or twice that are refused, and a
    /// chunk past it anywhere in the list leaves nothing sent.
    #[test]
    fn send_data_chunks_refuses_a_chunk_past_the_per_determinant_before_sending_any() {
        let (mut mcs, _, sent) = client();
        mcs.user_channel = 1007;
        block_on(mcs.send_data_chunks(1003, &[vec![0; per::MAX_LENGTH]])).unwrap();
        assert_eq!(sent.borrow().len(), 1);
        for past in [per::MAX_LENGTH + 1, 2 * per::MAX_LENGTH] {
            let (mut mcs, _, sent) = client();
            mcs.user_channel = 1007;
            let chunks = [vec![1; 10], vec![0; past]];
            assert!(is_protocol_err(&block_on(
                mcs.send_data_chunks(1003, &chunks)
            )));
            assert!(sent.borrow().is_empty(), "{past}: nothing went");
        }
    }

    /// CL-7, CL-53: the length goes through `per::write_length`, so a Send
    /// Data Request past 16383 bytes is refused and nothing is sent.
    #[test]
    fn send_data_refuses_user_data_past_the_per_determinant() {
        let (mut mcs, _, sent) = client();
        mcs.user_channel = 1007;
        assert!(is_protocol_err(&block_on(
            mcs.send_data(1003, &vec![0; per::MAX_LENGTH + 1])
        )));
        assert!(sent.borrow().is_empty());
        block_on(mcs.send_data(1003, &vec![0; per::MAX_LENGTH])).unwrap();
        assert_eq!(&sent_mcs(&sent, 0)[6..8], &[0xBF, 0xFF]);
    }

    #[test]
    fn send_data_uses_one_byte_length_below_128_and_two_above() {
        let (mut mcs, _, sent) = client();
        mcs.user_channel = 1007;
        block_on(mcs.send_data(1003, &[0xAA; 127])).unwrap();
        block_on(mcs.send_data(1004, &[0xBB; 128])).unwrap();
        let short = sent_mcs(&sent, 0);
        assert_eq!(&short[..7], &[0x64, 0x00, 0x06, 0x03, 0xEB, 0x70, 0x7F]);
        assert_eq!(&short[7..], &[0xAA; 127]);
        let long = sent_mcs(&sent, 1);
        assert_eq!(
            &long[..8],
            &[0x64, 0x00, 0x06, 0x03, 0xEC, 0x70, 0x80, 0x80]
        );
        assert_eq!(&long[8..], &[0xBB; 128]);
    }

    #[test]
    fn recv_data_returns_channel_and_payload() {
        let (mut mcs, inbox, _) = client();
        feed(
            &inbox,
            &framed(&[0x68, 0x00, 0x06, 0x03, 0xEB, 0x70, 0x03, 1, 2, 3]),
        );
        assert_eq!(block_on(mcs.recv_data()).unwrap(), (1003, vec![1, 2, 3]));
        let mut pdu = vec![0x68, 0x00, 0x06, 0x03, 0xEC, 0x70, 0x80, 0x80];
        pdu.extend_from_slice(&[7; 128]);
        feed(&inbox, &framed(&pdu));
        assert_eq!(block_on(mcs.recv_data()).unwrap(), (1004, vec![7; 128]));
    }

    #[test]
    fn recv_data_passes_fast_path_through_on_channel_ffff() {
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &[0x00, 0x05, 0xAA, 0xBB, 0xCC]);
        assert_eq!(
            block_on(mcs.recv_data()).unwrap(),
            (0xFFFF, vec![0xAA, 0xBB, 0xCC])
        );
    }

    #[test]
    fn recv_data_maps_disconnect_provider_ultimatum_to_closed() {
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &framed(&[0x21, 0x80]));
        assert!(matches!(block_on(mcs.recv_data()), Err(RdpError::Closed)));
    }

    #[test]
    fn recv_data_rejects_other_types_short_and_malformed_pdus() {
        let (mut mcs, inbox, _) = client();
        feed(&inbox, &framed(&[0x3E, 0x00, 0x00, 0x06]));
        assert!(is_protocol_err(&block_on(mcs.recv_data())));
        feed(&inbox, &framed(&[0x68, 0x00, 0x06, 0x03, 0xEB, 0x70]));
        assert!(is_protocol_err(&block_on(mcs.recv_data())));
        // two-byte length announced, second byte missing
        feed(&inbox, &framed(&[0x68, 0x00, 0x06, 0x03, 0xEB, 0x70, 0x80]));
        assert!(is_protocol_err(&block_on(mcs.recv_data())));
        // empty X.224 payload
        feed(&inbox, &[0x03, 0x00, 0x00, 0x07, 0x02, 0xF0, 0x80]);
        assert!(is_protocol_err(&block_on(mcs.recv_data())));
    }

    /// The announced PER length is not checked against the frame: the whole
    /// remainder is the payload.
    #[test]
    fn recv_data_ignores_the_announced_length() {
        let (mut mcs, inbox, _) = client();
        feed(
            &inbox,
            &framed(&[0x68, 0x00, 0x06, 0x03, 0xEB, 0x70, 0x01, 1, 2, 3]),
        );
        assert_eq!(block_on(mcs.recv_data()).unwrap(), (1003, vec![1, 2, 3]));
    }

    proptest! {
        /// send_data as the server would parse it (T.125 SendDataRequest, PER).
        #[test]
        fn send_data_round_trips(
            user in 1001u16..=65535,
            channel in any::<u16>(),
            data in prop::collection::vec(any::<u8>(), 0..600),
        ) {
            let (mut mcs, _, sent) = client();
            mcs.user_channel = user;
            block_on(mcs.send_data(channel, &data)).unwrap();
            let pdu = sent_mcs(&sent, 0);
            prop_assert_eq!(pdu[0] >> 2, MCS_SEND_DATA_REQUEST);
            prop_assert_eq!(u16::from_be_bytes([pdu[1], pdu[2]]) + 1001, user);
            prop_assert_eq!(u16::from_be_bytes([pdu[3], pdu[4]]), channel);
            prop_assert_eq!(pdu[5], 0x70);
            let (len, start) = if pdu[6] & 0x80 != 0 {
                ((((pdu[6] & 0x7F) as usize) << 8) | pdu[7] as usize, 8)
            } else {
                (pdu[6] as usize, 7)
            };
            prop_assert_eq!(len, data.len());
            prop_assert_eq!(&pdu[start..], &data[..]);
        }

        /// recv_data on a SendDataIndication built the way the server does.
        #[test]
        fn recv_data_round_trips(
            channel in any::<u16>(),
            data in prop::collection::vec(any::<u8>(), 0..600),
        ) {
            let mut pdu = vec![MCS_SEND_DATA_INDICATION << 2, 0x00, 0x01];
            pdu.extend_from_slice(&channel.to_be_bytes());
            pdu.push(0x70);
            if data.len() < 128 {
                pdu.push(data.len() as u8);
            } else {
                pdu.extend_from_slice(&(data.len() as u16 | 0x8000).to_be_bytes());
            }
            pdu.extend_from_slice(&data);
            let (mut mcs, inbox, _) = client();
            feed(&inbox, &framed(&pdu));
            prop_assert_eq!(block_on(mcs.recv_data()).unwrap(), (channel, data));
        }

        /// Fuzz-style: recv_data never panics on an arbitrary MCS PDU.
        #[test]
        fn recv_data_never_panics(pdu in prop::collection::vec(any::<u8>(), 0..24)) {
            let (mut mcs, inbox, _) = client();
            feed(&inbox, &framed(&pdu));
            let _ = block_on(mcs.recv_data());
        }

        /// What recv_data routes is what the trace dumps redact by: the one
        /// reading of the X.224 Data header and of a Send Data Indication's
        /// header, which the dumps reach through `sec::tpdu_send_data`,
        /// finds the channel and where the user data starts for both, over
        /// any three bytes of X.224 header and arbitrary bytes behind the
        /// type byte.
        #[test]
        fn recv_data_reads_the_header_the_dumps_redact_by(
            x224_header in prop_oneof![Just([0x02u8, 0xF0, 0x80]), any::<[u8; 3]>()],
            rest in prop::collection::vec(any::<u8>(), 0..300),
        ) {
            let mut tpdu = x224_header.to_vec();
            tpdu.push(MCS_SEND_DATA_INDICATION << 2);
            tpdu.extend_from_slice(&rest);
            let mut frame = vec![0x03, 0x00];
            frame.extend_from_slice(&(tpdu.len() as u16 + 4).to_be_bytes());
            frame.extend_from_slice(&tpdu);
            let (mut mcs, inbox, _) = client();
            feed(&inbox, &frame);
            let got = block_on(mcs.recv_data());
            match crate::protocol::sec::tpdu_send_data(&tpdu) {
                Some(found) => prop_assert_eq!(
                    got.unwrap(),
                    (found.channel, tpdu[found.user_data_at..].to_vec())
                ),
                None => prop_assert!(is_protocol_err(&got)),
            }
        }

        /// Connect response round trip through the server-side builders.
        #[test]
        fn connect_response_round_trips(
            // 65535 is the fast-path sentinel, refused above.
            io_channel in 0u16..0xFFFF,
            channels in prop::collection::vec(any::<u16>(), 0..6),
            method in prop::sample::select(vec![0u32, 1, 2]),
            random in prop::collection::vec(any::<u8>(), 0..32),
            cert in prop::collection::vec(any::<u8>(), 0..32),
        ) {
            let mut blocks = sc_net(io_channel, &channels);
            blocks.extend_from_slice(&sc_security(method, &random, &cert));
            let (mut mcs, inbox, _) = client();
            feed(&inbox, &framed(&connect_response(0, &gcc_response(&blocks))));
            let sd = block_on(mcs.recv_connect_response()).unwrap();
            prop_assert_eq!(sd.io_channel, io_channel);
            prop_assert_eq!(&sd.channels, &channels);
            prop_assert_eq!(mcs.io_channel(), io_channel);

        }
    }

    /// The three DomainParameters sets a Connect Initial carries, pinned byte
    /// for byte (T.125 section 7 part 7). Nothing about them is negotiable in
    /// practice, so a change here is a change to what every server sees.
    #[test]
    fn the_domain_parameter_sets_are_what_they_have_always_been() {
        assert_eq!(
            encode_domain_params(DomainParameters::TARGET),
            [
                0x30, 0x1A, 0x02, 0x01, 0x22, 0x02, 0x01, 0x02, 0x02, 0x01, 0x00, 0x02, 0x01, 0x01,
                0x02, 0x01, 0x00, 0x02, 0x01, 0x01, 0x02, 0x03, 0x00, 0xFF, 0xFF, 0x02, 0x01, 0x02,
            ]
        );
        assert_eq!(
            encode_domain_params(DomainParameters::MIN),
            [
                0x30, 0x19, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01,
                0x02, 0x01, 0x00, 0x02, 0x01, 0x01, 0x02, 0x02, 0x04, 0x20, 0x02, 0x01, 0x02,
            ]
        );
        assert_eq!(
            encode_domain_params(DomainParameters::MAX),
            [
                0x30, 0x1E, 0x02, 0x03, 0x00, 0xFF, 0xFF, 0x02, 0x03, 0x00, 0xFC, 0x17, 0x02, 0x01,
                0x00, 0x02, 0x01, 0x01, 0x02, 0x01, 0x00, 0x02, 0x01, 0x01, 0x02, 0x03, 0x00, 0xFF,
                0xFF, 0x02, 0x01, 0x02,
            ]
        );
    }
}
