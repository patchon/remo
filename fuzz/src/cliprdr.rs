//! The clipboard channel (MS-RDPECLIP) as a server can drive it: every
//! byte this client reads on `cliprdr`, interleaved with what a frontend
//! does, through `RdpSession`'s public API.
//!
//! The handler, the PDU parsers, the CF_UNICODETEXT decoder, the clean-up of
//! remote text and the channel's reassembly are all private to remo-core,
//! and a fuzz target does not widen a visibility (CLAUDE.md, "Fuzzing"). So,
//! as `ts_request` drives CredSSP, this target logs a session in over the
//! scripted transport of core's opt-in `testing` feature and drives the rest
//! where a frontend does: server bytes through `RdpSession::recv_event`, and
//! offers, keys, buttons, the clock and changes of direction and mode
//! through the session's own methods
//! (docs/design/2026-09-28-clipboard.md, "Tests in core").
//!
//! # The input
//!
//! The first byte picks the control-character mode the session logs in
//! with, modulo 3: `strip`, `strip-bidi`, `keep`, in `ClipboardControls`'
//! order, so all three are fuzzed. The same byte divided by 3 picks the
//! clock, even for the frontend's (moved by the input, below) and odd for
//! none: the wasm and the live harness lend one whenever the clipboard is on, and core
//! documents what a session given none does. The same byte divided by 6
//! picks `LoginOptions::clipboard_images`, odd for on, so that a server list
//! naming an image is fetched as one and its answer read as a PNG or a DIB
//! (docs/design/2026-10-17-clipboard-images.md), and divided by 12 picks
//! `LoginOptions::clipboard_files`, odd for on, so that a list naming
//! `FileGroupDescriptorW` is fetched as a file list and File Contents PDUs
//! are acted on (docs/design/2026-10-22-files-through-the-clipboard.md). A
//! bit of the first byte rather than a second byte, so that every committed
//! seed reads as it did.
//!
//! What follows is a list of steps, each a tag byte, taken modulo 14, and
//! its operands; lengths and times are little-endian. A step cut short by
//! the end of the input ends the run.
//!
//! | tag | step | operands |
//! |---|---|---|
//! | 0 | one clipboard message from the server, cut by `testing::server_chunks` at gnome-remote-desktop's 16,256 bytes: one chunk flagged FIRST and LAST for anything shorter, as grd sends it | `len: u16`, `len` bytes |
//! | 1 | the same, in chunks of `size` bytes (1 to 16,256) | `size: u16`, `len: u16`, `len` bytes |
//! | 2 | `count` Send Data Indications (1 to 255) on `cliprdr` whose user data is the bytes as they are, CHANNEL_PDU_HEADER included, cut at 16,383 | `count: u8`, `len: u16`, `len` bytes |
//! | 3 | a key press | `scancode: u8` |
//! | 4 | a key release | `scancode: u8` |
//! | 5 | a mouse button, down when the low bit is set; buttons 0 and 6, which send nothing, included | `b: u8` |
//! | 6 | a mouse move, which is not copy intent | none |
//! | 7 | an offer of the bytes read as UTF-8, repeated `count` times (1 to 255) and cut at 2 MiB, which reaches past the 1 MiB cap | `count: u8`, `len: u16`, `len` bytes |
//! | 8 | the clock moves by `ms`, backwards too, which no frontend's clock may do (`LoginOptions::clock`) but the handler has to survive | `ms: i16` |
//! | 9 | the direction, modulo 4: both, to the remote, to this computer, paused | `d: u8` |
//! | 10 | the control-character mode, modulo 3, as the first byte | `c: u8` |
//! | 11 | an offer of `count` files (1 to 255), `f<i>.bin` of `size` bytes each, every third a directory | `count: u8`, `size: u16` |
//! | 12 | a fetch of `len` bytes from `offset` of entry `index` of the remote's list, or of its size when `len` is 0 | `index: u8`, `offset: u16`, `len: u16` |
//! | 13 | the frontend's answer to the server's range request `stream`: the bytes, or FAIL for none | `stream: u8`, `len: u16`, `len` bytes |
//!
//! Steps 0 and 1 write a message's chunks as grd does, with no
//! SHOW_PROTOCOL on any of them (spike A; `testing::server_chunks`), and
//! step 2 is where the input writes those flags, or any others, itself.
//!
//! No step lands on either cap's exact edge. Steps 0 to 2 carry at most
//! 65,535 bytes, and step 7 reaches past the cap but makes a text of
//! exactly it, 524,287 units and a prime, only through a line end or a cut
//! that happens to fit. Steps that did were tried and left out: a text the
//! size of the cap costs 170 to 250 ms an execution under ASan, against 1
//! to 1.5 ms for a seed without one, and with two such tags among the steps
//! the target fell from about 700 executions a second to 33 (testhost,
//! 2026-09-29). So every refusal as too large this target sees is of a text
//! well past the cap, and the edges are held by core's own tests:
//! `empty_and_oversized_offers_are_refused` in the handler for an offer,
//! and `a_response_at_the_cap_costs_a_small_multiple_of_it` in
//! `tests/cliprdr_allocs.rs` for a remote copy.
//!
//! `fuzz/src/bin/seed.rs` writes this format for the seeds; the table is its
//! one description.
//!
//! # What it asserts
//!
//! After every step `recv_event` is polled until it waits for the server,
//! and beyond not panicking the session must keep what core's documentation
//! promises a frontend:
//!
//! - clipboard data never ends the session: `recv_event` returns no error;
//! - a `RemoteText` comes only while the direction lets text come here, is
//!   never empty, holds no NUL and no CR under any mode (CF_UNICODETEXT's
//!   rules), and holds no character of the classes the mode in force
//!   removes, the classes written out here as ranges rather than through
//!   core's rule;
//! - a text refused as too large, either way, is past the 1 MiB cap;
//! - a `RemoteFiles` comes only while the direction lets data come here,
//!   holds at most `MAX_CLIPBOARD_FILES` entries, each path a non-empty
//!   part, never `.` or `..`, with no control character, `/` or `\`;
//!   `FileData` carries at most `MAX_FILE_RANGE_BYTES`; a
//!   `FileRangeRequested` names an entry of the files last offered;
//! - an offer is `Sent` only while the direction lets text go to the remote,
//!   and is `NotShared` whenever it does not;
//! - every chunk this client sends on `cliprdr` carries at most 1,600 bytes
//!   of data, has SHOW_PROTOCOL, and belongs to a message of at most the cap
//!   and its CLIPRDR_HEADER (MS-RDPBCGR 3.1.5.2.1; MS-RDPECLIP 2.2.1).

