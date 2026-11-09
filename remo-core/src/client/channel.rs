//! Static virtual channel plumbing (MS-RDPBCGR 2.2.6.1, 3.1.5.2): how a
//! channel's messages are cut into CHANNEL_PDU_HEADER chunks on the way out
//! and put back together on the way in.

use std::num::NonZeroUsize;

/// CHANNEL_PDU_HEADER flags (MS-RDPBCGR 2.2.6.1.1).
pub(super) const CHANNEL_FLAG_FIRST: u32 = 0x01;
pub(super) const CHANNEL_FLAG_LAST: u32 = 0x02;
pub(super) const CHANNEL_FLAG_SHOW_PROTOCOL: u32 = 0x10;
/// CHANNEL_PACKET_COMPRESSED (2.2.6.1.1): the chunk's data is MPPC
/// bulk-compressed (RFC 2118), which this client never offers.
pub(super) const CHANNEL_PACKET_COMPRESSED: u32 = 0x0020_0000;

/// The most static channel data this client puts in one chunk:
/// CHANNEL_CHUNK_LENGTH, 1,600 bytes, which every server takes. MS-RDPBCGR
/// 3.1.5.2.1 makes it the limit when either side leaves VCChunkSize out,
/// and 2.2.7.1.10 holds a server's VCChunkSize to at least it. grd
/// advertises 16,256, but FreeRDP 3.30 ended its cliprdr thread on a client
/// chunk over 1,600 (FreeRDP issue #13102, fixed in 3.31.0), and the
/// smaller chunk costs nothing here.
pub(crate) const CHANNEL_CHUNK_LENGTH: NonZeroUsize = match NonZeroUsize::new(1_600) {
    Some(n) => n,
    None => unreachable!(),
};

/// Cut `payload`, one static virtual channel message, into the chunks that
/// carry it (MS-RDPBCGR 3.1.5.2.1): each a CHANNEL_PDU_HEADER (2.2.6.1.1)
/// with the whole message's length, then at most `chunk_len` bytes of it.
/// FIRST goes on the first chunk and LAST on the last, both on a message
/// that fits one; SHOW_PROTOCOL on every chunk of a chunked message, as
/// 3.1.5.2.1 requires, and on a single one when `show_protocol` asks for
/// it.
///
/// The one writer of that header. The client always passes
/// [`CHANNEL_CHUNK_LENGTH`]; the length is a parameter so that the scripted
/// server can replay grd's 16,256-byte chunks with the same code.
///
/// The chunks go out back to back: `Transport::send` commits its bytes in
/// its first poll and never parks (the contract in `protocol/mod.rs`), so a
/// dropped `recv_event` future cannot cut a message in half.
///
/// `None`, with the reason logged, for a message past the header's UINT32
/// length.
pub(crate) fn virtual_channel_chunks(
    payload: &[u8],
    chunk_len: NonZeroUsize,
    show_protocol: bool,
) -> Option<Vec<Vec<u8>>> {
    let Ok(length) = u32::try_from(payload.len()) else {
        log::warn!(
            "[client] channel message of {} bytes is past the channel PDU length, dropped",
            payload.len()
        );
        return None;
    };
    let length = length.to_le_bytes();
    let count = payload.len().div_ceil(chunk_len.get()).max(1);
    let show = if count > 1 || show_protocol {
        CHANNEL_FLAG_SHOW_PROTOCOL
    } else {
        0
    };
    // `chunks` yields nothing for an empty message, which still goes out,
    // as one empty chunk.
    let parts = payload.chunks(chunk_len.get());
    let parts = parts.chain(payload.is_empty().then_some(&[] as &[u8]));
    let chunks = parts
        .enumerate()
        .map(|(i, part)| {
            let mut flags = show;
            if i == 0 {
                flags |= CHANNEL_FLAG_FIRST;
            }
            if i + 1 == count {
                flags |= CHANNEL_FLAG_LAST;
            }
            let mut chunk = Vec::with_capacity(8 + part.len());
            chunk.extend_from_slice(&length);
            chunk.extend_from_slice(&flags.to_le_bytes());
            chunk.extend_from_slice(part);
            chunk
        })
        .collect();
    Some(chunks)
}

/// Largest static virtual channel message rdpsnd or drdynvc can legitimately
/// carry. An RDPSND PDU is bounded by the 16-bit BodySize of its SNDPROLOG
/// header plus the 4-byte header itself (MS-RDPEA 2.2.1) and a DVC PDU by
/// the 1600-byte DVC chunk limit (MS-RDPEDYC 2.2.3.1), so a
/// CHANNEL_PDU_HEADER announcing more is broken or hostile and must not size
/// a reassembly buffer.
pub(super) const MAX_CHANNEL_MESSAGE_LEN: usize = 4 + u16::MAX as usize;

/// One static virtual channel's incoming chunks, put back together into its
/// messages (MS-RDPBCGR 3.1.5.2.2.1).
///
/// A chunk's CHANNEL_PDU_HEADER `length` is the whole message's, so the
/// buffer is sized by it at the FIRST chunk, as the spec has it, and a chain
/// that announces more than a message can hold, or runs past what it
/// announced, is dropped rather than grown without bound. One whose LAST
/// comes short of it is dropped too, so a message is always exactly the
/// length its FIRST announced. A lost chain is one warning: the rest of it
/// is skipped without a word up to its LAST or the next FIRST, where a
/// warning per chunk would be 640 lines for a 10 MB chain in grd's
/// 16,256-byte chunks. `Reassembly` writes that line for every loss but a
/// chain dropped at its FIRST for announcing more than the cap, which it
/// answers as [`Outcome::Dropped`] without a word, so that the channel
/// reading the push says it once, in its own terms.
pub(super) struct Reassembly {
    /// The channel's name, for the log lines.
    channel: &'static str,
    /// The most a message on this channel can hold, and so the most a FIRST
    /// may announce: what the channel's protocol allows, not what a server
    /// says.
    cap: usize,
    state: State,
}

enum State {
    /// Between messages.
    Idle,
    /// A chain whose FIRST announced `total` bytes, `buf` holding those in
    /// so far.
    Assembling { total: usize, buf: Vec<u8> },
    /// The rest of a chain that was dropped with a warning.
    Skipping,
}

impl Reassembly {
    /// Nothing buffered, for the channel called `channel` in the log, whose
    /// messages are at most `cap` bytes: [`MAX_CHANNEL_MESSAGE_LEN`] for
    /// rdpsnd and drdynvc, the clipboard's own for cliprdr.
    pub(super) fn new(channel: &'static str, cap: usize) -> Self {
        Reassembly {
            channel,
            cap,
            state: State::Idle,
        }
    }

