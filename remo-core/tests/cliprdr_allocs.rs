#![expect(
    unsafe_code,
    reason = "test code of its own: a scanning allocator or a raw read over bytes the test filled, each block with its SAFETY comment; the workspace denies unsafe so a new block is argued for"
)]
//! What the clipboard channel asks the allocator for, driven through
//! `RdpSession::recv_event` over the scripted server: a counting
//! `#[global_allocator]` measures the most memory the session holds at once
//! while it reads one message (docs/design/2026-09-28-clipboard.md, "Tests
//! in core"). The unit properties on the crate-private parsers bound what a
//! parse returns; only a global allocator sees every buffer on the way,
//! including the ones inside private helpers, and one test binary can have
//! only one, so this file is its own.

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
use remo_core::testing::{
    block_on, mcs_indication, options, poll_once, sent_on_channel, server_chunks, static_channel,
    Harness, Script, Scripted, CLIPRDR_CHANNEL, GRD_CLIPRDR_CAPS, RDPECLIP_4_1_2, RDPECLIP_4_1_6,
};
use remo_core::{
    ClipboardDirection, ClipboardEvent, ClipboardImage, ClipboardOffer, ClipboardText, NotCopied,
    RdpEvent, RdpSession, DEFAULT_CLIPBOARD_TEXT_BYTES, MAX_CLIPBOARD_IMAGE_BYTES,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::task::Poll;

/// The most a reassembled message may hold while a text is awaited in a
/// session with the limit a login has unless it says otherwise.
const TEXT_MESSAGE_LEN: usize = cliprdr_text_message_len(DEFAULT_CLIPBOARD_TEXT_BYTES);

// ── the allocator ──────────────────────────────────────────────────────────

/// Keeps the bytes live at this moment and the most that were live since
/// the last reset.
struct PeakLive;

thread_local! {
    // Per thread, so the tests run in parallel (P-04,
    // docs/audit/2026-11-06-release-review): the session is driven on the
    // test's own thread (`block_on`, `poll_once`) and core starts no thread,
    // so a bound holds only while the measured work allocates here. Signed,
    // since a thread may free what another allocated.
    static LIVE: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
}

fn grew(by: usize) {
    let now = LIVE.get() + by as isize;
    LIVE.set(now);
    if now > PEAK.get() {
        PEAK.set(now);
    }
}

fn shrank(by: usize) {
    LIVE.set(LIVE.get() - by as isize);
}

// SAFETY: every method forwards the same layout (and pointer) to `System`,
// which upholds the `GlobalAlloc` contract; the counters are const-initialised
// thread-locals of a type with no destructor, which never allocate, so the
// allocator does not re-enter itself.
unsafe impl GlobalAlloc for PeakLive {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as above.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            grew(layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as above.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            grew(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) };
        shrank(layout.size());
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: as above.
        let new = unsafe { System.realloc(ptr, layout, new_size) };
        if !new.is_null() {
            // A move holds both buffers for a moment, which `System` does
            // not say; counting the new one before the old one goes is the
            // larger answer, and the one a bound should hold.
            grew(new_size);
            shrank(layout.size());
        }
        new
    }
}

#[global_allocator]
static ALLOC: PeakLive = PeakLive;

/// Run `f` and return its value with the most bytes that were live at once
/// during it, over what was live when it started. The count is this thread's,
/// so the measured work must allocate on the thread that calls this, as the
/// scripted session does.
fn peak_during<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let base = LIVE.get();
    PEAK.set(base);
    let value = f();
    let peak = usize::try_from(PEAK.get() - base).unwrap_or(0);
    (value, peak)
}

/// The count is live on the test's own thread: a buffer made inside
/// [`peak_during`] is seen whole. This is what lets the other tests, which no
/// longer share a lock, run in parallel.
#[test]
fn the_count_sees_this_threads_allocations() {
    let (buffer, peak) = peak_during(|| vec![1u8; 1 << 20]);
    assert!(
        peak >= buffer.len(),
        "{peak} bytes seen for a {}-byte buffer",
        buffer.len()
    );
}

// ── the session ────────────────────────────────────────────────────────────

/// A session that shares the clipboard with grd's init done: long names on,
/// and a key pressed, so the next list with text is fetched.
fn ready() -> (RdpSession<Scripted>, Harness) {
    ready_with(false)
}

