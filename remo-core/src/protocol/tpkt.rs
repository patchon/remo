//! TPKT framing (RFC 1006) and the fast-path framing that shares its first
//! byte.
//!
//! Every slow-path RDP PDU travels inside a four-byte TPKT header; fast-path
//! updates (MS-RDPBCGR 2.2.9.1.2) use a shorter, differently shaped header on
//! the same stream. The two are told apart by the low two bits of the first
//! byte, which is why one reader handles both and reports which it found.

use crate::error::RdpError;
use crate::protocol::lic;
use crate::protocol::pdu::{
    ShareControlHeader, ShareDataHeader, PDUTYPE2_INPUT, PDUTYPE_DATAPDU, PDUTYPE_SERVER_REDIR_PKT,
};
use crate::protocol::sec::{
    tpdu_carries_client_info, tpdu_send_data, OutFrame, DEFAULT_IO_CHANNEL,
};
use crate::protocol::Transport;

/// The most bytes one [`Transport::send`] carries: a TPKT frame's maximum,
/// RFC 1006's 16-bit length, which the browser's relay bound
/// (`remo_tls::MAX_RELAY_MESSAGE`) holds as one websocket message with
/// its TLS framing. [`Tpkt::send_all`] gathers frames up to it.
pub const MAX_SEND_LEN: usize = u16::MAX as usize;

/// The TPKT header (RFC 1006 2.3) of a frame carrying `data_len` bytes: the
/// one writer of that header, for a frame sent alone or with others.
///
/// # Errors
///
/// [`RdpError::Protocol`] for a frame its 16-bit length cannot describe.
fn tpkt_header(data_len: usize) -> Result<[u8; TPKT_HEADER_LEN], RdpError> {
    let total = data_len + TPKT_HEADER_LEN;
    // RFC 1006 2.3: the TPKT length field is 16 bits and counts the
    // header, so a frame that does not fit cannot be described at all;
    // casting made the header announce its low 16 bits and left the
    // server reading the rest as the next TPKT.
    let len = u16::try_from(total).map_err(|_| {
        RdpError::Protocol(format!(
            "TPKT frame of {total} bytes is past the length field"
        ))
    })?;
    let [hi, lo] = len.to_be_bytes();
    Ok([0x03, 0x00, hi, lo])
}

/// The framing layer: reads and writes whole PDUs over a [`Transport`].
///
/// Holds the partially received bytes of the PDU currently being read, so a
/// caller that drops a `recv` future does not lose them — the contract
/// [`RdpSession::recv_event`](crate::client::RdpSession::recv_event) depends
/// on.
pub struct Tpkt<T: Transport> {
    transport: T,
    recv_buf: Vec<u8>,
    /// The one channel whose user data the trace dumps may show, this
    /// layer's and [`X224`](crate::protocol::x224::X224)'s: the I/O channel,
    /// as the Connect Response named it once `McsClient` has read one.
    io_channel: u16,
}

impl<T: Transport> Tpkt<T> {
    /// Wrap a transport. Takes ownership; [`into_transport`](Self::into_transport)
    /// gets it back.
    pub fn new(transport: T) -> Self {
        Tpkt {
            transport,
            recv_buf: Vec::new(),
            io_channel: DEFAULT_IO_CHANNEL,
        }
    }