    /// Whether a chain is open: its FIRST has come and its end, a message or
    /// a loss, not yet. What completes it began before any message this
    /// endpoint sends now, which is how cliprdr tells that a chain begun by
    /// the chunk that cut another answers no request the loss sends.
    pub(super) fn assembling(&self) -> bool {
        matches!(self.state, State::Assembling { .. })
    }

    /// The cap for the next FIRST, for a channel whose largest message
    /// depends on what it awaits: cliprdr's follows its requests in flight,
    /// by the rule
    /// [`CliprdrHandler::expected_cap`](crate::protocol::cliprdr::handler::CliprdrHandler::expected_cap)
    /// states.
    ///
    /// A chain already open is never held to a cap lowered under it: it was
    /// admitted under the cap in force at its FIRST, its buffer is already
    /// that size, and it is finished whatever the cap says now, since the
    /// cap is read at a FIRST and nowhere else. A FIRST that cuts it is held
    /// to the cap set last.
    pub(super) fn set_cap(&mut self, cap: usize) {
        self.cap = cap;
    }

    /// Take one chunk, a CHANNEL_PDU_HEADER and the data behind it, and say
    /// what it came to.
    pub(super) fn push(&mut self, chunk: &[u8]) -> Pushed {
        let channel = self.channel;
        let mut cut = false;
        let Some(([l0, l1, l2, l3, f0, f1, f2, f3], data)) = chunk.split_first_chunk::<8>() else {
            log::warn!("[{channel}] channel data too short: {} bytes", chunk.len());
            return Pushed {
                cut,
                outcome: Outcome::Partial,
            };
        };
        let announced = u32::from_le_bytes([*l0, *l1, *l2, *l3]);
        let flags = u32::from_le_bytes([*f0, *f1, *f2, *f3]);
        let last = flags & CHANNEL_FLAG_LAST != 0;
        // A chain that ends here leaves nothing to skip.
        let dropped = if last { State::Idle } else { State::Skipping };

        // MPPC data (2.2.6.1.1) cannot be read: this client never sets
        // INFO_COMPRESSION, so a conforming server never sends it, and
        // joined as plain it reached the channel as its message. Dropped
        // with its chain under one warning, as the share data and fast-path
        // readers drop theirs (audit 2026-10-22).
        if flags & CHANNEL_PACKET_COMPRESSED != 0 {
            log::warn!(
                "[{channel}] a chunk of {} bytes is bulk-compressed, which this client never offered, dropped",
                data.len()
            );
            // Lost here: the chain it ended, and the message it began.
            cut = matches!(self.state, State::Assembling { .. }) || flags & CHANNEL_FLAG_FIRST != 0;
            self.state = dropped;
            return Pushed {
                cut,
                outcome: Outcome::Partial,
            };
        }

        if flags & CHANNEL_FLAG_FIRST != 0 {
            // MS-RDPBCGR 3.1.5.2.1 has a channel's chunks sent in order, so
            // an open chain's LAST is not coming after another FIRST.
            if let State::Assembling { total, buf } = &self.state {
                log::warn!(
                    "[{channel}] a FIRST came before the LAST of a {total}-byte chain, {} bytes in, which is dropped",
                    buf.len()
                );
                cut = true;
            }
            // A usize that cannot hold the u32 is past any cap anyway.
            let total = usize::try_from(announced).unwrap_or(usize::MAX);
            if total > self.cap {
                // Said by the channel that reads the push, in its own terms,
                // which for the clipboard are the text's size against its
                // cap: a line here as well would be two for one chain.
                self.state = dropped;
                let lead = data.first_chunk::<2>().map(|b| u16::from_le_bytes(*b));
                return Pushed {
                    cut,
                    outcome: Outcome::Dropped { announced, lead },
                };
            }
            self.state = State::Assembling {
                total,
                buf: Vec::with_capacity(total),
            };
        }

        let (next, outcome) = match std::mem::replace(&mut self.state, State::Idle) {
            State::Idle => {
                // A chunk with neither FIRST nor LAST "is from the middle of
                // a sequence" (MS-RDPBCGR 2.2.6.1.1), and the endpoint makes
                // its buffer at the first chunk (3.1.5.2.2.1); this is the
                // endpoint, and a middle or last chunk with no first has
                // nothing to join. 3.1.5.2.2 also says flagless data with no
                // start chunk before it "can be dispatched" as it is. That
                // reading is not taken: FreeRDP's sender puts FIRST on the
                // first chunk of every message (`freerdp_channel_send`), and
                // taking it would hand each later chunk of a chain whose
                // FIRST was lost, as `wait_for_fontmap` drops channel data
                // that comes before the login's FontMap, to the channel as a
                // message of its own. The rest of such a chain is skipped
                // under this one warning, as a chain dropped at its FIRST is.
                log::warn!(
                    "[{channel}] a chunk of {} bytes came with no FIRST before it, dropped",
                    data.len()
                );
                (dropped, Outcome::Partial)
            }
            State::Skipping => {
                log::trace!(
                    "[{channel}] {} bytes of a dropped chain skipped",
                    data.len()
                );
                (dropped, Outcome::Partial)
            }
            State::Assembling { total, mut buf } => {
                let held = buf.len() + data.len();
                if held > total {
                    log::warn!(
                        "[{channel}] fragment chain exceeds the announced {total} bytes (buffered {} + {} bytes), dropped",
                        buf.len(),
                        data.len()
                    );
                    cut = true;
                    (dropped, Outcome::Partial)
                } else if last && held < total {
                    // 3.1.5.2.2.1 sizes the message by totalLength, so a
                    // chain that ends short of it lost chunks on the way.
                    log::warn!(
                        "[{channel}] a LAST ended a {total}-byte chain {held} bytes in, which is dropped"
                    );
                    cut = true;
                    (State::Idle, Outcome::Partial)
                } else {
                    buf.extend_from_slice(data);
                    if last {
                        (State::Idle, Outcome::Message(buf))
                    } else {
                        (State::Assembling { total, buf }, Outcome::Partial)
                    }
                }
            }
        };
        self.state = next;
        Pushed { cut, outcome }
    }
}

