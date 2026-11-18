//! A recording of everything a server sent in a session, for the test
//! suite's replays (`docs/design/2026-11-17-the-test-suite.md`).
//!
//! Where [`gfx_capture`](crate::gfx_capture) keeps the graphics channel's
//! messages for the decoders, this keeps the whole stream, as the
//! [`Transport`] handed it to core: each read's bytes with the millisecond
//! it returned, the moment TLS began, and a connection after another where
//! a redirect made a second. [`Recording`] is the transport that takes it;
//! it reads nothing and changes nothing. Played back byte for byte behind a
//! Connection Confirm that selects plain TLS ([`plain_tls_confirm`]), with
//! the CredSSP messages left out ([`credssp_len`]), it is the same session
//! again, to remo and to any other client that asks for the same static
//! channels.
//!
//! **A recording holds everything the server sent**: the remote screen, its
//! sound, a redirect's one-time credential, a clipboard if one was shared.
//! It holds nothing the client sent, so no password. It is made only by a
//! harness built with the `testing` feature, written for its owner alone,
//! and never committed: `recordings/` in the checkout, which git ignores,
//! is the place for one.
//!
//! The file: [`MAGIC`], then records, each a kind (a byte), a millisecond
//! (a `u32` in little endian, 0 where the kind has none), a length (the
//! same) and that many bytes.

use crate::client::Clock;
use crate::error::RdpError;
use crate::protocol::Transport;
use async_trait::async_trait;
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

/// The first bytes of a recording. The digit is the format's version.
pub const MAGIC: &[u8] = b"remo-session-capture 1\n";

/// The most one record is taken to hold: well past any one read core makes
/// (a TPKT body is under 64 KiB), so a length past it is a file that is no
/// recording.
const MAX_RECORD: usize = 16 * 1024 * 1024;

const KIND_META: u8 = 1;
const KIND_CONNECTION: u8 = 2;
const KIND_TLS: u8 = 3;
const KIND_RECV: u8 = 4;

/// PROTOCOL_SSL, RDP_NEG_RSP's selectedProtocol for TLS without CredSSP
/// (MS-RDPBCGR 2.2.1.2.1).
const PROTOCOL_SSL: u32 = 1;

/// One thing a recording holds.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Record<'a> {
    /// What the recording was made of and with, as `key=value` lines: the
    /// server, the scene, the desktop's size, the options the login had.
    Meta(&'a str),
    /// A connection begins: the first of a recording, and each a redirect
    /// made after it.
    Connection,
    /// TLS began here: what came before is the X.224 Connection Confirm,
    /// what comes after was inside it.
    Tls {
        /// When, on the recording's clock.
        millis: u32,
    },
    /// Bytes the server sent, as one read of the transport returned them.
    Recv {
        /// When the read returned.
        millis: u32,
        /// What it returned.
        bytes: &'a [u8],
    },
}

// By hand: what a server sent is the remote screen, so a record says how
// much it holds and never what.
impl fmt::Debug for Record<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Record::Meta(text) => write!(f, "Meta({} bytes)", text.len()),
            Record::Connection => f.write_str("Connection"),
            Record::Tls { millis } => write!(f, "Tls at {millis} ms"),
            Record::Recv { millis, bytes } => {
                write!(f, "Recv of {} bytes at {millis} ms", bytes.len())
            }
        }
    }
}

/// Start a recording in `out`.
pub fn begin(out: &mut Vec<u8>) {
    out.extend_from_slice(MAGIC);
}

