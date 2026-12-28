//! Input from the page to the session task: the `RdpController` handle JS
//! holds, the events it queues, and the coalescing the task applies before
//! sending them.

use crate::link::Link;
use crate::login::MonitorRequest;
use crate::socket::Traffic;
use futures_channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use remo_core::{
    ClipboardControls, ClipboardDirection, ClipboardFileOffer, ClipboardImageOffer,
    ClipboardTextOffered, ClipboardTextPieces, EncodedFormat, DEFAULT_CLIPBOARD_TEXT_BYTES,
};
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

/// A rectangle of a decoded picture as the page read it
/// ([`InputEvent::PicturePixels`]). It is what was on the remote screen, so
/// its `Debug` says how many bytes and never which.
#[derive(Clone, PartialEq, Eq)]
pub struct Pixels(pub Vec<u8>);

impl std::fmt::Debug for Pixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pixels({} bytes)", self.0.len())
    }
}

/// One thing the page did, on its way from a DOM listener to the session
/// task. The variants are the `RdpController` methods one for one; the task
/// turns each into the `RdpSession` call of the same name.
///
/// The queue between the two is unbounded, so an event never blocks a DOM
/// handler, and the task may find a whole burst waiting. That is what
/// `coalesce_mouse_moves` is for, and it is why the values here are already
/// in the protocol's terms rather than the DOM's: nothing between the
/// listener and the wire reinterprets them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputEvent {
    /// A key was pressed. Auto-repeat is a stream of these with no
    /// intervening `KeyUp`, which is what the server expects.
    KeyDown {
        /// `TS_KEYBOARD_EVENT` keyboardFlags (MS-RDPBCGR 2.2.8.1.1.3.1.1.1),
        /// as `static/input.mjs` derives them from `KeyboardEvent.code`:
        /// `KBDFLAGS_EXTENDED` (0x0100) for the keys behind an E0 prefix --
        /// the arrows, Right Ctrl and Alt, Insert..PgDn, keypad Enter and
        /// the Windows keys -- and `KBDFLAGS_EXTENDED1` (0x0200) for the
        /// Pause sequence's Ctrl. The down/release bits are not here; the
        /// variant is what says which it is.
        flags: u16,
        /// PC/XT set 1 make code, without the E0 prefix that `flags`
        /// carries. On its own it does not identify a key: Enter and keypad
        /// Enter are both 0x1C and differ only in `flags`, which is why the
        /// page keys its held-key set on the pair.
        scancode: u8,
    },
    /// `flags` repeats the press's flags (`KBDFLAGS_EXTENDED` for E0 keys);
    /// without them the server releases a different scancode.
    KeyUp {
        /// The same value `KeyDown` carried for this key, not what the
        /// release event happens to look like: a release with the extended
        /// bit dropped releases the unextended key and leaves the real one
        /// held down on the server.
        flags: u16,
        /// The same make code `KeyDown` carried.
        scancode: u8,
    },
    /// A key pressed and released at once, both in one Input PDU, so the
    /// network cannot part them (docs/design/2026-10-28-steady-typing.md).
    KeyTap {
        /// What `KeyDown` would carry for this key; the release repeats it.
        flags: u16,
        /// The make code `KeyDown` would carry.
        scancode: u8,
    },
    /// A character typed, one UTF-16 code unit pressed and released as
    /// Unicode keyboard events (MS-RDPBCGR 2.2.8.1.2.2.2) in one Input PDU:
    /// what a phone's keyboard and Keys give
    /// (docs/design/2026-10-20-phone-step-3.md). Never a press alone, since
    /// a character is never held: a press whose release was lost with the
    /// connection stayed down on the remote desktop, which repeated it
    /// (docs/design/2026-11-04-typing-modes.md, the revision of 2026-12-07).
    UnicodeTap {
        /// The UTF-16 code unit; a character past U+FFFF is two of these.
        code: u16,
    },
    /// `TS_SYNC_EVENT`: the client's toggle-key state (`TS_SYNC_*` bits).
    Sync {
        /// `TS_SYNC_*` toggle state: bit 0 Scroll Lock, bit 1 Num Lock,
        /// bit 2 Caps Lock (MS-RDPBCGR 2.2.8.1.1.3.1.1.5). It is the state
        /// the lock is *in*, not a change to it, so the page sends this on
        /// focus and after a lock key to stop the two sides drifting.
        flags: u32,
    },
    /// The pointer moved. Consecutive ones collapse; see
    /// `coalesce_mouse_moves`.
    MouseMove {
        /// Horizontal position in desktop pixels, not canvas pixels: the
        /// page maps a pointer event through core's chain before it gets
        /// here, `OneCanvas.pointer` for one monitor and A and the `Desk`'s
        /// `pointer` in Use all screens, so a canvas shown at another size
        /// still points where the user sees the cursor.
        x: u16,
        /// Vertical position in desktop pixels, on the same terms as `x`.
        y: u16,
    },
    /// A mouse button changed state.
    MouseButton {
        /// RDP button number: 1 left, 2 right, 3 middle, 4 and 5 the side
        /// buttons (`PTRXFLAGS_BUTTON1`/`2`). This is not
        /// `MouseEvent.button`, which numbers them from 0 and puts middle
        /// second; `static/input.mjs` maps between them. The core ignores
        /// any other number rather than erroring.
        button: u8,
        /// `true` for a press, `false` for a release. The page tracks which
        /// buttons it has pressed so it can release them on blur; a button
        /// released while the tab has no focus never reaches a listener,
        /// and the server would hold it down for the rest of the session.
        down: bool,
        /// Horizontal position, as in `MouseMove`. A button event carries
        /// one because `TS_POINTER_EVENT` always does, so a click lands
        /// where the page says even if no move preceded it.
        x: u16,
        /// Vertical position, on the same terms as `x`.
        y: u16,
    },
    /// The vertical wheel turned.
    MouseWheel {
        /// Rotation in the wheel's own units, 120 per notch
        /// (`PTRFLAGS_WHEEL`, MS-RDPBCGR 2.2.8.1.1.3.1.1.3); negative is
        /// towards the user. The page accumulates DOM `deltaY`, which comes
        /// in pixels, lines or pages depending on `deltaMode` and the
        /// device, into whole notches, so a trackpad's fractional scrolling
        /// does not arrive as a stream of nothing. No position travels with
        /// it: the server applies it wherever it last saw the pointer.
        delta: i16,
    },
    /// The horizontal wheel or a sideways trackpad gesture.
    MouseHWheel {
        /// Rotation in units of 120 per notch, negative is left, on the
        /// same terms as `MouseWheel::delta`.
        delta: i16,
    },
    /// The page's decoder lost sync: ask the server for a keyframe.
    ForceRefresh,
    /// The page is done with one H.264 chunk of RDPGFX frame `frame_id`:
    /// decoded it, or dropped it. The session acknowledges a frame once all
    /// its chunks are reported, which is what keeps the server from running
    /// ahead of the page's decoder (`docs/design/2026-09-23-frame-acks.md`).
    FrameDecoded {
        /// The `frameId` `onH264` was given with the chunk.
        frame_id: u32,
    },
    /// The pixels of a kept picture core asked for (`onPicture`'s `read`),
    /// or none where the page's decoder gave none: core puts them on the
    /// surface it composes and goes on with what waited behind the read
    /// (`docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md`).
    PicturePixels {
        /// The `ticket` of the read.
        ticket: u32,
        /// The rectangle asked for, red first, four bytes a pixel.
        pixels: Option<Pixels>,
    },
    /// Ask the server for a different desktop size (MS-RDPEDISP). Carried
    /// on the input channel like every other event, so it cannot race the
    /// `recv_event` future the session loop drops on input. In a session that
    /// asked for one desktop, every redirected login asks for it too,
    /// whether or not it is ever sent (`SessionLogin::resize`), and one that
    /// display control cannot take yet is held until it can.
    DesktopSize {
        /// Width in pixels. The core checks it against the spec and the
        /// server's caps; nothing here assumes either.
        width: u16,
        /// Height in pixels.
        height: u16,
        /// The display's pixel ratio as a percentage (a Retina screen is
        /// 200), or 0 to decline. The session task turns it into the scale
        /// to ask for by core's rule, `PixelRatio::scale_to_ask`, given the
        /// scale the desktop was last asked for
        /// (`SessionLogin::resize_scale`), so the page can pass what it
        /// measured without knowing the spec's limits: past 100 the percent
        /// clamped into MS-RDPEDISP 2.2.2.2.1's range, and from 1 to 100 no
        /// scale, unless the desktop was last asked for one over 100%,
        /// which is asked back to 100%. 0 asks for no scale whatever the
        /// desktop has.
        scale: u32,
    },
    /// The desktop the page wants is the one running, so nothing is asked of
    /// the server, but it is still what every redirected login of a
    /// one-desktop session asks for (`SessionLogin::resize`), in place of a
    /// size asked earlier and never answered, and a size held until display
    /// control is ready is not sent. On the input channel for the reason
    /// `DesktopSize` is, and so that it replaces the `DesktopSize` queued
    /// before it and not one queued after.
    KeepDesktopSize {
        /// Width in pixels, as `DesktopSize` has it.
        width: u16,
        /// Height in pixels.
        height: u16,
        /// The display's pixel ratio as a percent, as `DesktopSize` has it,
        /// which becomes the next login's scale by login's rule
        /// (`login_scale`): none for 0 or 100.
        scale: u32,
    },
    /// Ask the server for a layout of several monitors (MS-RDPEDISP
    /// 2.2.2.2): Use all screens' window mode, when its tab's window has
    /// changed size (item 7 of the browser multi-monitor design). On the
    /// input channel for the reason `DesktopSize` is. Once the task has
    /// taken it as the session's layout (`SessionLogin::relayout`, which
    /// takes a layout MS-RDPBCGR 2.2.1.3.6 allows in a session that asked
    /// for monitors, and nothing else), every redirected login asks for it
    /// too, whether or not it is ever sent.
    MonitorLayout {
        /// The monitors as `connect()`'s `monitors` gives them, in device
        /// pixels relative to the primary's corner, each scale a percent.
        /// Whether they make a layout is the task's to check, as the login's
        /// are checked in `connect`, not the queue's.
        monitors: Vec<MonitorRequest>,
    },
    /// Offer the local clipboard's text to the remote (MS-RDPECLIP
    /// 3.1.4.1), which grd fetches as soon as its list arrives: the page's
    /// paste event, on the one queue so that an offer queued before the
    /// paste chord's keys goes out before them
    /// (docs/design/2026-09-28-clipboard.md, "From this computer to the
    /// remote"). What became of it goes to `onClipboard`.
    ClipboardText {
        /// The text as core's pieces, counted and encoded already, in the
        /// call for a text within a slice and a piece a task for a larger
        /// one ([`paste`](crate::paste)): a `{:?}` of the queue prints its
        /// size and never the text.
        text: ClipboardTextPieces,
    },
    /// Offer the local clipboard's image to the remote, as
    /// [`ClipboardText`](Self::ClipboardText) offers a text: on the one
    /// queue, ahead of the paste chord's keys the page holds back for it
    /// (D6 of docs/design/2026-10-17-clipboard-images.md). `None` for pixels
    /// that built no offer, which the session reports as an empty offer in
    /// its place rather than the controller throwing.
    ClipboardImage {
        /// The offer, whose `Debug` prints its dimensions and two lengths
        /// and never the bytes.
        offer: Option<ClipboardImageOffer>,
    },
    /// Which way clipboard text may cross from now on: a filter this client
    /// applies, which no PDU carries, so it can change mid-session. On the
    /// one queue, so an offer queued before it is filtered by the direction
    /// it was made under.
    ClipboardDirection {
        /// The new direction; whether the session has the channel at all
        /// was settled at login.
        direction: ClipboardDirection,
    },
    /// Which control characters remote text loses from now on: a filter
    /// core applies before the page sees a text, which no PDU carries, so
    /// it can change mid-session. On the one queue, so a text already asked
    /// for is cleaned under the mode the page had set before it.
    ClipboardControls {
        /// The new mode.
        controls: ClipboardControls,
    },
    /// A large text the page offered, still being taken in pieces
    /// ([`paste`](crate::paste)), is given up for a newer offer, which
    /// follows this on the queue: the page hears of it as an offer that was
    /// not sent (`outcome: 'given-up'`), in its place among the offers, so
    /// that the page's count of what it offered stays the session's.
    ClipboardTextGivenUp,
    /// The largest text that crosses either way from now on, in bytes on
    /// the wire: a limit core applies to an offer and to a remote text,
    /// which no PDU carries, so it can change mid-session. On the one
    /// queue, so an offer made before the change is measured against the
    /// limit it was made under.
    ClipboardTextLimit {
        /// The new limit.
        bytes: usize,
    },
    /// Empty the remote clipboard: core's offer of the empty text, a Format
    /// List of CF_UNICODETEXT alone whose request gets the closing NUL
    /// alone (docs/design/2026-10-24-file-transfer-settings.md, 4). On the
    /// one queue, as an offer is, so it replaces an offer queued before it
    /// and is replaced by one queued after; what became of it goes to
    /// `onClipboard` as an offer's outcome.
    ClipboardClear,
    /// Offer files to the remote, as a text or an image is offered: on the
    /// one queue, ahead of the paste chord's keys
    /// (docs/design/2026-10-22-files-through-the-clipboard.md, 9). `None`
    /// for a list that built no offer, reported as an empty offer.
    ClipboardFiles {
        /// The offer, whose `Debug` prints a count and a size.
        offer: Option<ClipboardFileOffer>,
    },
    /// Ask the remote for a range of a file of the list last delivered, or
    /// its size (`len` `None`). What became of it goes to `onClipboard` as
    /// `{ kind: 'fetch', ... }`.
    FetchFile {
        /// The list's entry.
        index: usize,
        /// The range's start.
        offset: u64,
        /// The range's length, or `None` for the size.
        len: Option<u32>,
    },
    /// The page's answer to the server's request for a range of an offered
    /// file: the bytes, or `None` for FAIL.
    FileRange {
        /// The request it answers.
        stream_id: u32,
        /// The bytes, or none.
        bytes: Option<Vec<u8>>,
    },
    /// The person shares a camera (`add_camera`), under the page's id, with
    /// the media types it offers
    /// (docs/design/2026-12-03-camera-microphone-and-usb.md).
    AddCamera {
        /// The page's id for it.
        camera: remo_core::protocol::rdpecam::CameraId,
        /// The camera's name, as the remote desktop's applications show it.
        name: String,
        /// What it offers.
        media_types: Vec<remo_core::protocol::rdpecam::MediaType>,
    },
    /// The person stopped sharing a camera (`remove_camera`).
    RemoveCamera {
        /// The page's id for it.
        camera: remo_core::protocol::rdpecam::CameraId,
    },
    /// One access unit for a sample the server asked for, or `None` for one
    /// that could not be made (`camera_sample`, `camera_sample_failed`).
    CameraSample {
        /// The camera.
        camera: remo_core::protocol::rdpecam::CameraId,
        /// The stream.
        stream: u8,
        /// The person's camera picture, printed by its length.
        bytes: Option<crate::devices::DeviceBytes>,
    },
    /// One packet of the microphone (`microphone_data`).
    MicrophoneData {
        /// The person's microphone, printed by its length.
        bytes: crate::devices::DeviceBytes,
    },
    /// The person shares a USB device (`usb_add`).
    UsbAdd {
        /// The page's id for it.
        device: remo_core::protocol::rdpeusb::UsbId,
        /// Its descriptors and strings.
        info: Box<crate::devices::UsbAdd>,
    },
    /// The person stopped sharing a USB device (`usb_remove`).
    UsbRemove {
        /// The page's id for it.
        device: remo_core::protocol::rdpeusb::UsbId,
    },
    /// The person's switch for printing here is on (`share_printer`): one
    /// printer in the session, in place of any before it
    /// (docs/design/2026-12-27-printing-to-this-computer.md).
    SharePrinter {
        /// The page's id for it, a new one each time.
        printer: u32,
        /// Its name, as the remote desktop's print dialogs show it.
        name: String,
    },
    /// The person's switch for printing here is off (`unshare_printer`).
    UnsharePrinter,
    /// The person starts the session's one program again (`start_program`),
    /// after its last window closed
    /// (docs/design/2026-12-28-one-program-in-the-tab.md).
    StartProgram,
    /// The person picked a folder to share (`share_drive`): one in the
    /// session, in place of any before it
    /// (docs/design/2026-12-28-a-folder-of-this-computers.md).
    ShareDrive {
        /// The page's id for it, a new one each time.
        drive: u32,
        /// The name it has there.
        name: String,
    },
    /// The person stopped sharing the folder (`unshare_drive`).
    UnshareDrive {
        /// The page's id for it.
        drive: u32,
    },
    /// The page's answer to something the server asked of the folder.
    DriveAnswer {
        /// The folder.
        drive: u32,
        /// The question.
        ask: u32,
        /// The answer, printed by sizes and counts.
        answer: crate::devices::DriveAnswer,
    },
    /// The page's answer to a USB request (`usb_complete`).
    UsbComplete {
        /// The device.
        device: remo_core::protocol::rdpeusb::UsbId,
        /// The server's request id.
        request: u32,
        /// How it ended and what it read, printed by lengths.
        completion: Box<remo_core::protocol::rdpeusb::UsbCompletion>,
    },
}

