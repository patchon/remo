//! The clipboard channel's state machine (MS-RDPECLIP 3.1.5 and 3.2.5), as
//! `docs/design/2026-09-28-clipboard.md` sets it out under "The handler".
//!
//! Pure, like `RdpsndHandler`: reassembled messages, the frontend's offers,
//! the session's input and the time go in; whole messages to send and events
//! come out. No I/O and no clock read here: every call carries the time the
//! session read off the clock the frontend lent it
//! ([`Clock`](crate::client::Clock), which says why it is lent), or `None`
//! without one, and then nothing expires by age, every key or button since
//! the server's answer counts as the user's intent, and no echo window
//! follows a delivery.
//!
//! Where a rule departs from MS-RDPECLIP it says so beside the code that makes
//! it. None of it logs a byte of clipboard text: counts, sizes, format ids and
//! outcomes only.

use super::dib::{build_dib, build_dibv5, parse_dib, DibError};
use super::files::{parse_file_list, ClipboardFileList, ClipboardFileOffer, FileListError};
use super::gif::gif_size;
use super::jpeg::jpeg_size;
use super::pdu::{
    file_offer_formats, image_offer_formats, msg_type, text_offer_formats, ClipboardBytes,
    FileRequest, Format, Pdu, ReceivedList, ReceivedPdu, CB_CLIP_CAPS, CB_FILECLIP_NO_FILE_PATHS,
    CB_FILECONTENTS_RESPONSE, CB_FORMAT_DATA_REQUEST, CB_FORMAT_DATA_RESPONSE, CB_FORMAT_LIST,
    CB_STREAM_FILECLIP_ENABLED, CB_USE_LONG_FORMAT_NAMES, CF_DIB, CF_DIBV5, CF_UNICODETEXT,
    FILE_LIST_ID, GIF_ID, GIF_MIME_ID, HEADER_LEN, JPEG_ID, JPEG_MIME_ID, PNG_ID, PNG_MIME_ID,
};
use super::png::png_size;
use super::text::{
    clean_remote_text, decode_unicode_text, encode_unicode_text, normalise, ClipboardTextOffered,
    ClipboardTextPieces,
};
use super::{
    cliprdr_text_message_len, ClipboardControls, ClipboardDirection, ClipboardEvent,
    ClipboardImage, ClipboardImageOffer, ClipboardOffer, ClipboardText, EncodedFormat, FileFailed,
    FileFetch, NotCopied, CLIPBOARD_REQUEST_TIMEOUT, COPY_INTENT_WINDOW,
    DEFAULT_CLIPBOARD_TEXT_BYTES, ECHO_WINDOW, MAX_CLIPBOARD_IMAGE_BYTES, MAX_CLIPBOARD_TEXT_BYTES,
    MAX_CLIPRDR_FILE_MESSAGE_LEN, MAX_CLIPRDR_IMAGE_MESSAGE_LEN, MAX_CLIPRDR_MESSAGE_LEN,
    MAX_FILE_RANGE_BYTES, MAX_PENDING_RANGES,
};
use crate::error::RdpError;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::time::Duration;

/// What one call into the handler asks the session to do. Its `Debug` prints
/// sizes and outcomes, never text: the messages are [`ClipboardBytes`] and a
/// remote text is a [`ClipboardText`].
#[derive(Debug, Default)]
pub(crate) struct Output {
    /// Whole clipboard messages to send on the `cliprdr` channel, in order;
    /// the session cuts each into CHANNEL_PDU_HEADER chunks.
    pub(crate) messages: Vec<ClipboardBytes>,
    /// What to tell the frontend, in order.
    pub(crate) events: Vec<ClipboardEvent>,
    /// Which of `messages` is the answer to a request for an offered text
    /// or image, if one is: the one message whose last chunk a session may
    /// hold back, the workaround for gnome-remote-desktop's four seconds
    /// ([`LoginOptions::clipboard_end_held`](crate::LoginOptions::clipboard_end_held),
    /// docs/design/2026-11-24-a-text-that-arrives-late.md).
    pub(crate) answer: Option<Answered>,
}

/// An answer among an [`Output`]'s messages, for the workaround for
/// gnome-remote-desktop's four seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Answered {
    /// Which of the messages it is.
    pub(crate) message: usize,
    /// The format the server asked for. An answer names no request
    /// (MS-RDPECLIP 2.2.5.2), so a held end may complete the answer only to
    /// a request for this format: taken for another's, it would be read as
    /// that format.
    pub(crate) format: u32,
    /// Whether the request came before any key or button event went out
    /// since the offer's Format List: the remote desktop's own early read,
    /// as gnome-remote-desktop makes as an offer arrives, which no
    /// application the person watches waits on.
    pub(crate) early: bool,
}

impl Output {
    fn send(&mut self, pdu: &Pdu, long_names: bool) {
        self.messages
            .push(ClipboardBytes::from(pdu.build(long_names)));
    }
}

/// What a request asks for, and so how its answer is read
/// (docs/design/2026-10-17-clipboard-images.md, "The handler").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// CF_UNICODETEXT.
    Text,
    /// PNG bytes, under a name the server listed with its own id.
    Png,
    /// CF_DIBV5 or CF_DIB, decoded here.
    Dib,
    /// JPEG bytes, under a name the server listed with its own id
    /// (docs/design/2026-10-25-clipboard-image-formats.md, 2).
    Jpeg,
    /// GIF bytes, likewise.
    Gif,
    /// A Packed File List, under the name the server listed with its own
    /// id (docs/design/2026-10-22-files-through-the-clipboard.md, 2).
    Files,
}

impl Kind {
    fn is_text(self) -> bool {
        matches!(self, Kind::Text)
    }

    fn is_image(self) -> bool {
        matches!(self, Kind::Png | Kind::Dib | Kind::Jpeg | Kind::Gif)
    }
}

/// A fetch of a remote file's range or size in flight: one at a time, as
/// grd serves them, matched to its answer by `stream_id` (2.2.5.4), and
/// abandoned as a text request is when nothing arrives for
/// [`CLIPBOARD_REQUEST_TIMEOUT`].
struct FileFetchInFlight {
    stream_id: u32,
    index: usize,
    request: FileRequest,
    since: Option<Duration>,
}

/// A server's request for a range of an offered file, handed to the
/// frontend and awaiting its answer under `stream_id`: at most `len`
/// bytes, which is at most [`MAX_FILE_RANGE_BYTES`].
struct PendingRange {
    stream_id: u32,
    len: u32,
}

/// The format a server list is fetched for: its id as the server listed it,
/// and how the answer is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Want {
    format_id: u32,
    kind: Kind,
}

impl Want {
    const TEXT: Want = Want {
        format_id: CF_UNICODETEXT,
        kind: Kind::Text,
    };
}

/// What was last delivered, for the echo rule: a digest of it, never it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Digest32 {
    /// SHA-256 of a text's normal form, and that form's length in bytes of
    /// UTF-8: an offer of another length is another text, and its digest,
    /// which costs a pass over it, is not made.
    Text { sha: [u8; 32], len: usize },
    /// SHA-256 of an encoded image's bytes as they came: a PNG, a JPEG or
    /// a GIF.
    Encoded([u8; 32]),
    /// SHA-256 of an RGBA image's width and height, each a `u32` LE, then
    /// its pixels.
    Rgba([u8; 32]),
}

/// What the remote copy last delivered, text or image, as the echo rule
/// needs it: one slot, so a text delivery replaces an image's and the
/// reverse.
struct Delivered {
    digest: Digest32,
    at: Option<Duration>,
    /// Whether the remote clipboard has moved on since, by a server Format
    /// List or an offer of ours: then it no longer holds the text, and only
    /// [`ECHO_WINDOW`] still covers it.
    moved_on: bool,
}

/// The one request for the remote's text this client waits on, since grd
/// handles one at a time (`grd-clipboard-rdp.c`). One it abandoned is still
/// the server's to answer ([`CliprdrHandler`]'s `owed`).
enum Fetch {
    Idle,
    InFlight {
        /// What it asked for, and so how its answer is read.
        kind: Kind,
        /// When the request went, or when the latest chunk that completed
        /// no message arrived after it: the wait for its answer restarts at
        /// each ([`CLIPBOARD_REQUEST_TIMEOUT`]).
        since: Option<Duration>,
        /// Whether its answer still goes to the frontend: not once a newer
        /// server list has come or an offer of ours has gone, nor once the
        /// direction stops text coming here.
        deliver: bool,
        /// What a newer list wants a request for as soon as this one ends,
        /// with the formats to ask for after it.
        next: Option<(Want, Vec<Want>)>,
        /// The list's other image formats this client reads, in the order
        /// `choose` ranks them, each asked for in turn if the server fails
        /// the one before: a request may follow a failed one (MS-RDPECLIP
        /// 2.2.5.2), and xrdp lists CF_DIBV5 and serves CF_DIB alone (SC-28).
        then: Vec<Want>,
    },
}

/// What this client last offered, kept while the remote clipboard is still
/// ours to answer the server's requests from: the text as it goes on the
/// wire, or the image's PNG and pixels, from which the CF_DIB is built when
/// it is asked for.
enum Held {
    Text(ClipboardTextOffered),
    Image(ClipboardImageOffer),
    Files(ClipboardFileOffer),
}

/// How a request in flight ended.
enum Answer {
    /// A Format Data Response with CB_RESPONSE_OK and this data.
    Data(ClipboardBytes),
    /// CB_RESPONSE_FAIL.
    Fail,
    /// The response's chain announced this many bytes, past the reassembly
    /// cap, and was dropped unread.
    Dropped(usize),
    /// The answer was malformed, cut short by a new chain, or never came.
    Lost,
}

/// Why a server Format List is answered and not fetched.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Skip {
    Direction,
    NotAnswered,
    NoIntent,
    /// No format this client reads: no CF_UNICODETEXT, and, with images,
    /// no image either.
    NoFormat,
}

impl Skip {
    fn reason(self) -> &'static str {
        match self {
            Skip::Direction => "the direction does not let data come here",
            Skip::NotAnswered => {
                "the server has not answered the empty first list, so this is the remote \
                 clipboard as it stood at connect"
            }
            Skip::NoIntent => "no key or button event was sent in the copy-intent window",
            Skip::NoFormat => "the list has no format this client reads",
        }
    }
}

/// The user's copy intent (decision 8): the last key or button event sent
/// since the server answered the empty first list, by the clock, or, with
/// no clock, the fact of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Intent {
    /// No key or button event since the answer.
    None,
    /// One was sent, under no clock.
    Shown,
    /// The time of the last one.
    At(Duration),
}

/// The `cliprdr` channel's state for one session. A redirect's new session
/// gets a new one, so nothing here outlives a connection.
pub(crate) struct CliprdrHandler {
    direction: ClipboardDirection,
    controls: ClipboardControls,
    /// The largest text that crosses either way, in bytes on the wire
    /// ([`LoginOptions::clipboard_text_limit`](crate::LoginOptions::clipboard_text_limit)):
    /// [`DEFAULT_CLIPBOARD_TEXT_BYTES`] until
    /// [`set_text_limit`](Self::set_text_limit) says otherwise.
    text_limit: usize,
    /// Whether images are fetched and offered
    /// ([`LoginOptions::clipboard_images`](crate::LoginOptions::clipboard_images)).
    /// Without, the channel is the text design's, byte for byte.
    images: bool,
    /// The server's generalFlags (2.2.2.1.1.1); 0 until its capabilities
    /// arrive, which is the default set.
    server_flags: u32,
    /// Whether the Format List's long form is in use: fixed when this client
    /// sends its own capabilities, at Monitor Ready.
    long_names: bool,
    /// Monitor Ready has come.
    ready: bool,
    /// The server has answered the empty Format List sent at the latest
    /// Monitor Ready.
    answered: bool,
    /// That empty list still awaits its answer.
    first_list_awaiting: bool,
    /// Offers sent after it that await theirs, in order.
    offers_awaiting: u32,
    /// When the latest offer's Format List went, by the caller's clock: how
    /// long its answer has been awaited ([`Self::crossed_ours`]).
    offer_sent: Option<Duration>,
    /// The user's copy intent since the answer.
    intent: Intent,
    /// What this client last offered, while the remote clipboard is still
    /// ours.
    offer: Option<Held>,
    /// Whether a key or button event has gone out since that offer's Format
    /// List: a request that comes before any is the remote desktop's own
    /// early read ([`Answered::early`], the workaround for
    /// gnome-remote-desktop's four seconds).
    input_since_offer: bool,
    /// Whether the server has asked for that offer's data since its Format
    /// List, a request answered with it: gnome-remote-desktop asks for an
    /// offered text or image within milliseconds of its answer to the list
    /// and a Windows server only at the paste, so a paste of the offer held
    /// that comes between the answer and the request waits for the request
    /// (docs/design/2026-12-11-an-offer-sent-once.md).
    offer_asked: bool,
    /// Whether the server may hold no copy of that offer though it is still
    /// the remote clipboard's: its answer went after the server had most
    /// likely stopped waiting for it, as the frontend judged it
    /// ([`Self::answer_late`]), so the same text offered again is a new
    /// offer, whose list has the server read it anew.
    offer_lost: bool,
    delivered: Option<Delivered>,
    fetch: Fetch,
    /// The chain open on the channel answers no request: it began in the
    /// chunk that cut the chain before it, when that loss left no request
    /// awaiting an answer, so every request it could answer was sent after
    /// it began. Only a server that breaks its own chains opens one.
    stray: bool,
    /// Answers the server still owes to requests this client abandoned,
    /// which the next answers on the channel are, before any to the request
    /// in flight: MS-RDPECLIP 3.1.5.4.2 has every request answered, grd
    /// answers them in order, one at a time, and 2.2.5.2 carries no request
    /// id to tell them apart by. A server that never answers an abandoned
    /// request, its cliprdr thread having ended, answers no later one either.
    /// The kind of each, oldest first, for the cap its answer needs.
    owed: VecDeque<Kind>,
    /// A request has been abandoned before in this session: the first one
    /// warns, later ones do not.
    abandoned_before: bool,
    /// Whether the login asked for files (decision 1): the two file bits go
    /// in the capabilities, a server list with files is fetched, and files
    /// may be offered.
    files: bool,
    /// The file list last delivered, while the remote clipboard still holds
    /// it: what a fetch of a range or size is of. Dropped when the remote
    /// moves on or nothing may come here.
    remote_files: Option<ClipboardFileList>,
    /// The one fetch of a range or size in flight.
    file_fetch: Option<FileFetchInFlight>,
    /// The next stream id a fetch goes under: 1, then counting up.
    next_stream: u32,
    /// The server's requests for ranges of the offered files awaiting the
    /// frontend's answers, at most [`MAX_PENDING_RANGES`], oldest first.
    pending_ranges: Vec<PendingRange>,
    /// What a call that cannot return an [`Output`] (a change of direction)
    /// owes the channel and the frontend, sent with the next output.
    deferred: Output,
}

impl CliprdrHandler {
    /// The channel before Monitor Ready, with the connection's settings.
    pub(crate) fn new(
        direction: ClipboardDirection,
        controls: ClipboardControls,
        images: bool,
        files: bool,
    ) -> Self {
        CliprdrHandler {
            direction,
            controls,
            text_limit: DEFAULT_CLIPBOARD_TEXT_BYTES,
            images,
            files,
            remote_files: None,
            file_fetch: None,
            next_stream: 1,
            pending_ranges: Vec::new(),
            deferred: Output::default(),
            server_flags: 0,
            long_names: false,
            ready: false,
            answered: false,
            first_list_awaiting: false,
            offers_awaiting: 0,
            offer_sent: None,
            intent: Intent::None,
            offer: None,
            input_since_offer: false,
            offer_asked: false,
            offer_lost: false,
            delivered: None,
            fetch: Fetch::Idle,
            stray: false,
            owed: VecDeque::new(),
            abandoned_before: false,
        }
    }

    /// The most one reassembled message may hold now: what the session sets
    /// the channel's reassembly cap to before each chunk, so that a chain
    /// is admitted or dropped at its FIRST by what this channel awaits.
    ///
    /// The image message cap while the request in flight or any answer owed
    /// is an image's (docs/design/2026-10-17-clipboard-images.md, D4).
    /// Else the largest of what applies: the text's limit and its framing
    /// while the request in flight or any answer owed is a text's
    /// ([`cliprdr_text_message_len`]); the file message cap while a file
    /// fetch is in flight, since a File Contents Response may carry
    /// [`MAX_FILE_RANGE_BYTES`] behind its header, stream id and product note
    /// <1>'s four bytes (R1-63, docs/audit/2026-11-06-release-review); and
    /// what a message that carries no copy may hold
    /// ([`MAX_CLIPRDR_MESSAGE_LEN`]), which a chain nothing awaits is held
    /// to, so that a server cannot have 32 MiB buffered by announcing it.
    /// The largest wins, so a text fetch and a file fetch in flight
    /// together are both admitted.
    pub(crate) fn expected_cap(&self) -> usize {
        let awaits = |is: fn(Kind) -> bool| {
            matches!(self.fetch, Fetch::InFlight { kind, .. } if is(kind))
                || self.owed.iter().any(|&kind| is(kind))
        };
        if awaits(Kind::is_image) {
            return MAX_CLIPRDR_IMAGE_MESSAGE_LEN;
        }
        let text = if awaits(Kind::is_text) {
            cliprdr_text_message_len(self.text_limit)
        } else {
            0
        };
        let file = if self.file_fetch.is_some() {
            MAX_CLIPRDR_FILE_MESSAGE_LEN
        } else {
            0
        };
        text.max(file).max(MAX_CLIPRDR_MESSAGE_LEN)
    }

    /// The kind of the answer the channel delivers next: the oldest owed,
    /// else the request in flight's.
    fn next_answer(&self) -> Option<Kind> {
        match (self.owed.front(), &self.fetch) {
            (Some(kind), _) | (None, Fetch::InFlight { kind, .. }) => Some(*kind),
            (None, Fetch::Idle) => None,
        }
    }

    /// One reassembled message from the server, whose buffer a Format Data
    /// Response's data keeps.
    /// An output with what a change of direction left owed in front
    /// (`deferred`), which every entry point starts from.
    fn begin(&mut self) -> Output {
        std::mem::take(&mut self.deferred)
    }

    pub(crate) fn on_message(&mut self, message: Vec<u8>, now: Option<Duration>) -> Output {
        let mut out = self.begin();
        let kind = msg_type(&message);
        let answer = kind == Some(CB_FORMAT_DATA_RESPONSE);
        if answer {
            if self.older_answer("a Format Data Response") {
                return out;
            }
        } else {
            self.stray = false;
        }
        // A Format Data Response, well formed or not, answers the request in
        // flight however late it is read: the timeout is for an answer that
        // is not coming, and this one came. Anything else is read after the
        // time is looked at, so an abandonment is reported ahead of the list
        // that follows it.
        if !answer {
            self.expire(now, &mut out);
        }
        match Pdu::parse(message, self.long_names) {
            Ok(pdu) => self.on_pdu(pdu, now, &mut out),
            Err(err) => self.on_malformed(kind, &err, now, &mut out),
        }
        out
    }

    /// A chain the session's reassembly dropped at its first chunk for
    /// announcing `announced` bytes, past the channel's cap, whose first
    /// chunk said it was a `kind` message (its `msgType`, `None` when that
    /// chunk was too short to say). The chain's one line is this one, which
    /// the reassembly leaves to the channel.
    ///
    /// A Format Data Response, or a chain of no known kind, is the answer
    /// to the request in flight, if any: that ends as
    /// [`NotCopied::TooLarge`], however late, since the chain came. Any
    /// other kind is a message that could not be read, answered as a
    /// malformed one is (a Format List failed, and the remote moved on), and
    /// answers no request (CH-17).
    pub(crate) fn on_dropped(
        &mut self,
        announced: usize,
        kind: Option<u16>,
        now: Option<Duration>,
    ) -> Output {
        let mut out = self.begin();
        match kind {
            // A range answer past the message cap: the file fetch ends as
            // too large, by the data's size (the header and the stream id
            // taken off).
            Some(CB_FILECONTENTS_RESPONSE) if self.file_fetch.is_some() => {
                self.stray = false;
                let bytes = announced.saturating_sub(HEADER_LEN + 4);
                log::warn!(
                    "[cliprdr] a File Contents Response of {bytes} bytes is past the \
                     {MAX_FILE_RANGE_BYTES}-byte range, dropped"
                );
                self.end_file_fetch(FileFailed::TooLarge { bytes }, &mut out);
            }
            None | Some(CB_FORMAT_DATA_RESPONSE) => {
                warn_past_the_cap(self.next_answer(), data_size(announced), self.text_limit);
                if !self.older_answer("a dropped chain") {
                    self.end_fetch(Answer::Dropped(announced), now, &mut out);
                }
            }
            Some(kind) => {
                self.stray = false;
                self.expire(now, &mut out);
                log::warn!(
                    "[cliprdr] a msgType 0x{kind:04x} message of {announced} bytes is past \
                     the {}-byte cap, dropped",
                    self.expected_cap()
                );
                self.on_unreadable(Some(kind), now, &mut out);
            }
        }
        out
    }

    /// A chain the session's reassembly lost on the way: whatever it was, a
    /// request in flight will get no other answer, and it ends as that
    /// answer lost, however late, since the chain came; unless an older
    /// request is owed its answer first, or the chain was stray. `began`
    /// says the chunk that cut it began something else, a message, a chain
    /// dropped over the cap or a chain still arriving, which the session
    /// reports next.
    pub(crate) fn on_cut(&mut self, now: Option<Duration>, began: bool) -> Output {
        let mut out = self.begin();
        let older = self.older_answer("a lost chain");
        if !older {
            // With no text request in flight the lost chain was a file
            // fetch's answer, if one waits.
            if matches!(self.fetch, Fetch::Idle) && self.file_fetch.is_some() {
                log::debug!("[cliprdr] a lost chain was a file fetch's answer");
                self.end_file_fetch(FileFailed::Failed, &mut out);
            } else {
                self.end_fetch(Answer::Lost, now, &mut out);
            }
        }
        // What began came before any request this loss sent, and can answer
        // only one sent before it: a request still in flight when the lost
        // chain was an older one's, or one still owed its answer.
        let awaiting =
            !self.owed.is_empty() || (older && matches!(self.fetch, Fetch::InFlight { .. }));
        self.stray = began && !awaiting;
        out
    }

    /// A chunk arrived on the channel and completed no message: part of a
    /// chain still arriving, or of one being skipped. The channel is still
    /// delivering, and the answer in flight, which grd sends only after
    /// whatever it sent before, has a new [`CLIPBOARD_REQUEST_TIMEOUT`] from
    /// here: grd starts an answer within about 4 s of the request, but how
    /// long the rest takes is the link's.
    pub(crate) fn on_chunk(&mut self, now: Option<Duration>) -> Output {
        if let (Fetch::InFlight { since, .. }, Some(now)) = (&mut self.fetch, now) {
            *since = Some(now);
        }
        if let (Some(fetch), Some(now)) = (&mut self.file_fetch, now) {
            fetch.since = Some(now);
        }
        self.begin()
    }

    /// The session sent a key or button event, pressed or released. Mouse
    /// moves, wheels and lock-key syncs are not copies and are not reported.
    pub(crate) fn on_input(&mut self, now: Option<Duration>) -> Output {
        let mut out = self.begin();
        self.expire(now, &mut out);
        // Only input after the server answered the empty first list counts.
        // grd sends its list for the remote clipboard's current owner just
        // after that answer (spike A: 11 ms), and that list is kept out only
        // because no key or button went out between the two: the wasm
        // drops what it queued during the login (decision 7), but a live
        // press in that gap would make it look like the user's copy.
        if self.answered {
            self.intent = now.map_or(Intent::Shown, Intent::At);
        }
        self.input_since_offer = true;
        out
    }

    /// The session read a message on another channel: a request in flight
    /// with nothing on this one for [`CLIPBOARD_REQUEST_TIMEOUT`] is
    /// abandoned.
    pub(crate) fn tick(&mut self, now: Option<Duration>) -> Output {
        let mut out = self.begin();
        self.expire(now, &mut out);
        out
    }

    /// The frontend offers files to the remote
    /// (docs/design/2026-10-22-files-through-the-clipboard.md, 6): the
    /// text's rules, one format listed, the offer kept to answer the list's
    /// request and the size requests at once, and every range request
    /// handed to the frontend. Never `AlreadyThere`: files have no echo.
    pub(crate) fn offer_files(
        &mut self,
        offer: ClipboardFileOffer,
        now: Option<Duration>,
    ) -> (ClipboardOffer, Output) {
        let mut out = self.begin();
        self.expire(now, &mut out);
        let outcome = if !self.files || !self.direction.allows_to_remote() {
            ClipboardOffer::NotShared
        } else if !self.ready {
            ClipboardOffer::NotReady
        } else {
            ClipboardOffer::Sent
        };
        if outcome == ClipboardOffer::Sent {
            let (count, bytes) = (offer.len(), offer.total_bytes());
            self.send_offer(file_offer_formats(), Held::Files(offer), now, &mut out);
            log::debug!(
                "[cliprdr] Format List of 1 format sent, offering {count} files of {bytes} bytes"
            );
        } else {
            log::debug!(
                "[cliprdr] offer of {} files not sent: {outcome:?}",
                offer.len()
            );
        }
        (outcome, out)
    }

    /// The frontend asks for `len` bytes from `offset` of entry `index` of
    /// the list last delivered (decision 5): one File Contents Request, if
    /// the rules let it go.
    pub(crate) fn fetch_file_range(
        &mut self,
        index: usize,
        offset: u64,
        len: u32,
        now: Option<Duration>,
    ) -> (FileFetch, Output) {
        let mut out = self.begin();
        self.expire(now, &mut out);
        let outcome = match self.file_fetch_allowed(index) {
            Err(refused) => refused,
            Ok(_) if len == 0 || len > MAX_FILE_RANGE_BYTES => {
                if len == 0 {
                    FileFetch::OutOfRange
                } else {
                    FileFetch::TooLong
                }
            }
            // 3.1.5.4.5: within the size, where the list gives one.
            Ok(file)
                if file
                    .size
                    .is_some_and(|size| offset >= size || u64::from(len) > size - offset) =>
            {
                FileFetch::OutOfRange
            }
            Ok(_) => {
                self.send_file_request(index, FileRequest::Range { offset, len }, now, &mut out)
            }
        };
        if !matches!(outcome, FileFetch::Sent { .. }) {
            log::debug!("[cliprdr] file range of entry {index} not fetched: {outcome:?}");
        }
        (outcome, out)
    }

    /// The frontend asks for the size of entry `index`, for an entry whose
    /// descriptor gave none.
    pub(crate) fn fetch_file_size(
        &mut self,
        index: usize,
        now: Option<Duration>,
    ) -> (FileFetch, Output) {
        let mut out = self.begin();
        self.expire(now, &mut out);
        let outcome = match self.file_fetch_allowed(index) {
            Err(refused) => refused,
            Ok(_) => self.send_file_request(index, FileRequest::Size, now, &mut out),
        };
        if !matches!(outcome, FileFetch::Sent { .. }) {
            log::debug!("[cliprdr] file size of entry {index} not fetched: {outcome:?}");
        }
        (outcome, out)
    }

    /// The rules a fetch meets before its request: files on, a list held,
    /// nothing in flight, the entry there and not a directory.
    fn file_fetch_allowed(&self, index: usize) -> Result<&super::ClipboardFile, FileFetch> {
        if !self.files {
            return Err(FileFetch::NoChannel);
        }
        let Some(list) = &self.remote_files else {
            return Err(FileFetch::NoList);
        };
        if self.file_fetch.is_some() {
            return Err(FileFetch::Busy);
        }
        match list.files().get(index) {
            Some(file) if !file.directory => Ok(file),
            _ => Err(FileFetch::NoSuchFile),
        }
    }

    fn send_file_request(
        &mut self,
        index: usize,
        request: FileRequest,
        now: Option<Duration>,
        out: &mut Output,
    ) -> FileFetch {
        let stream_id = self.next_stream;
        self.next_stream = self.next_stream.wrapping_add(1).max(1);
        out.send(
            &Pdu::FileContentsRequest {
                stream_id,
                index: i32::try_from(index).unwrap_or(i32::MAX),
                request,
                clip_data_id: None,
            },
            self.long_names,
        );
        self.file_fetch = Some(FileFetchInFlight {
            stream_id,
            index,
            request,
            since: now,
        });
        match request {
            FileRequest::Size => log::debug!(
                "[cliprdr] File Contents Request stream {stream_id} for the size of entry {index} sent"
            ),
            FileRequest::Range { offset, len } => log::debug!(
                "[cliprdr] File Contents Request stream {stream_id} for {len} bytes from {offset} of \
                 entry {index} sent"
            ),
        }
        FileFetch::Sent { stream_id }
    }

    /// The frontend answers the server's range request `stream_id` with
    /// `bytes`, at most what was asked for; shorter at the file's end. One
    /// longer than asked is FAILed, never sent or cut, so nothing a
    /// frontend hands over puts more than [`MAX_FILE_RANGE_BYTES`] on the
    /// channel. An answer for a request no longer pending is ignored.
    pub(crate) fn file_range(
        &mut self,
        stream_id: u32,
        bytes: ClipboardBytes,
        now: Option<Duration>,
    ) -> Output {
        let mut out = self.begin();
        self.expire(now, &mut out);
        if let Some(pending) = self.take_pending_range(stream_id) {
            if bytes.len() > pending.len as usize {
                log::warn!(
                    "[cliprdr] a range answer for stream {stream_id} of {} bytes, more than the {} \
                     asked for, failed",
                    bytes.len(),
                    pending.len
                );
                out.send(
                    &Pdu::FileContentsResponse {
                        stream_id,
                        data: None,
                    },
                    self.long_names,
                );
                return out;
            }
            log::debug!(
                "[cliprdr] File Contents Response stream {stream_id} of {} bytes sent",
                bytes.len()
            );
            out.send(
                &Pdu::FileContentsResponse {
                    stream_id,
                    data: Some(bytes),
                },
                self.long_names,
            );
        } else {
            log::debug!(
                "[cliprdr] a range answer for stream {stream_id}, which nothing awaits, ignored"
            );
        }
        out
    }

    /// The frontend cannot answer the server's range request `stream_id`:
    /// FAIL (3.1.5.4.7).
    pub(crate) fn file_range_failed(&mut self, stream_id: u32, now: Option<Duration>) -> Output {
        let mut out = self.begin();
        self.expire(now, &mut out);
        if self.take_pending_range(stream_id).is_some() {
            log::debug!("[cliprdr] File Contents Response stream {stream_id} sent as FAIL");
            out.send(
                &Pdu::FileContentsResponse {
                    stream_id,
                    data: None,
                },
                self.long_names,
            );
        }
        out
    }

    /// The range request awaiting the frontend's answer under `stream_id`,
    /// taken from those waiting.
    fn take_pending_range(&mut self, stream_id: u32) -> Option<PendingRange> {
        let at = self
            .pending_ranges
            .iter()
            .position(|p| p.stream_id == stream_id)?;
        Some(self.pending_ranges.remove(at))
    }

    /// Every range request the frontend was answering is failed: their
    /// offer is gone, or nothing may go to the remote now.
    fn fail_pending_ranges(&mut self, out: &mut Output) {
        for pending in std::mem::take(&mut self.pending_ranges) {
            log::debug!(
                "[cliprdr] File Contents Request stream {} failed: the offer is gone",
                pending.stream_id
            );
            out.send(
                &Pdu::FileContentsResponse {
                    stream_id: pending.stream_id,
                    data: None,
                },
                self.long_names,
            );
        }
    }

    /// The fetch in flight ends without an answer to deliver, and the
    /// frontend hears why.
    fn end_file_fetch(&mut self, reason: FileFailed, out: &mut Output) {
        if let Some(fetch) = self.file_fetch.take() {
            out.events.push(ClipboardEvent::FileFailed {
                stream_id: fetch.stream_id,
                reason,
            });
        }
    }

    /// The list last delivered is no longer the remote clipboard's: a fetch
    /// in flight ends failed, and the next is refused.
    fn drop_remote_files(&mut self, out: &mut Output) {
        if self.remote_files.take().is_some() {
            log::debug!("[cliprdr] the file list is dropped: the remote clipboard moved on");
        }
        self.end_file_fetch(FileFailed::Failed, out);
    }

    /// The frontend offers `text` to the remote. A refusal is an outcome,
    /// never an error; only [`ClipboardOffer::Sent`] puts anything on the
    /// wire, and the text is kept to answer the server's request, as it is:
    /// an offer is never cleaned, since the local clipboard is the user's
    /// own.
    pub(crate) fn offer(
        &mut self,
        text: &ClipboardText,
        now: Option<Duration>,
    ) -> (ClipboardOffer, Output) {
        let whole = ClipboardTextPieces::whole(text.as_str(), self.text_limit);
        self.offer_pieces(whole, now)
    }

    /// [`offer`](Self::offer) for a text the frontend handed over a piece at
    /// a time, counted and encoded as the pieces came: the one path an offer
    /// of text takes, the text whole being one piece.
    pub(crate) fn offer_pieces(
        &mut self,
        text: ClipboardTextPieces,
        now: Option<Duration>,
    ) -> (ClipboardOffer, Output) {
        let mut out = self.begin();
        self.expire(now, &mut out);
        let bytes = text.wire_len();
        let outcome = self.offer_outcome(&text, now);
        if outcome == ClipboardOffer::Sent {
            self.send_offer(
                text_offer_formats(),
                Held::Text(ClipboardTextOffered::new(text.into_bytes())),
                now,
                &mut out,
            );
            log::debug!("[cliprdr] Format List of 1 format sent, offering {bytes} bytes");
        } else {
            log::debug!("[cliprdr] offer of {bytes} bytes not sent: {outcome:?}");
        }
        (outcome, out)
    }