/// Add one record to a recording begun with [`begin`]. One too long for the
/// length field is left out; no read of a transport's is.
pub fn append(out: &mut Vec<u8>, record: Record<'_>) {
    let (kind, millis, payload) = match record {
        Record::Meta(text) => (KIND_META, 0, text.as_bytes()),
        Record::Connection => (KIND_CONNECTION, 0, &[][..]),
        Record::Tls { millis } => (KIND_TLS, millis, &[][..]),
        Record::Recv { millis, bytes } => (KIND_RECV, millis, bytes),
    };
    let Ok(len) = u32::try_from(payload.len()) else {
        return;
    };
    out.push(kind);
    out.extend_from_slice(&millis.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(payload);
}

/// The records of a recording, in order, or why the file is not one. The
/// reason names the offset, the kind and the lengths, never the bytes.
pub fn records(file: &[u8]) -> Result<Vec<Record<'_>>, String> {
    let Some(mut rest) = file.strip_prefix(MAGIC) else {
        return Err("not a session recording: the file does not begin with its magic".to_owned());
    };
    let mut found = Vec::new();
    while !rest.is_empty() {
        let offset = file.len() - rest.len();
        let at = format!("record {} at offset {offset}", found.len());
        let Some((head, after)) = rest.split_first_chunk::<9>() else {
            return Err(format!(
                "{at}: {} bytes where its kind, time and length should be",
                rest.len()
            ));
        };
        let kind = head[0];
        let millis = u32::from_le_bytes([head[1], head[2], head[3], head[4]]);
        let len = u32::from_le_bytes([head[5], head[6], head[7], head[8]]) as usize;
        if len > MAX_RECORD || len > after.len() {
            return Err(format!(
                "{at}: a length of {len} with {} bytes after it",
                after.len()
            ));
        }
        let (payload, after) = after.split_at(len);
        found.push(match kind {
            KIND_META => Record::Meta(
                std::str::from_utf8(payload)
                    .map_err(|_| format!("{at}: {len} bytes of meta that are not UTF-8"))?,
            ),
            KIND_CONNECTION | KIND_TLS if len != 0 => {
                return Err(format!(
                    "{at}: kind {kind} with {len} bytes, which holds none"
                ));
            }
            KIND_CONNECTION => Record::Connection,
            KIND_TLS => Record::Tls { millis },
            KIND_RECV => Record::Recv {
                millis,
                bytes: payload,
            },
            _ => {
                return Err(format!(
                    "{at}: kind {kind}, which this version does not know"
                ))
            }
        });
        rest = after;
    }
    Ok(found)
}

/// One connection of a recording: what its server sent before TLS and
/// after it.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Connection<'a> {
    /// What came before TLS: the X.224 Connection Confirm.
    pub before_tls: Vec<u8>,
    /// Whether TLS began. A connection that never got that far has nothing
    /// to replay.
    pub tls: bool,
    /// What came inside TLS, each read with its millisecond.
    pub after_tls: Vec<(u32, &'a [u8])>,
}

impl fmt::Debug for Connection<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Connection: {} bytes before TLS, {} reads after",
            self.before_tls.len(),
            self.after_tls.len()
        )
    }
}

/// A recording as a replay reads it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Session<'a> {
    /// The `key=value` lines of its meta records, in order.
    pub meta: Vec<(&'a str, &'a str)>,
    /// Its connections, in order.
    pub connections: Vec<Connection<'a>>,
}

impl<'a> Session<'a> {
    /// The value of the last meta line named `key`.
    pub fn meta(&self, key: &str) -> Option<&'a str> {
        self.meta
            .iter()
            .rev()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| *v)
    }
}

/// A recording's meta and connections, or why the file is not one.
pub fn session(file: &[u8]) -> Result<Session<'_>, String> {
    let mut session = Session::default();
    for (i, record) in records(file)?.into_iter().enumerate() {
        match record {
            Record::Meta(text) => {
                for line in text.lines().filter(|l| !l.is_empty()) {
                    let Some(pair) = line.split_once('=') else {
                        return Err(format!("record {i}: a meta line without `=`"));
                    };
                    session.meta.push(pair);
                }
            }
            Record::Connection => session.connections.push(Connection::default()),
            Record::Tls { .. } | Record::Recv { .. } => {
                let Some(connection) = session.connections.last_mut() else {
                    return Err(format!(
                        "record {i}: {record:?} before any connection began"
                    ));
                };
                match record {
                    Record::Tls { .. } if connection.tls => {
                        return Err(format!("record {i}: TLS began twice in one connection"));
                    }
                    Record::Tls { .. } => connection.tls = true,
                    Record::Recv { millis, bytes } if connection.tls => {
                        connection.after_tls.push((millis, bytes));
                    }
                    Record::Recv { bytes, .. } => connection.before_tls.extend_from_slice(bytes),
                    Record::Meta(_) | Record::Connection => {}
                }
            }
        }
    }
    Ok(session)
}

