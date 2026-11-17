//! Network auto-detection, client side (MS-RDPBCGR 2.2.14).
//!
//! Some servers (FreeRDP-based ones such as gnome-remote-desktop) measure the
//! link right after the MCS channel joins, before licensing. They send
//! Auto-Detect Request PDUs on the MCS message channel and wait for our
//! responses before the connection sequence continues. Without these answers
//! the login stalls forever.
//!
//! Requests carry `SEC_AUTODETECT_REQ` in the security header; our responses
//! carry `SEC_AUTODETECT_RSP`. Only two request kinds need an answer: an RTT
//! measure request gets an RTT response, and a bandwidth measure stop gets the
//! measured byte count and elapsed time.
//!
//! grd also measures all session long with continuous measurements (start
//! 0x0014, stop 0x0429), which send no payload of their own: the client counts
//! every byte the server sends between them (MS-RDPBCGR 3.2.5.14), which the
//! session hands over through [`AutoDetect::received`].

use crate::error::RdpError;
use web_time::Instant;

/// Security header flag marking a PDU as an Auto-Detect Request from the
/// server (MS-RDPBCGR 2.2.8.1.1.2.1).
pub const SEC_AUTODETECT_REQ: u16 = 0x1000;
/// Security header flag this client sets on the responses it sends back.
pub const SEC_AUTODETECT_RSP: u16 = 0x2000;

/// Security header flag of a Heartbeat PDU (MS-RDPBCGR 2.2.16.1,
/// 2.2.8.1.1.2.1).
pub const SEC_HEARTBEAT: u16 = 0x4000;

const TYPE_ID_REQUEST: u8 = 0x00;
const TYPE_ID_RESPONSE: u8 = 0x01;

const RTT_REQUEST_CONTINUOUS: u16 = 0x0001;
const RTT_REQUEST_CONNECT_TIME: u16 = 0x1001;
const BW_START_CONTINUOUS: u16 = 0x0014;
const BW_START_TUNNEL: u16 = 0x0114;
const BW_START_CONNECT_TIME: u16 = 0x1014;
const BW_PAYLOAD: u16 = 0x0002;
const BW_STOP_CONNECT_TIME: u16 = 0x002B;
const BW_STOP_CONTINUOUS: u16 = 0x0429;
const BW_STOP_TUNNEL: u16 = 0x0629;
// Network Characteristics Result (2.2.14.1.5): which of baseRTT, bandwidth
// and averageRTT the request carries.
const NETCHAR_RESULT_BASE_RTT_AVG_RTT: u16 = 0x0840;
const NETCHAR_RESULT_BANDWIDTH_AVG_RTT: u16 = 0x0880;
const NETCHAR_RESULT_ALL: u16 = 0x08C0;

const RTT_RESPONSE: u16 = 0x0000;
const BW_RESULTS_CONNECT_TIME: u16 = 0x0003;
const BW_RESULTS_CONTINUOUS: u16 = 0x000B;

/// Security header (4 bytes) + fixed request header (6 bytes).
const MIN_REQUEST_LEN: usize = 10;

/// What a session has heard of the network from the server since its
/// login began: its latest Network Characteristics Result, how many it has
/// sent, and how many RTT Measure Requests. A frontend's
/// `LoginOptions::network_sink` is told it at the start of each login,
/// before anything is read, when it is still the default, nothing heard:
/// each login's counts start at 0, and a redirected or rejoined login
/// leaves no earlier server's numbers standing (R1-01 in
/// docs/audit/2026-11-06-release-review/). After that it is told it each
/// time a request or a result changes it, whether or not an event follows:
/// on a still desktop none does (docs/design/2026-11-04-monitor.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct NetworkSeen {
    /// The latest result, `None` before the login's first.
    pub latest: Option<NetworkCharacteristics>,
    /// How many results the server has sent since the login began.
    pub results: u64,
    /// How many RTT Measure Requests the server has sent since the login
    /// began.
    pub rtt_requests: u64,
    /// How many of them came straight after another, with nothing from the
    /// server between the two but its Network Characteristics Results: the
    /// server asking unprompted, on a clock of its own, as
    /// gnome-remote-desktop does every 70 or 700 ms on a still desktop. A
    /// Windows server asks only as it paints, each request inside a
    /// bandwidth measurement ahead of that measurement's pictures, so none
    /// of its requests is one (measured 2026-11-17, SC-18 of
    /// docs/audit/2026-11-16-server-compatibility.md: its idle desktop is
    /// silent for up to a minute). A frontend that takes silence for a lost
    /// connection judges only a server that has asked this way.
    pub rtt_requests_unprompted: u64,
    /// How many Heartbeat PDUs (2.2.16.1) the server has sent since the
    /// login began, and what the latest said. A server sends them "at a
    /// regular cadence when no other data is sent" (1.3.10) to a client
    /// that set `RNS_UD_CS_SUPPORT_HEARTBEAT_PDU`, as this one does: a
    /// Windows server every one to two seconds of a still desktop
    /// (measured 2026-11-17, SC-18). gnome-remote-desktop sends none.
    pub heartbeats: u64,
    /// The latest heartbeat, `None` before the login's first.
    pub heartbeat: Option<Heartbeat>,
}

/// What a Heartbeat PDU says (MS-RDPBCGR 2.2.16.1): how often the server
/// sends one while it sends nothing else, and after how many missed ones a
/// client is to warn and then to reconnect. "The client MAY ignore" both
/// counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heartbeat {
    /// `period`: "the time (in seconds) between Heartbeat PDUs".
    pub period_s: u8,
    /// `count1`: "how many missed heartbeats SHOULD trigger a client-side
    /// warning".
    pub warn_after: u8,
    /// `count2`: "how many missed heartbeats after the warning SHOULD
    /// trigger a client-side reconnection attempt".
    pub reconnect_after: u8,
}

impl Heartbeat {
    /// The silence, in milliseconds, after which the server would have a
    /// client warn: `count1` periods.
    #[must_use]
    pub fn warn_ms(&self) -> u32 {
        u32::from(self.period_s) * u32::from(self.warn_after) * 1000
    }

    /// The silence, in milliseconds, after which the server would have a
    /// client reconnect: `count2` periods after the warning.
    #[must_use]
    pub fn reconnect_ms(&self) -> u32 {
        u32::from(self.period_s)
            * (u32::from(self.warn_after) + u32::from(self.reconnect_after))
            * 1000
    }
}

/// True when `data` (a message channel PDU from its security header on) is
/// a Heartbeat PDU: its security header carries [`SEC_HEARTBEAT`].
pub fn is_heartbeat(data: &[u8]) -> bool {
    data.len() >= 4 && u16::from_le_bytes([data[0], data[1]]) & SEC_HEARTBEAT != 0
}

/// Parse a Heartbeat PDU (MS-RDPBCGR 2.2.16.1), `data` starting at the
/// security header: reserved, period, count1, count2, a byte each.
///
/// # Errors
///
/// [`RdpError::Protocol`] when the security header lacks [`SEC_HEARTBEAT`]
/// or the four bytes after it are not all there.
pub fn parse_heartbeat(data: &[u8]) -> Result<Heartbeat, RdpError> {
    if !is_heartbeat(data) {
        return Err(RdpError::Protocol(
            "Heartbeat PDU without SEC_HEARTBEAT flag".into(),
        ));
    }
    match data.get(SECURITY_HEADER_LEN..SECURITY_HEADER_LEN + 4) {
        Some(&[_reserved, period_s, warn_after, reconnect_after]) => Ok(Heartbeat {
            period_s,
            warn_after,
            reconnect_after,
        }),
        _ => Err(RdpError::Protocol(format!(
            "Heartbeat PDU cut short: {} bytes",
            data.len()
        ))),
    }
}