/// Drop every mouse move that is directly followed by another mouse move, so a
/// burst of pointer motion that queued up while the task was busy sends only
/// the latest position (the server only needs to know where the pointer is
/// now). Every other event keeps its place, so a click still follows the move
/// that preceded it.
///
/// ```
/// use remo_wasm::input::{coalesce_mouse_moves, InputEvent};
/// let mv = |x| InputEvent::MouseMove { x, y: 0 };
/// let click = InputEvent::MouseButton { button: 1, down: true, x: 3, y: 0 };
///
/// // A burst of motion becomes the position it ended at.
/// assert_eq!(coalesce_mouse_moves(vec![mv(1), mv(2), mv(3)]), vec![mv(3)]);
///
/// // The move a click depends on is still the move before the click.
/// assert_eq!(
///     coalesce_mouse_moves(vec![mv(1), mv(3), click.clone()]),
///     vec![mv(3), click],
/// );
/// ```
pub fn coalesce_mouse_moves(batch: Vec<InputEvent>) -> Vec<InputEvent> {
    let mut out: Vec<InputEvent> = Vec::with_capacity(batch.len());
    for event in batch {
        if matches!(
            (&event, out.last()),
            (
                InputEvent::MouseMove { .. },
                Some(InputEvent::MouseMove { .. })
            )
        ) {
            out.pop();
        }
        out.push(event);
    }
    out
}

/// What of `queued`, the input the page queued while a session logged in,
/// the new session is sent, in order, and how many events were dropped
/// (decision 7 of docs/design/2026-09-28-clipboard.md, "Input queued during
/// a login").
///
/// Every key, character and button event goes, pressed or released. Its other half
/// went to a session that has ended, or has yet to come, so the new session
/// would hold a key down or take a release for nothing; a key typed before
/// the session showed lands wherever the remote focus is; and a press or
/// release replayed after the server answered the first Format List counts
/// as the user's copy, which fetches the remote clipboard as it stood.
/// A picture's pixels go too: they answer the session that asked, which has
/// ended, and the new one counts its tickets from the start, so an old
/// answer could be taken for a picture it is not.
/// Everything else goes on in its place: moves, lock states, the wheels,
/// frames decoded, sizes asked for and kept, and layouts asked for.
///
/// ```
/// use remo_wasm::input::{after_login, InputEvent};
/// let key = InputEvent::KeyDown { flags: 0, scancode: 0x1e };
/// let mv = InputEvent::MouseMove { x: 1, y: 2 };
/// assert_eq!(after_login(vec![key, mv.clone()]), (vec![mv], 1));
/// ```
pub fn after_login(queued: Vec<InputEvent>) -> (Vec<InputEvent>, usize) {
    let before = queued.len();
    let kept: Vec<InputEvent> = queued
        .into_iter()
        .filter(|event| {
            !matches!(
                event,
                InputEvent::KeyDown { .. }
                    | InputEvent::KeyUp { .. }
                    | InputEvent::KeyTap { .. }
                    | InputEvent::UnicodeTap { .. }
                    | InputEvent::MouseButton { .. }
                    | InputEvent::PicturePixels { .. }
            )
        })
        .collect();
    let dropped = before - kept.len();
    (kept, dropped)
}

/// JavaScript-facing handle for an RDP session: what `connect()` resolves
/// to, and the only way the page reaches a live session.
///
/// Its methods are exported under their Rust names, so JS calls
/// `controller.key_down(flags, scancode)` and the rest. None of them can
/// fail for a session's sake: an event for a session that has ended is
/// dropped, so the page has no error path to write for a race it cannot
/// avoid. The ones that read a value the page spells throw for one that is
/// not what they take, naming it as `connect()` does, since that is a
/// programming error in the page, never a race:
/// [`request_monitor_layout`](RdpController::request_monitor_layout), for a
/// value that is not a layout's array, and
/// [`set_clipboard_direction`](RdpController::set_clipboard_direction) and
/// [`set_clipboard_controls`](RdpController::set_clipboard_controls), for a
/// direction or a mode core does not spell.
///
/// Dropping it from JS is `controller.free()`, and that is the user
/// disconnect: freeing closes the input queue, the session task ends, and
/// `WsTransport`'s `Drop` closes the WebSocket rather than leaving the
/// server to time it out. Every method throws after `free()`, which is
/// wasm-bindgen's null-pointer check and not something this type can
/// soften; the page guards the polling one with a try/catch for exactly
/// that.
#[wasm_bindgen]
pub struct RdpController {
    input_tx: UnboundedSender<InputEvent>,
    /// How deep the inbound queue is, and how many bytes the session has
    /// carried each way. It lives here rather than in the socket because
    /// the controller outlives sockets: a server redirection opens a new
    /// one for the same session, and the page keeps polling the same
    /// handle across it (WASM-06).
    queue: Traffic,
    /// What else the session shares with the page and keeps past its end:
    /// the routing token [`rejoin_token`](RdpController::rejoin_token)
    /// answers with.
    link: Link,
    /// How many offers the page has made, a text's, an image's, files' or a
    /// clear: a large text still being taken in pieces is given up when a
    /// newer offer comes ([`paste::prepare`](crate::paste::prepare)), the
    /// newer one being what the person now means.
    offers: Rc<Cell<u64>>,
    /// Whether a large text is being taken in pieces, its offer not yet
    /// queued: a newer offer then says first that it was given up
    /// ([`InputEvent::ClipboardTextGivenUp`]).
    preparing: Rc<Cell<bool>>,
    /// The largest text the session lets cross, as the page last said it
    /// (`connect()`'s `clipboardTextLimit`, `set_clipboard_text_limit`):
    /// what a text taken in pieces is held to as its pieces come, so that
    /// one past it is no longer kept. Core holds the offer to the
    /// session's own limit again.
    text_limit: Rc<Cell<usize>>,
}

#[wasm_bindgen]
extern "C" {
    /// The browser's UTF-8 encoder (Encoding, 8.2), bound here for the one
    /// method [`string_of`] calls with the page's own string: web-sys's
    /// binding takes a `&str`, which is the copy this spares.
    type TextEncoder;

    #[wasm_bindgen(constructor)]
    fn new() -> TextEncoder;

    #[wasm_bindgen(method)]
    fn encode(this: &TextEncoder, text: &js_sys::JsString) -> js_sys::Uint8Array;
}

/// `text`, a string of the page's, as a `String`: encoded by the browser's
/// own `TextEncoder` and copied into the wasm's memory whole.
///
/// A `String` argument is copied in by wasm-bindgen's glue a byte at a time
/// while it is ASCII, a loop of JavaScript that runs once for a paste and
/// so never fast: 14.5 ms for a megabyte's text, a third of what that
/// paste held the page's main thread for
/// (docs/design/2026-11-23-a-paste-in-slices.md, 4). A surrogate with no
/// partner is U+FFFD either way (Encoding 8.2 encodes a scalar value
/// string, Web IDL 3.10.11).
pub fn string_of(text: &js_sys::JsString) -> String {
    encoded(&TextEncoder::new(), text)
}

/// [`string_of`] with an encoder the caller keeps.
fn encoded(encoder: &TextEncoder, text: &js_sys::JsString) -> String {
    let bytes = encoder.encode(text).to_vec();
    // An encoder's bytes are UTF-8; one that were not would lose only the
    // bytes at fault.
    String::from_utf8(bytes)
        .unwrap_or_else(|not_utf8| String::from_utf8_lossy(not_utf8.as_bytes()).into_owned())
}