/// The same, with images fetched too.
fn ready_with(images: bool) -> (RdpSession<Scripted>, Harness) {
    let (server, transport) = Harness::new(&Script::with_clipboard(true).complete());
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::Both);
    o.clipboard_images = images;
    let mut rdp = block_on(RdpSession::login(transport, &o)).expect("the scripted login");
    for pdu in [&GRD_CLIPRDR_CAPS[..], &RDPECLIP_4_1_2, &RDPECLIP_4_1_6] {
        server.push(&static_channel(CLIPRDR_CHANNEL, pdu));
    }
    events(&mut rdp);
    block_on(rdp.send_key_down(0, 0x2E)).unwrap();
    server.drain_sent();
    (rdp, server)
}

/// Every clipboard event `recv_event` has until it waits for the server.
fn events(rdp: &mut RdpSession<Scripted>) -> Vec<ClipboardEvent> {
    let mut out = Vec::new();
    loop {
        let mut fut = Box::pin(rdp.recv_event());
        match poll_once(&mut fut) {
            Poll::Ready(Ok(RdpEvent::Clipboard(e))) => out.push(e),
            Poll::Ready(Ok(_)) => {}
            Poll::Ready(Err(e)) => panic!("recv_event failed: {e}"),
            Poll::Pending => return out,
        }
    }
}

/// CLIPRDR_HEADER (MS-RDPECLIP 2.2.1) and `body`.
fn pdu(msg_type: u16, msg_flags: u16, body: &[u8]) -> Vec<u8> {
    let mut p = msg_type.to_le_bytes().to_vec();
    p.extend_from_slice(&msg_flags.to_le_bytes());
    p.extend_from_slice(&(body.len() as u32).to_le_bytes());
    p.extend_from_slice(body);
    p
}

/// gnome-remote-desktop's chunk length, VCChunkSize (spike A).
const GRD_CHUNK: usize = 16_256;

/// The most a Format Data Response at the cap may cost at once, in
/// hundredths of the cap: the measured peak, rounded up, so that a change
/// that costs more fails here and one that costs less is seen to, and lowers
/// it. The reassembly's buffer is a cap, and the data is read in it, its
/// header drained in place; the decoded text, sized before it is collected,
/// is at most 3/2 of the data: 2.5 caps, with about 25 KB of chunks passing
/// through.
///
/// Measured on 2026-10-01: 2,646,563 bytes, 2.524 times the cap, and
/// 2,646,561 for a text the mode shortens. Before, with the parse's copy of
/// the data a cap of its own: 3,695,139 bytes, 3.524 times the cap, and
/// 3,695,137 for a text the mode shortens, which is held to the same since
/// the clean-up works in the decoded text's own buffer. Before, measured on
/// the same texts with a closing NUL (3 bytes less at that code): 5,268,003
/// bytes, 5.024 times, while the decoder's `String` grew by doubling and held
/// 1 MiB and 2 MiB at once on its last step; for the shortened text
/// 7,365,155, 7.024 times, with the clean-up's copy grown by doubling as
/// well, past the 6 this file allowed every message at the cap before it
/// measured that case, and 6,840,862, 6.524 times, once the decoded text was
/// sized. A Format List at the cap is held to the same as well (13 times it,
/// parsed into a `Vec<Format>` on 2026-09-29, a parsed form that outgrows its
/// bytes).
const RESPONSE_PEAK: usize = 253;

/// The same for an ASCII text at the cap, a cap less than [`RESPONSE_PEAK`]
/// since its decoded text is half the data and not 3/2 of it. Measured on
/// 2026-10-01: 1,597,987 bytes, 1.524 times the cap; 2,646,563, 2.524
/// times, with the parse's copy.
const ASCII_RESPONSE_PEAK: usize = 153;

/// Holds `peak`, the most bytes live at once while `what` was read, to
/// `hundredths` of the cliprdr reassembly cap.
fn assert_peak_within(peak: usize, hundredths: usize, what: &str) {
    assert!(
        peak * 100 <= hundredths * TEXT_MESSAGE_LEN,
        "{peak} bytes live at once for {what}, {} hundredths of the \
         {TEXT_MESSAGE_LEN}-byte cap, where {hundredths} are allowed",
        (peak * 100).div_ceil(TEXT_MESSAGE_LEN)
    );
}