    /// Frame `data` with a TPKT header (RFC 1006) and hand it to the
    /// transport.
    ///
    /// The buffer is sized up front and wipes itself on drop when `data`
    /// carries the Client Info PDU, whose password this copy would otherwise
    /// leave on the free list (SEC-18); see `sec::OutFrame`.
    pub async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
        let client_info = tpdu_carries_client_info(data);
        let header = tpkt_header(data.len())?;
        let mut buf = OutFrame::new(data.len() + TPKT_HEADER_LEN, client_info);
        buf.extend_from_slice(&header);
        buf.extend_from_slice(data);
        self.trace_send(&buf, client_info);
        self.transport.send(&buf).await
    }

    /// Frame each of `tpdus` as [`send`](Self::send) does, tracing each
    /// frame on its own, and hand the frames to the transport together:
    /// whole, in order, gathered into as few sends as hold them at
    /// [`MAX_SEND_LEN`] bytes each (CLAUDE.md, "A static channel message's
    /// chunks leave together"). In the browser a send is a websocket
    /// message, so a 128 KiB file range answer, 82 frames, is 3 messages.
    ///
    /// The frames are taken one at a time into one buffer of at most
    /// [`MAX_SEND_LEN`], whatever the message's size, and that buffer wipes
    /// itself at the end if a frame in it carried the Client Info as
    /// `sec::tpdu_carries_client_info` answers it (SEC-18).
    ///
    /// # Errors
    ///
    /// The first error a frame comes with, or that framing or the transport
    /// returns; the frames before it are on their way.
    pub async fn send_all<P: AsRef<[u8]>>(
        &mut self,
        tpdus: impl IntoIterator<Item = Result<P, RdpError>>,
    ) -> Result<(), RdpError> {
        let tpdus = tpdus.into_iter();
        let many = tpdus.size_hint().0 > 1;
        let mut batch: Option<OutFrame> = None;
        for tpdu in tpdus {
            let tpdu = tpdu?;
            let tpdu = tpdu.as_ref();
            let header = tpkt_header(tpdu.len())?;
            let frame = tpdu.len() + TPKT_HEADER_LEN;
            let client_info = tpdu_carries_client_info(tpdu);
            if let Some(gathered) = batch.as_mut() {
                if gathered.len() + frame > MAX_SEND_LEN || frame > gathered.room() {
                    self.flush(gathered).await?;
                }
            }
            // One allocation for the whole call: the maximum when more than
            // one frame is coming, else the one frame. A frame too big for
            // what is there gets a buffer of its own, never a reallocation.
            let gathered = match batch.as_mut() {
                Some(gathered) if frame <= gathered.room() => gathered,
                _ => batch.insert(OutFrame::new(
                    if many { MAX_SEND_LEN } else { frame },
                    false,
                )),
            };
            if client_info {
                gathered.wipe_on_drop();
            }
            let at = gathered.len();
            gathered.extend_from_slice(&header);
            gathered.extend_from_slice(tpdu);
            self.trace_send(&gathered[at..], client_info);
        }
        if let Some(gathered) = batch.as_mut() {
            self.flush(gathered).await?;
        }
        Ok(())
    }

    /// Send the frames gathered so far, if any, and empty the buffer for
    /// the next.
    async fn flush(&mut self, gathered: &mut OutFrame) -> Result<(), RdpError> {
        if gathered.is_empty() {
            return Ok(());
        }
        self.transport.send(gathered).await?;
        gathered.clear();
        Ok(())
    }

    /// The trace dump of one frame this layer sends, redacted as
    /// [`traced_bytes`] redacts.
    fn trace_send(&self, frame: &[u8], client_info: bool) {
        if log::log_enabled!(log::Level::Trace) {
            log::trace!(
                "[TPKT] send total={} {}",
                frame.len(),
                traced_bytes(frame, TPKT_HEADER_LEN, client_info, self.io_channel)
            );
        }
    }

    /// Hand a fast-path PDU to the transport **without** a TPKT header.
    ///
    /// Fast-path input (MS-RDPBCGR 2.2.8.1.2) replaces this layer rather than
    /// riding on it: the PDU carries its own length, and its first byte is
    /// where TPKT's version byte would be. That byte's low two bits are the
    /// `action` field, which is 0 for fast-path and 3 for the `0x03` a TPKT
    /// frame starts with, and that is the whole of how the server tells the
    /// two apart on one stream.
    ///
    /// # Errors
    ///
    /// The transport's, and [`RdpError::Protocol`] for a first byte that
    /// would read as a TPKT version -- a caller that framed the PDU wrong.
    /// Sending one would desynchronise the stream for the rest of the
    /// session, which is not a failure a later read could describe.
    pub async fn send_fastpath(&mut self, pdu: &[u8]) -> Result<(), RdpError> {
        match pdu.first() {
            None => return Err(RdpError::Protocol("empty fast-path PDU".into())),
            Some(first) if first & 0x03 != 0 => {
                return Err(RdpError::Protocol(format!(
                    "fast-path PDU starts {first:#04x}, whose action bits are not fast-path"
                )));
            }
            Some(_) => {}
        }
        log::trace!("[TPKT] send fast-path total={}", pdu.len());
        self.transport.send(pdu).await
    }

    /// Read one whole PDU, waiting for as much of the stream as it takes.
    ///
    /// The bool says which framing it arrived in: `true` for a fast-path
    /// update, `false` for a slow-path TPKT. Either way the header is stripped
    /// and only the payload is returned.
    ///
    /// Partially read bytes stay in this `Tpkt` across calls, so dropping the
    /// future loses nothing and the next call resumes mid-PDU.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] if the length field is smaller than the header
    /// it counts — the receive buffer is cleared in that case, since the
    /// stream can no longer be resynchronised —
    /// [`RdpError::Closed`] if the peer hangs up, or
    /// [`RdpError::Io`] for a failed read.
    pub async fn recv(&mut self) -> Result<(bool, Vec<u8>), RdpError> {
        loop {
            if let Some(pdu) = self.recv_one().await? {
                return Ok(pdu);
            }
        }
    }

    /// One PDU of [`recv`](Self::recv), or `None` for a fast-path PDU it
    /// dropped.
    async fn recv_one(&mut self) -> Result<Option<(bool, Vec<u8>)>, RdpError> {
        self.ensure_recv_buf(1).await?;
        let b0 = self.recv_buf[0];

        if (b0 & 0x03) == 0x03 {
            // Standard TPKT
            self.ensure_recv_buf(4).await?;
            let len = ((self.recv_buf[2] as usize) << 8) | (self.recv_buf[3] as usize);
            if len < 4 {
                self.recv_buf.clear();
                return Err(RdpError::Protocol("TPKT length too short".into()));
            }
            self.ensure_recv_buf(len).await?;

            if log::log_enabled!(log::Level::Trace) {
                let full = &self.recv_buf[..len];
                log::trace!(
                    "[TPKT] recv total={} {}",
                    full.len(),
                    traced_bytes(full, TPKT_HEADER_LEN, false, self.io_channel)
                );
            }

            Ok(Some((false, self.take_pdu(len, TPKT_HEADER_LEN))))
        } else {
            // FastPath
            self.ensure_recv_buf(2).await?;
            let b1 = self.recv_buf[1];
            let (length, extra) = if b1 & 0x80 != 0 {
                self.ensure_recv_buf(3).await?;
                let b2 = self.recv_buf[2];
                let len = (((b1 & 0x7F) as usize) << 8) | (b2 as usize);
                (len, 3usize)
            } else {
                (b1 as usize, 2usize)
            };
            if length < extra {
                self.recv_buf.clear();
                return Err(RdpError::Protocol("FastPath length too short".into()));
            }
            self.ensure_recv_buf(length).await?;
            // fpOutputHeader's flags (MS-RDPBCGR 2.2.9.1.2): SECURE_CHECKSUM
            // or ENCRYPTED puts a dataSignature and encrypted updates after
            // the length, which only Standard RDP Security has and a TLS
            // session never negotiates. Parsed as updates, the signature
            // would be read as an update header.
            let flags = b0 >> 6;
            if flags != 0 {
                log::warn!(
                    "[TPKT] fast-path PDU of {length} bytes with RDP security flags {flags:#x}, dropped"
                );
                self.recv_buf.drain(..length);
                return Ok(None);
            }
            log::trace!("[TPKT] recv FastPath total={}", length);

            Ok(Some((true, self.take_pdu(length, extra))))
        }
    }

    /// The first `len` bytes of the buffer less their `header`, as the PDU's
    /// own `Vec`. The buffer holds exactly one PDU almost always (the
    /// transport hands over what `ensure_recv_buf` asked for and no more),
    /// and then the buffer itself leaves as the PDU and the header is moved
    /// off its front in place: one `memmove`, where a copy out of the buffer
    /// and the next chunk's copy into it were, and no allocation. Bytes past
    /// `len`, which a transport that over-delivers can leave, stay for the
    /// next PDU.
    fn take_pdu(&mut self, len: usize, header: usize) -> Vec<u8> {
        let mut pdu = if self.recv_buf.len() == len {
            std::mem::take(&mut self.recv_buf)
        } else {
            let rest = self.recv_buf.split_off(len);
            std::mem::replace(&mut self.recv_buf, rest)
        };
        pdu.drain(..header);
        pdu
    }

    async fn ensure_recv_buf(&mut self, n: usize) -> Result<(), RdpError> {
        while self.recv_buf.len() < n {
            let need = n - self.recv_buf.len();
            let chunk = self.transport.recv_exact(need).await?;
            // The transport's own `Vec` becomes the buffer when there is
            // nothing to put in front of it, the common case, so the bytes
            // of a PDU are copied once on the way in, by the transport.
            if self.recv_buf.is_empty() {
                self.recv_buf = chunk;
            } else {
                self.recv_buf.extend_from_slice(&chunk);
            }
        }
        Ok(())
    }

    /// Tell the trace dumps which channel is the I/O channel, the one whose
    /// user data they may show. `McsClient` hands it down from the Connect
    /// Response.
    pub(crate) fn set_io_channel(&mut self, channel: u16) {
        self.io_channel = channel;
    }

    /// The I/O channel the trace dumps compare with.
    pub(crate) fn io_channel(&self) -> u16 {
        self.io_channel
    }

    /// Give the transport back, discarding anything still buffered. Used when
    /// a layer above hands the connection on.
    pub fn into_transport(self) -> T {
        self.transport
    }

    /// Borrow the transport, for the one operation that bypasses framing:
    /// [`Transport::start_tls`], which upgrades the stream between PDUs.
    pub(crate) fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }
}

/// The TPKT header's length (RFC 1006 6): version, reserved, length (2).
const TPKT_HEADER_LEN: usize = 4;

