//! The clipboard channel (MS-RDPECLIP) as a frontend drives it: through
//! `RdpSession`'s public API, over the scripted server in
//! `remo_core::testing` (docs/design/2026-09-28-clipboard.md, "Tests in
//! core").

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use remo_core::protocol::cliprdr::{
    cliprdr_text_message_len, MAX_CLIPRDR_IMAGE_MESSAGE_LEN, MAX_CLIPRDR_MESSAGE_LEN,
};
use remo_core::protocol::redirection::ServerRedirection;
use remo_core::testing::{
    block_on, fastpath_bitmap, marker_forms, options, poll_once, sent_on_channel, server_chunks,
    static_channel, Harness, Script, Scripted, SentChunk, CLIPRDR_CHANNEL, DRDYNVC_CHANNEL,
    GRD_CLIPRDR_CAPS, IO_CHANNEL, MSG_CHANNEL, RDPECLIP_4_1_2, RDPECLIP_4_1_6, RDPECLIP_4_4_1,
    RDPECLIP_4_4_2, RDPSND_CHANNEL, USER_CHANNEL,
};
use remo_core::{
    ClipboardBytes, ClipboardControls, ClipboardDirection, ClipboardEvent, ClipboardFile,
    ClipboardFileOffer, ClipboardImage, ClipboardImageOffer, ClipboardOffer, ClipboardText, Clock,
    FileFetch, LoginOptions, NotCopied, RdpEvent, RdpSession, RedirectBudget,
    DEFAULT_CLIPBOARD_TEXT_BYTES, MAX_CLIPBOARD_IMAGE_BYTES,
};
use std::cell::Cell;
use std::rc::Rc;
use std::task::Poll;
use std::time::Duration;

/// The most a reassembled message may hold while a text is awaited in a
/// session with the limit a login has unless it says otherwise.
const TEXT_MESSAGE_LEN: usize = cliprdr_text_message_len(DEFAULT_CLIPBOARD_TEXT_BYTES);

// ── a capture of this thread's log records ───────────────────────────────

mod capture {
    use log::{Level, LevelFilter, Log, Metadata, Record};
    use std::cell::RefCell;
    use std::sync::Once;

    thread_local! {
        static RECORDS: RefCell<Vec<(Level, String)>> = const { RefCell::new(Vec::new()) };
    }

    struct Capture;

    impl Log for Capture {
        fn enabled(&self, _: &Metadata) -> bool {
            true
        }

        fn log(&self, record: &Record) {
            RECORDS.with(|r| {
                r.borrow_mut()
                    .push((record.level(), record.args().to_string()))
            });
        }

        fn flush(&self) {}
    }

    static CAPTURE: Capture = Capture;
    static INSTALL: Once = Once::new();

    /// Install the capture once for the process, and clear this thread's
    /// records: the tests run on threads of their own, and each sees its own
    /// lines.
    pub fn install() {
        INSTALL.call_once(|| {
            log::set_logger(&CAPTURE).expect("no other logger in this test binary");
            log::set_max_level(LevelFilter::Trace);
        });
        RECORDS.with(|r| r.borrow_mut().clear());
    }

    pub fn records() -> Vec<(Level, String)> {
        RECORDS.with(|r| r.borrow().clone())
    }

    pub fn warnings() -> Vec<String> {
        records()
            .into_iter()
            .filter(|(level, _)| *level == Level::Warn)
            .map(|(_, message)| message)
            .collect()
    }
}

// ── the session and its server ────────────────────────────────────────────

/// The frontend's clock, moved by hand.
#[derive(Clone, Default)]
struct FakeClock(Rc<Cell<Duration>>);

impl FakeClock {
    fn at(&self, ms: u64) {
        self.0.set(Duration::from_millis(ms));
    }

    fn clock(&self) -> Clock {
        let now = self.0.clone();
        Rc::new(move || now.get())
    }
}

/// A logged-in session that shares the clipboard, and its server.
struct Shared {
    rdp: RdpSession<Scripted>,
    server: Harness,
}

fn sharing(
    direction: ClipboardDirection,
    controls: ClipboardControls,
    clock: Option<Clock>,
) -> Shared {
    let mut o = options();
    o.clipboard = Some(direction);
    o.clipboard_controls = controls;
    o.clock = clock;
    logged_in(&o)
}

fn logged_in(o: &LoginOptions) -> Shared {
    let (server, transport) = Harness::new(&Script::with_clipboard(true).complete());
    let mut rdp = block_on(RdpSession::login(transport, o)).expect("the scripted login");
    assert!(matches!(next(&mut rdp), Some(RdpEvent::Ready)));
    server.drain_sent();
    Shared { rdp, server }
}

fn both() -> Shared {
    sharing(ClipboardDirection::Both, ClipboardControls::Strip, None)
}

/// The next event, or `None` when `recv_event` waits for the server.
fn next(rdp: &mut RdpSession<Scripted>) -> Option<RdpEvent> {
    let mut fut = Box::pin(rdp.recv_event());
    match poll_once(&mut fut) {
        Poll::Ready(Ok(event)) => Some(event),
        Poll::Ready(Err(e)) => panic!("recv_event failed: {e}"),
        Poll::Pending => None,
    }
}

impl Shared {
    /// A clipboard PDU from the server, in one chunk flagged FIRST | LAST as
    /// grd sends one (spike A).
    fn server_sends(&self, pdu: &[u8]) {
        self.server.push(&static_channel(CLIPRDR_CHANNEL, pdu));
    }

    /// Every clipboard event the session has for the frontend until it waits
    /// for the server again; any other event is dropped.
    fn all_events(&mut self) -> Vec<ClipboardEvent> {
        let mut out = Vec::new();
        while let Some(event) = next(&mut self.rdp) {
            if let RdpEvent::Clipboard(e) = event {
                out.push(e);
            }
        }
        out
    }

    /// The same, less the report of what each server list holds, which
    /// comes for every list answered OK and is held by its own tests
    /// (`every_list_answered_ok_reaches_the_frontend_as_its_kinds`, and
    /// the handler's): the tests that read these are about what a copy
    /// brings.
    fn events(&mut self) -> Vec<ClipboardEvent> {
        let mut events = self.all_events();
        events.retain(|e| !matches!(e, ClipboardEvent::RemoteList { .. }));
        events
    }

    /// The chunks the client sent on `cliprdr` since the last call.
    fn chunks(&self) -> Vec<SentChunk> {
        sent_on_channel(&self.server.drain_sent(), CLIPRDR_CHANNEL)
    }

    /// The whole messages the client sent on `cliprdr` since the last call.
    fn sent(&self) -> Vec<Vec<u8>> {
        let mut messages = Vec::new();
        let mut open = Vec::new();
        for chunk in self.chunks() {
            open.extend_from_slice(&chunk.data);
            if chunk.flags & 0x02 != 0 {
                messages.push(std::mem::take(&mut open));
            }
        }
        assert!(open.is_empty(), "a message sent without its LAST chunk");
        messages
    }

    /// The frontend offers `text` to the remote.
    fn offer(&mut self, text: &str) -> ClipboardOffer {
        let text = ClipboardText::from(text.to_string());
        block_on(self.rdp.share_clipboard_text(&text)).expect("the transport takes it")
    }

    /// The frontend empties the remote clipboard.
    fn clear(&mut self) -> ClipboardOffer {
        block_on(self.rdp.clear_clipboard()).expect("the transport takes it")
    }

    /// A key press, which is what makes a list that follows it a copy.
    fn press(&mut self) {
        block_on(self.rdp.send_key_down(0, 0x2E)).unwrap();
    }

    /// grd's init: its capabilities and Monitor Ready, our capabilities and
    /// empty list, and its OK to that list.
    fn init(&mut self) {
        self.server_sends(&GRD_CLIPRDR_CAPS);
        self.server_sends(&RDPECLIP_4_1_2);
        // Its clipboard has started, which the frontend shows (SC-10 of
        // docs/audit/2026-11-16-server-compatibility.md).
        assert_eq!(self.events(), [ClipboardEvent::Started]);
        assert_eq!(self.sent(), [OUR_CAPS.to_vec(), EMPTY_LIST.to_vec()]);
        self.server_sends(&RDPECLIP_4_1_6);
        assert!(self.events().is_empty());
        assert!(self.sent().is_empty());
    }