/// The page's own string, read a range at a time: what a large pasted text
/// is taken into the wasm from, a piece a task ([`paste`](crate::paste)).
/// `String.prototype.slice` copies nothing in a browser, so a piece costs
/// its own encoding and no more.
pub struct JsText {
    text: js_sys::JsString,
    encoder: TextEncoder,
}

impl JsText {
    /// `text`, kept by reference: the page's string is not copied.
    pub fn new(text: &js_sys::JsString) -> Self {
        JsText {
            text: text.clone(),
            encoder: TextEncoder::new(),
        }
    }
}

impl crate::paste::PastedText for JsText {
    fn units(&self) -> u32 {
        self.text.length()
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "charCodeAt answers a UTF-16 unit, 0 to 65,535, or NaN past the end, which `as` makes 0"
    )]
    fn unit(&self, at: u32) -> u16 {
        self.text.char_code_at(at) as u16
    }

    fn text(&self, from: u32, to: u32) -> String {
        encoded(&self.encoder, &self.text.slice(from, to))
    }
}

/// A large text's offer on its way, held by the task that takes its pieces
/// ([`RdpController::begin_pieces`]): whether it is still the page's latest
/// offer, the text core holds offered, which its pieces are compared with,
/// and the queue it goes on once whole.
pub struct PiecesTaken {
    mine: u64,
    offers: Rc<Cell<u64>>,
    preparing: Rc<Cell<bool>>,
    link: Link,
    input_tx: UnboundedSender<InputEvent>,
}

impl PiecesTaken {
    /// Whether no newer offer has come: asked before each piece.
    pub fn wanted(&self) -> bool {
        self.offers.get() == self.mine
    }

    /// The text core holds offered, as the session loop last said it
    /// ([`Link::text_offered`]): what the pieces are compared with as they
    /// are read ([`paste::prepare`](crate::paste::prepare)).
    pub fn offered(&self) -> Option<ClipboardTextOffered> {
        self.link.text_offered()
    }

    /// The text whole: queued as its offer, unless a newer offer has come
    /// since the last piece, which has then said it given up.
    pub fn queue(self, text: ClipboardTextPieces) {
        if self.wanted() {
            self.preparing.set(false);
            let _ = self
                .input_tx
                .unbounded_send(InputEvent::ClipboardText { text });
        }
    }
}

/// A controller and the receiving end of its input queue; `connect` hands the
/// receiver to the session task. Dropping the controller closes the queue,
/// which the task reads as a user disconnect.
pub fn input_channel() -> (RdpController, UnboundedReceiver<InputEvent>) {
    let (input_tx, input_rx) = mpsc::unbounded();
    (
        RdpController {
            input_tx,
            queue: Traffic::default(),
            link: Link::default(),
            offers: Rc::default(),
            preparing: Rc::default(),
            text_limit: Rc::new(Cell::new(DEFAULT_CLIPBOARD_TEXT_BYTES)),
        },
        input_rx,
    )
}

impl RdpController {
    /// Queue an offer of `text`, the local clipboard's, for the session
    /// task: what the page's `share_clipboard_text` comes to
    /// ([`share_clipboard_js_text`](Self::share_clipboard_js_text)) once
    /// its string is a `String`, and what a native test calls. A copy made
    /// here: it makes the remote clipboard ours anew, so its list goes even
    /// when core holds that very text offered.
    pub fn share_clipboard_text(&self, text: &str) {
        self.newer_offer();
        let _ = self.input_tx.unbounded_send(InputEvent::ClipboardText {
            text: ClipboardTextPieces::whole(text, self.text_limit.get()),
        });
    }

    /// [`share_clipboard_text`](Self::share_clipboard_text) for a paste that
    /// may find the remote clipboard holding `text` from us already: the
    /// paste event's offer in Chrome's automatic mode, which offered the
    /// copy as the page got the focus
    /// (docs/design/2026-12-11-an-offer-sent-once.md). The text is compared
    /// with the text core holds offered, as the session loop last said it
    /// (`Link::text_offered`), so that core finds a paste of that very
    /// offer still offered and sends nothing, where gnome-remote-desktop
    /// would drop its copy at the list and fetch the text again.
    pub fn share_clipboard_text_again(&self, text: &str) {
        self.newer_offer();
        let mut pieces = ClipboardTextPieces::new(self.text_limit.get(), 0);
        pieces.compare_with(self.link.text_offered());
        pieces.push(text);
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::ClipboardText { text: pieces });
    }

    /// Count an offer the page makes, which gives up a large text still
    /// being taken in pieces, saying so on the queue ahead of the offer,
    /// and answer its number.
    fn newer_offer(&self) -> u64 {
        if self.preparing.replace(false) {
            let _ = self
                .input_tx
                .unbounded_send(InputEvent::ClipboardTextGivenUp);
        }
        let number = self.offers.get().wrapping_add(1);
        self.offers.set(number);
        number
    }

    /// Begin a large text's offer, whose pieces a task of the caller's
    /// takes: what that task asks before each piece and hands the text to
    /// once the last is in.
    pub fn begin_pieces(&self) -> PiecesTaken {
        let mine = self.newer_offer();
        self.preparing.set(true);
        PiecesTaken {
            mine,
            offers: Rc::clone(&self.offers),
            preparing: Rc::clone(&self.preparing),
            link: self.link.clone(),
            input_tx: self.input_tx.clone(),
        }
    }

    /// The meter every socket of this session counts into; handed to
    /// `WsTransport::connect`. Not on the JS side: the page reads the
    /// numbers, it does not hand the meter out.
    pub fn traffic(&self) -> Traffic {
        self.queue.clone()
    }

    /// The session's [`Link`], handed to the session's host. Not on the JS
    /// side, as [`traffic`](Self::traffic) is not.
    pub fn link(&self) -> Link {
        self.link.clone()
    }

    /// Queue a layout for the session task, as the page's
    /// `request_monitor_layout` does once it has read the array: what
    /// native tests call, since a method taking a `JsValue` aborts off
    /// wasm32. Like every other event, one for a session that has ended is
    /// dropped.
    pub fn queue_monitor_layout(&self, monitors: Vec<MonitorRequest>) {
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::MonitorLayout { monitors });
    }

    /// Queue a change of direction, as the page's `set_clipboard_direction`
    /// does once it has read the string: what native tests call, as they
    /// call [`queue_monitor_layout`](Self::queue_monitor_layout).
    pub fn queue_clipboard_direction(&self, direction: ClipboardDirection) {
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::ClipboardDirection { direction });
    }

    /// Queue an offer of files, as `share_clipboard_files` does once it has
    /// read the page's array: `None` for a list that built no offer.
    pub fn queue_clipboard_files(&self, offer: Option<ClipboardFileOffer>) {
        self.newer_offer();
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::ClipboardFiles { offer });
    }

    /// Queue a fetch of a remote file's range, or of its size with `len`
    /// `None`, as `fetch_file_range` and `fetch_file_size` do.
    pub fn queue_fetch_file(&self, index: usize, offset: u64, len: Option<u32>) {
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::FetchFile { index, offset, len });
    }

    /// Queue the page's answer to a range request, as `file_range` does
    /// once it has copied the page's bytes, or `file_range_failed` with
    /// `None`.
    pub fn queue_file_range(&self, stream_id: u32, bytes: Option<Vec<u8>>) {
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::FileRange { stream_id, bytes });
    }

    /// The text limit the session begins with, `connect()`'s: kept for the
    /// texts the controller takes in pieces. Nothing is queued, the login
    /// carrying it.
    pub fn keep_text_limit(&self, bytes: usize) {
        self.text_limit.set(bytes);
    }

    /// Queue a change of the text limit, as the page's
    /// `set_clipboard_text_limit` does once it has read the number, and
    /// keep it for the texts taken in pieces from here on.
    pub fn queue_clipboard_text_limit(&self, bytes: usize) {
        self.text_limit.set(bytes);
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::ClipboardTextLimit { bytes });
    }

    /// Queue a change of control-character mode, as the page's
    /// `set_clipboard_controls` does once it has read the string.
    pub fn queue_clipboard_controls(&self, controls: ClipboardControls) {
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::ClipboardControls { controls });
    }
}

impl RdpController {
    /// Queue a device call for the session task, as the page's device
    /// methods do once they have read their arguments, and answer whether
    /// a session took it: what native tests call.
    pub fn queue_device(&self, event: InputEvent) -> bool {
        self.input_tx.unbounded_send(event).is_ok()
    }

    fn answer_drive(&self, drive: u32, ask: u32, answer: crate::devices::DriveAnswer) -> bool {
        self.queue_device(InputEvent::DriveAnswer { drive, ask, answer })
    }
}

/// A `TypeError` with `message`, what a device method throws for an argument
/// of the wrong shape.
fn type_error(message: &str) -> JsValue {
    js_sys::TypeError::new(message).into()
}