/// The most bytes live at once while a session reads a Format Data Response
/// whose data is `units`, sent in grd's chunks as the answer to a fetch of
/// 13, and the events it made.
fn response_peak(units: &[u16]) -> (Vec<ClipboardEvent>, usize) {
    let (mut rdp, server) = ready();
    server.push(&static_channel(
        CLIPRDR_CHANNEL,
        &pdu(0x0002, 0, &[13, 0, 0, 0, 0, 0]),
    ));
    events(&mut rdp);
    server.drain_sent();
    let data: Vec<u8> = units.iter().copied().flat_map(u16::to_le_bytes).collect();
    let answer = pdu(0x0005, 0x0001, &data);
    assert!(answer.len() <= TEXT_MESSAGE_LEN);
    server.push(&server_chunks(CLIPRDR_CHANNEL, &answer, GRD_CHUNK));
    drop((data, answer));
    peak_during(|| events(&mut rdp))
}

/// The data that decodes largest at the text cap: U+20AC, three bytes of
/// UTF-8 for its one unit, and no closing NUL. The decoder reads to the
/// first NUL or the end and the handler holds only the data's length to the
/// cap, so a response without one is a unit longer than one with it.
fn euros_at_the_cap() -> Vec<u16> {
    let units = vec!['€' as u16; DEFAULT_CLIPBOARD_TEXT_BYTES / 2];
    assert_eq!(2 * units.len(), DEFAULT_CLIPBOARD_TEXT_BYTES);
    units
}

// ── the cases ──────────────────────────────────────────────────────────────

/// A chain whose first chunk announces 4 GiB, the most CHANNEL_PDU_HEADER's
/// length can say (MS-RDPBCGR 2.2.6.1.1), is dropped at that chunk: nothing
/// is sized by the announcement, and what the rest of it costs is the chunks
/// passing through, a few copies of 16 KB. The answer it was is reported.
#[test]
fn a_chain_announcing_4_gib_allocates_nothing_near_it() {
    let (mut rdp, server) = ready();
    server.push(&static_channel(
        CLIPRDR_CHANNEL,
        &pdu(0x0002, 0, &[13, 0, 0, 0, 0, 0]),
    ));
    events(&mut rdp);
    server.drain_sent();
    let mut data = vec![0x41; GRD_CHUNK];
    // A Format Data Response's msgType, as its first chunk would open: a
    // dropped chain of another kind answers no request (CH-17).
    data[..2].copy_from_slice(&0x0005u16.to_le_bytes());
    for flags in [0x01u32, 0, 0, 0, 0, 0, 0, 0x02] {
        let mut chunk = u32::MAX.to_le_bytes().to_vec();
        chunk.extend_from_slice(&flags.to_le_bytes());
        chunk.extend_from_slice(&data);
        server.push(&mcs_indication(CLIPRDR_CHANNEL, &chunk));
    }
    let (got, peak) = peak_during(|| events(&mut rdp));
    assert!(
        peak < TEXT_MESSAGE_LEN / 8,
        "{peak} bytes live at once for a chain that was never buffered"
    );
    assert!(matches!(
        got[..],
        [ClipboardEvent::NotCopied(NotCopied::TooLarge { .. })]
    ));
}

/// A Format Data Response at the text cap, in grd's chunks, of the text that
/// decodes largest. Three bytes of UTF-8 is the most one UTF-16 unit decodes
/// to: so is every unit from U+0800 up that is not a surrogate, and a lone
/// surrogate, which becomes U+FFFD, while a pair is four bytes for two units,
/// U+0080 to U+07FF two, ASCII one and a CR-LF one for two. This text, with
/// no closing NUL to spend a unit on, is the longest any response at the cap
/// decodes to. What is live at once: the reassembly's buffer, which the
/// data is read in, and the decoded text, and nothing that grows with the
/// text past those.
#[test]
fn a_response_at_the_cap_costs_a_small_multiple_of_it() {
    let units = euros_at_the_cap();
    let (got, peak) = response_peak(&units);
    match &got[..] {
        [ClipboardEvent::RemoteText(text)] => assert_eq!(text.len(), 3 * units.len()),
        _ => panic!("expected the remote text, got {got:?}"),
    }
    assert_peak_within(peak, RESPONSE_PEAK, "a response at the cap");
}