    /// A remote copy the way grd makes one after the user's key: the key,
    /// grd's list with text, its kinds reported as the person's copy, our
    /// OK and request, and `answer`.
    fn copy(&mut self, answer: &[u8]) -> Vec<ClipboardEvent> {
        self.press();
        self.server_sends(&list(&[1, 13]));
        assert_eq!(self.all_events(), [copied(&["text", "other"])]);
        assert_eq!(self.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
        self.server_sends(answer);
        self.events()
    }
}

// ── the bytes ──────────────────────────────────────────────────────────────

/// What this client sends at a server's Monitor Ready when the server set
/// CB_USE_LONG_FORMAT_NAMES: one 12-byte General set, version 2, flags 0x02
/// (the design's table, "The bytes this client sends").
const OUR_CAPS: [u8; 24] = [
    0x07, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x0c, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00,
];
/// The same when the server did not: flags 0.
const SHORT_CAPS: [u8; 24] = [
    0x07, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x0c, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
/// The first Format List, always empty.
const EMPTY_LIST: [u8; 8] = [0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
/// A Format List Response OK (MS-RDPECLIP 4.1.6).
const OK: [u8; 8] = RDPECLIP_4_1_6;
/// A Format Data Response FAIL (2.2.5.2, 3.1.5.4.3).
const DATA_FAIL: [u8; 8] = [0x05, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00];
/// The client's CHANNEL_DEF for the clipboard (MS-RDPBCGR 2.2.1.3.4.1):
/// `cliprdr`, lower case, options 0xC0A00000.
const CLIPRDR_DEF: [u8; 12] = [
    0x63, 0x6c, 0x69, 0x70, 0x72, 0x64, 0x72, 0x00, 0x00, 0x00, 0xa0, 0xc0,
];

/// CLIPRDR_HEADER (2.2.1) and `body`.
fn pdu(msg_type: u16, msg_flags: u16, body: &[u8]) -> Vec<u8> {
    let mut p = msg_type.to_le_bytes().to_vec();
    p.extend_from_slice(&msg_flags.to_le_bytes());
    p.extend_from_slice(&(body.len() as u32).to_le_bytes());
    p.extend_from_slice(body);
    p
}

/// A long-name Format List (2.2.3.1.2) of unnamed formats.
fn list(ids: &[u32]) -> Vec<u8> {
    let body: Vec<u8> = ids
        .iter()
        .flat_map(|id| [&id.to_le_bytes()[..], &[0, 0]].concat())
        .collect();
    pdu(0x0002, 0, &body)
}

/// `text` as CF_UNICODETEXT: UTF-16LE and a closing NUL.
fn unicode(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// A Format Data Response OK carrying `text` (2.2.5.2).
fn response(text: &str) -> Vec<u8> {
    pdu(0x0005, 0x0001, &unicode(text))
}

fn remote_text(events: &[ClipboardEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            ClipboardEvent::RemoteText(t) => Some(t.as_str().to_string()),
            _ => None,
        })
        .collect()
}

/// The report of a server list holding `kinds`, by name, that follows the
/// person's key or button within the copy-intent window
/// (docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 3).
fn copied(kinds: &[&str]) -> ClipboardEvent {
    let has = |kind| kinds.contains(&kind);
    ClipboardEvent::RemoteList {
        text: has("text"),
        image: has("image"),
        files: has("files"),
        other: has("other"),
        intent: true,
    }
}

fn not_copied(events: &[ClipboardEvent]) -> Vec<NotCopied> {
    events
        .iter()
        .filter_map(|e| match e {
            ClipboardEvent::NotCopied(n) => Some(*n),
            _ => None,
        })
        .collect()
}

/// One chunk from the server on `cliprdr`, CHANNEL_PDU_HEADER as given
/// (MS-RDPBCGR 2.2.6.1.1), for chains a test cuts by hand.
fn chunk(length: u32, flags: u32, data: &[u8]) -> Vec<u8> {
    let mut c = length.to_le_bytes().to_vec();
    c.extend_from_slice(&flags.to_le_bytes());
    c.extend_from_slice(data);
    remo_core::testing::mcs_indication(CLIPRDR_CHANNEL, &c)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

// ── the channel at login ───────────────────────────────────────────────────

/// FreeRDP's server opens a static channel by a case-sensitive name
/// (`libfreerdp/core/server.c`), and naming one makes grd open its
/// clipboard, so `cliprdr` goes out in lower case, with FreeRDP's options,
/// when the frontend asked for it and never otherwise.
#[test]
fn the_channel_is_named_only_when_asked() {
    let (server, transport) = Harness::new(&Script::default().complete());
    block_on(RdpSession::login(transport, &options())).unwrap();
    assert!(!contains(&server.sent().concat(), b"cliprdr"));

    for direction in [
        ClipboardDirection::Both,
        ClipboardDirection::ToRemote,
        ClipboardDirection::ToLocal,
    ] {
        let (server, transport) = Harness::new(&Script::with_clipboard(true).complete());
        let mut o = options();
        o.clipboard = Some(direction);
        block_on(RdpSession::login(transport, &o)).unwrap();
        assert!(
            contains(&server.sent().concat(), &CLIPRDR_DEF),
            "cliprdr's CHANNEL_DEF for {direction}"
        );
    }
}

/// A session that did not ask for the clipboard has no clipboard state: what
/// a server sends on an id it never named is not read as clipboard PDUs, and
/// nothing is answered.
#[test]
fn a_session_without_the_channel_reads_nothing_on_it() {
    // The login named two channels and the server sends on cliprdr's id
    // anyway; login joins only the ids that pair with what it named
    // (MS-RDPBCGR 2.2.1.4.4 pairs them by position, CL-21).
    let (server, transport) = Harness::new(&Script::with_nla().complete());
    let mut rdp = block_on(RdpSession::login(transport, &options())).unwrap();
    assert!(matches!(next(&mut rdp), Some(RdpEvent::Ready)));
    server.drain_sent();
    let mut s = Shared { rdp, server };
    s.server_sends(&GRD_CLIPRDR_CAPS);
    s.server_sends(&RDPECLIP_4_1_2);
    s.press();
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(s.offer("local"), ClipboardOffer::NoChannel);
    assert_eq!(s.clear(), ClipboardOffer::NoChannel);
    assert!(!s.rdp.set_clipboard_direction(ClipboardDirection::Both));
    assert!(!s.rdp.set_clipboard_controls(ClipboardControls::Keep));
    assert!(s.chunks().is_empty());
}

/// A server may assign fewer channels than were asked for (MS-RDPBCGR
/// 2.2.1.4.4). The session runs without a clipboard, and says so.
#[test]
fn a_server_that_assigns_no_clipboard_channel_is_said() {
    capture::install();
    // rdpsnd and drdynvc only, where the login named three.
    let script = Script {
        channels: Script::default().channels,
        ..Script::with_clipboard(true)
    };
    let (_, transport) = Harness::new(&script.complete());
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::Both);
    let mut rdp = block_on(RdpSession::login(transport, &o)).unwrap();
    assert_eq!(
        capture::warnings(),
        ["[client] the server assigned no cliprdr channel, the session has no clipboard"]
    );
    let text = ClipboardText::from("local".to_string());
    assert_eq!(
        block_on(rdp.share_clipboard_text(&text)).unwrap(),
        ClipboardOffer::NoChannel
    );
    assert_eq!(
        block_on(rdp.clear_clipboard()).unwrap(),
        ClipboardOffer::NoChannel
    );
    assert!(!rdp.set_clipboard_direction(ClipboardDirection::ToLocal));
    assert!(!rdp.set_clipboard_controls(ClipboardControls::Keep));
}

/// A login with the clipboard against a server that hands out `channels`
/// (and `msg_channel`), with this thread's log captured from the start.
fn given_ids(channels: Vec<u16>, msg_channel: Option<u16>) -> Shared {
    capture::install();
    let script = Script {
        channels,
        msg_channel,
        ..Script::with_clipboard(true)
    };
    let (server, transport) = Harness::new(&script.complete());
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::Both);
    let mut rdp = block_on(RdpSession::login(transport, &o)).unwrap();
    assert!(matches!(next(&mut rdp), Some(RdpEvent::Ready)));
    server.drain_sent();
    Shared { rdp, server }
}

fn in_use(id: u16, owner: &str) -> String {
    format!("[client] the server assigned cliprdr channel {id}, which is {owner}'s, the session has no clipboard")
}

/// MS-RDPBCGR 2.2.1.4.4 has the server name every channel's id, and nothing
/// there stops it naming the I/O channel's for `cliprdr`. The transport's
/// trace dumps print that channel's user data whole, so a clipboard on it
/// would put the text in a `trace` log: such an id is taken as none, with a
/// warning naming it, and no form of an offered text is in any record.
#[test]
fn a_clipboard_on_the_io_channels_id_is_refused() {
    let marker = "clipmarkerZ9";
    let mut s = given_ids(vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, IO_CHANNEL], None);
    for pdu in [&GRD_CLIPRDR_CAPS[..], &RDPECLIP_4_1_2, &RDPECLIP_4_1_6] {
        s.server.push(&static_channel(IO_CHANNEL, pdu));
    }
    s.events();
    let offered = s.offer(marker);
    s.server.push(&static_channel(IO_CHANNEL, &RDPECLIP_4_1_6));
    s.server.push(&static_channel(IO_CHANNEL, &RDPECLIP_4_4_1));
    s.events();

    let records = capture::records();
    assert!(
        records.iter().any(|(_, m)| m.starts_with("[TPKT] send")),
        "the dumps not captured: {records:?}"
    );
    for form in marker_forms(marker) {
        assert!(
            records.iter().all(|(_, m)| !m.contains(&form)),
            "{form:?} logged"
        );
    }
    assert_eq!(offered, ClipboardOffer::NoChannel);
    assert!(
        capture::warnings().contains(&in_use(IO_CHANNEL, "the I/O channel")),
        "{:?}",
        capture::warnings()
    );
}

/// `0xFFFF` is not a channel at all: `McsClient::recv_data` hands it for a
/// fast-path PDU, which `recv_event` reads before any channel, so a
/// clipboard given it would never read a PDU and never be ready. It leaked
/// nothing, but failed silently; it is refused, with the same warning.
#[test]
fn a_clipboard_on_the_fast_path_marker_is_refused() {
    let mut s = given_ids(vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, 0xFFFF], None);
    s.events();
    assert_eq!(s.offer("clipmarkerZ9"), ClipboardOffer::NoChannel);
    assert!(
        capture::warnings().contains(&in_use(0xFFFF, "the fast-path marker")),
        "{:?}",
        capture::warnings()
    );
}

/// Any other id the session already reads as a channel of its own is
/// refused the same way: `recv_event` reads an id as one channel, so a
/// clipboard sharing it would miss that channel's PDUs or take them.
#[test]
fn a_clipboard_on_an_id_in_use_is_refused() {
    for (channels, msg_channel, id, owner) in [
        (
            vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, USER_CHANNEL],
            None,
            USER_CHANNEL,
            "the user channel",
        ),
        (
            vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, MSG_CHANNEL],
            Some(MSG_CHANNEL),
            MSG_CHANNEL,
            "the message channel",
        ),
        (
            vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, RDPSND_CHANNEL],
            None,
            RDPSND_CHANNEL,
            "rdpsnd",
        ),
        (
            vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, DRDYNVC_CHANNEL],
            None,
            DRDYNVC_CHANNEL,
            "drdynvc",
        ),
    ] {
        let mut s = given_ids(channels, msg_channel);
        assert_eq!(s.offer("local"), ClipboardOffer::NoChannel, "{owner}");
        assert!(!s.rdp.set_clipboard_direction(ClipboardDirection::ToLocal));
        assert!(!s.rdp.set_clipboard_controls(ClipboardControls::Keep));
        assert_eq!(capture::warnings(), [in_use(id, owner)]);
    }
}

/// Whether a session has the clipboard channel is what its login got, not
/// what it asked for: a frontend that shows the clipboard as shared must
/// not do so for a channel the server gave none of, or gave an id login
/// refused, and a session that asked for none has none.
#[test]
fn has_clipboard_says_whether_the_login_got_the_channel() {
    assert!(
        both().rdp.has_clipboard(),
        "asked, and given CLIPRDR_CHANNEL"
    );

    let (_, transport) = Harness::new(&Script::with_nla().complete());
    let rdp = block_on(RdpSession::login(transport, &options())).unwrap();
    assert!(!rdp.has_clipboard(), "not asked");

    let refused = [
        vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL],
        vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, IO_CHANNEL],
        vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, USER_CHANNEL],
        vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, RDPSND_CHANNEL],
        vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, DRDYNVC_CHANNEL],
        vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, 0xFFFF],
    ];
    for channels in refused {
        let what = format!("{channels:?}");
        let s = given_ids(channels, None);
        assert!(!s.rdp.has_clipboard(), "asked, and given {what}");
    }
    let s = given_ids(
        vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, MSG_CHANNEL],
        Some(MSG_CHANNEL),
    );
    assert!(
        !s.rdp.has_clipboard(),
        "asked, and given the message channel's id"
    );
}

/// `follow()` builds a redirected login from this one, and the clipboard's
/// settings and the clock go with it, so the user's session behind grd's
/// handover shares the clipboard as the greeter's did.
#[test]
fn follow_keeps_the_clipboard_settings_and_the_clock() {
    let clock = FakeClock::default().clock();
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::ToRemote);
    o.clipboard_controls = ClipboardControls::Keep;
    o.clock = Some(clock.clone());
    let next = o.follow(&ServerRedirection::default());
    assert_eq!(next.clipboard, Some(ClipboardDirection::ToRemote));
    assert_eq!(next.clipboard_controls, ClipboardControls::Keep);
    assert!(Rc::ptr_eq(next.clock.as_ref().unwrap(), &clock));
    assert!(!next.clipboard_images);
    o.clipboard_images = true;
    assert!(o.follow(&ServerRedirection::default()).clipboard_images);

    let o = options();
    assert_eq!(o.clipboard, None, "off by default");
    assert_eq!(o.clipboard_controls, ClipboardControls::Strip);
    assert!(!o.clipboard_images, "images off by default");
    assert!(o.clock.is_none());
}

// ── the init ───────────────────────────────────────────────────────────────

/// MS-RDPECLIP 3.2.5.1.2: the capabilities, then a Format List that is
/// always empty, each one chunk flagged 0x13 (FIRST, LAST and SHOW_PROTOCOL,
/// as FreeRDP's client sends a channel whose options carry SHOW_PROTOCOL).
#[test]
fn monitor_ready_gives_the_capabilities_then_the_empty_list_in_a_chunk_each() {
    let s = both();
    s.server_sends(&GRD_CLIPRDR_CAPS);
    s.server_sends(&RDPECLIP_4_1_2);
    let mut s = s;
    assert_eq!(s.events(), [ClipboardEvent::Started]);
    assert_eq!(
        s.chunks(),
        [
            SentChunk {
                length: 24,
                flags: 0x13,
                data: OUR_CAPS.to_vec(),
            },
            SentChunk {
                length: 8,
                flags: 0x13,
                data: EMPTY_LIST.to_vec(),
            },
        ]
    );
}

/// A server that sends no capabilities has the default set, without long
/// names (2.2.2.1.1.1), and gets flags 0.
#[test]
fn a_server_without_long_names_gets_flags_0() {
    let mut s = both();
    s.server_sends(&RDPECLIP_4_1_2);
    assert_eq!(s.events(), [ClipboardEvent::Started]);
    assert_eq!(s.sent(), [SHORT_CAPS.to_vec(), EMPTY_LIST.to_vec()]);
}

// ── the pull list and copy intent ─────────────────────────────────────────

/// A list a server sends before it answers our empty first list is the
/// remote clipboard as it stood at connect, and it is answered OK and never
/// fetched, even with a key press in between. grd does not send that order
/// (spike A: its OK comes first; its order is the next test). The same list
/// after the answer and a press is the user's copy, fetched with 4.4.1's
/// bytes.
#[test]
fn a_list_before_the_answer_to_the_empty_list_is_not_fetched() {
    let mut s = both();
    s.server_sends(&GRD_CLIPRDR_CAPS);
    s.server_sends(&RDPECLIP_4_1_2);
    assert_eq!(s.events(), [ClipboardEvent::Started]);
    s.sent();
    s.press();
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec()]);

    s.server_sends(&OK);
    assert!(s.events().is_empty());
    s.press();
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
    s.server_sends(&RDPECLIP_4_4_2);
    assert_eq!(remote_text(&s.events()), ["hello world"]);

    // A list with no CF_UNICODETEXT is a copy with no text.
    s.press();
    s.server_sends(&list(&[1, 0xC0FF]));
    assert_eq!(not_copied(&s.events()), [NotCopied::NoText]);
    assert_eq!(s.sent(), [OK.to_vec()]);
}

/// Every server list the session answers OK reaches the frontend through
/// `recv_event` as the kinds it lists and whether it is the person's copy
/// (docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 3): grd's
/// list for the clipboard at connect, which follows no key and is not
/// fetched, and a copy after a key, which is, its report ahead of its text.
#[test]
fn every_list_answered_ok_reaches_the_frontend_as_its_kinds() {
    let mut s = both();
    s.init();
    s.server_sends(&list(&[1, 1, 13, 13]));
    assert_eq!(
        s.all_events(),
        [ClipboardEvent::RemoteList {
            text: true,
            image: false,
            files: false,
            other: true,
            intent: false,
        }]
    );
    assert_eq!(s.sent(), [OK.to_vec()]);

    s.press();
    s.server_sends(&list(&[13]));
    s.server_sends(&RDPECLIP_4_4_2);
    assert_eq!(
        s.all_events(),
        [
            ClipboardEvent::RemoteList {
                text: true,
                image: false,
                files: false,
                other: false,
                intent: true,
            },
            ClipboardEvent::RemoteText(ClipboardText::from("hello world".to_string())),
        ]
    );
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
}