// The integer arguments below are taken as wasm-bindgen integers, which the
// WebAssembly JS API converts by wrapping (70000 as a `u16` is 4464, -1 is
// 65535, NaN is 0), the hazard `canvas::store_side` checks against. They are
// not checked here because every value the page passes is already in range
// where it is made: scancodes and flags from `KEYMAP`, lock flags from
// `toggleFlags`, positions from the wasm's own pointer mapping
// (`OneCanvas.pointer`, `Desk.pointer`), buttons from `BUTTON_MAP`, wheel
// rotations from `wheelRotations` (at most one notch a call), sizes from
// `displaySize` (640..=8192) and frame ids as `onH264` handed them out.
// A new caller passing anything else checks it as `store_side` does (BR-43).
#[wasm_bindgen]
impl RdpController {
    /// Press a key. `flags` and `scancode` are what
    /// `InputEvent::KeyDown` describes: set 1 make code without its E0
    /// prefix, and the `KBDFLAGS_*` bits that say the prefix was there.
    /// The page must pass the same pair to `key_up`, so it keeps them
    /// together in its held-key set rather than deriving them twice.
    pub fn key_down(&self, flags: u16, scancode: u8) {
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::KeyDown { flags, scancode });
    }

    /// Release a key; `flags` must be what `key_down` was given for it.
    pub fn key_up(&self, flags: u16, scancode: u8) {
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::KeyUp { flags, scancode });
    }

    /// Press and release a key in one Input PDU, `flags` and `scancode` as
    /// `key_down` takes them: a tap the network cannot part, which a remote
    /// desktop repeating a held key would otherwise type again while the
    /// release was held up on the way.
    pub fn key_tap(&self, flags: u16, scancode: u8) {
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::KeyTap { flags, scancode });
    }

    /// Type a character, one UTF-16 code unit, pressed and released as
    /// Unicode keyboard events in one Input PDU, which the network cannot
    /// part: a phone's keyboard's characters and Keys', whose keys the page
    /// cannot know. A server that takes none is sent nothing, and the
    /// session says so once in its log.
    pub fn unicode_tap(&self, code: u16) {
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::UnicodeTap { code });
    }

    /// Tell the server the client's lock-key state: bit 0 Scroll Lock,
    /// bit 1 Num Lock, bit 2 Caps Lock (`TS_SYNC_EVENT`).
    pub fn sync(&self, flags: u32) {
        let _ = self.input_tx.unbounded_send(InputEvent::Sync { flags });
    }

    /// Move the pointer to a position in desktop pixels, as the wasm's
    /// pointer mapping (core's `Viewport`) answered the page. Cheap to call on every `mousemove`:
    /// a burst that queues up while the task is busy is collapsed to its
    /// last position before anything is sent.
    pub fn mouse_move(&self, x: u16, y: u16) {
        let _ = self.input_tx.unbounded_send(InputEvent::MouseMove { x, y });
    }

    /// Press or release a mouse button at a position in desktop pixels.
    /// `button` is the RDP number (1 left, 2 right, 3 middle, 4 and 5 the
    /// side buttons), not `MouseEvent.button`. Any other number is
    /// ignored further down rather than reported here.
    ///
    /// A press the page never releases stays held on the server, so the
    /// page releases its pressed buttons when the canvas loses focus.
    pub fn mouse_button(&self, button: u8, down: bool, x: u16, y: u16) {
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::MouseButton { button, down, x, y });
    }

    /// Vertical wheel, 120 units per notch, negative is down.
    pub fn mouse_wheel(&self, delta: i16) {
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::MouseWheel { delta });
    }

    /// Horizontal wheel, 120 units per notch, negative is left.
    pub fn mouse_hwheel(&self, delta: i16) {
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::MouseHWheel { delta });
    }

    /// Ask the server for a fresh keyframe (rate-limited in the core); the
    /// page calls this after restarting a failed VideoDecoder.
    pub fn request_keyframe(&self) {
        let _ = self.input_tx.unbounded_send(InputEvent::ForceRefresh);
    }

    /// The page is done with one H.264 chunk of frame `frame_id`, the
    /// `frameId` of the object `onH264` gave it: its `VideoDecoder` output the picture, or
    /// the chunk was dropped, rejected or lost to a decoder reset. Every
    /// chunk has to be reported one way or another: a frame with a chunk
    /// never reported is never acknowledged, and the server stops sending.
    pub fn frame_decoded(&self, frame_id: u32) {
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::FrameDecoded { frame_id });
    }

    /// The pixels of the kept picture an `onPicture` read asked for, under
    /// its `ticket`: the `width` x `height` rectangle at (`x`, `y`) of the
    /// decoded picture, red first, four bytes a pixel, as
    /// `VideoFrame.copyTo` gives them with `format: 'RGBA'` (WebCodecs
    /// 9.4.5, 9.6); or nothing (`undefined` or `null`) where the decoder
    /// gave no picture: the chunk was dropped, refused or lost to a decoder
    /// reset. Every read is answered here, once: core draws nothing more of
    /// the remote desktop until it is. The picture's chunk is reported with
    /// [`frame_decoded`](RdpController::frame_decoded) as any chunk is.
    pub fn picture_pixels(&self, ticket: u32, pixels: Option<Vec<u8>>) {
        let _ = self.input_tx.unbounded_send(InputEvent::PicturePixels {
            ticket,
            pixels: pixels.map(Pixels),
        });
    }

    /// Ask the server for a `width` x `height` desktop (MS-RDPEDISP) at
    /// `scale` percent, which is `devicePixelRatio * 100` -- 200 on a Retina
    /// display, 100 on an ordinary one, and 0 to say nothing.
    ///
    /// The scale pair the request carries (2.2.2.2.1) is core's
    /// `PixelRatio::scale_to_ask` of that percent, given the scale the
    /// session's desktop was last asked for: the login's own, then that of
    /// each request the task sent, one it did not send changing nothing.
    /// A percent past 100 asks for its own scale. One from 1 to 100 asks for
    /// none, a zero pair the server MUST ignore, unless the desktop was last
    /// asked for a scale over 100%, which is asked back to 100% once. 0 asks
    /// for none whatever the desktop has.
    ///
    /// Returns nothing and cannot fail here: like every other input event
    /// this is queued for the session task, which is where the request is
    /// built, checked and sent. In a one-desktop session a request display
    /// control cannot take yet -- its channel not opened, or its caps not
    /// come, as at grd's greeter, which never opens it -- is held, as a
    /// layout is, logged at `debug` as `desktop size request for WxH held
    /// until display control is ready`, and sent once it is; a newer request
    /// or a [`keep_desktop_size`](Self::keep_desktop_size) replaces it, and a
    /// redirect drops it, since the redirected login asks for it. A request
    /// the task cannot send -- a session with no dynamic channels, a size
    /// MS-RDPEDISP or the server's caps will not take (an odd width, say,
    /// which 2.2.2.2.1 forbids whatever the caps), whether asked or held, a
    /// socket that failed under it, or any size asked of a session of
    /// several monitors, which keeps its layout -- is logged at `warn` as
    /// `desktop size request for WxH not sent` and is not held; it does not by itself end
    /// the session. The page learns whether a request worked the only way
    /// there is, by whether a resize comes back.
    pub fn request_desktop_size(&self, width: u16, height: u16, scale: u32) {
        let _ = self.input_tx.unbounded_send(InputEvent::DesktopSize {
            width,
            height,
            scale,
        });
    }

    /// Tell the session that a `width` x `height` desktop at `scale` percent,
    /// as [`request_desktop_size`](Self::request_desktop_size) takes them, is
    /// the one the page wants, and that it is already running: the page's
    /// request that finds the desktop already there, which asks the server
    /// for nothing, since no resize would follow a size that did not change.
    ///
    /// Nothing is sent. In a one-desktop session it is what every redirected
    /// login asks for from then on, as a size asked with
    /// `request_desktop_size` is, sent or not: without it, a size asked
    /// earlier and never sent, a Fit resize held at grd's greeter, which
    /// opens no display control, would be the one the account's session
    /// logs in at, after the window had gone back to the running size. `scale` becomes
    /// that login's Client Core Data scale (MS-RDPBCGR 2.2.1.3.2) as
    /// `connect()`'s does, none for 0 or 100.
    ///
    /// Returns nothing and cannot fail here: like every other input event
    /// this is queued for the session task, in order, so it replaces what a
    /// `request_desktop_size` queued before it asked for and not what one
    /// queued after it asks for, and a request held until display control is
    /// ready is not sent. A session that asked for two monitors or
    /// more keeps its layout, and logs at `warn` as `desktop size request
    /// for WxH not kept for a redirected login`, as for a size it is asked
    /// for.
    pub fn keep_desktop_size(&self, width: u16, height: u16, scale: u32) {
        let _ = self.input_tx.unbounded_send(InputEvent::KeepDesktopSize {
            width,
            height,
            scale,
        });
    }

    /// Ask the server for the layout `monitors` (MS-RDPEDISP 2.2.2.2): Use
    /// all screens' window mode, with what `desk.follow(0)` answered, an
    /// array of `{ left, top, width, height, primary, scale }` read as
    /// `connect()` reads its `monitors` (item 7 of the browser
    /// multi-monitor design).
    ///
    /// Queued for the session task like every other event. The task makes
    /// it the session's layout, the one every redirected login asks for from
    /// then on, and sends it once display control is ready; or it refuses
    /// it and changes nothing, when it is no layout MS-RDPBCGR 2.2.1.3.6
    /// allows or the session asked for one desktop. A layout the task took
    /// but cannot send -- one the server's caps refuse, or a session with no
    /// dynamic channels -- stays the layout redirected logins ask for. Each
    /// of those four is logged at `warn` as `monitor layout request … not
    /// sent` and does not end the session. As for a desktop size, the page
    /// learns whether it landed only by whether a resize comes back.
    ///
    /// # Errors
    ///
    /// A string naming the key at fault, as `connect()`'s errors do
    /// (``RdpController.request_monitor_layout: `monitors[0].width` must be a
    /// number``), when `monitors` is not an array of monitors: a mistake in
    /// the page, never a race. Nothing is queued then.
    pub fn request_monitor_layout(&self, monitors: &JsValue) -> Result<(), JsValue> {
        let monitors = crate::options::monitor_requests(
            monitors,
            "RdpController.request_monitor_layout",
            "monitors",
        )
        .map_err(|e| JsValue::from_str(&e))?;
        self.queue_monitor_layout(monitors);
        Ok(())
    }

    /// Offer `text`, the local clipboard's, to the remote: the page's paste
    /// event, before the paste chord's keys go (docs/design/2026-09-28-clipboard.md,
    /// "From this computer to the remote"), and automatic mode's offer of a
    /// copy it heard. **Offering is sending**: grd fetches an offered text
    /// as soon as its list arrives, not at a paste, so the page offers only
    /// what the user pasted or copied.
    ///
    /// `again`, optional, is true for a paste that may find the remote
    /// clipboard holding the text from us already: the paste event's offer
    /// in Chrome's automatic mode, which offered the copy as the page got
    /// the focus. Such a text is compared with the one core holds offered,
    /// and when it is that very offer core sends nothing and says
    /// `still-offered`, since gnome-remote-desktop drops what it fetched at
    /// every list and fetched the text again
    /// (docs/design/2026-12-11-an-offer-sent-once.md). Any other offer, a
    /// copy made here above all, makes the remote clipboard ours anew and
    /// is sent whatever core holds.
    ///
    /// Queued for the session task like every other event, on the one queue,
    /// so an offer queued before a key reaches the wire before it. The text
    /// is a `ClipboardText` from here on, which prints its length and never
    /// itself. What became of it, `sent` or why not, comes back through
    /// `onClipboard` as `{ kind: 'offer', outcome, bytes }`, with `leaving`
    /// `answered` and `asked` for `still-offered`, where the answer to the
    /// offer made already stands (`events::HeldOffer`); a refusal never
    /// ends the session. The text is copied into the wasm's
    /// memory, which never shrinks, so the page holds a text to
    /// `max_clipboard_text_bytes()` before it calls this (its `2 x (length +
    /// 1)` bound); core holds it to the cap again, by its own rule. It is
    /// taken as the page's own string and encoded by the browser
    /// ([`string_of`]), not as a `String` argument, which wasm-bindgen's
    /// glue copies in a byte at a time.
    ///
    /// A text of a slice or more on the wire (32,000 UTF-16 units) is not
    /// taken in the call: it is read a piece a task
    /// ([`paste::prepare`](crate::paste::prepare)), each piece compared as
    /// it is read with the text core holds offered where `again` says so,
    /// and queued once the last piece is in, so that the paste event's
    /// task, which the
    /// browser's own hand-over of the text has held already, ends here. The
    /// answer says which, `true` for a text taken in pieces: its offer is
    /// not on the queue yet, so the page holds the paste chord's keys until
    /// it hears what became of it, and for one that was sent until its text
    /// has left (`{ kind: 'leaving' }`, `{ kind: 'left' }`). A newer offer
    /// of any kind made meanwhile gives the text up, which is reported in
    /// its place among the offers, ahead of the newer one's: `{ kind:
    /// 'offer', outcome: 'given-up' }`.
    #[wasm_bindgen(js_name = share_clipboard_text)]
    pub fn share_clipboard_js_text(&self, text: &js_sys::JsString, again: Option<bool>) -> bool {
        let again = again == Some(true);
        if !crate::paste::in_pieces(text.length()) {
            let text = string_of(text);
            if again {
                self.share_clipboard_text_again(&text);
            } else {
                self.share_clipboard_text(&text);
            }
            return false;
        }
        let taken = self.begin_pieces();
        let text = JsText::new(text);
        let limit = self.text_limit.get();
        wasm_bindgen_futures::spawn_local(async move {
            let wanted = || taken.wanted();
            // Compared with nothing, a copy made here is a new offer.
            let offered = || if again { taken.offered() } else { None };
            let pieces =
                crate::paste::prepare(&text, limit, crate::timer::next_task, wanted, offered).await;
            if let Some(text) = pieces {
                taken.queue(text);
            }
        });
        true
    }

    /// Offer an image, the local clipboard's, to the remote: the page's
    /// paste event of an image, before the paste chord's keys go (D6 and
    /// D7 of docs/design/2026-10-17-clipboard-images.md). `png` is the PNG
    /// the page has (the pasted file's bytes, or its re-encoding), `rgba`
    /// the same image's pixels, `width × height × 4` bytes, the top row
    /// first, from which core builds the CF_DIB it offers beside the PNG.
    ///
    /// Queued on the one queue, as a text's offer is, and reported the same
    /// way: `{ kind: 'offer', outcome, bytes, image: true }`. Pixels of
    /// another length, or a side of 0, build no offer and report `outcome:
    /// 'empty'` with `bytes: 0`; the method never throws. Both arrays are
    /// copied into the wasm's memory, which never shrinks, so the page holds
    /// an image to `max_clipboard_image_bytes()` before it calls this; core
    /// holds it to the cap again.
    ///
    /// `original_type` and `original`, both optional, are the pasted file's
    /// own type and bytes when it was a JPEG (`image/jpeg`) or a GIF
    /// (`image/gif`), which core offers as themselves ahead of the PNG and
    /// the bitmaps (docs/design/2026-10-25-clipboard-image-formats.md, 3);
    /// any other type, or one without the other, adds nothing.
    ///
    /// `again`, optional, is the text's: true for the paste event's offer
    /// in Chrome's automatic mode, which may find the remote clipboard
    /// holding the picture from us already
    /// ([`ClipboardImageOffer::offered_again`]), and then `still-offered`
    /// when core holds that very picture offered
    /// (docs/design/2026-12-11-an-offer-sent-once.md).
    #[expect(
        clippy::too_many_arguments,
        reason = "the page's one call, its arguments as JavaScript passes them, the optional ones last"
    )]
    pub fn share_clipboard_image(
        &self,
        png: Vec<u8>,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        original_type: Option<String>,
        original: Option<Vec<u8>>,
        again: Option<bool>,
    ) {
        let format = original_type.and_then(|t| match t.as_str() {
            "image/jpeg" => Some(EncodedFormat::Jpeg),
            "image/gif" => Some(EncodedFormat::Gif),
            _ => None,
        });
        let offer = ClipboardImageOffer::new(png, width, height, rgba).map(|offer| {
            let offer = match (format, original) {
                (Some(format), Some(bytes)) => offer.with_original(format, bytes),
                _ => offer,
            };
            if again == Some(true) {
                offer.offered_again()
            } else {
                offer
            }
        });
        self.newer_offer();
        let _ = self
            .input_tx
            .unbounded_send(InputEvent::ClipboardImage { offer });
    }

    /// Empty the remote clipboard, so a paste on the remote desktop inserts
    /// nothing: the box's cross, and Save or a drag-out with Clear files
    /// once saved or dragged out on
    /// (docs/design/2026-10-24-file-transfer-settings.md, 4). Core offers
    /// the empty text, a Format List of CF_UNICODETEXT alone whose request
    /// it answers with the closing NUL alone, since gnome-remote-desktop
    /// keeps the remote copy for an empty Format List. An offer of the page's
    /// in every other respect: it replaces the page's last offer, failing
    /// every range of its files still waiting, and drops the remote's file
    /// list.
    ///
    /// Queued on the one queue, as a text's offer is, and reported the same
    /// way, as `{ kind: 'offer', outcome, bytes: 0, image: false, files:
    /// false, clear: true }`: `sent`, or `not-ready`, `not-shared` or
    /// `no-channel` where any offer is refused, and then `{ kind:
    /// 'offer-answered', ok }` for the server's answer to its list. Never
    /// `empty`: `share_clipboard_text('')` is still refused as `empty`, so
    /// that no empty paste clears by accident. The method never throws.
    pub fn clear_remote_clipboard(&self) {
        self.newer_offer();
        let _ = self.input_tx.unbounded_send(InputEvent::ClipboardClear);
    }

    /// Offer files, this computer's, to the remote: the page's paste or
    /// drop of files (docs/design/2026-10-22-files-through-the-clipboard.md,
    /// 9). `files` is an array of `{ path, size, directory, modified }`:
    /// `path` an array of parts (no `..`, `.`, empty part, control
    /// character, `/` or `\`), `size` a whole number of bytes (a file's,
    /// under 4 GiB), `directory` a boolean, `modified` a number in 100 ns
    /// units since 1601 or absent. Core answers the list and the sizes
    /// itself and hands each range request to the page as `{ kind:
    /// 'file-range', streamId, index, offset, length }`, which
    /// [`file_range`](Self::file_range) answers. A server whose clipboard
    /// starts over, sending Monitor Ready again, has the offer and the
    /// requests waiting on the page forgotten, reported as `{ kind:
    /// 'offer-dropped' }`, after which an answer to one of them sends
    /// nothing.
    ///
    /// Queued on the one queue, as a text's offer is, and reported the same
    /// way: `{ kind: 'offer', outcome, bytes, files: true }`. A list that is
    /// not a well-formed offer builds none and reports `outcome: 'empty'`
    /// with `bytes: 0` and a warning naming the fault; the method never
    /// throws.
    ///
    /// Answers whether the list built an offer, at once: core's rule runs
    /// here, before anything is queued, so the answer is what the empty
    /// offer's report says later. `false`, for any list core refuses, a file
    /// of 4 GiB or more among them, is the page's cue to keep a paste's V
    /// back, as it does for a text over the cap, since a V let go would paste
    /// the remote desktop's own clipboard instead (R2-09 in
    /// docs/audit/2026-11-06-release-review/).
    pub fn share_clipboard_files(&self, files: &JsValue) -> bool {
        let offer = match crate::options::file_offer("RdpController.share_clipboard_files", files) {
            Ok(offer) => Some(offer),
            Err(why) => {
                log::warn!("files not offered: {why}");
                None
            }
        };
        let built = offer.is_some();
        self.queue_clipboard_files(offer);
        built
    }

    /// Ask the remote for `length` bytes from `offset` of entry `index` of
    /// the files it last delivered (`{ kind: 'files' }`): one range at a
    /// time, at most `max_file_range_bytes()`, within the file's size. What
    /// became of it comes back as `{ kind: 'fetch', outcome, streamId,
    /// index, offset, length }`, and the bytes, when it was sent, as `{
    /// kind: 'file-data', streamId, ..., data }` or `{ kind: 'file-failed'
    /// }`. An `offset` that is not a whole non-negative number is asked as
    /// past every file, and refused as out of range.
    pub fn fetch_file_range(&self, index: usize, offset: f64, length: u32) {
        self.queue_fetch_file(index, crate::options::file_offset(offset), Some(length));
    }

    /// Ask the remote for the size of entry `index`, for an entry the list
    /// gave no size for; answered as `{ kind: 'file-size' }` or `{ kind:
    /// 'file-failed' }` after `{ kind: 'fetch' }`.
    pub fn fetch_file_size(&self, index: usize) {
        self.queue_fetch_file(index, 0, None);
    }

    /// Share a camera under `camera`, an id the page chose, named `name`
    /// for the remote desktop's applications, offering `mediaTypes`, an
    /// array of `{ format, width, height, fpsNumerator, fpsDenominator }`
    /// (docs/design/2026-12-03-camera-microphone-and-usb.md). Answers whether
    /// a session took it; a refusal of core's comes as `onCamera`'s `{ kind:
    /// 'refused' }`.
    ///
    /// # Errors
    ///
    /// A `TypeError` for media types of the wrong shape.
    pub fn add_camera(
        &self,
        camera: u32,
        name: &str,
        media_types: &JsValue,
    ) -> Result<bool, JsValue> {
        let media_types =
            crate::options::camera_media_types("RdpController.add_camera", media_types)
                .map_err(|why| type_error(&why))?;
        Ok(self.queue_device(InputEvent::AddCamera {
            camera,
            name: name.to_owned(),
            media_types,
        }))
    }

    /// Stop sharing camera `camera`.
    pub fn remove_camera(&self, camera: u32) -> bool {
        self.queue_device(InputEvent::RemoveCamera { camera })
    }

    /// Answer `onCamera`'s `{ kind: 'sample' }` with `bytes`, one access
    /// unit as a `Uint8Array`. The bytes are the person's camera picture,
    /// copied and never logged.
    ///
    /// # Errors
    ///
    /// A `TypeError` when `bytes` is not a `Uint8Array`.
    pub fn camera_sample(&self, camera: u32, stream: u8, bytes: &JsValue) -> Result<bool, JsValue> {
        let bytes = crate::options::js_bytes("RdpController.camera_sample", "bytes", bytes)
            .map_err(|why| type_error(&why))?;
        Ok(self.queue_device(InputEvent::CameraSample {
            camera,
            stream,
            bytes: Some(crate::devices::DeviceBytes(bytes)),
        }))
    }

    /// Say that the sample `onCamera` asked for could not be made.
    pub fn camera_sample_failed(&self, camera: u32, stream: u8) -> bool {
        self.queue_device(InputEvent::CameraSample {
            camera,
            stream,
            bytes: None,
        })
    }

    /// One packet of the microphone in the format `onMicrophone`'s `{ kind:
    /// 'open' }` named, as a `Uint8Array`: silence until the person shares
    /// the microphone. The bytes are the person's, copied and never logged.
    ///
    /// # Errors
    ///
    /// A `TypeError` when `bytes` is not a `Uint8Array`.
    pub fn microphone_data(&self, bytes: &JsValue) -> Result<bool, JsValue> {
        let bytes = crate::options::js_bytes("RdpController.microphone_data", "bytes", bytes)
            .map_err(|why| type_error(&why))?;
        Ok(self.queue_device(InputEvent::MicrophoneData {
            bytes: crate::devices::DeviceBytes(bytes),
        }))
    }

    /// Share a USB device under `device`, an id the page chose: `info` is `{
    /// deviceDescriptor, configurations, product?, manufacturer?, serial?,
    /// highSpeed }`, the descriptors as `Uint8Array`s. A refusal of core's
    /// comes as `onUsb`'s `{ kind: 'refused' }`.
    ///
    /// # Errors
    ///
    /// A `TypeError` for an `info` of the wrong shape.
    pub fn usb_add(&self, device: u32, info: &JsValue) -> Result<bool, JsValue> {
        let info = crate::options::usb_device_info("RdpController.usb_add", info)
            .map_err(|why| type_error(&why))?;
        Ok(self.queue_device(InputEvent::UsbAdd {
            device,
            info: Box::new(crate::devices::UsbAdd(info)),
        }))
    }

    /// Stop sharing USB device `device`.
    pub fn usb_remove(&self, device: u32) -> bool {
        self.queue_device(InputEvent::UsbRemove { device })
    }

    /// Answer `onUsb`'s `{ kind: 'request' }` number `request`: `completion`
    /// is `{ status, data?, written?, packets? }`. A transfer's bytes are the
    /// person's, copied and never logged.
    ///
    /// # Errors
    ///
    /// A `TypeError` for a `completion` of the wrong shape.
    pub fn usb_complete(
        &self,
        device: u32,
        request: u32,
        completion: &JsValue,
    ) -> Result<bool, JsValue> {
        let completion = crate::options::usb_completion("RdpController.usb_complete", completion)
            .map_err(|why| type_error(&why))?;
        Ok(self.queue_device(InputEvent::UsbComplete {
            device,
            request,
            completion: Box::new(completion),
        }))
    }

    /// Put a printer in the session under `printer`, an id the page counts
    /// up, called `name` in the remote desktop's print dialogs; its jobs come
    /// as `onPrinter`'s (docs/design/2026-12-27-printing-to-this-computer.md).
    /// Any printer shared before gives way to it. A refusal, core's or the
    /// server's, comes as `{ kind: 'refused' }`.
    pub fn share_printer(&self, printer: u32, name: &str) -> bool {
        self.queue_device(InputEvent::SharePrinter {
            printer,
            name: name.to_owned(),
        })
    }

    /// Take the printer out of the session.
    pub fn unshare_printer(&self) -> bool {
        self.queue_device(InputEvent::UnsharePrinter)
    }

    /// Start the session's one program again, once its last window is closed
    /// (`onStatus('program', 'closed')`) or the server could not start it.
    /// What becomes of it comes as `onStatus('program', …)`'s.
    pub fn start_program(&self) -> bool {
        self.queue_device(InputEvent::StartProgram)
    }

    /// Put a folder in the session under `drive`, an id the page counts up
    /// for each share of the page's life, called `name` there, read-only:
    /// what the server wants of it comes as `onDrive`'s
    /// (docs/design/2026-12-28-a-folder-of-this-computers.md). Any folder
    /// shared before gives way to it. A refusal, core's or the server's,
    /// comes as `{ kind: 'refused' }`.
    pub fn share_drive(&self, drive: u32, name: &str) -> bool {
        self.queue_device(InputEvent::ShareDrive {
            drive,
            name: name.to_owned(),
        })
    }

    /// Take the folder `drive` out of the session.
    pub fn unshare_drive(&self, drive: u32) -> bool {
        self.queue_device(InputEvent::UnshareDrive { drive })
    }

    /// Answer `onDrive`'s `{ kind: 'find' }` number `ask`: what the path
    /// names, `name` as the folder spells it, a file's size and the time it
    /// was last changed (`File.lastModified`). An answer for a folder no
    /// longer shared is dropped, here and in the other three.
    pub fn drive_found(
        &self,
        drive: u32,
        ask: u32,
        name: String,
        folder: bool,
        size: f64,
        modified: f64,
    ) -> bool {
        let entry = crate::devices::drive_entry(name, folder, size, modified);
        self.answer_drive(drive, ask, crate::devices::DriveAnswer::Found(entry))
    }

    /// Answer `onDrive`'s `{ kind: 'list' }` number `ask`: a column of
    /// names, of whether each is a folder (1 or 0), of sizes and of the
    /// times last changed.
    ///
    /// # Errors
    ///
    /// A `TypeError` when the columns are not of one length.
    pub fn drive_listed(
        &self,
        drive: u32,
        ask: u32,
        names: Vec<String>,
        folders: &[u8],
        sizes: &[f64],
        modified: &[f64],
    ) -> Result<bool, JsValue> {
        let entries =
            crate::devices::drive_entries(names, folders, sizes, modified).ok_or_else(|| {
                type_error("RdpController.drive_listed: the columns must be of one length")
            })?;
        Ok(self.answer_drive(drive, ask, crate::devices::DriveAnswer::Listed(entries)))
    }

    /// Answer `onDrive`'s `{ kind: 'read' }` number `ask` with exactly the
    /// bytes it asked for, a `Uint8Array`: any other number of them is
    /// refused there as a file that changed. The bytes are the person's,
    /// copied and never logged.
    ///
    /// # Errors
    ///
    /// A `TypeError` when `bytes` is not a `Uint8Array`.
    pub fn drive_read(&self, drive: u32, ask: u32, bytes: &JsValue) -> Result<bool, JsValue> {
        let bytes = crate::options::js_bytes("RdpController.drive_read", "bytes", bytes)
            .map_err(|why| type_error(&why))?;
        let bytes = crate::devices::DeviceBytes(bytes);
        Ok(self.answer_drive(drive, ask, crate::devices::DriveAnswer::Read(bytes)))
    }

    /// Say why `onDrive`'s question number `ask`, of any kind, has no
    /// answer: `'not-found'`, `'no-folder'`, `'denied'` or `'changed'`.
    ///
    /// # Errors
    ///
    /// A `TypeError` for any other spelling.
    pub fn drive_failed(&self, drive: u32, ask: u32, why: &str) -> Result<bool, JsValue> {
        let why = crate::devices::drive_failure_of(why).ok_or_else(|| {
            type_error("RdpController.drive_failed: `why` is none of the reasons there are")
        })?;
        Ok(self.answer_drive(drive, ask, crate::devices::DriveAnswer::Failed(why)))
    }

    /// Answer the server's request `streamId` for a range of an offered
    /// file (`{ kind: 'file-range' }`) with `bytes`, a `Uint8Array` of at
    /// most the length asked for, fewer at the file's end. A value that is
    /// not one, or a view of the wasm's memory, answers FAIL with a warning;
    /// the method never throws.
    pub fn file_range(&self, stream_id: u32, bytes: &JsValue) {
        let bytes = match crate::options::js_bytes("RdpController.file_range", "bytes", bytes) {
            Ok(bytes) => Some(bytes),
            Err(why) => {
                log::warn!("file range not answered: {why}");
                None
            }
        };
        self.queue_file_range(stream_id, bytes);
    }

    /// Tell the server its request `streamId` for a range cannot be
    /// answered: the file could not be read, or is gone.
    pub fn file_range_failed(&self, stream_id: u32) {
        self.queue_file_range(stream_id, None);
    }

    /// Which way clipboard text may cross from now on: `'both'`,
    /// `'to-remote'`, `'to-local'` or `'paused'` (neither way, the channel
    /// open), core's spellings, as `connect()`'s `clipboard` takes them
    /// less `'off'`, since whether the session has the channel was settled
    /// at login. A filter this client applies, so it can change
    /// mid-session; it is also what every redirected login asks for, in a
    /// session that started with the clipboard.
    ///
    /// Queued for the session task on the one input queue. A session with
    /// no clipboard channel changes nothing and logs a warning, `clipboard
    /// direction not changed: the session has no clipboard channel`.
    ///
    /// # Errors
    ///
    /// A string naming the argument, as `connect()`'s errors name a key
    /// (``RdpController.set_clipboard_direction: `direction` must be one of
    /// both, to-remote, to-local or paused``), for any other value: a mistake in
    /// the page, never a race. Nothing is queued then.
    pub fn set_clipboard_direction(&self, direction: &str) -> Result<(), JsValue> {
        let direction = crate::options::clipboard_direction(
            "RdpController.set_clipboard_direction",
            "direction",
            direction,
        )
        .map_err(|e| JsValue::from_str(&e))?;
        self.queue_clipboard_direction(direction);
        Ok(())
    }

    /// Which control characters remote text loses from now on, before the
    /// page sees it: `'strip'`, `'strip-bidi'` or `'keep'`, core's
    /// spellings, as `connect()`'s `clipboardControls` takes them. A filter
    /// core applies, so it can change mid-session; it is also what every
    /// redirected login cleans under, in a session that started with the
    /// clipboard. Only the exact `'keep'` hands control characters on.
    ///
    /// Queued for the session task on the one input queue, so a text
    /// already asked for is cleaned under the mode set before it. The new
    /// mode is logged at `info` (`clipboard control characters: keep`); a
    /// session with no clipboard channel changes nothing and logs a warning.
    ///
    /// # Errors
    ///
    /// A string naming the argument, as `connect()`'s errors name a key
    /// (``RdpController.set_clipboard_controls: `controls` must be one of
    /// strip, strip-bidi or keep``), for any other value: a mistake in the
    /// page, never a race. Nothing is queued then.
    pub fn set_clipboard_controls(&self, controls: &str) -> Result<(), JsValue> {
        let controls = crate::options::clipboard_controls(
            "RdpController.set_clipboard_controls",
            "controls",
            controls,
        )
        .map_err(|e| JsValue::from_str(&e))?;
        self.queue_clipboard_controls(controls);
        Ok(())
    }

    /// Change the largest text that crosses either way, in bytes as
    /// CF_UNICODETEXT carries it (`clipboard_text_bytes`), from now on: the
    /// session window's Largest text. The next offer is measured against
    /// it, and the next remote text, one already asked for included.
    ///
    /// Queued for the session task on the one input queue, so an offer made
    /// before it is measured against the limit before it. The new limit is
    /// logged at `info` (`clipboard text limit: 8388608 bytes`); a session
    /// with no clipboard channel changes nothing and logs a warning.
    ///
    /// # Errors
    ///
    /// A string naming the argument, as `connect()`'s errors name a key
    /// (``RdpController.set_clipboard_text_limit: `bytes` must be a whole
    /// number of bytes from 1 to 33554432``), for any other value. Nothing
    /// is queued then.
    pub fn set_clipboard_text_limit(&self, bytes: f64) -> Result<(), JsValue> {
        let bytes = crate::options::clipboard_text_limit(
            "RdpController.set_clipboard_text_limit",
            "bytes",
            bytes,
        )
        .map_err(|e| JsValue::from_str(&e))?;
        self.queue_clipboard_text_limit(bytes);
        Ok(())
    }

    /// How many bytes the proxy has delivered that the session task has not
    /// read yet. The queue is unbounded on purpose (dropping a message
    /// would desync the TPKT stream), so a page that decodes slower than
    /// the server sends can only watch this grow; the wasm side logs a
    /// warning past its own threshold, and the page polls this to show the
    /// backlog while it lasts (WASM-06).
    pub fn queued_bytes(&self) -> usize {
        self.queue.queued_bytes()
    }

    /// Every stream byte this session has received, for the life of the
    /// controller and across any redirect. The queue gauge above counts
    /// what is pending; this counts what has arrived, which is what the
    /// page's debug overlay shows. `u64` reaches JS as a `BigInt`.
    pub fn bytes_in(&self) -> u64 {
        self.queue.bytes_in()
    }

    /// Every byte this session has handed to a socket, counted like
    /// [`RdpController::bytes_in`].
    pub fn bytes_out(&self) -> u64 {
        self.queue.bytes_out()
    }

    /// How many pictures core has painted itself in this session and handed
    /// to `onBitmap`, for the life of the controller and across any
    /// redirect: a frame of the graphics channel that drew any bitmap, or
    /// on a server without one a message that did (`RdpEvent::Painted`).
    /// An H.264 picture is not among them; the page counts those where it
    /// decodes them, and Statistics' Pictures is the two together. Held to
    /// `u32::MAX`.
    pub fn pictures_painted(&self) -> u32 {
        u32::try_from(self.link.pictures()).unwrap_or(u32::MAX)
    }

    /// The codecs of those pictures in the specifications' names, each
    /// once, joined with `, ` (`Planar, Progressive`), or the empty string
    /// before the first: Statistics' Codec row beside the H.264 streams'.
    pub fn picture_codecs(&self) -> String {
        self.link
            .picture_codecs()
            .names()
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The round trip, in milliseconds, the server's latest Network
    /// Characteristics Result says (MS-RDPBCGR 2.2.14.1.5): its average, or
    /// its lowest where the server's average is below that, as a Windows
    /// server's is (`NetworkCharacteristics::round_trip_ms`); `undefined`
    /// before the current login's first measurement and from a server that
    /// sends none. The page's Automatic typing sends whole key presses from
    /// the first of 300 ms or more (docs/design/2026-11-04-typing-modes.md).
    pub fn round_trip_ms(&self) -> Option<u32> {
        self.link.network().map(|n| n.round_trip_ms())
    }

    /// How many Network Characteristics Results the current login has had,
    /// so the page tells a fresh round trip from the last it read: grd
    /// sends none while nothing on the desktop changes. Held to `u32::MAX`.
    pub fn round_trip_reports(&self) -> u32 {
        u32::try_from(self.link.network_results()).unwrap_or(u32::MAX)
    }

    /// How many RTT Measure Requests the current login has had: the server
    /// asks as long as it measures, and goes on asking while what it measured
    /// does not come back, so requests with no new report say the round trip
    /// is long now (Monitor's Round trip). Held to `u32::MAX`.
    pub fn round_trip_requests(&self) -> u32 {
        u32::try_from(self.link.rtt_requests()).unwrap_or(u32::MAX)
    }

    /// How many of those requests the server sent unprompted, one straight
    /// after another with nothing between them but its reports
    /// (`NetworkSeen::rtt_requests_unprompted`): a server that asks on a
    /// clock of its own, as gnome-remote-desktop does on a still desktop,
    /// where a Windows server asks only as it paints. The page's watch for
    /// a silent connection judges only a server it has seen ask this way,
    /// and Monitor's Round trip climbs only while it does. Held to
    /// `u32::MAX`.
    pub fn round_trip_requests_unprompted(&self) -> u32 {
        u32::try_from(self.link.rtt_requests_unprompted()).unwrap_or(u32::MAX)
    }

    /// How many Heartbeat PDUs (MS-RDPBCGR 2.2.16.1) the current login has
    /// had: a server that has them sends one whenever it has sent nothing
    /// else for its period, a Windows server every one to two seconds of a
    /// still desktop, so missed ones are a connection gone silent, which
    /// the page's watch judges by. Held to `u32::MAX`.
    pub fn heartbeats(&self) -> u32 {
        u32::try_from(self.link.heartbeats()).unwrap_or(u32::MAX)
    }

    /// The silence, in milliseconds, after which the latest heartbeat would
    /// have a client warn (its period times `count1`), or `undefined`
    /// before the login's first heartbeat.
    pub fn heartbeat_warn_ms(&self) -> Option<u32> {
        self.link.heartbeat().map(|beat| beat.warn_ms())
    }

    /// The silence, in milliseconds, after which the latest heartbeat would
    /// have a client reconnect (`count2` periods after the warning), or
    /// `undefined` before the login's first heartbeat.
    pub fn heartbeat_reconnect_ms(&self) -> Option<u32> {
        self.link.heartbeat().map(|beat| beat.reconnect_ms())
    }

    /// Ask the proxy for a round trip, at `now_ms`, the page's
    /// `performance.now()`: a Text message `PING: <n>` on the session's
    /// socket, which the proxy answers in order with what it relays
    /// (docs/design/2026-11-17-a-round-trip-of-our-own.md). One at a time:
    /// nothing is sent while the last still waits for its answer, nor on a
    /// socket that is not open. The page calls it on its half-second tick.
    pub fn ping(&self, now_ms: f64) {
        self.link.ping(now_ms);
    }

    /// The latest round trip to the proxy and back on the session's current
    /// connection, in milliseconds, or `undefined` before its first answer
    /// and from a proxy that answers none: the path's, which the page shows
    /// where the server measures no round trip of its own, as xrdp does not.
    pub fn path_round_trip_ms(&self) -> Option<u32> {
        self.link.path_round_trip_ms()
    }

    /// How many of the current connection's pings have been answered, so
    /// the page tells a fresh round trip from the last. Held to `u32::MAX`.
    pub fn path_round_trips(&self) -> u32 {
        u32::try_from(self.link.path_round_trips()).unwrap_or(u32::MAX)
    }

    /// How long the ping that waits for its answer has waited at `now_ms`,
    /// in milliseconds, or `undefined` when none does: the round trip now
    /// is at least that, which is how the page sees a stall as it happens.
    pub fn path_waiting_ms(&self, now_ms: f64) -> Option<u32> {
        self.link.path_waiting_ms(now_ms)
    }

    /// The routing token of the session's last login, which `connect()`
    /// takes back as `rejoin` to put the person back into that session after
    /// a drop (docs/design/2026-10-21-rejoin-after-a-drop.md, D4): after a
    /// followed redirect, its LoadBalanceInfo; after a rejoin, the rejoin's
    /// own token; for a plain first login, none. A `Uint8Array` the page
    /// owns, a fresh copy each call, or `undefined`.
    ///
    /// It still answers once the session has ended, so the page reads it on
    /// `onStatus('closed', …)`, before it frees the controller. The page
    /// keeps it in memory only, and nothing logs it (D6).
    pub fn rejoin_token(&self) -> Option<Vec<u8>> {
        self.link.rejoin_token()
    }

    /// Send the proxy a note, which it writes to its journal at `info`
    /// beside the session's other lines (docs/design/2026-10-21-end-reports.md):
    /// one websocket Text message `NOTE: <text>` on the session's current
    /// socket, `text` cut to `NOTE_MAX_BYTES` (300) at a character boundary.
    /// It is not RDP and not counted in [`bytes_out`](Self::bytes_out). With
    /// no open socket it does nothing, and it never throws.
    ///
    /// The page builds the text from known parts only (`endNote` in
    /// `input.mjs`): never a password, clipboard content, the user name or
    /// anything the server sent.
    pub fn note(&self, text: &str) {
        self.link.note(text);
    }

    /// Send the proxy one of the page's debug lines, which a proxy started
    /// with `--log-browser-debug` writes to its journal at `info`
    /// (docs/design/2026-10-28-debug-lines-to-the-proxy.md): one websocket
    /// Text message `DEBUG: <text>`, cut and sent as [`note`](Self::note)
    /// is. With no open socket it does nothing, and it never throws.
    ///
    /// The page sends its layout lines (`windowLine`, `dropLine`,
    /// `barShowsLine` in `input.mjs`) while Logs' Send to the server's log
    /// is on, and Statistics as lines (`statisticsLines` in `store.mjs`) at
    /// its own Send, then one a stream tick (`streamLine`) while its Stream
    /// is on: numbers, edges, the bar's controls' names, counts and sizes,
    /// nothing of the user, the address or what crossed.
    pub fn debug_line(&self, text: &str) {
        self.link.debug_line(text);
    }
}