/// How many bytes of a sign-in `stream`, a connection's bytes after TLS,
/// begins with, which a replay leaves out: CredSSP's ([`credssp_len`]), or
/// on a redirected login that selected it, RDSTLS's ([`rdstls_len`]). The
/// two cannot both be there, and neither can be taken for the other or for
/// what follows: a TSRequest begins 0x30, an RDSTLS PDU 0x01 and TPKT 0x03.
///
/// # Errors
///
/// What [`credssp_len`] refuses.
pub fn sign_in_len(stream: &[u8]) -> Result<usize, String> {
    match credssp_len(stream)? {
        0 => Ok(rdstls_len(stream)),
        credssp => Ok(credssp),
    }
}

/// How many bytes of RDSTLS `stream`, a connection's bytes after TLS,
/// begins with: the server's Capabilities PDU (MS-RDPBCGR 2.2.17.1) and,
/// after the client's request, its Authentication Response (2.2.17.4), as
/// core's own login reads them. gnome-remote-desktop signs a redirected
/// client in so. A replay leaves them out as it leaves CredSSP out: the
/// password they answer was the day's. None where the stream begins with
/// anything else.
pub fn rdstls_len(stream: &[u8]) -> usize {
    use crate::protocol::rdstls::{AuthResponse, Capabilities, CAPABILITIES_LEN, RESPONSE_LEN};
    let capabilities = stream
        .get(..CAPABILITIES_LEN)
        .is_some_and(|pdu| Capabilities::parse(pdu).is_ok());
    if !capabilities {
        return 0;
    }
    let response = stream
        .get(CAPABILITIES_LEN..CAPABILITIES_LEN + RESPONSE_LEN)
        .is_some_and(|pdu| AuthResponse::parse(pdu).is_ok());
    CAPABILITIES_LEN + if response { RESPONSE_LEN } else { 0 }
}

/// How many bytes of CredSSP `stream`, a connection's bytes after TLS,
/// begins with: its TSRequests, each a DER SEQUENCE (MS-CSSP 2.2.1), which
/// a replay leaves out, since their proofs bind the keys of the day. What
/// follows is TPKT, whose first byte is 3, so the two tell themselves
/// apart; a stream that selected no CredSSP begins with none.
///
/// # Errors
///
/// A SEQUENCE whose length is not definite, runs past the stream or does
/// not fit: said by its offset.
pub fn credssp_len(stream: &[u8]) -> Result<usize, String> {
    const SEQUENCE: u8 = 0x30;
    let mut at = 0usize;
    while stream.get(at) == Some(&SEQUENCE) {
        let cut = || format!("the CredSSP message at offset {at} is cut short");
        let first = *stream.get(at + 1).ok_or_else(cut)?;
        let (header, len) = if first < 0x80 {
            (2, usize::from(first))
        } else {
            let octets = usize::from(first & 0x7F);
            if octets == 0 || octets > 4 {
                return Err(format!(
                    "the CredSSP message at offset {at} has a length of {octets} octets"
                ));
            }
            let digits = stream.get(at + 2..at + 2 + octets).ok_or_else(cut)?;
            let len = digits
                .iter()
                .fold(0usize, |len, &b| (len << 8) | usize::from(b));
            (2 + octets, len)
        };
        let end = at
            .checked_add(header)
            .and_then(|end| end.checked_add(len))
            .filter(|&end| end <= stream.len())
            .ok_or_else(cut)?;
        at = end;
    }
    Ok(at)
}

/// `confirm`, a recorded X.224 Connection Confirm with its RDP Negotiation
/// Response (MS-RDPBCGR 2.2.1.2, 2.2.1.2.1), selecting TLS without CredSSP
/// whatever the server selected: the confirm a replay answers with. The
/// response's flags stay as the server set them.
///
/// # Errors
///
/// Anything but a TPKT of 19 bytes holding a Connection Confirm and a
/// negotiation response of 8: a server that refused, or answered without
/// one, was never recorded past this point.
pub fn plain_tls_confirm(confirm: &[u8]) -> Result<Vec<u8>, String> {
    // TPKT (4), the X.224 Connection Confirm (7), RDP_NEG_RSP (8).
    const LEN: usize = 19;
    const CONFIRM: u8 = 0xD0;
    const TYPE_RDP_NEG_RSP: u8 = 0x02;
    let shape = confirm.len() == LEN
        && confirm.starts_with(&[0x03, 0x00, 0x00, 0x13])
        && confirm.get(5).is_some_and(|code| code & 0xF0 == CONFIRM)
        && confirm.get(11) == Some(&TYPE_RDP_NEG_RSP)
        && confirm.get(13..15) == Some(&[0x08, 0x00]);
    if !shape {
        return Err(format!(
            "the {} bytes before TLS are no Connection Confirm with a negotiation response",
            confirm.len()
        ));
    }
    let mut plain = confirm.to_vec();
    plain.truncate(15);
    plain.extend_from_slice(&PROTOCOL_SSL.to_le_bytes());
    Ok(plain)
}