/// grd's measured order (spike A): capabilities and Monitor Ready, its OK
/// to our empty list 2 ms after them, and 11 ms later its list for the
/// remote clipboard's current owner (`1, 1, 13, 13` for Firefox). Nothing
/// went out after the answer, so the list is answered and not fetched: copy
/// intent is what keeps it out, since `answered` already holds. A key the
/// user sends between the OK and the list makes it the user's copy, and it
/// is fetched; that gap is what the rule leaves open against grd, as the
/// design states (the review's protocol-2).
#[test]
fn in_grds_order_the_pull_list_is_kept_out_by_copy_intent_alone() {
    for (key, fetched) in [(false, false), (true, true)] {
        let clock = FakeClock::default();
        let mut s = sharing(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            Some(clock.clock()),
        );
        s.server_sends(&GRD_CLIPRDR_CAPS);
        s.server_sends(&RDPECLIP_4_1_2);
        assert_eq!(s.events(), [ClipboardEvent::Started]);
        assert_eq!(s.sent(), [OUR_CAPS.to_vec(), EMPTY_LIST.to_vec()]);
        clock.at(2);
        s.server_sends(&OK);
        assert!(s.events().is_empty());
        if key {
            clock.at(7);
            s.press();
        }
        clock.at(13);
        s.server_sends(&list(&[1, 1, 13, 13]));
        assert!(s.events().is_empty());
        let expected = if fetched {
            vec![OK.to_vec(), RDPECLIP_4_4_1.to_vec()]
        } else {
            vec![OK.to_vec()]
        };
        assert_eq!(
            s.sent(),
            expected,
            "a key between the OK and the list: {key}"
        );
    }
}

/// A character from a phone's keyboard (`send_unicode_key`) is a key event
/// for copy intent as a key is (docs/design/2026-10-20-phone-step-3.md).
#[test]
fn a_character_typed_is_copy_intent_as_a_key_is() {
    let clock = FakeClock::default();
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::Both);
    o.clock = Some(clock.clock());
    let script = Script {
        unicode_input: true,
        ..Script::with_clipboard(true)
    };
    let (server, transport) = Harness::new(&script.complete());
    let mut rdp = block_on(RdpSession::login(transport, &o)).expect("the scripted login");
    assert!(matches!(next(&mut rdp), Some(RdpEvent::Ready)));
    server.drain_sent();
    let mut s = Shared { rdp, server };
    s.init();
    clock.at(10_000);
    assert!(block_on(s.rdp.send_unicode_key(0x0063, true)).unwrap());
    clock.at(11_000);
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
}

/// A second Monitor Ready starts the init over, so the list that answers the
/// second empty list is not fetched either, a press before it
/// notwithstanding.
#[test]
fn a_second_monitor_ready_starts_the_init_over() {
    let mut s = both();
    s.init();
    s.press();
    s.server_sends(&RDPECLIP_4_1_2);
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OUR_CAPS.to_vec(), EMPTY_LIST.to_vec()]);
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec()]);
}

/// Decision 8: a list is the user's copy only within 2 s of a key or button
/// event the session sent, by the frontend's clock. A key release counts as a
/// press does, and so does a mouse button; a mouse move, a wheel either way
/// and a lock-key sync do not. The sync matters most: a frontend sends one
/// when its window gains the focus, and counted, it would have the remote's
/// clipboard written here whenever it changed just after the user came back.
#[test]
fn copy_intent_follows_the_frontends_clock() {
    let clock = FakeClock::default();
    let mut s = sharing(
        ClipboardDirection::Both,
        ClipboardControls::Strip,
        Some(clock.clock()),
    );
    s.init();

    clock.at(10_000);
    s.press();
    clock.at(11_000);
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(
        s.sent(),
        [OK.to_vec(), RDPECLIP_4_4_1.to_vec()],
        "1 s after"
    );
    s.server_sends(&response("one"));
    assert_eq!(remote_text(&s.events()), ["one"]);

    clock.at(20_000);
    s.press();
    clock.at(23_000);
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec()], "3 s after is no copy");

    clock.at(30_000);
    block_on(s.rdp.send_key_up(0, 0x2E)).unwrap();
    clock.at(31_000);
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(
        s.sent(),
        [OK.to_vec(), RDPECLIP_4_4_1.to_vec()],
        "a release"
    );
    s.server_sends(&response("two"));
    assert_eq!(remote_text(&s.events()), ["two"]);

    clock.at(40_000);
    block_on(s.rdp.send_mouse_move(10, 10)).unwrap();
    block_on(s.rdp.send_mouse_wheel(-120)).unwrap();
    block_on(s.rdp.send_mouse_hwheel(120)).unwrap();
    block_on(s.rdp.send_sync(0)).unwrap();
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(
        s.sent(),
        [OK.to_vec()],
        "a move, the wheels and a sync are no copy"
    );

    block_on(s.rdp.send_mouse_button(1, true, 10, 10)).unwrap();
    clock.at(41_000);
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()], "a click");
}

/// Without a clock nothing can be timed, and any key since the server's
/// answer counts.
#[test]
fn without_a_clock_any_key_since_the_answer_counts() {
    let mut s = both();
    s.init();
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec()]);
    s.press();
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
}

// ── remote to local ───────────────────────────────────────────────────────

#[test]
fn the_specs_response_is_the_remote_text() {
    let mut s = both();
    s.init();
    assert_eq!(remote_text(&s.copy(&RDPECLIP_4_4_2)), ["hello world"]);
}

#[test]
fn a_failed_response_is_failed() {
    let mut s = both();
    s.init();
    assert_eq!(not_copied(&s.copy(&DATA_FAIL)), [NotCopied::Failed]);
}

/// The clipboard's own line for a copy past its cap, which names the size of
/// the data against the text cap, as `NotCopied::TooLarge` does.
fn past_the_cap(bytes: usize) -> String {
    format!(
        "[cliprdr] remote clipboard text of {bytes} bytes is past the \
         {DEFAULT_CLIPBOARD_TEXT_BYTES}-byte cap, not copied"
    )
}

/// A remote copy larger than a message on the channel may hold, as grd
/// sends it, in 16,256-byte chunks: dropped at its first chunk, reported
/// with the size of its data, one warning for the whole chain, the
/// clipboard's own, and the channel reads the next message.
#[test]
fn a_response_over_the_cap_is_too_large_and_one_warning() {
    capture::install();
    let mut s = both();
    s.init();
    s.press();
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    s.sent();
    let data = vec![0x41; TEXT_MESSAGE_LEN - 8 + 2];
    let big = pdu(0x0005, 0x0001, &data);
    s.server.push(&server_chunks(CLIPRDR_CHANNEL, &big, 16_256));
    assert_eq!(
        not_copied(&s.events()),
        [NotCopied::TooLarge { bytes: data.len() }]
    );
    assert_eq!(capture::warnings(), [past_the_cap(data.len())]);
    assert_eq!(remote_text(&s.copy(&response("next"))), ["next"]);
}

/// With no request in flight, a chain over the cap is still one warning,
/// the same line, and nothing for the frontend.
#[test]
fn a_chain_over_the_cap_with_no_request_is_one_warning() {
    capture::install();
    let mut s = both();
    s.init();
    let data = vec![0x41; MAX_CLIPRDR_MESSAGE_LEN];
    let big = pdu(0x0005, 0x0001, &data);
    s.server.push(&server_chunks(CLIPRDR_CHANNEL, &big, 16_256));
    assert!(s.events().is_empty());
    assert_eq!(capture::warnings(), [past_the_cap(data.len())]);
}

/// One UTF-16 unit past the text cap is within the reassembly's, which
/// leaves room for the header and product note <1>'s four bytes: read, and
/// refused by its dataLen.
#[test]
fn a_response_just_past_the_text_cap_is_too_large() {
    let mut s = both();
    s.init();
    let data = vec![0x41; DEFAULT_CLIPBOARD_TEXT_BYTES + 2];
    let answer = pdu(0x0005, 0x0001, &data);
    assert!(answer.len() <= TEXT_MESSAGE_LEN);
    s.press();
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    s.sent();
    s.server
        .push(&server_chunks(CLIPRDR_CHANNEL, &answer, 16_256));
    assert_eq!(
        not_copied(&s.events()),
        [NotCopied::TooLarge {
            bytes: DEFAULT_CLIPBOARD_TEXT_BYTES + 2
        }]
    );
}

// ── answers that never come ───────────────────────────────────────────────

#[test]
fn a_short_response_is_failed_and_the_next_list_is_fetched() {
    let mut s = both();
    s.init();
    let answer = response("cut short");
    assert_eq!(
        not_copied(&s.copy(&answer[..answer.len() - 4])),
        [NotCopied::Failed]
    );
    assert_eq!(remote_text(&s.copy(&response("next"))), ["next"]);
}

/// A response chain that ends without its message ends the request, however
/// it ends: cut by a new FIRST, run past the length its FIRST announced, or
/// ended by a LAST short of it.
#[test]
fn a_response_chain_that_ends_without_its_message_is_failed() {
    let answer = response("a longer remote text");
    let total = answer.len() as u32;
    let first = chunk(total, 0x01, &answer[..16]);
    for (name, rest) in [
        ("cut by a new FIRST", chunk(8, 0x03, &pdu(0x4242, 0, &[]))),
        ("run past its length", chunk(total, 0x00, &[0x41; 64])),
        ("a LAST short of it", chunk(total, 0x02, &answer[16..24])),
    ] {
        let mut s = both();
        s.init();
        s.press();
        s.server_sends(&list(&[13]));
        assert!(s.events().is_empty());
        s.sent();
        s.server.push(&first);
        s.server.push(&rest);
        assert_eq!(not_copied(&s.events()), [NotCopied::Failed], "{name}");
    }
}

/// A chain lost on the way is settled before the message whose FIRST cut
/// it, since that is the order they came in: the lost chain was the answer
/// to the request in flight, and what cut it is read against the request
/// gone. A list with text after a press is then a copy like any other, and
/// is fetched once the request is failed; a whole response answers nothing,
/// its request being the one lost, and the cut's warning is the one line
/// for what the server did.
#[test]
fn a_lost_chain_is_settled_before_the_message_that_cut_it() {
    let answer = response("a longer remote text");
    let first = chunk(answer.len() as u32, 0x01, &answer[..16]);
    let requested = || {
        let mut s = both();
        s.init();
        s.press();
        s.server_sends(&list(&[13]));
        assert!(s.events().is_empty());
        s.sent();
        s.server.push(&first);
        s
    };

    let mut s = requested();
    s.press();
    let listed = list(&[13]);
    s.server.push(&chunk(listed.len() as u32, 0x03, &listed));
    assert_eq!(not_copied(&s.events()), [NotCopied::Failed], "a list");
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);

    capture::install();
    let mut s = requested();
    let whole = response("a whole answer");
    s.server.push(&chunk(whole.len() as u32, 0x03, &whole));
    let events = s.events();
    assert_eq!(not_copied(&events), [NotCopied::Failed], "a response");
    assert!(remote_text(&events).is_empty());
    assert_eq!(
        capture::warnings(),
        ["[cliprdr] a FIRST came before the LAST of a 50-byte chain, 16 bytes in, which is dropped"]
    );
}

/// What cut a chain came before the request the loss sends, so it is not
/// that request's answer: a second copy's list waits behind the first
/// request, the first answer's chain is cut by the start of another
/// message, the loss ends the first request and sends the second's, and
/// the message that cut it, whole in the same chunk, dropped over the cap
/// at its FIRST, or arriving in chunks, is still read after that request
/// went. Only a server that breaks its own chains does this; grd does not.
#[test]
fn what_cut_an_answer_is_not_the_answer_to_the_request_its_loss_sends() {
    let older = response("a longer remote text");
    let first = chunk(older.len() as u32, 0x01, &older[..16]);
    let cutting = response("what cut the answer");
    let second_waiting = || {
        let mut s = both();
        s.init();
        s.press();
        s.server_sends(&list(&[13]));
        assert!(s.events().is_empty());
        s.sent();
        s.press();
        s.server_sends(&list(&[13]));
        assert!(s.events().is_empty());
        assert_eq!(s.sent(), [OK.to_vec()]);
        s.server.push(&first);
        assert!(s.events().is_empty());
        s
    };
    let cut_sends_the_second_request = |s: &mut Shared| {
        let events = s.events();
        assert!(
            remote_text(&events).is_empty(),
            "{:?}",
            remote_text(&events)
        );
        assert!(not_copied(&events).is_empty(), "{:?}", not_copied(&events));
        assert_eq!(s.sent(), [RDPECLIP_4_4_1.to_vec()], "the second request");
    };
    let answers_the_second = |s: &mut Shared| {
        s.server_sends(&response("the second copy"));
        assert_eq!(remote_text(&s.events()), ["the second copy"]);
    };

    let mut s = second_waiting();
    s.server.push(&chunk(cutting.len() as u32, 0x03, &cutting));
    cut_sends_the_second_request(&mut s);
    answers_the_second(&mut s);

    let mut s = second_waiting();
    s.server
        .push(&chunk(TEXT_MESSAGE_LEN as u32 + 1, 0x01, &cutting));
    cut_sends_the_second_request(&mut s);
    answers_the_second(&mut s);

    let mut s = second_waiting();
    s.server
        .push(&chunk(cutting.len() as u32, 0x01, &cutting[..16]));
    cut_sends_the_second_request(&mut s);
    s.server
        .push(&chunk(cutting.len() as u32, 0x02, &cutting[16..]));
    let events = s.events();
    assert!(events.is_empty(), "{:?}", remote_text(&events));
    assert!(s.sent().is_empty());
    answers_the_second(&mut s);
}