    /// The frontend offers an image to the remote: the text's rules, with
    /// four formats listed (docs/design/2026-10-17-clipboard-images.md,
    /// "Local to remote"; the CF_DIBV5 since
    /// docs/design/2026-10-25-clipboard-image-formats.md, 1) and the PNG and
    /// pixels kept, each bitmap built only when the server asks for it. grd
    /// asks for the CF_DIB only when an application in the session asks
    /// mutter for `image/bmp` (`grd-clipboard-rdp.c`) and never for the
    /// CF_DIBV5, so building them at the offer would hold copies of the
    /// image for requests that mostly never come.
    pub(crate) fn offer_image(
        &mut self,
        image: ClipboardImageOffer,
        now: Option<Duration>,
    ) -> (ClipboardOffer, Output) {
        let mut out = self.begin();
        self.expire(now, &mut out);
        let bytes = image.bytes();
        let outcome = self.image_offer_outcome(&image, now);
        if outcome == ClipboardOffer::Sent {
            let (width, height) = (image.width, image.height);
            let formats = image_offer_formats(image.original_format());
            let count = formats.len();
            self.send_offer(formats, Held::Image(image), now, &mut out);
            log::debug!(
                "[cliprdr] Format List of {count} formats sent, offering an image {width}x{height} of \
                 {bytes} bytes"
            );
        } else {
            log::debug!("[cliprdr] offer of an image of {bytes} bytes not sent: {outcome:?}");
        }
        (outcome, out)
    }

    /// The frontend empties the remote clipboard
    /// (docs/design/2026-10-24-file-transfer-settings.md, 4): an offer of
    /// the empty text, its list CF_UNICODETEXT alone and its data the closing
    /// NUL alone (2.2.5.2), so a paste on the remote desktop inserts nothing.
    /// Not an empty Format List, which grd 51 answers OK and leaves the
    /// remote copy as it was: it sets its selection only for a list that
    /// names a format (`grd_clipboard_update_server_mime_type_list`). Its
    /// own call, since [`offer`](Self::offer) refuses an empty text as
    /// [`ClipboardOffer::Empty`], so that a frontend cannot clear by
    /// accident. In every other respect it is a text offer: refused where
    /// one is, for the direction or the channel not being ready, and once
    /// sent the offer it replaces, the remote's files and the answer in
    /// flight go as they do for one. Never `AlreadyThere`: no delivery is
    /// empty, so none can be its echo.
    pub(crate) fn clear(&mut self, now: Option<Duration>) -> (ClipboardOffer, Output) {
        let mut out = self.begin();
        self.expire(now, &mut out);
        let outcome = if !self.direction.allows_to_remote() {
            ClipboardOffer::NotShared
        } else if !self.ready {
            ClipboardOffer::NotReady
        } else {
            ClipboardOffer::Sent
        };
        if outcome == ClipboardOffer::Sent {
            self.send_offer(
                text_offer_formats(),
                Held::Text(ClipboardTextOffered::new(encode_unicode_text(""))),
                now,
                &mut out,
            );
            log::debug!("[cliprdr] Format List of 1 format sent, clearing the remote clipboard");
        } else {
            log::debug!("[cliprdr] clear of the remote clipboard not sent: {outcome:?}");
        }
        (outcome, out)
    }

    /// An offer's Format List goes, and what it offers is kept to answer the
    /// server's requests.
    fn send_offer(
        &mut self,
        formats: Vec<Format>,
        held: Held,
        now: Option<Duration>,
        out: &mut Output,
    ) {
        // A range the frontend was answering is of the offer this replaces:
        // failed before the new list goes, so the server reads them in order.
        self.fail_pending_ranges(out);
        out.send(&Pdu::FormatList(formats), self.long_names);
        self.offers_awaiting = self.offers_awaiting.saturating_add(1);
        self.offer_sent = now;
        self.offer = Some(held);
        self.input_since_offer = false;
        self.offer_asked = false;
        self.offer_lost = false;
        // The remote's files are no longer its clipboard's once ours is.
        self.drop_remote_files(out);
        // grd fetches an offer at once and sends no list for it, so this is
        // the one sign that the remote no longer holds a delivery, nor what a
        // fetch in flight was sent for: that answer, and any list waiting for
        // its own request, would write the remote's older clipboard over the
        // user's newer local copy.
        if let Some(delivered) = &mut self.delivered {
            delivered.moved_on = true;
        }
        self.supersede();
    }

    /// The direction changed mid-session. No PDU carries it: away from "to
    /// the remote" the offer is forgotten, so a later request gets FAIL, and
    /// away from "to this computer" an answer in flight is dropped when it
    /// comes. Lists that came meanwhile are not fetched when text may come
    /// again: that would write the remote's older clipboard over the local
    /// one, as a fetch at connect would.
    pub(crate) fn set_direction(&mut self, direction: ClipboardDirection) {
        let old = std::mem::replace(&mut self.direction, direction);
        if old.allows_to_remote() && !direction.allows_to_remote() && self.offer.take().is_some() {
            log::debug!("[cliprdr] the offer is forgotten: nothing goes to the remote now");
            // The server's range request, if one waits, is failed with the
            // next output: this call has none to return.
            let mut deferred = std::mem::take(&mut self.deferred);
            self.fail_pending_ranges(&mut deferred);
            self.deferred = deferred;
        }
        if old.allows_to_local() && !direction.allows_to_local() {
            self.supersede();
            let mut deferred = std::mem::take(&mut self.deferred);
            self.drop_remote_files(&mut deferred);
            self.deferred = deferred;
        }
        log::debug!("[cliprdr] direction {direction}");
    }

    /// The largest text that crosses either way from here on, in bytes on
    /// the wire, held to [`MAX_CLIPBOARD_TEXT_BYTES`]: the next offer is
    /// measured against it, and the next text delivered, an answer already
    /// in flight included. Nothing is sent and nothing forgotten: a text
    /// offered under a larger limit is still the remote clipboard's, and
    /// still answered.
    pub(crate) fn set_text_limit(&mut self, bytes: usize) {
        self.text_limit = bytes.min(MAX_CLIPBOARD_TEXT_BYTES);
        log::debug!("[cliprdr] text limit {} bytes", self.text_limit);
    }

    /// The largest text that crosses either way, in bytes on the wire.
    pub(crate) fn text_limit(&self) -> usize {
        self.text_limit
    }

    /// The text the offer held holds, if it is a text's: what a frontend
    /// compares a text it takes in pieces with as they come
    /// ([`ClipboardTextPieces::compare_with`];
    /// docs/design/2026-12-11-an-offer-sent-once.md).
    pub(crate) fn text_offered(&self) -> Option<ClipboardTextOffered> {
        match &self.offer {
            Some(Held::Text(text)) => Some(text.clone()),
            _ => None,
        }
    }

    /// Whether an offer's Format List still awaits the server's answer.
    /// Lists are answered in order, so while one does, the latest does.
    pub(crate) fn awaits_answer(&self) -> bool {
        self.offers_awaiting > 0
    }

    /// Whether the server has asked for the offer held since it was offered
    /// (`offer_asked`); false with none held.
    pub(crate) fn offer_asked(&self) -> bool {
        self.offer.is_some() && self.offer_asked
    }

    /// The answer to the offer held went after the server had most likely
    /// stopped waiting for it (`offer_lost`): the same offer made again is
    /// sent anew. Nothing is sent now, and the offer still answers the
    /// server's requests.
    pub(crate) fn answer_late(&mut self) {
        if self.offer.is_some() && !self.offer_lost {
            self.offer_lost = true;
            log::debug!(
                "[cliprdr] the offer's answer went late: the server may hold no copy, so the \
                 offer made again is sent anew"
            );
        }
    }

    /// The control-character mode changed mid-session: the next text
    /// delivered, an answer already in flight included, is cleaned under it.
    /// Nothing is sent and nothing forgotten; the last delivery's digest
    /// stays, since it is of what the frontend wrote.
    pub(crate) fn set_controls(&mut self, controls: ClipboardControls) {
        self.controls = controls;
        log::debug!("[cliprdr] control characters {controls}");
    }

    fn on_pdu(&mut self, pdu: ReceivedPdu, now: Option<Duration>, out: &mut Output) {
        match pdu {
            Pdu::Capabilities { general_flags } => {
                self.server_flags = general_flags;
                log::debug!("[cliprdr] server generalFlags {general_flags:#x}");
            }
            Pdu::MonitorReady => self.on_monitor_ready(now, out),
            Pdu::FormatList(list) => self.on_server_list(&list, now, out),
            Pdu::FormatListResponse { ok } => self.on_list_response(ok, out),
            Pdu::FormatDataRequest { format_id } => self.on_data_request(format_id, out),
            Pdu::FormatDataResponse(data) => {
                if matches!(self.fetch, Fetch::Idle) {
                    log::warn!(
                        "[cliprdr] a Format Data Response with no request in flight, ignored"
                    );
                } else {
                    self.end_fetch(data.map_or(Answer::Fail, Answer::Data), now, out);
                }
            }
            Pdu::FileContentsRequest {
                stream_id,
                index,
                request,
                ..
            } => self.on_file_request(stream_id, index, request, out),
            Pdu::FileContentsResponse { stream_id, data } => {
                self.on_file_response(stream_id, data, out);
            }
            // 3.1.5.1: an unexpected PDU is ignored.
            Pdu::Other { msg_type } => log::debug!("[cliprdr] msgType {msg_type:#06x} ignored"),
        }
    }

    /// A message the parser refused. It is dropped with a warning naming its
    /// type and lengths, where 3.1.5.1's SHOULD would drop the connection and
    /// the session with it; and whatever the other end waits on is settled,
    /// so neither end stalls.
    fn on_malformed(
        &mut self,
        kind: Option<u16>,
        err: &RdpError,
        now: Option<Duration>,
        out: &mut Output,
    ) {
        log::warn!("[cliprdr] malformed PDU dropped: {err}");
        self.on_unreadable(kind, now, out);
    }

    /// What a server message of `kind` that could not be read is owed:
    /// malformed, or past the cap.
    fn on_unreadable(&mut self, kind: Option<u16>, now: Option<Duration>, out: &mut Output) {
        match kind {
            // The default set (2.2.2.1.1.1), which is no long names.
            Some(CB_CLIP_CAPS) => self.server_flags = 0,
            // 3.1.5.2.2: a list that could not be processed is failed; the
            // remote clipboard has moved on all the same.
            Some(CB_FORMAT_LIST) => {
                out.send(&Pdu::FormatListResponse { ok: false }, self.long_names);
                self.remote_moved_on(out);
                self.supersede();
            }
            // grd waits 4 s on an answer and serialises its requests behind it.
            Some(CB_FORMAT_DATA_REQUEST) => {
                out.send(&Pdu::FormatDataResponse(None), self.long_names);
            }
            Some(CB_FORMAT_DATA_RESPONSE) => self.end_fetch(Answer::Lost, now, out),
            // Its stream id is unreadable, so no request can be matched: the
            // fetch in flight, if one, ends as lost.
            Some(CB_FILECONTENTS_RESPONSE) => self.end_file_fetch(FileFailed::Failed, out),
            _ => {}
        }
    }

    /// The server asks for a range or the size of an offered file (3.1.5.4.6):
    /// a size is answered from the offer at once; a range goes to the
    /// frontend, which holds the bytes, up to [`MAX_PENDING_RANGES`] waiting
    /// at once; anything else is FAIL (3.1.5.4.7): no file offer, an index
    /// outside it, a directory, more than [`MAX_PENDING_RANGES`] waiting, or a
    /// second request on a stream id already waiting.
    fn on_file_request(
        &mut self,
        stream_id: u32,
        index: i32,
        request: FileRequest,
        out: &mut Output,
    ) {
        let file = match &self.offer {
            Some(Held::Files(offer)) => usize::try_from(index)
                .ok()
                .and_then(|i| offer.files().get(i).map(|f| (i, f))),
            _ => None,
        };
        let fail = |out: &mut Output, long_names: bool, why: &str| {
            log::debug!("[cliprdr] File Contents Request stream {stream_id} failed: {why}");
            out.send(
                &Pdu::FileContentsResponse {
                    stream_id,
                    data: None,
                },
                long_names,
            );
        };
        let Some((index, file)) = file else {
            fail(out, self.long_names, "no such entry in the offer");
            return;
        };
        match request {
            FileRequest::Size => {
                let size = if file.directory {
                    0
                } else {
                    file.size.unwrap_or(0)
                };
                log::debug!(
                    "[cliprdr] File Contents Request stream {stream_id} for the size of entry {index}, \
                     answered {size}"
                );
                out.send(
                    &Pdu::FileContentsResponse {
                        stream_id,
                        data: Some(ClipboardBytes::from(size.to_le_bytes().to_vec())),
                    },
                    self.long_names,
                );
            }
            FileRequest::Range { .. } if file.directory => {
                fail(out, self.long_names, "the entry is a directory");
            }
            // The one cap on a range either way (`fetch_file_range` asks for
            // no more): MS-RDPECLIP 2.2.5.3 names no maximum for cbRequested,
            // and an unbounded one had the frontend read, and the wasm copy
            // three times over, as much of the file as the server named
            // (audit 2026-10-22, BUG-002). grd asks 128 KiB a round trip, the
            // spec's 4.4.3.2 asks 65,536. Never clamped: a shorter answer is
            // the file's end (2.2.5.4), so a cut would be a silent truncation.
            FileRequest::Range { len, .. } if len == 0 || len > MAX_FILE_RANGE_BYTES => {
                log::warn!(
                    "[cliprdr] File Contents Request stream {stream_id} asks {len} bytes of entry \
                     {index}, past the {MAX_FILE_RANGE_BYTES}-byte range this client serves, failed"
                );
                fail(out, self.long_names, "the range is past the cap, or empty");
            }
            FileRequest::Range { .. } if self.pending_ranges.len() >= MAX_PENDING_RANGES => {
                log::warn!(
                    "[cliprdr] File Contents Request stream {stream_id} while \
                     {MAX_PENDING_RANGES} wait on the frontend, failed"
                );
                fail(out, self.long_names, "too many ranges at once");
            }
            FileRequest::Range { .. }
                if self.pending_ranges.iter().any(|p| p.stream_id == stream_id) =>
            {
                log::warn!(
                    "[cliprdr] File Contents Request stream {stream_id} while a request of that \
                     stream waits on the frontend, failed"
                );
                fail(out, self.long_names, "a stream already waiting");
            }
            FileRequest::Range { offset, len } => {
                log::debug!(
                    "[cliprdr] File Contents Request stream {stream_id} for {len} bytes from {offset} \
                     of entry {index}, handed to the frontend"
                );
                self.pending_ranges.push(PendingRange { stream_id, len });
                out.events.push(ClipboardEvent::FileRangeRequested {
                    stream_id,
                    index,
                    offset,
                    len,
                });
            }
        }
    }

    /// The answer to the fetch in flight, by its stream id (3.1.5.4.8): a
    /// size as a u64, a range's bytes, or FAIL; one for another id is
    /// ignored.
    fn on_file_response(&mut self, stream_id: u32, data: Option<ClipboardBytes>, out: &mut Output) {
        let Some(fetch) = self
            .file_fetch
            .take_if(|fetch| fetch.stream_id == stream_id)
        else {
            log::debug!(
                "[cliprdr] File Contents Response stream {stream_id} answers no fetch in flight, \
                 ignored"
            );
            return;
        };
        let event = match (fetch.request, data) {
            (_, None) => {
                log::debug!("[cliprdr] the server failed File Contents Request stream {stream_id}");
                ClipboardEvent::FileFailed {
                    stream_id,
                    reason: FileFailed::Failed,
                }
            }
            (FileRequest::Size, Some(data)) => match data.as_slice().first_chunk::<8>() {
                Some(size) if data.len() == 8 => {
                    let size = u64::from_le_bytes(*size);
                    log::debug!(
                        "[cliprdr] File Contents Response stream {stream_id}: entry {} is {size} bytes",
                        fetch.index
                    );
                    ClipboardEvent::FileSize {
                        stream_id,
                        index: fetch.index,
                        size,
                    }
                }
                _ => {
                    log::warn!(
                        "[cliprdr] File Contents Response stream {stream_id} carries {} bytes for a \
                         size, not 8",
                        data.len()
                    );
                    ClipboardEvent::FileFailed {
                        stream_id,
                        reason: FileFailed::Failed,
                    }
                }
            },
            (FileRequest::Range { offset, len }, Some(data)) => {
                if data.len() > len as usize {
                    log::warn!(
                        "[cliprdr] File Contents Response stream {stream_id} carries {} bytes, more \
                         than the {len} asked for",
                        data.len()
                    );
                    ClipboardEvent::FileFailed {
                        stream_id,
                        reason: FileFailed::TooLarge { bytes: data.len() },
                    }
                } else {
                    log::debug!(
                        "[cliprdr] File Contents Response stream {stream_id}: {} bytes from {offset} of \
                         entry {}",
                        data.len(),
                        fetch.index
                    );
                    ClipboardEvent::FileData {
                        stream_id,
                        index: fetch.index,
                        offset,
                        bytes: data,
                    }
                }
            }
        };
        out.events.push(event);
    }

    /// 3.2.5.1.2: this client's capabilities, then its first Format List. A
    /// Monitor Ready after the first starts the channel over, and what was in
    /// flight or held for the server before it ends, the frontend hearing of
    /// each.
    fn on_monitor_ready(&mut self, now: Option<Duration>, out: &mut Output) {
        // 3.2.5.1.3: long names only when the server set them, and both ends
        // then agree on the form.
        self.long_names = self.server_flags & CB_USE_LONG_FORMAT_NAMES != 0;
        let mut general_flags = if self.long_names {
            CB_USE_LONG_FORMAT_NAMES
        } else {
            0
        };
        // Decision 1: files as streams, with no source paths.
        if self.files {
            general_flags |= CB_STREAM_FILECLIP_ENABLED | CB_FILECLIP_NO_FILE_PATHS;
        }
        // Sent even when the server sent none, where 3.2.5.1.2 sends them only
        // "if it received the capabilities": FreeRDP's server assumes long
        // names from a client that stays silent, where 2.2.2.1 defaults to
        // short, and so misreads it.
        out.send(&Pdu::Capabilities { general_flags }, self.long_names);
        // Always empty, whatever the local clipboard holds, where 3.2.5.1.2
        // sends what is "currently available" to put the clipboards in sync:
        // a first offer overwrites the user's remote clipboard (spike A).
        out.send(&Pdu::FormatList(Vec::new()), self.long_names);
        log::debug!("[cliprdr] Format List of 0 formats sent");
        // The first of a login is the server's clipboard starting, which
        // the frontend shows (SC-10); a later one is a restart, said by
        // what it drops.
        if !self.ready {
            out.events.push(ClipboardEvent::Started);
        }
        self.ready = true;
        self.answered = false;
        self.first_list_awaiting = true;
        self.offers_awaiting = 0;
        self.offer_sent = None;
        self.intent = Intent::None;
        self.delivered = None;
        // The request in flight goes unanswered, the restarted server owing
        // it nothing, and the frontend hears the copy was not brought here,
        // as of any answer lost, if it waits on that answer or on the newer
        // list whose request waited behind it, which does not go (Q2-10,
        // docs/audit/2026-11-06-release-review).
        if let Fetch::InFlight { deliver, next, .. } = &mut self.fetch {
            log::debug!("[cliprdr] Monitor Ready again: the request in flight is dropped");
            *deliver |= next.take().is_some();
            self.end_fetch(Answer::Lost, now, out);
        }
        // A file fetch in flight ends failed so the page hears why and stops
        // waiting; this restart dropped the answer it was owed (R1-66,
        // docs/audit/2026-11-06-release-review). `drop_remote_files` forgets
        // the list too.
        self.drop_remote_files(out);
        // This computer's offer is forgotten, and the server's requests for
        // it that wait on the frontend go unanswered, since the restarted
        // server asks nothing of them; the frontend hears it, so a send of
        // files it shows ends, where it stood at its last percentage until
        // the next copy (Q2-10).
        let dropped = self.offer.take().is_some() || !self.pending_ranges.is_empty();
        self.pending_ranges.clear();
        if dropped {
            log::debug!("[cliprdr] Monitor Ready again: this computer's offer is forgotten");
            out.events.push(ClipboardEvent::OfferDropped);
        }
        // The server's side starts over too, and what it owed before is not
        // counted on: a server that still sent it would have its answer
        // taken for the next request's, one that did not would otherwise
        // have every later answer taken for an older request's.
        self.owed.clear();
        log::debug!(
            "[cliprdr] ready: direction {}, control characters {}, long format names {}, \
             images {}, files {}",
            self.direction,
            self.controls,
            self.long_names,
            self.images,
            self.files
        );
    }

    /// A Format List Response answers the oldest list still awaiting one.
    fn on_list_response(&mut self, ok: bool, out: &mut Output) {
        if self.first_list_awaiting {
            self.first_list_awaiting = false;
            self.answered = true;
            if ok {
                log::debug!("[cliprdr] the server answered the first Format List");
            } else {
                log::warn!("[cliprdr] the server failed the first Format List");
            }
        } else if self.offers_awaiting > 0 {
            self.offers_awaiting -= 1;
            let latest = self.offers_awaiting == 0;
            if !ok {
                log::warn!("[cliprdr] the server failed a Format List offering ours");
                // 3.1.5.2.4: requests for a failed list's formats get FAIL.
                // Only the latest offer is held, and an older list's failure
                // says nothing of a newer one the server has yet to answer.
                if latest {
                    self.offer = None;
                }
            }
            // The latest offer's answer alone, for the same reason: grd sets
            // its selection before it answers, so after an OK a paste on the
            // remote desktop reads this offer, and a frontend that waits to
            // paste must not take an older list's answer for it
            // (docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md,
            // 1 and 3). An offer forgotten since, by a direction that no
            // longer sends, is answered not OK: every request for it is
            // FAILed, so a paste there would get nothing.
            if latest {
                out.events.push(ClipboardEvent::OfferAnswered {
                    ok: ok && self.offer.is_some(),
                });
            }
        } else {
            log::debug!("[cliprdr] a Format List Response with no list awaiting one, ignored");
        }
    }

    fn on_server_list(&mut self, list: &ReceivedList, now: Option<Duration>, out: &mut Output) {
        // OK for every list, fetched or not, where 3.1.5.2.2 sends OK only for
        // formats "placed on the local system clipboard", which a text-only
        // client never does: grd serves a request only for a list answered OK
        // (`handle_format_list_response`), and holds one it has no answer to.
        out.send(&Pdu::FormatListResponse { ok: true }, self.long_names);
        let ids: Vec<u32> = list.first.iter().map(|f| f.id).collect();
        log::debug!(
            "[cliprdr] server Format List of {} formats, ids {ids:?}",
            list.count
        );
        if list.png.is_some() || list.dibv5 || list.dib || list.jpeg.is_some() || list.gif.is_some()
        {
            // The image formats this client reads, by id and by the names
            // matched, never any other name past the first 16.
            let id = |found: Option<u32>| {
                found.map_or_else(|| "none".to_string(), |id| format!("0x{id:04x}"))
            };
            log::debug!(
                "[cliprdr] the list has images: PNG {}, CF_DIBV5 {}, CF_DIB {}, JPEG {}, GIF {}",
                id(list.png),
                list.dibv5,
                list.dib,
                id(list.jpeg),
                id(list.gif)
            );
        }
        // Lists that cross. A static channel delivers in order, and a
        // Format List's recipient "has to update its local system clipboard
        // ... and then send the Format List Response PDU in response"
        // (MS-RDPECLIP 1.3.2.2.1; 3.1.5.2.2, "the recipient MUST send a
        // Format List Response PDU"), so a server list that reaches us
        // before the answer to our latest offer was sent before the server
        // took that offer. There ours came second: ours is what the remote
        // clipboard holds now, the server asks us for it, and its own list
        // names a clipboard it has already put ours over. So such a list
        // moves nothing on, is not fetched and is said to no frontend. The
        // specification says nothing of lists that cross; this is what the
        // order on the channel means, and what gnome-remote-desktop 51.0
        // does, measured on 2026-12-07: taken for a newer copy on the remote
        // desktop, as every server list was, the offer was forgotten here
        // and each request for it answered FAIL, so a paste there gave
        // nothing. It announces the clipboard it holds straight after
        // answering a connection's first list, which is when a page back
        // from a reconnect offers the copy made meanwhile: on a path longer
        // than a LAN, every time (docs/design/2026-10-19-reconnect.md, Lists
        // that cross).
        if self.crossed_ours(now) {
            log::debug!(
                "[cliprdr] the server sent its Format List before it read ours: ours is the \
                 newer there and stays offered"
            );
            return;
        }
        self.remote_moved_on(out);
        // What the remote clipboard holds now, by kind, for every list
        // answered OK, fetched or not: a copy made with the mouse alone
        // follows no key and is not fetched, and the frontend still shows
        // that the remote clipboard changed
        // (docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 3).
        // Ahead of anything its fetch brings. With whether it is the
        // person's own copy, by the rule a fetch is held to and apart from
        // the direction, which `skip` looks at first: a copy under Only to
        // the remote desktop is still newer than this computer's clipboard
        // (Q1-21, docs/audit/2026-11-06-release-review/).
        let intent = self.answered && self.intent_holds(now);
        out.events.push(ClipboardEvent::RemoteList {
            text: list.has_unicode_text,
            image: list.png.is_some()
                || list.dibv5
                || list.dib
                || list.jpeg.is_some()
                || list.gif.is_some(),
            files: list.files.is_some(),
            other: list.other,
            intent,
        });
        let want = self.choose(list);
        match self.skip(want, now) {
            Some(skip) => {
                log::debug!("[cliprdr] Format List not fetched: {}", skip.reason());
                // Whatever keeps this list from being fetched, the remote
                // clipboard has moved on from what an answer in flight brings.
                self.supersede();
                if skip == Skip::NoFormat {
                    out.events
                        .push(ClipboardEvent::NotCopied(NotCopied::NoText));
                }
            }
            // Fetched at once, a departure from MS-RDPECLIP 1.3.1.4, which
            // keeps the data back until "a paste operation is executed":
            // a browser cannot hand the local clipboard a
            // promise to render later, so the text is fetched when its list
            // arrives, and only then.
            None => {
                let want = want.unwrap_or(Want::TEXT);
                let then: Vec<Want> = if want.kind.is_image() {
                    self.images_of(list).into_iter().skip(1).collect()
                } else {
                    Vec::new()
                };
                match &mut self.fetch {
                    Fetch::Idle => self.request(want, then, now, out),
                    Fetch::InFlight { deliver, next, .. } => {
                        *deliver = false;
                        *next = Some((want, then));
                    }
                }
            }
        }
    }

    /// What a server list is fetched for, if anything: with files, a file
    /// list wins (docs/design/2026-10-22-files-through-the-clipboard.md, 2);
    /// with images, an image wins (D3), PNG before CF_DIBV5 before CF_DIB
    /// (D2), then JPEG before GIF (docs/design/2026-10-25-clipboard-image-formats.md,
    /// 2: lossless and alpha-carrying first, and an application that copies
    /// an image lists what it has, so the first found is the best it
    /// offers), then text; without, text alone.
    fn choose(&self, list: &ReceivedList) -> Option<Want> {
        if let (true, Some(format_id)) = (self.files, list.files) {
            return Some(Want {
                format_id,
                kind: Kind::Files,
            });
        }
        let image = self.images_of(list).into_iter().next();
        image.or(list.has_unicode_text.then_some(Want::TEXT))
    }

    /// Every image format of `list` this client reads, best first, by
    /// `choose`'s ranking: what an image fetch falls back on, in turn, when
    /// the server fails a request (SC-28).
    fn images_of(&self, list: &ReceivedList) -> Vec<Want> {
        if !self.images {
            return Vec::new();
        }
        let png = list.png.map(|format_id| Want {
            format_id,
            kind: Kind::Png,
        });
        let dibv5 = list.dibv5.then_some(Want {
            format_id: CF_DIBV5,
            kind: Kind::Dib,
        });
        let dib = list.dib.then_some(Want {
            format_id: CF_DIB,
            kind: Kind::Dib,
        });
        let jpeg = list.jpeg.map(|format_id| Want {
            format_id,
            kind: Kind::Jpeg,
        });
        let gif = list.gif.map(|format_id| Want {
            format_id,
            kind: Kind::Gif,
        });
        [png, dibv5, dib, jpeg, gif].into_iter().flatten().collect()
    }

    /// Why a list is not fetched, the first reason that holds, or `None`.
    /// The missing text is the last reason looked at because it is the one
    /// the frontend hears of, as [`NotCopied::NoText`]: it says the user's
    /// copy had no text, which only a list that would otherwise be fetched
    /// can mean.
    fn skip(&self, want: Option<Want>, now: Option<Duration>) -> Option<Skip> {
        if !self.direction.allows_to_local() {
            Some(Skip::Direction)
        } else if !self.answered {
            Some(Skip::NotAnswered)
        } else if !self.intent_holds(now) {
            Some(Skip::NoIntent)
        } else if want.is_none() {
            Some(Skip::NoFormat)
        } else {
            None
        }
    }

    /// Decision 8: a list follows the user's own key or button by at most
    /// [`COPY_INTENT_WINDOW`], or, with no clock, any since the answer.
    fn intent_holds(&self, now: Option<Duration>) -> bool {
        match (self.intent, now) {
            (Intent::None, _) => false,
            (Intent::At(at), Some(now)) => now.saturating_sub(at) <= COPY_INTENT_WINDOW,
            (Intent::Shown | Intent::At(_), _) => true,
        }
    }

    /// 3.1.5.4.2 and 3.1.5.4.3: a format the offer held lists gets its
    /// data: CF_UNICODETEXT a text offer's, either of the two PNG ids an
    /// image offer's PNG, and CF_DIBV5 or CF_DIB the bitmap built now from
    /// its pixels, the V5 with the alpha. Anything else, or no offer, gets
    /// FAIL with no data.
    fn on_data_request(&mut self, format_id: u32, out: &mut Output) {
        let answer = match (&self.offer, format_id) {
            (Some(Held::Text(text)), CF_UNICODETEXT) => Some(text.to_bytes()),
            (Some(Held::Files(files)), FILE_LIST_ID) => Some(ClipboardBytes::from(files.packed())),
            (Some(Held::Image(image)), PNG_MIME_ID | PNG_ID) => Some(image.png.clone()),
            // The file the image was pasted from, under its own names
            // (docs/design/2026-10-25-clipboard-image-formats.md, 3).
            (Some(Held::Image(image)), JPEG_MIME_ID | JPEG_ID)
                if image.original_format() == Some(EncodedFormat::Jpeg) =>
            {
                image.original.as_ref().map(|(_, bytes)| bytes.clone())
            }
            (Some(Held::Image(image)), GIF_MIME_ID | GIF_ID)
                if image.original_format() == Some(EncodedFormat::Gif) =>
            {
                image.original.as_ref().map(|(_, bytes)| bytes.clone())
            }
            (Some(Held::Image(image)), CF_DIBV5) => Some(ClipboardBytes::from(build_dibv5(
                image.width,
                image.height,
                image.rgba.as_slice(),
            ))),
            (Some(Held::Image(image)), CF_DIB) => Some(ClipboardBytes::from(build_dib(
                image.width,
                image.height,
                image.rgba.as_slice(),
            ))),
            _ => None,
        };
        match &answer {
            Some(bytes) => log::debug!(
                "[cliprdr] the server asked for format {format_id}, answered with {} bytes",
                bytes.len()
            ),
            None => log::debug!("[cliprdr] the server asked for format {format_id}, answered FAIL"),
        }
        // Said for the workaround for gnome-remote-desktop's four seconds
        // alone (`Output::answer`): a text's answer or an image's, with
        // data. Not a file list's, which is a list of names and sizes and
        // whose files go by ranges of their own.
        let held = answer.is_some() && matches!(self.offer, Some(Held::Text(_) | Held::Image(_)));
        if answer.is_some() {
            self.offer_asked = true;
        }
        out.send(&Pdu::FormatDataResponse(answer), self.long_names);
        if held {
            out.answer = Some(Answered {
                message: out.messages.len() - 1,
                format: format_id,
                early: !self.input_since_offer,
            });
        }
    }

    /// Whether a server list that comes now crossed an offer of ours on its
    /// way (`on_server_list`): our latest offer's list still awaits its
    /// answer. Not for ever: an answer is waited for as long as a request's
    /// is ([`CLIPBOARD_REQUEST_TIMEOUT`]), and a list of the server's after
    /// that is a copy made there, as every list was before this rule, so a
    /// server that answered no list of ours would lose an offer to its own
    /// copy as before, and not every copy it makes for the rest of the
    /// session. Without a clock nothing expires, as for a request.
    fn crossed_ours(&self, now: Option<Duration>) -> bool {
        if self.offers_awaiting == 0 {
            return false;
        }
        match (self.offer_sent, now) {
            (Some(sent), Some(now)) => now.saturating_sub(sent) <= CLIPBOARD_REQUEST_TIMEOUT,
            _ => true,
        }
    }