#[cfg(test)]
mod tests {
    use super::{after_login, coalesce_mouse_moves, input_channel, InputEvent, Pixels};
    use crate::login::MonitorRequest;
    use crate::socket::{inbound_channel, WsMessage};
    use futures_channel::mpsc::TryRecvError;
    use futures_util::{FutureExt, StreamExt};
    use remo_core::EncodedFormat;
    use remo_core::{
        ClipboardControls, ClipboardDirection, ClipboardImageOffer, ClipboardTextPieces,
        DEFAULT_CLIPBOARD_TEXT_BYTES,
    };

    /// A text as the controller queues one taken whole.
    fn whole(text: &str) -> ClipboardTextPieces {
        ClipboardTextPieces::whole(text, DEFAULT_CLIPBOARD_TEXT_BYTES)
    }

    /// Everything queued so far, without waiting.
    fn drain(rx: &mut futures_channel::mpsc::UnboundedReceiver<InputEvent>) -> Vec<InputEvent> {
        let mut out = Vec::new();
        while let Ok(event) = rx.try_recv() {
            out.push(event);
        }
        out
    }

    /// A picture's pixels cross as they are, under their ticket, and a
    /// picture with none as none; and what was on the remote screen is in
    /// no `Debug` of the event, which says only how much of it there is.
    #[test]
    fn a_pictures_pixels_are_queued_under_their_ticket_and_never_printed() {
        let (controller, mut rx) = input_channel();
        controller.picture_pixels(7, Some(vec![0xAB, 0xCD, 0xEF, 0xFF]));
        controller.picture_pixels(8, None);
        let queued = drain(&mut rx);
        assert_eq!(
            queued,
            [
                InputEvent::PicturePixels {
                    ticket: 7,
                    pixels: Some(Pixels(vec![0xAB, 0xCD, 0xEF, 0xFF])),
                },
                InputEvent::PicturePixels {
                    ticket: 8,
                    pixels: None,
                },
            ]
        );
        let printed = format!("{queued:?}");
        assert!(printed.contains("Pixels(4 bytes)"), "{printed}");
        for byte in ["171", "205", "239", "ab", "AB", "cd", "CD"] {
            assert!(!printed.contains(byte), "{printed}");
        }
    }