/// What a cut began answers no request sent after it, even once the request
/// its loss sent has been abandoned while it arrived: it is not taken for
/// that request's owed answer, which comes after it and is then not taken
/// for a third copy's.
#[test]
fn what_cut_an_answer_is_not_the_answer_owed_to_the_next_request() {
    let clock = FakeClock::default();
    let mut s = sharing(
        ClipboardDirection::Both,
        ClipboardControls::Strip,
        Some(clock.clock()),
    );
    s.init();
    clock.at(1_000);
    s.press();
    clock.at(1_020);
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    s.sent();
    clock.at(1_030);
    s.press();
    clock.at(1_050);
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec()]);
    let older = response("a longer remote text");
    clock.at(1_100);
    s.server
        .push(&chunk(older.len() as u32, 0x01, &older[..16]));
    let cutting = response("what cut the answer");
    clock.at(1_200);
    s.server
        .push(&chunk(cutting.len() as u32, 0x01, &cutting[..16]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [RDPECLIP_4_4_1.to_vec()], "the second request");

    assert_eq!(
        not_copied(&s.desktop_frame_at(&clock, 6_201)),
        [NotCopied::Failed],
        "the second request, abandoned"
    );
    clock.at(6_300);
    s.server
        .push(&chunk(cutting.len() as u32, 0x02, &cutting[16..]));
    assert!(s.events().is_empty());
    clock.at(6_400);
    s.press();
    clock.at(6_450);
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
    clock.at(6_500);
    s.server_sends(&response("the second copy"));
    let events = s.events();
    assert!(
        events.is_empty(),
        "the second request's owed answer was taken for the third's: {:?}",
        remote_text(&events)
    );
    clock.at(6_600);
    s.server_sends(&response("the third copy"));
    assert_eq!(remote_text(&s.events()), ["the third copy"]);
}

/// grd starts an answer within about 4 s unless its clipboard is off or its
/// cliprdr thread has ended, so a request with nothing on the channel for
/// 5 s is abandoned: one warning, `Failed`, and the next list's request goes
/// at once. The handler looks at the time before it reads anything on the
/// channel but an answer, so the abandonment comes out ahead of the list
/// that follows it.
#[test]
fn a_request_unanswered_for_5_s_is_abandoned() {
    capture::install();
    let clock = FakeClock::default();
    let mut s = sharing(
        ClipboardDirection::Both,
        ClipboardControls::Strip,
        Some(clock.clock()),
    );
    s.init();
    s.press();
    clock.at(100);
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    s.sent();

    clock.at(5_000);
    s.press();
    clock.at(6_000);
    s.server_sends(&list(&[13]));
    assert_eq!(not_copied(&s.events()), [NotCopied::Failed]);
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
    assert_eq!(
        capture::warnings(),
        ["[cliprdr] nothing arrived on the channel for 5 s while a request waited; abandoned"]
    );

    // With no list to read, a read of anything else reports it all the
    // same, and nothing before a read does: what waits to be read may be
    // the answer (protocol-1).
    clock.at(12_000);
    assert!(s.events().is_empty(), "nothing read");
    assert_eq!(
        not_copied(&s.desktop_frame_at(&clock, 12_000)),
        [NotCopied::Failed]
    );
    assert_eq!(capture::warnings().len(), 1, "later ones are not warnings");
}

/// `answer` as grd sends a message too long for one chunk: in chunks of
/// 16,256 bytes (spike A), one frame each, so that a test can space them out.
fn in_grd_chunks(answer: &[u8]) -> Vec<Vec<u8>> {
    let mut stream = &server_chunks(CLIPRDR_CHANNEL, answer, 16_256)[..];
    let mut frames = Vec::new();
    while !stream.is_empty() {
        // TPKT (RFC 1006 section 6): the frame's length, big-endian, at
        // bytes 2 and 3.
        let len = usize::from(u16::from_be_bytes([stream[2], stream[3]]));
        frames.push(stream[..len].to_vec());
        stream = &stream[len..];
    }
    frames
}

impl Shared {
    /// A frame of the desktop at `ms`, which the session reads as it reads
    /// every other: what a streaming session does many times a second.
    fn desktop_frame_at(&mut self, clock: &FakeClock, ms: u64) -> Vec<ClipboardEvent> {
        clock.at(ms);
        self.server.push(&fastpath_bitmap());
        self.events()
    }
}

/// The request timeout is for an answer that is not coming, not for one
/// that takes long to arrive. The audit's case (protocol-1): spike A's
/// 100 kB copy came as 13 chunks of 16,256 bytes, here 450 ms apart with
/// the desktop's frames between them, so that the last lands 5.4 s after
/// the first. Every chunk restarts the wait, the copy is delivered whole,
/// and nothing on the way says it failed.
#[test]
fn an_answer_still_arriving_after_5_s_is_delivered() {
    capture::install();
    let clock = FakeClock::default();
    let mut s = sharing(
        ClipboardDirection::Both,
        ClipboardControls::Strip,
        Some(clock.clock()),
    );
    s.init();
    clock.at(1_000);
    s.press();
    clock.at(1_020);
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);

    let text = "x".repeat(100_000);
    let answer = response(&text);
    assert_eq!(answer.len(), 200_010);
    let chunks = in_grd_chunks(&answer);
    assert_eq!(chunks.len(), 13);
    let mut events = Vec::new();
    for (i, chunk) in chunks.iter().enumerate() {
        let at = 1_100 + 450 * i as u64;
        for ago in [300, 150] {
            events.extend(s.desktop_frame_at(&clock, at - ago));
        }
        clock.at(at);
        s.server.push(chunk);
        events.extend(s.events());
    }
    // Not assert_eq!, which would print a hundred thousand characters.
    assert!(
        remote_text(&events) == [text],
        "the copy is delivered whole: {:?}",
        not_copied(&events)
    );
    assert!(not_copied(&events).is_empty());
    assert!(capture::warnings().is_empty(), "{:?}", capture::warnings());
}

/// The verifier's worse case (protocol-1): a second copy's list waits
/// behind the first request while the first answer is still arriving, and
/// the first answer ends more than 5 s after its request. It is the remote
/// clipboard as it stood before the second copy, and is dropped; the second
/// copy's request goes once it has ended, and only that request's answer is
/// delivered. Taken for the second copy's, the older text would be written
/// over the local clipboard, the stale write the offer and fetch rules are
/// there to prevent.
#[test]
fn an_older_answer_ending_after_5_s_is_never_the_newer_copys() {
    let clock = FakeClock::default();
    let mut s = sharing(
        ClipboardDirection::Both,
        ClipboardControls::Strip,
        Some(clock.clock()),
    );
    s.init();
    clock.at(1_000);
    s.press();
    clock.at(1_020);
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
    clock.at(1_030);
    s.press();
    clock.at(1_050);
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec()], "the second waits behind the first");

    let older = "o".repeat(40_000);
    let chunks = in_grd_chunks(&response(&older));
    assert_eq!(chunks.len(), 5);
    let mut events = Vec::new();
    for (i, chunk) in chunks.iter().enumerate() {
        let at = 4_000 + 750 * i as u64;
        events.extend(s.desktop_frame_at(&clock, at - 100));
        clock.at(at);
        s.server.push(chunk);
        events.extend(s.events());
    }
    assert!(
        !remote_text(&events).contains(&older),
        "the older answer was delivered as the newer copy's"
    );
    assert!(events.is_empty(), "{:?}", not_copied(&events));
    assert_eq!(
        s.sent(),
        [RDPECLIP_4_4_1.to_vec()],
        "the second copy's request, once the first answer ended"
    );
    clock.at(7_100);
    s.server_sends(&response("the newer copy"));
    assert_eq!(remote_text(&s.events()), ["the newer copy"]);
}

/// Measured without progress, a request still expires when its answer
/// stops coming: a server whose cliprdr thread ends halfway through a
/// message sends nothing more on the channel, and 5 s after its last chunk,
/// with the desktop's frames going on, the request is abandoned.
#[test]
fn an_answer_that_stops_halfway_is_abandoned_5_s_after_its_last_chunk() {
    capture::install();
    let clock = FakeClock::default();
    let mut s = sharing(
        ClipboardDirection::Both,
        ClipboardControls::Strip,
        Some(clock.clock()),
    );
    s.init();
    clock.at(1_000);
    s.press();
    clock.at(1_020);
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    s.sent();

    let chunks = in_grd_chunks(&response(&"h".repeat(40_000)));
    for (i, chunk) in chunks.iter().take(3).enumerate() {
        clock.at(1_100 + 1_000 * i as u64);
        s.server.push(chunk);
        assert!(s.events().is_empty());
    }
    // The last chunk came at 3,100.
    assert!(s.desktop_frame_at(&clock, 8_100).is_empty(), "5 s exactly");
    assert_eq!(
        not_copied(&s.desktop_frame_at(&clock, 8_101)),
        [NotCopied::Failed]
    );
    assert_eq!(
        capture::warnings(),
        ["[cliprdr] nothing arrived on the channel for 5 s while a request waited; abandoned"]
    );
}

/// The answer is matched to its request however late it is read, before the
/// time is looked at: the timeout is for an answer that is not coming, and
/// this one came (protocol-1). A whole answer read 5,001 ms after its
/// request, with nothing on the channel between, is the copy, and nothing
/// says the request was abandoned.
#[test]
fn a_whole_answer_read_past_5_s_is_the_copy() {
    capture::install();
    let clock = FakeClock::default();
    let mut s = sharing(
        ClipboardDirection::Both,
        ClipboardControls::Strip,
        Some(clock.clock()),
    );
    s.init();
    clock.at(1_000);
    s.press();
    clock.at(1_020);
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    s.sent();
    clock.at(6_021);
    s.server_sends(&response("late but whole"));
    assert_eq!(remote_text(&s.events()), ["late but whole"]);
    assert!(capture::warnings().is_empty(), "{:?}", capture::warnings());
}

/// The rest of an answer dropped over the cap is skipped as it comes, and
/// each chunk of it starts the wait again for the request its drop sent:
/// the channel is still delivering, and grd sends that request's answer
/// only after it. Here the rest takes 6.5 s, with the desktop's frames
/// between its chunks, and the second copy's answer after it is delivered.
#[test]
fn the_rest_of_a_dropped_answer_keeps_the_next_request_waiting() {
    let clock = FakeClock::default();
    let mut s = sharing(
        ClipboardDirection::Both,
        ClipboardControls::Strip,
        Some(clock.clock()),
    );
    s.init();
    clock.at(1_000);
    s.press();
    clock.at(1_020);
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
    clock.at(1_030);
    s.press();
    clock.at(1_050);
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec()], "the second waits behind the first");

    let data = vec![0x41; TEXT_MESSAGE_LEN - 8 + 2];
    let chunks = in_grd_chunks(&pdu(0x0005, 0x0001, &data));
    assert!(chunks.len() > 60);
    let mut events = Vec::new();
    for (i, c) in chunks.iter().enumerate() {
        let at = 2_000 + 100 * i as u64;
        clock.at(at);
        s.server.push(c);
        events.extend(s.events());
        if i == 0 {
            assert_eq!(s.sent(), [RDPECLIP_4_4_1.to_vec()], "the second request");
        }
        events.extend(s.desktop_frame_at(&clock, at + 50));
    }
    assert!(events.is_empty(), "{:?}", not_copied(&events));
    clock.at(2_000 + 100 * chunks.len() as u64);
    s.server_sends(&response("the newer copy"));
    assert_eq!(remote_text(&s.events()), ["the newer copy"]);
}

/// A key or button the session sends, and an offer, look at the time as a
/// read does, so a request abandoned while nothing is read is reported
/// then: a frontend hears `Failed` at the user's next key, and an offer
/// made past the wait reports the abandonment rather than make the fetch
/// stale and let it end in silence.
#[test]
fn a_key_or_an_offer_past_the_wait_reports_the_abandonment() {
    let requested = |clock: &FakeClock| {
        let mut s = sharing(
            ClipboardDirection::Both,
            ClipboardControls::Strip,
            Some(clock.clock()),
        );
        s.init();
        clock.at(1_000);
        s.press();
        clock.at(1_020);
        s.server_sends(&list(&[1, 13]));
        assert!(s.events().is_empty());
        s.sent();
        s
    };

    let clock = FakeClock::default();
    let mut s = requested(&clock);
    clock.at(6_020);
    s.press();
    assert!(s.events().is_empty(), "5 s exactly");
    clock.at(6_021);
    s.press();
    assert_eq!(not_copied(&s.events()), [NotCopied::Failed], "a key");

    let clock = FakeClock::default();
    let mut s = requested(&clock);
    clock.at(6_021);
    assert_eq!(s.offer("local text"), ClipboardOffer::Sent);
    assert_eq!(not_copied(&s.events()), [NotCopied::Failed], "an offer");
    assert_eq!(s.sent(), [LONG_OFFER.to_vec()]);
}

/// The verifier's worse case with the link stalling: the first answer stops
/// for more than 5 s halfway through, so its request is abandoned and the
/// second copy's request goes while the first answer's chain is still open.
/// grd serialises its answers, so the rest of the first answer comes before
/// the second's, and 2.2.5.2 carries no request id to tell them apart: what
/// completes a chain that was open when a request went began before that
/// request, and is never its answer. Taken for it, the remote clipboard as
/// it stood before the second copy would be written over the local one, and
/// the second copy's own answer ignored.
#[test]
fn an_older_answer_that_stalls_past_the_wait_is_never_the_newer_copys() {
    let clock = FakeClock::default();
    let mut s = sharing(
        ClipboardDirection::Both,
        ClipboardControls::Strip,
        Some(clock.clock()),
    );
    s.init();
    clock.at(1_000);
    s.press();
    clock.at(1_020);
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
    clock.at(1_030);
    s.press();
    clock.at(1_050);
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec()], "the second waits behind the first");

    let older = "o".repeat(40_000);
    let chunks = in_grd_chunks(&response(&older));
    assert_eq!(chunks.len(), 5);
    let mut events = Vec::new();
    for (i, chunk) in chunks.iter().take(2).enumerate() {
        clock.at(2_000 + 500 * i as u64);
        s.server.push(chunk);
        events.extend(s.events());
    }
    // The link stalls after the chunk at 2,500; the desktop goes on.
    events.extend(s.desktop_frame_at(&clock, 7_500));
    assert!(s.sent().is_empty(), "5 s exactly");
    events.extend(s.desktop_frame_at(&clock, 7_501));
    assert_eq!(
        s.sent(),
        [RDPECLIP_4_4_1.to_vec()],
        "the second copy's request, once the first is abandoned"
    );
    for (i, chunk) in chunks.iter().enumerate().skip(2) {
        clock.at(8_000 + 500 * i as u64);
        s.server.push(chunk);
        events.extend(s.events());
    }
    assert!(
        !remote_text(&events).contains(&older),
        "the older answer was delivered as the newer copy's"
    );
    assert!(events.is_empty(), "{:?}", not_copied(&events));
    clock.at(10_000);
    s.server_sends(&response("the newer copy"));
    assert_eq!(remote_text(&s.events()), ["the newer copy"]);
}