/// What a trace line may show of `frame`, whose X.224 TPDU starts at
/// `tpdu_at`: its first 64 bytes in hex, unless they carry what the user
/// typed or copied.
///
/// - An MCS Send Data PDU on any channel but `io_channel` shows its headers,
///   its channel id and its user data's length, and no byte of the user data
///   (CLAUDE.md, "Working rules"): a static virtual channel's data is
///   cliprdr's text as much as rdpsnd's audio, and a cliprdr chunk has about
///   30 bytes of headers in front of the text, well inside 64.
/// - One on `io_channel` whose Share Control Header says Server Redirection
///   (MS-RDPBCGR 2.2.13.2.1) shows its headers through that one and the
///   body's length: the body carries the routing token and the one-time
///   user name and password of grd's handover, which nothing logs but by
///   length (CLAUDE.md, "Logging conventions").
/// - One on `io_channel` carrying a slow-path Input PDU (2.2.8.1.1.3, a
///   Data PDU of pduType2 PDUTYPE2_INPUT) shows its headers through the
///   Share Data Header and its events' length: the events are the keys and
///   characters the person types, a password into the remote greeter among
///   them, which a server without fast-path input gets this way (R1-59).
/// - A licensing message there shows its type and its length, but for an
///   error message, which shows whole.
/// - Otherwise a frame the Client Info check flagged shows nothing but that
///   (SEC-05); the password rides in it.
/// - An X.224 Connection Request shows its fixed header and its RDP_NEG_REQ,
///   and its cookie or routing token only by length: the cookie names the
///   user it is sent with, which after a redirect is half of a one-time
///   credential.
/// - Every other frame is the hex it always was.
///
/// Shared by `Tpkt` (`tpdu_at` 4) and `X224` (`tpdu_at` 0), so both layers'
/// dumps redact by one rule.
pub(crate) fn traced_bytes(
    frame: &[u8],
    tpdu_at: usize,
    client_info: bool,
    io_channel: u16,
) -> String {
    let send_data = frame.get(tpdu_at..).and_then(tpdu_send_data);
    if let Some(found) = send_data.filter(|found| found.channel != io_channel) {
        // The offset came from these bytes, so the headers are there; an
        // empty slice, should they not be, keeps the user data out anyway.
        let headers = frame
            .get(..tpdu_at + found.user_data_at)
            .unwrap_or_default();
        format!(
            "hex={} channel={} user data {} bytes, redacted",
            hex_dump(headers),
            found.channel,
            found.user_len
        )
    } else if let Some((found, shown, what)) = send_data.and_then(|found| {
        let user_data_at = tpdu_at + found.user_data_at;
        let (headers, what) = io_channel_redaction(frame.get(user_data_at..)?)?;
        Some((found, user_data_at + headers, what))
    }) {
        format!(
            "hex={} channel={} {what} {} bytes, redacted",
            hex_dump(frame.get(..shown).unwrap_or_default()),
            found.channel,
            found
                .user_len
                .saturating_sub(shown - tpdu_at - found.user_data_at)
        )
    } else if client_info {
        "Client Info, hex redacted".to_string()
    } else if let Some((at, len)) = frame
        .get(tpdu_at..)
        .and_then(crate::protocol::x224::connection_request_variable)
    {
        let head = frame.get(..tpdu_at + at).unwrap_or_default();
        let tail = frame.get(tpdu_at + at + len..).unwrap_or_default();
        format!(
            "hex={} cookie or token {len} bytes, redacted, then hex={}",
            hex_dump(head),
            hex_dump(tail)
        )
    } else {
        format!("hex={}", hex_dump(frame))
    }
}

/// How much of `user`, the user data of a Send Data PDU on the I/O channel,
/// a dump shows and what it calls the rest it leaves out: the Share
/// Control Header (MS-RDPBCGR 2.2.8.1.1.1.1) of a Server Redirection, and
/// both share headers (2.2.8.1.1.1.2) of a slow-path Input PDU, each read
/// by its one parser; and the security header and the preamble of a licensing
/// message, which names the user and is this device's identity to a licence
/// server. `None` for every other PDU, which dumps whole.
fn io_channel_redaction(user: &[u8]) -> Option<(usize, &'static str)> {
    if let Some(shown) = lic::shown_of(user) {
        return Some((shown, "licensing message"));
    }
    let mut pos = 0;
    let header = ShareControlHeader::parse(user, &mut pos).ok()?;
    match header.pdu_type {
        PDUTYPE_SERVER_REDIR_PKT => Some((pos, "server redirection")),
        PDUTYPE_DATAPDU => {
            let data = ShareDataHeader::parse(user, &mut pos).ok()?;
            (data.pdu_type2 == PDUTYPE2_INPUT).then_some((pos, "input events"))
        }
        _ => None,
    }
}