/// What the server concluded of the network in its latest Network
/// Characteristics Result (MS-RDPBCGR 2.2.14.1.5), as its `requestType`
/// carries the fields: 0x0840 the base and average round trips, 0x0880 the
/// bandwidth and the average, 0x08C0 all three. Round trips in
/// milliseconds, the bandwidth in kilobits a second. grd sends one about
/// once a second once it has measured the bandwidth, its average over the
/// last half second (docs/design/2026-11-04-typing-modes.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetworkCharacteristics {
    /// `baseRTT`: the lowest round trip of the period.
    pub base_rtt_ms: Option<u32>,
    /// `bandwidth`.
    pub bandwidth_kbps: Option<u32>,
    /// `averageRTT`: the mean round trip of the period.
    pub average_rtt_ms: u32,
}

impl NetworkCharacteristics {
    /// The round trip the result says, in milliseconds: its average, or its
    /// lowest where the server's average is below that. 2.2.14.1.5 gives
    /// `baseRTT` as "the lowest detected round-trip time" and `averageRTT`
    /// as "the current average round-trip time", so an average under the
    /// lowest is no average of what was measured: a Windows server's
    /// starts from 5 ms and moves a fraction with each measurement (11 and
    /// then 21 ms over a link whose lowest it said was 133 and 122,
    /// measured 2026-11-17, SC-18 of
    /// docs/audit/2026-11-16-server-compatibility.md).
    /// gnome-remote-desktop's average, its last half second's, is at or
    /// above its lowest and is what this answers.
    #[must_use]
    pub fn round_trip_ms(&self) -> u32 {
        self.base_rtt_ms
            .map_or(self.average_rtt_ms, |base| base.max(self.average_rtt_ms))
    }
}

/// A parsed Auto-Detect Request PDU.
#[derive(Debug, PartialEq, Eq)]
pub enum Request {
    /// RTT Measure Request (2.2.14.1.1): the server is timing a round trip and
    /// expects an immediate response. Answer it before doing anything else, or
    /// the measurement is of this client's latency rather than the link's.
    RttMeasure {
        /// `sequenceNumber`, echoed back so the server can pair request with
        /// response.
        seq: u16,
        /// True for the connect-time variant, which runs during the connection
        /// sequence; false for the continuous one, which the server may repeat
        /// at any point in a live session.
        connect_time: bool,
    },
    /// Bandwidth Measure Start (2.2.14.1.2): start counting bytes and the
    /// clock. No response.
    BwStart {
        /// `sequenceNumber`; the matching stop carries the same one.
        seq: u16,
        /// True for the continuous variant (0x0014), sent in a live session,
        /// which counts every byte the server sends until the stop; false
        /// for the connect-time one (0x1014), which counts only its payload
        /// PDUs, and for the UDP tunnel's (0x0114), which this client has no
        /// tunnel for.
        continuous: bool,
    },
    /// Bandwidth Measure Payload (2.2.14.1.3): filler whose only purpose is to
    /// be counted. No response.
    BwPayload {
        /// `sequenceNumber` of the measurement in progress.
        seq: u16,
        /// `payloadLength`: bytes to add to the running total. The payload
        /// itself need not be present in the buffer; this field is what counts.
        payload_len: u16,
    },
    /// Bandwidth Measure Stop (2.2.14.1.4): stop counting and report. This is
    /// the one request whose response carries measurements.
    BwStop {
        /// `sequenceNumber`, echoed in the results.
        seq: u16,
        /// True for the connect-time variant, which selects a different
        /// response type.
        connect_time: bool,
        /// Final `payloadLength` to add before reporting. Present only on the
        /// variants that carry one; zero otherwise.
        payload_len: u16,
    },
    /// Network Characteristics Result (2.2.14.1.5): the server telling the
    /// client what it concluded. Informational, so no response.
    NetCharResult {
        /// `sequenceNumber`.
        seq: u16,
        /// The fields its `requestType` carries.
        network: NetworkCharacteristics,
    },
    /// A request type this crate does not recognise. Logged and left
    /// unanswered, which is safe because every request that requires an answer
    /// is handled above.
    Unknown {
        /// `sequenceNumber`.
        seq: u16,
        /// The `requestType` as it arrived, for the log line.
        request_type: u16,
    },
}

/// True when `data` (a PDU including its 4-byte security header) is an
/// Auto-Detect Request, so a caller demultiplexing the message channel can
/// route it here. False for anything shorter than the security header.
pub fn is_request(data: &[u8]) -> bool {
    data.len() >= 4 && u16::from_le_bytes([data[0], data[1]]) & SEC_AUTODETECT_REQ != 0
}

/// Parse an Auto-Detect Request PDU, `data` starting at the security header.
///
/// # Errors
///
/// [`RdpError::Protocol`] if `data` is shorter than the ten-byte minimum, if
/// the [`SEC_AUTODETECT_REQ`] flag is clear, if `headerTypeId` says this is a
/// response rather than a request, or if a request type that carries
/// `payloadLength` arrived without one. An unknown `requestType` parses
/// successfully as [`Request::Unknown`].
pub fn parse_request(data: &[u8]) -> Result<Request, RdpError> {
    if data.len() < MIN_REQUEST_LEN {
        return Err(RdpError::Protocol(format!(
            "auto-detect request too short: {} bytes",
            data.len()
        )));
    }
    if !is_request(data) {
        return Err(RdpError::Protocol(
            "auto-detect request without SEC_AUTODETECT_REQ flag".into(),
        ));
    }
    let header_len = data[4] as usize;
    let type_id = data[5];
    if type_id != TYPE_ID_REQUEST {
        return Err(RdpError::Protocol(format!(
            "auto-detect headerTypeId 0x{type_id:02x}, expected request"
        )));
    }
    let seq = u16::from_le_bytes([data[6], data[7]]);
    let request_type = u16::from_le_bytes([data[8], data[9]]);
    // Only the payload-carrying requests have the extra `payloadLength` field.
    let payload_len = || -> Result<u16, RdpError> {
        if header_len < 8 || data.len() < 12 {
            return Err(RdpError::Protocol(format!(
                "auto-detect request 0x{request_type:04x} missing payloadLength"
            )));
        }
        Ok(u16::from_le_bytes([data[10], data[11]]))
    };
    Ok(match request_type {
        RTT_REQUEST_CONTINUOUS => Request::RttMeasure {
            seq,
            connect_time: false,
        },
        RTT_REQUEST_CONNECT_TIME => Request::RttMeasure {
            seq,
            connect_time: true,
        },
        BW_START_CONTINUOUS => Request::BwStart {
            seq,
            continuous: true,
        },
        BW_START_TUNNEL | BW_START_CONNECT_TIME => Request::BwStart {
            seq,
            continuous: false,
        },
        BW_PAYLOAD => Request::BwPayload {
            seq,
            payload_len: payload_len()?,
        },
        BW_STOP_CONNECT_TIME => Request::BwStop {
            seq,
            connect_time: true,
            payload_len: payload_len()?,
        },
        BW_STOP_CONTINUOUS | BW_STOP_TUNNEL => Request::BwStop {
            seq,
            connect_time: false,
            payload_len: 0,
        },
        NETCHAR_RESULT_BASE_RTT_AVG_RTT | NETCHAR_RESULT_BANDWIDTH_AVG_RTT | NETCHAR_RESULT_ALL => {
            // The fields follow the fixed header, four bytes each, in the
            // order 2.2.14.1.5 gives them; a result without all its type's
            // fields is an error, which the session logs and goes on past.
            let mut at = MIN_REQUEST_LEN;
            let mut field = || -> Result<u32, RdpError> {
                let value = data
                    .get(at..at + 4)
                    .and_then(|b| <[u8; 4]>::try_from(b).ok())
                    .map(u32::from_le_bytes)
                    .ok_or_else(|| {
                        RdpError::Protocol(format!(
                            "auto-detect Network Characteristics Result 0x{request_type:04x} cut short: {} bytes",
                            data.len()
                        ))
                    })?;
                at += 4;
                Ok(value)
            };
            let base_rtt_ms = if request_type == NETCHAR_RESULT_BANDWIDTH_AVG_RTT {
                None
            } else {
                Some(field()?)
            };
            let bandwidth_kbps = if request_type == NETCHAR_RESULT_BASE_RTT_AVG_RTT {
                None
            } else {
                Some(field()?)
            };
            let average_rtt_ms = field()?;
            Request::NetCharResult {
                seq,
                network: NetworkCharacteristics {
                    base_rtt_ms,
                    bandwidth_kbps,
                    average_rtt_ms,
                },
            }
        }
        other => Request::Unknown {
            seq,
            request_type: other,
        },
    })
}