/// The length of the PDU `stream` begins with, a server's bytes after
/// CredSSP: a TPKT's (RFC 1006 section 6, its length in octets 3 and 4) or
/// a fast-path update's (MS-RDPBCGR 2.2.9.1.2, its length in one or two
/// octets after the header). `None` while `stream` is too short to say.
///
/// # Errors
///
/// A length smaller than its own header.
pub fn pdu_len(stream: &[u8]) -> Result<Option<usize>, String> {
    let Some(&first) = stream.first() else {
        return Ok(None);
    };
    let (header, len) = if first == 0x03 {
        let Some(len) = stream.get(2..4) else {
            return Ok(None);
        };
        (4, usize::from(u16::from_be_bytes([len[0], len[1]])))
    } else {
        match (stream.get(1), stream.get(2)) {
            (None, _) => return Ok(None),
            (Some(&one), _) if one & 0x80 == 0 => (2, usize::from(one)),
            (Some(_), None) => return Ok(None),
            (Some(&one), Some(&two)) => (3, (usize::from(one & 0x7F) << 8) | usize::from(two)),
        }
    };
    if len < header {
        return Err(format!(
            "a PDU of {len} bytes, less than its own header of {header}"
        ));
    }
    Ok(Some(len))
}

/// A transport that keeps what its server sends, in a recording begun with
/// [`begin`]: a [`Record::Connection`] as it is made, each read's bytes as
/// the read returns, and TLS's beginning. Sends, the close and every error
/// pass through untouched and unrecorded.
pub struct Recording<T> {
    inner: T,
    into: Rc<RefCell<Vec<u8>>>,
    clock: Clock,
}

impl<T> Recording<T> {
    /// Record `inner` into `into`, timing by `clock`, which only has to be
    /// monotonic: a recording's times are told apart, not told.
    pub fn new(inner: T, into: Rc<RefCell<Vec<u8>>>, clock: Clock) -> Self {
        append(&mut into.borrow_mut(), Record::Connection);
        Recording { inner, into, clock }
    }

    fn millis(&self) -> u32 {
        u32::try_from((self.clock)().as_millis()).unwrap_or(u32::MAX)
    }
}