/// An abandoned request is still owed its answer (the protocol-1 review's
/// residual): grd answers every request in order, and a session reading
/// behind the stream can abandon one whose answer grd began just short of
/// its own 4 s, with nothing of it read yet. A second copy's list waiting
/// then gets its request at the abandonment, and the first answer, when it
/// comes, is the first request's, not the second's: taken for the second's,
/// the remote clipboard as it stood before the second copy would be written
/// over the local one.
#[test]
fn an_older_answer_begun_after_its_abandonment_is_never_the_newer_copys() {
    let clock = FakeClock::default();
    let mut s = sharing(
        ClipboardDirection::Both,
        ClipboardControls::Strip,
        Some(clock.clock()),
    );
    s.init();
    clock.at(1_000);
    s.press();
    clock.at(1_020);
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
    clock.at(1_030);
    s.press();
    clock.at(1_050);
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec()], "the second waits behind the first");
    // Nothing on the channel for more than 5 s after the first request.
    let events = s.desktop_frame_at(&clock, 6_100);
    assert!(events.is_empty(), "{:?}", not_copied(&events));
    assert_eq!(
        s.sent(),
        [RDPECLIP_4_4_1.to_vec()],
        "the second copy's request"
    );

    clock.at(6_200);
    s.server_sends(&response("the older copy"));
    let events = s.events();
    assert!(
        events.is_empty(),
        "the older answer was taken for the newer copy's: {:?}",
        remote_text(&events)
    );
    clock.at(6_300);
    s.server_sends(&response("the newer copy"));
    assert_eq!(remote_text(&s.events()), ["the newer copy"]);
}

/// The same with no list waiting when the first request is abandoned: the
/// second copy's list comes after, its request goes at once, and the first
/// request's answer, which grd sends before it reads the second, is still
/// not the second copy's.
#[test]
fn an_older_answer_after_its_abandonment_and_a_new_list_is_never_the_newer_copys() {
    let clock = FakeClock::default();
    let mut s = sharing(
        ClipboardDirection::Both,
        ClipboardControls::Strip,
        Some(clock.clock()),
    );
    s.init();
    clock.at(1_000);
    s.press();
    clock.at(1_020);
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
    clock.at(6_050);
    s.press();
    clock.at(6_100);
    s.server_sends(&list(&[1, 13]));
    assert_eq!(not_copied(&s.events()), [NotCopied::Failed]);
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);

    clock.at(6_200);
    s.server_sends(&response("the older copy"));
    let events = s.events();
    assert!(
        events.is_empty(),
        "the older answer was taken for the newer copy's: {:?}",
        remote_text(&events)
    );
    clock.at(6_300);
    s.server_sends(&response("the newer copy"));
    assert_eq!(remote_text(&s.events()), ["the newer copy"]);
}

/// One request at a time, as grd serialises them: a newer list waits for
/// the answer in flight, which is then stale; only the newer text arrives.
#[test]
fn two_lists_with_a_request_in_flight_deliver_only_the_second() {
    let mut s = both();
    s.init();
    s.press();
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent().len(), 2);
    s.press();
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec()]);
    s.server_sends(&response("first"));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [RDPECLIP_4_4_1.to_vec()]);
    s.server_sends(&response("second"));
    assert_eq!(remote_text(&s.events()), ["second"]);
}

/// A newer list with text that is not fetched, for want of the user's key or
/// button, makes the answer in flight stale all the same (the review's
/// protocol-3): the remote clipboard has moved on from the text that answer
/// brings, and delivered, the older text would be written over the local
/// clipboard after the remote had moved past it.
#[test]
fn a_newer_list_with_no_intent_makes_the_answer_in_flight_stale() {
    let clock = FakeClock::default();
    let mut s = sharing(
        ClipboardDirection::Both,
        ClipboardControls::Strip,
        Some(clock.clock()),
    );
    s.init();
    clock.at(1_000);
    s.press();
    clock.at(1_050);
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec(), RDPECLIP_4_4_1.to_vec()]);
    clock.at(3_500);
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec()], "2.5 s after the key is no copy");
    clock.at(3_600);
    s.server_sends(&response("older"));
    assert!(s.events().is_empty(), "the older text is not delivered");
    assert!(s.sent().is_empty());
}

/// `NotCopied::NoText` says that a copy the user made had no text, so a list
/// without CF_UNICODETEXT gives it only when the list would otherwise have
/// been fetched (the review's protocol-3). One that follows no key or
/// button, one before the server answered the empty first list, and one
/// the direction keeps from coming here are answered and say nothing: a
/// remote program copying an image on its own is not the user's copy.
#[test]
fn a_list_without_text_is_no_text_only_when_it_would_have_been_fetched() {
    let no_text = list(&[1, 0xC0FF]);
    let clock = FakeClock::default();
    let mut s = sharing(
        ClipboardDirection::Both,
        ClipboardControls::Strip,
        Some(clock.clock()),
    );
    s.server_sends(&GRD_CLIPRDR_CAPS);
    s.server_sends(&RDPECLIP_4_1_2);
    assert_eq!(s.events(), [ClipboardEvent::Started]);
    s.sent();
    s.press();
    s.server_sends(&no_text);
    assert!(s.events().is_empty(), "before the answer");
    assert_eq!(s.sent(), [OK.to_vec()]);

    s.server_sends(&OK);
    clock.at(1_000);
    s.server_sends(&no_text);
    assert!(s.events().is_empty(), "no key or button since the answer");
    s.press();
    clock.at(3_001);
    s.server_sends(&no_text);
    assert!(s.events().is_empty(), "past the copy-intent window");
    s.press();
    s.server_sends(&no_text);
    assert_eq!(not_copied(&s.events()), [NotCopied::NoText], "a copy");
    assert_eq!(s.sent(), [OK.to_vec(), OK.to_vec(), OK.to_vec()]);

    let mut s = sharing(
        ClipboardDirection::ToRemote,
        ClipboardControls::Strip,
        Some(clock.clock()),
    );
    s.init();
    s.press();
    s.server_sends(&no_text);
    assert!(s.events().is_empty(), "text may not come here");
    assert_eq!(s.sent(), [OK.to_vec()]);
}

// ── local to remote ───────────────────────────────────────────────────────

/// The offer MS-RDPECLIP 2.2.3.1.2.1 makes of one unnamed CF_UNICODETEXT.
const LONG_OFFER: [u8; 14] = [
    0x02, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, 0x0d, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// Decision 10: before Monitor Ready the channel is not ready, and an offer
/// is refused with nothing on the wire and nothing kept.
#[test]
fn an_offer_before_monitor_ready_is_not_ready() {
    let mut s = both();
    assert_eq!(s.offer("early"), ClipboardOffer::NotReady);
    assert!(s.chunks().is_empty());
    s.init();
    s.server_sends(&RDPECLIP_4_4_1);
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [DATA_FAIL.to_vec()], "nothing was kept");
}

/// An offer is a one-entry list in one 0x13 chunk; grd fetches it at once
/// and gets the text (4.4.2's bytes for "hello world"); a request for
/// anything else gets FAIL (3.1.5.4.3).
#[test]
fn an_offer_is_the_list_and_grds_request_gets_the_text() {
    let mut s = both();
    s.init();
    assert_eq!(s.offer("hello world"), ClipboardOffer::Sent);
    assert_eq!(
        s.chunks(),
        [SentChunk {
            length: 14,
            flags: 0x13,
            data: LONG_OFFER.to_vec(),
        }]
    );
    s.server_sends(&OK);
    s.server_sends(&RDPECLIP_4_4_1);
    assert_eq!(s.all_events(), [ClipboardEvent::OfferAnswered { ok: true }]);
    assert_eq!(s.sent(), [RDPECLIP_4_4_2.to_vec()]);
    s.server_sends(&pdu(0x0004, 0, &1u32.to_le_bytes()));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [DATA_FAIL.to_vec()]);
}

/// The server's answer to an offer's list reaches the frontend through
/// `recv_event` (MS-RDPECLIP 2.2.3.2,
/// docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 3), OK and
/// FAIL, and the answer to the empty list at Monitor Ready does not.
#[test]
fn the_answer_to_an_offer_reaches_the_frontend() {
    let mut s = both();
    s.server_sends(&GRD_CLIPRDR_CAPS);
    s.server_sends(&RDPECLIP_4_1_2);
    s.server_sends(&OK);
    assert_eq!(
        s.all_events(),
        [ClipboardEvent::Started],
        "the clipboard's start, and nothing for the empty list's answer"
    );
    assert_eq!(s.offer("mine"), ClipboardOffer::Sent);
    s.server_sends(&OK);
    assert_eq!(s.all_events(), [ClipboardEvent::OfferAnswered { ok: true }]);
    assert_eq!(s.offer("again"), ClipboardOffer::Sent);
    s.server_sends(&pdu(0x0003, 0x0002, &[]));
    assert_eq!(
        s.all_events(),
        [ClipboardEvent::OfferAnswered { ok: false }]
    );
}

/// CLAUDE.md, "A static channel message's chunks leave together": the
/// answer to grd's request for a long text is 126 chunks of 1,600 bytes,
/// each its own Send Data Request as the server reads them, and they leave
/// in 4 sends, 40 frames of 1,623 bytes to the 65,535 of one. A send a
/// chunk made 126 websocket messages in the browser.
#[test]
fn a_long_answer_is_many_chunks_and_few_sends() {
    let mut s = both();
    s.init();
    let text = "x".repeat(100_000);
    assert_eq!(s.offer(&text), ClipboardOffer::Sent);
    s.sent();
    s.server_sends(&OK);
    let before = s.server.sends();
    s.server_sends(&RDPECLIP_4_4_1);
    assert_eq!(s.all_events(), [ClipboardEvent::OfferAnswered { ok: true }]);
    let sends = s.server.sends() - before;
    let chunks = s.chunks();
    // CF_UNICODETEXT: two bytes a character and the closing NUL, behind
    // the 8-byte CLIPRDR_HEADER.
    let response: usize = 8 + 2 * (100_000 + 1);
    assert_eq!(chunks.len(), response.div_ceil(1600));
    assert_eq!(chunks.iter().map(|c| c.data.len()).sum::<usize>(), response);
    assert_eq!(sends, chunks.len().div_ceil(65_535 / 1_623));
}

/// A server without long names gets the short form of the same offer: one
/// entry, a 32-byte name block of zeros (2.2.3.1.1.1).
#[test]
fn a_server_without_long_names_gets_a_short_name_offer() {
    let mut s = both();
    s.server_sends(&RDPECLIP_4_1_2);
    assert_eq!(s.events(), [ClipboardEvent::Started]);
    s.sent();
    s.server_sends(&OK);
    assert!(s.events().is_empty());
    assert_eq!(s.offer("x"), ClipboardOffer::Sent);
    let mut short = vec![
        0x02, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x0d, 0x00, 0x00, 0x00,
    ];
    short.extend_from_slice(&[0; 32]);
    assert_eq!(s.sent(), [short]);
}

/// Spike A's 5 kB offer: a 9,888-byte Format Data Response, in 7 chunks of
/// at most 1,600 bytes flagged 0x11, 0x10 five times, then 0x12
/// (MS-RDPBCGR 3.1.5.2.1).
#[test]
fn a_5_kb_offer_goes_in_7_chunks_as_in_spike_a() {
    let mut s = both();
    s.init();
    let text = "x".repeat(4_939);
    assert_eq!(s.offer(&text), ClipboardOffer::Sent);
    s.sent();
    s.server_sends(&OK);
    s.server_sends(&RDPECLIP_4_4_1);
    assert_eq!(s.all_events(), [ClipboardEvent::OfferAnswered { ok: true }]);
    let chunks = s.chunks();
    let shape: Vec<(u32, u32, usize)> = chunks
        .iter()
        .map(|c| (c.length, c.flags, c.data.len()))
        .collect();
    assert_eq!(
        shape,
        [
            (9_888, 0x11, 1_600),
            (9_888, 0x10, 1_600),
            (9_888, 0x10, 1_600),
            (9_888, 0x10, 1_600),
            (9_888, 0x10, 1_600),
            (9_888, 0x10, 1_600),
            (9_888, 0x12, 288),
        ]
    );
    let message: Vec<u8> = chunks.iter().flat_map(|c| c.data.clone()).collect();
    assert_eq!(message, response(&text));
}