    #[test]
    fn every_controller_method_queues_its_event_in_order() {
        let (controller, mut rx) = input_channel();
        controller.key_down(0x0100, 0x4b);
        controller.key_up(0x0100, 0x4b);
        controller.key_tap(0, 0x1e);
        controller.unicode_tap(0xe5);
        controller.sync(0x07);
        controller.mouse_move(10, 20);
        controller.mouse_button(1, true, 10, 20);
        controller.mouse_button(1, false, 10, 20);
        controller.mouse_wheel(-120);
        controller.mouse_hwheel(120);
        controller.request_keyframe();
        controller.frame_decoded(5);
        assert_eq!(
            drain(&mut rx),
            vec![
                InputEvent::KeyDown {
                    flags: 0x0100,
                    scancode: 0x4b
                },
                InputEvent::KeyUp {
                    flags: 0x0100,
                    scancode: 0x4b
                },
                InputEvent::KeyTap {
                    flags: 0,
                    scancode: 0x1e
                },
                InputEvent::UnicodeTap { code: 0xe5 },
                InputEvent::Sync { flags: 0x07 },
                InputEvent::MouseMove { x: 10, y: 20 },
                InputEvent::MouseButton {
                    button: 1,
                    down: true,
                    x: 10,
                    y: 20
                },
                InputEvent::MouseButton {
                    button: 1,
                    down: false,
                    x: 10,
                    y: 20
                },
                InputEvent::MouseWheel { delta: -120 },
                InputEvent::MouseHWheel { delta: 120 },
                InputEvent::ForceRefresh,
                InputEvent::FrameDecoded { frame_id: 5 },
            ]
        );
    }