/// What one chunk came to: whether it ended a chain without its message,
/// and what became of the chunk itself.
///
/// Two answers, not one, because one chunk can give both: a single-chunk
/// message that arrives while a chain is open ends that chain and is a
/// message of its own, and reporting only the cut would lose the message.
#[derive(PartialEq, Eq)]
pub(super) struct Pushed {
    /// A chain ended here without its message: the one that was open when
    /// a FIRST came before its LAST, the one this chunk ran past the length
    /// its FIRST announced, or the one this LAST ended short of that length;
    /// or a message this chunk began, bulk-compressed and dropped.
    /// A chain already dropped with a warning
    /// is not reported again. cliprdr's handler ends the request whose
    /// answer this was (docs/design/2026-09-28-clipboard.md, "The
    /// handler"); rdpsnd's forgets a Wave PDU it awaited, which this was;
    /// drdynvc's cannot tell which dynamic channel lost the message, so an
    /// open graphics channel's ZGFX stream is lost, which ends the session
    /// (DEC-REQ-004), and its rdpsnd forgets a Wave it awaited.
    pub(super) cut: bool,
    pub(super) outcome: Outcome,
}

/// What became of one chunk.
#[derive(PartialEq, Eq)]
pub(super) enum Outcome {
    /// It completed this message.
    Message(Vec<u8>),
    /// Nothing complete: it went into an open chain, was skipped, or was
    /// dropped with the chain it broke.
    Partial,
    /// A FIRST that announced more than a message on this channel can hold:
    /// the chain is dropped here, before a byte of it is buffered, and the
    /// rest of it is skipped. The one loss `Reassembly` does not warn of:
    /// the channel reading the push does, in its own terms.
    Dropped {
        /// The CHANNEL_PDU_HEADER `length` it announced.
        announced: u32,
        /// The first two bytes of its data, little-endian, when the FIRST
        /// carried them: a message type for a channel whose messages open
        /// with one (cliprdr's `msgType`, MS-RDPECLIP 2.2.1), so it can say
        /// what it lost (CH-17). Nothing else of the chain is kept.
        lead: Option<u16>,
    },
}

// The Debug impls below are written by hand, and print lengths where the
// bytes are: a channel's data is a clipboard's text as much as a sound, and
// no `{:?}` may print clipboard content (CLAUDE.md, "Working rules"). Each
// type's impl names its fields itself, so a field added later is not
// printed until someone decides it may be.

impl std::fmt::Debug for Reassembly {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reassembly")
            .field("channel", &self.channel)
            .field("cap", &self.cap)
            .field("state", &self.state)
            .finish()
    }
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            State::Idle => f.write_str("Idle"),
            State::Assembling { total, buf } => f
                .debug_struct("Assembling")
                .field("total", total)
                .field("buffered", &buf.len())
                .finish(),
            State::Skipping => f.write_str("Skipping"),
        }
    }
}

impl std::fmt::Debug for Pushed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pushed")
            .field("cut", &self.cut)
            .field("outcome", &self.outcome)
            .finish()
    }
}

impl std::fmt::Debug for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Outcome::Message(message) => write!(f, "Message({} bytes)", message.len()),
            Outcome::Partial => f.write_str("Partial"),
            Outcome::Dropped { announced, lead } => f
                .debug_struct("Dropped")
                .field("announced", announced)
                .field("lead", lead)
                .finish(),
        }
    }
}