/// docs/design/2026-10-24-file-transfer-settings.md, 4: a clear is a text
/// offer's list in one chunk, and grd's request for it gets the empty text,
/// CF_UNICODETEXT's closing NUL alone (MS-RDPECLIP 2.2.5.2), so a paste on
/// the remote desktop inserts nothing; the server's answer reaches the
/// frontend as any offer's does. Before Monitor Ready it is refused as an
/// offer is, and an empty text offered as a text is still `Empty`.
#[test]
fn a_clear_offers_an_empty_text_and_grds_request_gets_its_nul_alone() {
    let mut s = both();
    assert_eq!(s.clear(), ClipboardOffer::NotReady);
    assert!(s.chunks().is_empty());
    s.init();
    assert_eq!(s.clear(), ClipboardOffer::Sent);
    assert_eq!(
        s.chunks(),
        [SentChunk {
            length: 14,
            flags: 0x13,
            data: LONG_OFFER.to_vec(),
        }]
    );
    s.server_sends(&OK);
    s.server_sends(&RDPECLIP_4_4_1);
    assert_eq!(s.all_events(), [ClipboardEvent::OfferAnswered { ok: true }]);
    assert_eq!(s.sent(), [pdu(0x0005, 0x0001, &[0x00, 0x00])]);
    assert_eq!(s.offer(""), ClipboardOffer::Empty);
    assert!(s.chunks().is_empty());
}

/// A clear in a direction that sends nothing to the remote desktop is
/// refused as an offer is, and sends nothing.
#[test]
fn a_clear_is_refused_where_the_direction_refuses_an_offer() {
    for direction in [ClipboardDirection::ToLocal, ClipboardDirection::Paused] {
        let mut s = sharing(direction, ClipboardControls::Strip, None);
        s.init();
        assert_eq!(s.clear(), ClipboardOffer::NotShared, "{direction}");
        assert!(s.chunks().is_empty(), "{direction}");
    }
}

#[test]
fn empty_and_oversized_offers_are_refused_and_send_nothing() {
    let mut s = both();
    s.init();
    assert_eq!(s.offer(""), ClipboardOffer::Empty);
    assert_eq!(s.offer("\0after a NUL"), ClipboardOffer::Empty);
    let big = "a".repeat(DEFAULT_CLIPBOARD_TEXT_BYTES / 2);
    assert_eq!(
        s.offer(&big),
        ClipboardOffer::TooLarge {
            bytes: DEFAULT_CLIPBOARD_TEXT_BYTES + 2
        }
    );
    assert!(s.chunks().is_empty());
}

/// The echo rule: the text last delivered from the remote is still on the
/// remote clipboard, often with HTML a plain-text offer would replace, until
/// a newer server list or an offer of ours; and within 1 s of the delivery
/// an offer of it is the frontend's own write coming back.
#[test]
fn the_echo_rule() {
    let clock = FakeClock::default();
    let mut s = sharing(
        ClipboardDirection::Both,
        ClipboardControls::Strip,
        Some(clock.clock()),
    );
    s.init();
    clock.at(1_000);
    assert_eq!(remote_text(&s.copy(&response("a\r\nb"))), ["a\nb"]);
    clock.at(9_000);
    assert_eq!(s.offer("a\nb"), ClipboardOffer::AlreadyThere);
    assert_eq!(s.offer("a\r\nb"), ClipboardOffer::AlreadyThere, "read back");
    assert!(s.chunks().is_empty());

    // A newer server list: the remote no longer holds it, and only the
    // window still covers it.
    clock.at(20_000);
    assert_eq!(remote_text(&s.copy(&response("copied"))), ["copied"]);
    s.server_sends(&list(&[2]));
    assert_eq!(not_copied(&s.events()), [NotCopied::NoText]);
    s.sent();
    clock.at(20_999);
    assert_eq!(s.offer("copied"), ClipboardOffer::AlreadyThere);
    clock.at(21_000);
    assert_eq!(s.offer("copied"), ClipboardOffer::Sent);
    assert_eq!(s.sent(), [LONG_OFFER.to_vec()]);

    // Another offer of ours went in between: the delivered text is sent,
    // but not within the window, where it is our own write coming back.
    clock.at(30_000);
    assert_eq!(remote_text(&s.copy(&response("X-text"))), ["X-text"]);
    clock.at(30_100);
    assert_eq!(s.offer("Y-text"), ClipboardOffer::Sent);
    clock.at(30_500);
    assert_eq!(s.offer("X-text"), ClipboardOffer::AlreadyThere);
    clock.at(35_000);
    assert_eq!(s.offer("X-text"), ClipboardOffer::Sent);
}

/// An offer that goes while a request is in flight replaces the remote
/// clipboard the request was reading: its answer is dropped with nothing
/// for the frontend, and a list waiting behind it gets no request.
#[test]
fn an_offer_sent_while_a_request_is_in_flight_makes_its_answer_stale() {
    let mut s = both();
    s.init();
    s.press();
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    s.sent();
    s.press();
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec()], "waits behind the one in flight");
    assert_eq!(s.offer("newer local"), ClipboardOffer::Sent);
    s.sent();
    s.server_sends(&response("older remote"));
    assert!(s.events().is_empty());
    assert!(s.sent().is_empty(), "the waiting list gets no request");
}

/// The directions at login: "to this computer only" offers nothing and
/// answers the server's request FAIL; "to the remote only" answers lists
/// OK and fetches none.
#[test]
fn the_directions_at_login() {
    let mut s = sharing(ClipboardDirection::ToLocal, ClipboardControls::Strip, None);
    s.init();
    assert_eq!(s.offer("mine"), ClipboardOffer::NotShared);
    assert!(s.chunks().is_empty());
    s.server_sends(&RDPECLIP_4_4_1);
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [DATA_FAIL.to_vec()]);
    assert_eq!(remote_text(&s.copy(&response("theirs"))), ["theirs"]);

    let mut s = sharing(ClipboardDirection::ToRemote, ClipboardControls::Strip, None);
    s.init();
    s.press();
    s.server_sends(&list(&[1, 13]));
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [OK.to_vec()]);
    assert_eq!(s.offer("mine"), ClipboardOffer::Sent);
}

/// The direction changes mid-session, since it is a filter this client
/// applies and no PDU carries it. Away from "to the remote", the offer is
/// forgotten and grd's next request gets FAIL.
#[test]
fn turning_to_local_only_forgets_the_offer() {
    let mut s = both();
    s.init();
    assert_eq!(s.offer("mine"), ClipboardOffer::Sent);
    s.sent();
    s.server_sends(&OK);
    assert_eq!(s.all_events(), [ClipboardEvent::OfferAnswered { ok: true }]);
    assert!(s.rdp.set_clipboard_direction(ClipboardDirection::ToLocal));
    assert!(s.sent().is_empty(), "no PDU carries the direction");
    s.server_sends(&RDPECLIP_4_4_1);
    assert!(s.events().is_empty());
    assert_eq!(s.sent(), [DATA_FAIL.to_vec()]);
    assert_eq!(s.offer("mine"), ClipboardOffer::NotShared);
}

/// Away from "to this computer", the answer in flight is dropped when it
/// comes; and a list that came meanwhile is not fetched when text may come
/// again, which would write the remote's older clipboard over the local one.
#[test]
fn turning_to_remote_only_drops_the_answer_in_flight() {
    let mut s = both();
    s.init();
    s.press();
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    s.sent();
    assert!(s.rdp.set_clipboard_direction(ClipboardDirection::ToRemote));
    s.press();
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    assert_eq!(
        s.sent(),
        [OK.to_vec()],
        "not fetched while to the remote only"
    );
    assert!(s.rdp.set_clipboard_direction(ClipboardDirection::Both));
    s.server_sends(&response("theirs"));
    assert!(s.events().is_empty(), "the answer is dropped");
    assert!(
        s.sent().is_empty(),
        "and the list that came meanwhile is not fetched"
    );
    assert_eq!(remote_text(&s.copy(&response("next"))), ["next"]);
}

// ── the control-character setting (decision 9) ────────────────────────────

/// ESC `[201~`, CSI, DEL, TAB, LF and two bidi controls between printable
/// parts: the design's text.
const CONTROLLED: &str = "a\u{1b}[201~b\u{9b}c\u{7f}\td\ne\u{202e}f\u{2067}g";

#[test]
fn each_mode_delivers_what_it_keeps() {
    for (controls, expected) in [
        (ClipboardControls::Strip, "a[201~bc\td\ne\u{202e}f\u{2067}g"),
        (ClipboardControls::StripBidi, "a[201~bc\td\nefg"),
        (ClipboardControls::Keep, CONTROLLED),
    ] {
        let mut s = sharing(ClipboardDirection::Both, controls, None);
        s.init();
        assert_eq!(
            remote_text(&s.copy(&response(CONTROLLED))),
            [expected],
            "{controls}"
        );
    }
}

/// `LoginOptions::clipboard_controls` left as `LoginOptions::new` sets it is
/// `strip`.
#[test]
fn the_default_mode_strips() {
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::Both);
    let mut s = logged_in(&o);
    s.init();
    assert_eq!(
        remote_text(&s.copy(&response(CONTROLLED))),
        ["a[201~bc\td\ne\u{202e}f\u{2067}g"]
    );
}

/// The mode changes mid-session too, and no PDU carries it: the text asked
/// for before the change is cleaned under the mode in force when it
/// arrives, and a change back applies to the next.
#[test]
fn a_mode_change_applies_to_the_next_text_delivered() {
    let mut s = both();
    s.init();
    s.press();
    s.server_sends(&list(&[13]));
    assert!(s.events().is_empty());
    s.sent();
    assert!(s.rdp.set_clipboard_controls(ClipboardControls::Keep));
    assert!(s.sent().is_empty(), "no PDU carries the mode");
    s.server_sends(&response(CONTROLLED));
    assert_eq!(remote_text(&s.events()), [CONTROLLED], "delivered whole");
    assert!(s.rdp.set_clipboard_controls(ClipboardControls::Strip));
    assert_eq!(
        remote_text(&s.copy(&response(CONTROLLED))),
        ["a[201~bc\td\ne\u{202e}f\u{2067}g"]
    );
}

/// The echo rule's digest is of the text delivered, after the clean-up,
/// which is what the frontend wrote and gets back: that is `AlreadyThere`,
/// and the text as the server sent it is not.
#[test]
fn the_echo_rule_compares_with_the_cleaned_text() {
    let mut s = sharing(ClipboardDirection::Both, ClipboardControls::StripBidi, None);
    s.init();
    assert_eq!(
        remote_text(&s.copy(&response(CONTROLLED))),
        ["a[201~bc\td\nefg"]
    );
    assert_eq!(s.offer("a[201~bc\td\nefg"), ClipboardOffer::AlreadyThere);
    assert_eq!(s.offer(CONTROLLED), ClipboardOffer::Sent);
}

/// A text of controls alone has nothing to give under the modes that remove
/// them; a text of bidi controls alone has nothing under `strip-bidi`.
#[test]
fn a_text_of_controls_alone_is_no_text_unless_kept() {
    let c0_and_c1 = "\u{1b}\u{3}\u{9b}\u{7f}";
    let bidi = "\u{202e}\u{2067}";
    for (controls, controls_kept, bidi_kept) in [
        (ClipboardControls::Strip, false, true),
        (ClipboardControls::StripBidi, false, false),
        (ClipboardControls::Keep, true, true),
    ] {
        let mut s = sharing(ClipboardDirection::Both, controls, None);
        s.init();
        let events = s.copy(&response(c0_and_c1));
        assert_eq!(remote_text(&events).len(), usize::from(controls_kept));
        if !controls_kept {
            assert_eq!(not_copied(&events), [NotCopied::NoText], "{controls}");
        }
        let events = s.copy(&response(bidi));
        assert_eq!(remote_text(&events).len(), usize::from(bidi_kept));
        if !bidi_kept {
            assert_eq!(not_copied(&events), [NotCopied::NoText], "{controls}");
        }
    }
}

// ── what is ignored ───────────────────────────────────────────────────────

/// 3.1.5.1: an unexpected PDU is ignored; Lock, Unlock and File Contents
/// Requests are what grd sends for files this client never offers.
#[test]
fn a_type_this_client_does_not_act_on_is_ignored() {
    let mut s = both();
    s.init();
    for msg_type in [0x0006u16, 0x0008, 0x000A, 0x000B, 0x4242] {
        s.server_sends(&pdu(msg_type, 0, &[1, 2, 3, 4]));
    }
    assert!(s.events().is_empty());
    assert!(s.sent().is_empty());
}

/// Product note <1>: Windows Server 2003 to 2012 R2 append four bytes that
/// dataLen does not count; the message is read all the same.
#[test]
fn a_message_with_four_trailing_bytes_is_read() {
    let mut s = both();
    s.init();
    let mut padded = RDPECLIP_4_4_2.to_vec();
    padded.extend_from_slice(&[0, 0, 0, 0]);
    assert_eq!(remote_text(&s.copy(&padded)), ["hello world"]);
}

/// A message shorter than its dataLen is dropped with a warning that names
/// its type and lengths and holds no byte of it, in any form a log line
/// prints bytes.
#[test]
fn a_short_message_is_dropped_with_a_warning_that_holds_none_of_it() {
    capture::install();
    let marker = "clipmarkerQ7";
    let mut s = both();
    s.init();
    let answer = response(marker);
    assert_eq!(
        not_copied(&s.copy(&answer[..answer.len() - 6])),
        [NotCopied::Failed]
    );
    let warnings = capture::warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("0x0005"), "{}", warnings[0]);
    let records = capture::records();
    for form in marker_forms(marker) {
        assert!(
            records.iter().all(|(_, m)| !m.contains(&form)),
            "{form:?} logged"
        );
    }
}