/// The same response with an ESC for its first character, which `strip`,
/// the session's mode, removes, so that the clean-up has a character to take
/// out and not only a text to hand back. One removed character of one byte
/// leaves the longest text a removal can, which made it the worst case while
/// the clean-up collected a copy; it holds the clean-up to its own buffer.
#[test]
fn a_response_at_the_cap_the_mode_shortens_costs_a_small_multiple_of_it() {
    let mut units = euros_at_the_cap();
    units[0] = 0x1B;
    let (got, peak) = response_peak(&units);
    match &got[..] {
        [ClipboardEvent::RemoteText(text)] => assert_eq!(text.len(), 3 * (units.len() - 1)),
        _ => panic!("expected the remote text, got {got:?}"),
    }
    assert_peak_within(
        peak,
        RESPONSE_PEAK,
        "a response at the cap the mode shortens",
    );
}

/// A response at the cap of ASCII, which decodes to half the data's bytes,
/// where the euro text decodes to the 3/2 bound itself. It holds the decoded
/// text to the size the decoder counts: a `String` sized by the bound, or by
/// the data's length, costs the same as the count in the euro case and a cap
/// or half a cap more here.
#[test]
fn a_response_at_the_cap_holds_its_text_at_its_own_size() {
    let units = vec![u16::from(b'a'); DEFAULT_CLIPBOARD_TEXT_BYTES / 2];
    let (got, peak) = response_peak(&units);
    match &got[..] {
        [ClipboardEvent::RemoteText(text)] => assert_eq!(text.len(), units.len()),
        _ => panic!("expected the remote text, got {got:?}"),
    }
    assert_peak_within(peak, ASCII_RESPONSE_PEAK, "an ASCII response at the cap");
}

/// A Format List at the cap, of the smallest long-name entries there are,
/// an id and a lone NUL: six bytes on the wire each (MS-RDPECLIP
/// 2.2.3.1.2.1), with CF_UNICODETEXT last. MS-RDPECLIP sets no limit on the
/// entries, so none is refused: the list is walked whole, 13 is found at its
/// end and fetched, and it is held to the multiple a response is held to. A
/// parse that kept every entry as a `Format` would hold about five times
/// the list's bytes in entries alone.
#[test]
fn a_format_list_at_the_cap_costs_what_a_response_does() {
    let (mut rdp, server) = ready();
    let entries = (MAX_CLIPRDR_MESSAGE_LEN - 8) / 6;
    let body: Vec<u8> = (0..entries as u32)
        .map(|i| {
            if i + 1 == entries as u32 {
                13
            } else {
                0xC000 + i % 0x1000
            }
        })
        .flat_map(|id| [&id.to_le_bytes()[..], &[0, 0]].concat())
        .collect();
    let listed = pdu(0x0002, 0, &body);
    assert!(listed.len() <= MAX_CLIPRDR_MESSAGE_LEN);
    server.push(&server_chunks(CLIPRDR_CHANNEL, &listed, GRD_CHUNK));
    drop((body, listed));
    let (got, peak) = peak_during(|| events(&mut rdp));
    assert_peak_within(peak, RESPONSE_PEAK, "a list at the cap");
    // Its kinds reported, a copy of the person's, text found at the end of
    // the walk.
    assert_eq!(
        got,
        [ClipboardEvent::RemoteList {
            text: true,
            image: false,
            files: false,
            other: true,
            intent: true,
        }]
    );
    let answered: Vec<Vec<u8>> = sent_on_channel(&server.drain_sent(), CLIPRDR_CHANNEL)
        .into_iter()
        .map(|chunk| chunk.data)
        .collect();
    assert_eq!(
        answered,
        [
            RDPECLIP_4_1_6.to_vec(),
            [4, 0, 0, 0, 4, 0, 0, 0, 13, 0, 0, 0].to_vec()
        ],
        "answered OK, and 13 fetched"
    );
}