impl Pushed {
    /// The message this chunk completed, for a channel that has nothing to
    /// do about a lost one.
    pub(super) fn message(self) -> Option<Vec<u8>> {
        match self.outcome {
            Outcome::Message(message) => Some(message),
            Outcome::Partial | Outcome::Dropped { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::num::NonZeroUsize;

    /// A chunk as it arrives: CHANNEL_PDU_HEADER (MS-RDPBCGR 2.2.6.1.1), then
    /// the data.
    fn chunk(announced: u32, flags: u32, data: &[u8]) -> Vec<u8> {
        let mut out = announced.to_le_bytes().to_vec();
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    const FIRST: u32 = CHANNEL_FLAG_FIRST;
    const LAST: u32 = CHANNEL_FLAG_LAST;

    /// The warnings logged since the capture was installed.
    fn warnings() -> Vec<String> {
        crate::test_log::records()
            .into_iter()
            .filter(|(level, _)| *level == log::Level::Warn)
            .map(|(_, msg)| msg)
            .collect()
    }

    /// How many bytes the reassembly holds, and how many it has room for.
    fn held(r: &Reassembly) -> (usize, usize) {
        match &r.state {
            State::Assembling { buf, .. } => (buf.len(), buf.capacity()),
            State::Idle | State::Skipping => (0, 0),
        }
    }

    /// Moved from the session's tests, which read the channel's buffer
    /// fields: a chain that completes hands its buffer out and keeps
    /// nothing, so the next message starts clean.
    #[test]
    fn a_chain_in_chunks_is_one_message_and_leaves_nothing_behind() {
        let mut r = Reassembly::new("drdynvc", MAX_CHANNEL_MESSAGE_LEN);
        assert_eq!(r.push(&chunk(4, FIRST, &[0x50])).message(), None);
        assert_eq!(held(&r), (1, 4), "sized by the announced length");
        assert_eq!(r.push(&chunk(4, 0, &[])).message(), None);
        assert_eq!(
            r.push(&chunk(4, LAST, &[0x00, 0x02, 0x00])).message(),
            Some(vec![0x50, 0x00, 0x02, 0x00])
        );
        assert!(matches!(r.state, State::Idle));
        assert_eq!(
            r.push(&chunk(2, FIRST | LAST, &[7, 8])).message(),
            Some(vec![7, 8]),
            "the next message is read whole"
        );
    }

    /// A chain is open from its FIRST until it ends, as a message or lost,
    /// and no longer: the clipboard's handler goes by this to tell an answer
    /// that began before its request from the request's own
    /// (docs/design/2026-09-28-clipboard.md, "The handler").
    #[test]
    fn a_chain_is_open_from_its_first_until_it_ends() {
        let mut r = Reassembly::new("cliprdr", 16);
        assert!(!r.assembling(), "nothing yet");
        r.push(&chunk(4, FIRST | LAST, &[1; 4]));
        assert!(!r.assembling(), "a message in one chunk");
        r.push(&chunk(4, FIRST, &[1; 2]));
        assert!(r.assembling(), "after its FIRST");
        r.push(&chunk(4, 0, &[1]));
        assert!(r.assembling(), "a middle chunk");
        r.push(&chunk(4, LAST, &[1]));
        assert!(!r.assembling(), "after its LAST");

        r.push(&chunk(4, FIRST, &[1; 2]));
        r.push(&chunk(4, LAST, &[1]));
        assert!(!r.assembling(), "a LAST short of the length");
        r.push(&chunk(4, FIRST, &[1; 2]));
        r.push(&chunk(4, 0, &[1; 3]));
        assert!(!r.assembling(), "run past the length, and skipped");
        r.push(&chunk(4, LAST, &[1]));
        r.push(&chunk(4, FIRST, &[1; 2]));
        r.push(&chunk(2, FIRST | LAST, &[1; 2]));
        assert!(!r.assembling(), "cut by a message in one chunk");
        r.push(&chunk(4, FIRST, &[1; 2]));
        r.push(&chunk(6, FIRST, &[1; 2]));
        assert!(r.assembling(), "cut by the FIRST of another chain");
        r.push(&chunk(17, FIRST, &[1; 2]));
        assert!(!r.assembling(), "dropped at a FIRST over the cap");
        r.push(&chunk(17, 0, &[1; 2]));
        assert!(!r.assembling(), "the rest of it skipped");
    }

    /// Moved from the session's tests: a dropped chain keeps no buffer and
    /// no announced length, so nothing of it outlives the drop.
    #[test]
    fn a_dropped_chain_keeps_nothing() {
        let mut r = Reassembly::new("rdpsnd", MAX_CHANNEL_MESSAGE_LEN);
        assert_eq!(r.push(&chunk(u32::MAX, FIRST, &[0x55; 64])).message(), None);
        assert!(matches!(r.state, State::Skipping));
        let mut r = Reassembly::new("rdpsnd", MAX_CHANNEL_MESSAGE_LEN);
        r.push(&chunk(8, FIRST, &[0x55; 8]));
        assert_eq!(r.push(&chunk(8, 0, &[0x55; 64])).message(), None);
        assert!(matches!(r.state, State::Skipping));
    }

    /// A chain dropped at its FIRST is skipped to its LAST, and the next
    /// message is read; the channel says it, so this says nothing
    /// (`a_first_over_the_cap_is_dropped_without_a_word`).
    #[test]
    fn a_dropped_chain_is_skipped_to_its_end_and_the_next_message_read() {
        crate::test_log::install();
        let mut r = Reassembly::new("rdpsnd", MAX_CHANNEL_MESSAGE_LEN);
        assert_eq!(r.push(&chunk(u32::MAX, FIRST, &[1; 16])).message(), None);
        for _ in 0..5 {
            assert_eq!(r.push(&chunk(u32::MAX, 0, &[1; 16])).message(), None);
        }
        assert_eq!(r.push(&chunk(u32::MAX, LAST, &[1; 16])).message(), None);
        assert_eq!(
            r.push(&chunk(1, FIRST | LAST, &[9])).message(),
            Some(vec![9])
        );
        assert!(warnings().is_empty(), "{:?}", warnings());
    }

    /// A chunk that is neither a FIRST nor part of an open chain has nothing
    /// to join (MS-RDPBCGR 2.2.6.1.1: it is from the middle of a sequence);
    /// it is one warning too, and the chain it came from is skipped to its
    /// end. Why 3.1.5.2.2's "can be dispatched" is not taken is next to the
    /// code.
    /// A chunk whose data is bulk-compressed (CHANNEL_PACKET_COMPRESSED,
    /// MS-RDPBCGR 2.2.6.1.1, MPPC) is dropped with one warning, as the
    /// share data and fast-path readers drop theirs: this client never sets
    /// INFO_COMPRESSION, and joined as plain it handed the channel MPPC
    /// bytes as its message (audit 2026-10-22). Its chain goes with it, its
    /// later chunks skipped. A compressed FIRST is a message lost, so it is
    /// a cut as a chain it ends is: cliprdr ends the request it answered,
    /// rdpsnd the wave it was.
    #[test]
    fn a_compressed_chunk_is_dropped_with_its_chain() {
        crate::test_log::install();
        let compressed = CHANNEL_PACKET_COMPRESSED;
        let mut r = Reassembly::new("cliprdr", MAX_CHANNEL_MESSAGE_LEN);
        assert!(
            r.push(&chunk(4, FIRST | LAST | compressed, &[1; 4])) == pushed(true, Outcome::Partial),
            "a whole message lost"
        );
        assert!(r.push(&chunk(8, FIRST, &[1; 4])) == pushed(false, Outcome::Partial));
        assert!(r.push(&chunk(8, compressed, &[2; 2])) == pushed(true, Outcome::Partial));
        assert!(
            r.push(&chunk(8, LAST | compressed, &[3; 2])) == pushed(false, Outcome::Partial),
            "the rest skipped, not lost again"
        );
        assert!(
            r.push(&chunk(8, FIRST | compressed, &[5; 4])) == pushed(true, Outcome::Partial),
            "a chain lost at its FIRST"
        );
        assert!(
            r.push(&chunk(8, LAST, &[6; 4])) == pushed(false, Outcome::Partial),
            "its rest skipped"
        );
        assert_eq!(
            r.push(&chunk(2, FIRST | LAST, &[4; 2])).message(),
            Some(vec![4; 2])
        );
        assert_eq!(
            warnings(),
            [
                "[cliprdr] a chunk of 4 bytes is bulk-compressed, which this client never offered, dropped",
                "[cliprdr] a chunk of 2 bytes is bulk-compressed, which this client never offered, dropped",
                "[cliprdr] a chunk of 2 bytes is bulk-compressed, which this client never offered, dropped",
                "[cliprdr] a chunk of 4 bytes is bulk-compressed, which this client never offered, dropped",
            ]
        );
    }

    #[test]
    fn chunks_with_no_first_warn_once_per_chain() {
        crate::test_log::install();
        let mut r = Reassembly::new("drdynvc", MAX_CHANNEL_MESSAGE_LEN);
        assert_eq!(r.push(&chunk(8, 0, &[1; 4])).message(), None);
        assert_eq!(r.push(&chunk(8, LAST, &[1; 4])).message(), None);
        assert_eq!(r.push(&chunk(8, LAST, &[1; 4])).message(), None);
        assert_eq!(
            warnings(),
            [
                "[drdynvc] a chunk of 4 bytes came with no FIRST before it, dropped",
                "[drdynvc] a chunk of 4 bytes came with no FIRST before it, dropped",
            ]
        );
    }

    #[test]
    fn a_chunk_shorter_than_its_header_is_dropped_and_the_chain_goes_on() {
        crate::test_log::install();
        let mut r = Reassembly::new("rdpsnd", MAX_CHANNEL_MESSAGE_LEN);
        r.push(&chunk(2, FIRST, &[1]));
        assert_eq!(r.push(&[1, 2, 3, 4, 5, 6, 7]).message(), None);
        assert_eq!(r.push(&chunk(2, LAST, &[2])).message(), Some(vec![1, 2]));
        assert_eq!(warnings(), ["[rdpsnd] channel data too short: 7 bytes"]);
    }

    /// The cap docs/design/2026-09-28-clipboard.md gives cliprdr: 1 MiB of
    /// text, its 8-byte CLIPRDR_HEADER and the 4 uncounted bytes of
    /// MS-RDPECLIP's product note <1>. Written out here because the constant
    /// it is made of belongs to the clipboard module.
    const CLIPRDR_CAP: usize = (1 << 20) + 8 + 4;

    /// Spike A's 100 kB remote copy as grd sent it: a 202,668-byte message in
    /// 13 chunks, 12 of 16,256 bytes and one of 7,596, none with
    /// SHOW_PROTOCOL (docs/design/2026-09-28-clipboard.md, "Sizes").
    fn spike_a_copy() -> (Vec<u8>, Vec<Vec<u8>>) {
        let message: Vec<u8> = (0..202_668u32).map(|i| (i % 251) as u8).collect();
        let parts: Vec<&[u8]> = message.chunks(16_256).collect();
        assert_eq!(parts.len(), 13);
        assert_eq!(parts[12].len(), 7_596);
        let chunks = parts
            .iter()
            .enumerate()
            .map(|(i, part)| {
                let flags = match i {
                    0 => FIRST,
                    12 => LAST,
                    _ => 0,
                };
                chunk(202_668, flags, part)
            })
            .collect();
        (message, chunks)
    }

    /// Each channel has its own cap. rdpsnd's and drdynvc's 65,539 drops
    /// the 100 kB text spike A copied, which the clipboard's cap takes.
    #[test]
    fn the_cap_is_the_channels_own() {
        let (message, chunks) = spike_a_copy();
        let mut rdpsnd = Reassembly::new("rdpsnd", MAX_CHANNEL_MESSAGE_LEN);
        let outcomes: Vec<Pushed> = chunks.iter().map(|c| rdpsnd.push(c)).collect();
        assert!(
            outcomes[0]
                == pushed(
                    false,
                    Outcome::Dropped {
                        announced: 202_668,
                        lead: Some(0x0100)
                    }
                )
        );
        assert!(outcomes[1..]
            .iter()
            .all(|o| *o == pushed(false, Outcome::Partial)));

        let mut cliprdr = Reassembly::new("cliprdr", CLIPRDR_CAP);
        let mut outcomes: Vec<Pushed> = chunks.iter().map(|c| cliprdr.push(c)).collect();
        assert!(outcomes.pop() == Some(pushed(false, Outcome::Message(message))));
        assert!(outcomes
            .iter()
            .all(|o| *o == pushed(false, Outcome::Partial)));
    }

    #[test]
    fn a_chain_at_the_cap_is_read_and_one_past_it_is_dropped() {
        crate::test_log::install();
        let mut r = Reassembly::new("cliprdr", 10);
        assert_eq!(
            r.push(&chunk(10, FIRST | LAST, &[5; 10])).message(),
            Some(vec![5; 10])
        );
        assert!(
            r.push(&chunk(11, FIRST | LAST, &[5; 11]))
                == pushed(
                    false,
                    Outcome::Dropped {
                        announced: 11,
                        lead: Some(0x0505)
                    }
                )
        );
        assert!(warnings().is_empty(), "the channel says it");
    }

    /// The cap follows what the channel awaits, and applies at a FIRST: a
    /// chain admitted under a larger cap is finished under it, however the
    /// cap moves while it arrives, and the next FIRST meets the cap set last.
    #[test]
    fn a_cap_set_mid_chain_never_falls_below_the_chain() {
        let mut r = Reassembly::new("cliprdr", 10);
        r.set_cap(100);
        assert!(r.push(&chunk(80, FIRST, &[1; 40])) == pushed(false, Outcome::Partial));
        r.set_cap(10);
        assert_eq!(
            r.push(&chunk(80, LAST, &[2; 40]))
                .message()
                .map(|m| m.len()),
            Some(80),
            "finished under the cap it was admitted under"
        );
        // A FIRST meets the cap set last, lower or higher.
        assert!(
            r.push(&chunk(11, FIRST | LAST, &[5; 11]))
                == pushed(
                    false,
                    Outcome::Dropped {
                        announced: 11,
                        lead: Some(0x0505)
                    }
                )
        );
        // A FIRST that cuts an open chain meets the cap set since it opened.
        r.set_cap(100);
        assert!(r.push(&chunk(80, FIRST, &[1; 40])) == pushed(false, Outcome::Partial));
        r.set_cap(10);
        assert!(
            r.push(&chunk(50, FIRST, &[6; 4]))
                == pushed(
                    true,
                    Outcome::Dropped {
                        announced: 50,
                        lead: Some(0x0606)
                    }
                )
        );
    }

    /// A `{:?}` of the reassembly, or of what a chunk came to, is lengths:
    /// the buffer is a clipboard's text as much as audio, and no `{:?}` may
    /// print it (CLAUDE.md, "Working rules"). The text is looked for as
    /// text, and as `{:?}`, `{:02x?}` and a hex dump print its bytes.
    #[test]
    fn debug_prints_lengths_and_never_a_byte() {
        let text = b"SECRET-TEXT";
        let forms = [
            "SECRET".to_string(),
            format!("{:?}", &text[..4])
                .trim_matches(['[', ']'])
                .to_string(),
            format!("{:02x?}", &text[..4])
                .trim_matches(['[', ']'])
                .to_string(),
            "53 45 43 52".to_string(),
        ];
        let mut r = Reassembly::new("cliprdr", 100);
        r.push(&chunk(20, FIRST, text));
        let dump = format!("{r:?}");
        assert_eq!(
            dump,
            r#"Reassembly { channel: "cliprdr", cap: 100, state: Assembling { total: 20, buffered: 11 } }"#
        );
        let pushed = r.push(&chunk(20, LAST, b"-MORE-TEXT"));
        assert!(pushed.cut);
        let report = format!("{pushed:?}");
        assert_eq!(report, "Pushed { cut: true, outcome: Partial }");
        let pushed = Reassembly::new("cliprdr", 100).push(&chunk(11, FIRST | LAST, text));
        let report = format!("{pushed:?}");
        assert_eq!(report, "Pushed { cut: false, outcome: Message(11 bytes) }");
        for form in &forms {
            assert!(!dump.contains(form.as_str()), "{dump} holds {form}");
            assert!(!report.contains(form.as_str()), "{report} holds {form}");
        }
        assert_eq!(
            format!("{:?}", Reassembly::new("rdpsnd", 8)),
            r#"Reassembly { channel: "rdpsnd", cap: 8, state: Idle }"#
        );
        let mut r = Reassembly::new("rdpsnd", 8);
        r.push(&chunk(9, FIRST, &[1]));
        assert_eq!(
            format!("{r:?}"),
            r#"Reassembly { channel: "rdpsnd", cap: 8, state: Skipping }"#
        );
        assert_eq!(
            format!(
                "{:?}",
                Outcome::Dropped {
                    announced: 9,
                    lead: Some(2)
                }
            ),
            "Dropped { announced: 9, lead: Some(2) }"
        );
    }

    /// What a chunk reports, for the tests that are about the report.
    fn pushed(cut: bool, outcome: Outcome) -> Pushed {
        Pushed { cut, outcome }
    }

    /// A FIRST before the open chain's LAST starts the new chain, and the
    /// old one is reported as lost, where it used to be cleared without a
    /// word: cliprdr's handler has to know that the answer it waits for is
    /// not coming (docs/design/2026-09-28-clipboard.md, "The handler").
    /// The new chunk is read as well, so a single-chunk message that cuts a
    /// chain is not lost with it.
    #[test]
    fn a_first_before_the_last_cuts_the_open_chain() {
        crate::test_log::install();
        let mut r = Reassembly::new("cliprdr", MAX_CHANNEL_MESSAGE_LEN);
        assert!(r.push(&chunk(10, FIRST, &[1; 4])) == pushed(false, Outcome::Partial));
        assert!(
            r.push(&chunk(2, FIRST | LAST, &[7, 8])) == pushed(true, Outcome::Message(vec![7, 8]))
        );
        r.push(&chunk(10, FIRST, &[1; 4]));
        assert!(r.push(&chunk(10, FIRST, &[2; 4])) == pushed(true, Outcome::Partial));
        assert!(
            r.push(&chunk(10, LAST, &[3; 6]))
                == pushed(false, Outcome::Message([vec![2; 4], vec![3; 6]].concat()))
        );
        assert_eq!(
            warnings(),
            [
                "[cliprdr] a FIRST came before the LAST of a 10-byte chain, 4 bytes in, which is dropped",
                "[cliprdr] a FIRST came before the LAST of a 10-byte chain, 4 bytes in, which is dropped",
            ]
        );
    }

    /// A chain dropped at its FIRST for announcing more than the cap is the
    /// one loss `Reassembly` does not warn of: it answers `Dropped` and says
    /// nothing, and the channel that reads the push writes the one line in
    /// its own terms (docs/design/2026-09-28-clipboard.md, "Who says it").
    /// The rest of the chain is skipped without a word too.
    #[test]
    fn a_first_over_the_cap_is_dropped_without_a_word() {
        crate::test_log::install();
        let mut r = Reassembly::new("cliprdr", 10);
        assert!(
            r.push(&chunk(11, FIRST, &[5; 4]))
                == pushed(
                    false,
                    Outcome::Dropped {
                        announced: 11,
                        lead: Some(0x0505)
                    }
                )
        );
        assert!(r.push(&chunk(11, 0, &[5; 4])) == pushed(false, Outcome::Partial));
        assert!(r.push(&chunk(11, LAST, &[5; 3])) == pushed(false, Outcome::Partial));
        assert_eq!(crate::test_log::records_above_trace(), []);
    }

    #[test]
    fn a_first_over_the_cap_reports_what_it_announced() {
        let mut r = Reassembly::new("cliprdr", MAX_CHANNEL_MESSAGE_LEN);
        assert!(
            r.push(&chunk(u32::MAX, FIRST, &[1; 4]))
                == pushed(
                    false,
                    Outcome::Dropped {
                        announced: u32::MAX,
                        lead: Some(0x0101)
                    }
                )
        );
        // What was already dropped is not lost a second time.
        assert!(r.push(&chunk(4, FIRST, &[1; 4])) == pushed(false, Outcome::Partial));
        // An open chain is, and the FIRST that cuts it is reported too.
        assert!(
            r.push(&chunk(70_000, FIRST, &[1; 4]))
                == pushed(
                    true,
                    Outcome::Dropped {
                        announced: 70_000,
                        lead: Some(0x0101)
                    }
                )
        );
    }

    /// A chain run past the length its FIRST announced ends there without
    /// its message: that is a loss too, reported the way a cut is.
    #[test]
    fn a_chain_past_its_announced_length_is_cut() {
        let mut r = Reassembly::new("cliprdr", MAX_CHANNEL_MESSAGE_LEN);
        r.push(&chunk(8, FIRST, &[1; 8]));
        assert!(r.push(&chunk(8, 0, &[1; 1])) == pushed(true, Outcome::Partial));
        // and one whose own FIRST runs past its length
        assert!(r.push(&chunk(2, FIRST | LAST, &[1; 3])) == pushed(true, Outcome::Partial));
    }

    /// A LAST that ends a chain short of the length its FIRST announced
    /// ends it without its message: MS-RDPBCGR 3.1.5.2.2.1 sizes the
    /// buffer by that length, and what is missing from it was lost on the
    /// way. One warning, lengths only, and reported as a cut, so that
    /// cliprdr's handler does not take the rest for the whole text.
    #[test]
    fn a_chain_that_ends_short_of_its_announced_length_is_cut() {
        crate::test_log::install();
        let mut r = Reassembly::new("cliprdr", MAX_CHANNEL_MESSAGE_LEN);
        assert!(r.push(&chunk(10, FIRST, &[1; 4])) == pushed(false, Outcome::Partial));
        assert!(r.push(&chunk(10, LAST, &[2; 2])) == pushed(true, Outcome::Partial));
        assert!(matches!(r.state, State::Idle));
        // and a single chunk that holds less than it announces
        assert!(r.push(&chunk(10, FIRST | LAST, &[3; 9])) == pushed(true, Outcome::Partial));
        assert!(
            r.push(&chunk(2, FIRST | LAST, &[7, 8])) == pushed(false, Outcome::Message(vec![7, 8])),
            "the next message is read whole"
        );
        assert_eq!(
            warnings(),
            [
                "[cliprdr] a LAST ended a 10-byte chain 6 bytes in, which is dropped",
                "[cliprdr] a LAST ended a 10-byte chain 9 bytes in, which is dropped",
            ]
        );
    }

    /// The seed the cap property found once it held a message to its
    /// announced length: a single chunk announcing one byte and holding
    /// none, which came out as an empty message.
    #[test]
    fn the_seed_of_an_empty_chunk_announcing_a_byte_is_cut() {
        let mut r = Reassembly::new("rdpsnd", 2);
        assert!(r.push(&[1, 0, 0, 0, 3, 0, 0, 0]) == pushed(true, Outcome::Partial));
    }

    /// Nothing was waiting on a chunk that joins no chain, or on one that
    /// is too short to read, so neither reports a loss.
    #[test]
    fn a_stray_chunk_or_a_short_one_cuts_nothing() {
        let mut r = Reassembly::new("cliprdr", MAX_CHANNEL_MESSAGE_LEN);
        assert!(r.push(&chunk(8, LAST, &[1; 4])) == pushed(false, Outcome::Partial));
        r.push(&chunk(8, FIRST, &[1; 4]));
        assert!(r.push(&[0; 3]) == pushed(false, Outcome::Partial));
        assert!(
            r.push(&chunk(8, LAST, &[2; 4]))
                == pushed(false, Outcome::Message([[1; 4], [2; 4]].concat()))
        );
    }

    /// A chunk: its announced length (small, near the cap, or anything),
    /// its FIRST and LAST bits, and up to 64 bytes of data.
    fn any_chunk(cap: u32) -> impl Strategy<Value = Vec<u8>> {
        (
            prop_oneof![
                0u32..256,
                cap.saturating_sub(8)..cap.saturating_add(8),
                any::<u32>(),
            ],
            0u32..4,
            prop::collection::vec(any::<u8>(), 0..64),
        )
            .prop_map(|(announced, flags, data)| chunk(announced, flags, &data))
    }

    /// A cap, and chunks aimed at either side of it, some of them too short
    /// to hold a header.
    fn capped_chunks() -> impl Strategy<Value = (usize, Vec<Vec<u8>>)> {
        prop_oneof![0u32..300, Just(MAX_CHANNEL_MESSAGE_LEN as u32)].prop_flat_map(|cap| {
            (
                Just(cap as usize),
                prop::collection::vec(
                    prop_oneof![any_chunk(cap), prop::collection::vec(any::<u8>(), 0..12),],
                    0..40,
                ),
            )
        })
    }

    proptest! {
        /// Moved from the session's tests, and widened from one flood to any
        /// input: what the reassembly holds, and what it has asked the
        /// allocator for, stays within the length the chain announced and
        /// the channel's cap; and a message it hands out is exactly the
        /// length its chain's FIRST announced, never more and never less.
        #[test]
        fn the_buffer_never_grows_past_the_cap((cap, chunks) in capped_chunks()) {
            let mut r = Reassembly::new("rdpsnd", cap);
            let mut announced = None;
            for c in &chunks {
                // A message is always the most recent FIRST's: a FIRST
                // starts a chain or drops one, whatever came before it.
                if c.len() >= 8 && c[4] & 0x01 != 0 {
                    announced = Some(u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as usize);
                }
                if let Some(message) = r.push(c).message() {
                    prop_assert!(message.len() <= cap);
                    prop_assert_eq!(Some(message.len()), announced);
                }
                let (len, capacity) = held(&r);
                prop_assert!(len <= capacity);
                prop_assert!(capacity <= cap);
                if let State::Assembling { total, buf } = &r.state {
                    prop_assert!(buf.len() <= *total);
                }
            }
        }

        /// The same with the cap moved before every chunk, as cliprdr's
        /// follows the request in flight: the buffer never holds more than
        /// the larger of the cap at its chain's FIRST and the cap now, and a
        /// message is still exactly the length its FIRST announced.
        #[test]
        fn the_buffer_never_grows_past_a_moving_cap(
            (cap, chunks) in capped_chunks(),
            caps in prop::collection::vec(0usize..400, 40),
        ) {
            let mut r = Reassembly::new("cliprdr", cap);
            let mut announced = None;
            let mut cap_at_first = cap;
            for (c, &now) in chunks.iter().zip(&caps) {
                r.set_cap(now);
                if c.len() >= 8 && c[4] & 0x01 != 0 {
                    announced = Some(u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as usize);
                    cap_at_first = now;
                }
                if let Some(message) = r.push(c).message() {
                    prop_assert!(message.len() <= cap_at_first);
                    prop_assert_eq!(Some(message.len()), announced);
                }
                let (len, capacity) = held(&r);
                prop_assert!(len <= capacity);
                prop_assert!(capacity <= cap_at_first);
                prop_assert!(capacity <= cap_at_first.max(now));
            }
        }
    }

    /// The one chunk every static channel message this client sent was, as
    /// the bytes on the wire: its length, FIRST | LAST, then the message
    /// (MS-RDPBCGR 2.2.6.1.1). Written out rather than built by the code
    /// under test, so the framing is pinned whatever builds it.
    fn one_chunk(payload: &[u8]) -> Vec<u8> {
        let mut chunk = u32::try_from(payload.len()).unwrap().to_le_bytes().to_vec();
        chunk.extend_from_slice(&[0x03, 0x00, 0x00, 0x00]);
        chunk.extend_from_slice(payload);
        chunk
    }

    /// What rdpsnd, drdynvc and the frame acks hand the transport for one
    /// message.
    fn framed(payload: &[u8]) -> Vec<Vec<u8>> {
        virtual_channel_chunks(payload, CHANNEL_CHUNK_LENGTH, false).unwrap()
    }

    /// Each chunk's CHANNEL_PDU_HEADER (length, flags) and data.
    fn headers(chunks: &[Vec<u8>]) -> Vec<(u32, u32, usize)> {
        chunks
            .iter()
            .map(|c| {
                let length = u32::from_le_bytes(c[..4].try_into().unwrap());
                let flags = u32::from_le_bytes(c[4..8].try_into().unwrap());
                (length, flags, c.len() - 8)
            })
            .collect()
    }

    /// Spike A's 5 kB offer: a 9,888-byte message, which went out in 7
    /// chunks of at most 1,600 bytes flagged 0x11, 0x10 and 0x12, FIRST, LAST
    /// and SHOW_PROTOCOL as MS-RDPBCGR 3.1.5.2.1 has them for chunked data
    /// (docs/design/2026-09-28-clipboard.md, "Sizes"). SHOW_PROTOCOL is on
    /// every chunk of a chunked message whether or not the channel asks for
    /// it on a single one.
    #[test]
    fn a_message_past_1600_bytes_goes_in_chunks_flagged_as_the_spec_says() {
        let message = vec![0x5A; 9_888];
        for show_protocol in [true, false] {
            let chunks =
                virtual_channel_chunks(&message, CHANNEL_CHUNK_LENGTH, show_protocol).unwrap();
            assert_eq!(
                headers(&chunks),
                [
                    (9_888, 0x11, 1_600),
                    (9_888, 0x10, 1_600),
                    (9_888, 0x10, 1_600),
                    (9_888, 0x10, 1_600),
                    (9_888, 0x10, 1_600),
                    (9_888, 0x10, 1_600),
                    (9_888, 0x12, 288),
                ],
                "show_protocol {show_protocol}"
            );
            let data: Vec<u8> = chunks.iter().flat_map(|c| c[8..].to_vec()).collect();
            assert_eq!(data, message);
        }
        // One byte past a chunk is two chunks.
        assert_eq!(
            headers(&virtual_channel_chunks(&[1; 1601], CHANNEL_CHUNK_LENGTH, false).unwrap()),
            [(1_601, 0x11, 1_600), (1_601, 0x12, 1)]
        );
    }

    /// A message that fits one chunk carries SHOW_PROTOCOL only when the
    /// channel asks: cliprdr does, as FreeRDP's client does for a channel
    /// whose options carry it; rdpsnd and drdynvc never have.
    #[test]
    fn a_single_chunk_carries_show_protocol_only_when_asked() {
        let message = [0x02, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            virtual_channel_chunks(&message, CHANNEL_CHUNK_LENGTH, true).unwrap(),
            [[8, 0, 0, 0, 0x13, 0, 0, 0, 0x02, 0, 0, 0, 0, 0, 0, 0]]
        );
        assert_eq!(
            virtual_channel_chunks(&message, CHANNEL_CHUNK_LENGTH, false).unwrap(),
            [[8, 0, 0, 0, 0x03, 0, 0, 0, 0x02, 0, 0, 0, 0, 0, 0, 0]]
        );
        assert_eq!(
            virtual_channel_chunks(&[], CHANNEL_CHUNK_LENGTH, true).unwrap(),
            [[0, 0, 0, 0, 0x13, 0, 0, 0]]
        );
    }

    /// The chunk length is the server's to choose on its side, and the
    /// scripted server replays grd's 16,256-byte chunks with the same
    /// writer.
    #[test]
    fn the_chunk_length_is_a_parameter() {
        let chunks =
            virtual_channel_chunks(&vec![7; 202_668], NonZeroUsize::new(16_256).unwrap(), false)
                .unwrap();
        let sizes: Vec<usize> = headers(&chunks).iter().map(|h| h.2).collect();
        assert_eq!(sizes, [[16_256; 12].as_slice(), &[7_596]].concat());
    }

    /// A message, a chunk length and whether a single chunk asks for
    /// SHOW_PROTOCOL: lengths drawn around the 1,600 boundary as well.
    fn any_message() -> impl Strategy<Value = (Vec<u8>, usize, bool)> {
        (
            prop_oneof![
                prop::collection::vec(any::<u8>(), 0..5_000),
                prop::collection::vec(any::<u8>(), 1_590..1_610),
            ],
            prop_oneof![1usize..64, 1_590usize..1_610, Just(1_600)],
            any::<bool>(),
        )
    }

    proptest! {
        /// What the chunker writes, the reassembly reads back whole, and
        /// every chunk follows MS-RDPBCGR 3.1.5.2.1: at most the chunk
        /// length of data, the message's length in every header, FIRST on
        /// the first and LAST on the last, both on a single one,
        /// SHOW_PROTOCOL on every chunk of a chunked message and on a single
        /// one when asked, and no other flag.
        #[test]
        fn chunks_round_trip_through_the_reassembly_and_follow_the_spec(
            (message, chunk_len, show_protocol) in any_message(),
        ) {
            let chunk_len = NonZeroUsize::new(chunk_len).unwrap();
            let chunks = virtual_channel_chunks(&message, chunk_len, show_protocol).unwrap();
            let count = chunks.len();
            prop_assert_eq!(count, message.len().div_ceil(chunk_len.get()).max(1));
            let mut r = Reassembly::new("cliprdr", message.len());
            for (i, (c, (length, flags, data_len))) in chunks.iter().zip(headers(&chunks)).enumerate() {
                prop_assert!(c.len() <= chunk_len.get() + 8);
                prop_assert!(data_len <= chunk_len.get());
                prop_assert_eq!(length as usize, message.len());
                let mut expected = 0;
                if i == 0 {
                    expected |= CHANNEL_FLAG_FIRST;
                }
                if i == count - 1 {
                    expected |= CHANNEL_FLAG_LAST;
                }
                if count > 1 || show_protocol {
                    expected |= CHANNEL_FLAG_SHOW_PROTOCOL;
                }
                prop_assert_eq!(flags, expected, "chunk {} of {}", i, count);
                let pushed = r.push(c);
                prop_assert!(!pushed.cut);
                if i == count - 1 {
                    prop_assert!(pushed.outcome == Outcome::Message(message.clone()));
                } else {
                    prop_assert!(pushed.outcome == Outcome::Partial);
                }
            }
        }
    }

    /// Every message rdpsnd and drdynvc send fits in one 1,600-byte chunk,
    /// and none of them may change on the wire when the chunker that
    /// cliprdr needs takes over from the one-chunk framer.
    #[test]
    fn nothing_up_to_1600_bytes_changes_on_the_wire() {
        assert_eq!(framed(&[]), [[0, 0, 0, 0, 3, 0, 0, 0]]);
        // A DYNVC_CAPS response, as drdynvc answers the server's.
        assert_eq!(
            framed(&[0x50, 0x00, 0x02, 0x00]),
            [[4, 0, 0, 0, 3, 0, 0, 0, 0x50, 0x00, 0x02, 0x00]]
        );
        let full = [0xA5; 1600];
        let out = framed(&full);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0][..8], [0x40, 0x06, 0, 0, 3, 0, 0, 0]);
        assert_eq!(out[0][8..], full);
    }

    proptest! {
        #[test]
        fn every_message_up_to_1600_bytes_is_the_one_chunk_it_was(
            payload in prop_oneof![
                prop::collection::vec(any::<u8>(), 0..=1600),
                prop::collection::vec(any::<u8>(), 1590..=1600),
            ],
        ) {
            prop_assert_eq!(framed(&payload), vec![one_chunk(&payload)]);
        }
    }
}