use log::{LevelFilter, Log, Metadata, Record};
use remo_core::testing::{
    block_on, mcs_indication, options, poll_once, sent_on_channel, server_chunks, Inbox, Script,
    Scripted, Sent, CLIPRDR_CHANNEL, DRDYNVC_CHANNEL,
};
use remo_core::{
    ClipboardControls, ClipboardDirection, ClipboardEvent, ClipboardFile, ClipboardFileOffer,
    ClipboardOffer, ClipboardText, Clock, NotCopied, RdpEvent, RdpSession, MAX_CLIPBOARD_FILES,
    MAX_CLIPBOARD_TEXT_BYTES, MAX_FILE_RANGE_BYTES,
};
use std::cell::{Cell, RefCell};
use std::fmt::{self, Write as _};
use std::rc::Rc;
use std::sync::{Once, OnceLock};
use std::task::Poll;
use std::time::Duration;

const MODES: [ClipboardControls; 3] = [
    ClipboardControls::Strip,
    ClipboardControls::StripBidi,
    ClipboardControls::Keep,
];

const DIRECTIONS: [ClipboardDirection; 4] = [
    ClipboardDirection::Both,
    ClipboardDirection::ToRemote,
    ClipboardDirection::ToLocal,
    ClipboardDirection::Paused,
];