#[test]
fn an_offer_past_the_cap_is_refused_before_it_is_copied() {
    // CH-59: an offer was normalised, a copy of the whole text when it holds
    // a CR, before its size was checked, so a large local clipboard was
    // held twice to be refused.
    let (mut rdp, _server) = ready();
    let text = ClipboardText::from("ab\r\n".repeat(DEFAULT_CLIPBOARD_TEXT_BYTES));
    let (outcome, peak) = peak_during(|| block_on(rdp.share_clipboard_text(&text)).unwrap());
    assert!(
        matches!(outcome, ClipboardOffer::TooLarge { .. }),
        "{outcome:?}"
    );
    assert!(
        peak < text.as_str().len() / 8,
        "{peak} bytes live at once to refuse a {}-byte offer",
        text.as_str().len()
    );
}

// ── images (docs/design/2026-10-17-clipboard-images.md) ────────────────────

/// The most an image response at the image cap may cost at once, in
/// hundredths of the image message cap, measured as [`RESPONSE_PEAK`] is.
/// A PNG is passed through in the reassembly's own buffer, its header
/// drained in place, so it costs that buffer and the chunks passing through:
/// the design's target was 1.05 times the cap.
///
/// Measured on 2026-10-18: 33,603,866 bytes, 1.002 times the image message
/// cap.
const PNG_RESPONSE_PEAK: usize = 101;

/// The same for a CF_DIB at the cap, whose RGBA is as large as its bits: the
/// reassembly's buffer and the RGBA, about twice the cap, the design's
/// target 2.05.
///
/// Measured on 2026-10-18: 67,119,575 bytes, 2.001 times the image message
/// cap.
const DIB_RESPONSE_PEAK: usize = 201;

fn assert_image_peak_within(peak: usize, hundredths: usize, what: &str) {
    assert!(
        peak * 100 <= hundredths * MAX_CLIPRDR_IMAGE_MESSAGE_LEN,
        "{peak} bytes live at once for {what}, {} hundredths of the \
         {MAX_CLIPRDR_IMAGE_MESSAGE_LEN}-byte image cap, where {hundredths} are allowed",
        (peak * 100).div_ceil(MAX_CLIPRDR_IMAGE_MESSAGE_LEN)
    );
}

/// The most bytes live at once while a session with images reads `data` as
/// the answer to a fetch of the image `list` offers, in grd's chunks.
fn image_peak(list_body: &[u8], data: Vec<u8>) -> (Vec<ClipboardEvent>, usize) {
    let (mut rdp, server) = ready_with(true);
    server.push(&static_channel(CLIPRDR_CHANNEL, &pdu(0x0002, 0, list_body)));
    events(&mut rdp);
    server.drain_sent();
    let answer = pdu(0x0005, 0x0001, &data);
    assert!(answer.len() <= MAX_CLIPRDR_IMAGE_MESSAGE_LEN);
    server.push(&server_chunks(CLIPRDR_CHANNEL, &answer, GRD_CHUNK));
    drop((data, answer));
    peak_during(|| events(&mut rdp))
}

/// A PNG response of exactly the image cap, its IHDR declaring the most
/// pixels the cap allows, 2048 x 4096.
#[test]
fn a_png_at_the_image_cap_costs_about_the_cap() {
    let mut data = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    data.extend_from_slice(&13u32.to_be_bytes());
    data.extend_from_slice(b"IHDR");
    data.extend_from_slice(&2048u32.to_be_bytes());
    data.extend_from_slice(&4096u32.to_be_bytes());
    data.resize(MAX_CLIPBOARD_IMAGE_BYTES, 0x5A);
    // 0xD011 "image/png", as grd lists it.
    let mut list = 0xD011u32.to_le_bytes().to_vec();
    list.extend("image/png\0".encode_utf16().flat_map(u16::to_le_bytes));
    let (got, peak) = image_peak(&list, data);
    match &got[..] {
        [ClipboardEvent::RemoteImage(ClipboardImage::Png { png, .. })] => {
            assert_eq!(png.len(), MAX_CLIPBOARD_IMAGE_BYTES);
        }
        _ => panic!("expected the PNG, got {got:?}"),
    }
    assert_image_peak_within(peak, PNG_RESPONSE_PEAK, "a PNG at the cap");
}