    /// An offer goes on the one input queue, in its place among the page's
    /// keys, so an offer the page queued before the paste chord's keys
    /// reaches the wire before them; the text is a `ClipboardText` from the
    /// moment it crosses, so no `{:?}` of the queue can print it.
    #[test]
    fn an_offer_is_queued_in_order_as_a_clipboard_text() {
        let (controller, mut rx) = input_channel();
        controller.share_clipboard_text("hunter2 åäö");
        controller.key_down(0, 0x2f);
        let queued = drain(&mut rx);
        assert_eq!(
            queued,
            [
                InputEvent::ClipboardText {
                    text: whole("hunter2 åäö")
                },
                InputEvent::KeyDown {
                    flags: 0,
                    scancode: 0x2f
                },
            ]
        );
        assert!(!format!("{queued:?}").contains("hunter2"), "{queued:?}");
    }

    /// A clear goes on the one input queue as an offer does, in its place
    /// among the page's offers and keys, so a clear queued after a paste's
    /// offer replaces it and not the reverse
    /// (docs/design/2026-10-24-file-transfer-settings.md, 4).
    #[test]
    fn a_clear_is_queued_in_order_among_the_offers() {
        let (controller, mut rx) = input_channel();
        controller.share_clipboard_text("before");
        controller.clear_remote_clipboard();
        controller.key_down(0, 0x2f);
        assert_eq!(
            drain(&mut rx),
            [
                InputEvent::ClipboardText {
                    text: whole("before")
                },
                InputEvent::ClipboardClear,
                InputEvent::KeyDown {
                    flags: 0,
                    scancode: 0x2f
                },
            ]
        );
    }

    /// An image offer goes on the same queue, in its place among the keys,
    /// as a `ClipboardImageOffer`, whose `{:?}` prints sizes and never the
    /// bytes (D6 of docs/design/2026-10-17-clipboard-images.md).
    #[test]
    fn an_image_offer_is_queued_in_order_as_an_image_offer() {
        let (controller, mut rx) = input_channel();
        let png = b"hunter2 png".to_vec();
        let rgba = b"hunter2!".to_vec();
        controller.share_clipboard_image(png.clone(), 2, 1, rgba.clone(), None, None, None);
        controller.key_down(0, 0x2f);
        let queued = drain(&mut rx);
        assert_eq!(
            queued,
            [
                InputEvent::ClipboardImage {
                    offer: ClipboardImageOffer::new(png, 2, 1, rgba),
                },
                InputEvent::KeyDown {
                    flags: 0,
                    scancode: 0x2f
                },
            ]
        );
        assert!(
            matches!(queued[0], InputEvent::ClipboardImage { offer: Some(_) }),
            "{queued:?}"
        );
        let printed = format!("{queued:?}");
        assert!(!printed.contains("hunter2"), "{printed}");
        assert!(!printed.contains("104, 117"), "{printed}");
    }

    /// The pasted file's own type and bytes ride with the offer when it was
    /// a JPEG or GIF, and nothing else does
    /// (docs/design/2026-10-25-clipboard-image-formats.md, 3).
    #[test]
    fn a_pasted_jpeg_or_gif_rides_with_the_offer_as_its_original() {
        let (controller, mut rx) = input_channel();
        let png = b"png".to_vec();
        let rgba = vec![0; 4];
        let share = |kind: &str, bytes: Option<&[u8]>| {
            controller.share_clipboard_image(
                png.clone(),
                1,
                1,
                rgba.clone(),
                Some(kind.to_string()),
                bytes.map(<[u8]>::to_vec),
                None,
            );
        };
        share("image/jpeg", Some(b"jpeg"));
        share("image/gif", Some(b"gif"));
        share("image/webp", Some(b"webp"));
        share("image/jpeg", None);
        let plain = ClipboardImageOffer::new(png.clone(), 1, 1, rgba.clone()).unwrap();
        let with = |format, bytes: &[u8]| InputEvent::ClipboardImage {
            offer: Some(plain.clone().with_original(format, bytes.to_vec())),
        };
        assert_eq!(
            drain(&mut rx),
            [
                with(EncodedFormat::Jpeg, b"jpeg"),
                with(EncodedFormat::Gif, b"gif"),
                InputEvent::ClipboardImage {
                    offer: Some(plain.clone())
                },
                InputEvent::ClipboardImage { offer: Some(plain) },
            ]
        );
    }

    /// Pixels that are not `width × height × 4` bytes build no offer, and
    /// the method does not throw (CLAUDE.md keeps throwing to three
    /// methods): the session reports it as an empty offer, in its place.
    #[test]
    fn pixels_of_the_wrong_length_queue_no_offer() {
        let (controller, mut rx) = input_channel();
        controller.share_clipboard_image(vec![1], 2, 2, vec![0; 15], None, None, None);
        controller.share_clipboard_image(vec![1], 0, 2, Vec::new(), None, None, None);
        assert_eq!(
            drain(&mut rx),
            [
                InputEvent::ClipboardImage { offer: None },
                InputEvent::ClipboardImage { offer: None },
            ]
        );
    }

    /// A desktop kept goes on the same queue, in its place between the
    /// requests around it, so it replaces what the one before it asked for
    /// and not what the one after it asks for.
    #[test]
    fn a_kept_desktop_is_queued_in_order_between_requests() {
        let (controller, mut rx) = input_channel();
        controller.request_desktop_size(1600, 900, 200);
        controller.keep_desktop_size(1280, 800, 100);
        controller.request_desktop_size(1920, 1080, 0);
        assert_eq!(
            drain(&mut rx),
            [
                InputEvent::DesktopSize {
                    width: 1600,
                    height: 900,
                    scale: 200
                },
                InputEvent::KeepDesktopSize {
                    width: 1280,
                    height: 800,
                    scale: 100
                },
                InputEvent::DesktopSize {
                    width: 1920,
                    height: 1080,
                    scale: 0
                },
            ]
        );
    }

    /// A change of mode goes on the same queue, in its place, so a text
    /// asked for before it is cleaned under the mode the page had set then.
    #[test]
    fn a_change_of_control_character_mode_is_queued_in_order() {
        let (controller, mut rx) = input_channel();
        controller.key_down(0, 0x2e);
        controller.queue_clipboard_controls(ClipboardControls::Keep);
        controller.key_up(0, 0x2e);
        assert_eq!(
            drain(&mut rx),
            [
                InputEvent::KeyDown {
                    flags: 0,
                    scancode: 0x2e
                },
                InputEvent::ClipboardControls {
                    controls: ClipboardControls::Keep
                },
                InputEvent::KeyUp {
                    flags: 0,
                    scancode: 0x2e
                },
            ]
        );
    }