/// The chunk gnome-remote-desktop cuts a message into, its advertised
/// VCChunkSize (spike A's "Sizes").
const GRD_CHUNK: usize = 16_256;

/// The most user data one Send Data Indication from
/// `testing::mcs_indication` carries: it writes X.691's two-octet length
/// determinant (10.9.3.7), which stops below 16K, and never fragments.
const MAX_USER_DATA: usize = 0x3FFF;

/// What this client puts in one chunk (MS-RDPBCGR 3.1.5.2.1).
const CHANNEL_CHUNK_LENGTH: usize = 1_600;

/// CHANNEL_FLAG_SHOW_PROTOCOL (MS-RDPBCGR 2.2.6.1.1), which this client sets
/// on every chunk it sends on `cliprdr`.
const CHANNEL_FLAG_SHOW_PROTOCOL: u32 = 0x10;

/// CLIPRDR_HEADER (MS-RDPECLIP 2.2.1): msgType, msgFlags and dataLen.
const CLIPRDR_HEADER: usize = 8;

/// How far a repeated offer may reach: past the cap, to the refusal, and no
/// further, since a larger text only costs the run time.
const MAX_OFFER: usize = 2 * MAX_CLIPBOARD_TEXT_BYTES;

/// Where the frontend's clock starts: far enough from zero that a step back,
/// which a frontend breaking `LoginOptions::clock`'s rule could make, is a
/// step back and not held at zero.
const CLOCK_START: Duration = Duration::from_secs(1_000);

/// A logger that formats every record and keeps none. With no logger the
/// `log` macros evaluate none of their arguments, and an argument that slices
/// wire bytes, or a hand-written `Debug`, would then never run here.
///
/// It is installed with a bare `log::set_logger`, which CLAUDE.md's logging
/// conventions rule out, because the rule's reason does not reach it:
/// `remo_log`'s cap on third-party libraries is there to keep what they
/// print of a payload out of a log, and this logger keeps no record at all,
/// so the cap would have nothing to hold back. A logger here that wrote a
/// record anywhere would go through `remo_log::install` instead.
struct Discard;

impl Log for Discard {
    fn enabled(&self, _: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        struct Sink;
        impl fmt::Write for Sink {
            fn write_str(&mut self, _: &str) -> fmt::Result {
                Ok(())
            }
        }
        let _ = Sink.write_fmt(*record.args());
    }

    fn flush(&self) {}
}

static DISCARD: Discard = Discard;
static LOGGER: Once = Once::new();

/// The scripted server's login, the same for every input: only what follows
/// it is fuzzed.
fn login_script() -> &'static [u8] {
    static SCRIPT: OnceLock<Vec<u8>> = OnceLock::new();
    SCRIPT.get_or_init(|| {
        // TLS without CredSSP: nothing is fuzzed before the session is
        // ready, and CredSSP's scripted server checks with `expect`s, which a
        // clipboard offer holding an NTLM AUTHENTICATE's bytes would trip,
        // reporting the harness as a finding against the library.
        Script {
            channels: vec![DRDYNVC_CHANNEL, CLIPRDR_CHANNEL],
            ..Script::default()
        }
        .complete()
    })
}