/// Clipboard traffic is not the server serving the desktop: a server that
/// logs a client in, offers a list and redirects again must still run the
/// redirect budget down (`RdpEvent::is_session_output`).
#[test]
fn a_clipboard_event_is_not_session_output_and_keeps_the_budget() {
    let events = [
        RdpEvent::Clipboard(ClipboardEvent::RemoteText(ClipboardText::from(
            "copied".to_string(),
        ))),
        RdpEvent::Clipboard(ClipboardEvent::NotCopied(NotCopied::NoText)),
        RdpEvent::Clipboard(ClipboardEvent::NotCopied(NotCopied::Failed)),
    ];
    let mut budget = RedirectBudget::with_max(2);
    budget.follow();
    for event in &events {
        assert!(!event.is_session_output());
        budget.observe(event);
    }
    assert_eq!(budget.used(), 1, "the run of redirections goes on");
}

// ── images (docs/design/2026-10-17-clipboard-images.md) ────────────────────

/// gnome-remote-desktop's id for `image/png` (`GRD_CF_PNG`).
const GRD_PNG: u32 = 0xD011;

/// A session that shares the clipboard with images, through grd's init.
fn imaging() -> Shared {
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::Both);
    o.clipboard_images = true;
    let mut s = logged_in(&o);
    s.init();
    s
}

/// A long-name Format List (2.2.3.1.2) of these entries, named or not.
fn named_list(entries: &[(u32, &str)]) -> Vec<u8> {
    let body: Vec<u8> = entries
        .iter()
        .flat_map(|&(id, name)| [&id.to_le_bytes()[..], &unicode(name)].concat())
        .collect();
    pdu(0x0002, 0, &body)
}

/// A Format Data Request for `id` (2.2.5.1).
fn data_request(id: u32) -> Vec<u8> {
    pdu(0x0004, 0, &id.to_le_bytes())
}

/// A Format Data Response OK carrying `data` (2.2.5.2).
fn data_response(data: &[u8]) -> Vec<u8> {
    pdu(0x0005, 0x0001, data)
}

/// The start of a PNG declaring `w x h` (PNG 5.2, 11.2.1), then `tail`.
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

/// A 32 bpp BI_RGB bottom-up DIB of `w x h` (MS-WMF 2.2.2.3), written out
/// here rather than by the code under test; `bgrx` is its rows as they lie,
/// the bottom one first.
fn dib(w: i32, h: i32, bgrx: &[u8]) -> Vec<u8> {
    let mut d = 40u32.to_le_bytes().to_vec();
    d.extend_from_slice(&w.to_le_bytes());
    d.extend_from_slice(&h.to_le_bytes());
    d.extend_from_slice(&1u16.to_le_bytes());
    d.extend_from_slice(&32u16.to_le_bytes());
    d.extend_from_slice(&0u32.to_le_bytes());
    d.extend_from_slice(&(bgrx.len() as u32).to_le_bytes());
    d.extend_from_slice(&[0; 16]);
    d.extend_from_slice(bgrx);
    d
}

/// A 32 bpp BI_BITFIELDS bottom-up CF_DIBV5 of `w x h` (MS-WMF 2.2.2.5), the
/// masks red, green, blue, alpha as this client writes them, sRGB, written
/// out here rather than by the code under test; `bgra` is its rows as they
/// lie, the bottom one first.
fn dibv5(w: i32, h: i32, bgra: &[u8]) -> Vec<u8> {
    let mut d = 124u32.to_le_bytes().to_vec();
    d.extend_from_slice(&w.to_le_bytes());
    d.extend_from_slice(&h.to_le_bytes());
    d.extend_from_slice(&1u16.to_le_bytes());
    d.extend_from_slice(&32u16.to_le_bytes());
    d.extend_from_slice(&3u32.to_le_bytes()); // BI_BITFIELDS
    d.extend_from_slice(&(bgra.len() as u32).to_le_bytes());
    d.extend_from_slice(&[0; 16]); // resolutions, biClrUsed, biClrImportant
    for mask in [0x00FF_0000u32, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000] {
        d.extend_from_slice(&mask.to_le_bytes());
    }
    d.extend_from_slice(b"BGRs"); // bV5CSType LCS_sRGB
    d.extend_from_slice(&[0; 48]); // endpoints and gammas
    d.extend_from_slice(&4u32.to_le_bytes()); // bV5Intent LCS_GM_IMAGES
    d.extend_from_slice(&[0; 12]); // profile data and size, reserved
    assert_eq!(d.len(), 124);
    d.extend_from_slice(bgra);
    d
}

fn remote_images(events: &[ClipboardEvent]) -> Vec<ClipboardImage> {
    events
        .iter()
        .filter_map(|e| match e {
            ClipboardEvent::RemoteImage(i) => Some(i.clone()),
            _ => None,
        })
        .collect()
}

impl Shared {
    /// A remote copy of an image: the key, the server's `list`, our OK and
    /// request for `requested`, and `answer`.
    fn copy_image(&mut self, list: &[u8], requested: u32, answer: &[u8]) -> Vec<ClipboardEvent> {
        self.press();
        self.server_sends(list);
        assert!(self.events().is_empty());
        assert_eq!(self.sent(), [OK.to_vec(), data_request(requested)]);
        self.server
            .push(&server_chunks(CLIPRDR_CHANNEL, answer, 16_256));
        self.events()
    }

    fn offer_image(&mut self, offer: ClipboardImageOffer) -> ClipboardOffer {
        block_on(self.rdp.share_clipboard_image(offer)).expect("the transport takes it")
    }
}

/// grd's screenshot: one entry, `0xD011 "image/png"`, requested by that id
/// and delivered as the PNG it is, in grd's chunks, with its IHDR's size.
#[test]
fn a_remote_png_is_fetched_by_its_id_and_delivered_as_it_came() {
    let mut s = imaging();
    let bytes = png(640, 480, &vec![0x5A; 40_000]);
    let events = s.copy_image(
        &named_list(&[(GRD_PNG, "image/png")]),
        GRD_PNG,
        &data_response(&bytes),
    );
    assert_eq!(
        remote_images(&events),
        [ClipboardImage::Png {
            width: 640,
            height: 480,
            png: ClipboardBytes::from(bytes),
        }]
    );
}

/// grd's `0xD012 "image/jpeg"` and `0xD013 "image/gif"`, as an image viewer
/// in the session copies them: requested by their ids after the text, and
/// delivered as they came with the size their headers declare
/// (docs/design/2026-10-25-clipboard-image-formats.md, 2).
#[test]
fn a_remote_jpeg_and_gif_are_fetched_by_their_ids_and_delivered_as_they_came() {
    let mut s = imaging();
    let mut jpeg = vec![
        0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 8, 0x01, 0xE0, 0x02, 0x80, 1, 1, 0x11, 0,
    ];
    jpeg.extend_from_slice(&vec![0x5A; 30_000]);
    let events = s.copy_image(
        &named_list(&[(13, ""), (0xD012, "image/jpeg")]),
        0xD012,
        &data_response(&jpeg),
    );
    assert_eq!(
        remote_images(&events),
        [ClipboardImage::Jpeg {
            width: 640,
            height: 480,
            jpeg: ClipboardBytes::from(jpeg),
        }]
    );
    let mut gif = b"GIF89a\x40\x01\xc8\x00\xf7\x00\x00".to_vec();
    gif.extend_from_slice(&[0x3B; 2_000]);
    let events = s.copy_image(
        &named_list(&[(0xD013, "image/gif"), (13, "")]),
        0xD013,
        &data_response(&gif),
    );
    assert_eq!(
        remote_images(&events),
        [ClipboardImage::Gif {
            width: 320,
            height: 200,
            gif: ClipboardBytes::from(gif),
        }]
    );
}

/// A list with CF_DIB and text: the image wins (D3), decoded to RGBA, top
/// row first.
#[test]
fn a_remote_dib_is_delivered_as_pixels() {
    let mut s = imaging();
    let bottom_up = [3, 2, 1, 0, 6, 5, 4, 0];
    let events = s.copy_image(
        &list(&[1, 13, 8]),
        8,
        &data_response(&dib(1, 2, &bottom_up)),
    );
    assert_eq!(
        remote_images(&events),
        [ClipboardImage::Rgba {
            width: 1,
            height: 2,
            pixels: ClipboardBytes::from(vec![4, 5, 6, 0xFF, 1, 2, 3, 0xFF]),
        }]
    );
}

/// A text list is what it was with images on.
#[test]
fn a_text_list_is_unchanged_with_images_on() {
    let mut s = imaging();
    assert_eq!(remote_text(&s.copy(&response("words"))), ["words"]);
}

/// An image answer past the image message cap is dropped at its first
/// chunk, reported with its data's size, with one warning naming an image.
#[test]
fn a_remote_image_past_the_cap_is_dropped_unread_with_one_warning() {
    capture::install();
    let mut s = imaging();
    s.press();
    s.server_sends(&named_list(&[(GRD_PNG, "image/png")]));
    s.events();
    s.sent();
    let announced = MAX_CLIPRDR_IMAGE_MESSAGE_LEN as u32 + 1;
    let head = [0x05, 0x00, 0x01, 0x00, 0xF5, 0xFF, 0xFF, 0x01];
    s.server.push(&chunk(announced, 0x01, &head));
    s.server.push(&chunk(announced, 0x02, &[0; 64]));
    let bytes = announced as usize - 8;
    assert_eq!(not_copied(&s.events()), [NotCopied::TooLarge { bytes }]);
    assert_eq!(
        capture::warnings(),
        [format!(
            "[cliprdr] remote clipboard image of {bytes} bytes is past the \
             {MAX_CLIPBOARD_IMAGE_BYTES}-byte cap, not copied"
        )]
    );
    // The cap is the text's again: the next text copy reads as it did.
    assert_eq!(remote_text(&s.copy(&response("next"))), ["next"]);
}

/// While nothing but text is awaited, a chain past the text cap is still
/// dropped at its FIRST, images on or not.
#[test]
fn with_images_on_a_text_answer_past_the_text_cap_is_still_dropped() {
    capture::install();
    let mut s = imaging();
    s.press();
    s.server_sends(&list(&[13]));
    s.events();
    s.sent();
    let data = vec![0x41; TEXT_MESSAGE_LEN - 8 + 2];
    s.server.push(&server_chunks(
        CLIPRDR_CHANNEL,
        &data_response(&data),
        16_256,
    ));
    assert_eq!(
        not_copied(&s.events()),
        [NotCopied::TooLarge { bytes: data.len() }]
    );
    assert_eq!(capture::warnings(), [past_the_cap(data.len())]);
}

/// The offer: a Format List of `image/png`, `PNG`, CF_DIBV5 and CF_DIB, the
/// designs' bytes; each of the four answered, the bitmaps built from the
/// pixels, the V5 with the alpha
/// (docs/design/2026-10-25-clipboard-image-formats.md, 1); text FAIL.
#[test]
fn an_image_offer_is_answered_for_each_of_its_four_formats() {
    let mut s = imaging();
    let bytes = png(2, 1, b"local");
    let rgba = vec![0x10, 0x20, 0x30, 0x40, 0x11, 0x21, 0x31, 0x41];
    let offer = ClipboardImageOffer::new(bytes.clone(), 2, 1, rgba).unwrap();
    assert_eq!(s.offer_image(offer), ClipboardOffer::Sent);
    let mut listed = vec![0x02, 0x00, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00];
    listed.extend_from_slice(&[0x11, 0xd0, 0x00, 0x00]);
    listed.extend_from_slice(&unicode("image/png"));
    listed.extend_from_slice(&[0x20, 0xd0, 0x00, 0x00]);
    listed.extend_from_slice(&unicode("PNG"));
    listed.extend_from_slice(&[0x11, 0x00, 0x00, 0x00, 0x00, 0x00]);
    listed.extend_from_slice(&[0x08, 0x00, 0x00, 0x00, 0x00, 0x00]);
    assert_eq!(s.sent(), [listed]);
    s.server_sends(&OK);
    for id in [0xD011, 0xD020] {
        s.server_sends(&data_request(id));
        s.events();
        assert_eq!(s.sent(), [data_response(&bytes)]);
    }
    s.server_sends(&data_request(8));
    s.events();
    let bottom_up = [0x30, 0x20, 0x10, 0x00, 0x31, 0x21, 0x11, 0x00];
    assert_eq!(s.sent(), [data_response(&dib(2, 1, &bottom_up))]);
    s.server_sends(&data_request(17));
    s.events();
    let with_alpha = [0x30, 0x20, 0x10, 0x40, 0x31, 0x21, 0x11, 0x41];
    assert_eq!(s.sent(), [data_response(&dibv5(2, 1, &with_alpha))]);
    s.server_sends(&data_request(13));
    s.events();
    assert_eq!(s.sent(), [DATA_FAIL.to_vec()]);
}

/// Without `clipboard_images` an image offer is not shared, and a list of
/// images alone is no text.
#[test]
fn without_images_an_image_is_neither_offered_nor_fetched() {
    let mut s = both();
    s.init();
    let offer = ClipboardImageOffer::new(png(1, 1, &[]), 1, 1, vec![0; 4]).unwrap();
    assert_eq!(s.offer_image(offer), ClipboardOffer::NotShared);
    assert!(s.sent().is_empty());
    s.press();
    s.server_sends(&named_list(&[(GRD_PNG, "image/png"), (8, "")]));
    assert_eq!(not_copied(&s.events()), [NotCopied::NoText]);
    assert_eq!(s.sent(), [OK.to_vec()]);
}