#[async_trait(?Send)]
impl<T: Transport> Transport for Recording<T> {
    async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
        self.inner.send(data).await
    }

    async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
        let bytes = self.inner.recv_exact(n).await?;
        let millis = self.millis();
        append(
            &mut self.into.borrow_mut(),
            Record::Recv {
                millis,
                bytes: &bytes,
            },
        );
        Ok(bytes)
    }

    async fn close(&mut self) {
        self.inner.close().await;
    }

    async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
        let key = self.inner.start_tls().await?;
        let millis = self.millis();
        append(&mut self.into.borrow_mut(), Record::Tls { millis });
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{block_on, connection_confirm, Scripted, FAKE_PUB_KEY};
    use proptest::prelude::*;
    use std::cell::Cell;
    use std::time::Duration;

    fn file(list: &[Record<'_>]) -> Vec<u8> {
        let mut out = Vec::new();
        begin(&mut out);
        for record in list {
            append(&mut out, *record);
        }
        out
    }

    #[test]
    fn a_recording_gives_back_its_records_in_order() {
        let list = [
            Record::Meta("server=test\nwidth=1280\n"),
            Record::Connection,
            Record::Recv {
                millis: 3,
                bytes: b"confirm",
            },
            Record::Tls { millis: 9 },
            Record::Recv {
                millis: 4_000_000_000,
                bytes: b"",
            },
        ];
        assert_eq!(records(&file(&list)).unwrap(), list);
        assert_eq!(records(MAGIC).unwrap(), []);
    }

    #[test]
    fn a_file_that_is_no_recording_is_refused_by_what_is_wrong_with_it() {
        assert!(records(b"remo-gfx-capture 1\n")
            .unwrap_err()
            .contains("magic"));
        let mut cut = MAGIC.to_vec();
        cut.extend_from_slice(&[KIND_RECV, 0, 0]);
        assert_eq!(
            records(&cut).unwrap_err(),
            format!(
                "record 0 at offset {}: 3 bytes where its kind, time and length should be",
                MAGIC.len()
            )
        );
        let mut short = file(&[Record::Connection]);
        short.push(KIND_RECV);
        short.extend_from_slice(&[0; 4]);
        short.extend_from_slice(&5u32.to_le_bytes());
        short.extend_from_slice(b"four");
        assert!(records(&short)
            .unwrap_err()
            .ends_with("a length of 5 with 4 bytes after it"));
        let mut unknown = MAGIC.to_vec();
        unknown.extend_from_slice(&[9, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(records(&unknown).unwrap_err().contains("kind 9"));
        let mut held = MAGIC.to_vec();
        held.extend_from_slice(&[KIND_TLS, 0, 0, 0, 0, 1, 0, 0, 0, 7]);
        assert!(records(&held).unwrap_err().contains("which holds none"));
        let mut meta = MAGIC.to_vec();
        meta.extend_from_slice(&[KIND_META, 0, 0, 0, 0, 1, 0, 0, 0, 0xFF]);
        assert!(records(&meta).unwrap_err().contains("not UTF-8"));
    }

    /// What a record holds is the remote screen: its `Debug`, and so every
    /// error made of one, says how much and never what.
    #[test]
    fn a_records_debug_names_lengths_and_never_bytes() {
        let said = format!(
            "{:?} {:?}",
            Record::Recv {
                millis: 7,
                bytes: b"SECRETSCREEN"
            },
            Record::Meta("server=SECRETNAME")
        );
        assert_eq!(said, "Recv of 12 bytes at 7 ms Meta(17 bytes)");
        let made = file(&[Record::Recv {
            millis: 1,
            bytes: b"SECRETSCREEN",
        }]);
        assert!(!session(&made).unwrap_err().contains("SECRET"));
    }

    #[test]
    fn a_session_is_its_meta_and_its_connections() {
        let made = file(&[
            Record::Meta("server=one\nscene=rest\n"),
            Record::Connection,
            Record::Recv {
                millis: 1,
                bytes: &[3, 0],
            },
            Record::Recv {
                millis: 2,
                bytes: &[0, 19],
            },
            Record::Tls { millis: 5 },
            Record::Recv {
                millis: 6,
                bytes: b"first",
            },
            Record::Meta("scene=moved"),
            Record::Connection,
            Record::Tls { millis: 90 },
            Record::Recv {
                millis: 91,
                bytes: b"second",
            },
            Record::Connection,
        ]);
        let read = session(&made).unwrap();
        assert_eq!(
            read.meta,
            [("server", "one"), ("scene", "rest"), ("scene", "moved")]
        );
        assert_eq!(
            (read.meta("scene"), read.meta("none")),
            (Some("moved"), None)
        );
        assert_eq!(read.connections.len(), 3);
        assert_eq!(read.connections[0].before_tls, [3, 0, 0, 19]);
        assert_eq!(read.connections[0].after_tls, [(6, &b"first"[..])]);
        assert_eq!(read.connections[1].after_tls, [(91, &b"second"[..])]);
        assert!(!read.connections[2].tls && read.connections[2].after_tls.is_empty());

        let orphan = file(&[Record::Tls { millis: 1 }]);
        assert!(session(&orphan)
            .unwrap_err()
            .contains("before any connection"));
        let twice = file(&[
            Record::Connection,
            Record::Tls { millis: 1 },
            Record::Tls { millis: 2 },
        ]);
        assert!(session(&twice).unwrap_err().contains("TLS began twice"));
        let bare = file(&[Record::Meta("no equals sign")]);
        assert!(session(&bare).unwrap_err().contains("without `=`"));
    }

    /// A redirected login that selected RDSTLS begins with the server's two
    /// RDSTLS PDUs (MS-RDPBCGR 2.2.17.1 and 2.2.17.4), which a replay
    /// leaves out as it leaves CredSSP out. Read by core's own reading of
    /// them, so what is no such PDU is none.
    #[test]
    fn a_connections_rdstls_sign_in_is_measured_and_nothing_else_is_taken_for_one() {
        use crate::protocol::rdstls::{AuthResponse, Capabilities};
        let capabilities = Capabilities {
            supported_versions: 0x0003,
        }
        .build();
        let response = AuthResponse { result_code: 0 }.build();
        let tpkt = [0x03, 0x00, 0x00, 0x04];
        let stream = [&capabilities[..], &response[..], &tpkt[..]].concat();
        assert_eq!(rdstls_len(&stream), 18);
        assert_eq!(sign_in_len(&stream), Ok(18));
        // The capabilities alone, where the connection went no further.
        assert_eq!(rdstls_len(&capabilities), 8);
        assert_eq!(rdstls_len(&[&capabilities[..], &tpkt[..]].concat()), 8);
        // A refusal is a response all the same.
        let refused = AuthResponse { result_code: 5 }.build();
        assert_eq!(rdstls_len(&[&capabilities[..], &refused[..]].concat()), 18);
        // Neither TPKT, nor a fast-path PDU, nor CredSSP, nor nothing.
        assert_eq!(rdstls_len(&tpkt), 0);
        assert_eq!(rdstls_len(&[0x00, 0x05, 1, 2, 3]), 0);
        assert_eq!(rdstls_len(&[0x30, 0x03, 1, 2, 3]), 0);
        assert_eq!(rdstls_len(&[]), 0);
        assert_eq!(rdstls_len(&capabilities[..7]), 0);
        assert_eq!(sign_in_len(&tpkt), Ok(0));
        // CredSSP's own length is the sign-in's where that is what there is.
        assert_eq!(sign_in_len(&[0x30, 0x02, 1, 2, 0x03, 0x00]), Ok(4));
    }

    #[test]
    fn credssp_is_the_der_sequences_a_stream_begins_with() {
        // Three TSRequests in DER's three length forms, then a TPKT.
        let mut stream = vec![0x30, 0x03, 1, 2, 3];
        stream.extend_from_slice(&[0x30, 0x81, 0x02, 9, 9]);
        stream.extend_from_slice(&[0x30, 0x82, 0x01, 0x00]);
        stream.extend_from_slice(&[7; 256]);
        let credssp = stream.len();
        stream.extend_from_slice(&[0x03, 0x00, 0x00, 0x04]);
        assert_eq!(credssp_len(&stream), Ok(credssp));
        assert_eq!(credssp_len(&[0x03, 0x00, 0x00, 0x04]), Ok(0), "none");
        assert_eq!(credssp_len(&[]), Ok(0));
        // A length's own octets are not the next message: 0x30 0x82 0x03
        // 0x30 is one message of 816 bytes, cut short here.
        assert!(credssp_len(&[0x30, 0x82, 0x03, 0x30, 1, 2])
            .unwrap_err()
            .contains("offset 0 is cut short"));
        assert!(credssp_len(&[0x30]).unwrap_err().contains("cut short"));
        assert!(credssp_len(&[0x30, 0x80, 0, 0])
            .unwrap_err()
            .contains("a length of 0 octets"));
        assert!(credssp_len(&[0x30, 0x85, 1, 1, 1, 1, 1])
            .unwrap_err()
            .contains("a length of 5 octets"));
    }

    #[test]
    fn a_replays_confirm_selects_plain_tls_and_keeps_the_flags() {
        const PROTOCOL_HYBRID: u32 = 2;
        let mut recorded = connection_confirm(Some(PROTOCOL_HYBRID));
        // EXTENDED_CLIENT_DATA_SUPPORTED | DYNVC_GFX_PROTOCOL_SUPPORTED.
        recorded[12] = 0x03;
        let plain = plain_tls_confirm(&recorded).unwrap();
        let mut expected = connection_confirm(Some(PROTOCOL_SSL));
        expected[12] = 0x03;
        assert_eq!(plain, expected);
        assert_eq!(plain_tls_confirm(&plain).unwrap(), plain, "already plain");

        for wrong in [
            connection_confirm(None),
            recorded[..18].to_vec(),
            {
                // RDP_NEG_FAILURE.
                let mut failure = recorded.clone();
                failure[11] = 0x03;
                failure
            },
            vec![],
        ] {
            assert!(plain_tls_confirm(&wrong)
                .unwrap_err()
                .contains("no Connection Confirm"));
        }
    }

    #[test]
    fn a_pdus_length_is_its_tpkts_or_its_fast_path_headers() {
        assert_eq!(pdu_len(&[0x03, 0x00, 0x01, 0x02, 9]), Ok(Some(258)));
        assert_eq!(pdu_len(&[0x03, 0x00, 0x01]), Ok(None));
        assert_eq!(pdu_len(&[]), Ok(None));
        // Fast-path: a length of one octet, and of two.
        assert_eq!(pdu_len(&[0x00, 0x7F]), Ok(Some(127)));
        assert_eq!(pdu_len(&[0x80, 0x81, 0x02]), Ok(Some(258)));
        assert_eq!(pdu_len(&[0x00, 0x81]), Ok(None));
        assert_eq!(pdu_len(&[0x00]), Ok(None));
        assert!(pdu_len(&[0x03, 0x00, 0x00, 0x03])
            .unwrap_err()
            .contains("less than"));
        assert!(pdu_len(&[0x00, 0x01]).unwrap_err().contains("less than"));
    }

    #[test]
    fn a_recording_transport_keeps_each_read_with_its_time_and_where_tls_began() {
        let now = Rc::new(Cell::new(0u64));
        let clock: Clock = {
            let now = Rc::clone(&now);
            Rc::new(move || Duration::from_millis(now.get()))
        };
        let into = Rc::new(RefCell::new(Vec::new()));
        begin(&mut into.borrow_mut());
        append(&mut into.borrow_mut(), Record::Meta("server=test"));
        let mut transport = Recording::new(
            Scripted::new(b"confirmINSIDE").hung_up(),
            Rc::clone(&into),
            clock,
        );
        block_on(async {
            now.set(5);
            assert_eq!(transport.recv_exact(7).await.unwrap(), b"confirm");
            transport.send(b"what the client says").await.unwrap();
            now.set(40);
            assert_eq!(transport.start_tls().await.unwrap(), FAKE_PUB_KEY);
            now.set(41);
            assert_eq!(transport.recv_exact(2).await.unwrap(), b"IN");
            now.set(90);
            assert_eq!(transport.recv_exact(4).await.unwrap(), b"SIDE");
            // A read that fails is nothing the server sent.
            assert!(transport.recv_exact(1).await.is_err());
            transport.close().await;
        });
        let made = into.borrow();
        assert_eq!(
            records(&made).unwrap(),
            [
                Record::Meta("server=test"),
                Record::Connection,
                Record::Recv {
                    millis: 5,
                    bytes: b"confirm"
                },
                Record::Tls { millis: 40 },
                Record::Recv {
                    millis: 41,
                    bytes: b"IN"
                },
                Record::Recv {
                    millis: 90,
                    bytes: b"SIDE"
                },
            ]
        );
        let read = session(&made).unwrap();
        assert_eq!(read.connections[0].before_tls, b"confirm");
        assert_eq!(
            read.connections[0].after_tls,
            [(41, &b"IN"[..]), (90, &b"SIDE"[..])]
        );
        // Nothing the client sent is in it.
        assert!(!made.windows(6).any(|w| w == b"client"));
    }

    fn any_record() -> impl Strategy<Value = (u8, u32, Vec<u8>)> {
        (
            1u8..=4,
            any::<u32>(),
            proptest::collection::vec(any::<u8>(), 0..200),
        )
    }

    proptest! {
        #[test]
        fn any_records_round_trip(list in proptest::collection::vec(any_record(), 0..16)) {
            let texts: Vec<String> = list.iter().map(|(_, _, b)| String::from_utf8_lossy(b).into_owned()).collect();
            let made: Vec<Record<'_>> = list.iter().zip(&texts).map(|((kind, millis, bytes), text)| match kind {
                1 => Record::Meta(text),
                2 => Record::Connection,
                3 => Record::Tls { millis: *millis },
                _ => Record::Recv { millis: *millis, bytes },
            }).collect();
            let written = file(&made);
            let read = records(&written).unwrap();
            prop_assert_eq!(read, made);
        }

        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..600), with_magic in any::<bool>()) {
            let mut made = if with_magic { MAGIC.to_vec() } else { Vec::new() };
            made.extend_from_slice(&bytes);
            let _ = records(&made);
            let _ = session(&made);
            let _ = plain_tls_confirm(&bytes);
            // A length a stream claims is never read past the stream.
            if let Ok(len) = credssp_len(&bytes) {
                prop_assert!(len <= bytes.len());
            }
            if let Ok(len) = sign_in_len(&bytes) {
                prop_assert!(len <= bytes.len());
            }
            prop_assert!(rdstls_len(&bytes) <= bytes.len());
            if let Ok(Some(len)) = pdu_len(&bytes) {
                prop_assert!(len >= 2);
            }
        }
    }
}