/// The input, read front to back.
struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn u8(&mut self) -> Option<u8> {
        let (&b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(b)
    }

    fn u16(&mut self) -> Option<u16> {
        let (b, rest) = self.0.split_first_chunk::<2>()?;
        self.0 = rest;
        Some(u16::from_le_bytes(*b))
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let len = usize::from(self.u16()?);
        let (b, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(b)
    }
}

/// The session, its server, and what the frontend has set.
struct Run {
    rdp: RdpSession<Scripted>,
    inbox: Inbox,
    sent: Sent,
    now: Rc<Cell<Duration>>,
    direction: ClipboardDirection,
    controls: ClipboardControls,
    /// How many files the last offer held, 0 for none.
    offered_files: usize,
}

impl Run {
    fn server(&mut self, bytes: &[u8]) {
        self.inbox.borrow_mut().extend(bytes.iter().copied());
    }

    /// Every event the session has until it waits for the server, each held
    /// to what core promises, then what it sent.
    fn settle(&mut self) {
        loop {
            let mut next = Box::pin(self.rdp.recv_event());
            match poll_once(&mut next) {
                Poll::Ready(Ok(event)) => {
                    drop(next);
                    self.check(&event);
                }
                Poll::Ready(Err(e)) => panic!("clipboard data ended the session: {e}"),
                Poll::Pending => break,
            }
        }
        self.check_sent();
    }

    fn check(&self, event: &RdpEvent) {
        let RdpEvent::Clipboard(event) = event else {
            return;
        };
        match event {
            ClipboardEvent::RemoteText(text) => {
                assert!(
                    self.direction.allows_to_local(),
                    "remote text delivered under {:?}",
                    self.direction
                );
                let text = text.as_str();
                assert!(!text.is_empty(), "an empty RemoteText");
                assert!(
                    !text.contains(['\0', '\r']),
                    "a RemoteText holds a NUL or a CR, which CF_UNICODETEXT's decoding leaves out"
                );
                if let Some(c) = text.chars().find(|&c| removed(self.controls, c)) {
                    panic!(
                        "a RemoteText holds U+{:04X}, which {} removes",
                        u32::from(c),
                        self.controls
                    );
                }
            }
            ClipboardEvent::NotCopied(NotCopied::TooLarge { bytes }) => assert!(
                *bytes > MAX_CLIPBOARD_TEXT_BYTES,
                "a remote copy of {bytes} bytes refused as past the cap"
            ),
            // A file list past the entry cap is said by its count; until
            // 2026-10-23 it came as TooLarge by its size, which this check
            // caught (fuzz/artifacts/cliprdr/crash-b3bc6921...).
            ClipboardEvent::NotCopied(NotCopied::TooManyFiles { count }) => assert!(
                *count > MAX_CLIPBOARD_FILES,
                "a remote list of {count} files refused as past the cap"
            ),
            ClipboardEvent::RemoteFiles(list) => {
                assert!(
                    self.direction.allows_to_local(),
                    "remote files delivered under {:?}",
                    self.direction
                );
                assert!(
                    list.len() <= MAX_CLIPBOARD_FILES,
                    "{} files delivered",
                    list.len()
                );
                for file in list.files() {
                    assert!(!file.path.is_empty(), "a file with no path");
                    for part in &file.path {
                        assert!(
                            !part.is_empty()
                                && part != "."
                                && part != ".."
                                && !part.contains(['/', '\\'])
                                && !part.chars().any(char::is_control),
                            "a path part this client should refuse, {} bytes long",
                            part.len()
                        );
                    }
                }
            }
            ClipboardEvent::FileData { bytes, .. } => assert!(
                bytes.len() <= MAX_FILE_RANGE_BYTES as usize,
                "a range of {} bytes delivered",
                bytes.len()
            ),
            ClipboardEvent::FileRangeRequested { index, .. } => assert!(
                *index < self.offered_files,
                "a range of entry {index} asked of an offer of {} files",
                self.offered_files
            ),
            _ => {}
        }
    }

    fn check_sent(&self) {
        let frames = std::mem::take(&mut *self.sent.borrow_mut());
        for chunk in sent_on_channel(&frames, CLIPRDR_CHANNEL) {
            assert!(
                chunk.data.len() <= CHANNEL_CHUNK_LENGTH,
                "a chunk of {} bytes sent",
                chunk.data.len()
            );
            assert!(
                chunk.flags & CHANNEL_FLAG_SHOW_PROTOCOL != 0,
                "a chunk sent without SHOW_PROTOCOL, flags {:#x}",
                chunk.flags
            );
            // The text cap behind its header, or a 1 MiB range answer behind
            // its header and stream id.
            let length = usize::try_from(chunk.length).unwrap_or(usize::MAX);
            assert!(
                length <= MAX_CLIPBOARD_TEXT_BYTES + CLIPRDR_HEADER + 4,
                "a message of {length} bytes sent"
            );
        }
    }

    fn offer(&mut self, text: String) {
        let outcome = block_on(self.rdp.share_clipboard_text(&ClipboardText::from(text)))
            .expect("the scripted transport takes every send");
        if self.direction.allows_to_remote() {
            if let ClipboardOffer::TooLarge { bytes } = outcome {
                assert!(
                    bytes > MAX_CLIPBOARD_TEXT_BYTES,
                    "an offer of {bytes} bytes refused as past the cap"
                );
            }
            assert!(
                outcome != ClipboardOffer::NotShared,
                "an offer refused as not shared under {:?}",
                self.direction
            );
        } else {
            assert!(
                outcome == ClipboardOffer::NotShared,
                "an offer under {:?} came to {outcome:?}",
                self.direction
            );
        }
    }
}

/// Whether `controls` takes `c` out of remote text: Unicode's Cc but TAB and
/// LF (`UnicodeData.txt`), and with `strip-bidi` UAX #9's embeddings,
/// overrides, isolates and their terminators (sections 2.1 to 2.5), written
/// out as ranges so that a slip in core's rule is not repeated here.
fn removed(controls: ClipboardControls, c: char) -> bool {
    let cc = matches!(c, '\u{0}'..='\u{8}' | '\u{B}'..='\u{1F}' | '\u{7F}'..='\u{9F}');
    let bidi = matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    if controls == ClipboardControls::Keep {
        false
    } else if controls == ClipboardControls::StripBidi {
        cc || bidi
    } else {
        cc
    }
}

fn pick<T: Copy, const N: usize>(table: &[T; N], b: u8) -> T {
    table[usize::from(b) % N]
}

/// One step of the input, or `None` when it is cut short.
fn step(run: &mut Run, input: &mut Input) -> Option<()> {
    match input.u8()? % 14 {
        11 => {
            let count = usize::from(input.u8()?.max(1));
            let size = u64::from(input.u16()?);
            let files: Vec<ClipboardFile> = (0..count)
                .map(|i| {
                    let directory = i % 3 == 2;
                    ClipboardFile {
                        path: vec![format!("f{i}.bin")],
                        size: if directory { None } else { Some(size) },
                        directory,
                        modified: Some(0x01CA_55F3_2C30_5D08),
                    }
                })
                .collect();
            let offer = ClipboardFileOffer::new(files).expect("a well-formed offer");
            let outcome = block_on(run.rdp.share_clipboard_files(offer))
                .expect("the scripted transport takes every send");
            run.offered_files = if outcome == ClipboardOffer::Sent {
                count
            } else {
                0
            };
        }
        12 => {
            let index = usize::from(input.u8()?);
            let offset = u64::from(input.u16()?);
            let len = u32::from(input.u16()?);
            if len == 0 {
                block_on(run.rdp.fetch_file_size(index)).expect("a size request goes out");
            } else {
                block_on(run.rdp.fetch_file_range(index, offset, len))
                    .expect("a range request goes out");
            }
        }
        13 => {
            let stream_id = u32::from(input.u8()?);
            let bytes = input.bytes()?;
            if bytes.is_empty() {
                block_on(run.rdp.file_range_failed(stream_id)).expect("a FAIL goes out");
            } else {
                block_on(run.rdp.file_range(stream_id, bytes.to_vec())).expect("a range goes out");
            }
        }
        0 => {
            let message = input.bytes()?;
            run.server(&server_chunks(CLIPRDR_CHANNEL, message, GRD_CHUNK));
        }
        1 => {
            let size = usize::from(input.u16()?).clamp(1, GRD_CHUNK);
            let message = input.bytes()?;
            run.server(&server_chunks(CLIPRDR_CHANNEL, message, size));
        }
        2 => {
            let count = input.u8()?.max(1);
            let user_data = input.bytes()?;
            let user_data = &user_data[..user_data.len().min(MAX_USER_DATA)];
            let frame = mcs_indication(CLIPRDR_CHANNEL, user_data);
            for _ in 0..count {
                run.server(&frame);
            }
        }
        3 => {
            let scancode = input.u8()?;
            block_on(run.rdp.send_key_down(0, scancode)).expect("a key press goes out");
        }
        4 => {
            let scancode = input.u8()?;
            block_on(run.rdp.send_key_up(0, scancode)).expect("a key release goes out");
        }
        5 => {
            let b = input.u8()?;
            let button = (b >> 1) % 7;
            block_on(run.rdp.send_mouse_button(button, b & 1 != 0, 10, 10))
                .expect("a button goes out");
        }
        6 => block_on(run.rdp.send_mouse_move(20, 20)).expect("a move goes out"),
        7 => {
            let count = usize::from(input.u8()?.max(1));
            let piece = String::from_utf8_lossy(input.bytes()?);
            // No more copies than reach past MAX_OFFER, which is cut anyway.
            let count = count.min(MAX_OFFER / piece.len().max(1) + 1);
            let mut text = piece.repeat(count);
            if text.len() > MAX_OFFER {
                let mut end = MAX_OFFER;
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                text.truncate(end);
            }
            run.offer(text);
        }
        8 => {
            let ms = i16::from_le_bytes([input.u8()?, input.u8()?]);
            let by = Duration::from_millis(u64::from(ms.unsigned_abs()));
            let now = run.now.get();
            run.now.set(if ms < 0 {
                now.saturating_sub(by)
            } else {
                now + by
            });
        }
        9 => {
            run.direction = pick(&DIRECTIONS, input.u8()?);
            assert!(
                run.rdp.set_clipboard_direction(run.direction),
                "the session has its clipboard channel"
            );
        }
        _ => {
            run.controls = pick(&MODES, input.u8()?);
            assert!(
                run.rdp.set_clipboard_controls(run.controls),
                "the session has its clipboard channel"
            );
        }
    }
    run.settle();
    Some(())
}

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    LOGGER.call_once(|| {
        let _ = log::set_logger(&DISCARD);
    });
    // The login is the same for every input and nothing in it is fuzzed, so
    // its records are not worth formatting.
    log::set_max_level(LevelFilter::Off);
    let mut input = Input(data);
    let Some(first) = input.u8() else {
        return;
    };
    let controls = pick(&MODES, first);
    let now = Rc::new(Cell::new(CLOCK_START));
    let clock: Option<Clock> = ((first / 3) % 2 == 0).then(|| {
        let now = now.clone();
        Rc::new(move || now.get()) as Clock
    });

    let inbox: Inbox = Rc::new(RefCell::new(login_script().iter().copied().collect()));
    let sent: Sent = Rc::default();
    // Not hung up: a read past what the server has sent parks, which is the
    // session waiting for the server; every frame here is whole, so no read
    // stops half-way through one.
    let transport = Scripted::over(inbox.clone(), sent.clone());
    let mut o = options();
    o.audio = false;
    o.clipboard = Some(ClipboardDirection::Both);
    o.clipboard_controls = controls;
    o.clipboard_images = (first / 6) % 2 == 1;
    o.clipboard_files = (first / 12) % 2 == 1;
    o.clock = clock;
    let rdp = block_on(RdpSession::login(transport, &o)).expect("the scripted login");
    log::set_max_level(LevelFilter::Trace);

    let mut run = Run {
        rdp,
        inbox,
        sent,
        now,
        direction: ClipboardDirection::Both,
        controls,
        offered_files: 0,
    };
    run.settle();
    while step(&mut run, &mut input).is_some() {}
}