/// No log record at any level, the transport's trace dumps included,
/// carries a byte of an image either way, in any form a dump or `{:?}`
/// prints it.
#[test]
fn no_log_record_carries_an_image_either_way() {
    capture::install();
    let marker = "imgmarkerK3";
    let mut s = imaging();
    let remote = png(1, 1, marker.as_bytes());
    let events = s.copy_image(
        &named_list(&[(GRD_PNG, "image/png")]),
        GRD_PNG,
        &data_response(&remote),
    );
    assert_eq!(remote_images(&events).len(), 1);
    let rgba = marker.as_bytes()[..8].to_vec();
    let local = png(2, 1, marker.as_bytes());
    let offer = ClipboardImageOffer::new(local, 2, 1, rgba).unwrap();
    assert_eq!(s.offer_image(offer), ClipboardOffer::Sent);
    for id in [0xD011, 8] {
        s.server_sends(&data_request(id));
        s.events();
    }
    let records = capture::records();
    assert!(
        records.iter().any(|(_, m)| m.starts_with("[TPKT] send")),
        "the dumps not captured: {records:?}"
    );
    for form in marker_forms(marker) {
        assert!(
            records.iter().all(|(_, m)| !m.contains(&form)),
            "{form:?} logged"
        );
    }
}

// ── files through the session's own methods (TEST-006) ────────────────────

/// A session sharing files both ways, through grd's init; the capabilities
/// then carry the stream file clip bit (2.2.2.1.1.1), so `init` is spelled
/// out rather than `Shared::init`'s exact bytes.
fn filing() -> Shared {
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::Both);
    o.clipboard_files = true;
    let mut s = logged_in(&o);
    s.server_sends(&GRD_CLIPRDR_CAPS);
    s.server_sends(&RDPECLIP_4_1_2);
    assert_eq!(s.events(), [ClipboardEvent::Started]);
    let sent = s.sent();
    assert_eq!(sent.len(), 2, "our capabilities and the empty list");
    assert_eq!(&sent[0][..2], &[0x07, 0x00], "capabilities first");
    assert_eq!(
        sent[0][20] & 0x04,
        0x04,
        "CB_STREAM_FILECLIP_ENABLED in the general flags"
    );
    assert_eq!(sent[1], EMPTY_LIST);
    s.server_sends(&RDPECLIP_4_1_6);
    assert!(s.events().is_empty());
    assert!(s.sent().is_empty());
    s
}

fn file(name: &str, size: u64) -> ClipboardFile {
    ClipboardFile {
        path: vec![name.to_string()],
        size: Some(size),
        directory: false,
        modified: None,
    }
}

/// A server's File Contents Request (2.2.5.3) with no clipDataId.
fn file_contents_request(stream_id: u32, index: u32, flags: u32, offset: u64, len: u32) -> Vec<u8> {
    let mut body = Vec::new();
    for word in [
        stream_id,
        index,
        flags,
        offset as u32,
        (offset >> 32) as u32,
        len,
    ] {
        body.extend_from_slice(&word.to_le_bytes());
    }
    pdu(0x0008, 0, &body)
}

/// A server's File Contents Response OK (2.2.5.4) carrying `data`.
fn file_contents_response(stream_id: u32, data: &[u8]) -> Vec<u8> {
    pdu(
        0x0009,
        0x0001,
        &[&stream_id.to_le_bytes()[..], data].concat(),
    )
}

/// A CLIPRDR_FILELIST (2.2.5.2.3) of one file, `name` of `size` bytes: the
/// count, then a FILEDESCRIPTORW of 592 bytes with FD_FILESIZE set.
fn remote_file_list(name: &str, size: u64) -> Vec<u8> {
    let mut list = 1u32.to_le_bytes().to_vec();
    list.extend_from_slice(&0x0000_0040u32.to_le_bytes()); // flags: FD_FILESIZE
    list.extend_from_slice(&[0; 32]); // reserved1
    list.extend_from_slice(&0u32.to_le_bytes()); // fileAttributes
    list.extend_from_slice(&[0; 16]); // reserved2
    list.extend_from_slice(&0u64.to_le_bytes()); // lastWriteTime
    list.extend_from_slice(&((size >> 32) as u32).to_le_bytes()); // fileSizeHigh
    list.extend_from_slice(&(size as u32).to_le_bytes()); // fileSizeLow
    let mut file_name = unicode(name);
    file_name.resize(520, 0);
    list.extend_from_slice(&file_name);
    assert_eq!(list.len(), 4 + 592);
    list
}

/// The stream id a File Contents Request the client sent carries, after a
/// check that it is one, for `index`, with `flags`.
fn requested(sent: &[Vec<u8>], index: u32, flags: u32) -> u32 {
    assert_eq!(sent.len(), 1, "{sent:02x?}");
    let request = &sent[0];
    assert_eq!(&request[..2], &[0x08, 0x00], "a File Contents Request");
    assert_eq!(&request[12..16], &index.to_le_bytes(), "lindex");
    assert_eq!(&request[16..20], &flags.to_le_bytes(), "dwFlags");
    u32::from_le_bytes(request[8..12].try_into().unwrap())
}

/// TEST-006 (docs/audit/2026-10-30-full-review/): `RdpSession`'s five
/// file-transfer methods, which only the browser called until now, over the
/// channel. Outward: an offer of files is a list naming the file format, the
/// server's range request comes back as its event, the frontend's bytes are
/// the response under its stream id and a range it cannot read is FAILed.
/// Inward: a remote copy of files is fetched as the list, a size and a range
/// are asked under stream ids of their own and answered as their events, a
/// second ask while one waits is `Busy` and an index past the list is
/// `NoSuchFile`.
#[test]
fn the_sessions_file_methods_reach_the_channel_both_ways() {
    let mut s = filing();
    // Outward: the offer.
    let files = vec![file("notes.txt", 4), file("more.txt", 44)];
    let offer = ClipboardFileOffer::new(files).expect("two well-formed files");
    assert_eq!(
        block_on(s.rdp.share_clipboard_files(offer)).unwrap(),
        ClipboardOffer::Sent
    );
    let sent = s.sent();
    assert_eq!(sent.len(), 1, "one Format List");
    assert_eq!(&sent[0][..2], &[0x02, 0x00]);
    assert!(
        contains(&sent[0], &unicode("FileGroupDescriptorW")),
        "the list names the file format"
    );
    let list_id = u32::from_le_bytes(sent[0][8..12].try_into().unwrap());
    // The server takes it and asks for the list: the packed descriptors.
    s.server_sends(&OK);
    s.server_sends(&data_request(list_id));
    assert_eq!(s.events(), [ClipboardEvent::OfferAnswered { ok: true }]);
    let sent = s.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        &sent[0][..4],
        &[0x05, 0x00, 0x01, 0x00],
        "a Format Data Response OK"
    );
    assert_eq!(&sent[0][8..12], &2u32.to_le_bytes(), "cItems");
    assert_eq!(sent[0].len(), 8 + 4 + 2 * 592);
    // A range request reaches the frontend, whose bytes are the response.
    s.server_sends(&file_contents_request(2, 0, 0x0002, 0, 4));
    assert_eq!(
        s.events(),
        [ClipboardEvent::FileRangeRequested {
            stream_id: 2,
            index: 0,
            offset: 0,
            len: 4
        }]
    );
    assert!(
        s.sent().is_empty(),
        "nothing goes until the frontend answers"
    );
    block_on(s.rdp.file_range(2, b"abcd".to_vec())).unwrap();
    assert_eq!(s.sent(), [file_contents_response(2, b"abcd")]);
    // A range the frontend cannot read: FAIL under its stream id.
    s.server_sends(&file_contents_request(3, 1, 0x0002, 0, 4));
    assert_eq!(
        s.events(),
        [ClipboardEvent::FileRangeRequested {
            stream_id: 3,
            index: 1,
            offset: 0,
            len: 4
        }]
    );
    block_on(s.rdp.file_range_failed(3)).unwrap();
    assert_eq!(s.sent(), [pdu(0x0009, 0x0002, &3u32.to_le_bytes())]);

    // Inward: a remote copy of files, after a key.
    s.press();
    s.server_sends(&named_list(&[(0xC079, "FileGroupDescriptorW")]));
    assert_eq!(s.events(), []);
    let sent = s.sent();
    assert_eq!(
        sent,
        [OK.to_vec(), data_request(0xC079)],
        "the list is fetched"
    );
    s.server_sends(&data_response(&remote_file_list("b.txt", 5)));
    let events = s.events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(
        matches!(&events[0], ClipboardEvent::RemoteFiles(list) if list.len() == 1),
        "{events:?}"
    );
    // An index past the list; then its size, under a stream id of the
    // client's, a second ask waiting on the first.
    assert_eq!(
        block_on(s.rdp.fetch_file_range(5, 0, 1)).unwrap(),
        FileFetch::NoSuchFile
    );
    let FileFetch::Sent {
        stream_id: size_stream,
    } = block_on(s.rdp.fetch_file_size(0)).unwrap()
    else {
        panic!("the size was not asked");
    };
    assert_eq!(requested(&s.sent(), 0, 0x0001), size_stream);
    assert_eq!(block_on(s.rdp.fetch_file_size(0)).unwrap(), FileFetch::Busy);
    s.server_sends(&file_contents_response(size_stream, &5u64.to_le_bytes()));
    assert_eq!(
        s.events(),
        [ClipboardEvent::FileSize {
            stream_id: size_stream,
            index: 0,
            size: 5
        }]
    );
    // Then a range of it.
    let FileFetch::Sent {
        stream_id: range_stream,
    } = block_on(s.rdp.fetch_file_range(0, 0, 5)).unwrap()
    else {
        panic!("the range was not asked");
    };
    assert_eq!(requested(&s.sent(), 0, 0x0002), range_stream);
    assert_ne!(range_stream, size_stream, "a stream id of its own");
    s.server_sends(&file_contents_response(range_stream, b"hello"));
    let events = s.events();
    assert!(
        matches!(
            &events[..],
            [ClipboardEvent::FileData { stream_id, index: 0, offset: 0, bytes }]
                if *stream_id == range_stream && bytes.len() == 5
        ),
        "{events:?}"
    );
}

/// Without the channel each file method answers that there is none, or
/// nothing, and sends nothing.
#[test]
fn without_the_channel_the_file_methods_have_nothing_to_do() {
    let (server, transport) = Harness::new(&Script::with_nla().complete());
    let mut rdp = block_on(RdpSession::login(transport, &options())).unwrap();
    assert!(matches!(next(&mut rdp), Some(RdpEvent::Ready)));
    server.drain_sent();
    let mut s = Shared { rdp, server };
    let offer = ClipboardFileOffer::new(vec![file("a.txt", 1)]).unwrap();
    assert_eq!(
        block_on(s.rdp.share_clipboard_files(offer)).unwrap(),
        ClipboardOffer::NoChannel
    );
    assert_eq!(
        block_on(s.rdp.fetch_file_size(0)).unwrap(),
        FileFetch::NoChannel
    );
    assert_eq!(
        block_on(s.rdp.fetch_file_range(0, 0, 1)).unwrap(),
        FileFetch::NoChannel
    );
    block_on(s.rdp.file_range(1, vec![0])).unwrap();
    block_on(s.rdp.file_range_failed(1)).unwrap();
    assert!(s.sent().is_empty());
}

// ── the text limit ──────────────────────────────────────────────────────

/// The limit is the login's (`LoginOptions::clipboard_text_limit`): 2 MiB
/// unless it says otherwise, kept by a redirected login, held to the
/// ceiling, and changed mid-session by `set_clipboard_text_limit`, from
/// where an offer is measured against the new one. A session with no
/// clipboard has none to change.
#[test]
fn the_text_limit_is_the_logins_and_changes_mid_session() {
    assert_eq!(options().clipboard_text_limit, DEFAULT_CLIPBOARD_TEXT_BYTES);
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::Both);
    o.clipboard_text_limit = 8 << 20;
    assert_eq!(
        o.follow(&remo_core::ServerRedirection::default())
            .clipboard_text_limit,
        8 << 20
    );

    let mut s = both();
    s.init();
    assert_eq!(
        s.rdp.clipboard_text_limit(),
        Some(DEFAULT_CLIPBOARD_TEXT_BYTES)
    );
    let big = "a".repeat(DEFAULT_CLIPBOARD_TEXT_BYTES / 2);
    assert_eq!(
        s.offer(&big),
        ClipboardOffer::TooLarge {
            bytes: DEFAULT_CLIPBOARD_TEXT_BYTES + 2
        }
    );
    assert!(s.rdp.set_clipboard_text_limit(8 << 20));
    assert_eq!(s.rdp.clipboard_text_limit(), Some(8 << 20));
    assert_eq!(s.offer(&big), ClipboardOffer::Sent);
    assert!(s.rdp.set_clipboard_text_limit(usize::MAX));
    assert_eq!(
        s.rdp.clipboard_text_limit(),
        Some(remo_core::MAX_CLIPBOARD_TEXT_BYTES)
    );

    let (_server, transport) = Harness::new(&Script::with_nla().complete());
    let mut none = block_on(RdpSession::login(transport, &options())).unwrap();
    assert!(!none.set_clipboard_text_limit(8 << 20));
    assert_eq!(none.clipboard_text_limit(), None);
}