fn response_header(header_len: u8, seq: u16, response_type: u16) -> Vec<u8> {
    let mut pdu = Vec::with_capacity(header_len as usize + 4);
    pdu.extend_from_slice(&SEC_AUTODETECT_RSP.to_le_bytes());
    pdu.extend_from_slice(&0u16.to_le_bytes()); // flagsHi
    pdu.push(header_len);
    pdu.push(TYPE_ID_RESPONSE);
    pdu.extend_from_slice(&seq.to_le_bytes());
    pdu.extend_from_slice(&response_type.to_le_bytes());
    pdu
}

/// RDP_RTT_RESPONSE (2.2.14.2.1): echo the sequence number straight back.
pub fn build_rtt_response(seq: u16) -> Vec<u8> {
    response_header(6, seq, RTT_RESPONSE)
}

/// RDP_BW_RESULTS (2.2.14.2.2): elapsed milliseconds and bytes received
/// between the matching start and stop requests.
pub fn build_bw_results(
    seq: u16,
    connect_time: bool,
    time_delta_ms: u32,
    byte_count: u32,
) -> Vec<u8> {
    let response_type = if connect_time {
        BW_RESULTS_CONNECT_TIME
    } else {
        BW_RESULTS_CONTINUOUS
    };
    let mut pdu = response_header(14, seq, response_type);
    pdu.extend_from_slice(&time_delta_ms.to_le_bytes());
    pdu.extend_from_slice(&byte_count.to_le_bytes());
    pdu
}

/// The RDP Security Header (MS-RDPBCGR 2.2.8.1.1.2.1, the basic one) every
/// PDU on the message channel carries, auto-detection's own included, and
/// which a measurement does not count.
pub(crate) const SECURITY_HEADER_LEN: usize = 4;
/// The header fields of a Bandwidth Measure Payload or a connect-time Stop
/// (2.2.14.1.3, 2.2.14.1.4), which the measurement counts with the payload.
const BW_HEADER_LEN: u32 = 8;

/// Bandwidth-measurement state across one start/payload/stop sequence.
#[derive(Debug, Default)]
pub struct AutoDetect {
    bw_started: Option<Instant>,
    bw_bytes: u32,
    /// A continuous measurement is running: every byte the server sends
    /// counts until its stop ([`received`](Self::received)).
    bw_continuous: bool,
    /// The server's latest Network Characteristics Result.
    network: Option<NetworkCharacteristics>,
    /// How many results the server has sent.
    network_results: u64,
    /// How many RTT Measure Requests the server has sent.
    rtt_requests: u64,
    /// How many of them followed another unprompted
    /// (`NetworkSeen::rtt_requests_unprompted`).
    rtt_requests_unprompted: u64,
    /// Whether the last thing the server sent, its Network Characteristics
    /// Results aside, was an RTT Measure Request.
    after_rtt_request: bool,
    /// How many Heartbeat PDUs the server has sent, and the latest.
    heartbeats: u64,
    heartbeat: Option<Heartbeat>,
}

impl AutoDetect {
    /// A detector with no measurement in progress. Equivalent to
    /// [`Default::default`].
    pub fn new() -> Self {
        Self::default()
    }

    /// What the server concluded of the network in its latest Network
    /// Characteristics Result, or `None` before its first.
    #[must_use]
    pub fn network(&self) -> Option<NetworkCharacteristics> {
        self.network
    }

    /// How many Network Characteristics Results the server has sent, so a
    /// reader polling [`network`](Self::network) tells a fresh result from
    /// the last one it saw: grd sends none while nothing on the desktop
    /// changes, and the last result then stands.
    #[must_use]
    pub fn network_results(&self) -> u64 {
        self.network_results
    }

    /// All the detector has heard of the network, as a frontend is told it.
    #[must_use]
    pub fn seen(&self) -> NetworkSeen {
        NetworkSeen {
            latest: self.network,
            results: self.network_results,
            rtt_requests: self.rtt_requests,
            rtt_requests_unprompted: self.rtt_requests_unprompted,
            heartbeats: self.heartbeats,
            heartbeat: self.heartbeat,
        }
    }

    /// How many RTT Measure Requests (2.2.14.1.1) the server has sent: grd
    /// asks every 70 ms or 700 ms for as long as it measures, and goes on
    /// asking while what it measured does not come back, so requests with no
    /// new result say the round trip is long now, before a result says how
    /// long (docs/design/2026-11-04-monitor.md).
    #[must_use]
    pub fn rtt_requests(&self) -> u64 {
        self.rtt_requests
    }

    /// The session received `bytes` from the server, not counting any RDP
    /// Security Header: during a continuous measurement they count
    /// (MS-RDPBCGR 3.2.5.14, "Network Characteristics Detection", the steps
    /// for a Bandwidth Measure Start of 0x0014), and otherwise nothing does.
    /// The session hands over every PDU it reads but the message channel's,
    /// which [`handle`](Self::handle) counts itself.
    pub fn received(&mut self, bytes: usize) {
        // Something other than a round trip's request or result: the next
        // request does not follow the last unprompted.
        self.after_rtt_request = false;
        self.count(bytes);
    }

    /// Take a Heartbeat PDU (MS-RDPBCGR 2.2.16.1), `data` from its security
    /// header on: counted and kept as the latest, and, as anything else the
    /// server sends, counted toward a continuous bandwidth measurement.
    ///
    /// # Errors
    ///
    /// [`parse_heartbeat`]'s, for a PDU that is none or is cut short, which
    /// counts as no heartbeat.
    pub fn heartbeat(&mut self, data: &[u8]) -> Result<Heartbeat, RdpError> {
        self.received(data.len().saturating_sub(SECURITY_HEADER_LEN));
        let beat = parse_heartbeat(data)?;
        self.heartbeats = self.heartbeats.saturating_add(1);
        self.heartbeat = Some(beat);
        Ok(beat)
    }

    /// Count `bytes` toward a continuous measurement, if one is running.
    fn count(&mut self, bytes: usize) {
        if self.bw_continuous {
            self.bw_bytes = self
                .bw_bytes
                .saturating_add(u32::try_from(bytes).unwrap_or(u32::MAX));
        }
    }

    /// Handle one request PDU. Returns the response PDU to send back on the
    /// message channel, or `None` when the request needs no answer.
    ///
    /// # Errors
    ///
    /// Whatever [`parse_request`] returns: [`RdpError::Protocol`] for a PDU
    /// that is too short, does not carry [`SEC_AUTODETECT_REQ`], is not a
    /// request, or omits a `payloadLength` its type requires. An unrecognised
    /// request type is *not* an error — it becomes
    /// [`Request::Unknown`] and is ignored.
    pub fn handle(&mut self, data: &[u8]) -> Result<Option<Vec<u8>>, RdpError> {
        self.handle_at(data, Instant::now())
    }