/// `data`'s first 64 bytes as spaced hex, and its length when there are
/// more. Only [`traced_bytes`] prints frames with it, and it decides what
/// may be printed.
fn hex_dump(data: &[u8]) -> String {
    let limit = data.len().min(64);
    let hex: Vec<String> = data[..limit].iter().map(|b| format!("{:02x}", b)).collect();
    if data.len() > limit {
        format!("{}...({}bytes)", hex.join(" "), data.len())
    } else {
        hex.join(" ")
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

    /// Scripted transport: `inbox` is what the server sent, `sent` records
    /// every client frame. `recv_exact` hands out at most `chunk` bytes per
    /// call so the reassembly loop in `ensure_recv_buf` is exercised, and
    /// fails with `Closed` once the inbox is empty.
    struct Scripted {
        inbox: VecDeque<u8>,
        sent: Vec<Vec<u8>>,
        chunk: usize,
    }

    impl Scripted {
        fn new(inbox: &[u8]) -> Self {
            Scripted {
                inbox: inbox.iter().copied().collect(),
                sent: Vec::new(),
                chunk: usize::MAX,
            }
        }
    }

    #[async_trait(?Send)]
    impl Transport for Scripted {
        async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
            self.sent.push(data.to_vec());
            Ok(())
        }

        async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
            if self.inbox.is_empty() {
                return Err(RdpError::Closed);
            }
            let take = n.min(self.chunk).min(self.inbox.len());
            Ok(self.inbox.drain(..take).collect())
        }

        async fn close(&mut self) {}

        async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
            Ok(vec![0x30, 0x00])
        }
    }

    fn block_on<F: Future>(fut: F) -> F::Output {
        let mut fut = Box::pin(fut);
        match fut.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(v) => v,
            Poll::Pending => panic!("scripted transport never pends"),
        }
    }

    fn tpkt_frame(payload: &[u8]) -> Vec<u8> {
        let len = (payload.len() + 4) as u16;
        let mut frame = vec![0x03, 0x00, (len >> 8) as u8, len as u8];
        frame.extend_from_slice(payload);
        frame
    }

    fn fastpath_frame(payload: &[u8]) -> Vec<u8> {
        let mut frame = vec![0x00];
        let total = payload.len();
        if total + 2 < 0x80 {
            frame.push((total + 2) as u8);
        } else {
            let len = (total + 3) as u16;
            frame.push(0x80 | (len >> 8) as u8);
            frame.push(len as u8);
        }
        frame.extend_from_slice(payload);
        frame
    }

    #[test]
    fn send_prepends_the_tpkt_header() {
        let mut tpkt = Tpkt::new(Scripted::new(&[]));
        block_on(tpkt.send(&[0xAA, 0xBB, 0xCC])).unwrap();
        block_on(tpkt.send(&[])).unwrap();
        let sent = &tpkt.into_transport().sent;
        assert_eq!(sent[0], [0x03, 0x00, 0x00, 0x07, 0xAA, 0xBB, 0xCC]);
        assert_eq!(sent[1], [0x03, 0x00, 0x00, 0x04]);
    }

    #[test]
    fn send_length_is_big_endian_and_counts_the_header() {
        let mut tpkt = Tpkt::new(Scripted::new(&[]));
        block_on(tpkt.send(&[0u8; 300])).unwrap();
        let sent = &tpkt.into_transport().sent;
        assert_eq!(&sent[0][..4], &[0x03, 0x00, 0x01, 0x30]);
        assert_eq!(sent[0].len(), 304);
    }

    #[test]
    fn recv_returns_the_payload_of_a_tpkt_frame() {
        let mut inbox = tpkt_frame(&[1, 2, 3]);
        inbox.extend_from_slice(&tpkt_frame(&[9]));
        let mut tpkt = Tpkt::new(Scripted::new(&inbox));
        assert_eq!(block_on(tpkt.recv()).unwrap(), (false, vec![1, 2, 3]));
        assert_eq!(block_on(tpkt.recv()).unwrap(), (false, vec![9]));
        assert!(matches!(block_on(tpkt.recv()), Err(RdpError::Closed)));
    }

    #[test]
    fn recv_reassembles_a_frame_delivered_one_byte_at_a_time() {
        let mut transport = Scripted::new(&tpkt_frame(&[7, 8, 9, 10]));
        transport.chunk = 1;
        let mut tpkt = Tpkt::new(transport);
        assert_eq!(block_on(tpkt.recv()).unwrap(), (false, vec![7, 8, 9, 10]));
        assert!(tpkt.transport_mut().inbox.is_empty());
    }

    #[test]
    fn a_tpkt_length_below_four_is_an_error_and_drops_the_buffer() {
        let mut inbox = vec![0x03, 0x00, 0x00, 0x03];
        inbox.extend_from_slice(&tpkt_frame(&[1]));
        let mut tpkt = Tpkt::new(Scripted::new(&inbox));
        assert!(matches!(
            block_on(tpkt.recv()),
            Err(RdpError::Protocol(m)) if m == "TPKT length too short"
        ));
        assert!(tpkt.recv_buf.is_empty());
        // the following frame is still readable
        assert_eq!(block_on(tpkt.recv()).unwrap(), (false, vec![1]));
    }

    /// CL-25 (inventory 2026-10-17): with FASTPATH_OUTPUT_SECURE_CHECKSUM or
    /// FASTPATH_OUTPUT_ENCRYPTED in fpOutputHeader's flags (MS-RDPBCGR
    /// 2.2.9.1.2) a dataSignature and encrypted updates follow, which a TLS
    /// session never negotiates; such a PDU is dropped whole, where its
    /// signature used to be parsed as updates. The test above pinned that.
    #[test]
    fn a_fastpath_pdu_with_rdp_security_flags_is_dropped() {
        for b0 in [0x40u8, 0x80, 0xC0] {
            let mut inbox = fastpath_frame(&[0x55; 9]);
            inbox[0] = b0;
            inbox.extend(fastpath_frame(&[0x66]));
            let mut tpkt = Tpkt::new(Scripted::new(&inbox));
            assert_eq!(
                block_on(tpkt.recv()).unwrap(),
                (true, vec![0x66]),
                "b0={b0:#x}"
            );
        }
    }

    #[test]
    fn the_version_test_is_the_low_two_bits_of_the_first_byte() {
        // Any first byte with both low bits set is treated as TPKT (0x03), the
        // rest as a FastPath header (MS-RDPBCGR 2.2.9.1.2: action 0 = FASTPATH).
        for b0 in [0x03u8, 0x07, 0x83, 0xFF] {
            let mut frame = tpkt_frame(&[0x55]);
            frame[0] = b0;
            let mut tpkt = Tpkt::new(Scripted::new(&frame));
            assert_eq!(
                block_on(tpkt.recv()).unwrap(),
                (false, vec![0x55]),
                "b0={b0:#x}"
            );
        }
        for b0 in [0x00u8, 0x01, 0x02, 0x3C] {
            let mut frame = fastpath_frame(&[0x55]);
            frame[0] = b0;
            let mut tpkt = Tpkt::new(Scripted::new(&frame));
            assert_eq!(
                block_on(tpkt.recv()).unwrap(),
                (true, vec![0x55]),
                "b0={b0:#x}"
            );
        }
    }

    #[test]
    fn recv_returns_a_short_form_fastpath_payload() {
        let mut inbox = fastpath_frame(&[0xAA, 0xBB]);
        inbox.extend_from_slice(&fastpath_frame(&[]));
        let mut tpkt = Tpkt::new(Scripted::new(&inbox));
        assert_eq!(block_on(tpkt.recv()).unwrap(), (true, vec![0xAA, 0xBB]));
        assert_eq!(block_on(tpkt.recv()).unwrap(), (true, vec![]));
    }

    #[test]
    fn recv_returns_a_long_form_fastpath_payload() {
        let payload: Vec<u8> = (0..200u8).collect();
        let frame = fastpath_frame(&payload);
        assert_eq!(&frame[..3], &[0x00, 0x80, 203]);
        let mut tpkt = Tpkt::new(Scripted::new(&frame));
        assert_eq!(block_on(tpkt.recv()).unwrap(), (true, payload));
    }

    #[test]
    fn a_fastpath_length_below_the_header_size_is_an_error() {
        for frame in [vec![0x00, 0x01], vec![0x00, 0x00], vec![0x00, 0x80, 0x02]] {
            let mut tpkt = Tpkt::new(Scripted::new(&frame));
            assert!(matches!(
                block_on(tpkt.recv()),
                Err(RdpError::Protocol(m)) if m == "FastPath length too short"
            ));
            assert!(tpkt.recv_buf.is_empty());
        }
    }

    #[test]
    fn a_frame_cut_short_by_the_peer_is_closed() {
        let frame = tpkt_frame(&[1, 2, 3, 4]);
        let mut tpkt = Tpkt::new(Scripted::new(&frame[..6]));
        assert!(matches!(block_on(tpkt.recv()), Err(RdpError::Closed)));
        // the partial frame stays buffered for a transport that resumes
        assert_eq!(tpkt.recv_buf, frame[..6]);
    }

    #[test]
    fn into_transport_and_transport_mut_expose_the_inner_transport() {
        let mut tpkt = Tpkt::new(Scripted::new(&[1]));
        assert_eq!(
            block_on(tpkt.transport_mut().start_tls()).unwrap(),
            [0x30, 0x00]
        );
        tpkt.transport_mut().chunk = 3;
        let transport = tpkt.into_transport();
        assert_eq!(transport.chunk, 3);
        assert_eq!(transport.inbox, [1]);
    }

    #[test]
    fn hex_dump_shows_at_most_64_bytes() {
        assert_eq!(hex_dump(&[]), "");
        assert_eq!(hex_dump(&[0x03, 0x00, 0xFF]), "03 00 ff");
        let data: Vec<u8> = (0..65u8).collect();
        let dump = hex_dump(&data);
        assert!(dump.ends_with(" 3f...(65bytes)"), "{dump}");
        assert_eq!(dump.split(' ').count(), 64);
        let data: Vec<u8> = (0..64u8).collect();
        assert!(!hex_dump(&data).contains("..."));
    }

    #[test]
    fn send_and_recv_are_traced_with_a_hex_dump() {
        crate::test_log::install();
        let mut inbox = tpkt_frame(&[0xAB]);
        inbox.extend_from_slice(&fastpath_frame(&[0xCD]));
        let mut tpkt = Tpkt::new(Scripted::new(&inbox));
        block_on(tpkt.send(&[0x12, 0x34])).unwrap();
        block_on(tpkt.recv()).unwrap();
        block_on(tpkt.recv()).unwrap();
        let lines: Vec<String> = crate::test_log::records()
            .into_iter()
            .map(|(level, msg)| {
                assert_eq!(level, log::Level::Trace);
                msg
            })
            .collect();
        assert_eq!(
            lines,
            [
                "[TPKT] send total=6 hex=03 00 00 06 12 34",
                "[TPKT] recv total=5 hex=03 00 00 05 ab",
                "[TPKT] recv FastPath total=3",
            ]
        );
    }

    /// The X.224 Data header and an MCS Send Data Request (`kind` 25) or
    /// Indication (26), initiator 1007, on `channel`, carrying `user`: what
    /// `Tpkt::send` is handed, and what `Tpkt::recv` reads behind TPKT.
    fn send_data_tpdu(kind: u8, channel: u16, user: &[u8]) -> Vec<u8> {
        let mut tpdu = vec![0x02, 0xF0, 0x80, kind << 2, 0x00, 0x06];
        tpdu.extend_from_slice(&channel.to_be_bytes());
        tpdu.push(0x70);
        if user.len() < 128 {
            tpdu.push(user.len() as u8);
        } else {
            tpdu.extend_from_slice(&(user.len() as u16 | 0x8000).to_be_bytes());
        }
        tpdu.extend_from_slice(user);
        tpdu
    }

    /// A user data payload whose every byte is recognisable in a dump: a
    /// CHANNEL_PDU_HEADER and "SECRET" in UTF-16LE, over and over.
    fn secret(len: usize) -> Vec<u8> {
        let mut user = vec![0x2C, 0x01, 0, 0, 0x13, 0, 0, 0];
        let text: Vec<u8> = "SECRET".encode_utf16().flat_map(u16::to_le_bytes).collect();
        while user.len() < len {
            user.extend_from_slice(&text);
        }
        user.truncate(len);
        user
    }

    /// Send `tpdu` and read it back as the server's: the two TPKT dumps of
    /// one frame.
    fn both_dumps(tpdu: &[u8], io_channel: Option<u16>) -> Vec<String> {
        crate::test_log::install();
        let mut tpkt = Tpkt::new(Scripted::new(&tpkt_frame(tpdu)));
        if let Some(io_channel) = io_channel {
            tpkt.set_io_channel(io_channel);
        }
        block_on(tpkt.send(tpdu)).unwrap();
        block_on(tpkt.recv()).unwrap();
        crate::test_log::records()
            .into_iter()
            .map(|(level, msg)| {
                assert_eq!(level, log::Level::Trace);
                msg
            })
            .collect()
    }

    /// CLAUDE.md, "Working rules": a static virtual channel carries what the
    /// user copied (cliprdr), so a Send Data PDU on any channel but the I/O
    /// channel shows its headers, its channel id and its length in a dump,
    /// never its user data, in both PER length forms and both directions.
    #[test]
    fn static_channel_user_data_is_redacted_in_both_dumps() {
        let cases = [
            (25, 20, "total=34 hex=03 00 00 22 02 f0 80 64 00 06 03 ee 70 14 channel=1006 user data 20 bytes, redacted"),
            (25, 300, "total=315 hex=03 00 01 3b 02 f0 80 64 00 06 03 ee 70 81 2c channel=1006 user data 300 bytes, redacted"),
            (26, 20, "total=34 hex=03 00 00 22 02 f0 80 68 00 06 03 ee 70 14 channel=1006 user data 20 bytes, redacted"),
            (26, 300, "total=315 hex=03 00 01 3b 02 f0 80 68 00 06 03 ee 70 81 2c channel=1006 user data 300 bytes, redacted"),
        ];
        for (kind, len, line) in cases {
            let lines = both_dumps(&send_data_tpdu(kind, 1006, &secret(len)), None);
            assert_eq!(
                lines,
                [format!("[TPKT] send {line}"), format!("[TPKT] recv {line}")],
                "kind {kind}, {len} bytes"
            );
        }
    }

    /// A message's frames leave together (CLAUDE.md, "A static channel
    /// message's chunks leave together"): `send_all` puts the bytes
    /// `send` would put on the wire, one frame after another, in as few sends
    /// as hold them at `MAX_SEND_LEN` each, never a frame cut across two.
    #[test]
    fn send_all_gathers_whole_frames_into_sends_of_at_most_the_tpkt_maximum() {
        let tpdus: Vec<OutFrame> = (0..82u8)
            .map(|n| {
                let tpdu = send_data_tpdu(25, 1006, &vec![n; 1608]);
                let mut frame = OutFrame::new(tpdu.len(), false);
                frame.extend_from_slice(&tpdu);
                frame
            })
            .collect();
        let mut one_by_one = Tpkt::new(Scripted::new(&[]));
        for tpdu in &tpdus {
            block_on(one_by_one.send(tpdu)).unwrap();
        }
        let mut together = Tpkt::new(Scripted::new(&[]));
        block_on(together.send_all(tpdus.iter().map(Ok))).unwrap();
        let sends = &together.transport.sent;
        assert_eq!(sends.len(), 3, "82 frames of 1,625 bytes");
        assert!(sends.iter().all(|send| send.len() <= MAX_SEND_LEN));
        assert_eq!(sends.concat(), one_by_one.transport.sent.concat());
        // Every send starts on a frame, so none is cut across two.
        let frame_len = one_by_one.transport.sent[0].len();
        assert!(sends.iter().all(|send| send.len() % frame_len == 0));
        // Nothing to send sends nothing; one frame is one send.
        let mut none = Tpkt::new(Scripted::new(&[]));
        block_on(none.send_all(std::iter::empty::<Result<OutFrame, RdpError>>())).unwrap();
        assert!(none.transport.sent.is_empty());
        let mut one = Tpkt::new(Scripted::new(&[]));
        block_on(one.send_all(tpdus[..1].iter().map(Ok))).unwrap();
        assert_eq!(one.transport.sent, one_by_one.transport.sent[..1]);
    }

    /// Frames sent together are traced one by one, as `send` traces each:
    /// a batch is no way around the redaction of a static channel's user
    /// data, which is what the user copied.
    #[test]
    fn frames_that_fill_a_send_exactly_go_as_one_and_a_byte_more_as_two() {
        // MAX_SEND_LEN is the most one send carries; five frames of 13,107
        // bytes are exactly that and go together (cargo-mutants, 2026-10-30:
        // the sum's `>` read as `>=` and the frame length's `+` read as `*`
        // lived). A sixth frame, however small, is the next send.
        let tpdu_len = MAX_SEND_LEN / 5 - TPKT_HEADER_LEN;
        assert_eq!((tpdu_len + TPKT_HEADER_LEN) * 5, MAX_SEND_LEN);
        let frame = |n: u8, len: usize| {
            // The builder's overhead is 10 or 11 bytes, by the PER length's
            // width: measured once, then the payload sized to the frame.
            let probe = send_data_tpdu(25, 1006, &vec![n; len - 11]);
            let overhead = probe.len() - (len - 11);
            let tpdu = send_data_tpdu(25, 1006, &vec![n; len - overhead]);
            assert_eq!(tpdu.len(), len, "the TPDU builder's overhead");
            let mut out = OutFrame::new(tpdu.len(), false);
            out.extend_from_slice(&tpdu);
            out
        };
        let five: Vec<OutFrame> = (0..5u8).map(|n| frame(n, tpdu_len)).collect();
        let mut exact = Tpkt::new(Scripted::new(&[]));
        block_on(exact.send_all(five.iter().map(Ok))).unwrap();
        assert_eq!(
            exact.transport.sent.len(),
            1,
            "one send of {MAX_SEND_LEN} bytes"
        );
        assert_eq!(exact.transport.sent[0].len(), MAX_SEND_LEN);
        let mut six = five;
        six.push(frame(5, 12));
        let mut over = Tpkt::new(Scripted::new(&[]));
        block_on(over.send_all(six.iter().map(Ok))).unwrap();
        assert_eq!(
            over.transport.sent.len(),
            2,
            "the sixth frame is the next send"
        );
        assert_eq!(over.transport.sent[0].len(), MAX_SEND_LEN);
        assert_eq!(over.transport.sent[1].len(), 12 + TPKT_HEADER_LEN);
    }

    /// An iterator that does not say how many frames it holds gets a buffer
    /// of its first frame, and every frame after it a send of its own: the
    /// gathered frame is flushed before a frame that does not fit, never
    /// dropped (cargo-mutants, 2026-10-30: `||` read as `&&` lived, which
    /// replaced the first frame unsent, and the gathered length's `+` read
    /// as `-` lived, which the growing frames here make underflow).
    #[test]
    fn frames_from_an_iterator_of_unknown_length_each_go_on_their_own() {
        let frames: Vec<OutFrame> = [8usize, 40, 24]
            .into_iter()
            .enumerate()
            .map(|(n, len)| {
                let tpdu = send_data_tpdu(25, 1006, &vec![n as u8; len]);
                let mut out = OutFrame::new(tpdu.len(), false);
                out.extend_from_slice(&tpdu);
                out
            })
            .collect();
        let unknown = frames.iter().map(Ok).filter(|_| true);
        assert_eq!(unknown.size_hint().0, 0, "the iterator's lower bound");
        let mut tpkt = Tpkt::new(Scripted::new(&[]));
        block_on(tpkt.send_all(unknown)).unwrap();
        let expected: Vec<Vec<u8>> = frames
            .iter()
            .map(|f| [&tpkt_header(f.len()).unwrap()[..], f.as_ref()].concat())
            .collect();
        assert_eq!(tpkt.transport.sent, expected);
    }

    #[test]
    fn a_fastpath_pdu_whose_action_bits_are_set_is_refused_before_it_is_sent() {
        // A first byte with the low two bits set would read as a TPKT
        // version or slow-path action on the wire and desynchronise the
        // stream (cargo-mutants, 2026-10-30: the guard read as `false` lived).
        let mut tpkt = Tpkt::new(Scripted::new(&[]));
        for bad in [
            &[0x03u8, 0x00, 0x00, 0x04][..],
            &[0x01, 0x03, 0xAB],
            &[0x02, 0x03, 0xAB],
        ] {
            let err = block_on(tpkt.send_fastpath(bad)).expect_err("refused");
            assert!(err.to_string().contains("action bits"), "{err}");
        }
        assert!(block_on(tpkt.send_fastpath(&[])).is_err(), "empty");
        block_on(tpkt.send_fastpath(&[0x00, 0x03, 0xAB])).unwrap();
        assert_eq!(tpkt.transport.sent, vec![vec![0x00, 0x03, 0xAB]]);
    }

    #[test]
    fn a_tpkt_of_exactly_its_header_is_an_empty_pdu() {
        // Length 4 counts the header alone: a frame with nothing in it,
        // which the reader hands on empty rather than refusing (cargo-mutants,
        // 2026-10-30: `< 4` read as `<= 4` lived).
        let mut tpkt = Tpkt::new(Scripted::new(&[0x03, 0x00, 0x00, 0x04]));
        let got = block_on(tpkt.recv_one()).unwrap();
        assert_eq!(got, Some((false, Vec::new())));
    }

    #[test]
    fn frames_sent_together_are_each_traced_and_redacted() {
        crate::test_log::install();
        let tpdus: Vec<OutFrame> = (0..3)
            .map(|_| {
                let tpdu = send_data_tpdu(25, 1006, &secret(20));
                let mut frame = OutFrame::new(tpdu.len(), false);
                frame.extend_from_slice(&tpdu);
                frame
            })
            .collect();
        let mut tpkt = Tpkt::new(Scripted::new(&[]));
        block_on(tpkt.send_all(tpdus.iter().map(Ok))).unwrap();
        let line = "[TPKT] send total=34 hex=03 00 00 22 02 f0 80 64 00 06 03 ee 70 14 channel=1006 user data 20 bytes, redacted";
        let lines: Vec<String> = crate::test_log::records()
            .into_iter()
            .map(|(_, m)| m)
            .collect();
        assert_eq!(lines, [line, line, line]);
    }

    /// `X224::recv` takes whatever three bytes open a TPDU as its X.224 Data
    /// header (MS-RDPBCGR 2.2.6.1: `x224Data`, 3 bytes) and routes the MCS
    /// PDU behind them, so the dumps redact behind the same three bytes,
    /// whatever they are: a server that sends EOT clear, or any other
    /// header, gets its channel's user data routed and must not get it
    /// printed.
    #[test]
    fn user_data_behind_any_x224_header_is_redacted() {
        for header in [[0x02, 0xF0, 0x00], [0x02, 0xF0, 0x81], [0x03, 0xF0, 0x80]] {
            let mut tpdu = send_data_tpdu(26, 1006, &secret(20));
            tpdu[..3].copy_from_slice(&header);
            let [h0, h1, h2] = header;
            let line = format!(
                "total=34 hex=03 00 00 22 {h0:02x} {h1:02x} {h2:02x} 68 00 06 03 ee 70 14 channel=1006 user data 20 bytes, redacted"
            );
            assert_eq!(
                both_dumps(&tpdu, None),
                [format!("[TPKT] send {line}"), format!("[TPKT] recv {line}")],
                "header {header:02x?}"
            );
        }
    }

    /// The I/O channel carries share-level PDUs, which the dumps exist for;
    /// only Client Info, a Server Redirection and slow-path input are
    /// redacted there (below). Both kinds, both PER
    /// length forms, and the spec's own frames on 1003 (MS-RDPBCGR 4.1.9 and
    /// 4.1.11) dump whole, as every frame did before the redaction.
    #[test]
    fn io_channel_frames_dump_as_they_always_have() {
        use crate::protocol::sec::spec_dumps::{frame, LICENSE_ERROR, SECURITY_EXCHANGE};
        let tpdu = send_data_tpdu(26, 1003, &[0xAB; 4]);
        let line = "total=18 hex=03 00 00 12 02 f0 80 68 00 06 03 eb 70 04 ab ab ab ab";
        assert_eq!(
            both_dumps(&tpdu, None),
            [format!("[TPKT] send {line}"), format!("[TPKT] recv {line}")]
        );
        let built = [25, 26]
            .into_iter()
            .flat_map(|kind| [20, 300].map(|len| send_data_tpdu(kind, 1003, &secret(len))));
        let spec = [SECURITY_EXCHANGE, LICENSE_ERROR].map(|dump| frame(dump)[4..].to_vec());
        for tpdu in built.chain(spec) {
            let frame = tpkt_frame(&tpdu);
            let line = format!("total={} hex={}", frame.len(), hex_dump(&frame));
            assert_eq!(
                both_dumps(&tpdu, None),
                [format!("[TPKT] send {line}"), format!("[TPKT] recv {line}")]
            );
        }
    }

    /// A Server Redirection PDU (MS-RDPBCGR 2.2.13.2.1) comes on the I/O
    /// channel carrying the routing token and the one-time user name and
    /// password of grd's handover, which nothing logs but by their lengths
    /// (CLAUDE.md, Logging conventions): the dump shows the headers through
    /// the Share Control Header, so the PDU's type can be read, and the
    /// body by its length alone, in both directions and at both layers.
    #[test]
    fn a_server_redirection_on_the_io_channel_is_redacted_in_both_dumps() {
        use crate::protocol::pdu::{ShareControlHeader, PDUTYPE_SERVER_REDIR_PKT};
        let mut body = vec![0, 0, 0x00, 0x04, 0, 0]; // pad2Octets, flags, length (unread here)
        body.extend_from_slice(&secret(40));
        let pdu = [
            ShareControlHeader::build(PDUTYPE_SERVER_REDIR_PKT, 1003, body.len()),
            body,
        ]
        .concat();
        let tpdu = send_data_tpdu(26, 1003, &pdu);
        let frame = tpkt_frame(&tpdu);
        // TPKT, the X.224 and MCS headers, then the six-byte Share Control Header.
        let shown = hex_dump(&frame[..4 + (tpdu.len() - pdu.len()) + 6]);
        let line = format!(
            "total={} hex={shown} channel=1003 server redirection 46 bytes, redacted",
            frame.len()
        );
        assert_eq!(
            both_dumps(&tpdu, None),
            [format!("[TPKT] send {line}"), format!("[TPKT] recv {line}")]
        );
        let text: Vec<u8> = "SECRET".encode_utf16().flat_map(u16::to_le_bytes).collect();
        for dump in both_dumps(&tpdu, None) {
            assert!(!dump.contains(&hex_dump(&text)), "{dump}");
        }
    }

    /// A slow-path Input PDU (MS-RDPBCGR 2.2.8.1.1.3) on the I/O channel
    /// carries what the person types, a password into the remote greeter
    /// as much as Keys' text, and a server without fast-path input gets
    /// every key and character so. Nothing logs it (CLAUDE.md, Logging
    /// conventions), so the dumps show its headers through the Share Data
    /// Header, whose pduType2 says what it is, and its events by their
    /// length alone, in both directions and at both layers (R1-59,
    /// docs/audit/2026-11-06-release-review/).
    #[test]
    fn a_slow_path_input_pdu_on_the_io_channel_is_redacted_in_both_dumps() {
        use crate::protocol::pdu::input::{
            build_keyboard_event, build_unicode_event, wrap_input_pdu,
        };
        use crate::protocol::pdu::{ShareDataHeader, PDUTYPE2_INPUT, PDUTYPE_DATAPDU};
        let events = wrap_input_pdu(&[
            build_unicode_event(0x0053, false),
            build_keyboard_event(0, 0x1F),
        ]);
        let pdu = [
            ShareControlHeader::build(PDUTYPE_DATAPDU, 1004, 12 + events.len()),
            ShareDataHeader::build(0x0001_0001, PDUTYPE2_INPUT, events.len()),
            events.clone(),
        ]
        .concat();
        let tpdu = send_data_tpdu(25, 1003, &pdu);
        let frame = tpkt_frame(&tpdu);
        // TPKT, the X.224 and MCS headers, then the Share Control Header's
        // six bytes and the Share Data Header's twelve.
        let shown = hex_dump(&frame[..4 + (tpdu.len() - pdu.len()) + 18]);
        let line = format!(
            "total={} hex={shown} channel=1003 input events {} bytes, redacted",
            frame.len(),
            events.len()
        );
        let dumps = both_dumps(&tpdu, None);
        assert_eq!(
            dumps,
            [format!("[TPKT] send {line}"), format!("[TPKT] recv {line}")]
        );
        for dump in &dumps {
            assert!(!dump.contains("05 00 00 00 53 00"), "the character: {dump}");
            assert!(!dump.contains("04 00 00 00 1f 00"), "the scancode: {dump}");
        }
    }

    /// 1003 is the I/O channel only until the Connect Response names
    /// another, and then the dumps compare with that one.
    #[test]
    fn the_dumps_compare_with_the_io_channel_they_were_handed() {
        let tpdu = send_data_tpdu(26, 1003, &[0xAB; 4]);
        let line =
            "total=18 hex=03 00 00 12 02 f0 80 68 00 06 03 eb 70 04 channel=1003 user data 4 bytes, redacted";
        assert_eq!(
            both_dumps(&tpdu, Some(1010)),
            [format!("[TPKT] send {line}"), format!("[TPKT] recv {line}")]
        );
        let tpdu = send_data_tpdu(26, 1010, &[0xAB; 4]);
        let line = "total=18 hex=03 00 00 12 02 f0 80 68 00 06 03 f2 70 04 ab ab ab ab";
        assert_eq!(
            both_dumps(&tpdu, Some(1010)),
            [format!("[TPKT] send {line}"), format!("[TPKT] recv {line}")]
        );
    }

    /// The X.224 data header, an MCS Send Data Request and a ClientInfo PDU
    /// (SEC_INFO_PKT, empty domain, user "u") carrying `password`; what
    /// `Tpkt::send` sees when `RdpSession::login` sends step 7.
    fn client_info_payload(password: &str) -> Vec<u8> {
        let pass: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut info = vec![0x40, 0x00, 0x00, 0x00]; // SEC_INFO_PKT
        info.extend_from_slice(&[0u8; 4]); // CodePage
        info.extend_from_slice(&0x0001_0000u32.to_le_bytes()); // flags
        info.extend_from_slice(&[0, 0, 2, 0]); // cbDomain, cbUserName
        info.extend_from_slice(&(pass.len() as u16).to_le_bytes());
        info.extend_from_slice(&[0, 0, 0, 0]); // cbAlternateShell, cbWorkingDir
        info.extend_from_slice(&[0, 0, b'u', 0, 0, 0]); // domain, user
        info.extend_from_slice(&pass);
        info.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut payload = vec![0x02, 0xF0, 0x80, 0x64, 0x00, 0x03, 0x03, 0xEB, 0x70];
        payload.push(info.len() as u8);
        payload.extend_from_slice(&info);
        payload
    }

    #[test]
    fn tpkt_trace_dump_skips_client_info() {
        crate::test_log::install();
        let mut tpkt = Tpkt::new(Scripted::new(&[]));
        block_on(tpkt.send(&client_info_payload("S3cretPassw0rd"))).unwrap();
        let records = crate::test_log::records();
        assert!(!records.is_empty(), "the send is still traced");
        for (_, msg) in records {
            assert!(
                !msg.contains("53 00 33 00 63 00"),
                "trace line leaks the password prefix: {msg}"
            );
        }
    }

    proptest! {
        #[test]
        fn tpkt_frames_round_trip(payload in proptest::collection::vec(any::<u8>(), 0..2048)) {
            let mut sender = Tpkt::new(Scripted::new(&[]));
            block_on(sender.send(&payload)).unwrap();
            let frame = sender.into_transport().sent.remove(0);
            prop_assert_eq!(frame.len(), payload.len() + 4);
            let mut receiver = Tpkt::new(Scripted::new(&frame));
            prop_assert_eq!(block_on(receiver.recv()).unwrap(), (false, payload));
            prop_assert!(receiver.recv_buf.is_empty());
        }

        #[test]
        fn tpkt_frames_round_trip_in_arbitrary_chunks(
            payload in proptest::collection::vec(any::<u8>(), 0..512),
            chunk in 1usize..64,
        ) {
            let mut transport = Scripted::new(&tpkt_frame(&payload));
            transport.chunk = chunk;
            let mut receiver = Tpkt::new(transport);
            prop_assert_eq!(block_on(receiver.recv()).unwrap(), (false, payload));
        }

        #[test]
        fn fastpath_frames_round_trip(payload in proptest::collection::vec(any::<u8>(), 0..1024)) {
            let mut receiver = Tpkt::new(Scripted::new(&fastpath_frame(&payload)));
            prop_assert_eq!(block_on(receiver.recv()).unwrap(), (true, payload));
            prop_assert!(receiver.recv_buf.is_empty());
        }

        #[test]
        fn recv_never_panics_on_arbitrary_bytes(
            data in proptest::collection::vec(any::<u8>(), 0..256),
            chunk in 1usize..300,
        ) {
            let mut transport = Scripted::new(&data);
            transport.chunk = chunk;
            let mut tpkt = Tpkt::new(transport);
            // Every call consumes at least one byte or fails, so the loop is
            // bounded by the input length.
            for _ in 0..=data.len() {
                match block_on(tpkt.recv()) {
                    Ok((_, payload)) => prop_assert!(payload.len() <= data.len()),
                    Err(RdpError::Closed) => return Ok(()),
                    Err(RdpError::Protocol(_)) => {}
                    Err(e) => prop_assert!(false, "unexpected error {e}"),
                }
            }
            prop_assert!(false, "recv kept returning frames past the input length");
        }

        #[test]
        fn a_truncated_tpkt_frame_is_closed_not_a_short_payload(
            payload in proptest::collection::vec(any::<u8>(), 1..64),
            cut in 0usize..64,
        ) {
            let frame = tpkt_frame(&payload);
            let cut = cut.min(frame.len() - 1);
            let mut tpkt = Tpkt::new(Scripted::new(&frame[..cut]));
            prop_assert!(matches!(block_on(tpkt.recv()), Err(RdpError::Closed)));
        }

        #[test]
        fn a_tpkt_length_off_by_one_shifts_the_frame_boundary(
            payload in proptest::collection::vec(any::<u8>(), 2..64),
        ) {
            // One byte too long: the frame waits for a byte that never comes.
            let mut frame = tpkt_frame(&payload);
            frame[3] += 1;
            let mut tpkt = Tpkt::new(Scripted::new(&frame));
            prop_assert!(matches!(block_on(tpkt.recv()), Err(RdpError::Closed)));
            // One byte too short: the last payload byte starts the next frame.
            let mut frame = tpkt_frame(&payload);
            frame[3] -= 1;
            let mut tpkt = Tpkt::new(Scripted::new(&frame));
            let (_, got) = block_on(tpkt.recv()).unwrap();
            prop_assert_eq!(&got[..], &payload[..payload.len() - 1]);
            prop_assert!(tpkt.recv_buf.is_empty());
            let left: Vec<u8> = tpkt.into_transport().inbox.into_iter().collect();
            prop_assert_eq!(&left[..], &payload[payload.len() - 1..]);
        }
    }

    #[test]
    fn the_maximum_tpkt_frame_round_trips() {
        let payload = vec![0x5A; 0xFFFF - 4];
        let mut sender = Tpkt::new(Scripted::new(&[]));
        block_on(sender.send(&payload)).unwrap();
        let frame = sender.into_transport().sent.remove(0);
        assert_eq!(&frame[..4], &[0x03, 0x00, 0xFF, 0xFF]);
        let mut receiver = Tpkt::new(Scripted::new(&frame));
        assert_eq!(block_on(receiver.recv()).unwrap(), (false, payload));
    }

    /// Until the length was converted rather than cast, nothing checked
    /// `data.len() + 4 <= u16::MAX`: the header wrapped to its low 16 bits
    /// (0x0004 for a 65536-byte payload) and the peer saw a frame boundary in
    /// the middle of the payload.
    #[test]
    fn a_payload_that_overflows_the_length_field_is_refused() {
        let mut sender = Tpkt::new(Scripted::new(&[]));
        let err = block_on(sender.send(&vec![0; 0x1_0000]))
            .expect_err("a frame past the TPKT length field cannot be framed");
        assert!(
            format!("{err}").contains("past the length field"),
            "unexpected error: {err}"
        );
        assert!(
            sender.into_transport().sent.is_empty(),
            "a frame that cannot be framed must not go out"
        );
    }
}