    /// A server list means the remote clipboard has changed: an offer of ours
    /// is no longer on it, and a delivered text may not be either.
    fn remote_moved_on(&mut self, out: &mut Output) {
        if self.offer.take().is_some() {
            log::debug!("[cliprdr] the remote clipboard moved on: the offer is forgotten");
            self.fail_pending_ranges(out);
        }
        if let Some(delivered) = &mut self.delivered {
            delivered.moved_on = true;
        }
        self.drop_remote_files(out);
    }

    /// The answer in flight will not be delivered, and no list waits for its
    /// own request.
    fn supersede(&mut self) {
        if let Fetch::InFlight { deliver, next, .. } = &mut self.fetch {
            *deliver = false;
            *next = None;
        }
    }

    /// 2.2.5.1: a request for the format the server listed, by the id it
    /// listed it under.
    fn request(&mut self, want: Want, then: Vec<Want>, now: Option<Duration>, out: &mut Output) {
        out.send(
            &Pdu::FormatDataRequest {
                format_id: want.format_id,
            },
            self.long_names,
        );
        self.fetch = Fetch::InFlight {
            kind: want.kind,
            since: now,
            deliver: true,
            next: None,
            then,
        };
        match want.kind {
            Kind::Text => log::debug!("[cliprdr] Format Data Request for CF_UNICODETEXT sent"),
            Kind::Files => log::debug!(
                "[cliprdr] Format Data Request for the file list (0x{:04x}) sent",
                want.format_id
            ),
            Kind::Png => log::debug!(
                "[cliprdr] Format Data Request for PNG (0x{:04x}) sent",
                want.format_id
            ),
            Kind::Jpeg => log::debug!(
                "[cliprdr] Format Data Request for JPEG (0x{:04x}) sent",
                want.format_id
            ),
            Kind::Gif => log::debug!(
                "[cliprdr] Format Data Request for GIF (0x{:04x}) sent",
                want.format_id
            ),
            Kind::Dib => log::debug!(
                "[cliprdr] Format Data Request for {} sent",
                if want.format_id == CF_DIBV5 {
                    "CF_DIBV5"
                } else {
                    "CF_DIB"
                }
            ),
        }
    }

    /// An answer ended on the channel, `what` it came as: whether it is not
    /// the request in flight's, and so ignored. A stray chain answers no
    /// request, and an abandoned request's answer comes before the one in
    /// flight's, as it was asked for first.
    fn older_answer(&mut self, what: &str) -> bool {
        if std::mem::take(&mut self.stray) {
            log::debug!("[cliprdr] {what} begun before any request it could answer, ignored");
            true
        } else if self.owed.pop_front().is_some() {
            log::debug!("[cliprdr] {what} is the answer to an abandoned request, ignored");
            true
        } else {
            false
        }
    }

    /// A request with nothing arriving for longer than
    /// [`CLIPBOARD_REQUEST_TIMEOUT`] is abandoned, as FAIL would end it. Its
    /// answer is still owed (`owed`), and taken for no later request's when
    /// it comes.
    fn expire(&mut self, now: Option<Duration>, out: &mut Output) {
        self.expire_file_fetch(now, out);
        let Fetch::InFlight {
            since: Some(since),
            kind,
            ..
        } = &self.fetch
        else {
            return;
        };
        let kind = *kind;
        let Some(now) = now else {
            return;
        };
        if now.saturating_sub(*since) <= CLIPBOARD_REQUEST_TIMEOUT {
            return;
        }
        // What is known is the silence, not its cause: the server may not
        // have answered, or stopped halfway through an answer.
        let seconds = CLIPBOARD_REQUEST_TIMEOUT.as_secs();
        if self.abandoned_before {
            log::debug!(
                "[cliprdr] nothing arrived on the channel for {seconds} s while a request waited; \
                 abandoned"
            );
        } else {
            log::warn!(
                "[cliprdr] nothing arrived on the channel for {seconds} s while a request waited; \
                 abandoned"
            );
            self.abandoned_before = true;
        }
        self.owed.push_back(kind);
        self.end_fetch(Answer::Lost, Some(now), out);
    }

    /// A file fetch with nothing arriving for [`CLIPBOARD_REQUEST_TIMEOUT`]
    /// is abandoned as a text request is; its late answer, matched by its
    /// stream id, answers no fetch then and is ignored.
    fn expire_file_fetch(&mut self, now: Option<Duration>, out: &mut Output) {
        let (Some(fetch), Some(now)) = (&self.file_fetch, now) else {
            return;
        };
        let Some(since) = fetch.since else {
            return;
        };
        if now.saturating_sub(since) <= CLIPBOARD_REQUEST_TIMEOUT {
            return;
        }
        log::warn!(
            "[cliprdr] nothing arrived on the channel for {} s while file fetch stream {} waited; \
             abandoned",
            CLIPBOARD_REQUEST_TIMEOUT.as_secs(),
            fetch.stream_id
        );
        self.end_file_fetch(FileFailed::Failed, out);
    }

    /// Ends the request in flight, however it ended: a newer list's request
    /// goes in its place, or the frontend hears what became of it, unless its
    /// answer is no longer wanted.
    fn end_fetch(&mut self, answer: Answer, now: Option<Duration>, out: &mut Output) {
        let Fetch::InFlight {
            kind,
            deliver,
            next,
            mut then,
            ..
        } = std::mem::replace(&mut self.fetch, Fetch::Idle)
        else {
            log::debug!("[cliprdr] a lost or oversized message with no request in flight");
            return;
        };
        if let Some((want, then)) = next {
            log::debug!("[cliprdr] the answer is stale: a newer list's request goes");
            self.request(want, then, now, out);
            return;
        }
        if deliver && matches!(answer, Answer::Fail) && !then.is_empty() {
            log::debug!(
                "[cliprdr] the server failed the request; asking for the list's next image format"
            );
            let want = then.remove(0);
            self.request(want, then, now, out);
            return;
        }
        if !deliver {
            log::debug!(
                "[cliprdr] the answer is dropped: the remote clipboard moved on, or nothing may \
                 come here now"
            );
            return;
        }
        let event = match (answer, kind) {
            (Answer::Data(bytes), Kind::Text) => self.deliver(&bytes, now),
            (Answer::Data(bytes), kind @ (Kind::Png | Kind::Jpeg | Kind::Gif)) => {
                self.deliver_encoded(bytes, kind, now)
            }
            (Answer::Data(bytes), Kind::Dib) => self.deliver_dib(&bytes, now),
            (Answer::Data(bytes), Kind::Files) => self.deliver_files(&bytes),
            (Answer::Fail, _) => {
                log::debug!("[cliprdr] the server failed the request");
                ClipboardEvent::NotCopied(NotCopied::Failed)
            }
            (Answer::Dropped(announced), _) => ClipboardEvent::NotCopied(NotCopied::TooLarge {
                bytes: data_size(announced),
            }),
            (Answer::Lost, _) => ClipboardEvent::NotCopied(NotCopied::Failed),
        };
        out.events.push(event);
    }

    /// A Format Data Response's text, as the frontend gets it: decoded, then
    /// cleaned under the mode in force now, and recorded for the echo rule.
    fn deliver(&mut self, bytes: &ClipboardBytes, now: Option<Duration>) -> ClipboardEvent {
        if bytes.len() > self.text_limit {
            warn_text_past_the_cap(bytes.len(), self.text_limit);
            return ClipboardEvent::NotCopied(NotCopied::TooLarge { bytes: bytes.len() });
        }
        let (text, removed) =
            clean_remote_text(decode_unicode_text(bytes.as_slice()), self.controls);
        log::debug!(
            "[cliprdr] remote text of {} bytes, {removed} characters removed ({})",
            bytes.len(),
            self.controls
        );
        // Never empty: a frontend that wrote an empty text would clear the
        // user's clipboard, and a text the mode empties had nothing to give.
        if text.is_empty() {
            return ClipboardEvent::NotCopied(NotCopied::NoText);
        }
        let normal = normalise(text.as_str());
        self.delivered = Some(Delivered {
            digest: Digest32::Text {
                sha: digest_of_normal(&normal),
                len: normal.len(),
            },
            at: now,
            moved_on: false,
        });
        ClipboardEvent::RemoteText(text)
    }

    /// A response's Packed File List, validated and kept for the fetches to
    /// come (docs/design/2026-10-22-files-through-the-clipboard.md, 3 and 4).
    /// Files set no echo digest: a delivered list is never offered back by a
    /// frontend on its own.
    fn deliver_files(&mut self, data: &ClipboardBytes) -> ClipboardEvent {
        if data.is_empty() {
            return ClipboardEvent::NotCopied(NotCopied::Failed);
        }
        match parse_file_list(data.as_slice()) {
            // A well-formed list of no entries copies nothing, as an empty
            // text does not (BUG-013): an offer of no files would ring the
            // bar for nothing to save.
            Ok(list) if list.is_empty() => {
                log::debug!("[cliprdr] remote file list of no entries, not copied");
                ClipboardEvent::NotCopied(NotCopied::NoText)
            }
            Ok(list) => {
                log::debug!(
                    "[cliprdr] file list of {} entries, {} bytes in all, delivered",
                    list.len(),
                    list.total_bytes()
                );
                self.remote_files = Some(list.clone());
                ClipboardEvent::RemoteFiles(list)
            }
            Err(FileListError::TooMany { count }) => {
                log::warn!(
                    "[cliprdr] remote file list of {count} entries is past the {} cap, not copied",
                    super::MAX_CLIPBOARD_FILES
                );
                ClipboardEvent::NotCopied(NotCopied::TooManyFiles { count })
            }
            Err(err @ FileListError::Length { .. }) => {
                log::warn!("[cliprdr] remote {err}, not copied");
                ClipboardEvent::NotCopied(NotCopied::Failed)
            }
            Err(err @ FileListError::BadName { .. }) => {
                log::warn!("[cliprdr] remote {err}, not copied");
                ClipboardEvent::NotCopied(NotCopied::Unsupported)
            }
        }
    }

    /// A response's PNG, JPEG or GIF, passed through in the message's own
    /// buffer once its header says what it is and that its pixels fit the
    /// cap: the PNG's IHDR (PNG 11.2.1), the JPEG's frame header (ITU-T T.81
    /// B.2.2) or the GIF's logical screen and first image descriptors
    /// (GIF89a, 18 and 20), since the frontend decodes it and a small file
    /// can declare a huge picture
    /// (docs/design/2026-10-25-clipboard-image-formats.md, 2).
    fn deliver_encoded(
        &mut self,
        bytes: ClipboardBytes,
        kind: Kind,
        now: Option<Duration>,
    ) -> ClipboardEvent {
        if let Some(refused) = image_bytes_refused(bytes.len()) {
            return refused;
        }
        let (name, size) = match kind {
            Kind::Jpeg => ("image/jpeg", jpeg_size(bytes.as_slice())),
            Kind::Gif => ("image/gif", gif_size(bytes.as_slice())),
            _ => ("image/png", png_size(bytes.as_slice())),
        };
        let Some((width, height)) = size else {
            log::debug!(
                "[cliprdr] remote {name} of {} bytes has no header this client reads, not copied",
                bytes.len()
            );
            return ClipboardEvent::NotCopied(NotCopied::Unsupported);
        };
        let pixels = rgba_len(width, height);
        if pixels > MAX_CLIPBOARD_IMAGE_BYTES {
            warn_image_past_the_cap(pixels);
            return ClipboardEvent::NotCopied(NotCopied::TooLarge { bytes: pixels });
        }
        log::debug!(
            "[cliprdr] {name} {width}x{height} of {} bytes delivered",
            bytes.len()
        );
        self.delivered = Some(Delivered {
            digest: Digest32::Encoded(Sha256::digest(bytes.as_slice()).into()),
            at: now,
            moved_on: false,
        });
        ClipboardEvent::RemoteImage(match kind {
            Kind::Jpeg => ClipboardImage::Jpeg {
                width,
                height,
                jpeg: bytes,
            },
            Kind::Gif => ClipboardImage::Gif {
                width,
                height,
                gif: bytes,
            },
            _ => ClipboardImage::Png {
                width,
                height,
                png: bytes,
            },
        })
    }

    /// A response's DIB, decoded to RGBA.
    fn deliver_dib(&mut self, dib: &ClipboardBytes, now: Option<Duration>) -> ClipboardEvent {
        if let Some(refused) = image_bytes_refused(dib.len()) {
            return refused;
        }
        let image = match parse_dib(dib.as_slice(), MAX_CLIPBOARD_IMAGE_BYTES) {
            Ok(image) => image,
            Err(DibError::Unsupported(refusal)) => {
                log::debug!(
                    "[cliprdr] remote DIB of {} bytes not read: {refusal}",
                    dib.len()
                );
                return ClipboardEvent::NotCopied(NotCopied::Unsupported);
            }
            Err(DibError::TooLarge { bytes }) => {
                warn_image_past_the_cap(bytes);
                return ClipboardEvent::NotCopied(NotCopied::TooLarge { bytes });
            }
        };
        log::debug!(
            "[cliprdr] DIB {}x{} ({} bytes) delivered",
            image.width,
            image.height,
            image.pixels.len()
        );
        self.delivered = Some(Delivered {
            digest: Digest32::Rgba(rgba_digest(image.width, image.height, &image.pixels)),
            at: now,
            moved_on: false,
        });
        ClipboardEvent::RemoteImage(ClipboardImage::Rgba {
            width: image.width,
            height: image.height,
            pixels: ClipboardBytes::from(image.pixels),
        })
    }

    /// What an offer of `text` comes to.
    fn offer_outcome(&self, text: &ClipboardTextPieces, now: Option<Duration>) -> ClipboardOffer {
        if !self.direction.allows_to_remote() {
            return ClipboardOffer::NotShared;
        }
        if !self.ready {
            return ClipboardOffer::NotReady;
        }
        // The size first. It stops at the first NUL, as the normal form
        // does, so an empty text is never too large.
        let bytes = text.wire_len();
        if text.over() || bytes > self.text_limit {
            return ClipboardOffer::TooLarge { bytes };
        }
        if text.normal_len() == 0 {
            return ClipboardOffer::Empty;
        }
        // The echo rule: the text last delivered from the remote is still on
        // the remote clipboard, often with richer formats a plain-text offer
        // would replace, until a newer server list or an offer of ours; and
        // within ECHO_WINDOW of the delivery it is the frontend's own write
        // coming back. The lengths first: the digest is a pass over the
        // text, which only a text of the delivered one's length is worth.
        let same = |d| match d {
            Digest32::Text { sha, len } => len == text.normal_len() && sha == text.normal_digest(),
            Digest32::Encoded(_) | Digest32::Rgba(_) => false,
        };
        if self.is_echo(same, now) {
            return ClipboardOffer::AlreadyThere;
        }
        // The text the remote clipboard has from us already, for pieces the
        // frontend compared as they came, a paste that may find it there:
        // listed again, gnome-remote-desktop would drop its copy and ask for
        // the text anew (docs/design/2026-12-11-an-offer-sent-once.md). Not
        // once its answer went late, the server then perhaps holding none.
        if let Some(Held::Text(held)) = &self.offer {
            if !self.offer_lost && text.still_offered(held) {
                return ClipboardOffer::StillOffered;
            }
        }
        ClipboardOffer::Sent
    }

    /// What an offer of `image` comes to: the text's order, the cap the
    /// image's, the echo rule by the digest of its PNG against a delivered
    /// PNG's, or of its pixels against a delivered DIB's, and the image the
    /// offer still holds still offered.
    fn image_offer_outcome(
        &self,
        image: &ClipboardImageOffer,
        now: Option<Duration>,
    ) -> ClipboardOffer {
        if !self.images || !self.direction.allows_to_remote() {
            return ClipboardOffer::NotShared;
        }
        if !self.ready {
            return ClipboardOffer::NotReady;
        }
        let bytes = image.bytes();
        if bytes > MAX_CLIPBOARD_IMAGE_BYTES {
            return ClipboardOffer::TooLarge { bytes };
        }
        if image.png.is_empty() {
            return ClipboardOffer::Empty;
        }
        let echo = |d: Digest32| match d {
            Digest32::Encoded(d) => {
                d == <[u8; 32]>::from(Sha256::digest(image.png.as_slice()))
                    || image.original.as_ref().is_some_and(|(_, bytes)| {
                        d == <[u8; 32]>::from(Sha256::digest(bytes.as_slice()))
                    })
            }
            Digest32::Rgba(d) => d == rgba_digest(image.width, image.height, image.rgba.as_slice()),
            Digest32::Text { .. } => false,
        };
        if self.is_echo(echo, now) {
            return ClipboardOffer::AlreadyThere;
        }
        // The text's rule (docs/design/2026-12-11-an-offer-sent-once.md),
        // for an offer the frontend marked as made again: the same picture,
        // its sizes first, then its PNG, its pixels and the file it was
        // pasted from.
        if let Some(Held::Image(held)) = &self.offer {
            if image.again && !self.offer_lost && held.same_picture(image) {
                return ClipboardOffer::StillOffered;
            }
        }
        ClipboardOffer::Sent
    }

    /// The echo rule: what was last delivered from the remote is still on
    /// the remote clipboard, often with richer formats an offer would
    /// replace, until a newer server list or an offer of ours; and within
    /// ECHO_WINDOW of the delivery it is the frontend's own write coming
    /// back. `same` says whether an offer is what was delivered.
    fn is_echo(&self, same: impl FnOnce(Digest32) -> bool, now: Option<Duration>) -> bool {
        let Some(delivered) = &self.delivered else {
            return false;
        };
        let echo = match (delivered.at, now) {
            (Some(at), Some(now)) => now.saturating_sub(at) < ECHO_WINDOW,
            _ => false,
        };
        (!delivered.moved_on || echo) && same(delivered.digest)
    }
}

/// An image response whose data is past the image cap, or empty, which grd
/// sends for an empty selection with FAIL as for text (inferred): the event
/// for it, or `None` to read it.
fn image_bytes_refused(len: usize) -> Option<ClipboardEvent> {
    if len > MAX_CLIPBOARD_IMAGE_BYTES {
        warn_image_past_the_cap(len);
        Some(ClipboardEvent::NotCopied(NotCopied::TooLarge {
            bytes: len,
        }))
    } else if len == 0 {
        Some(ClipboardEvent::NotCopied(NotCopied::Failed))
    } else {
        None
    }
}

/// `width × height × 4`, saturated.
fn rgba_len(width: u32, height: u32) -> usize {
    let len = u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(4);
    usize::try_from(len).unwrap_or(usize::MAX)
}

/// The digest an RGBA image is compared by: SHA-256 of its width and
/// height, each a `u32` LE, then its pixels.
fn rgba_digest(width: u32, height: u32, pixels: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(width.to_le_bytes());
    hash.update(height.to_le_bytes());
    hash.update(pixels);
    hash.finalize().into()
}

/// The size of a copy's data in a chain that announced `announced` bytes:
/// the chain's length counts CLIPRDR_HEADER, and what is reported and
/// logged is the data's size, as for a response past the text cap, so that
/// `bytes` means one thing on both paths.
fn data_size(announced: usize) -> usize {
    announced.saturating_sub(HEADER_LEN)
}

/// The one line for a remote copy past its cap, read or dropped unread:
/// its kind and size, never a byte of it. A chain no request awaits is
/// said as text, as it always was, against the session's text limit,
/// `text_limit`.
fn warn_past_the_cap(kind: Option<Kind>, bytes: usize, text_limit: usize) {
    if kind.is_some_and(Kind::is_image) {
        warn_image_past_the_cap(bytes);
    } else {
        warn_text_past_the_cap(bytes, text_limit);
    }
}

fn warn_image_past_the_cap(bytes: usize) {
    log::warn!(
        "[cliprdr] remote clipboard image of {bytes} bytes is past the \
         {MAX_CLIPBOARD_IMAGE_BYTES}-byte cap, not copied"
    );
}

fn warn_text_past_the_cap(bytes: usize, limit: usize) {
    log::warn!(
        "[cliprdr] remote clipboard text of {bytes} bytes is past the {limit}-byte cap, not copied"
    );
}