    /// A change of the text limit goes on the same queue, in its place, and
    /// is what the controller holds a text to from there on: one past it is
    /// queued counted and not kept.
    #[test]
    fn a_change_of_text_limit_is_queued_in_order_and_holds_the_texts_after_it() {
        let (controller, mut rx) = input_channel();
        controller.share_clipboard_text("before");
        controller.queue_clipboard_text_limit(8);
        controller.share_clipboard_text("after it");
        let queued = drain(&mut rx);
        assert_eq!(
            queued,
            [
                InputEvent::ClipboardText {
                    text: whole("before")
                },
                InputEvent::ClipboardTextLimit { bytes: 8 },
                InputEvent::ClipboardText {
                    text: ClipboardTextPieces::whole("after it", 8)
                },
            ]
        );
        assert_ne!(
            queued[2],
            InputEvent::ClipboardText {
                text: whole("after it")
            },
            "past its limit, the text is not kept"
        );
        // What connect() said is kept the same way, with nothing queued.
        controller.keep_text_limit(1 << 20);
        controller.share_clipboard_text("after it");
        assert_eq!(
            drain(&mut rx),
            [InputEvent::ClipboardText {
                text: whole("after it")
            }]
        );
    }

    /// A large text still being taken in pieces is given up for a newer
    /// offer of any kind, and said so on the queue ahead of that offer; one
    /// whose pieces are all in is queued as any text, and nothing is said
    /// of it when the next offer comes.
    #[test]
    fn a_text_in_pieces_is_given_up_for_a_newer_offer_and_said_ahead_of_it() {
        let (controller, mut rx) = input_channel();
        let taken = controller.begin_pieces();
        assert!(taken.wanted());
        controller.share_clipboard_text("newer");
        assert!(!taken.wanted());
        taken.queue(whole("the large one"));
        assert_eq!(
            drain(&mut rx),
            [
                InputEvent::ClipboardTextGivenUp,
                InputEvent::ClipboardText {
                    text: whole("newer")
                },
            ]
        );

        let taken = controller.begin_pieces();
        taken.queue(whole("the large one"));
        controller.clear_remote_clipboard();
        assert_eq!(
            drain(&mut rx),
            [
                InputEvent::ClipboardText {
                    text: whole("the large one")
                },
                InputEvent::ClipboardClear,
            ]
        );

        // A second large text gives the first up as any offer does.
        let first = controller.begin_pieces();
        let second = controller.begin_pieces();
        first.queue(whole("first"));
        second.queue(whole("second"));
        assert_eq!(
            drain(&mut rx),
            [
                InputEvent::ClipboardTextGivenUp,
                InputEvent::ClipboardText {
                    text: whole("second")
                },
            ]
        );
    }

    /// A change of direction goes on the same queue, in its place, so an
    /// offer queued before it is filtered by the direction it was made
    /// under, and one queued after by the new one.
    #[test]
    fn a_change_of_direction_is_queued_in_order() {
        let (controller, mut rx) = input_channel();
        controller.share_clipboard_text("before");
        controller.queue_clipboard_direction(ClipboardDirection::ToLocal);
        controller.share_clipboard_text("after");
        assert_eq!(
            drain(&mut rx),
            [
                InputEvent::ClipboardText {
                    text: whole("before")
                },
                InputEvent::ClipboardDirection {
                    direction: ClipboardDirection::ToLocal
                },
                InputEvent::ClipboardText {
                    text: whole("after")
                },
            ]
        );
    }

    /// Item 7: a layout goes on the one input queue in its place among the
    /// page's other events, as it came, so the session task reads it in
    /// order and it cannot race the event loop.
    #[test]
    fn a_monitor_layout_is_queued_in_order_as_it_came() {
        let (controller, mut rx) = input_channel();
        let layout = vec![
            MonitorRequest {
                left: 0,
                top: 0,
                width: 2400,
                height: 1910,
                primary: true,
                scale: 200,
            },
            MonitorRequest {
                left: 2400,
                top: -384,
                width: 3840,
                height: 1600,
                primary: false,
                scale: 0,
            },
        ];
        controller.key_down(0, 0x1e);
        controller.queue_monitor_layout(layout.clone());
        controller.mouse_move(1, 2);
        assert_eq!(
            drain(&mut rx),
            vec![
                InputEvent::KeyDown {
                    flags: 0,
                    scancode: 0x1e
                },
                InputEvent::MonitorLayout { monitors: layout },
                InputEvent::MouseMove { x: 1, y: 2 },
            ]
        );
    }

    /// Decision 7: what the page queued during a login goes on but its keys
    /// and buttons, pressed or released, and nothing moves out of order.
    #[test]
    fn after_a_login_its_keys_and_buttons_are_dropped_and_the_rest_kept_in_order() {
        let key = |flags| InputEvent::KeyDown {
            flags,
            scancode: 0x1e,
        };
        let button = |down| InputEvent::MouseButton {
            button: 1,
            down,
            x: 3,
            y: 4,
        };
        let offer = InputEvent::ClipboardText {
            text: whole("pasted"),
        };
        let layout = InputEvent::MonitorLayout {
            monitors: vec![MonitorRequest {
                left: 0,
                top: 0,
                width: 1280,
                height: 800,
                primary: true,
                scale: 0,
            }],
        };
        let queued = vec![
            key(0),
            InputEvent::MouseMove { x: 1, y: 2 },
            button(true),
            InputEvent::Sync { flags: 2 },
            InputEvent::KeyUp {
                flags: 0x0100,
                scancode: 0x1d,
            },
            button(false),
            InputEvent::MouseWheel { delta: -120 },
            InputEvent::MouseHWheel { delta: 120 },
            InputEvent::ForceRefresh,
            InputEvent::FrameDecoded { frame_id: 9 },
            InputEvent::DesktopSize {
                width: 1280,
                height: 800,
                scale: 200,
            },
            InputEvent::KeepDesktopSize {
                width: 1024,
                height: 768,
                scale: 100,
            },
            layout.clone(),
            key(0x0100),
            InputEvent::UnicodeTap { code: 0xE5 },
            InputEvent::KeyTap {
                flags: 0,
                scancode: 0x1e,
            },
            offer.clone(),
            InputEvent::ClipboardDirection {
                direction: ClipboardDirection::ToLocal,
            },
            InputEvent::ClipboardControls {
                controls: ClipboardControls::Keep,
            },
            // An answer to the session that ended, with pixels and without.
            InputEvent::PicturePixels {
                ticket: 0,
                pixels: Some(Pixels(vec![1, 2, 3, 255])),
            },
            InputEvent::PicturePixels {
                ticket: 1,
                pixels: None,
            },
        ];
        let (kept, dropped) = after_login(queued);
        assert_eq!(
            kept,
            [
                InputEvent::MouseMove { x: 1, y: 2 },
                InputEvent::Sync { flags: 2 },
                InputEvent::MouseWheel { delta: -120 },
                InputEvent::MouseHWheel { delta: 120 },
                InputEvent::ForceRefresh,
                InputEvent::FrameDecoded { frame_id: 9 },
                InputEvent::DesktopSize {
                    width: 1280,
                    height: 800,
                    scale: 200,
                },
                InputEvent::KeepDesktopSize {
                    width: 1024,
                    height: 768,
                    scale: 100,
                },
                layout,
                offer,
                InputEvent::ClipboardDirection {
                    direction: ClipboardDirection::ToLocal,
                },
                InputEvent::ClipboardControls {
                    controls: ClipboardControls::Keep,
                },
            ]
        );
        assert_eq!(
            dropped, 9,
            "a character is a key, and so is a tap; and a picture's pixels answer the \
             session that asked"
        );
        assert_eq!(after_login(vec![]), (vec![], 0));
    }

    #[test]
    fn freeing_the_controller_ends_the_queue_after_what_it_sent() {
        let (controller, mut rx) = input_channel();
        controller.mouse_move(1, 1);
        drop(controller);
        assert_eq!(rx.try_recv().unwrap(), InputEvent::MouseMove { x: 1, y: 1 });
        // A closed queue is what the session task reads as a user disconnect.
        assert_eq!(rx.try_recv().unwrap_err(), TryRecvError::Closed);
        assert_eq!(rx.next().now_or_never(), Some(None));
    }

    #[test]
    fn an_empty_open_queue_makes_the_task_wait() {
        let (_controller, mut rx) = input_channel();
        assert_eq!(rx.try_recv().unwrap_err(), TryRecvError::Empty);
        assert!(rx.next().now_or_never().is_none());
    }

    #[test]
    fn sends_after_the_task_is_gone_are_dropped_silently() {
        let (controller, rx) = input_channel();
        drop(rx);
        controller.key_down(0, 0x1e);
        controller.mouse_move(0, 0);
        controller.request_keyframe();
    }

    /// The page reads the token on `onStatus('closed', …)`: after the task,
    /// and its host's clone of the link, are gone, and before `free()`.
    #[test]
    fn the_rejoin_token_is_the_hosts_last_and_outlives_the_task() {
        let (controller, rx) = input_channel();
        assert_eq!(controller.rejoin_token(), None);
        let host = controller.link();
        host.set_rejoin_token(Some(b"Cookie: msts=9\r\n"));
        drop((host, rx));
        assert_eq!(
            controller.rejoin_token(),
            Some(b"Cookie: msts=9\r\n".to_vec())
        );
    }

    #[test]
    fn the_controller_reports_what_the_socket_has_queued() {
        let (controller, _rx) = input_channel();
        assert_eq!(
            controller.queued_bytes(),
            0,
            "nothing is queued before a socket is open"
        );
        // What `WsTransport::connect` does with the controller's gauge.
        let (tx, mut inbound) = inbound_channel(&controller.traffic());
        tx.send(WsMessage::Data(vec![0; 7]));
        assert_eq!(controller.queued_bytes(), 7);
        inbound.recv_exact(3).now_or_never().unwrap().unwrap();
        assert_eq!(
            controller.queued_bytes(),
            4,
            "the page sees the queue drain as the task reads"
        );
    }

    #[test]
    fn the_controller_reports_what_its_session_has_carried() {
        let (controller, _rx) = input_channel();
        assert_eq!((controller.bytes_in(), controller.bytes_out()), (0, 0));

        let traffic = controller.traffic();
        let (tx, _inbound) = inbound_channel(&traffic);
        tx.send(WsMessage::Data(vec![0; 12]));
        traffic.sent(5);
        assert_eq!(controller.bytes_in(), 12);
        assert_eq!(controller.bytes_out(), 5);
    }

    #[test]
    fn the_queue_is_unbounded() {
        let (controller, mut rx) = input_channel();
        for i in 0..10_000u16 {
            controller.mouse_move(i, i);
        }
        assert_eq!(drain(&mut rx).len(), 10_000);
    }

    #[test]
    fn a_lone_move_and_a_move_after_a_click_are_kept() {
        let mv = |x| InputEvent::MouseMove { x, y: 0 };
        let click = InputEvent::MouseButton {
            button: 1,
            down: true,
            x: 0,
            y: 0,
        };
        assert_eq!(coalesce_mouse_moves(vec![mv(1)]), vec![mv(1)]);
        assert_eq!(
            coalesce_mouse_moves(vec![mv(1), click.clone(), mv(2)]),
            vec![mv(1), click, mv(2)]
        );
        assert_eq!(coalesce_mouse_moves(vec![mv(1), mv(1)]), vec![mv(1)]);
        assert_eq!(
            coalesce_mouse_moves(vec![mv(1), mv(2), mv(3), mv(4)]),
            vec![mv(4)]
        );
        // A wheel event between moves keeps both moves.
        let wheel = InputEvent::MouseWheel { delta: 120 };
        assert_eq!(
            coalesce_mouse_moves(vec![mv(1), wheel.clone(), mv(2)]),
            vec![mv(1), wheel, mv(2)]
        );
    }

    #[test]
    fn consecutive_mouse_moves_collapse_to_the_last_one() {
        let mv = |x| InputEvent::MouseMove { x, y: x };
        let click = InputEvent::MouseButton {
            button: 1,
            down: true,
            x: 2,
            y: 2,
        };
        let batch = vec![mv(1), mv(2), click.clone(), mv(3), mv(4), mv(5)];
        assert_eq!(coalesce_mouse_moves(batch), vec![mv(2), click, mv(5)]);
        assert_eq!(coalesce_mouse_moves(vec![]), vec![]);
        let keys = vec![
            InputEvent::KeyDown {
                flags: 0,
                scancode: 1,
            },
            InputEvent::KeyUp {
                flags: 0,
                scancode: 1,
            },
        ];
        assert_eq!(coalesce_mouse_moves(keys.clone()), keys);
    }
}