    /// [`handle`](Self::handle) with an explicit clock, for tests.
    pub fn handle_at(&mut self, data: &[u8], now: Instant) -> Result<Option<Vec<u8>>, RdpError> {
        let request = parse_request(data)?;
        // Per-PDU detail: continuous RTT requests come all session long.
        log::trace!("[autodetect] request {request:?}");
        // A request between a continuous start and its stop is data from the
        // server like any other, counted behind its security header; the
        // start and the stop themselves bound the measurement.
        if !matches!(request, Request::BwStart { .. } | Request::BwStop { .. }) {
            self.count(data.len().saturating_sub(SECURITY_HEADER_LEN));
        }
        // A request straight after another, results aside, is the server
        // asking unprompted (`NetworkSeen::rtt_requests_unprompted`).
        let after_rtt_request = self.after_rtt_request;
        self.after_rtt_request = match request {
            Request::RttMeasure { .. } => true,
            Request::NetCharResult { .. } => after_rtt_request,
            _ => false,
        };
        Ok(match request {
            Request::RttMeasure { seq, .. } => {
                self.rtt_requests = self.rtt_requests.saturating_add(1);
                if after_rtt_request {
                    self.rtt_requests_unprompted = self.rtt_requests_unprompted.saturating_add(1);
                }
                Some(build_rtt_response(seq))
            }
            Request::BwStart { continuous, .. } => {
                // A second start before a stop starts over (step 4).
                self.bw_started = Some(now);
                self.bw_bytes = 0;
                self.bw_continuous = continuous;
                None
            }
            Request::BwPayload { payload_len, .. } => {
                self.bw_bytes = self
                    .bw_bytes
                    .saturating_add(u32::from(payload_len) + BW_HEADER_LEN);
                None
            }
            Request::BwStop {
                seq,
                connect_time,
                payload_len,
            } => {
                // The stop ends the measurement (2.2.14.2.2: bytes between
                // the start and this stop), so nothing carries into the next.
                // A connect-time stop counts its own payload and header
                // fields; a continuous one carries none.
                self.bw_continuous = false;
                let own = if connect_time {
                    u32::from(payload_len) + BW_HEADER_LEN
                } else {
                    0
                };
                let byte_count = std::mem::take(&mut self.bw_bytes).saturating_add(own);
                let elapsed_ms = self
                    .bw_started
                    .take()
                    // The field is a UINT32 of milliseconds; a measurement
                    // past 49 days is a clock that jumped, and saturating
                    // reports a slow link rather than wrapping to a fast one.
                    .map(|started| {
                        u32::try_from(now.duration_since(started).as_millis()).unwrap_or(u32::MAX)
                    })
                    .unwrap_or(0);
                // A LAN can deliver the whole test payload inside one
                // millisecond. Report at least 1 ms so the server's
                // bytes-per-ms division never sees zero.
                let time_delta = elapsed_ms.max(1);
                // The connect-time measurement runs once a login; grd runs a
                // continuous one around every frame of 10 KiB or more
                // (MIN_BW_MEASURE_SIZE in grd-rdp-dvc-graphics-pipeline.c),
                // about 40 a second at 4K, so its result is per-frame detail
                // (CLAUDE.md, Logging conventions), which the card's Details,
                // reading debug and above, never shows.
                let level = if connect_time {
                    log::Level::Debug
                } else {
                    log::Level::Trace
                };
                log::log!(
                    level,
                    "[autodetect] bandwidth results: {byte_count} bytes in {time_delta} ms"
                );
                Some(build_bw_results(seq, connect_time, time_delta, byte_count))
            }
            Request::NetCharResult { network, .. } => {
                if self.rtt_requests == 0 {
                    // Nothing has been timed with this client yet, so what
                    // it says is no measurement of this connection: a
                    // Windows server's first result says 5 ms and 10,000
                    // kbit/s on any link (SC-18).
                    log::debug!(
                        "[autodetect] a Network Characteristics Result before this login's \
                         first RTT Measure Request is no measurement and is not kept \
                         (averageRTT {} ms)",
                        network.average_rtt_ms
                    );
                } else {
                    self.network = Some(network);
                    self.network_results = self.network_results.saturating_add(1);
                }
                None
            }
            Request::Unknown { request_type, .. } => {
                log::warn!("[autodetect] ignoring unknown request type 0x{request_type:04x}");
                None
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    // Captured from gnome-remote-desktop via the proxy log: security header,
    // then headerLength=6, typeId=0, seq=0, requestType=0x1014 (BW start).
    const BW_START_PDU: [u8; 10] = [0x00, 0x10, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, 0x14, 0x10];

    /// Same source: headerLength=8, requestType=0x002B (BW stop, connect-time),
    /// payloadLength=0x3fc0, followed by that many payload bytes.
    fn bw_stop_pdu() -> Vec<u8> {
        let mut pdu = vec![
            0x00, 0x10, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x2b, 0x00, 0xc0, 0x3f,
        ];
        pdu.resize(12 + 0x3fc0, 0xAA);
        pdu
    }

    fn rtt_request(seq: u16, request_type: u16) -> Vec<u8> {
        let mut pdu = vec![0x00, 0x10, 0x00, 0x00, 0x06, 0x00];
        pdu.extend_from_slice(&seq.to_le_bytes());
        pdu.extend_from_slice(&request_type.to_le_bytes());
        pdu
    }

    #[test]
    fn recognises_the_security_flag() {
        assert!(is_request(&BW_START_PDU));
        assert!(!is_request(&[0x80, 0x00, 0x00, 0x00, 0xff]), "license PDU");
        assert!(!is_request(&[0x00]));
    }

    #[test]
    fn parses_the_captured_bandwidth_start() {
        assert_eq!(
            parse_request(&BW_START_PDU).unwrap(),
            Request::BwStart {
                seq: 0,
                continuous: false
            }
        );
    }

    #[test]
    fn parses_the_captured_bandwidth_stop_with_its_payload_length() {
        assert_eq!(
            parse_request(&bw_stop_pdu()).unwrap(),
            Request::BwStop {
                seq: 0,
                connect_time: true,
                payload_len: 0x3fc0
            }
        );
    }

    #[test]
    fn parses_rtt_requests_of_both_kinds() {
        assert_eq!(
            parse_request(&rtt_request(7, RTT_REQUEST_CONNECT_TIME)).unwrap(),
            Request::RttMeasure {
                seq: 7,
                connect_time: true
            }
        );
        assert_eq!(
            parse_request(&rtt_request(8, RTT_REQUEST_CONTINUOUS)).unwrap(),
            Request::RttMeasure {
                seq: 8,
                connect_time: false
            }
        );
    }

    #[test]
    fn rejects_short_or_foreign_pdus() {
        assert!(parse_request(&BW_START_PDU[..9]).is_err());
        assert!(
            parse_request(&[0x80, 0, 0, 0, 6, 0, 0, 0, 1, 0]).is_err(),
            "no flag"
        );
        assert!(
            parse_request(&[0, 0x10, 0, 0, 6, 1, 0, 0, 1, 0]).is_err(),
            "response type id"
        );
        assert!(
            parse_request(&[0, 0x10, 0, 0, 8, 0, 0, 0, 0x2b, 0]).is_err(),
            "stop without payloadLength"
        );
    }

    #[test]
    fn rtt_request_gets_an_rtt_response_echoing_the_sequence() {
        let mut ad = AutoDetect::new();
        let resp = ad
            .handle(&rtt_request(0x1234, RTT_REQUEST_CONNECT_TIME))
            .unwrap();
        assert_eq!(
            resp.unwrap(),
            vec![0x00, 0x20, 0x00, 0x00, 0x06, 0x01, 0x34, 0x12, 0x00, 0x00]
        );
    }

    #[test]
    fn bandwidth_sequence_reports_bytes_and_elapsed_time() {
        let mut ad = AutoDetect::new();
        let t0 = Instant::now();
        assert_eq!(ad.handle_at(&BW_START_PDU, t0).unwrap(), None);

        let mut payload = vec![
            0x00, 0x10, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x02, 0x00, 0x64, 0x00,
        ];
        payload.resize(12 + 100, 0);
        assert_eq!(
            ad.handle_at(&payload, t0 + Duration::from_millis(10))
                .unwrap(),
            None
        );

        let resp = ad
            .handle_at(&bw_stop_pdu(), t0 + Duration::from_millis(40))
            .unwrap()
            .expect("stop needs a response");
        let mut expected = vec![0x00, 0x20, 0x00, 0x00, 0x0e, 0x01, 0x00, 0x00, 0x03, 0x00];
        expected.extend_from_slice(&40u32.to_le_bytes());
        // Each counts its payloadLength and its 8 bytes of header fields.
        expected.extend_from_slice(&((100u32 + 8) + (0x3fc0 + 8)).to_le_bytes());
        assert_eq!(resp, expected);
    }

    #[test]
    fn stop_without_start_still_answers_with_a_nonzero_time() {
        let mut ad = AutoDetect::new();
        let resp = ad
            .handle_at(&bw_stop_pdu(), Instant::now())
            .unwrap()
            .unwrap();
        let time_delta = u32::from_le_bytes([resp[10], resp[11], resp[12], resp[13]]);
        assert_eq!(time_delta, 1);
    }

    #[test]
    fn continuous_stop_uses_the_continuous_response_type() {
        let mut ad = AutoDetect::new();
        let resp = ad
            .handle(&rtt_request(3, BW_STOP_CONTINUOUS))
            .unwrap()
            .unwrap();
        assert_eq!(
            u16::from_le_bytes([resp[8], resp[9]]),
            BW_RESULTS_CONTINUOUS
        );
    }

    /// A continuous measurement's result is per-frame detail, at trace: grd
    /// measures around every frame of 10 KiB or more, about 40 a second at
    /// 4K, each one a line in the card's Details while it was at debug
    /// (release review 2026-11-06, P-02). The connect-time one runs once a
    /// login and stays at debug.
    #[test]
    fn a_continuous_result_is_logged_at_trace_and_a_connect_time_one_at_debug() {
        crate::test_log::install();
        let t0 = Instant::now();
        let mut ad = AutoDetect::new();
        for (start, stop) in [
            (BW_START_CONTINUOUS, BW_STOP_CONTINUOUS),
            (BW_START_TUNNEL, BW_STOP_TUNNEL),
        ] {
            ad.handle_at(&rtt_request(1, start), t0).unwrap();
            ad.received(10_000);
            let answer = ad
                .handle_at(&rtt_request(1, stop), t0 + Duration::from_millis(5))
                .unwrap();
            assert!(answer.is_some(), "a stop is answered");
        }
        assert_eq!(
            crate::test_log::records_above_trace(),
            [],
            "nothing above trace for a result that is not the connect-time one"
        );
        assert!(
            crate::test_log::records().iter().any(|(level, text)| {
                *level == log::Level::Trace && text.starts_with("[autodetect] bandwidth results:")
            }),
            "the result is still written, at trace"
        );

        ad.handle_at(&BW_START_PDU, t0).unwrap();
        ad.handle_at(&bw_stop_pdu(), t0 + Duration::from_millis(40))
            .unwrap();
        assert_eq!(
            crate::test_log::records_above_trace(),
            [(
                log::Level::Debug,
                "[autodetect] bandwidth results: 16328 bytes in 40 ms".to_owned()
            )],
            "the connect-time result at debug"
        );
    }

    /// An RDP_NETCHAR_RESULT (MS-RDPBCGR 2.2.14.1.5), hand-built: its
    /// header, headerLength counting the fields, then each field.
    fn netchar_request(seq: u16, request_type: u16, fields: &[u32]) -> Vec<u8> {
        let header_len = u8::try_from(6 + 4 * fields.len()).unwrap();
        let mut pdu = vec![0x00, 0x10, 0x00, 0x00, header_len, 0x00];
        pdu.extend_from_slice(&seq.to_le_bytes());
        pdu.extend_from_slice(&request_type.to_le_bytes());
        for field in fields {
            pdu.extend_from_slice(&field.to_le_bytes());
        }
        pdu
    }

    #[test]
    fn netchar_results_need_no_answer_and_are_kept() {
        // The fields each type carries, in order (2.2.14.1.5); the third as
        // grd sent it on testhost after a 1 s stall (the spike of 2026-11-04).
        let cases = [
            (
                NETCHAR_RESULT_BASE_RTT_AVG_RTT,
                vec![12, 40],
                NetworkCharacteristics {
                    base_rtt_ms: Some(12),
                    bandwidth_kbps: None,
                    average_rtt_ms: 40,
                },
            ),
            (
                NETCHAR_RESULT_BANDWIDTH_AVG_RTT,
                vec![121_320, 41],
                NetworkCharacteristics {
                    base_rtt_ms: None,
                    bandwidth_kbps: Some(121_320),
                    average_rtt_ms: 41,
                },
            ),
            (
                NETCHAR_RESULT_ALL,
                vec![950, 121_320, 950],
                NetworkCharacteristics {
                    base_rtt_ms: Some(950),
                    bandwidth_kbps: Some(121_320),
                    average_rtt_ms: 950,
                },
            ),
        ];
        for (request_type, fields, expected) in cases {
            let mut ad = asked_once();
            assert_eq!(ad.network(), None, "nothing before a result");
            assert_eq!(ad.network_results(), 0);
            assert_eq!(
                ad.handle(&netchar_request(1, request_type, &fields))
                    .unwrap(),
                None
            );
            assert_eq!(ad.network(), Some(expected));
            assert_eq!(ad.network_results(), 1, "one result counted");
        }
    }

    /// A detector whose server has asked for one round trip, so that its
    /// results are measurements.
    fn asked_once() -> AutoDetect {
        let mut ad = AutoDetect::new();
        ad.handle(&rtt_request(0, RTT_REQUEST_CONNECT_TIME))
            .unwrap();
        ad
    }

    /// A Windows server's first result comes before its first request and
    /// says a round trip of 5 ms and 10,000 kbit/s whatever the link is:
    /// over one with 120 ms added it said so and stood for 16 s, until the
    /// first result after a request, whose lowest was 133 ms (measured
    /// 2026-11-17, SC-18 of docs/audit/2026-11-16-server-compatibility.md).
    /// The server has timed nothing with this client by then, so it is no
    /// measurement and is not kept.
    #[test]
    fn a_result_before_the_logins_first_request_is_no_measurement() {
        let mut ad = AutoDetect::new();
        assert_eq!(
            ad.handle(&netchar_request(0, NETCHAR_RESULT_ALL, &[5, 10_000, 5]))
                .unwrap(),
            None
        );
        assert_eq!((ad.network(), ad.network_results()), (None, 0));
        assert_eq!(
            ad.seen(),
            NetworkSeen::default(),
            "nothing to tell a frontend"
        );
        ad.handle(&rtt_request(1, RTT_REQUEST_CONTINUOUS)).unwrap();
        ad.handle(&netchar_request(
            2,
            NETCHAR_RESULT_BASE_RTT_AVG_RTT,
            &[133, 11],
        ))
        .unwrap();
        assert_eq!(ad.network_results(), 1, "the first after a request");
        assert_eq!(ad.network().map(|n| n.round_trip_ms()), Some(133));
    }

    /// The round trip a result says: its average, or its lowest where the
    /// server's average is below that, which by 2.2.14.1.5's own meanings
    /// (the lowest detected, the current average) no average of the
    /// measurements is. A Windows server's starts from 5 ms and moves a
    /// fraction a measurement: 11 and then 21 where its lowest said 133 and
    /// 122 (the same measurement). gnome-remote-desktop's average is its
    /// last half second's, at or above its lowest.
    #[test]
    fn a_results_round_trip_is_its_average_or_its_lowest_where_that_is_more() {
        let result = |base_rtt_ms, average_rtt_ms| NetworkCharacteristics {
            base_rtt_ms,
            bandwidth_kbps: None,
            average_rtt_ms,
        };
        assert_eq!(result(Some(3), 41).round_trip_ms(), 41);
        assert_eq!(result(Some(950), 950).round_trip_ms(), 950);
        assert_eq!(result(None, 41).round_trip_ms(), 41, "no lowest sent");
        assert_eq!(result(Some(133), 11).round_trip_ms(), 133);
        assert_eq!(result(Some(122), 21).round_trip_ms(), 122);
    }

    #[test]
    fn every_round_trip_request_is_counted_so_a_measuring_server_is_seen() {
        // docs/design/2026-11-04-monitor.md: grd keeps asking while what it
        // measures does not come back, so requests with no result are a
        // stall toward it, seen live.
        let mut ad = AutoDetect::new();
        assert_eq!(ad.rtt_requests(), 0);
        ad.handle(&rtt_request(1, RTT_REQUEST_CONNECT_TIME))
            .unwrap();
        ad.handle(&rtt_request(2, RTT_REQUEST_CONTINUOUS)).unwrap();
        assert_eq!(ad.rtt_requests(), 2, "both kinds");
        ad.handle(&netchar_request(3, NETCHAR_RESULT_ALL, &[1, 2, 3]))
            .unwrap();
        ad.handle(&BW_START_PDU).unwrap();
        assert_eq!(ad.rtt_requests(), 2, "no other request counts");
    }

    /// gnome-remote-desktop asks on a clock of its own, every 70 or 700 ms
    /// whether or not anything else is sent, so on a still desktop request
    /// follows request. A Windows server asks only as it paints: each
    /// request inside a bandwidth measurement, after that measurement's
    /// start and before its pictures, so between two of its requests there
    /// is always something else (measured 2026-11-17, SC-18 of
    /// docs/audit/2026-11-16-server-compatibility.md: five requests in 127 s
    /// of an idle desktop, 99.7 s between two of them). Only the first is a
    /// cadence a silence can be judged against.
    #[test]
    fn a_request_straight_after_another_is_counted_as_asked_unprompted() {
        let unprompted = |ad: &AutoDetect| ad.seen().rtt_requests_unprompted;
        let rtt = |ad: &mut AutoDetect, seq| {
            ad.handle(&rtt_request(seq, RTT_REQUEST_CONTINUOUS))
                .unwrap();
        };
        let result = |ad: &mut AutoDetect, seq| {
            ad.handle(&netchar_request(seq, NETCHAR_RESULT_ALL, &[1, 2, 3]))
                .unwrap();
        };
        let mut ad = AutoDetect::new();
        rtt(&mut ad, 1);
        assert_eq!(unprompted(&ad), 0, "the first follows nothing");
        rtt(&mut ad, 2);
        assert_eq!(unprompted(&ad), 1);
        // A result between two requests is the measuring's own word.
        result(&mut ad, 3);
        rtt(&mut ad, 4);
        assert_eq!(unprompted(&ad), 2);
        // A picture between them, on another channel: not counted, and the
        // next after it is.
        ad.received(1608);
        rtt(&mut ad, 5);
        assert_eq!(unprompted(&ad), 2);
        rtt(&mut ad, 6);
        assert_eq!(unprompted(&ad), 3);
        // Windows: start, result, request, pictures, stop, over and over.
        for seq in 7..12 {
            ad.handle(&BW_START_PDU).unwrap();
            result(&mut ad, seq);
            rtt(&mut ad, seq);
            ad.received(3216);
            ad.handle(&bw_stop_pdu()).unwrap();
        }
        assert_eq!(unprompted(&ad), 3, "none of a painting server's");
        assert_eq!(ad.rtt_requests(), 10, "each still a request");
        // A message channel PDU that is no request is something else too.
        rtt(&mut ad, 12);
        ad.received(8);
        rtt(&mut ad, 13);
        assert_eq!(unprompted(&ad), 3);
    }

    /// A Heartbeat PDU as a Windows 11 server sends it (captured 2026-11-17
    /// off the lab's guest): SEC_HEARTBEAT, then reserved, a period of 1 s,
    /// a warning after 8 missed and a reconnect after 12 more.
    const HEARTBEAT_PDU: [u8; 8] = [0x00, 0x40, 0x00, 0x00, 0x00, 0x01, 0x08, 0x0c];

    #[test]
    fn a_heartbeat_is_read_with_its_period_and_counts() {
        assert!(is_heartbeat(&HEARTBEAT_PDU));
        assert!(!is_request(&HEARTBEAT_PDU));
        assert!(!is_heartbeat(&BW_START_PDU));
        assert!(!is_heartbeat(&HEARTBEAT_PDU[..3]), "no security header");
        let beat = parse_heartbeat(&HEARTBEAT_PDU).unwrap();
        assert_eq!(
            beat,
            Heartbeat {
                period_s: 1,
                warn_after: 8,
                reconnect_after: 12
            }
        );
        // A warning after 8 missed, a reconnect after 12 more (2.2.16.1).
        assert_eq!((beat.warn_ms(), beat.reconnect_ms()), (8_000, 20_000));
        let slowest = Heartbeat {
            period_s: 255,
            warn_after: 255,
            reconnect_after: 255,
        };
        assert_eq!(slowest.reconnect_ms(), 255 * 510 * 1000);
        for cut in 4..8 {
            let err = parse_heartbeat(&HEARTBEAT_PDU[..cut]).unwrap_err();
            assert!(err.to_string().contains("Heartbeat PDU"), "{err}");
        }
        let err = parse_heartbeat(&BW_START_PDU).unwrap_err();
        assert!(err.to_string().contains("SEC_HEARTBEAT"), "{err}");
    }

    /// The heartbeats a session has heard are counted and the latest kept,
    /// for a frontend that takes missed ones for a lost connection; and a
    /// heartbeat between two requests is something else from the server.
    #[test]
    fn heartbeats_are_counted_and_the_latest_kept() {
        let mut ad = AutoDetect::new();
        assert_eq!((ad.seen().heartbeats, ad.seen().heartbeat), (0, None));
        ad.heartbeat(&HEARTBEAT_PDU).unwrap();
        let mut slower = HEARTBEAT_PDU;
        slower[5] = 5;
        ad.heartbeat(&slower).unwrap();
        assert_eq!(ad.seen().heartbeats, 2);
        assert_eq!(ad.seen().heartbeat.map(|b| b.period_s), Some(5));
        assert!(ad.heartbeat(&HEARTBEAT_PDU[..6]).is_err());
        assert_eq!(ad.seen().heartbeats, 2, "a cut one is none");
        ad.handle(&rtt_request(1, RTT_REQUEST_CONTINUOUS)).unwrap();
        ad.heartbeat(&HEARTBEAT_PDU).unwrap();
        ad.handle(&rtt_request(2, RTT_REQUEST_CONTINUOUS)).unwrap();
        assert_eq!(ad.seen().rtt_requests_unprompted, 0);
    }

    #[test]
    fn every_result_is_counted_so_a_fresh_one_is_told_from_the_last() {
        // docs/design/2026-11-04-typing-modes.md: the same round trip twice is
        // two reports, which the page's Automatic counts toward a calm network.
        let mut ad = asked_once();
        for n in 1..=3 {
            ad.handle(&netchar_request(n, NETCHAR_RESULT_ALL, &[1, 2, 3]))
                .unwrap();
            assert_eq!(ad.network_results(), u64::from(n));
        }
        // Neither a result cut short nor another request counts.
        let _ = ad.handle(&netchar_request(4, NETCHAR_RESULT_ALL, &[1]));
        ad.handle(&rtt_request(5, RTT_REQUEST_CONTINUOUS)).unwrap();
        assert_eq!(ad.network_results(), 3);
    }

    #[test]
    fn a_netchar_result_cut_short_is_an_error_and_the_last_one_stands() {
        let mut ad = asked_once();
        ad.handle(&netchar_request(1, NETCHAR_RESULT_ALL, &[1, 2, 3]))
            .unwrap();
        let mut one_byte_short = netchar_request(2, NETCHAR_RESULT_BASE_RTT_AVG_RTT, &[4, 5]);
        one_byte_short.pop();
        for short in [
            netchar_request(2, NETCHAR_RESULT_ALL, &[]),
            netchar_request(2, NETCHAR_RESULT_ALL, &[4, 5]),
            netchar_request(2, NETCHAR_RESULT_BANDWIDTH_AVG_RTT, &[4]),
            one_byte_short,
        ] {
            let err = ad.handle(&short).unwrap_err();
            assert!(
                err.to_string()
                    .contains("Network Characteristics Result 0x08"),
                "{err}"
            );
            assert_eq!(ad.network().map(|n| n.average_rtt_ms), Some(3));
        }
    }

    // ── characterization ────────────────────────────────────────────────

    use proptest::prelude::*;

    /// RDP_BW_PAYLOAD / RDP_BW_STOP with a payloadLength (2.2.14.1.3, 2.2.14.1.4).
    fn payload_request(seq: u16, request_type: u16, payload_len: u16) -> Vec<u8> {
        let mut pdu = vec![0x00, 0x10, 0x00, 0x00, 0x08, 0x00];
        pdu.extend_from_slice(&seq.to_le_bytes());
        pdu.extend_from_slice(&request_type.to_le_bytes());
        pdu.extend_from_slice(&payload_len.to_le_bytes());
        pdu.resize(12 + usize::from(payload_len), 0xAA);
        pdu
    }

    /// Encode a parsed request back to the wire; the parser must invert it.
    fn encode(request: &Request) -> Vec<u8> {
        match *request {
            Request::RttMeasure { seq, connect_time } => rtt_request(
                seq,
                if connect_time {
                    RTT_REQUEST_CONNECT_TIME
                } else {
                    RTT_REQUEST_CONTINUOUS
                },
            ),
            Request::BwStart { seq, continuous } => rtt_request(
                seq,
                if continuous {
                    BW_START_CONTINUOUS
                } else {
                    BW_START_CONNECT_TIME
                },
            ),
            Request::BwPayload { seq, payload_len } => {
                payload_request(seq, BW_PAYLOAD, payload_len)
            }
            Request::BwStop {
                seq,
                connect_time: true,
                payload_len,
            } => payload_request(seq, BW_STOP_CONNECT_TIME, payload_len),
            Request::BwStop {
                seq,
                connect_time: false,
                ..
            } => rtt_request(seq, BW_STOP_CONTINUOUS),
            Request::NetCharResult { seq, network } => match network {
                NetworkCharacteristics {
                    base_rtt_ms: Some(base),
                    bandwidth_kbps: Some(bandwidth),
                    average_rtt_ms,
                } => netchar_request(seq, NETCHAR_RESULT_ALL, &[base, bandwidth, average_rtt_ms]),
                NetworkCharacteristics {
                    base_rtt_ms: Some(base),
                    bandwidth_kbps: None,
                    average_rtt_ms,
                } => netchar_request(
                    seq,
                    NETCHAR_RESULT_BASE_RTT_AVG_RTT,
                    &[base, average_rtt_ms],
                ),
                NetworkCharacteristics {
                    base_rtt_ms: None,
                    bandwidth_kbps: Some(bandwidth),
                    average_rtt_ms,
                } => netchar_request(
                    seq,
                    NETCHAR_RESULT_BANDWIDTH_AVG_RTT,
                    &[bandwidth, average_rtt_ms],
                ),
                // No type carries the average alone: the strategy makes none.
                NetworkCharacteristics {
                    base_rtt_ms: None,
                    bandwidth_kbps: None,
                    ..
                } => unreachable!("no Network Characteristics Result has the average alone"),
            },
            Request::Unknown { seq, request_type } => rtt_request(seq, request_type),
        }
    }

    /// Every request type `parse_request` reads as something other than
    /// `Unknown`; the response types are not requests and parse as unknown.
    const KNOWN_TYPES: [u16; 12] = [
        RTT_REQUEST_CONTINUOUS,
        RTT_REQUEST_CONNECT_TIME,
        BW_START_CONTINUOUS,
        BW_START_TUNNEL,
        BW_START_CONNECT_TIME,
        BW_PAYLOAD,
        BW_STOP_CONNECT_TIME,
        BW_STOP_CONTINUOUS,
        BW_STOP_TUNNEL,
        NETCHAR_RESULT_BASE_RTT_AVG_RTT,
        NETCHAR_RESULT_BANDWIDTH_AVG_RTT,
        NETCHAR_RESULT_ALL,
    ];

    fn request_strategy() -> impl Strategy<Value = Request> {
        let seq = any::<u16>();
        prop_oneof![
            (seq, any::<bool>())
                .prop_map(|(seq, connect_time)| Request::RttMeasure { seq, connect_time }),
            (seq, any::<bool>()).prop_map(|(seq, continuous)| Request::BwStart { seq, continuous }),
            (seq, 0u16..64).prop_map(|(seq, payload_len)| Request::BwPayload { seq, payload_len }),
            (seq, 0u16..64).prop_map(|(seq, payload_len)| Request::BwStop {
                seq,
                connect_time: true,
                payload_len
            }),
            seq.prop_map(|seq| Request::BwStop {
                seq,
                connect_time: false,
                payload_len: 0
            }),
            (
                seq,
                prop_oneof![
                    (any::<u32>(), any::<u32>(), any::<u32>()).prop_map(|(b, w, a)| (
                        Some(b),
                        Some(w),
                        a
                    )),
                    (any::<u32>(), any::<u32>()).prop_map(|(b, a)| (Some(b), None, a)),
                    (any::<u32>(), any::<u32>()).prop_map(|(w, a)| (None, Some(w), a)),
                ]
            )
                .prop_map(|(seq, (base_rtt_ms, bandwidth_kbps, average_rtt_ms))| {
                    Request::NetCharResult {
                        seq,
                        network: NetworkCharacteristics {
                            base_rtt_ms,
                            bandwidth_kbps,
                            average_rtt_ms,
                        },
                    }
                }),
            (seq, any::<u16>())
                .prop_filter("a defined request type", |(_, t)| !KNOWN_TYPES.contains(t))
                .prop_map(|(seq, request_type)| Request::Unknown { seq, request_type }),
        ]
    }

    /// The captured and hand-built request PDUs, for mutation tests.
    fn valid_pdus() -> Vec<Vec<u8>> {
        vec![
            BW_START_PDU.to_vec(),
            bw_stop_pdu(),
            rtt_request(7, RTT_REQUEST_CONNECT_TIME),
            rtt_request(8, RTT_REQUEST_CONTINUOUS),
            rtt_request(3, BW_STOP_CONTINUOUS),
            netchar_request(1, NETCHAR_RESULT_ALL, &[5, 121_320, 7]),
            payload_request(2, BW_PAYLOAD, 100),
        ]
    }

    #[test]
    fn default_and_new_start_without_a_measurement() {
        let ad = AutoDetect::default();
        assert!(ad.bw_started.is_none());
        assert_eq!(ad.bw_bytes, 0);
        assert_eq!(format!("{ad:?}"), format!("{:?}", AutoDetect::new()));
    }

    #[test]
    fn the_security_flag_is_tested_as_a_bit_not_a_value() {
        assert!(is_request(&[0x08, 0x10, 0x00, 0x00]), "with SEC_ENCRYPT");
        assert!(!is_request(&[0x00, 0x20, 0x00, 0x00]), "the response flag");
        assert!(!is_request(&[0x00, 0x10, 0x00]));
    }

    #[test]
    fn bw_start_of_every_kind_resets_the_byte_count() {
        for t in [BW_START_CONTINUOUS, BW_START_TUNNEL, BW_START_CONNECT_TIME] {
            let mut ad = AutoDetect::new();
            ad.bw_bytes = 99;
            assert_eq!(
                parse_request(&rtt_request(1, t)).unwrap(),
                Request::BwStart {
                    seq: 1,
                    continuous: t == BW_START_CONTINUOUS
                }
            );
            assert_eq!(ad.handle(&rtt_request(1, t)).unwrap(), None);
            assert!(ad.bw_started.is_some());
            assert_eq!(ad.bw_bytes, 0);
        }
    }

    #[test]
    fn payload_before_start_is_still_counted() {
        let mut ad = AutoDetect::new();
        assert_eq!(ad.handle(&payload_request(1, BW_PAYLOAD, 5)).unwrap(), None);
        // Its payloadLength and its 8 bytes of header fields (3.2.5.14).
        assert_eq!(ad.bw_bytes, 5 + 8);
        assert!(ad.bw_started.is_none());
    }

    #[test]
    fn byte_count_saturates_instead_of_wrapping() {
        let mut ad = AutoDetect::new();
        ad.bw_bytes = u32::MAX - 1;
        ad.handle(&payload_request(1, BW_PAYLOAD, 7)).unwrap();
        assert_eq!(ad.bw_bytes, u32::MAX);
        let resp = ad
            .handle_at(&rtt_request(1, BW_STOP_TUNNEL), Instant::now())
            .unwrap()
            .unwrap();
        assert_eq!(&resp[14..18], &u32::MAX.to_le_bytes());
    }

    #[test]
    fn stop_consumes_the_start_so_a_second_stop_reports_one_millisecond() {
        let mut ad = AutoDetect::new();
        let t0 = Instant::now();
        ad.handle_at(&BW_START_PDU, t0).unwrap();
        let first = ad
            .handle_at(&bw_stop_pdu(), t0 + Duration::from_millis(5))
            .unwrap()
            .unwrap();
        assert_eq!(&first[10..14], &5u32.to_le_bytes());
        assert!(ad.bw_started.is_none());
        let second = ad
            .handle_at(&bw_stop_pdu(), t0 + Duration::from_millis(500))
            .unwrap()
            .unwrap();
        assert_eq!(&second[10..14], &1u32.to_le_bytes());
        // CL-34 (inventory 2026-10-17): a stop ends its measurement, so the
        // second reports only its own payload and header fields (3.2.5.14).
        // This assertion used to pin the first measurement's bytes carried
        // into the second.
        assert_eq!(
            &second[14..18],
            &(0x3fc0u32 + 8).to_le_bytes(),
            "a stop's byte count starts afresh"
        );
    }

    #[test]
    fn elapsed_time_is_truncated_to_whole_milliseconds() {
        let mut ad = AutoDetect::new();
        let t0 = Instant::now();
        ad.handle_at(&BW_START_PDU, t0).unwrap();
        let resp = ad
            .handle_at(&bw_stop_pdu(), t0 + Duration::from_micros(2999))
            .unwrap()
            .unwrap();
        assert_eq!(&resp[10..14], &2u32.to_le_bytes());
    }

    #[test]
    fn unknown_request_types_are_ignored_and_parse_as_unknown() {
        let mut ad = AutoDetect::new();
        for t in [0x0000u16, 0x0004, 0x0840 | 1, 0xffff] {
            assert_eq!(
                parse_request(&rtt_request(9, t)).unwrap(),
                Request::Unknown {
                    seq: 9,
                    request_type: t
                }
            );
            assert_eq!(ad.handle(&rtt_request(9, t)).unwrap(), None);
        }
    }

    #[test]
    fn handle_reports_parse_errors() {
        let mut ad = AutoDetect::new();
        assert!(matches!(ad.handle(&[0; 5]), Err(RdpError::Protocol(_))));
        assert!(matches!(
            ad.handle(&rtt_request(1, BW_PAYLOAD)),
            Err(RdpError::Protocol(_))
        ));
    }

    #[test]
    fn payload_length_needs_both_the_header_length_and_the_bytes() {
        // headerLength=8 but the PDU is 10 bytes: no payloadLength.
        let mut short = payload_request(1, BW_PAYLOAD, 0);
        short.truncate(10);
        assert!(parse_request(&short).is_err());
        // headerLength=6 with 12 bytes: still no payloadLength.
        let mut six = payload_request(1, BW_PAYLOAD, 0);
        six[4] = 6;
        assert!(parse_request(&six).is_err());
        // The declared payload is not required to be present.
        assert_eq!(
            parse_request(&payload_request(1, BW_PAYLOAD, 0x3fc0)[..12]).unwrap(),
            Request::BwPayload {
                seq: 1,
                payload_len: 0x3fc0
            }
        );
    }

    #[test]
    fn response_builders_have_the_wire_layout() {
        assert_eq!(
            build_rtt_response(0xBEEF),
            [0x00, 0x20, 0x00, 0x00, 0x06, 0x01, 0xEF, 0xBE, 0x00, 0x00]
        );
        let mut expected = vec![0x00, 0x20, 0x00, 0x00, 0x0e, 0x01, 0x01, 0x00, 0x0b, 0x00];
        expected.extend_from_slice(&0x1234_5678u32.to_le_bytes());
        expected.extend_from_slice(&0xdead_beefu32.to_le_bytes());
        assert_eq!(
            build_bw_results(1, false, 0x1234_5678, 0xdead_beef),
            expected
        );
        assert_eq!(
            build_bw_results(1, true, 0, 0)[8..10],
            BW_RESULTS_CONNECT_TIME.to_le_bytes()
        );
    }

    proptest! {
        /// Arbitrary bytes are a heartbeat or an error, never a panic, and
        /// a heartbeat built from any three bytes reads back as them.
        #[test]
        fn heartbeats_parse_or_are_refused(
            bytes in proptest::collection::vec(any::<u8>(), 0..16),
            fields in any::<[u8; 3]>(),
        ) {
            let _ = parse_heartbeat(&bytes);
            let pdu = [0x00, 0x40, 0, 0, 0, fields[0], fields[1], fields[2]];
            prop_assert_eq!(
                parse_heartbeat(&pdu).unwrap(),
                Heartbeat { period_s: fields[0], warn_after: fields[1], reconnect_after: fields[2] }
            );
        }

        #[test]
        fn requests_round_trip_through_encode_and_parse(request in request_strategy()) {
            let pdu = encode(&request);
            prop_assert!(is_request(&pdu));
            prop_assert_eq!(parse_request(&pdu).unwrap(), request);
        }

        #[test]
        fn responses_carry_the_flag_type_id_and_sequence(
            seq in any::<u16>(),
            connect_time in any::<bool>(),
            ms in any::<u32>(),
            bytes in any::<u32>(),
        ) {
            for resp in [build_rtt_response(seq), build_bw_results(seq, connect_time, ms, bytes)] {
                prop_assert_eq!(u16::from_le_bytes([resp[0], resp[1]]), SEC_AUTODETECT_RSP);
                prop_assert!(!is_request(&resp));
                prop_assert_eq!(resp[5], TYPE_ID_RESPONSE);
                prop_assert_eq!(u16::from_le_bytes([resp[6], resp[7]]), seq);
                prop_assert_eq!(resp.len(), usize::from(resp[4]) + 4);
            }
        }

        #[test]
        fn rtt_and_stop_answers_echo_the_request_sequence(
            seq in any::<u16>(),
            connect_time in any::<bool>(),
        ) {
            let mut ad = AutoDetect::new();
            let rtt = ad.handle(&encode(&Request::RttMeasure { seq, connect_time })).unwrap();
            prop_assert_eq!(rtt, Some(build_rtt_response(seq)));
            let stop = ad
                .handle(&encode(&Request::BwStop { seq, connect_time, payload_len: 0 }))
                .unwrap()
                .unwrap();
            prop_assert_eq!(u16::from_le_bytes([stop[6], stop[7]]), seq);
            prop_assert_eq!(&stop[10..14], &1u32.to_le_bytes(), "no start: 1 ms");
        }

        #[test]
        fn arbitrary_bytes_never_panic_and_the_answer_is_bounded(
            data in proptest::collection::vec(any::<u8>(), 0..40),
        ) {
            let mut ad = AutoDetect::new();
            if let Ok(Some(resp)) = ad.handle(&data) {
                prop_assert!(resp.len() <= 18);
            }
            if data.len() < MIN_REQUEST_LEN {
                prop_assert!(parse_request(&data).is_err());
            }
        }

        #[test]
        fn one_flipped_byte_in_a_valid_pdu_never_panics(
            which in 0usize..7,
            index in 0usize..16,
            value in any::<u8>(),
        ) {
            let mut p = valid_pdus()[which].clone();
            let index = index % p.len();
            p[index] = value;
            let mut ad = AutoDetect::new();
            if let Ok(Some(resp)) = ad.handle(&p) {
                prop_assert!(resp.len() <= 18);
            }
        }
    }

    #[test]
    fn every_valid_pdu_truncated_at_every_offset_never_panics() {
        for p in valid_pdus() {
            for n in 0..=p.len() {
                let mut ad = AutoDetect::new();
                let result = ad.handle(&p[..n]);
                if n < MIN_REQUEST_LEN {
                    assert!(result.is_err(), "{n} bytes");
                }
            }
        }
    }

    #[test]
    fn header_length_and_payload_length_off_by_one_and_at_maximum_never_panic() {
        for header_len in [0u8, 5, 6, 7, 8, 9, 0xff] {
            for payload_len in [0u16, 1, 0x3fbf, 0x3fc1, u16::MAX] {
                let mut p = payload_request(1, BW_STOP_CONNECT_TIME, 0);
                p[4] = header_len;
                p[10..12].copy_from_slice(&payload_len.to_le_bytes());
                let mut ad = AutoDetect::new();
                if let Ok(Some(resp)) = ad.handle(&p) {
                    // Its payloadLength and 8 bytes of header fields.
                    assert_eq!(&resp[14..18], &(u32::from(payload_len) + 8).to_le_bytes());
                }
            }
        }
    }
}