/// The digest two texts are compared by: SHA-256 of the normal form
/// ([`normalise`]), so a platform that hands a written `a\nb` back as
/// `a\r\nb` compares equal.
fn digest_of_normal(normal: &str) -> [u8; 32] {
    Sha256::digest(normal.as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::cliprdr::pdu::{Format, Pdu};
    use crate::protocol::cliprdr::text::encode_unicode_text;

    use crate::testing::{
        marker_forms, GRD_CLIPRDR_CAPS, RDPECLIP_4_1_1, RDPECLIP_4_1_2, RDPECLIP_4_1_3,
        RDPECLIP_4_1_6, RDPECLIP_4_4_1, RDPECLIP_4_4_2,
    };
    use log::Level;
    use proptest::prelude::*;

    const OK: [u8; 8] = RDPECLIP_4_1_6;
    const FAIL: [u8; 8] = [0x03, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00];
    const DATA_FAIL: [u8; 8] = [0x05, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00];
    const EMPTY_LIST: [u8; 8] = [0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    const LONG_OFFER: [u8; 14] = [
        0x02, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, 0x0d, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];

    /// The session's clock, as a frontend injects it.
    fn at(ms: u64) -> Option<Duration> {
        Some(Duration::from_millis(ms))
    }

    fn list(ids: &[u32]) -> Vec<u8> {
        let formats = ids
            .iter()
            .map(|&id| Format {
                id,
                name: String::new(),
            })
            .collect();
        Pdu::FormatList(formats).build(true)
    }

    fn response(text: &str) -> Vec<u8> {
        Pdu::FormatDataResponse(Some(encode_unicode_text(text))).build(true)
    }

    fn request(format_id: u32) -> Vec<u8> {
        Pdu::FormatDataRequest { format_id }.build(true)
    }

    fn sent(out: &Output) -> Vec<Vec<u8>> {
        out.messages.iter().map(|m| m.as_slice().to_vec()).collect()
    }

    fn text(t: &str) -> ClipboardText {
        ClipboardText::from(t.to_string())
    }

    /// `s` offered again by a paste that may find the remote clipboard
    /// holding it from us already: pieces compared with the text held as
    /// they come, as the browser offers a paste in Chrome's automatic mode
    /// (docs/design/2026-12-11-an-offer-sent-once.md).
    fn again(h: &mut CliprdrHandler, s: &str, now: Option<Duration>) -> (ClipboardOffer, Output) {
        let mut pieces = ClipboardTextPieces::new(DEFAULT_CLIPBOARD_TEXT_BYTES, 0);
        pieces.compare_with(h.text_offered());
        pieces.push(s);
        h.offer_pieces(pieces, now)
    }

    fn remote_text(out: &Output) -> Option<String> {
        out.events.iter().find_map(|e| match e {
            ClipboardEvent::RemoteText(t) => Some(t.as_str().to_string()),
            _ => None,
        })
    }

    fn not_copied(out: &Output) -> Vec<NotCopied> {
        out.events
            .iter()
            .filter_map(|e| match e {
                ClipboardEvent::NotCopied(n) => Some(*n),
                _ => None,
            })
            .collect()
    }

    /// A handler through grd's init: its capabilities, Monitor Ready, and its
    /// OK to our empty first list.
    fn ready(direction: ClipboardDirection, controls: ClipboardControls) -> CliprdrHandler {
        ready_with(direction, controls, false)
    }

    fn ready_with(
        direction: ClipboardDirection,
        controls: ClipboardControls,
        images: bool,
    ) -> CliprdrHandler {
        let mut h = CliprdrHandler::new(direction, controls, images, false);
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(0));
        h.on_message(RDPECLIP_4_1_2.to_vec(), at(0));
        h.on_message(OK.to_vec(), at(0));
        h
    }

    fn both() -> CliprdrHandler {
        ready(ClipboardDirection::Both, ClipboardControls::Strip)
    }

    // ── files (docs/design/2026-10-22-files-through-the-clipboard.md) ────

    use crate::protocol::cliprdr::files::build_file_list;
    use crate::protocol::cliprdr::{ClipboardFile, ClipboardFileOffer, FileFailed, FileFetch};
    use crate::testing::{
        RDPECLIP_4_4_3_1, RDPECLIP_4_4_3_2, RDPECLIP_4_4_4_1, RDPECLIP_4_4_4_2, RDPECLIP_4_5_1,
    };

    /// A handler through grd's init with files on.
    fn ready_files(direction: ClipboardDirection) -> CliprdrHandler {
        let mut h = CliprdrHandler::new(direction, ClipboardControls::Strip, false, true);
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(0));
        h.on_message(RDPECLIP_4_1_2.to_vec(), at(0));
        h.on_message(OK.to_vec(), at(0));
        h
    }

    fn entry(name: &str, size: Option<u64>, directory: bool) -> ClipboardFile {
        ClipboardFile {
            path: name.split('\\').map(str::to_string).collect(),
            size,
            directory,
            modified: None,
        }
    }

    /// 4.5.4's two files, `File1.txt` of 44 bytes and `File2.txt` of 10.
    fn spec_files() -> Vec<ClipboardFile> {
        vec![
            entry("File1.txt", Some(44), false),
            entry("File2.txt", Some(10), false),
        ]
    }

    /// A server list naming CF_UNICODETEXT and 4.5.1's file list.
    fn files_list() -> Vec<u8> {
        Pdu::FormatList(vec![
            Format {
                id: CF_UNICODETEXT,
                name: String::new(),
            },
            Format {
                id: 0xC079,
                name: "FileGroupDescriptorW".to_string(),
            },
        ])
        .build(true)
    }

    /// 4.5.3: the request for the file list under its listed id.
    const FILE_LIST_REQUEST: [u8; 12] = [
        0x04, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x79, 0xc0, 0x00, 0x00,
    ];

    /// A remote copy of files, delivered: the list, our request for it and
    /// the server's answer, `files` packed.
    fn copy_files(
        h: &mut CliprdrHandler,
        files: &[ClipboardFile],
        now: Option<Duration>,
    ) -> Output {
        h.on_input(now);
        let asked = h.on_message(files_list(), now);
        assert_eq!(
            sent(&asked),
            [OK.to_vec(), FILE_LIST_REQUEST.to_vec()],
            "the file list is fetched first"
        );
        h.on_message(
            Pdu::FormatDataResponse(Some(ClipboardBytes::from(build_file_list(files)))).build(true),
            now,
        )
    }

    fn remote_files(out: &Output) -> Option<usize> {
        out.events.iter().find_map(|e| match e {
            ClipboardEvent::RemoteFiles(list) => Some(list.len()),
            _ => None,
        })
    }

    fn with_stream(dump: &[u8], stream_id: u32) -> Vec<u8> {
        let mut pdu = dump.to_vec();
        pdu[8..12].copy_from_slice(&stream_id.to_le_bytes());
        pdu
    }

    #[test]
    fn with_files_the_capabilities_carry_the_two_file_bits() {
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            true,
        );
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(0));
        let out = h.on_message(RDPECLIP_4_1_2.to_vec(), at(0));
        assert_eq!(
            sent(&out)[0],
            Pdu::Capabilities {
                general_flags: 0x0E
            }
            .build(true),
            "long names, stream file clip, no file paths"
        );
        // Without files, as before, byte for byte.
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(0));
        let out = h.on_message(RDPECLIP_4_1_2.to_vec(), at(0));
        assert_eq!(
            sent(&out)[0],
            Pdu::Capabilities {
                general_flags: 0x02
            }
            .build(true)
        );
    }

    #[test]
    fn a_list_with_files_is_fetched_as_files_and_delivered() {
        let mut h = ready_files(ClipboardDirection::Both);
        let out = copy_files(&mut h, &spec_files(), at(10));
        assert_eq!(remote_files(&out), Some(2));
        assert_eq!(
            h.remote_files.as_ref().map(|l| l.total_bytes()),
            Some(54),
            "held for the fetches"
        );
        // Without files, the same list fetches its text, as before.
        let mut h = both();
        h.on_input(at(10));
        let asked = h.on_message(files_list(), at(10));
        assert_eq!(sent(&asked), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
    }

    /// R1-66 (docs/audit/2026-11-06-release-review): a second Monitor Ready,
    /// which a restarted server clipboard sends (on Windows, rdpclip.exe
    /// restarted, the usual cure for a stuck clipboard), ends a file fetch in
    /// flight with FileFailed so the page stops waiting, rather than dropping
    /// it silently and leaving the download stuck.
    #[test]
    fn a_second_monitor_ready_fails_the_file_fetch_in_flight() {
        let mut h = ready_files(ClipboardDirection::Both);
        copy_files(&mut h, &spec_files(), at(10));
        let FileFetch::Sent { stream_id } = h.fetch_file_range(0, 0, 44, at(11)).0 else {
            panic!("the range was not asked");
        };
        let out = h.on_message(RDPECLIP_4_1_2.to_vec(), at(12));
        assert!(
            out.events.contains(&ClipboardEvent::FileFailed {
                stream_id,
                reason: FileFailed::Failed,
            }),
            "the fetch is failed so the page stops waiting: {:?}",
            out.events
        );
        assert!(h.file_fetch.is_none(), "and nothing is left in flight");
    }

    /// Q2-10 (docs/audit/2026-11-06-release-review), R1-66's other half: a
    /// second Monitor Ready forgets this computer's offer and the server's
    /// range requests waiting on the frontend, unanswered, and the frontend
    /// hears it, so the send of files it shows ends rather than standing at
    /// its last percentage until the next copy. A later Monitor Ready with
    /// no offer held says nothing, as the first does.
    #[test]
    fn a_second_monitor_ready_ends_this_computers_offer_in_flight() {
        let mut h = ready_files(ClipboardDirection::Both);
        assert_eq!(
            h.offer_files(offer_of(spec_files()), at(1)).0,
            ClipboardOffer::Sent
        );
        h.on_message(OK.to_vec(), at(2));
        let range = FileRequest::Range { offset: 0, len: 4 };
        let asked = h.on_message(file_request(8, 1, range), at(3));
        assert_eq!(
            asked.events,
            [ClipboardEvent::FileRangeRequested {
                stream_id: 8,
                index: 1,
                offset: 0,
                len: 4
            }]
        );
        let out = h.on_message(RDPECLIP_4_1_2.to_vec(), at(4));
        assert_eq!(out.events, [ClipboardEvent::OfferDropped]);
        let caps = Pdu::Capabilities {
            general_flags: 0x0E,
        }
        .build(true);
        assert_eq!(
            sent(&out),
            [caps, EMPTY_LIST.to_vec()],
            "the init again, and no answer for stream 8"
        );
        // Nor later: the restarted server asked nothing of it.
        let late = h.file_range(8, ClipboardBytes::from(vec![1, 2, 3, 4]), at(5));
        assert!(late.messages.is_empty() && late.events.is_empty());
        assert!(
            h.on_message(RDPECLIP_4_1_2.to_vec(), at(6))
                .events
                .is_empty(),
            "nothing held, nothing said"
        );
    }

    #[test]
    fn a_file_list_this_client_refuses_is_said_by_kind() {
        let mut h = ready_files(ClipboardDirection::Both);
        let answer =
            |data: Vec<u8>| Pdu::FormatDataResponse(Some(ClipboardBytes::from(data))).build(true);
        // Past the entry cap: too many files, by their count. It was
        // TooLarge by the data's size, which the page then set against the
        // text cap it was under (audit 2026-10-22, found by the cliprdr
        // fuzz target).
        h.on_input(at(10));
        h.on_message(files_list(), at(10));
        let mut many = build_file_list(&spec_files());
        many[0..4].copy_from_slice(&1025u32.to_le_bytes());
        let out = h.on_message(answer(many), at(10));
        assert_eq!(not_copied(&out), [NotCopied::TooManyFiles { count: 1025 }]);
        assert!(h.remote_files.is_none());
        // Not 4 + 592 × cItems: failed.
        h.on_input(at(20));
        h.on_message(files_list(), at(20));
        let out = h.on_message(answer(vec![1, 0, 0, 0, 7]), at(20));
        assert_eq!(not_copied(&out), [NotCopied::Failed]);
        // A name with `..`: unsupported, and nothing held.
        h.on_input(at(30));
        h.on_message(files_list(), at(30));
        let out = h.on_message(
            answer(build_file_list(&[entry("..\\x", Some(1), false)])),
            at(30),
        );
        assert_eq!(not_copied(&out), [NotCopied::Unsupported]);
        assert!(h.remote_files.is_none());
        // Empty data: failed, as grd sends FAIL for an empty selection.
        h.on_input(at(40));
        h.on_message(files_list(), at(40));
        let out = h.on_message(answer(vec![]), at(40));
        assert_eq!(not_copied(&out), [NotCopied::Failed]);
        // A well-formed list of no entries (cItems 0): nothing copied, as an
        // empty text is not, rather than an offer of no files (BUG-013).
        h.on_input(at(50));
        h.on_message(files_list(), at(50));
        let out = h.on_message(answer(0u32.to_le_bytes().to_vec()), at(50));
        assert_eq!(not_copied(&out), [NotCopied::NoText]);
        assert!(h.remote_files.is_none());
    }

    /// The download: a size, then a range, as 4.4.3 and 4.4.4 have them,
    /// stream ids from 1.
    #[test]
    fn a_fetch_sends_the_specs_request_and_delivers_its_answer() {
        let mut h = ready_files(ClipboardDirection::Both);
        copy_files(&mut h, &spec_files(), at(10));
        let (outcome, out) = h.fetch_file_size(1, at(20));
        assert_eq!(outcome, FileFetch::Sent { stream_id: 1 });
        assert_eq!(sent(&out), [with_stream(&RDPECLIP_4_4_3_1, 1)]);
        assert_eq!(
            h.fetch_file_range(0, 0, 44, at(20)).0,
            FileFetch::Busy,
            "one at a time"
        );
        let out = h.on_message(with_stream(&RDPECLIP_4_4_4_1, 1), at(30));
        assert_eq!(
            out.events,
            [ClipboardEvent::FileSize {
                stream_id: 1,
                index: 1,
                size: 44
            }]
        );
        let (outcome, out) = h.fetch_file_range(1, 0, 10, at(40));
        assert_eq!(outcome, FileFetch::Sent { stream_id: 2 });
        let mut expected = with_stream(&RDPECLIP_4_4_3_2, 2);
        expected[28..32].copy_from_slice(&10u32.to_le_bytes());
        assert_eq!(sent(&out), [expected]);
        // The answer, 4.4.4.2's 44 bytes cut to 10 by the server's own count.
        let mut answer = RDPECLIP_4_4_4_2[..12 + 10].to_vec();
        answer[4..8].copy_from_slice(&14u32.to_le_bytes());
        let out = h.on_message(answer, at(50));
        assert_eq!(
            out.events,
            [ClipboardEvent::FileData {
                stream_id: 2,
                index: 1,
                offset: 0,
                bytes: ClipboardBytes::from(b"The quick ".to_vec()),
            }]
        );
        assert!(h.file_fetch.is_none());
    }

    #[test]
    fn a_fetch_is_refused_by_the_rules_before_anything_goes() {
        let mut h = ready_files(ClipboardDirection::Both);
        assert_eq!(
            h.fetch_file_range(0, 0, 1, at(1)).0,
            FileFetch::NoList,
            "nothing delivered yet"
        );
        copy_files(
            &mut h,
            &[
                entry("a", Some(44), false),
                entry("d", None, true),
                entry("u", None, false),
            ],
            at(10),
        );
        let fetch = |h: &mut CliprdrHandler, index, offset, len| {
            h.fetch_file_range(index, offset, len, at(20)).0
        };
        assert_eq!(
            fetch(&mut h, 3, 0, 1),
            FileFetch::NoSuchFile,
            "past the list"
        );
        assert_eq!(fetch(&mut h, 1, 0, 1), FileFetch::NoSuchFile, "a directory");
        assert_eq!(fetch(&mut h, 0, 44, 1), FileFetch::OutOfRange, "at the end");
        assert_eq!(
            fetch(&mut h, 0, 40, 5),
            FileFetch::OutOfRange,
            "past the end"
        );
        assert_eq!(
            fetch(&mut h, 0, 0, 0),
            FileFetch::OutOfRange,
            "nothing asked"
        );
        assert_eq!(
            fetch(&mut h, 0, 0, MAX_FILE_RANGE_BYTES + 1),
            FileFetch::TooLong
        );
        assert_eq!(
            fetch(&mut h, 2, 0, 1 << 20),
            FileFetch::Sent { stream_id: 1 },
            "a size unknown is not checked"
        );
        assert_eq!(h.fetch_file_size(1, at(20)).0, FileFetch::Busy);
        // Files off: no channel for them, list or no list.
        let mut h = both();
        assert_eq!(h.fetch_file_range(0, 0, 1, at(1)).0, FileFetch::NoChannel);
    }

    #[test]
    fn a_fetch_ends_failed_on_fail_a_lost_answer_a_timeout_or_the_remote_moving_on() {
        let failed = |stream_id| ClipboardEvent::FileFailed {
            stream_id,
            reason: FileFailed::Failed,
        };
        // FAIL.
        let mut h = ready_files(ClipboardDirection::Both);
        copy_files(&mut h, &spec_files(), at(10));
        h.fetch_file_range(0, 0, 44, at(20));
        let fail = Pdu::FileContentsResponse {
            stream_id: 1,
            data: None,
        }
        .build(true);
        assert_eq!(h.on_message(fail, at(30)).events, [failed(1)]);
        // Another stream's answer is ignored; the fetch waits on.
        h.fetch_file_range(0, 0, 44, at(40));
        let out = h.on_message(with_stream(&RDPECLIP_4_4_4_2, 9), at(41));
        assert!(out.events.is_empty());
        assert!(h.file_fetch.is_some());
        // Nothing for 5 s: abandoned, and a late answer is ignored.
        assert_eq!(h.tick(at(5042)).events, [failed(2)]);
        assert!(h
            .on_message(with_stream(&RDPECLIP_4_4_4_2, 2), at(5043))
            .events
            .is_empty());
        assert_eq!(
            h.fetch_file_range(0, 0, 44, at(5050)).0,
            FileFetch::Sent { stream_id: 3 }
        );
        // A chunk arriving restarts the wait.
        h.on_chunk(at(9000));
        assert!(h.tick(at(12000)).events.is_empty());
        assert_eq!(h.tick(at(14001)).events, [failed(3)]);
        // A lost chain with no text request in flight was the fetch's.
        h.fetch_file_range(0, 0, 44, at(15000));
        assert_eq!(h.on_cut(at(15001), false).events, [failed(4)]);
        // One past the range cap, dropped unread.
        h.fetch_file_range(0, 0, 44, at(16000));
        let out = h.on_dropped(
            12 + (1 << 20) + 1,
            Some(CB_FILECONTENTS_RESPONSE),
            at(16001),
        );
        assert_eq!(
            out.events,
            [ClipboardEvent::FileFailed {
                stream_id: 5,
                reason: FileFailed::TooLarge {
                    bytes: (1 << 20) + 1
                }
            }]
        );
        // The remote moved on: the list is dropped, the fetch failed, the
        // next refused.
        h.fetch_file_range(0, 0, 44, at(17000));
        let out = h.on_message(list(&[13]), at(17001));
        assert!(out.events.contains(&failed(6)));
        assert_eq!(h.fetch_file_range(0, 0, 44, at(17002)).0, FileFetch::NoList);
    }

    #[test]
    fn turned_away_from_this_computer_the_list_goes_with_the_next_output() {
        let mut h = ready_files(ClipboardDirection::Both);
        copy_files(&mut h, &spec_files(), at(10));
        h.fetch_file_range(0, 0, 44, at(20));
        h.set_direction(ClipboardDirection::ToRemote);
        let out = h.tick(at(21));
        assert_eq!(
            out.events,
            [ClipboardEvent::FileFailed {
                stream_id: 1,
                reason: FileFailed::Failed
            }]
        );
        assert_eq!(h.fetch_file_range(0, 0, 44, at(22)).0, FileFetch::NoList);
    }

    // ── the upload ──────────────────────────────────────────────────────

    fn offer_of(files: Vec<ClipboardFile>) -> ClipboardFileOffer {
        ClipboardFileOffer::new(files).unwrap()
    }

    fn file_request(stream_id: u32, index: i32, request: FileRequest) -> Vec<u8> {
        Pdu::FileContentsRequest {
            stream_id,
            index,
            request,
            clip_data_id: None,
        }
        .build(true)
    }

    /// A server's range request is held to `MAX_FILE_RANGE_BYTES`, the one
    /// cap on a range either way: one asking more, or nothing, is FAILed
    /// unread by the frontend, and one at the cap goes up. MS-RDPECLIP
    /// 2.2.5.3 names no maximum for cbRequested; grd asks 128 KiB a round
    /// trip and the spec's 4.4.3.2 asks 65,536.
    #[test]
    fn a_range_request_past_the_cap_or_for_nothing_is_failed_unread() {
        let mut h = ready_files(ClipboardDirection::Both);
        h.offer_files(offer_of(spec_files()), at(10));
        for len in [MAX_FILE_RANGE_BYTES + 1, u32::MAX, 0] {
            let out = h.on_message(
                file_request(7, 1, FileRequest::Range { offset: 0, len }),
                at(11),
            );
            assert_eq!(
                sent(&out),
                [Pdu::FileContentsResponse {
                    stream_id: 7,
                    data: None
                }
                .build(true)],
                "len {len}"
            );
            assert!(out.events.is_empty(), "len {len}");
            assert!(h.pending_ranges.is_empty(), "len {len}");
        }
        let out = h.on_message(
            file_request(
                8,
                1,
                FileRequest::Range {
                    offset: 0,
                    len: MAX_FILE_RANGE_BYTES,
                },
            ),
            at(12),
        );
        assert!(sent(&out).is_empty());
        assert_eq!(
            out.events,
            [ClipboardEvent::FileRangeRequested {
                stream_id: 8,
                index: 1,
                offset: 0,
                len: MAX_FILE_RANGE_BYTES
            }]
        );
    }

    /// The frontend's answer is at most what was asked for (a shorter one
    /// is the file's end, 2.2.5.4): a longer one is FAILed rather than sent
    /// or cut, so no frontend can put more than the cap on the channel.
    #[test]
    fn a_range_answer_longer_than_asked_is_failed() {
        let mut h = ready_files(ClipboardDirection::Both);
        h.offer_files(offer_of(spec_files()), at(10));
        h.on_message(
            file_request(2, 1, FileRequest::Range { offset: 0, len: 4 }),
            at(11),
        );
        let out = h.file_range(2, ClipboardBytes::from(vec![1, 2, 3, 4, 5]), at(12));
        assert_eq!(
            sent(&out),
            [Pdu::FileContentsResponse {
                stream_id: 2,
                data: None
            }
            .build(true)]
        );
        assert!(h.pending_ranges.is_empty());
        h.on_message(
            file_request(3, 1, FileRequest::Range { offset: 4, len: 4 }),
            at(13),
        );
        let out = h.file_range(3, ClipboardBytes::from(vec![1, 2, 3, 4]), at(14));
        assert_eq!(
            sent(&out),
            [Pdu::FileContentsResponse {
                stream_id: 3,
                data: Some(ClipboardBytes::from(vec![1, 2, 3, 4]))
            }
            .build(true)]
        );
    }

    #[test]
    fn an_offer_of_files_lists_one_format_and_answers_the_list_and_the_sizes() {
        let mut h = ready_files(ClipboardDirection::Both);
        // 4.4.3.1 asks for entry 1 and 4.4.4.1 answers 44, so entry 1 is
        // the 44-byte file here.
        let files = vec![
            entry("File2.txt", Some(10), false),
            entry("File1.txt", Some(44), false),
        ];
        let (outcome, out) = h.offer_files(offer_of(files.clone()), at(10));
        assert_eq!(outcome, ClipboardOffer::Sent);
        let mut list = RDPECLIP_4_5_1.to_vec();
        list[8..12].copy_from_slice(&FILE_LIST_ID.to_le_bytes());
        assert_eq!(sent(&out), [list], "4.5.1's list under this client's id");
        // The server asks for the list: the packed descriptors.
        let out = h.on_message(request(FILE_LIST_ID), at(11));
        assert_eq!(
            sent(&out),
            [
                Pdu::FormatDataResponse(Some(ClipboardBytes::from(build_file_list(&files))))
                    .build(true)
            ]
        );
        // And for a size: answered at once, 4.4.4.1 for 4.4.3.1.
        let out = h.on_message(RDPECLIP_4_4_3_1.to_vec(), at(12));
        assert_eq!(
            sent(&out),
            [RDPECLIP_4_4_4_1.to_vec()],
            "4.4.4.1, the size of entry 1"
        );
    }

    #[test]
    fn a_range_request_goes_to_the_frontend_whose_answer_is_the_response() {
        let mut h = ready_files(ClipboardDirection::Both);
        h.offer_files(offer_of(spec_files()), at(10));
        let out = h.on_message(RDPECLIP_4_4_3_2.to_vec(), at(11));
        assert!(sent(&out).is_empty());
        assert_eq!(
            out.events,
            [ClipboardEvent::FileRangeRequested {
                stream_id: 2,
                index: 1,
                offset: 0,
                len: 65536
            }]
        );
        // A second range while the first waits goes to the frontend too:
        // grd's readahead asks two at once (2026-10-23).
        let out = h.on_message(
            file_request(3, 0, FileRequest::Range { offset: 0, len: 4 }),
            at(12),
        );
        assert!(sent(&out).is_empty());
        assert_eq!(
            out.events,
            [ClipboardEvent::FileRangeRequested {
                stream_id: 3,
                index: 0,
                offset: 0,
                len: 4
            }]
        );
        // Answered in either order, each under its own stream id.
        let out = h.file_range(3, ClipboardBytes::from(b"abcd".to_vec()), at(13));
        assert_eq!(
            sent(&out),
            [Pdu::FileContentsResponse {
                stream_id: 3,
                data: Some(ClipboardBytes::from(b"abcd".to_vec()))
            }
            .build(true)]
        );
        // The frontend's bytes: 4.4.4.2.
        let bytes = b"The quick brown fox jumps over the lazy dog.".to_vec();
        let out = h.file_range(2, ClipboardBytes::from(bytes), at(13));
        assert_eq!(sent(&out), [RDPECLIP_4_4_4_2.to_vec()]);
        // An answer nothing awaits sends nothing.
        assert!(sent(&h.file_range(2, ClipboardBytes::from(vec![1]), at(14))).is_empty());
        // The next range, which the frontend cannot read: FAIL.
        h.on_message(
            file_request(4, 1, FileRequest::Range { offset: 0, len: 4 }),
            at(15),
        );
        let out = h.file_range_failed(4, at(16));
        assert_eq!(
            sent(&out),
            [Pdu::FileContentsResponse {
                stream_id: 4,
                data: None
            }
            .build(true)]
        );
    }

    #[test]
    fn a_request_outside_the_offer_or_without_one_is_failed() {
        let fail = |stream_id| {
            Pdu::FileContentsResponse {
                stream_id,
                data: None,
            }
            .build(true)
        };
        let mut h = ready_files(ClipboardDirection::Both);
        // No offer at all.
        assert_eq!(
            sent(&h.on_message(RDPECLIP_4_4_3_2.to_vec(), at(1))),
            [fail(2)]
        );
        h.offer_files(
            offer_of(vec![entry("a", Some(4), false), entry("d", None, true)]),
            at(10),
        );
        h.on_message(OK.to_vec(), at(10));
        // Past the offer, negative, a directory's range.
        assert_eq!(
            sent(&h.on_message(file_request(5, 2, FileRequest::Size), at(11))),
            [fail(5)]
        );
        assert_eq!(
            sent(&h.on_message(file_request(6, -1, FileRequest::Size), at(11))),
            [fail(6)]
        );
        assert_eq!(
            sent(&h.on_message(
                file_request(7, 1, FileRequest::Range { offset: 0, len: 1 }),
                at(11)
            )),
            [fail(7)]
        );
        // A directory's size is 0.
        let out = h.on_message(file_request(8, 1, FileRequest::Size), at(11));
        assert_eq!(
            sent(&out),
            [Pdu::FileContentsResponse {
                stream_id: 8,
                data: Some(ClipboardBytes::from(0u64.to_le_bytes().to_vec()))
            }
            .build(true)]
        );
        // The remote moved on (a server list): the offer is gone, a waiting
        // range failed, and a later request failed too.
        h.on_message(
            file_request(9, 0, FileRequest::Range { offset: 0, len: 4 }),
            at(12),
        );
        let out = h.on_message(list(&[13]), at(13));
        assert!(sent(&out).contains(&fail(9)), "the waiting range");
        assert_eq!(
            sent(&h.on_message(file_request(10, 0, FileRequest::Size), at(14))),
            [fail(10)]
        );
        assert!(
            sent(&h.file_range(9, ClipboardBytes::from(vec![1]), at(15))).is_empty(),
            "a late answer, ignored"
        );
    }

    #[test]
    fn an_offer_of_files_is_refused_where_text_would_be_and_without_files() {
        let mut h = ready_files(ClipboardDirection::ToLocal);
        assert_eq!(
            h.offer_files(offer_of(spec_files()), at(1)).0,
            ClipboardOffer::NotShared
        );
        let mut h = both();
        assert_eq!(
            h.offer_files(offer_of(spec_files()), at(1)).0,
            ClipboardOffer::NotShared,
            "files off"
        );
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            true,
        );
        assert_eq!(
            h.offer_files(offer_of(spec_files()), at(1)).0,
            ClipboardOffer::NotReady
        );
    }

    /// Range requests wait on the frontend several at a time, up to
    /// `MAX_PENDING_RANGES`: past it, or under a stream id already
    /// waiting, a request is FAILed unread, and an answer frees its place.
    #[test]
    fn range_requests_wait_several_at_a_time_up_to_the_bound() {
        let fail = |stream_id| {
            Pdu::FileContentsResponse {
                stream_id,
                data: None,
            }
            .build(true)
        };
        let mut h = ready_files(ClipboardDirection::Both);
        h.offer_files(offer_of(spec_files()), at(10));
        let range =
            |stream_id| file_request(stream_id, 0, FileRequest::Range { offset: 0, len: 4 });
        for stream_id in 0..MAX_PENDING_RANGES as u32 {
            let out = h.on_message(range(stream_id), at(11));
            assert!(sent(&out).is_empty(), "stream {stream_id}");
            assert_eq!(out.events.len(), 1, "stream {stream_id}");
        }
        let past = MAX_PENDING_RANGES as u32;
        let out = h.on_message(range(past), at(12));
        assert_eq!(sent(&out), [fail(past)], "one past the bound");
        assert!(out.events.is_empty());
        // One answered frees a place.
        h.file_range(0, ClipboardBytes::from(vec![1]), at(13));
        assert_eq!(h.on_message(range(past), at(14)).events.len(), 1);
        // A stream id already waiting is not taken twice.
        let out = h.on_message(range(1), at(15));
        assert_eq!(sent(&out), [fail(1)]);
        // A FAIL from the frontend ends only its own request.
        assert_eq!(sent(&h.file_range_failed(2, at(16))), [fail(2)]);
        assert_eq!(
            sent(&h.file_range(3, ClipboardBytes::from(vec![7]), at(17))).len(),
            1,
            "stream 3 still waits"
        );
    }

    /// Every range waiting on the frontend is FAILed when its offer goes.
    #[test]
    fn every_waiting_range_is_failed_when_the_offer_goes() {
        let mut h = ready_files(ClipboardDirection::Both);
        h.offer_files(offer_of(spec_files()), at(10));
        for stream_id in [5, 6] {
            h.on_message(
                file_request(stream_id, 0, FileRequest::Range { offset: 0, len: 4 }),
                at(11),
            );
        }
        let (_, out) = h.offer(&text("hi"), at(12));
        let fail = |stream_id| {
            Pdu::FileContentsResponse {
                stream_id,
                data: None,
            }
            .build(true)
        };
        assert_eq!(sent(&out)[..2], [fail(5), fail(6)]);
    }

    #[test]
    fn turned_away_from_the_remote_a_waiting_range_is_failed_with_the_next_output() {
        let mut h = ready_files(ClipboardDirection::Both);
        h.offer_files(offer_of(spec_files()), at(10));
        h.on_message(RDPECLIP_4_4_3_2.to_vec(), at(11));
        h.set_direction(ClipboardDirection::ToLocal);
        let out = h.tick(at(12));
        assert_eq!(
            sent(&out),
            [Pdu::FileContentsResponse {
                stream_id: 2,
                data: None
            }
            .build(true)]
        );
        assert!(sent(&h.file_range(2, ClipboardBytes::from(vec![1]), at(13))).is_empty());
    }

    #[test]
    fn a_text_offer_replaces_a_file_offer_and_fails_its_waiting_range() {
        let mut h = ready_files(ClipboardDirection::Both);
        h.offer_files(offer_of(spec_files()), at(10));
        h.on_message(RDPECLIP_4_4_3_2.to_vec(), at(11));
        let (_, out) = h.offer(&text("hi"), at(12));
        assert_eq!(
            sent(&out)[0],
            Pdu::FileContentsResponse {
                stream_id: 2,
                data: None
            }
            .build(true)
        );
        assert_eq!(sent(&out).len(), 2, "then the text's list");
    }

    /// A remote copy the way grd makes one after the user's key: the list,
    /// our request, and `text` as the answer. What the answer gave.
    fn copy(h: &mut CliprdrHandler, text: &str, now: Option<Duration>) -> Output {
        h.on_input(now);
        let asked = h.on_message(list(&[1, 13]), now);
        assert_eq!(sent(&asked), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
        h.on_message(response(text), now)
    }

    // ── the init ────────────────────────────────────────────────────────

    /// 3.2.5.1.2: the capabilities, then a Format List that is always empty,
    /// whatever the local clipboard holds, since a first offer overwrites
    /// the remote clipboard (spike A). Long names only when the server set
    /// them, in one 12-byte General set.
    #[test]
    fn monitor_ready_sends_the_capabilities_then_the_empty_list() {
        crate::test_log::install();
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        assert!(sent(&h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(0))).is_empty());
        let out = h.on_message(RDPECLIP_4_1_2.to_vec(), at(0));
        // 4.1.3's bytes with generalFlags CB_USE_LONG_FORMAT_NAMES alone.
        let mut caps = RDPECLIP_4_1_3.to_vec();
        caps[20] = 0x02;
        assert_eq!(sent(&out), [caps, EMPTY_LIST.to_vec()]);
        // The frontend hears that the server's clipboard has started, which
        // at xrdp's sign-in window it has not (SC-10 of
        // docs/audit/2026-11-16-server-compatibility.md), and hears it once:
        // a restart's Monitor Ready is no news of that kind.
        assert_eq!(out.events, [ClipboardEvent::Started]);
        assert!(h
            .on_message(RDPECLIP_4_1_2.to_vec(), at(1))
            .events
            .is_empty());
        // Every list sent is logged with its count, the empty one included.
        let expected = (
            Level::Debug,
            "[cliprdr] Format List of 0 formats sent".to_string(),
        );
        let records = crate::test_log::records();
        assert!(records.contains(&expected), "{records:?}");
    }

    #[test]
    fn a_server_without_long_names_gets_flags_0_and_short_name_offers() {
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        let out = h.on_message(RDPECLIP_4_1_2.to_vec(), at(0)); // no capabilities at all
        let mut caps = RDPECLIP_4_1_1.to_vec();
        caps[20] = 0x00;
        assert_eq!(sent(&out), [caps, EMPTY_LIST.to_vec()]);
        h.on_message(OK.to_vec(), at(0));
        let (outcome, out) = h.offer(&text("x"), at(0));
        assert_eq!(outcome, ClipboardOffer::Sent);
        let mut short = vec![
            0x02, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x0d, 0, 0, 0,
        ];
        short.extend_from_slice(&[0u8; 32]);
        assert_eq!(sent(&out), [short]);
    }

    #[test]
    fn malformed_capabilities_leave_no_flags_and_warn() {
        crate::test_log::install();
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(0));
        h.on_message(GRD_CLIPRDR_CAPS[..20].to_vec(), at(0)); // dataLen 16, 12 bytes
        let out = h.on_message(RDPECLIP_4_1_2.to_vec(), at(0));
        assert_eq!(sent(&out)[0][20], 0x00);
        assert!(crate::test_log::records()
            .iter()
            .any(|(l, m)| *l == Level::Warn && m.starts_with("[cliprdr]")));
    }

    // ── the pull list and copy intent ───────────────────────────────────

    /// A list a server sends before it answers our empty first list is the
    /// remote clipboard as it stood at connect, and decision 5 does not fetch
    /// it, even after a key press. grd does not send that order (spike A:
    /// its OK comes first); the next test is grd's.
    #[test]
    fn the_list_before_the_answer_is_answered_and_not_fetched() {
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(0));
        h.on_message(RDPECLIP_4_1_2.to_vec(), at(0));
        h.on_input(at(5));
        let out = h.on_message(list(&[1, 13]), at(13));
        assert_eq!(sent(&out), [OK.to_vec()]);
        assert_eq!(
            out.events,
            [listed(&["text", "other"])],
            "reported, not fetched"
        );
        // The press before the answer never counts, even once it comes.
        h.on_message(OK.to_vec(), at(15));
        let out = h.on_message(list(&[1, 13]), at(16));
        assert_eq!(sent(&out), [OK.to_vec()]);
        // After the answer and a press, the same list is fetched with 4.4.1.
        h.on_input(at(20));
        let out = h.on_message(list(&[1, 13]), at(40));
        assert_eq!(sent(&out), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
    }

    /// grd's measured order (spike A): its capabilities and Monitor Ready,
    /// its OK to our empty list at +2 ms after `Ready`, then its list for
    /// the remote clipboard's current owner at +13 ms. That list comes after
    /// the answer, so what keeps it out is copy intent alone: only a key or
    /// button sent after the answer counts, and none was. A key or button
    /// the user sends in the 11 ms between the two makes it look like a
    /// copy, and it is fetched. That is what the rule guarantees against
    /// grd, as the design states (the review's protocol-2).
    #[test]
    fn in_grds_order_the_pull_list_is_kept_out_by_copy_intent_alone() {
        let init = || {
            let mut h = CliprdrHandler::new(
                ClipboardDirection::Both,
                ClipboardControls::Strip,
                false,
                false,
            );
            h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(0));
            h.on_message(RDPECLIP_4_1_2.to_vec(), at(0));
            h.on_message(OK.to_vec(), at(2));
            h
        };
        let pull = list(&[1, 1, 13, 13]);

        let mut h = init();
        let out = h.on_message(pull.clone(), at(13));
        assert_eq!(sent(&out), [OK.to_vec()]);
        assert_eq!(
            out.events,
            [listed(&["text", "other"])],
            "reported, not fetched"
        );

        let mut h = init();
        h.on_input(at(7));
        let out = h.on_message(pull, at(13));
        assert_eq!(
            sent(&out),
            [OK.to_vec(), RDPECLIP_4_4_1.to_vec()],
            "a key between grd's OK and its list"
        );
    }

    #[test]
    fn a_list_without_unicode_text_is_no_text() {
        let mut h = both();
        h.on_input(at(1));
        let out = h.on_message(list(&[1, 0xC0FF]), at(2));
        assert_eq!(sent(&out), [OK.to_vec()]);
        assert_eq!(not_copied(&out), [NotCopied::NoText]);
    }

    /// NoText says a copy the user made had no text, so it comes only when
    /// the rest of the conditions for a fetch hold (the review's protocol-3):
    /// a list without CF_UNICODETEXT before the server answered the empty
    /// first list, one that follows no key or button, and one the direction
    /// keeps from coming here say nothing to the frontend.
    #[test]
    fn a_list_without_unicode_text_is_no_text_only_when_the_rest_hold() {
        let no_text = list(&[1, 0xC0FF]);

        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(0));
        h.on_message(RDPECLIP_4_1_2.to_vec(), at(0));
        h.on_input(at(1));
        let out = h.on_message(no_text.clone(), at(2));
        assert_eq!(sent(&out), [OK.to_vec()]);
        assert_eq!(out.events, [listed(&["other"])], "before the answer");

        let mut h = both();
        let out = h.on_message(no_text.clone(), at(1));
        assert_eq!(sent(&out), [OK.to_vec()]);
        assert_eq!(out.events, [listed(&["other"])], "no key or button");
        h.on_input(at(2));
        let out = h.on_message(no_text.clone(), at(2_003));
        assert_eq!(
            out.events,
            [listed(&["other"])],
            "past the copy-intent window"
        );

        let mut h = ready(ClipboardDirection::ToRemote, ClipboardControls::Strip);
        h.on_input(at(1));
        let out = h.on_message(no_text, at(2));
        assert_eq!(sent(&out), [OK.to_vec()]);
        assert_eq!(out.events, [copied(&["other"])], "text may not come here");
    }

    /// A second Monitor Ready starts the init again, so the list that
    /// answers the second empty list is not fetched either.
    #[test]
    fn a_second_monitor_ready_starts_over() {
        let mut h = both();
        h.on_input(at(1));
        let out = h.on_message(RDPECLIP_4_1_2.to_vec(), at(2));
        assert_eq!(sent(&out).len(), 2);
        assert_eq!(sent(&out)[1], EMPTY_LIST);
        let out = h.on_message(list(&[13]), at(3));
        assert_eq!(sent(&out), [OK.to_vec()]);
        // A press after it counts no more than one before it, until the
        // server answers the second empty list.
        h.on_input(at(4));
        let out = h.on_message(list(&[13]), at(5));
        assert_eq!(sent(&out), [OK.to_vec()]);
        h.on_message(OK.to_vec(), at(6));
        h.on_input(at(7));
        assert_eq!(
            sent(&h.on_message(list(&[13]), at(8))),
            [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]
        );
    }

    /// The empty first list is answered by OK or FAIL alike: either way the
    /// server has seen it, and the lists after the answer are the user's
    /// copies. A FAIL warns.
    #[test]
    fn a_failed_first_list_still_answers_the_channel() {
        crate::test_log::install();
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(0));
        h.on_message(RDPECLIP_4_1_2.to_vec(), at(0));
        h.on_message(FAIL.to_vec(), at(1));
        h.on_input(at(2));
        assert_eq!(
            sent(&h.on_message(list(&[13]), at(3))),
            [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]
        );
        assert!(crate::test_log::records()
            .iter()
            .any(|(l, m)| *l == Level::Warn
                && m == "[cliprdr] the server failed the first Format List"));
    }

    /// A second Monitor Ready forgets the offer with everything else: the
    /// empty list it sends is the channel's list now.
    #[test]
    fn a_second_monitor_ready_forgets_the_offer() {
        let mut h = both();
        h.offer(&text("mine"), at(0));
        h.on_message(OK.to_vec(), at(1));
        h.on_message(RDPECLIP_4_1_2.to_vec(), at(2));
        assert_eq!(
            sent(&h.on_message(request(13), at(3))),
            [DATA_FAIL.to_vec()]
        );
    }

    /// Q2-10 (docs/audit/2026-11-06-release-review): a second Monitor Ready
    /// drops the request in flight, whose answer the restarted server does
    /// not owe, and the frontend hears the copy was not brought here, as it
    /// does of an answer lost, rather than waiting on it in silence: once
    /// for an answer it waits on, once for the newer list whose request
    /// waited behind it, which does not go, and not at all for an answer
    /// it no longer wants.
    #[test]
    fn a_second_monitor_ready_ends_the_copy_in_flight_not_copied() {
        let restart = |h: &mut CliprdrHandler, now| {
            let out = h.on_message(RDPECLIP_4_1_2.to_vec(), now);
            assert_eq!(sent(&out)[1..], [EMPTY_LIST.to_vec()], "no request goes");
            out.events
        };
        let mut h = both();
        h.on_input(at(1));
        assert_eq!(sent(&h.on_message(list(&[13]), at(2))).len(), 2);
        assert_eq!(
            restart(&mut h, at(3)),
            [ClipboardEvent::NotCopied(NotCopied::Failed)]
        );

        // A newer list while the request is in flight: its own request
        // waits for that answer.
        let mut h = both();
        h.on_input(at(1));
        h.on_message(list(&[13]), at(2));
        assert_eq!(sent(&h.on_message(list(&[13]), at(3))), [OK.to_vec()]);
        assert_eq!(
            restart(&mut h, at(4)),
            [ClipboardEvent::NotCopied(NotCopied::Failed)]
        );

        // A newer list not fetched, the copy-intent window past: the answer
        // in flight is no longer wanted, and nothing waits behind it.
        let mut h = both();
        h.on_input(at(1));
        h.on_message(list(&[13]), at(2));
        assert_eq!(sent(&h.on_message(list(&[13]), at(4_000))), [OK.to_vec()]);
        assert_eq!(restart(&mut h, at(4_001)), []);
    }

    /// Decision 8: a list is the user's copy only within 2 s of a key or
    /// button event the session sent; a mouse move is not one, and is never
    /// reported.
    #[test]
    fn a_list_is_fetched_only_within_the_copy_intent_window() {
        let mut h = both();
        h.on_input(at(1_000));
        assert_eq!(sent(&h.on_message(list(&[13]), at(2_000))).len(), 2);
        h.on_message(response("x"), at(2_010));

        let mut h = both();
        h.on_input(at(1_000));
        let out = h.on_message(list(&[13]), at(4_000));
        assert_eq!(sent(&out), [OK.to_vec()]);
        assert_eq!(out.events, [listed(&["text"])], "reported, not fetched");

        // The window's edge: 2 s exactly is inside, a millisecond more is not.
        let mut h = both();
        h.on_input(at(0));
        assert_eq!(sent(&h.on_message(list(&[13]), at(2_000))).len(), 2);
        let mut h = both();
        h.on_input(at(0));
        assert_eq!(sent(&h.on_message(list(&[13]), at(2_001))).len(), 1);
    }

    /// Without a clock any key or button since the answer counts.
    #[test]
    fn without_a_clock_any_input_since_the_answer_counts() {
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), None);
        h.on_message(RDPECLIP_4_1_2.to_vec(), None);
        h.on_message(OK.to_vec(), None);
        assert_eq!(sent(&h.on_message(list(&[13]), None)).len(), 1);
        h.on_input(None);
        assert_eq!(sent(&h.on_message(list(&[13]), None)).len(), 2);
    }

    /// The cap is the text limit's, with its framing, only while a text's
    /// answer is in flight or owed, and follows the limit as it is set; with
    /// no copy awaited it is what a message that carries none may hold, so
    /// a chain nothing asked for is dropped at its FIRST past a megabyte
    /// whatever the limit.
    #[test]
    fn the_expected_cap_is_the_text_limits_while_text_is_awaited() {
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        assert_eq!(h.expected_cap(), MAX_CLIPRDR_MESSAGE_LEN);
        h = both();
        assert_eq!(h.expected_cap(), MAX_CLIPRDR_MESSAGE_LEN);
        h.set_text_limit(MAX_CLIPBOARD_TEXT_BYTES);
        assert_eq!(h.expected_cap(), MAX_CLIPRDR_MESSAGE_LEN, "no copy awaited");
        h.set_text_limit(DEFAULT_CLIPBOARD_TEXT_BYTES);
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        assert_eq!(h.expected_cap(), DEFAULT_CLIPBOARD_TEXT_BYTES + 12);
        h.set_text_limit(8 << 20);
        assert_eq!(h.expected_cap(), (8 << 20) + 12, "an answer in flight too");
        // A limit under what any message may hold lowers nothing: the text
        // is read and then refused by its size.
        h.set_text_limit(1000);
        assert_eq!(h.expected_cap(), MAX_CLIPRDR_MESSAGE_LEN);
        // Abandoned, the answer is still owed, and still a text's.
        h.set_text_limit(8 << 20);
        h.tick(at(5_002));
        assert_eq!(h.expected_cap(), (8 << 20) + 12);
        let out = h.on_message(response("late"), at(5_003));
        assert!(out.events.is_empty(), "the owed answer is no copy");
        assert_eq!(h.expected_cap(), MAX_CLIPRDR_MESSAGE_LEN);
    }

    /// The limit is the session's: an offer and a remote text are held to
    /// what it is when they come, and one asked for past the ceiling is the
    /// ceiling.
    #[test]
    fn the_text_limit_holds_offers_and_remote_texts_and_is_held_to_the_ceiling() {
        let mut h = both();
        assert_eq!(h.text_limit(), DEFAULT_CLIPBOARD_TEXT_BYTES);
        let just_past = "a".repeat(DEFAULT_CLIPBOARD_TEXT_BYTES / 2);
        assert_eq!(
            h.offer(&text(&just_past), at(0)).0,
            ClipboardOffer::TooLarge {
                bytes: DEFAULT_CLIPBOARD_TEXT_BYTES + 2
            }
        );
        h.set_text_limit(8 << 20);
        assert_eq!(h.offer(&text(&just_past), at(1)).0, ClipboardOffer::Sent);
        h.on_message(OK.to_vec(), at(1));
        // A remote text of that size comes here under the larger limit, and
        // not once the limit is back.
        h.on_input(at(2));
        h.on_message(list(&[13]), at(3));
        let data = vec![0x41; DEFAULT_CLIPBOARD_TEXT_BYTES + 2];
        let big = Pdu::FormatDataResponse(Some(ClipboardBytes::from(data))).build(true);
        let out = h.on_message(big.clone(), at(4));
        assert!(remote_text(&out).is_some());
        h.on_input(at(5));
        h.on_message(list(&[13]), at(6));
        h.set_text_limit(DEFAULT_CLIPBOARD_TEXT_BYTES);
        let out = h.on_message(big, at(7));
        assert_eq!(
            not_copied(&out),
            [NotCopied::TooLarge {
                bytes: DEFAULT_CLIPBOARD_TEXT_BYTES + 2
            }]
        );
        h.set_text_limit(usize::MAX);
        assert_eq!(h.text_limit(), MAX_CLIPBOARD_TEXT_BYTES);
        h.set_text_limit(0);
        assert_eq!(
            h.offer(&text("a"), at(8)).0,
            ClipboardOffer::TooLarge { bytes: 4 }
        );
    }

    // ── what the remote clipboard holds ─────────────────────────────────

    /// The report of a server list holding `kinds`, by name, that follows
    /// no key or button of the person's.
    fn listed(kinds: &[&str]) -> ClipboardEvent {
        listed_with(kinds, false)
    }

    /// The report of a server list holding `kinds`, by name, that follows a
    /// key or button of the person's within the copy-intent window.
    fn copied(kinds: &[&str]) -> ClipboardEvent {
        listed_with(kinds, true)
    }

    fn listed_with(kinds: &[&str], intent: bool) -> ClipboardEvent {
        let has = |kind| kinds.contains(&kind);
        ClipboardEvent::RemoteList {
            text: has("text"),
            image: has("image"),
            files: has("files"),
            other: has("other"),
            intent,
        }
    }

    /// docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 3: every
    /// server Format List answered OK (MS-RDPECLIP 2.2.3.1, 3.1.5.2.2) is
    /// reported with the kinds it lists, by id and registered name, whether
    /// or not it is fetched and whatever this login fetches: a list of each
    /// kind, CF_TEXT as `other`, and a list of no formats as all `false`.
    #[test]
    fn every_list_answered_ok_is_reported_by_the_kinds_it_lists() {
        let png = |name: &str| named_list(&[(0xD011, name)]);
        let files = named_list(&[(0xC079, "FileGroupDescriptorW")]);
        for (case, message, kinds) in [
            ("CF_UNICODETEXT", list(&[13]), &["text"][..]),
            (
                "grd's text, CF_TEXT beside it",
                list(&[1, 1, 13, 13]),
                &["text", "other"],
            ),
            ("PNG by its MIME name", png("image/png"), &["image"]),
            ("PNG by its Windows name", png("PNG"), &["image"]),
            ("CF_DIBV5", list(&[17]), &["image"]),
            ("CF_DIB", list(&[8]), &["image"]),
            ("files", files, &["files"]),
            ("files and text", files_list(), &["text", "files"]),
            ("a format of no kind", list(&[0xC0FF]), &["other"]),
            ("no formats", list(&[]), &[]),
        ] {
            // A login without images or files, whose list goes unfetched for
            // want of a key: reported all the same, and answered OK.
            let mut h = both();
            let out = h.on_message(message, at(1));
            assert_eq!(sent(&out), [OK.to_vec()], "{case}");
            assert_eq!(out.events, [listed(kinds)], "{case}");
        }
    }

    /// Fetched or not, for whatever reason, the list is reported: before
    /// the server answered the empty first list, with no key or button, past
    /// the copy-intent window, under a direction that lets nothing come
    /// here, and when it is fetched. The report comes first, so the
    /// frontend hears of the copy before what its fetch brings.
    #[test]
    fn the_list_is_reported_however_its_fetch_goes_and_before_what_it_brings() {
        let text = listed(&["text", "other"]);
        let copy = copied(&["text", "other"]);

        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(0));
        h.on_message(RDPECLIP_4_1_2.to_vec(), at(0));
        h.on_input(at(1));
        let out = h.on_message(list(&[1, 13]), at(2));
        assert_eq!(out.events, std::slice::from_ref(&text), "before the answer");

        let mut h = both();
        let out = h.on_message(list(&[1, 13]), at(1));
        assert_eq!(out.events, std::slice::from_ref(&text), "no key or button");
        h.on_input(at(2));
        let out = h.on_message(list(&[1, 13]), at(2_003));
        assert_eq!(
            out.events,
            std::slice::from_ref(&text),
            "past the copy-intent window"
        );

        for direction in [ClipboardDirection::ToRemote, ClipboardDirection::Paused] {
            let mut h = ready(direction, ClipboardControls::Strip);
            h.on_input(at(1));
            let out = h.on_message(list(&[1, 13]), at(2));
            assert_eq!(sent(&out), [OK.to_vec()], "{direction}");
            assert_eq!(out.events, std::slice::from_ref(&copy), "{direction}");
        }

        let mut h = both();
        h.on_input(at(1));
        let out = h.on_message(list(&[1, 13]), at(2));
        assert_eq!(sent(&out), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
        assert_eq!(out.events, std::slice::from_ref(&copy), "fetched");
        let out = h.on_message(response("copied"), at(3));
        assert_eq!(remote_text(&out).as_deref(), Some("copied"));
        assert_eq!(out.events.len(), 1, "the answer brings the text alone");

        // A copy with nothing this client reads: the report, then NoText.
        h.on_input(at(4));
        let out = h.on_message(list(&[0xC0FF]), at(5));
        assert_eq!(
            out.events,
            [
                copied(&["other"]),
                ClipboardEvent::NotCopied(NotCopied::NoText)
            ]
        );
    }

    /// The report says whether the list follows the person's own key or
    /// button within `COPY_INTENT_WINDOW`, after the server's answer to the
    /// empty first list (decision 8 of docs/design/2026-09-28-clipboard.md),
    /// under every direction, the ones that fetch nothing included: a copy
    /// made on the remote desktop without the copy chord under Only to the
    /// remote desktop is the person's newer copy, which the page must not
    /// paste this computer's older clipboard over (Q1-21 of
    /// docs/audit/2026-11-06-release-review/). Not after no key or button,
    /// past the window, or before the answer, as grd's list at connect.
    #[test]
    fn the_list_says_whether_it_follows_the_persons_key_or_button_in_every_direction() {
        let text = ["text", "other"];
        for direction in [
            ClipboardDirection::Both,
            ClipboardDirection::ToLocal,
            ClipboardDirection::ToRemote,
            ClipboardDirection::Paused,
        ] {
            let mut h = ready(direction, ClipboardControls::Strip);
            let out = h.on_message(list(&[1, 13]), at(1));
            assert_eq!(
                out.events[0],
                listed(&text),
                "{direction}: no key or button"
            );
            h.on_input(at(2));
            let out = h.on_message(list(&[1, 13]), at(3));
            assert_eq!(out.events[0], copied(&text), "{direction}: after a key");
            h.on_input(at(10));
            let out = h.on_message(list(&[1, 13]), at(2_011));
            assert_eq!(out.events[0], listed(&text), "{direction}: past the window");
        }

        let mut h = CliprdrHandler::new(
            ClipboardDirection::ToRemote,
            ClipboardControls::Strip,
            false,
            false,
        );
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(0));
        h.on_message(RDPECLIP_4_1_2.to_vec(), at(0));
        h.on_input(at(1));
        let out = h.on_message(list(&[1, 13]), at(2));
        assert_eq!(out.events, [listed(&text)], "before the answer");
        h.on_message(OK.to_vec(), at(3));

        // With no clock, any key or button since the answer.
        h.on_input(None);
        let out = h.on_message(list(&[1, 13]), None);
        assert_eq!(out.events, [copied(&text)], "no clock");
    }

    /// A list this client fails is not reported: one malformed (3.1.5.2.2's
    /// "could not be processed") or past the cap, CH-17. Nothing of it was
    /// read, so there are no kinds to report.
    #[test]
    fn a_list_answered_fail_is_not_reported() {
        let mut h = both();
        let mut cut = list(&[13, 1]);
        cut.truncate(cut.len() - 1);
        cut[4] -= 1;
        let out = h.on_message(cut, at(1));
        assert_eq!(sent(&out), [FAIL.to_vec()], "malformed");
        assert!(out.events.is_empty(), "malformed");
        let out = h.on_dropped(2_000_008, Some(CB_FORMAT_LIST), at(2));
        assert_eq!(sent(&out), [FAIL.to_vec()], "past the cap");
        assert!(out.events.is_empty(), "past the cap");
    }

    // ── remote to local ─────────────────────────────────────────────────

    #[test]
    fn the_specs_response_is_the_remote_text() {
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        let out = h.on_message(RDPECLIP_4_4_2.to_vec(), at(2));
        assert_eq!(remote_text(&out).as_deref(), Some("hello world"));
        assert!(sent(&out).is_empty());
    }

    #[test]
    fn a_failed_response_is_failed() {
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        assert_eq!(
            not_copied(&h.on_message(DATA_FAIL.to_vec(), at(2))),
            [NotCopied::Failed]
        );
    }

    /// grd sends CR-LF (spike A); the frontend gets LF.
    #[test]
    fn remote_line_ends_arrive_as_lf() {
        let mut h = both();
        let out = copy(&mut h, "one\r\ntwo\rthree", at(0));
        assert_eq!(remote_text(&out).as_deref(), Some("one\ntwo\nthree"));
    }

    /// An empty text is not a copy worth writing: a frontend that wrote it
    /// would clear the user's clipboard.
    #[test]
    fn an_empty_remote_text_is_no_text() {
        let mut h = both();
        assert_eq!(not_copied(&copy(&mut h, "", at(0))), [NotCopied::NoText]);
    }

    /// The old two-argument form for the answer's chain, kept so the tests
    /// written before the kind was reported read as they did.
    impl CliprdrHandler {
        fn on_dropped_as(&mut self, announced: usize, now: Option<Duration>) -> Output {
            self.on_dropped(announced, Some(CB_FORMAT_DATA_RESPONSE), now)
        }
    }

    /// CH-17: a Format List over the cap is a list that could not be
    /// processed (3.1.5.2.2): failed, and the remote has moved on, so the
    /// echo rule no longer holds back a text the remote no longer has. It
    /// answers no request and is owed nothing.
    #[test]
    fn a_format_list_over_the_cap_is_failed_and_moves_the_remote_on() {
        crate::test_log::install();
        let mut h = both();
        copy(&mut h, "A", at(0));
        let out = h.on_dropped(2_000_008, Some(CB_FORMAT_LIST), at(10));
        assert_eq!(sent(&out), [FAIL.to_vec()]);
        assert!(out.events.is_empty());
        let (outcome, _) = h.offer(&text("A"), at(6_000));
        assert_eq!(outcome, ClipboardOffer::Sent);
        // The line names the message's type, not a clipboard text (CH-60).
        let warnings: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(l, _)| *l == Level::Warn)
            .map(|(_, m)| m)
            .collect();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("0x0002"), "{}", warnings[0]);
        assert!(!warnings[0].contains("text"), "{}", warnings[0]);
    }

    #[test]
    fn a_dropped_message_that_is_no_answer_leaves_the_request_waiting() {
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        // A request PDU over the cap is failed, as a malformed one is.
        let out = h.on_dropped(2_000_008, Some(CB_FORMAT_DATA_REQUEST), at(2));
        assert_eq!(sent(&out), [DATA_FAIL.to_vec()]);
        assert!(out.events.is_empty());
        // The request is still in flight: its answer is delivered.
        let out = h.on_message(response("late"), at(3));
        assert_eq!(remote_text(&out).as_deref(), Some("late"));
    }

    /// A chain over the reassembly cap never reaches the handler; the
    /// session reports it with the size it announced, and the handler's is
    /// the chain's one warning, whether or not a request is in flight, since
    /// the reassembly leaves it to the channel. The event and the line carry
    /// the size of the data, as for a response past the text cap: the
    /// chain's length less CLIPRDR_HEADER.
    #[test]
    fn a_response_over_the_cap_is_too_large() {
        crate::test_log::install();
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        let out = h.on_dropped_as(4_000_008, at(2));
        assert_eq!(not_copied(&out), [NotCopied::TooLarge { bytes: 4_000_000 }]);
        // And the next copy is fetched.
        let out = copy(&mut h, "next", at(3));
        assert_eq!(remote_text(&out).as_deref(), Some("next"));
        // With nothing in flight: no event, and the same line.
        assert!(h.on_dropped_as(2_000_008, at(4)).events.is_empty());
        let warnings: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(l, _)| *l == Level::Warn)
            .map(|(_, m)| m)
            .collect();
        assert_eq!(
            warnings,
            [
                "[cliprdr] remote clipboard text of 4000000 bytes is past the 2097152-byte cap, \
                 not copied",
                "[cliprdr] remote clipboard text of 2000000 bytes is past the 2097152-byte cap, \
                 not copied",
            ]
        );
    }

    /// Within the reassembly cap, which leaves room for a header and note
    /// <1>'s four bytes, but past the text cap: refused, with a warning.
    #[test]
    fn a_response_just_past_the_text_cap_is_too_large() {
        crate::test_log::install();
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        let data = vec![0x41; DEFAULT_CLIPBOARD_TEXT_BYTES + 2];
        let big = Pdu::FormatDataResponse(Some(ClipboardBytes::from(data))).build(true);
        assert!(big.len() <= cliprdr_text_message_len(DEFAULT_CLIPBOARD_TEXT_BYTES));
        assert_eq!(
            h.expected_cap(),
            cliprdr_text_message_len(DEFAULT_CLIPBOARD_TEXT_BYTES)
        );
        let out = h.on_message(big, at(2));
        assert_eq!(
            not_copied(&out),
            [NotCopied::TooLarge {
                bytes: DEFAULT_CLIPBOARD_TEXT_BYTES + 2
            }]
        );
        assert!(crate::test_log::records()
            .iter()
            .any(|(l, m)| *l == Level::Warn
                && m == "[cliprdr] remote clipboard text of 2097154 bytes is past the \
                     2097152-byte cap, not copied"));
    }

    /// The text cap's own edge: a response whose data is exactly
    /// DEFAULT_CLIPBOARD_TEXT_BYTES, NUL included, is the remote's text, and
    /// one byte more is too large. The case above is two bytes past it, and
    /// before this only `tests/cliprdr_allocs.rs` told `>` from `>=`.
    #[test]
    fn a_response_at_the_text_cap_is_delivered_and_one_byte_more_is_not() {
        let mut h = both();
        let fits = "a".repeat(DEFAULT_CLIPBOARD_TEXT_BYTES / 2 - 1);
        let data = encode_unicode_text(&fits);
        assert_eq!(data.len(), DEFAULT_CLIPBOARD_TEXT_BYTES);
        let out = copy(&mut h, &fits, at(0));
        // Not assert_eq!, which would print half a million characters.
        assert!(
            remote_text(&out).as_deref() == Some(fits.as_str()),
            "a text of exactly the cap is delivered whole: {:?}",
            not_copied(&out)
        );

        let mut past = data.as_slice().to_vec();
        past.push(0x41); // an odd last byte, which the decoder would ignore
        h.on_input(at(10));
        h.on_message(list(&[13]), at(11));
        let big = Pdu::FormatDataResponse(Some(ClipboardBytes::from(past))).build(true);
        assert_eq!(
            not_copied(&h.on_message(big, at(12))),
            [NotCopied::TooLarge {
                bytes: DEFAULT_CLIPBOARD_TEXT_BYTES + 1
            }]
        );
    }

    // ── answers that never come ─────────────────────────────────────────

    #[test]
    fn a_short_response_ends_the_request_and_the_next_list_is_fetched() {
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        let out = h.on_message(RDPECLIP_4_4_2[..20].to_vec(), at(2));
        assert_eq!(not_copied(&out), [NotCopied::Failed]);
        h.on_input(at(3));
        assert_eq!(sent(&h.on_message(list(&[13]), at(4))).len(), 2);
    }

    #[test]
    fn a_response_cut_by_a_new_chain_is_failed() {
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        assert_eq!(not_copied(&h.on_cut(at(2), false)), [NotCopied::Failed]);
        // A cut with nothing in flight reports nothing.
        assert!(h.on_cut(at(3), false).events.is_empty());
    }

    /// grd starts an answer within about 4 s unless its clipboard is off or
    /// its cliprdr thread has ended, so 5 s with nothing arriving on the
    /// channel means none is coming; how long one takes once it has begun is
    /// the link's (the case after this). The first abandonment warns, later
    /// ones do not.
    #[test]
    fn a_request_unanswered_for_5_s_is_abandoned() {
        crate::test_log::install();
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        assert!(h.on_input(at(4_000)).events.is_empty());
        assert!(h.tick(at(5_001)).events.is_empty());
        // Seen at the next list, the request is abandoned and the list's own
        // goes at once.
        let out = h.on_message(list(&[13]), at(5_500));
        assert_eq!(not_copied(&out), [NotCopied::Failed]);
        assert_eq!(sent(&out), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
        // Seen at a tick with no list waiting, it is failed.
        assert!(h.tick(at(10_500)).events.is_empty());
        assert_eq!(not_copied(&h.tick(at(10_501))), [NotCopied::Failed]);
        let warnings = crate::test_log::records()
            .into_iter()
            .filter(|(l, m)| {
                *l == Level::Warn
                    && m == "[cliprdr] nothing arrived on the channel for 5 s while a request \
                            waited; abandoned"
            })
            .count();
        assert_eq!(warnings, 1);
    }

    /// The wait is for an answer that is not coming, not for one still
    /// arriving: every chunk on the channel that completes no message
    /// restarts it, so an answer spread over more than 5 s is read, and one
    /// that stops is abandoned 5 s after its last chunk (the review's
    /// protocol-1).
    #[test]
    fn a_chunk_on_the_channel_restarts_the_wait() {
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        for ms in [5_000, 10_000, 15_000] {
            assert!(h.tick(at(ms)).events.is_empty(), "at {ms}");
            let out = h.on_chunk(at(ms));
            assert!(out.events.is_empty() && out.messages.is_empty());
        }
        let out = h.on_message(response("slow"), at(19_000));
        assert_eq!(remote_text(&out).as_deref(), Some("slow"));

        h.on_input(at(20_000));
        h.on_message(list(&[13]), at(20_010));
        h.on_chunk(at(21_000));
        assert!(h.tick(at(26_000)).events.is_empty(), "5 s exactly");
        assert_eq!(not_copied(&h.tick(at(26_001))), [NotCopied::Failed]);
        // With nothing in flight a chunk is nothing to wait on.
        assert!(h.on_chunk(at(27_000)).events.is_empty());
        assert!(h.tick(at(40_000)).events.is_empty());
    }

    /// Whatever ends the request on the channel is matched to it before the
    /// time is looked at, however late it is read (protocol-1): a response,
    /// well formed or short, a chain dropped over the cap and a chain cut
    /// each end the request as themselves, and no line says the server did
    /// not answer. A server list is read after the time, so the abandonment
    /// is still reported ahead of it (the case above).
    #[test]
    fn an_answer_read_past_the_wait_is_still_the_answer() {
        let requested = || {
            crate::test_log::install();
            let mut h = both();
            h.on_input(at(0));
            h.on_message(list(&[13]), at(1));
            h
        };
        let late = at(5_002);
        let not_answered = || {
            crate::test_log::records()
                .iter()
                .any(|(_, m)| m.contains("while a request waited"))
        };

        let mut h = requested();
        let out = h.on_message(response("late"), late);
        assert_eq!(remote_text(&out).as_deref(), Some("late"));
        assert!(!not_answered(), "a response");

        let mut h = requested();
        let whole = response("late and short");
        let out = h.on_message(whole[..whole.len() - 4].to_vec(), late);
        assert_eq!(not_copied(&out), [NotCopied::Failed]);
        assert!(!not_answered(), "a short response");
        assert!(crate::test_log::records()
            .iter()
            .any(|(l, m)| *l == Level::Warn && m.starts_with("[cliprdr] malformed PDU dropped")));

        let mut h = requested();
        let out = h.on_dropped_as(4_000_008, late);
        assert_eq!(not_copied(&out), [NotCopied::TooLarge { bytes: 4_000_000 }]);
        assert!(!not_answered(), "a chain over the cap");

        let mut h = requested();
        assert_eq!(not_copied(&h.on_cut(late, false)), [NotCopied::Failed]);
        assert!(!not_answered(), "a chain cut");
    }

    /// An answer that stalls past the wait halfway through is still its
    /// request's (protocol-1): that request is abandoned and owed it, the
    /// newer list's request goes while its chain is open, and the chain's
    /// end, whole or cut, is the older request's. A chain that ends as
    /// something else than an answer is read as what it is, and the older
    /// request's answer still comes before the newer one's.
    #[test]
    fn a_stalled_answer_is_the_abandoned_requests() {
        let requested_twice = || {
            let mut h = both();
            h.on_input(at(0));
            h.on_message(list(&[13]), at(1));
            h.on_input(at(10));
            h.on_message(list(&[13]), at(11));
            h.on_chunk(at(100));
            let out = h.tick(at(5_101));
            assert_eq!(out.messages.len(), 1, "the newer list's request");
            assert!(out.events.is_empty());
            h
        };

        let mut h = requested_twice();
        let out = h.on_message(response("older"), at(6_000));
        assert!(out.events.is_empty() && out.messages.is_empty());
        let out = h.on_message(response("newer"), at(6_100));
        assert_eq!(remote_text(&out).as_deref(), Some("newer"));

        let mut h = requested_twice();
        let out = h.on_cut(at(6_000), false);
        assert!(out.events.is_empty(), "the older chain cut");
        let out = h.on_message(response("newer"), at(6_000));
        assert_eq!(remote_text(&out).as_deref(), Some("newer"));

        let mut h = requested_twice();
        let unknown = Pdu::Other { msg_type: 0x00FF }.build(true);
        assert!(h.on_message(unknown, at(6_000)).events.is_empty());
        let out = h.on_message(response("older"), at(6_050));
        assert!(out.events.is_empty());
        let out = h.on_message(response("newer"), at(6_100));
        assert_eq!(remote_text(&out).as_deref(), Some("newer"));

        // An answer in chunks that ends in time is its own request's, and so
        // is the next one's.
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        h.on_chunk(at(100));
        let out = h.on_message(response("first"), at(200));
        assert_eq!(remote_text(&out).as_deref(), Some("first"));
        h.on_input(at(300));
        h.on_message(list(&[13]), at(301));
        let out = h.on_message(response("second"), at(400));
        assert_eq!(remote_text(&out).as_deref(), Some("second"));
    }

    /// The chunk that cut a chain can begin something else, a message, a
    /// chain dropped over the cap or a chain still arriving, which came
    /// before any request the loss sends, and so is not its answer; nor,
    /// once that request is abandoned, the answer it is owed. It can still
    /// be the answer to a request sent before it: one in flight when the
    /// lost chain was an older request's.
    #[test]
    fn what_a_cut_began_answers_no_request_sent_after_it() {
        let second_waiting = || {
            let mut h = both();
            h.on_input(at(0));
            h.on_message(list(&[13]), at(1));
            h.on_input(at(10));
            h.on_message(list(&[13]), at(11));
            h.on_chunk(at(100));
            h
        };
        let cut_sends_the_second = |h: &mut CliprdrHandler, began: bool| {
            let out = h.on_cut(at(200), began);
            assert_eq!(sent(&out), [RDPECLIP_4_4_1.to_vec()], "the second request");
            assert!(out.events.is_empty());
        };

        // A message whole in the cutting chunk.
        let mut h = second_waiting();
        cut_sends_the_second(&mut h, true);
        let out = h.on_message(response("what cut it"), at(200));
        assert!(out.events.is_empty() && out.messages.is_empty());
        let out = h.on_message(response("second"), at(300));
        assert_eq!(remote_text(&out).as_deref(), Some("second"));

        // A chain dropped at the cutting FIRST.
        let mut h = second_waiting();
        cut_sends_the_second(&mut h, true);
        assert!(h.on_dropped_as(4_000_008, at(200)).events.is_empty());
        let out = h.on_message(response("second"), at(300));
        assert_eq!(remote_text(&out).as_deref(), Some("second"));

        // A chain that the cutting FIRST opened, and its end, whole or lost.
        let mut h = second_waiting();
        cut_sends_the_second(&mut h, true);
        h.on_chunk(at(250));
        let out = h.on_message(response("what cut it"), at(260));
        assert!(out.events.is_empty());
        let out = h.on_message(response("second"), at(300));
        assert_eq!(remote_text(&out).as_deref(), Some("second"));

        let mut h = second_waiting();
        cut_sends_the_second(&mut h, true);
        assert!(h.on_cut(at(260), false).events.is_empty());
        let out = h.on_message(response("second"), at(300));
        assert_eq!(remote_text(&out).as_deref(), Some("second"));

        // Ended as something else, it is read as that.
        let mut h = second_waiting();
        cut_sends_the_second(&mut h, true);
        h.on_input(at(250));
        let out = h.on_message(list(&[13]), at(260));
        assert_eq!(
            sent(&out),
            [OK.to_vec()],
            "a list, waiting behind the second"
        );
        let out = h.on_message(response("second"), at(300));
        assert_eq!(sent(&out), [RDPECLIP_4_4_1.to_vec()], "the third request");
        let out = h.on_message(response("third"), at(400));
        assert_eq!(remote_text(&out).as_deref(), Some("third"));

        // The second request abandoned while it arrives: its answer is owed,
        // and comes after it.
        let mut h = second_waiting();
        cut_sends_the_second(&mut h, true);
        h.on_chunk(at(250));
        assert_eq!(not_copied(&h.tick(at(5_251))), [NotCopied::Failed]);
        assert!(h
            .on_message(response("what cut it"), at(5_300))
            .events
            .is_empty());
        h.on_input(at(5_400));
        let out = h.on_message(list(&[13]), at(5_410));
        assert_eq!(sent(&out), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
        let out = h.on_message(response("second"), at(5_500));
        assert!(out.events.is_empty(), "the second's answer, owed");
        let out = h.on_message(response("third"), at(5_600));
        assert_eq!(remote_text(&out).as_deref(), Some("third"));

        // With nothing beginning in the cutting chunk, the next answer is the
        // second request's.
        let mut h = second_waiting();
        cut_sends_the_second(&mut h, false);
        let out = h.on_message(response("second"), at(300));
        assert_eq!(remote_text(&out).as_deref(), Some("second"));

        // When the lost chain was an abandoned request's, the one in flight
        // was sent before what the cut began, which can be its answer.
        let mut h = second_waiting();
        assert_eq!(sent(&h.tick(at(5_101))), [RDPECLIP_4_4_1.to_vec()]);
        h.on_chunk(at(5_200));
        assert!(h.on_cut(at(5_300), true).messages.is_empty());
        let out = h.on_message(response("second"), at(5_300));
        assert_eq!(remote_text(&out).as_deref(), Some("second"));

        // So can an abandoned request's that is still owed: two abandoned,
        // the first's answer cut by the start of the second's, which settles
        // what is owed, and the next copy is itself again.
        let mut h = second_waiting();
        h.tick(at(5_101));
        assert_eq!(not_copied(&h.tick(at(10_102))), [NotCopied::Failed]);
        h.on_chunk(at(10_200));
        assert!(h.on_cut(at(10_300), true).events.is_empty());
        assert!(h
            .on_message(response("second"), at(10_300))
            .events
            .is_empty());
        let out = copy(&mut h, "third", at(10_400));
        assert_eq!(remote_text(&out).as_deref(), Some("third"));
    }

    /// An abandoned request is still owed its answer: the server answers
    /// every request (MS-RDPECLIP 3.1.5.4.2) in order, and 2.2.5.2 carries
    /// no request id, so the next answer on the channel, a response, a chain
    /// lost or a chain dropped over the cap, is the oldest owed one's.
    #[test]
    fn an_abandoned_requests_answer_is_still_owed() {
        let abandoned_with_a_list_waiting = || {
            crate::test_log::install();
            let mut h = both();
            h.on_input(at(0));
            h.on_message(list(&[13]), at(1));
            h.on_input(at(10));
            h.on_message(list(&[13]), at(11));
            let out = h.tick(at(5_002));
            assert_eq!(sent(&out), [RDPECLIP_4_4_1.to_vec()], "the newer request");
            assert!(out.events.is_empty());
            h
        };

        for (what, owed) in [
            ("a response", response("older")),
            ("a failed response", DATA_FAIL.to_vec()),
            ("a short response", response("older")[..12].to_vec()),
        ] {
            let mut h = abandoned_with_a_list_waiting();
            let out = h.on_message(owed, at(5_100));
            assert!(out.events.is_empty() && out.messages.is_empty(), "{what}");
            let out = h.on_message(response("newer"), at(5_200));
            assert_eq!(remote_text(&out).as_deref(), Some("newer"), "after {what}");
        }

        let mut h = abandoned_with_a_list_waiting();
        assert!(h.on_cut(at(5_100), false).events.is_empty(), "a chain lost");
        let out = h.on_message(response("newer"), at(5_200));
        assert_eq!(remote_text(&out).as_deref(), Some("newer"));

        let mut h = abandoned_with_a_list_waiting();
        assert!(h.on_dropped_as(4_000_008, at(5_100)).events.is_empty());
        let out = h.on_message(response("newer"), at(5_200));
        assert_eq!(remote_text(&out).as_deref(), Some("newer"));

        // With no list waiting, the owed answer comes to no request, which is
        // no surprise, and the next copy is itself again.
        crate::test_log::install();
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        assert_eq!(not_copied(&h.tick(at(5_002))), [NotCopied::Failed]);
        let out = h.on_message(response("older"), at(5_100));
        assert!(out.events.is_empty() && out.messages.is_empty());
        assert!(
            !crate::test_log::records()
                .iter()
                .any(|(l, m)| *l == Level::Warn && m.contains("no request in flight")),
            "an owed answer is expected"
        );
        let out = copy(&mut h, "next", at(5_200));
        assert_eq!(remote_text(&out).as_deref(), Some("next"));

        // Two abandoned in a row are two answers owed, in order.
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        h.on_input(at(10));
        h.on_message(list(&[13]), at(11));
        assert_eq!(h.tick(at(5_002)).messages.len(), 1, "the second request");
        h.on_input(at(9_000));
        h.on_message(list(&[13]), at(9_010));
        let out = h.tick(at(10_003));
        assert_eq!(sent(&out), [RDPECLIP_4_4_1.to_vec()], "the third request");
        for older in ["first", "second"] {
            let out = h.on_message(response(older), at(10_100));
            assert!(out.events.is_empty(), "{older}");
        }
        let out = h.on_message(response("third"), at(10_200));
        assert_eq!(remote_text(&out).as_deref(), Some("third"));

        // A second Monitor Ready starts the channel over, and what the
        // server owed before it is forgotten with the request in flight.
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        h.tick(at(5_002));
        h.on_message(RDPECLIP_4_1_2.to_vec(), at(5_100));
        h.on_message(OK.to_vec(), at(5_101));
        let out = copy(&mut h, "after the restart", at(5_200));
        assert_eq!(remote_text(&out).as_deref(), Some("after the restart"));
    }

    /// A late answer after the abandonment has no request to answer.
    #[test]
    fn an_answer_with_no_request_in_flight_is_ignored() {
        let mut h = both();
        let out = h.on_message(RDPECLIP_4_4_2.to_vec(), at(0));
        assert!(out.events.is_empty() && out.messages.is_empty());
    }

    #[test]
    fn without_a_clock_nothing_expires() {
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), None);
        h.on_message(RDPECLIP_4_1_2.to_vec(), None);
        h.on_message(OK.to_vec(), None);
        h.on_input(None);
        h.on_message(list(&[13]), None);
        assert!(h.tick(None).events.is_empty());
        let out = h.on_message(RDPECLIP_4_4_2.to_vec(), None);
        assert_eq!(remote_text(&out).as_deref(), Some("hello world"));
    }

    /// One request at a time, as grd serialises them: a newer list waits for
    /// the answer in flight, which is then stale and dropped.
    #[test]
    fn two_lists_with_a_request_in_flight_deliver_only_the_second() {
        let mut h = both();
        h.on_input(at(0));
        assert_eq!(sent(&h.on_message(list(&[13]), at(1))).len(), 2);
        h.on_input(at(2));
        assert_eq!(sent(&h.on_message(list(&[13]), at(3))), [OK.to_vec()]);
        let out = h.on_message(response("first"), at(4));
        assert!(out.events.is_empty());
        assert_eq!(sent(&out), [RDPECLIP_4_4_1.to_vec()]);
        let out = h.on_message(response("second"), at(5));
        assert_eq!(remote_text(&out).as_deref(), Some("second"));
    }

    /// A newer list that is not fetched makes the answer in flight stale too:
    /// the remote clipboard has moved on from the text it would bring.
    #[test]
    fn a_newer_list_without_text_makes_the_answer_in_flight_stale() {
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        h.on_input(at(2));
        assert_eq!(
            not_copied(&h.on_message(list(&[2]), at(3))),
            [NotCopied::NoText]
        );
        let out = h.on_message(response("stale"), at(4));
        assert!(out.events.is_empty() && out.messages.is_empty());
    }

    /// So does a newer list with text that is not fetched for want of the
    /// user's key or button (the review's protocol-3): nothing of it is
    /// fetched, and the remote clipboard has moved on from the older text
    /// all the same, which delivered would be written over the local one.
    #[test]
    fn a_newer_list_with_no_intent_makes_the_answer_in_flight_stale() {
        let mut h = both();
        h.on_input(at(1_000));
        assert_eq!(sent(&h.on_message(list(&[1, 13]), at(1_050))).len(), 2);
        let out = h.on_message(list(&[1, 13]), at(3_500));
        assert_eq!(sent(&out), [OK.to_vec()]);
        assert_eq!(
            out.events,
            [listed(&["text", "other"])],
            "reported, not fetched"
        );
        let out = h.on_message(response("older"), at(3_600));
        assert!(out.events.is_empty() && out.messages.is_empty());
    }

    // ── local to remote ─────────────────────────────────────────────────

    /// An offer that goes while a fetch is in flight replaces the remote
    /// clipboard the fetch was reading: its answer is the older remote text,
    /// and delivered it would overwrite the user's newer local copy while the
    /// remote kept the offer. It is dropped, and a list waiting for its own
    /// request gets none either.
    #[test]
    fn an_offer_makes_the_answer_in_flight_stale() {
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[1, 13]), at(1));
        assert_eq!(h.offer(&text("newer local"), at(2)).0, ClipboardOffer::Sent);
        let out = h.on_message(response("older remote"), at(3));
        assert!(out.events.is_empty() && out.messages.is_empty());

        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        h.on_input(at(2));
        assert_eq!(sent(&h.on_message(list(&[13]), at(3))), [OK.to_vec()]);
        assert_eq!(h.offer(&text("newer local"), at(4)).0, ClipboardOffer::Sent);
        let out = h.on_message(response("older remote"), at(5));
        assert!(out.events.is_empty() && out.messages.is_empty());
    }

    /// Decision 10: an offer before the channel is ready is refused and
    /// nothing is kept.
    #[test]
    fn an_offer_before_monitor_ready_is_not_ready() {
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        let (outcome, out) = h.offer(&text("early"), at(0));
        assert_eq!(outcome, ClipboardOffer::NotReady);
        assert!(out.messages.is_empty());
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(1));
        h.on_message(RDPECLIP_4_1_2.to_vec(), at(1));
        assert_eq!(
            sent(&h.on_message(request(13), at(2))),
            [DATA_FAIL.to_vec()]
        );
    }

    #[test]
    fn an_offer_is_the_list_and_grds_request_gets_the_text() {
        let mut h = both();
        let (outcome, out) = h.offer(&text("hello world"), at(0));
        assert_eq!(outcome, ClipboardOffer::Sent);
        assert_eq!(sent(&out), [LONG_OFFER.to_vec()]);
        h.on_message(OK.to_vec(), at(2));
        assert_eq!(
            sent(&h.on_message(RDPECLIP_4_4_1.to_vec(), at(3))),
            [RDPECLIP_4_4_2.to_vec()]
        );
        // Asked again for the same list, it answers again.
        assert_eq!(
            sent(&h.on_message(RDPECLIP_4_4_1.to_vec(), at(4))),
            [RDPECLIP_4_4_2.to_vec()]
        );
        // Anything else is FAIL with no data (3.1.5.4.3).
        assert_eq!(sent(&h.on_message(request(1), at(5))), [DATA_FAIL.to_vec()]);
    }

    #[test]
    fn a_server_list_takes_the_offer_away() {
        let mut h = both();
        h.offer(&text("mine"), at(0));
        h.on_message(OK.to_vec(), at(1));
        h.on_message(list(&[1, 13]), at(2));
        assert_eq!(
            sent(&h.on_message(request(13), at(3))),
            [DATA_FAIL.to_vec()]
        );
    }

    /// Lists that cross. A server list that comes before the server's answer
    /// to ours was sent before the server read ours: there ours came second,
    /// so ours is what the remote clipboard holds, and the server asks us for
    /// it. Taken for a newer copy on the remote desktop, as it was, the
    /// offer was forgotten and every request for it failed, so a paste there
    /// gave nothing. Found 2026-12-07 by the lab's check, after a copy made
    /// on the maintainer's phone still did not reach the remote desktop;
    /// the order below is the lab's gnome-remote-desktop 51.0 after a
    /// rejoin, off the page's log: its own list for the clipboard it still
    /// held, 4 ms after the offer of a copy made while the page was away,
    /// then its request.
    #[test]
    fn a_server_list_that_crossed_our_offer_leaves_the_offer() {
        crate::test_log::install();
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(0));
        // Monitor Ready: our empty first list goes.
        h.on_message(RDPECLIP_4_1_2.to_vec(), at(0));
        // The copy made while away, offered before that list is answered.
        let (outcome, out) = h.offer(&text("hello world"), at(8));
        assert_eq!(outcome, ClipboardOffer::Sent);
        assert_eq!(sent(&out), [LONG_OFFER.to_vec()]);
        // The server's answer to the empty list, then its own list, sent
        // before it read our offer.
        h.on_message(OK.to_vec(), at(11));
        let crossed = h.on_message(list(&[13]), at(12));
        assert_eq!(
            sent(&crossed),
            [OK.to_vec()],
            "answered OK as every list is, and nothing asked of it"
        );
        assert!(
            crossed.events.is_empty(),
            "no copy on the remote desktop is said: ours is what it holds"
        );
        assert!(crate::test_log::records().iter().any(|(l, m)| {
            *l == Level::Debug && m.starts_with("[cliprdr]") && m.contains("before it read ours")
        }));
        // Its request for ours, as grd makes at once, and at the paste.
        for ms in [14, 300] {
            assert_eq!(
                sent(&h.on_message(RDPECLIP_4_4_1.to_vec(), at(ms))),
                [RDPECLIP_4_4_2.to_vec()],
                "the text, not FAIL"
            );
        }
        // Its answer to our offer is said to the frontend as the offer's.
        let answered = h.on_message(OK.to_vec(), at(301));
        assert!(matches!(
            answered.events[..],
            [ClipboardEvent::OfferAnswered { ok: true }]
        ));
        // A list after that answer is a newer copy on the remote desktop,
        // as before: the offer goes.
        let newer = h.on_message(list(&[13]), at(400));
        assert!(newer
            .events
            .iter()
            .any(|e| matches!(e, ClipboardEvent::RemoteList { .. })));
        assert_eq!(
            sent(&h.on_message(request(13), at(401))),
            [DATA_FAIL.to_vec()]
        );
    }

    /// The same mid-session, with the person's own key before the server's
    /// list: a list that crossed our offer is not fetched either, the
    /// server having put ours over what it listed.
    #[test]
    fn a_server_list_that_crossed_our_offer_is_not_fetched() {
        let mut h = both();
        h.on_input(at(0));
        h.offer(&text("mine"), at(10));
        let crossed = h.on_message(list(&[13]), at(11));
        assert_eq!(sent(&crossed), [OK.to_vec()], "no Format Data Request");
        assert!(crossed.events.is_empty());
        // Answered, the next list of the server's is fetched as any is.
        h.on_message(OK.to_vec(), at(12));
        h.on_input(at(20));
        let fetched = h.on_message(list(&[13]), at(21));
        assert_eq!(sent(&fetched).len(), 2, "OK and the request for the text");
    }

    /// The crossing is no wait for ever: a server that has not answered our
    /// offer within the time a request is given has its next list taken as
    /// a copy made there, as before, so its copies still come here.
    #[test]
    fn an_offer_unanswered_for_5_s_no_longer_holds_the_servers_list_off() {
        let mut h = both();
        h.offer(&text("mine"), at(0));
        // Within the wait the list crossed ours, and says nothing.
        assert!(h.on_message(list(&[13]), at(5_000)).events.is_empty());
        // Past it, a list is the remote desktop's newer copy.
        h.on_input(at(5_100));
        let out = h.on_message(list(&[13]), at(5_101));
        assert!(out
            .events
            .iter()
            .any(|e| matches!(e, ClipboardEvent::RemoteList { .. })));
        assert_eq!(sent(&out).len(), 2, "OK and the request for the text");
        assert_eq!(
            sent(&h.on_message(request(13), at(5_102)))[0],
            DATA_FAIL.to_vec(),
            "the offer is gone, as before"
        );
    }

    /// 3.1.5.2.4: a list the server failed has its requests answered FAIL.
    #[test]
    fn an_offer_the_server_failed_is_forgotten() {
        crate::test_log::install();
        let mut h = both();
        h.offer(&text("mine"), at(0));
        h.on_message(FAIL.to_vec(), at(1));
        assert_eq!(
            sent(&h.on_message(request(13), at(2))),
            [DATA_FAIL.to_vec()]
        );
        assert!(crate::test_log::records()
            .iter()
            .any(|(l, m)| *l == Level::Warn && m.starts_with("[cliprdr]")));
    }

    /// A Format List Response answers the oldest list awaiting one, so a
    /// FAIL to an older offer says nothing of the newer one, which is still
    /// what the server's request gets; the newer one's own FAIL forgets it.
    #[test]
    fn a_failure_of_an_older_offer_leaves_the_newer_one() {
        let mut h = both();
        h.offer(&text("first"), at(0));
        h.offer(&text("second"), at(1));
        h.on_message(FAIL.to_vec(), at(2));
        assert_eq!(
            sent(&h.on_message(request(13), at(3))),
            [response("second")]
        );
        h.on_message(FAIL.to_vec(), at(4));
        assert_eq!(
            sent(&h.on_message(request(13), at(5))),
            [DATA_FAIL.to_vec()]
        );
    }

    // ── the answer to an offer ──────────────────────────────────────────

    /// docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 3: the
    /// server's Format List Response to an offer's list (MS-RDPECLIP
    /// 2.2.3.2) reaches the frontend, CB_RESPONSE_OK as `ok` and
    /// CB_RESPONSE_FAIL as not, for a text, an image, files and a clear
    /// alike, and nothing is sent for it.
    #[test]
    fn the_answer_to_an_offers_list_is_reported_ok_or_fail() {
        for (answer, ok) in [(OK, true), (FAIL, false)] {
            let answered = [ClipboardEvent::OfferAnswered { ok }];

            let mut h = both();
            assert_eq!(h.offer(&text("mine"), at(0)).0, ClipboardOffer::Sent);
            let out = h.on_message(answer.to_vec(), at(1));
            assert_eq!(out.events, answered, "a text, ok {ok}");
            assert!(out.messages.is_empty(), "a text, ok {ok}");

            let mut h = imaging();
            let offer = image_offer(&png(1, 1, &[]), 1, 1);
            assert_eq!(h.offer_image(offer, at(0)).0, ClipboardOffer::Sent);
            let out = h.on_message(answer.to_vec(), at(1));
            assert_eq!(out.events, answered, "an image, ok {ok}");

            let mut h = ready_files(ClipboardDirection::Both);
            let offer = offer_of(spec_files());
            assert_eq!(h.offer_files(offer, at(0)).0, ClipboardOffer::Sent);
            let out = h.on_message(answer.to_vec(), at(1));
            assert_eq!(out.events, answered, "files, ok {ok}");

            let mut h = both();
            assert_eq!(h.clear(at(0)).0, ClipboardOffer::Sent);
            let out = h.on_message(answer.to_vec(), at(1));
            assert_eq!(out.events, answered, "a clear, ok {ok}");
        }
    }

    /// An OK for an offer core has since forgotten, since the direction no
    /// longer sends to the remote desktop, is reported as not OK: grd holds
    /// the list, but every request for it is FAILed, so a paste on the
    /// remote desktop gets nothing and a frontend must not paste on it.
    #[test]
    fn an_ok_for_a_forgotten_offer_is_reported_as_not_ok() {
        for direction in [ClipboardDirection::Paused, ClipboardDirection::ToLocal] {
            let mut h = ready_files(ClipboardDirection::Both);
            let offer = offer_of(spec_files());
            assert_eq!(h.offer_files(offer, at(0)).0, ClipboardOffer::Sent);
            h.set_direction(direction);
            let out = h.on_message(OK.to_vec(), at(1));
            assert_eq!(
                out.events,
                [ClipboardEvent::OfferAnswered { ok: false }],
                "{direction}"
            );
        }
    }

    /// The answer to the empty list sent at Monitor Ready is the copy-intent
    /// rule's and is not reported, OK or FAIL, at the first Monitor Ready
    /// and at a second one, which forgets an offer still awaiting its
    /// answer; the rule itself is unchanged. An offer sent before that
    /// answer is answered after it, and only its answer is reported.
    #[test]
    fn the_answer_to_the_empty_first_list_is_not_reported() {
        let init = || {
            let mut h = CliprdrHandler::new(
                ClipboardDirection::Both,
                ClipboardControls::Strip,
                false,
                false,
            );
            h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(0));
            h.on_message(RDPECLIP_4_1_2.to_vec(), at(0));
            h
        };
        for answer in [OK, FAIL] {
            let mut h = init();
            let out = h.on_message(answer.to_vec(), at(1));
            assert!(out.events.is_empty() && out.messages.is_empty());
            h.on_input(at(2));
            assert_eq!(
                sent(&h.on_message(list(&[13]), at(3))),
                [OK.to_vec(), RDPECLIP_4_4_1.to_vec()],
                "a key after the answer still makes a list a copy"
            );
        }

        let mut h = init();
        assert_eq!(h.offer(&text("early"), at(1)).0, ClipboardOffer::Sent);
        assert!(
            h.on_message(OK.to_vec(), at(2)).events.is_empty(),
            "the empty list's"
        );
        assert_eq!(
            h.on_message(OK.to_vec(), at(3)).events,
            [ClipboardEvent::OfferAnswered { ok: true }],
            "the offer's"
        );

        let mut h = both();
        assert_eq!(h.offer(&text("mine"), at(0)).0, ClipboardOffer::Sent);
        h.on_message(RDPECLIP_4_1_2.to_vec(), at(1));
        assert!(
            h.on_message(OK.to_vec(), at(2)).events.is_empty(),
            "the second empty list's"
        );
    }

    /// Lists are answered in order, so with two offers awaiting answers
    /// the first answer is the older offer's, which says nothing of the
    /// newer one and is not reported; the second is the latest offer's.
    /// A response with no list awaiting it answers nothing.
    #[test]
    fn only_the_latest_offers_answer_is_reported() {
        let mut h = both();
        assert_eq!(h.offer(&text("first"), at(0)).0, ClipboardOffer::Sent);
        assert_eq!(h.offer(&text("second"), at(1)).0, ClipboardOffer::Sent);
        assert!(
            h.on_message(OK.to_vec(), at(2)).events.is_empty(),
            "the older offer's"
        );
        assert_eq!(
            h.on_message(FAIL.to_vec(), at(3)).events,
            [ClipboardEvent::OfferAnswered { ok: false }],
            "the latest offer's"
        );
        assert!(
            h.on_message(OK.to_vec(), at(4)).events.is_empty(),
            "no list awaiting"
        );
    }

    #[test]
    fn empty_and_oversized_offers_are_refused() {
        let mut h = both();
        for empty in ["", "\0", "\0text after a NUL"] {
            let (outcome, out) = h.offer(&text(empty), at(0));
            assert_eq!(outcome, ClipboardOffer::Empty, "{empty:?}");
            assert!(out.messages.is_empty());
        }
        let big = "a".repeat(DEFAULT_CLIPBOARD_TEXT_BYTES / 2);
        let (outcome, out) = h.offer(&text(&big), at(0));
        assert_eq!(
            outcome,
            ClipboardOffer::TooLarge {
                bytes: DEFAULT_CLIPBOARD_TEXT_BYTES + 2
            }
        );
        assert!(out.messages.is_empty());
        // One character less fits: DEFAULT_CLIPBOARD_TEXT_BYTES exactly.
        let fits = "a".repeat(DEFAULT_CLIPBOARD_TEXT_BYTES / 2 - 1);
        assert_eq!(h.offer(&text(&fits), at(0)).0, ClipboardOffer::Sent);
    }

    // ── an offer still held (docs/design/2026-12-11-an-offer-sent-once.md) ──

    /// The text core holds, offered again by a paste that compared it with
    /// the text held, is still offered: no Format List goes, since
    /// gnome-remote-desktop drops the copy it holds and asks for it again at
    /// every list of ours (`grd-clipboard-rdp.c`; measured 2026-12-11 in the
    /// maintainer's session on testhost, a text of 165 KiB uploaded twice,
    /// 55 s apart), and nothing changes: the server's requests are answered
    /// from it, the answer to its list is still its own, and a request after
    /// a key is still one after a key. The same text handed over whole,
    /// never compared, is a new offer, as a copy made here is.
    #[test]
    fn the_text_held_offered_again_is_still_offered() {
        crate::test_log::install();
        let mut h = both();
        assert_eq!(h.offer(&text("hello world"), at(0)).0, ClipboardOffer::Sent);
        h.on_input(at(1));
        for back in ["hello world", "hello world\0and what follows"] {
            let (outcome, out) = again(&mut h, back, at(2));
            assert_eq!(outcome, ClipboardOffer::StillOffered, "{back:?}");
            assert!(out.messages.is_empty() && out.events.is_empty());
        }
        assert!(crate::test_log::records().iter().any(|(l, m)| {
            *l == Level::Debug && m == "[cliprdr] offer of 24 bytes not sent: StillOffered"
        }));
        // One list awaits its answer, and it is the offer's.
        assert_eq!(
            h.on_message(OK.to_vec(), at(3)).events,
            [ClipboardEvent::OfferAnswered { ok: true }]
        );
        assert!(h.on_message(OK.to_vec(), at(4)).events.is_empty());
        let out = h.on_message(RDPECLIP_4_4_1.to_vec(), at(5));
        assert_eq!(sent(&out), [RDPECLIP_4_4_2.to_vec()]);
        assert_eq!(
            out.answer.map(|a| a.early),
            Some(false),
            "the key since the offer still counts"
        );
        // The same text with other line ends is the same on the wire.
        let mut h = both();
        h.offer(&text("a\nb"), at(0));
        assert_eq!(
            again(&mut h, "a\r\nb", at(1)).0,
            ClipboardOffer::StillOffered
        );
        // Another text is a new offer, and so is the first one after it.
        assert_eq!(h.offer(&text("a b"), at(2)).0, ClipboardOffer::Sent);
        assert_eq!(again(&mut h, "a\nb", at(3)).0, ClipboardOffer::Sent);
        // Handed over whole, the text held is a new offer: its list goes.
        let (outcome, out) = h.offer(&text("a\nb"), at(4));
        assert_eq!(outcome, ClipboardOffer::Sent, "never compared");
        assert_eq!(sent(&out).last(), Some(&LONG_OFFER.to_vec()));
    }

    /// A list of the server's that crossed the offer leaves it held, so the
    /// offer is still offered after it as before.
    #[test]
    fn a_crossed_list_leaves_the_offer_still_offered() {
        let mut h = both();
        h.offer(&text("mine"), at(0));
        assert_eq!(again(&mut h, "mine", at(1)).0, ClipboardOffer::StillOffered);
        assert!(
            h.on_message(list(&[13]), at(2)).events.is_empty(),
            "crossed"
        );
        assert_eq!(again(&mut h, "mine", at(3)).0, ClipboardOffer::StillOffered);
        assert_eq!(sent(&h.on_message(request(13), at(4))), [response("mine")]);
    }

    /// Whatever takes the offer away makes the next offer of the same text a
    /// new one, its list sent: a newer list of the server's, a direction that
    /// no longer sends and back, a list the server failed, a restarted server
    /// clipboard, a clear, and an offer of anything else; and an answer the
    /// frontend found went late, after which the server may hold no copy of
    /// the offer held, though it is still the remote clipboard's.
    #[test]
    fn what_takes_the_offer_away_makes_the_same_text_a_new_offer() {
        type Step = fn(&mut CliprdrHandler);
        let steps: [(&str, Step); 8] = [
            ("a newer list", |h| {
                h.on_message(OK.to_vec(), at(1));
                h.on_message(list(&[13]), at(2));
            }),
            ("paused and back", |h| {
                h.set_direction(ClipboardDirection::Paused);
                h.set_direction(ClipboardDirection::Both);
            }),
            ("only to this computer and back", |h| {
                h.set_direction(ClipboardDirection::ToLocal);
                h.set_direction(ClipboardDirection::Both);
            }),
            ("a failed list", |h| {
                h.on_message(FAIL.to_vec(), at(1));
            }),
            ("a second Monitor Ready", |h| {
                h.on_message(RDPECLIP_4_1_2.to_vec(), at(1));
                h.on_message(OK.to_vec(), at(2));
            }),
            ("a clear", |h| {
                assert_eq!(h.clear(at(1)).0, ClipboardOffer::Sent);
            }),
            ("another text", |h| {
                assert_eq!(h.offer(&text("other"), at(1)).0, ClipboardOffer::Sent);
            }),
            ("an answer that went late", |h| {
                h.on_message(OK.to_vec(), at(1));
                h.on_message(request(13), at(2));
                h.answer_late();
            }),
        ];
        for (what, step) in steps {
            let mut h = both();
            assert_eq!(h.offer(&text("mine"), at(0)).0, ClipboardOffer::Sent);
            assert_eq!(
                again(&mut h, "mine", at(0)).0,
                ClipboardOffer::StillOffered,
                "before {what}"
            );
            step(&mut h);
            let (outcome, out) = again(&mut h, "mine", at(10_000));
            assert_eq!(outcome, ClipboardOffer::Sent, "after {what}");
            assert_eq!(sent(&out).last(), Some(&LONG_OFFER.to_vec()), "{what}");
            // And the offer sent anew is the one held, still offered after it.
            assert_eq!(
                again(&mut h, "mine", at(10_001)).0,
                ClipboardOffer::StillOffered,
                "{what}"
            );
        }

        // The answer to an older offer's list says nothing of the newer one,
        // which stays held, so it is still offered.
        let mut h = both();
        h.offer(&text("first"), at(0));
        h.offer(&text("second"), at(1));
        h.on_message(FAIL.to_vec(), at(2));
        assert_eq!(
            again(&mut h, "second", at(3)).0,
            ClipboardOffer::StillOffered
        );

        // Files are offered as they come, the same ones again included.
        let mut h = ready_files(ClipboardDirection::Both);
        assert_eq!(h.offer(&text("mine"), at(0)).0, ClipboardOffer::Sent);
        for ms in [1, 2] {
            let (outcome, _) = h.offer_files(offer_of(spec_files()), at(ms));
            assert_eq!(outcome, ClipboardOffer::Sent);
        }
        assert_eq!(again(&mut h, "mine", at(3)).0, ClipboardOffer::Sent);
    }

    /// A text taken in pieces was compared with the offer held as they came
    /// (`ClipboardTextPieces::compare_with`), so the offer does not walk it
    /// again; compared with an offer that is no longer held, it is a new
    /// offer, whatever its bytes, since nothing then says it is the text the
    /// remote clipboard has.
    #[test]
    fn pieces_compared_with_the_offer_held_are_still_offered() {
        let mut h = both();
        assert_eq!(h.text_offered().map(|t| t.wire_len()), None);
        assert_eq!(
            h.offer(&text("a\nb and more"), at(0)).0,
            ClipboardOffer::Sent
        );
        assert_eq!(h.text_offered().map(|t| t.wire_len()), Some(28));
        let mut pieces = ClipboardTextPieces::new(DEFAULT_CLIPBOARD_TEXT_BYTES, 0);
        pieces.compare_with(h.text_offered());
        pieces.push("a\r");
        pieces.push("\nb and more");
        assert_eq!(
            h.offer_pieces(pieces, at(1)).0,
            ClipboardOffer::StillOffered
        );

        let mut stale = ClipboardTextPieces::new(DEFAULT_CLIPBOARD_TEXT_BYTES, 0);
        stale.compare_with(h.text_offered());
        stale.push("a\nb and more");
        assert_eq!(h.offer(&text("other"), at(2)).0, ClipboardOffer::Sent);
        assert_eq!(
            h.offer(&text("a\nb and more"), at(3)).0,
            ClipboardOffer::Sent
        );
        assert_eq!(
            h.offer_pieces(stale, at(4)).0,
            ClipboardOffer::Sent,
            "compared with an offer no longer held"
        );
        // An image offer holds no text to compare with.
        let mut h = imaging();
        h.offer_image(image_offer(&png(1, 1, &[]), 1, 1), at(0));
        assert!(h.text_offered().is_none());
    }

    /// An image is held to the same rule as a text: the picture core holds,
    /// offered again by a paste that marked it so
    /// (`ClipboardImageOffer::offered_again`), its PNG, pixels and pasted
    /// file the same, is still offered, and any other is a new offer; so is
    /// the same picture not marked, as a copy made here is, and the same
    /// picture after its answer went late.
    #[test]
    fn the_image_held_offered_again_is_still_offered() {
        let mut h = imaging();
        let offer = image_offer(&png(2, 2, &[1, 2, 3]), 2, 2);
        assert_eq!(h.offer_image(offer.clone(), at(0)).0, ClipboardOffer::Sent);
        let (outcome, out) = h.offer_image(offer.clone().offered_again(), at(1));
        assert_eq!(outcome, ClipboardOffer::StillOffered);
        assert!(out.messages.is_empty() && out.events.is_empty());
        assert_eq!(
            sent(&h.on_message(request(GRD_PNG), at(2))),
            [data(&png(2, 2, &[1, 2, 3]))]
        );

        let other_png = image_offer(&png(2, 2, &[1, 2, 4]), 2, 2).offered_again();
        assert_eq!(h.offer_image(other_png, at(3)).0, ClipboardOffer::Sent);
        assert_eq!(
            h.offer_image(offer.clone().offered_again(), at(4)).0,
            ClipboardOffer::Sent
        );
        let other_pixels = ClipboardImageOffer::new(png(2, 2, &[1, 2, 3]), 2, 2, vec![9; 16])
            .unwrap()
            .offered_again();
        assert_eq!(h.offer_image(other_pixels, at(5)).0, ClipboardOffer::Sent);
        let jpeg = offer
            .clone()
            .with_original(EncodedFormat::Jpeg, vec![0xFF, 0xD8, 0xFF]);
        assert_eq!(h.offer_image(jpeg.clone(), at(6)).0, ClipboardOffer::Sent);
        assert_eq!(
            h.offer_image(jpeg.clone().offered_again(), at(7)).0,
            ClipboardOffer::StillOffered
        );
        assert_eq!(
            h.offer_image(jpeg.clone(), at(8)).0,
            ClipboardOffer::Sent,
            "not marked: a copy made here"
        );
        h.answer_late();
        assert_eq!(
            h.offer_image(jpeg.offered_again(), at(9)).0,
            ClipboardOffer::Sent,
            "its answer went late"
        );
        assert_eq!(
            h.offer_image(offer.clone().offered_again(), at(10)).0,
            ClipboardOffer::Sent
        );
        // A text between them is a new offer, and the image after it too.
        assert_eq!(h.offer(&text("mine"), at(11)).0, ClipboardOffer::Sent);
        assert_eq!(
            h.offer_image(offer.offered_again(), at(12)).0,
            ClipboardOffer::Sent
        );
    }

    // ── clearing (docs/design/2026-10-24-file-transfer-settings.md, 4) ──

    /// A Format Data Response with CB_RESPONSE_OK whose data is
    /// CF_UNICODETEXT's closing NUL alone (MS-RDPECLIP 2.2.5.2): dataLen 2.
    const NUL_ALONE: [u8; 10] = [0x05, 0x00, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00];

    /// grd 51 sets its selection only for a Format List that names a format
    /// (`grd_clipboard_update_server_mime_type_list`), so a clear is a text
    /// offer's list, CF_UNICODETEXT alone (2.2.3.1), and grd's request gets
    /// the empty text, its closing NUL alone, each time it asks; any other
    /// format gets FAIL (3.1.5.4.3). The server's answer to the list is
    /// reported as any offer's is. The empty text offered as a text is still
    /// refused: a clear is its own call, so a frontend cannot clear by
    /// accident.
    #[test]
    fn a_clear_offers_an_empty_text_whose_request_gets_its_nul_alone() {
        let mut h = both();
        let (outcome, out) = h.clear(at(0));
        assert_eq!(outcome, ClipboardOffer::Sent);
        assert_eq!(sent(&out), [LONG_OFFER.to_vec()]);
        assert!(out.events.is_empty());
        assert_eq!(
            h.on_message(OK.to_vec(), at(1)).events,
            [ClipboardEvent::OfferAnswered { ok: true }]
        );
        for asked in [2, 3] {
            assert_eq!(
                sent(&h.on_message(request(13), at(asked))),
                [NUL_ALONE.to_vec()]
            );
        }
        assert_eq!(sent(&h.on_message(request(1), at(4))), [DATA_FAIL.to_vec()]);

        let (outcome, out) = h.offer(&text(""), at(5));
        assert_eq!(outcome, ClipboardOffer::Empty);
        assert!(out.messages.is_empty());
    }

    /// A server without long names gets the short form of the same list, as
    /// any text offer does (2.2.3.1.1.1).
    #[test]
    fn a_clear_to_a_server_without_long_names_is_the_short_form() {
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        h.on_message(RDPECLIP_4_1_2.to_vec(), at(0));
        h.on_message(OK.to_vec(), at(0));
        let mut short = vec![
            0x02, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x0d, 0, 0, 0,
        ];
        short.extend_from_slice(&[0u8; 32]);
        assert_eq!(sent(&h.clear(at(1)).1), [short]);
    }

    /// A clear replaces whatever this client offered, as an offer does:
    /// every range the frontend was answering is failed before its list
    /// goes, and the files, image or text it held are not what a request
    /// gets any more.
    #[test]
    fn a_clear_replaces_the_offer_and_fails_its_waiting_ranges() {
        let fail = |stream_id| {
            Pdu::FileContentsResponse {
                stream_id,
                data: None,
            }
            .build(true)
        };
        let mut h = ready_files(ClipboardDirection::Both);
        h.offer_files(offer_of(spec_files()), at(10));
        h.on_message(RDPECLIP_4_4_3_2.to_vec(), at(11));
        h.on_message(
            file_request(3, 0, FileRequest::Range { offset: 0, len: 4 }),
            at(11),
        );
        let (outcome, out) = h.clear(at(12));
        assert_eq!(outcome, ClipboardOffer::Sent);
        assert_eq!(sent(&out), [fail(2), fail(3), LONG_OFFER.to_vec()]);
        assert!(
            sent(&h.file_range(2, ClipboardBytes::from(vec![1]), at(13))).is_empty(),
            "a late answer, ignored"
        );
        assert_eq!(
            sent(&h.on_message(request(FILE_LIST_ID), at(14))),
            [DATA_FAIL.to_vec()]
        );
        assert_eq!(
            sent(&h.on_message(file_request(4, 0, FileRequest::Size), at(15))),
            [fail(4)]
        );
        assert_eq!(
            sent(&h.on_message(request(13), at(16))),
            [NUL_ALONE.to_vec()]
        );

        let mut h = imaging();
        h.offer_image(image_offer(&png(1, 1, &[]), 1, 1), at(0));
        assert_eq!(h.clear(at(1)).0, ClipboardOffer::Sent);
        for id in [PNG_MIME_ID, PNG_ID, CF_DIBV5, CF_DIB] {
            assert_eq!(
                sent(&h.on_message(request(id), at(2))),
                [DATA_FAIL.to_vec()],
                "format {id}"
            );
        }

        let mut h = both();
        h.offer(&text("mine"), at(0));
        assert_eq!(h.clear(at(1)).0, ClipboardOffer::Sent);
        assert_eq!(
            sent(&h.on_message(request(13), at(2))),
            [NUL_ALONE.to_vec()]
        );
    }

    /// A clear moves the remote clipboard on, as an offer does: the file
    /// list last delivered is dropped, a fetch of it failed and the next
    /// refused; the answer in flight is stale; and the text last delivered
    /// is offered again after it, but for the frontend's own write coming
    /// back within the echo window.
    #[test]
    fn a_clear_moves_the_remote_clipboard_on() {
        let mut h = ready_files(ClipboardDirection::Both);
        copy_files(&mut h, &spec_files(), at(10));
        h.fetch_file_range(0, 0, 44, at(20));
        let (outcome, out) = h.clear(at(21));
        assert_eq!(outcome, ClipboardOffer::Sent);
        assert_eq!(
            out.events,
            [ClipboardEvent::FileFailed {
                stream_id: 1,
                reason: FileFailed::Failed
            }]
        );
        assert_eq!(h.fetch_file_range(0, 0, 44, at(22)).0, FileFetch::NoList);

        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        h.clear(at(2));
        let out = h.on_message(response("older remote"), at(3));
        assert!(out.events.is_empty() && out.messages.is_empty());

        let mut h = both();
        copy(&mut h, "X-text", at(0));
        assert_eq!(h.clear(at(5_000)).0, ClipboardOffer::Sent);
        assert_eq!(h.offer(&text("X-text"), at(10_000)).0, ClipboardOffer::Sent);

        let mut h = both();
        copy(&mut h, "X-text", at(0));
        assert_eq!(h.clear(at(100)).0, ClipboardOffer::Sent);
        assert_eq!(
            h.offer(&text("X-text"), at(999)).0,
            ClipboardOffer::AlreadyThere
        );
    }

    /// A clear is refused where any offer is, with the same outcomes, and a
    /// refused one sends nothing and changes nothing: before Monitor Ready
    /// nothing is kept, and in a direction that does not send to the remote
    /// desktop the remote's file list stays. It is a text's offer, so a
    /// login without images or files clears all the same.
    #[test]
    fn a_clear_is_refused_where_an_offer_is() {
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        let (outcome, out) = h.clear(at(0));
        assert_eq!(outcome, ClipboardOffer::NotReady);
        assert!(out.messages.is_empty());
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), at(1));
        h.on_message(RDPECLIP_4_1_2.to_vec(), at(1));
        assert_eq!(
            sent(&h.on_message(request(13), at(2))),
            [DATA_FAIL.to_vec()],
            "nothing was kept"
        );

        for direction in [ClipboardDirection::ToLocal, ClipboardDirection::Paused] {
            let mut h = ready(direction, ClipboardControls::Strip);
            let (outcome, out) = h.clear(at(0));
            assert_eq!(outcome, ClipboardOffer::NotShared, "{direction}");
            assert!(out.messages.is_empty(), "{direction}");
        }
        let mut h = ready_files(ClipboardDirection::ToLocal);
        copy_files(&mut h, &spec_files(), at(10));
        assert_eq!(h.clear(at(11)).0, ClipboardOffer::NotShared);
        assert_eq!(
            h.fetch_file_range(0, 0, 44, at(12)).0,
            FileFetch::Sent { stream_id: 1 },
            "the remote's files stay"
        );

        let mut h = ready(ClipboardDirection::ToRemote, ClipboardControls::Strip);
        assert_eq!(h.clear(at(0)).0, ClipboardOffer::Sent);
    }

    // ── the echo rule ───────────────────────────────────────────────────

    #[test]
    fn the_text_just_delivered_is_already_there() {
        let mut h = both();
        copy(&mut h, "a\nb", at(0));
        for back in ["a\nb", "a\r\nb", "a\rb"] {
            let (outcome, out) = h.offer(&text(back), at(10_000));
            assert_eq!(outcome, ClipboardOffer::AlreadyThere, "{back:?}");
            assert!(out.messages.is_empty());
        }
        assert_eq!(h.offer(&text("a b"), at(10_000)).0, ClipboardOffer::Sent);
    }

    /// A text offered in pieces is held to the echo rule as one offered
    /// whole is: the delivered text is already there however it is cut and
    /// whatever its line ends, and a text of its length that is not it is
    /// sent.
    #[test]
    fn pieces_are_compared_with_what_was_delivered() {
        let mut h = both();
        copy(&mut h, "a\nb", at(0));
        for back in [["a", "\nb"], ["a\r", "\nb"], ["a\r", "b"]] {
            let mut pieces = ClipboardTextPieces::new(DEFAULT_CLIPBOARD_TEXT_BYTES, 0);
            for piece in back {
                pieces.push(piece);
            }
            let (outcome, out) = h.offer_pieces(pieces, at(10_000));
            assert_eq!(outcome, ClipboardOffer::AlreadyThere, "{back:?}");
            assert!(out.messages.is_empty());
        }
        let other = ClipboardTextPieces::whole("a b", DEFAULT_CLIPBOARD_TEXT_BYTES);
        assert_eq!(h.offer_pieces(other, at(10_000)).0, ClipboardOffer::Sent);
    }

    /// Pieces past the cap they were made with are too large by the whole
    /// text's size, and nothing is sent.
    #[test]
    fn pieces_past_their_own_cap_are_too_large() {
        let mut h = both();
        let mut pieces = ClipboardTextPieces::new(8, 0);
        pieces.push("abcd");
        pieces.push("efgh");
        let (outcome, out) = h.offer_pieces(pieces, at(0));
        assert_eq!(outcome, ClipboardOffer::TooLarge { bytes: 18 });
        assert!(out.messages.is_empty());
    }

    /// After a newer server list the remote clipboard no longer holds the
    /// text, and only the frontend's own write coming back, within 1 s of
    /// the delivery, is still taken for an echo.
    #[test]
    fn after_a_newer_list_only_the_echo_window_holds() {
        let mut h = both();
        copy(&mut h, "copied", at(0));
        h.on_message(list(&[2]), at(100));
        assert_eq!(
            h.offer(&text("copied"), at(999)).0,
            ClipboardOffer::AlreadyThere
        );
        assert_eq!(h.offer(&text("copied"), at(1_000)).0, ClipboardOffer::Sent);
    }

    /// An offer of ours replaces the remote clipboard, as a server list
    /// does, and grd sends no list for it. So the text delivered before it
    /// is no longer there: offered again, it is sent, or the remote would
    /// keep our older offer and the next paste in the session would paste
    /// that. Only the echo window still covers the delivery.
    #[test]
    fn an_offer_of_ours_moves_the_remote_clipboard_on() {
        let mut h = both();
        copy(&mut h, "X-text", at(0));
        assert_eq!(h.offer(&text("Y-text"), at(5_000)).0, ClipboardOffer::Sent);
        h.on_message(OK.to_vec(), at(5_001));
        h.on_message(request(13), at(5_002));
        assert_eq!(h.offer(&text("X-text"), at(10_000)).0, ClipboardOffer::Sent);

        // Within 1 s of the delivery it is still the frontend's own write
        // coming back, whatever went out in between.
        let mut h = both();
        copy(&mut h, "X-text", at(0));
        assert_eq!(h.offer(&text("Y-text"), at(100)).0, ClipboardOffer::Sent);
        assert_eq!(
            h.offer(&text("X-text"), at(999)).0,
            ClipboardOffer::AlreadyThere
        );
    }

    /// Without a clock the window cannot be measured, and a re-copy after a
    /// newer list is offered.
    #[test]
    fn without_a_clock_the_echo_window_does_not_apply() {
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            false,
            false,
        );
        h.on_message(GRD_CLIPRDR_CAPS.to_vec(), None);
        h.on_message(RDPECLIP_4_1_2.to_vec(), None);
        h.on_message(OK.to_vec(), None);
        copy(&mut h, "copied", None);
        assert_eq!(
            h.offer(&text("copied"), None).0,
            ClipboardOffer::AlreadyThere
        );
        h.on_message(list(&[2]), None);
        assert_eq!(h.offer(&text("copied"), None).0, ClipboardOffer::Sent);
    }

    // ── the control-character modes (decision 9) ────────────────────────

    /// The design's text: ESC `[201~`, CSI, DEL, TAB, LF and two bidi
    /// controls between printable parts.
    const CONTROLLED: &str = "a\u{1b}[201~b\u{9b}c\u{7f}\td\ne\u{202e}f\u{2067}g";

    #[test]
    fn each_mode_delivers_what_it_keeps() {
        for (controls, expected) in [
            (ClipboardControls::Strip, "a[201~bc\td\ne\u{202e}f\u{2067}g"),
            (ClipboardControls::StripBidi, "a[201~bc\td\nefg"),
            (ClipboardControls::Keep, CONTROLLED),
        ] {
            let mut h = ready(ClipboardDirection::Both, controls);
            let out = copy(&mut h, CONTROLLED, at(0));
            assert_eq!(remote_text(&out).as_deref(), Some(expected), "{controls}");
        }
    }

    #[test]
    fn a_text_of_controls_alone_is_no_text_unless_kept() {
        let c0_and_c1 = "\u{1b}\u{3}\u{9b}\u{7f}";
        let bidi = "\u{202e}\u{2067}";
        for (controls, controls_kept, bidi_kept) in [
            (ClipboardControls::Strip, false, true),
            (ClipboardControls::StripBidi, false, false),
            (ClipboardControls::Keep, true, true),
        ] {
            let mut h = ready(ClipboardDirection::Both, controls);
            let out = copy(&mut h, c0_and_c1, at(0));
            assert_eq!(remote_text(&out).is_some(), controls_kept, "{controls}");
            assert_eq!(not_copied(&out).is_empty(), controls_kept, "{controls}");
            let out = copy(&mut h, bidi, at(10));
            assert_eq!(remote_text(&out).is_some(), bidi_kept, "{controls}");
        }
    }

    /// The mode in force when the answer arrives applies, a request already
    /// in flight included, and nothing is sent for the change.
    #[test]
    fn a_mode_change_applies_to_the_next_text_delivered() {
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        h.set_controls(ClipboardControls::Keep);
        let out = h.on_message(response(CONTROLLED), at(2));
        assert_eq!(remote_text(&out).as_deref(), Some(CONTROLLED));
        h.set_controls(ClipboardControls::Strip);
        let out = copy(&mut h, CONTROLLED, at(3));
        assert_eq!(
            remote_text(&out).as_deref(),
            Some("a[201~bc\td\ne\u{202e}f\u{2067}g")
        );
    }

    /// The digest is of the text delivered, after the clean-up, which is what
    /// the frontend wrote and gets back.
    #[test]
    fn the_echo_rule_compares_with_the_cleaned_text() {
        let mut h = ready(ClipboardDirection::Both, ClipboardControls::StripBidi);
        copy(&mut h, CONTROLLED, at(0));
        assert_eq!(
            h.offer(&text("a[201~bc\td\nefg"), at(10)).0,
            ClipboardOffer::AlreadyThere
        );
        assert_eq!(h.offer(&text(CONTROLLED), at(10)).0, ClipboardOffer::Sent);
    }

    /// Only the remote's text is cleaned; an offer goes as it is.
    #[test]
    fn an_offer_is_never_cleaned() {
        let mut h = both();
        h.offer(&text(CONTROLLED), at(0));
        h.on_message(OK.to_vec(), at(1));
        let out = h.on_message(RDPECLIP_4_4_1.to_vec(), at(2));
        assert_eq!(sent(&out), [response(CONTROLLED)]);
    }

    #[test]
    fn the_clean_up_is_counted_never_shown() {
        crate::test_log::install();
        let mut h = both();
        copy(&mut h, CONTROLLED, at(0));
        let records = crate::test_log::records();
        assert!(
            records.iter().any(|(l, m)| *l == Level::Debug
                && m == "[cliprdr] remote text of 42 bytes, 3 characters removed (strip)"),
            "{records:?}"
        );
    }

    // ── images (docs/design/2026-10-17-clipboard-images.md) ────────────

    /// grd's id for `image/png`, `GRD_CF_PNG`.
    const GRD_PNG: u32 = 0xD011;

    /// A handler with images, through grd's init.
    fn imaging() -> CliprdrHandler {
        ready_with(ClipboardDirection::Both, ClipboardControls::Strip, true)
    }

    /// A long-name Format List of these entries, named or not.
    fn named_list(entries: &[(u32, &str)]) -> Vec<u8> {
        let formats = entries
            .iter()
            .map(|&(id, name)| Format {
                id,
                name: name.to_string(),
            })
            .collect();
        Pdu::FormatList(formats).build(true)
    }

    fn data(bytes: &[u8]) -> Vec<u8> {
        Pdu::FormatDataResponse(Some(ClipboardBytes::from(bytes.to_vec()))).build(true)
    }

    /// The start of a PNG declaring `w × h` (PNG 5.2, 11.2.1), then `tail`,
    /// which no reader here looks at.
    fn png(w: u32, h: u32, tail: &[u8]) -> Vec<u8> {
        let mut p = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        p.extend_from_slice(&13u32.to_be_bytes());
        p.extend_from_slice(b"IHDR");
        p.extend_from_slice(&w.to_be_bytes());
        p.extend_from_slice(&h.to_be_bytes());
        p.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        p.extend_from_slice(tail);
        p
    }

    fn remote_image(out: &Output) -> Option<ClipboardImage> {
        out.events.iter().find_map(|e| match e {
            ClipboardEvent::RemoteImage(i) => Some(i.clone()),
            _ => None,
        })
    }

    fn image_offer(png: &[u8], w: u32, h: u32) -> ClipboardImageOffer {
        let rgba = (0..w * h * 4).map(|i| i as u8).collect();
        ClipboardImageOffer::new(png.to_vec(), w, h, rgba).unwrap()
    }

    /// What one request sent, or none.
    fn requested(out: &Output) -> Vec<u32> {
        out.messages
            .iter()
            .filter_map(|m| match Pdu::parse(m.as_slice().to_vec(), true) {
                Ok(Pdu::FormatDataRequest { format_id }) => Some(format_id),
                _ => None,
            })
            .collect()
    }

    /// D2's order: a PNG by either name, at the id the server listed it
    /// under, before CF_DIBV5, before CF_DIB, before JPEG, before GIF
    /// (docs/design/2026-10-25-clipboard-image-formats.md, 2), before text,
    /// a TIFF being no image this client reads; and D3: an image list
    /// fetches the image and nothing else.
    #[test]
    fn an_image_wins_a_list_in_the_designs_order() {
        let cases: [(&[(u32, &str)], u32); 11] = [
            (
                &[(13, ""), (8, ""), (17, ""), (GRD_PNG, "image/png")],
                GRD_PNG,
            ),
            (&[(1, ""), (0xC0FE, "PNG"), (8, "")], 0xC0FE),
            (&[(13, ""), (8, ""), (17, "")], 17),
            (&[(13, ""), (8, "")], 8),
            (&[(8, "")], 8),
            (&[(1, ""), (13, ""), (0xC0FF, "image/jpeg")], 0xC0FF),
            (&[(0xD013, "image/gif"), (8, ""), (0xD012, "image/jpeg")], 8),
            (
                &[(13, ""), (0xD013, "image/gif"), (0xD012, "image/jpeg")],
                0xD012,
            ),
            (&[(13, ""), (0xC0FE, "GIF")], 0xC0FE),
            (&[(0xC0FD, "JFIF"), (0xC0FE, "gif")], 0xC0FD),
            (&[(1, ""), (13, ""), (0xC0FF, "image/tiff")], 13),
        ];
        for (entries, wanted) in cases {
            let mut h = imaging();
            h.on_input(at(1));
            let out = h.on_message(named_list(entries), at(2));
            assert_eq!(requested(&out), [wanted], "{entries:?}");
            assert_eq!(sent(&out)[0], OK.to_vec());
        }
    }

    /// Without images the list is read as the text design reads it: 13 or
    /// nothing, whatever images it lists.
    #[test]
    fn without_images_a_list_is_text_or_nothing() {
        let mut h = both();
        h.on_input(at(1));
        let out = h.on_message(
            named_list(&[(GRD_PNG, "image/png"), (8, ""), (13, "")]),
            at(2),
        );
        assert_eq!(sent(&out), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
        h.on_message(response("x"), at(3));
        h.on_input(at(4));
        let out = h.on_message(named_list(&[(GRD_PNG, "image/png"), (17, "")]), at(5));
        assert_eq!(sent(&out), [OK.to_vec()]);
        assert_eq!(not_copied(&out), [NotCopied::NoText]);
        let (outcome, out) = h.offer_image(image_offer(&png(1, 1, &[]), 1, 1), at(6));
        assert_eq!(outcome, ClipboardOffer::NotShared);
        assert!(out.messages.is_empty());
    }

    /// A list with no format either kind reads is NoText, as for text: CF_TEXT,
    /// a TIFF (CF_TIFF, 6, which no browser decodes) and a WebP by name.
    #[test]
    fn a_list_with_no_format_this_client_reads_is_no_text() {
        let mut h = imaging();
        h.on_input(at(1));
        let out = h.on_message(
            named_list(&[(1, ""), (0xD015, "image/webp"), (6, "")]),
            at(2),
        );
        assert_eq!(sent(&out), [OK.to_vec()]);
        assert_eq!(not_copied(&out), [NotCopied::NoText]);
    }

    /// grd's screenshot: `0xD011 "image/png"`, requested by that id, the PNG
    /// handed on as it came with the size its IHDR declares.
    #[test]
    fn a_png_is_fetched_by_the_servers_id_and_passed_through() {
        crate::test_log::install();
        let mut h = imaging();
        h.on_input(at(1));
        let out = h.on_message(named_list(&[(GRD_PNG, "image/png")]), at(2));
        assert_eq!(
            sent(&out),
            [
                OK.to_vec(),
                [4, 0, 0, 0, 4, 0, 0, 0, 0x11, 0xd0, 0, 0].to_vec()
            ]
        );
        let bytes = png(48, 32, b"rest of the PNG");
        let out = h.on_message(data(&bytes), at(3));
        assert_eq!(
            remote_image(&out),
            Some(ClipboardImage::Png {
                width: 48,
                height: 32,
                png: ClipboardBytes::from(bytes.clone()),
            })
        );
        let records = crate::test_log::records();
        let line = format!(
            "[cliprdr] image/png 48x32 of {} bytes delivered",
            bytes.len()
        );
        assert!(records.contains(&(Level::Debug, line)), "{records:?}");
    }

    /// grd's `0xD012 "image/jpeg"` and `0xD013 "image/gif"`, requested by
    /// those ids and handed on as they came with the size their headers
    /// declare (docs/design/2026-10-25-clipboard-image-formats.md, 2).
    #[test]
    fn a_jpeg_and_a_gif_are_fetched_by_their_ids_and_passed_through() {
        crate::test_log::install();
        let jpeg = jpeg(640, 480);
        let gif = gif(320, 200);
        for (id, name, bytes, image) in [
            (
                0xD012u32,
                "image/jpeg",
                jpeg.clone(),
                ClipboardImage::Jpeg {
                    width: 640,
                    height: 480,
                    jpeg: ClipboardBytes::from(jpeg),
                },
            ),
            (
                0xD013,
                "image/gif",
                gif.clone(),
                ClipboardImage::Gif {
                    width: 320,
                    height: 200,
                    gif: ClipboardBytes::from(gif),
                },
            ),
        ] {
            let mut h = imaging();
            h.on_input(at(1));
            let out = h.on_message(named_list(&[(13, ""), (id, name)]), at(2));
            assert_eq!(requested(&out), [id]);
            let out = h.on_message(data(&bytes), at(3));
            assert_eq!(remote_image(&out), Some(image));
            let line = format!(
                "[cliprdr] {name} {}x{} of {} bytes delivered",
                if id == 0xD012 { 640 } else { 320 },
                if id == 0xD012 { 480 } else { 200 },
                bytes.len()
            );
            assert!(crate::test_log::records().contains(&(Level::Debug, line)));
        }
    }

    #[test]
    fn a_dib_is_fetched_and_delivered_as_pixels() {
        for (listed, id) in [(17u32, 17u8), (8, 8)] {
            let mut h = imaging();
            h.on_input(at(1));
            let out = h.on_message(list(&[listed]), at(2));
            assert_eq!(sent(&out)[1], [4, 0, 0, 0, 4, 0, 0, 0, id, 0, 0, 0]);
            let pixels = [1, 2, 3, 4, 5, 6, 7, 8];
            let out = h.on_message(data(&build_dib(2, 1, &pixels)), at(3));
            assert_eq!(
                remote_image(&out),
                Some(ClipboardImage::Rgba {
                    width: 2,
                    height: 1,
                    pixels: ClipboardBytes::from(vec![1, 2, 3, 0xFF, 5, 6, 7, 0xFF]),
                })
            );
        }
    }

    /// SC-28: xrdp lists CF_DIBV5 and CF_DIB for a picture copied in its
    /// session and fails a request for CF_DIBV5. A client may make another
    /// request after a failed one (MS-RDPECLIP 2.2.5.2), so core asks for the
    /// list's next image format before it says the copy was not brought
    /// here; with every image format failed it is not, and the list's text,
    /// often the picture's markup, is not asked for in its place (D3).
    #[test]
    fn a_failed_image_request_asks_for_the_lists_next_image_format() {
        let mut h = imaging();
        h.on_input(at(1));
        let out = h.on_message(list(&[17, 8]), at(2));
        assert_eq!(
            sent(&out)[1],
            [4, 0, 0, 0, 4, 0, 0, 0, 17, 0, 0, 0],
            "CF_DIBV5 first"
        );
        let out = h.on_message(DATA_FAIL.to_vec(), at(3));
        assert!(not_copied(&out).is_empty(), "nothing said of it yet");
        assert_eq!(
            sent(&out),
            [[4, 0, 0, 0, 4, 0, 0, 0, 8, 0, 0, 0]],
            "then CF_DIB"
        );
        let out = h.on_message(data(&build_dib(2, 1, &[1, 2, 3, 4, 5, 6, 7, 8])), at(4));
        assert!(remote_image(&out).is_some());

        let mut h = imaging();
        h.on_input(at(1));
        h.on_message(list(&[17, 8, 13]), at(2));
        h.on_message(DATA_FAIL.to_vec(), at(3));
        let out = h.on_message(DATA_FAIL.to_vec(), at(4));
        assert_eq!(not_copied(&out), [NotCopied::Failed]);
        assert!(sent(&out).is_empty(), "no text in the image's place");
    }

    /// What an image answer that cannot be delivered comes to: bytes listed
    /// as PNG that are not one, a DIB of another depth, an empty answer, an
    /// answer past the cap, and a PNG that declares pixels past it.
    #[test]
    fn an_image_answer_that_cannot_be_delivered_says_why() {
        let fetch = |entries: &[(u32, &str)], answer: Vec<u8>| {
            let mut h = imaging();
            h.on_input(at(1));
            h.on_message(named_list(entries), at(2));
            not_copied(&h.on_message(answer, at(3)))
        };
        let png_list: &[(u32, &str)] = &[(GRD_PNG, "image/png")];
        assert_eq!(fetch(png_list, data(b"GIF89a")), [NotCopied::Unsupported]);
        assert_eq!(fetch(png_list, data(&[])), [NotCopied::Failed]);
        assert_eq!(
            fetch(png_list, data(&png(20_000, 20_000, &[]))),
            [NotCopied::TooLarge {
                bytes: 1_600_000_000
            }]
        );
        assert_eq!(
            fetch(png_list, data(&vec![0; MAX_CLIPBOARD_IMAGE_BYTES + 1])),
            [NotCopied::TooLarge {
                bytes: MAX_CLIPBOARD_IMAGE_BYTES + 1
            }]
        );
        let mut dib16 = build_dib(1, 1, &[0; 4]);
        dib16[14] = 16;
        assert_eq!(fetch(&[(8, "")], data(&dib16)), [NotCopied::Unsupported]);
        assert_eq!(fetch(&[(8, "")], DATA_FAIL.to_vec()), [NotCopied::Failed]);
        // A JPEG or GIF answer whose header is not its format's, or whose
        // picture is past the cap (docs/design/2026-10-25-clipboard-image-formats.md, 2).
        let jpeg_list: &[(u32, &str)] = &[(0xD012, "image/jpeg")];
        let gif_list: &[(u32, &str)] = &[(0xD013, "image/gif")];
        assert_eq!(
            fetch(jpeg_list, data(&png(1, 1, &[]))),
            [NotCopied::Unsupported]
        );
        assert_eq!(fetch(gif_list, data(&jpeg(1, 1))), [NotCopied::Unsupported]);
        assert_eq!(
            fetch(gif_list, data(&gif(65535, 65535))),
            [NotCopied::TooLarge {
                bytes: 65535 * 65535 * 4
            }]
        );
        // A 1x1 screen with a 4096x4096 first frame is the frame's size, so
        // its pixels are held to the cap (R3-01); reading the screen alone
        // let it past as 1x1.
        assert_eq!(
            fetch(
                gif_list,
                data(&gif_screen_frame((1, 1), (0, 0, 4096, 4096)))
            ),
            [NotCopied::TooLarge {
                bytes: 4096 * 4096 * 4
            }]
        );
        assert_eq!(
            fetch(jpeg_list, data(&jpeg(4096, 4096))),
            [NotCopied::TooLarge {
                bytes: 4096 * 4096 * 4
            }]
        );
        assert_eq!(
            fetch(jpeg_list, data(&jpeg(2048, 4096))).len(),
            0,
            "at the cap: delivered"
        );
    }

    /// The start of a JFIF file whose frame header says `w × h`: SOI, APP0,
    /// the frame header, written out here rather than by the reader.
    fn jpeg(w: u16, h: u16) -> Vec<u8> {
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        j.extend_from_slice(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        j.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 8]);
        j.extend_from_slice(&h.to_be_bytes());
        j.extend_from_slice(&w.to_be_bytes());
        j.extend_from_slice(&[1, 1, 0x11, 0, 0xFF, 0xD9]);
        j
    }

    /// A GIF89a of a `w × h` logical screen, no global colour table, and a
    /// first image descriptor of `w × h` at the origin: the picture is
    /// `w × h`.
    fn gif(w: u16, h: u16) -> Vec<u8> {
        gif_screen_frame((w, h), (0, 0, w, h))
    }

    /// A GIF89a of a `screen` logical screen, no global colour table, and a
    /// first image descriptor `frame` (left, top, width, height), so the
    /// browser decodes the union of the two.
    fn gif_screen_frame(screen: (u16, u16), frame: (u16, u16, u16, u16)) -> Vec<u8> {
        let mut g = b"GIF89a".to_vec();
        g.extend_from_slice(&screen.0.to_le_bytes());
        g.extend_from_slice(&screen.1.to_le_bytes());
        g.extend_from_slice(&[0x00, 0x00, 0x00]); // no GCT, background, aspect
        g.push(0x2C);
        g.extend_from_slice(&frame.0.to_le_bytes());
        g.extend_from_slice(&frame.1.to_le_bytes());
        g.extend_from_slice(&frame.2.to_le_bytes());
        g.extend_from_slice(&frame.3.to_le_bytes());
        g.push(0x00);
        g
    }

    /// D4: the cap is the image message cap while an image request is in
    /// flight or an image's answer is owed, and the text's otherwise; a chain
    /// dropped over it is the image's, said as an image.
    #[test]
    fn the_expected_cap_follows_the_request_and_every_owed_answer() {
        crate::test_log::install();
        let mut h = imaging();
        assert_eq!(h.expected_cap(), MAX_CLIPRDR_MESSAGE_LEN);
        h.on_input(at(0));
        h.on_message(named_list(&[(GRD_PNG, "image/png")]), at(1));
        assert_eq!(h.expected_cap(), MAX_CLIPRDR_IMAGE_MESSAGE_LEN);
        // Abandoned: still owed, so the cap stays while a text is fetched.
        h.tick(at(5_002));
        h.on_input(at(5_003));
        h.on_message(list(&[13]), at(5_004));
        assert_eq!(h.expected_cap(), MAX_CLIPRDR_IMAGE_MESSAGE_LEN);
        // The owed image answer comes, and is not delivered.
        let out = h.on_message(data(&png(1, 1, &[])), at(5_005));
        assert!(out.events.is_empty());
        assert_eq!(
            h.expected_cap(),
            cliprdr_text_message_len(DEFAULT_CLIPBOARD_TEXT_BYTES),
            "the text's request is in flight"
        );
        assert_eq!(
            remote_text(&h.on_message(response("t"), at(5_006))).as_deref(),
            Some("t")
        );

        let mut h = imaging();
        h.on_input(at(0));
        h.on_message(list(&[8]), at(1));
        let out = h.on_dropped_as(MAX_CLIPRDR_IMAGE_MESSAGE_LEN + 1, at(2));
        assert_eq!(
            not_copied(&out),
            [NotCopied::TooLarge {
                bytes: MAX_CLIPRDR_IMAGE_MESSAGE_LEN + 1 - 8
            }]
        );
        assert_eq!(h.expected_cap(), MAX_CLIPRDR_MESSAGE_LEN);
        let warning = format!(
            "[cliprdr] remote clipboard image of {} bytes is past the 33554432-byte cap, not \
             copied",
            MAX_CLIPRDR_IMAGE_MESSAGE_LEN + 1 - 8
        );
        assert!(crate::test_log::records().contains(&(Level::Warn, warning)));
    }

    /// An abandoned text request is owed its answer, which is settled before
    /// the image request's: 2.2.5.2 has no request id.
    #[test]
    fn an_owed_text_answer_is_settled_before_an_image_requests() {
        let mut h = imaging();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        h.tick(at(5_002));
        h.on_input(at(5_003));
        let out = h.on_message(list(&[13, 8]), at(5_004));
        assert_eq!(requested(&out), [8]);
        assert!(h.on_message(response("old"), at(5_005)).events.is_empty());
        let out = h.on_message(data(&build_dib(1, 1, &[9, 9, 9, 9])), at(5_006));
        assert!(matches!(
            remote_image(&out),
            Some(ClipboardImage::Rgba { width: 1, .. })
        ));
    }

    /// The offer: three entries, the PNG for either of our two named ids,
    /// the DIB built for 8, and FAIL for anything else; a text offer answers
    /// no image id.
    #[test]
    fn an_image_offer_answers_each_of_its_four_formats() {
        let mut h = imaging();
        let bytes = png(2, 2, b"x");
        let offer = image_offer(&bytes, 2, 2);
        let rgba = offer.rgba.as_slice().to_vec();
        let (outcome, out) = h.offer_image(offer, at(1));
        assert_eq!(outcome, ClipboardOffer::Sent);
        assert_eq!(
            sent(&out),
            [Pdu::FormatList(image_offer_formats(None)).build(true)]
        );
        for id in [PNG_MIME_ID, PNG_ID] {
            assert_eq!(sent(&h.on_message(request(id), at(2))), [data(&bytes)]);
        }
        assert_eq!(
            sent(&h.on_message(request(8), at(3))),
            [data(&build_dib(2, 2, &rgba))]
        );
        assert_eq!(
            sent(&h.on_message(request(17), at(3))),
            [data(&build_dibv5(2, 2, &rgba))],
            "CF_DIBV5 with the alpha (docs/design/2026-10-25-clipboard-image-formats.md, 1)"
        );
        for id in [13, 1, 0xD012] {
            assert_eq!(
                sent(&h.on_message(request(id), at(4))),
                [DATA_FAIL.to_vec()]
            );
        }
        h.offer(&text("words"), at(5));
        for id in [PNG_MIME_ID, PNG_ID, 17, 8] {
            assert_eq!(
                sent(&h.on_message(request(id), at(6))),
                [DATA_FAIL.to_vec()]
            );
        }
    }

    /// An image pasted as a JPEG or GIF is offered as itself first: its own
    /// bytes answer its two names, the PNG the PNG's, the bitmaps built, and
    /// the other format's names FAIL
    /// (docs/design/2026-10-25-clipboard-image-formats.md, 3).
    #[test]
    fn an_offer_of_a_pasted_jpeg_or_gif_answers_its_original_for_its_names() {
        for (format, own, others) in [
            (
                EncodedFormat::Jpeg,
                [0xD012u32, 0xD021],
                [0xD013u32, 0xD022],
            ),
            (EncodedFormat::Gif, [0xD013, 0xD022], [0xD012, 0xD021]),
        ] {
            let mut h = imaging();
            let bytes = png(2, 2, b"x");
            let original = b"the file as it was pasted".to_vec();
            let offer = image_offer(&bytes, 2, 2).with_original(format, original.clone());
            let rgba = offer.rgba.as_slice().to_vec();
            let (outcome, out) = h.offer_image(offer, at(1));
            assert_eq!(outcome, ClipboardOffer::Sent);
            assert_eq!(
                sent(&out),
                [Pdu::FormatList(image_offer_formats(Some(format))).build(true)]
            );
            for id in own {
                assert_eq!(
                    sent(&h.on_message(request(id), at(2))),
                    [data(&original)],
                    "{format:?} {id:#x}"
                );
            }
            for id in [PNG_MIME_ID, PNG_ID] {
                assert_eq!(sent(&h.on_message(request(id), at(2))), [data(&bytes)]);
            }
            assert_eq!(
                sent(&h.on_message(request(17), at(3))),
                [data(&build_dibv5(2, 2, &rgba))]
            );
            for id in others {
                assert_eq!(
                    sent(&h.on_message(request(id), at(4))),
                    [DATA_FAIL.to_vec()],
                    "{format:?} {id:#x}"
                );
            }
        }
        // An original of no bytes is no original: the four formats as before.
        let offer =
            image_offer(&png(1, 1, &[]), 1, 1).with_original(EncodedFormat::Jpeg, Vec::new());
        assert_eq!(offer.original_format(), None);
        assert_eq!(offer.bytes(), 4 + 124);
    }

    #[test]
    fn an_image_offer_is_refused_as_a_text_offer_is() {
        let offer = || image_offer(&png(1, 1, &[]), 1, 1);
        let mut h = CliprdrHandler::new(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            true,
            false,
        );
        assert_eq!(h.offer_image(offer(), at(0)).0, ClipboardOffer::NotReady);
        let mut h = ready_with(ClipboardDirection::ToLocal, ClipboardControls::Strip, true);
        assert_eq!(h.offer_image(offer(), at(0)).0, ClipboardOffer::NotShared);
        let mut h = imaging();
        let empty = ClipboardImageOffer::new(Vec::new(), 1, 1, vec![0; 4]).unwrap();
        assert_eq!(h.offer_image(empty, at(0)).0, ClipboardOffer::Empty);
        // 2048 x 4096 x 4 is the cap; the DIB's 40-byte header passes it.
        let big = ClipboardImageOffer::new(vec![1], 2048, 4096, vec![0; 1 << 25]).unwrap();
        let (outcome, out) = h.offer_image(big, at(0));
        assert_eq!(
            outcome,
            ClipboardOffer::TooLarge {
                bytes: MAX_CLIPBOARD_IMAGE_BYTES + 124
            }
        );
        assert!(out.messages.is_empty());
    }

    /// The echo rule for images: by the PNG's bytes for a delivered PNG, by
    /// the pixels for a delivered DIB, in one slot with text.
    #[test]
    fn the_echo_rule_holds_for_images_in_the_one_slot() {
        let bytes = png(1, 1, b"pixels");
        let mut h = imaging();
        h.on_input(at(0));
        h.on_message(named_list(&[(GRD_PNG, "image/png")]), at(0));
        h.on_message(data(&bytes), at(1));
        let echo = ClipboardImageOffer::new(bytes.clone(), 1, 1, vec![7; 4]).unwrap();
        assert_eq!(h.offer_image(echo, at(500)).0, ClipboardOffer::AlreadyThere);
        let other = ClipboardImageOffer::new(png(1, 1, b"other"), 1, 1, vec![7; 4]).unwrap();
        assert_eq!(h.offer_image(other, at(600)).0, ClipboardOffer::Sent);

        let mut h = imaging();
        h.on_input(at(0));
        h.on_message(list(&[8]), at(0));
        h.on_message(data(&build_dib(1, 1, &[1, 2, 3, 0])), at(1));
        let same = ClipboardImageOffer::new(png(1, 1, &[]), 1, 1, vec![1, 2, 3, 0xFF]).unwrap();
        assert_eq!(h.offer_image(same, at(500)).0, ClipboardOffer::AlreadyThere);

        // A text delivered after the image takes the slot.
        let mut h = imaging();
        h.on_input(at(0));
        h.on_message(named_list(&[(GRD_PNG, "image/png")]), at(0));
        h.on_message(data(&bytes), at(1));
        copy(&mut h, "words", at(2));
        let echo = ClipboardImageOffer::new(bytes, 1, 1, vec![7; 4]).unwrap();
        assert_eq!(h.offer_image(echo, at(3)).0, ClipboardOffer::Sent);
        // The slot holds the text, within its echo window.
        assert_eq!(
            h.offer(&text("words"), at(4)).0,
            ClipboardOffer::AlreadyThere
        );
    }

    /// The direction applies to images as to text; the control-character
    /// mode never touches one.
    #[test]
    fn the_direction_applies_to_images_and_the_controls_do_not() {
        let mut h = ready_with(ClipboardDirection::ToRemote, ClipboardControls::Strip, true);
        h.on_input(at(1));
        assert_eq!(
            sent(&h.on_message(named_list(&[(GRD_PNG, "image/png")]), at(2))),
            [OK.to_vec()]
        );
        let bytes = png(1, 1, &[0x1B, b'[', b'2', b'0', b'1', b'~', 0x00, 0x7F]);
        for controls in [
            ClipboardControls::Strip,
            ClipboardControls::StripBidi,
            ClipboardControls::Keep,
        ] {
            let mut h = ready_with(ClipboardDirection::Both, controls, true);
            h.on_input(at(1));
            h.on_message(named_list(&[(GRD_PNG, "image/png")]), at(2));
            let out = h.on_message(data(&bytes), at(3));
            assert_eq!(
                remote_image(&out).map(|i| i.bytes().as_slice().to_vec()),
                Some(bytes.clone()),
                "under {controls}"
            );
        }
    }

    /// No log record carries a byte of an image, either way, in any form a
    /// dump or `{:?}` prints it.
    #[test]
    fn no_log_record_carries_an_image_either_way() {
        crate::test_log::install();
        let marker = "MARKERimage";
        let bytes = png(1, 1, marker.as_bytes());
        let mut h = imaging();
        h.on_input(at(0));
        h.on_message(named_list(&[(GRD_PNG, "image/png")]), at(0));
        h.on_message(data(&bytes), at(1));
        let rgba: Vec<u8> = marker.as_bytes()[..4].to_vec();
        let offer = ClipboardImageOffer::new(png(1, 1, marker.as_bytes()), 1, 1, rgba).unwrap();
        h.offer_image(offer, at(2_000));
        h.on_message(request(PNG_MIME_ID), at(2_001));
        h.on_message(request(8), at(2_002));
        let records = crate::test_log::records();
        assert!(!records.is_empty(), "the capture is live");
        for form in marker_forms(marker) {
            for (_, line) in &records {
                assert!(!line.contains(&form), "{line:?} holds {form:?}");
            }
        }
    }

    // ── the directions ──────────────────────────────────────────────────

    #[test]
    fn to_local_shares_nothing_of_this_computer() {
        let mut h = ready(ClipboardDirection::ToLocal, ClipboardControls::Strip);
        let (outcome, out) = h.offer(&text("mine"), at(0));
        assert_eq!(outcome, ClipboardOffer::NotShared);
        assert!(out.messages.is_empty());
        assert_eq!(
            sent(&h.on_message(request(13), at(1))),
            [DATA_FAIL.to_vec()]
        );
        assert_eq!(
            remote_text(&copy(&mut h, "theirs", at(2))).as_deref(),
            Some("theirs")
        );
    }

    #[test]
    fn to_remote_answers_lists_and_fetches_none() {
        let mut h = ready(ClipboardDirection::ToRemote, ClipboardControls::Strip);
        h.on_input(at(0));
        let out = h.on_message(list(&[1, 13]), at(1));
        assert_eq!(sent(&out), [OK.to_vec()]);
        assert_eq!(
            out.events,
            [copied(&["text", "other"])],
            "reported, not fetched"
        );
        assert_eq!(h.offer(&text("mine"), at(2)).0, ClipboardOffer::Sent);
    }

    #[test]
    fn turning_to_local_only_forgets_the_offer() {
        let mut h = both();
        h.offer(&text("mine"), at(0));
        h.on_message(OK.to_vec(), at(1));
        h.set_direction(ClipboardDirection::ToLocal);
        assert_eq!(
            sent(&h.on_message(request(13), at(2))),
            [DATA_FAIL.to_vec()]
        );
    }

    /// Turned away from "to this computer", the answer in flight is dropped
    /// when it comes, even once text may come here again: it is the remote
    /// clipboard as it stood before the turn.
    #[test]
    fn turning_to_remote_only_drops_the_answer_in_flight() {
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        h.set_direction(ClipboardDirection::ToRemote);
        let out = h.on_message(response("theirs"), at(2));
        assert!(out.events.is_empty() && out.messages.is_empty());

        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        h.set_direction(ClipboardDirection::ToRemote);
        h.set_direction(ClipboardDirection::Both);
        let out = h.on_message(response("theirs"), at(2));
        assert!(out.events.is_empty() && out.messages.is_empty());
    }

    /// A list that came while text could not come here is answered and
    /// never fetched, even when it can again: fetching it would write the
    /// remote's older clipboard over the local one, as a fetch at connect
    /// would.
    #[test]
    fn a_list_that_came_while_to_remote_only_is_not_fetched_after() {
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        h.set_direction(ClipboardDirection::ToRemote);
        h.on_input(at(2));
        assert_eq!(sent(&h.on_message(list(&[13]), at(3))), [OK.to_vec()]);
        h.set_direction(ClipboardDirection::Both);
        let out = h.on_message(response("theirs"), at(4));
        assert!(out.events.is_empty() && out.messages.is_empty());
        assert!(h.tick(at(5)).messages.is_empty());
    }

    // ── paused (docs/design/2026-10-22-clipboard-paused.md) ─────────────
    // Neither way: the channel stays open, every server list is still
    // answered OK, nothing is fetched and every offer is refused as
    // NotShared (audit 2026-10-22, TST-008).

    #[test]
    fn paused_answers_lists_fetches_none_and_refuses_every_offer() {
        let mut h = ready_files(ClipboardDirection::Paused);
        h.on_input(at(0));
        let out = h.on_message(list(&[1, 13]), at(1));
        assert_eq!(sent(&out), [OK.to_vec()]);
        assert_eq!(
            out.events,
            [copied(&["text", "other"])],
            "reported, nothing fetched"
        );
        assert!(h.tick(at(2)).messages.is_empty(), "nor later");
        assert_eq!(h.offer(&text("mine"), at(3)).0, ClipboardOffer::NotShared);
        assert_eq!(
            h.offer_files(offer_of(spec_files()), at(4)).0,
            ClipboardOffer::NotShared
        );
        let mut h = ready_with(ClipboardDirection::Paused, ClipboardControls::Strip, true);
        assert_eq!(
            h.offer_image(image_offer(&png(1, 1, &[]), 1, 1), at(5)).0,
            ClipboardOffer::NotShared
        );
    }

    /// Pausing turns both ways off at once: the offer the remote may still
    /// ask for is forgotten, and a remote copy of files is dropped, its
    /// fetch failed with the next output.
    #[test]
    fn pausing_forgets_the_offer_and_the_remote_files() {
        let mut h = both();
        h.offer(&text("mine"), at(0));
        h.on_message(OK.to_vec(), at(1));
        h.set_direction(ClipboardDirection::Paused);
        assert_eq!(
            sent(&h.on_message(request(13), at(2))),
            [DATA_FAIL.to_vec()]
        );

        let mut h = ready_files(ClipboardDirection::Both);
        copy_files(&mut h, &spec_files(), at(10));
        h.fetch_file_range(0, 0, 44, at(20));
        h.set_direction(ClipboardDirection::Paused);
        let out = h.tick(at(21));
        assert_eq!(
            out.events,
            [ClipboardEvent::FileFailed {
                stream_id: 1,
                reason: FileFailed::Failed
            }]
        );
        assert_eq!(h.fetch_file_range(0, 0, 44, at(22)).0, FileFetch::NoList);
    }

    /// Resumed, the session shares as before, but a list that came while
    /// paused is not fetched after, nor the answer in flight at the pause
    /// delivered: either would write the remote's older clipboard over this
    /// computer's.
    #[test]
    fn resumed_from_a_pause_nothing_from_before_is_delivered() {
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        h.set_direction(ClipboardDirection::Paused);
        let out = h.on_message(response("theirs"), at(2));
        assert!(out.events.is_empty() && out.messages.is_empty());
        h.on_input(at(3));
        assert_eq!(sent(&h.on_message(list(&[13]), at(4))), [OK.to_vec()]);
        h.set_direction(ClipboardDirection::Both);
        assert!(
            h.tick(at(5)).messages.is_empty(),
            "the paused list not fetched"
        );
        assert_eq!(h.offer(&text("mine"), at(6)).0, ClipboardOffer::Sent);
    }

    // ── what is ignored, and what is never logged ───────────────────────

    #[test]
    fn a_type_this_client_does_not_act_on_is_ignored() {
        let mut h = both();
        for msg_type in [0x0006u16, 0x0008, 0x000A, 0x000B, 0x4242] {
            let out = h.on_message(Pdu::Other { msg_type }.build(true), at(0));
            assert!(out.messages.is_empty() && out.events.is_empty());
        }
    }

    /// A Format Data Request the parser refuses (dataLen 2, no whole
    /// requestedFormatId) is still answered, with FAIL: grd waits 4 s on an
    /// answer and serialises its requests behind it.
    #[test]
    fn a_malformed_request_is_answered_fail() {
        let mut h = both();
        h.offer(&text("mine"), at(0));
        h.on_message(OK.to_vec(), at(1));
        let short = [0x04, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x0d, 0x00];
        assert_eq!(
            sent(&h.on_message(short.to_vec(), at(2))),
            [DATA_FAIL.to_vec()]
        );
    }

    /// 3.1.5.2.2: a Format List that cannot be processed is answered FAIL.
    /// The remote clipboard has moved on all the same, so the offer is
    /// forgotten and an answer in flight is stale.
    #[test]
    fn a_malformed_server_list_is_answered_fail() {
        // A long name with no NUL before the end of the list.
        let truncated = [
            0x02, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, 0x0d, 0x00, 0x00, 0x00, 0x41, 0x00,
        ];
        let mut h = both();
        h.offer(&text("mine"), at(0));
        h.on_message(OK.to_vec(), at(1));
        assert_eq!(
            sent(&h.on_message(truncated.to_vec(), at(2))),
            [FAIL.to_vec()]
        );
        assert_eq!(
            sent(&h.on_message(request(13), at(3))),
            [DATA_FAIL.to_vec()]
        );

        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        h.on_message(truncated.to_vec(), at(2));
        let out = h.on_message(response("stale"), at(3));
        assert!(out.events.is_empty() && out.messages.is_empty());
    }

    /// A list can hold thousands of formats, and its log lines name the
    /// first 16: the ids at `debug`; the names are not logged.
    #[test]
    fn a_long_list_logs_its_first_16_formats() {
        crate::test_log::install();
        let formats: Vec<Format> = (0..20u32)
            .map(|i| Format {
                id: 0xC000 + i,
                name: format!("f{i}"),
            })
            .collect();
        let mut h = both();
        h.on_message(Pdu::FormatList(formats).build(true), at(0));
        let ids: Vec<u32> = (0xC000..0xC010).collect();
        let records = crate::test_log::records();
        let expected = (
            Level::Debug,
            format!("[cliprdr] server Format List of 20 formats, ids {ids:?}"),
        );
        assert!(records.contains(&expected), "{expected:?} in {records:?}");
        // The names are not logged at any level: the privacy rule lists
        // counts, sizes, format ids and outcomes (CH-60).
        assert!(
            records.iter().all(|(_, m)| !m.contains("f15")),
            "{records:?}"
        );
    }

    /// Product note <1>'s four trailing bytes do not stop a message being
    /// read.
    #[test]
    fn a_message_with_four_trailing_bytes_is_read() {
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        let mut padded = RDPECLIP_4_4_2.to_vec();
        padded.extend_from_slice(&[0, 0, 0, 0]);
        assert_eq!(
            remote_text(&h.on_message(padded.clone(), at(2))).as_deref(),
            Some("hello world")
        );
    }

    /// A short message is dropped with a warning that names its type and
    /// lengths and holds no byte of it, in any form a log line prints bytes.
    #[test]
    fn a_short_message_is_dropped_with_a_warning_that_holds_none_of_it() {
        crate::test_log::install();
        let marker = "clipmarkerQ7";
        let mut h = both();
        h.on_input(at(0));
        h.on_message(list(&[13]), at(1));
        let whole = response(marker);
        let out = h.on_message(whole[..whole.len() - 6].to_vec(), at(2));
        assert_eq!(not_copied(&out), [NotCopied::Failed]);
        let records = crate::test_log::records();
        let warning = records
            .iter()
            .find(|(l, m)| *l == Level::Warn && m.starts_with("[cliprdr]"))
            .expect("the drop warns");
        assert!(warning.1.contains("0x0005"), "{}", warning.1);
        for form in marker_forms(marker) {
            assert!(
                records.iter().all(|(_, m)| !m.contains(&form)),
                "{form:?} logged"
            );
        }
    }

    /// No record at any level carries the text, either way, through an
    /// offer, grd's request, a server list, the fetch and its answer; after
    /// first showing that the handler's lines were captured at all.
    #[test]
    fn no_log_record_carries_the_text_either_way() {
        crate::test_log::install();
        let marker = "clipmarkerZ9åäö";
        let mut h = both();
        h.offer(&text(marker), at(0));
        h.on_message(OK.to_vec(), at(1));
        h.on_message(RDPECLIP_4_4_1.to_vec(), at(2));
        let out = copy(&mut h, marker, at(3));
        assert_eq!(remote_text(&out).as_deref(), Some(marker));
        let printed = format!("{out:?}");
        let records = crate::test_log::records();
        for expected in [
            "[cliprdr] Format Data Request for CF_UNICODETEXT sent",
            "[cliprdr] the server asked for format 13, answered with 32 bytes",
        ] {
            assert!(
                records.iter().any(|(_, m)| m == expected),
                "{expected:?} not captured: {records:?}"
            );
        }
        for form in marker_forms(marker) {
            assert!(
                records.iter().all(|(_, m)| !m.contains(&form)),
                "{form:?} logged"
            );
            assert!(!printed.contains(&form), "{form:?} in {printed}");
        }
    }

    // ── properties ──────────────────────────────────────────────────────

    /// One thing that can happen to the channel, as the session would hand
    /// it to the handler.
    #[derive(Clone, Debug)]
    enum Step {
        Server(Vec<u8>),
        Offer(String),
        Input,
        Advance(u64),
        Tick,
        Direction(ClipboardDirection),
        Controls(ClipboardControls),
        Dropped(usize),
        /// A chain lost, and whether the chunk that cut it began something.
        Cut(bool),
        /// A chunk that completed no message.
        Chunk,
        /// A copy the user makes in the session: a key, grd's list with
        /// text, and the answer carrying this text, at one instant.
        Copy(String),
        /// The same for an image: a key, a list with the image formats
        /// listed, and this answer.
        CopyImage(Vec<u8>),
        /// The frontend offers an image of these sides, the PNG's length
        /// and the pixels' bytes made up.
        OfferImage(u32, u32, usize),
    }

    /// Remote text heavy with every class a mode can remove.
    const CONTROL_HEAVY: &str =
        "[a \t\n\r\u{0}-\u{1f}\u{7f}-\u{9f}\u{a0}\u{202a}-\u{202e}\u{2066}-\u{2069}\u{200e}😀]{0,24}";

    /// A remote text: control-heavy, empty, or controls alone, which every
    /// mode but `keep` empties.
    fn remote_texts() -> impl Strategy<Value = String> {
        prop_oneof![
            4 => CONTROL_HEAVY,
            1 => Just(String::new()),
            1 => "[\u{0}-\u{1f}\u{7f}-\u{9f}]{1,4}",
        ]
    }

    /// What grd sends, weighted toward the lists and answers that drive a
    /// fetch, with malformed and arbitrary messages among them.
    fn server_message() -> impl Strategy<Value = Vec<u8>> {
        let id =
            prop_oneof![3 => Just(13u32), 1 => Just(1u32), 1 => Just(0xC004u32), 1 => any::<u32>()];
        let ids = proptest::collection::vec(id, 0..4);
        let formats = |ids: Vec<u32>| -> Vec<Format> {
            ids.into_iter()
                .map(|id| Format {
                    id,
                    name: String::new(),
                })
                .collect()
        };
        prop_oneof![
            1 => Just(RDPECLIP_4_1_2.to_vec()),
            1 => Just(GRD_CLIPRDR_CAPS.to_vec()),
            1 => any::<u32>().prop_map(|general_flags| Pdu::Capabilities { general_flags }.build(true)),
            6 => ids.clone().prop_map(move |ids| Pdu::FormatList(formats(ids)).build(true)),
            1 => ids.prop_map(move |ids| Pdu::FormatList(formats(ids)).build(false)),
            2 => any::<bool>().prop_map(|ok| Pdu::FormatListResponse { ok }.build(true)),
            2 => prop_oneof![Just(13u32), any::<u32>()].prop_map(request),
            4 => remote_texts().prop_map(|t| response(&t)),
            1 => Just(DATA_FAIL.to_vec()),
            2 => image_lists(),
            2 => image_answers(),
            1 => (remote_texts(), 1usize..8).prop_map(|(t, cut)| {
                let whole = response(&t);
                whole[..whole.len().saturating_sub(cut)].to_vec()
            }),
            1 => proptest::collection::vec(any::<u8>(), 0..48),
        ]
    }

    /// Server lists that name images, in either name form and case, with
    /// text or without.
    fn image_lists() -> impl Strategy<Value = Vec<u8>> {
        let entry = prop_oneof![
            Just((GRD_PNG, "image/png")),
            Just((0xC0FE, "PNG")),
            Just((0xC0FD, "Png")),
            Just((17, "")),
            Just((8, "")),
            Just((13, "")),
            Just((0xD012, "image/jpeg")),
        ];
        (proptest::collection::vec(entry, 0..5), any::<bool>()).prop_map(|(entries, long)| {
            let formats = entries
                .into_iter()
                .map(|(id, name)| Format {
                    id,
                    name: name.to_string(),
                })
                .collect();
            Pdu::FormatList(formats).build(long)
        })
    }

    /// Answers an image request may get: a PNG of any declared size, a DIB
    /// built or broken, or bytes of neither.
    fn image_answers() -> impl Strategy<Value = Vec<u8>> {
        prop_oneof![
            (0u32..70_000, 0u32..70_000).prop_map(|(w, h)| data(&png(w, h, b"tail"))),
            (1u32..6, 1u32..6, any::<u8>())
                .prop_map(|(w, h, b)| { data(&build_dib(w, h, &vec![b; (w * h * 4) as usize])) }),
            (proptest::collection::vec(any::<u8>(), 0..80), 0usize..40).prop_map(|(junk, at)| {
                let mut dib = build_dib(2, 2, &[3; 16]);
                let at = at.min(dib.len());
                dib.splice(at..at, junk);
                data(&dib)
            }),
            proptest::collection::vec(any::<u8>(), 0..40).prop_map(|b| data(&b)),
        ]
    }

    fn step() -> impl Strategy<Value = Step> {
        let direction = proptest::sample::select(vec![
            ClipboardDirection::Both,
            ClipboardDirection::ToRemote,
            ClipboardDirection::ToLocal,
            ClipboardDirection::Paused,
        ]);
        let controls = proptest::sample::select(vec![
            ClipboardControls::Strip,
            ClipboardControls::StripBidi,
            ClipboardControls::Keep,
        ]);
        prop_oneof![
            6 => server_message().prop_map(Step::Server),
            1 => CONTROL_HEAVY.prop_map(Step::Offer),
            3 => Just(Step::Input),
            3 => (0u64..600).prop_map(Step::Advance),
            1 => (4_000u64..8_000).prop_map(Step::Advance),
            1 => Just(Step::Tick),
            1 => direction.prop_map(Step::Direction),
            1 => controls.prop_map(Step::Controls),
            1 => (MAX_CLIPRDR_MESSAGE_LEN..usize::MAX).prop_map(Step::Dropped),
            1 => any::<bool>().prop_map(Step::Cut),
            2 => Just(Step::Chunk),
            3 => remote_texts().prop_map(Step::Copy),
            2 => image_answers().prop_map(Step::CopyImage),
            1 => (1u32..5, 1u32..5, 0usize..40).prop_map(|(w, h, png)| Step::OfferImage(w, h, png)),
        ]
    }

    /// One thing a server that keeps to MS-RDPECLIP, the user or the clock
    /// does, for the property that an answer is only ever its own request's.
    #[derive(Clone, Debug)]
    enum Serve {
        /// The user copies in the session: a key, and the server's list with
        /// text, unless an answer is on the wire, which a list would cut.
        Copy,
        /// The next chunk of the answer on the wire, or the start of the
        /// oldest one owed, in this many chunks.
        Answer(u8),
        Advance(u64),
        Tick,
        Input,
        Offer,
    }

    fn serve() -> impl Strategy<Value = Serve> {
        prop_oneof![
            3 => Just(Serve::Copy),
            4 => (1u8..4).prop_map(Serve::Answer),
            3 => (0u64..600).prop_map(Serve::Advance),
            1 => (4_000u64..8_000).prop_map(Serve::Advance),
            1 => Just(Serve::Tick),
            1 => Just(Serve::Input),
            1 => Just(Serve::Offer),
        ]
    }

    fn requests_in(out: &Output) -> usize {
        out.messages
            .iter()
            .filter(|m| m.as_slice().first_chunk::<2>() == Some(&[0x04, 0x00]))
            .count()
    }

    /// Whether `step` at `now` may end a request in flight since `since`: an
    /// answer, well formed or not, a lost or dropped chain, or the timeout.
    fn ends_a_fetch(step: &Step, since: Option<Duration>, now: Option<Duration>) -> bool {
        let answer = match step {
            Step::Server(m) => m.first_chunk::<2>() == Some(&[0x05, 0x00]),
            Step::Cut(_) | Step::Dropped(_) => true,
            _ => false,
        };
        let expired = match (since, now) {
            (Some(since), Some(now)) => now.saturating_sub(since) > CLIPBOARD_REQUEST_TIMEOUT,
            _ => false,
        };
        answer || expired
    }

    proptest! {
        /// Fed anything the server, the frontend and the clock can do, in any
        /// order, the handler never panics, never sends a message over the
        /// cap, never has two requests out at once, and never delivers a
        /// remote text that is empty or holds a character the mode in force
        /// at that delivery removes.
        #[test]
        fn the_handler_holds_its_invariants_whatever_happens(
            start_ready in any::<bool>(),
            images in any::<bool>(),
            clock in any::<bool>(),
            direction in proptest::sample::select(vec![
                ClipboardDirection::Both,
                ClipboardDirection::ToRemote,
                ClipboardDirection::ToLocal,
                ClipboardDirection::Paused,
            ]),
            steps in proptest::collection::vec(step(), 0..48),
        ) {
            let mut h = if start_ready {
                ready_with(direction, ClipboardControls::Strip, images)
            } else {
                CliprdrHandler::new(direction, ClipboardControls::Strip, images, false)
            };
            let mut controls = ClipboardControls::Strip;
            let mut ms = 0u64;
            for step in steps {
                let now = clock.then(|| Duration::from_millis(ms));
                let before = match &h.fetch {
                    Fetch::InFlight { since, .. } => Some(*since),
                    Fetch::Idle => None,
                };
                let out = match &step {
                    Step::Server(message) => h.on_message(message.clone(), now),
                    Step::Offer(t) => h.offer(&text(t), now).1,
                    Step::Input => h.on_input(now),
                    Step::Advance(by) => {
                        ms += by;
                        Output::default()
                    }
                    Step::Tick => h.tick(now),
                    Step::Direction(d) => {
                        h.set_direction(*d);
                        Output::default()
                    }
                    Step::Controls(c) => {
                        controls = *c;
                        h.set_controls(*c);
                        Output::default()
                    }
                    Step::Dropped(announced) => h.on_dropped_as(*announced, now),
                    Step::Cut(began) => h.on_cut(now, *began),
                    Step::Chunk => h.on_chunk(now),
                    Step::Copy(t) => {
                        let mut out = h.on_input(now);
                        let listed = h.on_message(list(&[1, 13]), now);
                        out.messages.extend(listed.messages);
                        out.events.extend(listed.events);
                        let answered = h.on_message(response(t), now);
                        // Whatever this answer delivers is this copy's text:
                        // an answer already in flight was made stale by the
                        // list, and its end sends the list's request instead.
                        if let Some(r) = remote_text(&answered) {
                            let expected = clean_remote_text(
                                decode_unicode_text(encode_unicode_text(t).as_slice()),
                                controls,
                            )
                            .0;
                            prop_assert_eq!(r.as_str(), expected.as_str(), "under {}", controls);
                        }
                        out.messages.extend(answered.messages);
                        out.events.extend(answered.events);
                        out
                    }
                    Step::CopyImage(answer) => {
                        let mut out = h.on_input(now);
                        let listed = h.on_message(
                            named_list(&[(13, ""), (8, ""), (GRD_PNG, "image/png")]),
                            now,
                        );
                        out.messages.extend(listed.messages);
                        out.events.extend(listed.events);
                        let answered = h.on_message(answer.clone(), now);
                        out.messages.extend(answered.messages);
                        out.events.extend(answered.events);
                        out
                    }
                    Step::OfferImage(w, hgt, png_len) => {
                        let rgba = vec![0x5A; (w * hgt * 4) as usize];
                        let offer =
                            ClipboardImageOffer::new(vec![0x89; *png_len], *w, *hgt, rgba).unwrap();
                        let (outcome, out) = h.offer_image(offer, now);
                        if !images {
                            prop_assert_eq!(outcome, ClipboardOffer::NotShared);
                        }
                        out
                    }
                };
                // Only an image's answer may pass the text's message cap,
                // and nothing passes the image's.
                let text_cap = cliprdr_text_message_len(DEFAULT_CLIPBOARD_TEXT_BYTES);
                for message in &out.messages {
                    prop_assert!(message.len() <= MAX_CLIPRDR_IMAGE_MESSAGE_LEN);
                    if !images {
                        prop_assert!(message.len() <= text_cap);
                    }
                }
                if !images {
                    // The text's while a text is awaited, and what a
                    // message with no copy may hold otherwise.
                    let cap = h.expected_cap();
                    prop_assert!(cap == text_cap || cap == MAX_CLIPRDR_MESSAGE_LEN, "{}", cap);
                }
                let requests = requests_in(&out);
                // A copy step is three calls, which may end one request and
                // start the next among them.
                let copy = matches!(step, Step::Copy(_) | Step::CopyImage(_));
                prop_assert!(requests <= 1 + usize::from(copy), "{requests} requests at once");
                if let (1, Some(since), false) = (requests, before, copy) {
                    prop_assert!(
                        ends_a_fetch(&step, since, now),
                        "a request went while another was in flight: {step:?}"
                    );
                }
                for event in &out.events {
                    if let ClipboardEvent::RemoteText(t) = event {
                        prop_assert!(!t.is_empty());
                        prop_assert!(
                            !t.as_str().chars().any(|c| controls.removes(c)),
                            "{controls} let a character through"
                        );
                    }
                    if let ClipboardEvent::RemoteImage(image) = event {
                        prop_assert!(images, "an image delivered without images");
                        let pixels = u64::from(image.width()) * u64::from(image.height()) * 4;
                        prop_assert!(pixels <= MAX_CLIPBOARD_IMAGE_BYTES as u64);
                        prop_assert!(!image.bytes().is_empty());
                        if let ClipboardImage::Rgba { pixels: p, .. } = image {
                            prop_assert_eq!(p.len() as u64, pixels);
                        }
                    }
                }
            }
        }

        /// Against a server that answers every request, in order, in any
        /// number of chunks with any pause between them, a remote text is
        /// only ever the answer to the latest request sent: never an older
        /// one's, whatever was abandoned on the way. 2.2.5.2 carries no
        /// request id, so an older answer taken for the latest would write
        /// the remote clipboard as it stood before the user's newer copy
        /// over the local one.
        #[test]
        fn an_answer_is_only_ever_its_own_requests(
            steps in proptest::collection::vec(serve(), 0..64),
        ) {
            let mut h = both();
            let mut ms = 0u64;
            // Requests the server has yet to start answering, oldest first,
            // and the answer on the wire with its chunks still to come.
            let mut owed = std::collections::VecDeque::new();
            let mut sending: Option<(u32, u8)> = None;
            let mut sent_requests = 0u32;
            let answer = |id: u32| response(&format!("answer {id}"));
            for step in steps {
                let now = at(ms);
                let latest = sent_requests;
                let out = match step {
                    Serve::Copy => {
                        let mut out = h.on_input(now);
                        if sending.is_none() {
                            let listed = h.on_message(list(&[13]), now);
                            out.messages.extend(listed.messages);
                            out.events.extend(listed.events);
                        }
                        out
                    }
                    Serve::Answer(chunks) => match sending.take() {
                        Some((id, 1)) => h.on_message(answer(id), now),
                        Some((id, left)) => {
                            sending = Some((id, left - 1));
                            h.on_chunk(now)
                        }
                        None => match owed.pop_front() {
                            None => Output::default(),
                            Some(id) if chunks <= 1 => h.on_message(answer(id), now),
                            Some(id) => {
                                sending = Some((id, chunks - 1));
                                h.on_chunk(now)
                            }
                        },
                    },
                    Serve::Advance(by) => {
                        ms += by;
                        Output::default()
                    }
                    Serve::Tick => h.tick(now),
                    Serve::Input => h.on_input(now),
                    Serve::Offer => h.offer(&text("local"), now).1,
                };
                for event in &out.events {
                    if let ClipboardEvent::RemoteText(t) = event {
                        prop_assert_eq!(t.as_str(), format!("answer {latest}"));
                    }
                }
                for _ in 0..requests_in(&out) {
                    sent_requests += 1;
                    owed.push_back(sent_requests);
                }
            }
        }
    }
}