/// A CF_DIB response at the image cap: 2048 x 4095 at 32 bpp, a 40-byte
/// header and 33,546,240 bytes of bits, decoded to as many bytes of RGBA.
#[test]
fn a_dib_at_the_image_cap_costs_about_twice_the_cap() {
    let (w, h) = (2048u32, 4095u32);
    let mut data = 40u32.to_le_bytes().to_vec();
    data.extend_from_slice(&w.to_le_bytes());
    data.extend_from_slice(&h.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&32u16.to_le_bytes());
    data.extend_from_slice(&[0; 24]);
    data.resize(40 + (w * h * 4) as usize, 0x77);
    assert!(data.len() <= MAX_CLIPBOARD_IMAGE_BYTES);
    let (got, peak) = image_peak(&[8, 0, 0, 0, 0, 0], data);
    match &got[..] {
        [ClipboardEvent::RemoteImage(ClipboardImage::Rgba { pixels, .. })] => {
            assert_eq!(pixels.len(), (w * h * 4) as usize);
        }
        _ => panic!("expected the pixels, got {got:?}"),
    }
    assert_image_peak_within(peak, DIB_RESPONSE_PEAK, "a DIB at the cap");
}

/// With images on and only text awaited, the text's guarantee holds: a
/// chain announcing 2 MiB is dropped at its FIRST, nothing sized by it.
#[test]
fn with_images_on_a_text_chain_past_the_text_cap_allocates_nothing_near_it() {
    let (mut rdp, server) = ready_with(true);
    server.push(&static_channel(
        CLIPRDR_CHANNEL,
        &pdu(0x0002, 0, &[13, 0, 0, 0, 0, 0]),
    ));
    events(&mut rdp);
    server.drain_sent();
    let answer = pdu(
        0x0005,
        0x0001,
        &vec![0x41; 2 * DEFAULT_CLIPBOARD_TEXT_BYTES],
    );
    server.push(&server_chunks(CLIPRDR_CHANNEL, &answer, GRD_CHUNK));
    drop(answer);
    let (got, peak) = peak_during(|| events(&mut rdp));
    assert!(
        peak < TEXT_MESSAGE_LEN / 8,
        "{peak} bytes live at once for a text chain that was never buffered"
    );
    assert!(matches!(
        got[..],
        [ClipboardEvent::NotCopied(NotCopied::TooLarge { .. })]
    ));
}

// ── the send side ──────────────────────────────────────────────────────────

/// A transport that forgets what it is sent, so the recording is not what
/// the measurement holds; it reads only the Attach User Confirm.
struct Discard {
    inbox: Vec<u8>,
}

#[async_trait::async_trait(?Send)]
impl remo_core::protocol::Transport for Discard {
    async fn send(&mut self, _data: &[u8]) -> Result<(), remo_core::RdpError> {
        Ok(())
    }

    async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, remo_core::RdpError> {
        if self.inbox.len() < n {
            return Err(remo_core::RdpError::Closed);
        }
        Ok(self.inbox.drain(..n).collect())
    }

    async fn close(&mut self) {}

    async fn start_tls(&mut self) -> Result<Vec<u8>, remo_core::RdpError> {
        Ok(Vec::new())
    }
}

/// A static channel message's chunks leave through one send buffer of at
/// most `MAX_SEND_LEN` (CLAUDE.md, "A static channel message's chunks leave
/// together"), each frame built as it goes in: never a copy of the whole
/// message at each layer, which a 32 MiB image answer made 70 MB more in a
/// tab whose memory never shrinks (the review of the batching, 2026-10-23).
#[test]
fn a_long_message_leaves_through_one_send_buffer() {
    use remo_core::protocol::t125::mcs::McsClient;
    use remo_core::protocol::tpkt::{Tpkt, MAX_SEND_LEN};
    use remo_core::protocol::x224::X224;
    let chunks: Vec<Vec<u8>> = (0..2_000u32).map(|n| vec![n as u8; 1_608]).collect();
    let inbox = remo_core::testing::attach_user_confirm(7);
    let mut mcs = McsClient::new(X224::new(Tpkt::new(Discard { inbox })));
    block_on(mcs.recv_attach_user_confirm()).expect("the confirm");
    let (sent, peak) = peak_during(|| block_on(mcs.send_data_chunks(1006, &chunks)));
    sent.expect("the chunks go");
    assert!(
        peak < 4 * MAX_SEND_LEN,
        "{peak} bytes held to send a {}-byte message",
        chunks.len() * 1_608
    );
}
