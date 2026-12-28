//! Routing decisions of the session task that need no JS: what each event
//! from core means for the page, how a redirect is counted and described,
//! why the task ended, and the scalar arguments the delivery callbacks get.

use crate::query::proxy_target;
use crate::socket::{WsClose, CLOSED_BEFORE_OPEN, ERROR_BEFORE_OPEN};
use crate::transport::OPEN_STEP;
use remo_core::bitmap::{Bitmap, Painted};
use remo_core::display::monitors::{served_parts, DesktopPart, PictureClip};
use remo_core::protocol::rdpsnd::{AudioCodec, AudioFormat};
use remo_core::{
    ClipboardBytes, ClipboardEvent, ClipboardFileList, ClipboardImage, ClipboardOffer,
    ClipboardText, FileFailed, FileFetch, H264NalEvent, Monitor, MonitorArea, NotCopied,
    PictureStep, PointerEvent, ProgramEvent, RdpError, RdpEvent, Readback, ServerRedirection,
};

/// Why the connect task ended. `reason()` is the text handed to
/// `on_status("closed", reason)`; it is empty only for a user disconnect (JS
/// freed the `RdpController`, closing the input channel), so the page can tell
/// a redirect or login failure from the user's own click. The page shows it
/// as is, so errors go in by their Display text, not the Debug form with its
/// variant name, quotes and escapes (WASM-09).
#[derive(Debug)]
pub enum TaskEnd {
    /// JS freed the `RdpController`, which closed the input queue. The one
    /// end the user asked for, and so the one with an empty `reason()`:
    /// the page has already said "Disconnected" by the time this arrives.
    Disconnected,
    /// Core's `RdpEvent::Deactivated`, which it reserves and never returns
    /// today (CH-53): a Deactivate All starts a reactivation that core
    /// answers itself, and a sign-out or an administrative disconnect
    /// arrives as a closed connection, the next variant. Handled all the
    /// same, so a core that returned it would end the task with a reason
    /// the page explains, as no user disconnect.
    Deactivated,
    /// `recv_event` failed: a PDU that would not parse, a socket that
    /// broke, or the proxy closing the WebSocket under us. The error's
    /// `Display` text goes to the user, so whatever core wrote there is
    /// what they read.
    EventError(RdpError),
    /// The redirect budget is spent; the value is the cap that was reached
    /// (`RedirectBudget::max`), which the reason names.
    TooManyRedirects(u32),
    /// The redirect's new WebSocket never opened: the proxy refused the
    /// upgrade, or it did not answer inside `remo_core::CONNECT_TIMEOUT`. The
    /// string is already page-ready text, not a `JsValue`'s Debug form.
    ReconnectFailed(String),
    /// The redirect's socket opened but the login over it failed. Distinct
    /// from `EventError` because the session that failed is not the one
    /// the user logged in to: the credentials are the redirect's, which
    /// the user never typed, so this is one to report and not to retry.
    RedirectedLoginFailed(RdpError),
}

impl TaskEnd {
    /// The text for `on_status("closed", reason)`, which the page prints
    /// as it stands. Empty means `Disconnected` and nothing else, so the
    /// page keys the "the user did this" branch on emptiness.
    pub fn reason(&self) -> String {
        match self {
            TaskEnd::Disconnected => String::new(),
            TaskEnd::Deactivated => "session deactivated by server".into(),
            TaskEnd::EventError(e) => format!("RDP event error: {e}"),
            TaskEnd::TooManyRedirects(max) => {
                format!("giving up after {max} consecutive server redirections")
            }
            TaskEnd::ReconnectFailed(e) => {
                format!("reconnect after server redirection failed: {e}")
            }
            TaskEnd::RedirectedLoginFailed(e) => format!("redirected login failed: {e}"),
        }
    }
}

/// What kind of end a session or an attempt came to, for the page's
/// `onStatus('closed', text, status)` (D-7, docs/audit/2026-10-30-full-review/):
/// the page reads its reconnect rule from the kind, where it read the end's
/// text (`connectionLost`, `rejoinDropped` in `input.mjs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndKind {
    /// The page's own Disconnect: the controller was freed.
    User,
    /// The remote desktop ended the session: with a reason, in a Set Error
    /// Info PDU before the disconnect (`RdpError::Disconnected`), or
    /// without one, as an MCS ultimatum, a deactivation, or its leg closed in
    /// order (the proxy's `server side ended`, or a Close frame that says
    /// nothing).
    Server,
    /// The connection was lost on the way, which connecting again may mend:
    /// the socket cut (1006) or going away (1001), the target's leg broken
    /// (1011 `server side failed`), or a socket that never opened (closed or
    /// errored before open, the proxy not opening it in time).
    Lost,
    /// The proxy ended or refused it, and its Close frame's reason says
    /// which (a target not allowed, a page of another build, its idle timer).
    Proxy,
    /// Everything else, which would happen again if tried again: a login the
    /// server refused, a PDU core could not read, a redirect budget spent.
    Failed,
}

impl EndKind {
    /// The kind as the page reads it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            EndKind::User => "user",
            EndKind::Server => "server",
            EndKind::Lost => "lost",
            EndKind::Proxy => "proxy",
            EndKind::Failed => "failed",
        }
    }
}

/// The proxy's Close reason for the target's leg breaking
/// (`SessionEnd::SERVER_FAILED` in remo-proxy, which holds this copy to
/// its own), a connection lost on the way.
pub const SERVER_FAILED_REASON: &str = "server side failed";
/// The proxy's Close reason for the target's leg closing in order
/// (`SessionEnd::SERVER_ENDED`): the remote desktop ended the session.
pub const SERVER_ENDED_REASON: &str = "server side ended";

/// How a session or an attempt ended, beside the text: the kind, and the
/// code and reason behind it, as `onStatus('closed', text, status)` hands
/// the page (`{ kind, code, reason }`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndStatus {
    /// The kind of end, which the page reads its rules from.
    pub kind: EndKind,
    /// The WebSocket Close frame's code, when one ended it; for a `Server`
    /// end with a stated reason, the errorInfo code (MS-RDPBCGR 2.2.5.1.1).
    pub code: Option<u32>,
    /// The Close frame's reason as the proxy wrote it, or the server's
    /// reason as core writes it, or nothing.
    pub reason: String,
}

impl EndStatus {
    /// The page's own Disconnect.
    #[must_use]
    pub fn user() -> Self {
        Self {
            kind: EndKind::User,
            code: None,
            reason: String::new(),
        }
    }

    fn bare(kind: EndKind) -> Self {
        Self {
            kind,
            code: None,
            reason: String::new(),
        }
    }

    /// The status of `end`, with `close` what the session's socket's Close
    /// event said, if it closed (`Link::last_close`).
    #[must_use]
    pub fn of_end(end: &TaskEnd, close: Option<&WsClose>) -> Self {
        match end {
            TaskEnd::Disconnected => Self::user(),
            TaskEnd::Deactivated => Self::bare(EndKind::Server),
            TaskEnd::EventError(e) | TaskEnd::RedirectedLoginFailed(e) => Self::of_error(e, close),
            TaskEnd::TooManyRedirects(_) => Self::bare(EndKind::Failed),
            TaskEnd::ReconnectFailed(text) => Self::of_text(text, close),
        }
    }

    /// The status of a login or a session that failed with `e`: a reason the
    /// server stated, else what the socket's close said, else what the
    /// error's kind says.
    #[must_use]
    pub fn of_error(e: &RdpError, close: Option<&WsClose>) -> Self {
        match e {
            RdpError::Disconnected(info) => Self {
                kind: EndKind::Server,
                code: Some(info.0),
                reason: info.to_string(),
            },
            // The stream ended: an ultimatum, or the socket closed, which
            // the Close event says more about when there was one.
            RdpError::Closed => close.map_or_else(|| Self::bare(EndKind::Server), Self::of_close),
            RdpError::Io(text) => Self::of_text(text, close),
            _ => Self::bare(EndKind::Failed),
        }
    }

    /// The kind a Close frame says (RFC 6455 section 7.4; the proxy's
    /// reasons, `SessionEnd` in remo-proxy).
    fn of_close(close: &WsClose) -> Self {
        let kind = match (close.code, close.reason.as_str()) {
            (1006 | 1001, _) | (1011, SERVER_FAILED_REASON) => EndKind::Lost,
            (1000, SERVER_ENDED_REASON) | (1000 | 1005, "") => EndKind::Server,
            _ => EndKind::Proxy,
        };
        Self {
            kind,
            code: Some(u32::from(close.code)),
            reason: close.reason.clone(),
        }
    }

    /// An I/O end: the Close event when there was one, else the wasm's own
    /// words for a socket that never opened, which is a connection lost
    /// (docs/design/2026-10-19-reconnect.md, "A socket that never opens").
    fn of_text(text: &str, close: Option<&WsClose>) -> Self {
        if let Some(close) = close {
            return Self::of_close(close);
        }
        let never_opened = [CLOSED_BEFORE_OPEN, ERROR_BEFORE_OPEN, OPEN_STEP]
            .iter()
            .any(|words| text.contains(words));
        Self::bare(if never_opened {
            EndKind::Lost
        } else {
            EndKind::Failed
        })
    }
}

/// What the session task does with one `recv_event` result.
pub enum Outgoing {
    /// Bitmap updates to draw in order. One `recv_event` can carry several
    /// rects of one frame, and they may overlap, so the later ones have to
    /// be drawn over the earlier ones and not in some other order.
    Bitmaps(Vec<Bitmap>),
    /// Pictures of bitmaps ended, each already drawn: a count and their
    /// codecs for the controller's `pictures_painted()` and
    /// `picture_codecs()`, which the page's Statistics reads. No callback.
    Painted(Painted),
    /// H.264 NALs for the page's `VideoDecoder`. The core never decodes
    /// them -- it links no codec -- so these cross to JS as bytes. Order
    /// matters here too, within each `surface_id`'s stream: a decoder fed
    /// frames out of order, or another surface's, desyncs.
    H264(Vec<H264NalEvent>),
    /// What to do with the pictures the page keeps for core, in this order
    /// and between the bitmaps before and after (`RdpEvent::Pictures`):
    /// each to `onPicture` as [`picture_step_fields`] spells it.
    Pictures(Vec<PictureStep>),
    /// A read core asks of a kept picture (`RdpEvent::PictureRead`), to
    /// `onPicture` as [`picture_read_fields`] spells it: the graphics
    /// channel waits for the page's `picture_pixels`.
    PictureRead(Readback),
    /// A block of PCM audio from the `rdpsnd` channel.
    Audio {
        /// Sample rate, channel count and sample width of `data`. It can
        /// change between blocks, so the page cannot read it once.
        format: AudioFormat,
        /// Interleaved PCM samples in `format`, already decoded by core.
        data: Vec<u8>,
    },
    /// Whether an audio format is agreed with the server now, core's
    /// `RdpEvent::AudioAgreed`, for `onStatus('audio', detail)` in
    /// [`audio_status`]'s spelling.
    AudioAgreed(bool),
    /// What became of the one program the session opened, for
    /// `onStatus('program', detail)` in [`program_status`]'s spelling.
    Program(ProgramEvent),
    /// The pointer was hidden, set to a cached shape, or given a new one.
    Pointer(PointerEvent),
    /// What the remote's clipboard brought, for `onClipboard`.
    Clipboard(ClipboardReport),
    /// What a device's channel said, for `onCamera`, `onMicrophone` or
    /// `onUsb` (docs/design/2026-12-03-camera-microphone-and-usb.md), or the
    /// printer brought, for `onPrinter`
    /// (docs/design/2026-12-27-printing-to-this-computer.md), or the server
    /// wants of the shared folder, for `onDrive`
    /// (docs/design/2026-12-28-a-folder-of-this-computers.md).
    Device(crate::devices::DeviceReport),
    /// The server changed the desktop size (a ResetGraphics, MS-RDPEGFX
    /// 2.2.2.14). Core queues it ahead of the frames it applies to, so the
    /// page resizes the canvas before it draws them (WASM-08).
    Resize {
        /// The new desktop width in pixels.
        width: u16,
        /// The new desktop height in pixels.
        height: u16,
        /// The server's monitors, as the ResetGraphics listed them; empty
        /// when it described none. [`resize_parts`] turns them into what the
        /// page draws.
        monitors: Vec<MonitorArea>,
    },
    /// The connection sequence finished. The page has no callback for it and
    /// it does not clear the redirect budget: a server that redirects
    /// straight back finishes the sequence too (REDIRECT-CAP-REGRESSION).
    Ready,
    /// Events the page has no callback for: any variant core added that
    /// [`outgoing`] does not route yet.
    Ignored,
    /// The session is finished and the task reconnects, spending one
    /// `RedirectBudget::follow`.
    Redirect(Box<ServerRedirection>),
    /// The task is finished and the page is told why. Nothing follows it:
    /// the loop breaks on this and the session is dropped, which closes
    /// the WebSocket.
    End(TaskEnd),
}

/// Route one `recv_event` result to what the task should do with it. Pure,
/// total and browser-free, which is what lets the routing be tested without
/// a page: every `RdpEvent` this crate knows and every error has an arm.
/// `RdpEvent` is `#[non_exhaustive]`, so a variant core adds is not a compile
/// error here: it reaches the wildcard, which ignores it with a `debug` line,
/// and that line is how to notice it has no route yet.
pub fn outgoing(result: Result<RdpEvent, RdpError>) -> Outgoing {
    match result {
        Ok(RdpEvent::Bitmap(bitmaps)) => Outgoing::Bitmaps(bitmaps),
        Ok(RdpEvent::Painted(painted)) => Outgoing::Painted(painted),
        Ok(RdpEvent::Deactivated) => Outgoing::End(TaskEnd::Deactivated),
        Ok(RdpEvent::Redirect(redirect)) => Outgoing::Redirect(redirect),
        Ok(RdpEvent::Ready) => Outgoing::Ready,
        Ok(RdpEvent::Resize {
            width,
            height,
            monitors,
        }) => Outgoing::Resize {
            width,
            height,
            monitors,
        },
        Ok(RdpEvent::H264Nal(nals)) => Outgoing::H264(nals),
        Ok(RdpEvent::Pictures(steps)) => Outgoing::Pictures(steps),
        Ok(RdpEvent::PictureRead(read)) => Outgoing::PictureRead(read),
        Ok(RdpEvent::Audio { format, data }) => Outgoing::Audio { format, data },
        Ok(RdpEvent::AudioAgreed(agreed)) => Outgoing::AudioAgreed(agreed),
        Ok(RdpEvent::Program(event)) => Outgoing::Program(event),
        Ok(RdpEvent::Pointer(ptr)) => Outgoing::Pointer(ptr),
        Ok(RdpEvent::Clipboard(ClipboardEvent::RemoteText(text))) => {
            Outgoing::Clipboard(ClipboardReport::Text(text))
        }
        Ok(RdpEvent::Clipboard(ClipboardEvent::RemoteImage(image))) => {
            Outgoing::Clipboard(ClipboardReport::Image(image))
        }
        Ok(RdpEvent::Clipboard(ClipboardEvent::NotCopied(reason))) => {
            Outgoing::Clipboard(ClipboardReport::NotCopied(reason))
        }
        Ok(RdpEvent::Clipboard(ClipboardEvent::RemoteFiles(list))) => {
            Outgoing::Clipboard(ClipboardReport::Files(list))
        }
        Ok(RdpEvent::Clipboard(ClipboardEvent::FileData {
            stream_id,
            index,
            offset,
            bytes,
        })) => Outgoing::Clipboard(ClipboardReport::FileData {
            stream_id,
            index,
            offset,
            bytes,
        }),
        Ok(RdpEvent::Clipboard(ClipboardEvent::FileSize {
            stream_id,
            index,
            size,
        })) => Outgoing::Clipboard(ClipboardReport::FileSize {
            stream_id,
            index,
            size,
        }),
        Ok(RdpEvent::Clipboard(ClipboardEvent::FileFailed { stream_id, reason })) => {
            Outgoing::Clipboard(ClipboardReport::FileFailed { stream_id, reason })
        }
        Ok(RdpEvent::Clipboard(ClipboardEvent::FileRangeRequested {
            stream_id,
            index,
            offset,
            len,
        })) => Outgoing::Clipboard(ClipboardReport::FileRange {
            stream_id,
            index,
            offset,
            len,
        }),
        Ok(RdpEvent::Clipboard(ClipboardEvent::RemoteList {
            text,
            image,
            files,
            other,
            intent,
        })) => Outgoing::Clipboard(ClipboardReport::RemoteList {
            text,
            image,
            files,
            other,
            intent,
        }),
        Ok(RdpEvent::Clipboard(ClipboardEvent::OfferAnswered { ok })) => {
            Outgoing::Clipboard(ClipboardReport::OfferAnswered { ok })
        }
        Ok(RdpEvent::Clipboard(ClipboardEvent::OfferDropped)) => {
            Outgoing::Clipboard(ClipboardReport::OfferDropped)
        }
        Ok(RdpEvent::Clipboard(ClipboardEvent::Started)) => {
            Outgoing::Clipboard(ClipboardReport::Started)
        }
        // The session loop's to act on, not the page's: it reads how many
        // slices wait at its next turn, which this event brings about
        // (docs/design/2026-11-23-a-paste-in-slices.md, 6).
        Ok(RdpEvent::Clipboard(ClipboardEvent::SlicesWaiting)) => Outgoing::Ignored,
        Ok(RdpEvent::Camera(event)) => {
            Outgoing::Device(crate::devices::DeviceReport::Camera(event))
        }
        Ok(RdpEvent::Microphone(event)) => {
            Outgoing::Device(crate::devices::DeviceReport::Microphone(event))
        }
        Ok(RdpEvent::Usb(event)) => Outgoing::Device(crate::devices::DeviceReport::Usb(event)),
        Ok(RdpEvent::Printer(event)) => {
            Outgoing::Device(crate::devices::DeviceReport::Printer(event))
        }
        Ok(RdpEvent::Drive { drive, event }) => {
            Outgoing::Device(crate::devices::DeviceReport::Drive { drive, event })
        }
        // `RdpEvent` has no `Debug`, and a later variant may carry what no
        // log line may print, as the clipboard's text is, so the line says
        // only that one was dropped. A `ClipboardEvent` core adds lands here
        // too, since both enums are `#[non_exhaustive]`.
        Ok(_) => {
            log::debug!("ignoring an event this page has no route for");
            Outgoing::Ignored
        }
        Err(e) => Outgoing::End(TaskEnd::EventError(e)),
    }
}

/// Where a redirected reconnect goes.
///
/// The browser cannot open a socket anywhere but the proxy, so the proxy is
/// always the far end of the websocket; what a redirection changes is the
/// `?target=` in that URL, which is the machine the proxy dials. A PDU that
/// names no host -- which is every one carrying a routing token, since the
/// token routes the reconnect at the far end -- goes back to the same target.
pub struct RedirectRoute {
    /// The proxy URL to open. The current one when there is nothing to change.
    pub url: String,
    /// The target that URL names, for `on_status("redirecting", ..)` and the
    /// log. Empty when the URL carries no `?target=` to read.
    pub target: String,
}

/// Work out the [`RedirectRoute`] for one Server Redirection PDU.
///
/// A host the redirection names is only followed if it survives
/// [`query::retarget`](crate::query::retarget)'s check: it arrived over the
/// network, and a server does not get to choose URL syntax on this side. One
/// that does not is logged and the reconnect goes where it already was.
#[must_use]
pub fn redirect_route(proxy_url: &str, redirect: &ServerRedirection) -> RedirectRoute {
    let stay = || RedirectRoute {
        url: proxy_url.to_string(),
        target: proxy_target(proxy_url).unwrap_or_default(),
    };
    let Some(host) = redirect.target_host() else {
        return stay();
    };
    match crate::query::retarget(proxy_url, host) {
        Some(url) => {
            let target = proxy_target(&url).unwrap_or_default();
            log::info!("server redirection names target {host}, following it to {target}");
            RedirectRoute { url, target }
        }
        None => {
            log::warn!(
                "server redirection names target {host:?}, which is not a host this client will \
                 put in a URL; reconnecting where it already was"
            );
            stay()
        }
    }
}

/// The scalar arguments of the page's `onBitmap(left, top, image)`
/// callback, in that order; `image` is an `ImageData` the wasm side
/// converted, so the update's pixel depth no longer crosses (WASM-04).
///
/// The origin stays signed: a surface mapped left of or above the desktop
/// gives a negative `dest_left`/`dest_top`, and `putImageData` clips such a
/// rect against the canvas by itself. Widening it to `u32` turned -5 into
/// 4294967291, which lands the rect outside the canvas and draws nothing
/// (WASM-13). The size fields are counts and stay unsigned: core carries
/// them as `i32`, and a negative one is no pixels, so it converts to zero
/// rather than to the 4 billion a sign-losing cast would make of it.
/// `deliver_bitmap` drops a zero-sized update.
pub fn bitmap_args(bmp: &Bitmap) -> (i32, i32, u32, u32) {
    (
        bmp.dest_left,
        bmp.dest_top,
        u32::try_from(bmp.width).unwrap_or(0),
        u32::try_from(bmp.height).unwrap_or(0),
    )
}

/// One value of an object handed to the page: a JS number, a boolean, or a
/// string from a fixed set of spellings.
///
/// Every number here comes from an integer of at most 32 bits, or from a
/// byte count, and an `f64` holds either exactly (2^53 bytes is 8 PiB), or
/// is a float core computed, such as a CSS size with its fraction, which
/// goes as it is; so nothing is rounded on the way to JS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JsScalar {
    /// A JS number.
    Number(f64),
    /// A JS boolean.
    Bool(bool),
    /// JS `null`, such as an `onH264` chunk's `part` when no part holds it.
    Null,
    /// A JS string, one of this crate's own spellings such as an
    /// `onClipboard` kind or reason. `'static`, so no text the session
    /// carries, the clipboard's above all, can be one: a clipboard text
    /// reaches the page under its own key, set where it is delivered.
    Text(&'static str),
}

/// What the page's `onClipboard(event)` is told, one object per report
/// (docs/design/2026-09-28-clipboard.md, "wasm"): whether a login got the
/// clipboard channel, what the remote's clipboard holds and brought, and
/// what became of what the page offered. [`clipboard_fields`] lists its
/// keys. Its `Debug` prints a text's length and never the text, as
/// `ClipboardText`'s does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardReport {
    /// Whether the login just finished has the clipboard channel, told
    /// after every login that asked for it, the first and each redirected
    /// one, before any other report of that login: `{ kind: 'channel',
    /// open }`. Asking is not having: a server may give `cliprdr` no id, or
    /// one login refuses (core's `RdpSession::has_clipboard`), and the page
    /// shows what the session has.
    Channel {
        /// The login got the channel.
        open: bool,
    },
    /// A remote copy's text, cleaned by core under the connection's
    /// control-character mode: `{ kind: 'text', text }`.
    Text(ClipboardText),
    /// A remote copy's image, in a session that shares the clipboard (D6 of
    /// docs/design/2026-10-17-clipboard-images.md): `{ kind: 'image',
    /// format: 'png', bytes, width, height, png }` for a PNG as the remote
    /// sent it, its dimensions its IHDR's, or `{ kind: 'image', format:
    /// 'rgba', bytes, width, height, rgba }` for a DIB core decoded. Its
    /// `Debug` is `ClipboardImage`'s, sizes only.
    Image(ClipboardImage),
    /// A remote copy that was fetched and did not arrive: `{ kind:
    /// 'not-copied', reason, bytes }`, `bytes` the copy's size for one too
    /// large and 0 otherwise.
    NotCopied(NotCopied),
    /// What became of a text, an image or files the page offered, or of a
    /// clear: `{ kind: 'offer', outcome, bytes, image, files, clear }`,
    /// which the page's status line and overlay count, each kind apart; for
    /// an offer core found to be the one the remote clipboard holds already
    /// (`still-offered`), `leaving`, `answered` and `asked` besides
    /// ([`HeldOffer`]).
    Offer {
        /// Core's answer to the offer; a refusal is one of these, never an
        /// error.
        outcome: ClipboardOffer,
        /// A text's size as CF_UNICODETEXT carries it, core's
        /// `unicode_text_len`; an image's as core holds it to the cap,
        /// `ClipboardImageOffer::bytes`, or 0 for pixels that built no
        /// offer; files' sizes added up.
        bytes: usize,
        /// The offer was an image's.
        image: bool,
        /// The offer was of files.
        files: bool,
        /// The offer was a clear, `RdpController.clear_remote_clipboard`'s
        /// empty text (docs/design/2026-10-24-file-transfer-settings.md, 4),
        /// whose `bytes` is 0.
        clear: bool,
        /// Where the answer to the offer made already stands, `Some` exactly
        /// when `outcome` is `StillOffered`: nothing was sent, and the page
        /// lets a paste's keys go by this.
        held: Option<HeldOffer>,
    },
    /// A remote copy's files, in a session that shares the clipboard
    /// (docs/design/2026-10-22-files-through-the-clipboard.md, 10): `{
    /// kind: 'files', count, bytes, files }`, `files` an array of `{ path,
    /// size, directory, modified }` the delivery sets, `path` an array of
    /// parts, `size` and `modified` numbers or `null`.
    Files(ClipboardFileList),
    /// A range of a remote file, answering a fetch: `{ kind: 'file-data',
    /// streamId, index, offset, bytes, data }`, `data` a fresh `Uint8Array`
    /// the delivery sets.
    FileData {
        /// The fetch it answers.
        stream_id: u32,
        /// The list's entry.
        index: usize,
        /// Where in the file the bytes start.
        offset: u64,
        /// The bytes.
        bytes: ClipboardBytes,
    },
    /// A remote file's size, answering a fetch: `{ kind: 'file-size',
    /// streamId, index, size }`.
    FileSize {
        /// The fetch it answers.
        stream_id: u32,
        /// The list's entry.
        index: usize,
        /// Its size in bytes.
        size: u64,
    },
    /// A fetch that got no answer to deliver: `{ kind: 'file-failed',
    /// streamId, reason, bytes }`.
    FileFailed {
        /// The fetch.
        stream_id: u32,
        /// Why, core's.
        reason: FileFailed,
    },
    /// The server asks for a range of a file the page offered: `{ kind:
    /// 'file-range', streamId, index, offset, length }`, which the page
    /// answers with `RdpController.file_range` or `file_range_failed`.
    FileRange {
        /// The request, to name in the answer.
        stream_id: u32,
        /// The offer's entry.
        index: usize,
        /// Where in the file the bytes start.
        offset: u64,
        /// How many bytes at most.
        len: u32,
    },
    /// The remote clipboard changed, by a server list core answered OK,
    /// fetched or not, so a copy made on the remote desktop with the mouse
    /// alone is told too: `{ kind: 'remote-copy', text, image, files, other,
    /// intent }`, whether the list has each kind of format, all `false` for
    /// a list of none, and whether it is the person's own copy (core's
    /// `ClipboardEvent::RemoteList`;
    /// docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 3). It
    /// comes before whatever the list's fetch brings. Kinds only: `text` is
    /// a boolean, never a text.
    RemoteList {
        /// CF_UNICODETEXT.
        text: bool,
        /// PNG, CF_DIBV5 or CF_DIB.
        image: bool,
        /// FileGroupDescriptorW.
        files: bool,
        /// Any other format.
        other: bool,
        /// The list follows the person's key or button within core's copy
        /// intent window, whatever the direction, so the page knows a copy
        /// made on the remote desktop without the copy chord is newer than
        /// this computer's clipboard (Q1-21 of
        /// docs/audit/2026-11-06-release-review/).
        intent: bool,
    },
    /// The server's answer to the Format List of the page's latest offer,
    /// text, image or files: `{ kind: 'offer-answered', ok }`, `ok` once the
    /// remote clipboard holds the offer, so a paste on the remote desktop
    /// reads it (core's `ClipboardEvent::OfferAnswered`; the same design,
    /// 1 and 3).
    OfferAnswered {
        /// CB_RESPONSE_OK.
        ok: bool,
    },
    /// The server's clipboard has started, its first Monitor Ready of this
    /// login (MS-RDPECLIP 2.2.2.2): `{ kind: 'started' }`, its kind alone
    /// (core's `ClipboardEvent::Started`). After the login's `{ kind:
    /// 'channel' }` and before any other clipboard event of it; until it
    /// comes every offer is `not-ready`, which at xrdp's sign-in window is
    /// for as long as that window shows (SC-10 of
    /// docs/audit/2026-11-16-server-compatibility.md), so the page shows
    /// the clipboard as waiting.
    Started,
    /// The server's clipboard started over, Monitor Ready again (MS-RDPECLIP
    /// 2.2.2.2) as a restarted rdpclip.exe sends it, and core began the
    /// channel again (3.2.5.1.2), forgetting the page's latest offer, text,
    /// image or files, and the server's requests for its files that waited
    /// on the page (`{ kind: 'file-range' }`): `{ kind: 'offer-dropped' }`,
    /// its kind alone (core's `ClipboardEvent::OfferDropped`; Q2-10 of
    /// docs/audit/2026-11-06-release-review/). A send of files ends here
    /// unfinished: no `offer-answered` follows for that offer, and a late
    /// `RdpController.file_range` for one of those requests sends nothing.
    /// Only when core forgot one or the other; a fetch in flight ends before
    /// it, as a `not-copied` or a `file-failed`.
    OfferDropped,
    /// A large text the page offered was given up before its pieces were
    /// all in, a newer offer having come: `{ kind: 'offer', outcome:
    /// 'given-up', bytes: 0, image: false, files: false, clear: false }`, an
    /// offer that was not sent, in its place among the offers' reports,
    /// ahead of the newer one's.
    OfferGivenUp,
    /// A clipboard message of this client's past one slice, a pasted text's
    /// answer to the server's request above all, has begun to leave in
    /// slices: `{ kind: 'leaving' }`, its kind alone. Said by the session
    /// loop off the session's own count of what waits
    /// (`RdpSession::clipboard_slices_waiting`), once however many messages
    /// wait.
    Leaving,
    /// The last slice has gone: `{ kind: 'left' }`, its kind alone. Whatever
    /// the page sends from here reaches the server after the text, so the
    /// keys of a paste it held back follow it now
    /// (docs/design/2026-11-23-a-paste-in-slices.md, 13).
    Left,
    /// What became of a fetch the page asked for: `{ kind: 'fetch',
    /// outcome, streamId, index, offset, length }`, `streamId` 0 unless
    /// sent, `length` 0 for a size.
    Fetch {
        /// Core's answer; a refusal is one of these, never an error.
        outcome: FileFetch,
        /// The list's entry asked for.
        index: usize,
        /// The range's start, 0 for a size.
        offset: u64,
        /// The range's length, `None` for a size.
        len: Option<u32>,
    },
}

/// Where the answer to an offer stands when the page offers it again and
/// core finds it to be the one the remote clipboard holds already
/// (`ClipboardOffer::StillOffered`, docs/design/2026-12-11-an-offer-sent-once.md):
/// nothing was sent, so a paste's keys wait for what they would have waited
/// for had the offer been made now, and for no more. gnome-remote-desktop
/// drops what it fetched of a copy at every Format List a client sends
/// (`grd-clipboard-rdp.c`, read in 51.0), so the same text offered again
/// crossed the network again, and its paste waited for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeldOffer {
    /// A clipboard message is still leaving, as the page hears it, between
    /// its `leaving` and its `left`: slices of the answer wait, or its last
    /// chunk is held and keeps the keys (the workaround for
    /// gnome-remote-desktop's four seconds,
    /// docs/design/2026-11-24-a-text-that-arrives-late.md). Its `left`
    /// follows.
    pub leaving: bool,
    /// The server has answered the offer's Format List (MS-RDPECLIP
    /// 2.2.3.2); until it has, the page waits for its `offer-answered` as
    /// after an offer sent.
    pub answered: bool,
    /// The server has asked for the offer's data since its list went
    /// (`RdpSession::clipboard_offer_asked`). gnome-remote-desktop asks
    /// within milliseconds of its answer to the list and a Windows server
    /// only at the paste, so with the list answered and nothing asked the
    /// page waits for the request as after an offer sent's answer, and
    /// once it comes (`leaving`), for the text to have left.
    pub asked: bool,
}

/// An offer's outcome as the page reads it, the one spelling of each:
/// `onClipboard`'s `{ kind: 'offer', outcome }`.
#[must_use]
pub fn offer_outcome(outcome: &ClipboardOffer) -> &'static str {
    match outcome {
        ClipboardOffer::Sent => "sent",
        ClipboardOffer::AlreadyThere => "already-there",
        ClipboardOffer::StillOffered => "still-offered",
        ClipboardOffer::Empty => "empty",
        ClipboardOffer::NotReady => "not-ready",
        ClipboardOffer::TooLarge { .. } => "too-large",
        ClipboardOffer::NotShared => "not-shared",
        ClipboardOffer::NoChannel => "no-channel",
        // `#[non_exhaustive]`: an outcome this build does not know, which
        // the page counts as refused and names no further.
        _ => "unknown",
    }
}

/// The keys of `onClipboard`'s object and their values, but a text's
/// `text`, which [`deliver_clipboard`](crate::deliver::deliver_clipboard)
/// sets: listed here for the reason [`h264_fields`] is, so `cargo test`
/// pins what the page reads, and so nothing of a text can cross under a
/// key of this list. Sizes only, never content (CLAUDE.md, "Clipboard
/// contents are the user's").
pub fn clipboard_fields(report: &ClipboardReport) -> Vec<(&'static str, JsScalar)> {
    match report {
        ClipboardReport::Channel { open } => vec![
            ("kind", JsScalar::Text("channel")),
            ("open", JsScalar::Bool(*open)),
        ],
        ClipboardReport::Text(_) => vec![("kind", JsScalar::Text("text"))],
        ClipboardReport::Image(image) => {
            let format = match image {
                ClipboardImage::Png { .. } => "png",
                ClipboardImage::Rgba { .. } => "rgba",
                ClipboardImage::Jpeg { .. } => "jpeg",
                ClipboardImage::Gif { .. } => "gif",
                // `#[non_exhaustive]`: a kind this build does not know,
                // whose bytes the delivery hands on under no key.
                _ => "unknown",
            };
            vec![
                ("kind", JsScalar::Text("image")),
                ("format", JsScalar::Text(format)),
                ("bytes", byte_count(image.bytes().len())),
                ("width", JsScalar::Number(f64::from(image.width()))),
                ("height", JsScalar::Number(f64::from(image.height()))),
            ]
        }
        ClipboardReport::NotCopied(not_copied) => {
            let (reason, bytes) = match *not_copied {
                NotCopied::NoText => ("no-text", 0),
                NotCopied::TooLarge { bytes } => ("too-large", bytes),
                NotCopied::TooManyFiles { .. } => ("too-many-files", 0),
                NotCopied::Unsupported => ("unsupported", 0),
                NotCopied::Failed => ("failed", 0),
                // `#[non_exhaustive]`: a reason this build does not know,
                // which the page counts as not copied and names no further.
                _ => ("unknown", 0),
            };
            let mut fields = vec![
                ("kind", JsScalar::Text("not-copied")),
                ("reason", JsScalar::Text(reason)),
                ("bytes", byte_count(bytes)),
            ];
            if let NotCopied::TooManyFiles { count } = *not_copied {
                fields.push(("count", byte_count(count)));
            }
            fields
        }
        ClipboardReport::Files(list) => vec![
            ("kind", JsScalar::Text("files")),
            ("count", byte_count(list.len())),
            ("bytes", big_count(list.total_bytes())),
        ],
        ClipboardReport::FileData {
            stream_id,
            index,
            offset,
            bytes,
        } => vec![
            ("kind", JsScalar::Text("file-data")),
            ("streamId", JsScalar::Number(f64::from(*stream_id))),
            ("index", byte_count(*index)),
            ("offset", big_count(*offset)),
            ("bytes", byte_count(bytes.len())),
        ],
        ClipboardReport::FileSize {
            stream_id,
            index,
            size,
        } => vec![
            ("kind", JsScalar::Text("file-size")),
            ("streamId", JsScalar::Number(f64::from(*stream_id))),
            ("index", byte_count(*index)),
            ("size", big_count(*size)),
        ],
        ClipboardReport::FileFailed { stream_id, reason } => {
            let (reason, bytes) = match *reason {
                FileFailed::Failed => ("failed", 0),
                FileFailed::TooLarge { bytes } => ("too-large", bytes),
                // `#[non_exhaustive]`: a reason this build does not know.
                _ => ("unknown", 0),
            };
            vec![
                ("kind", JsScalar::Text("file-failed")),
                ("streamId", JsScalar::Number(f64::from(*stream_id))),
                ("reason", JsScalar::Text(reason)),
                ("bytes", byte_count(bytes)),
            ]
        }
        ClipboardReport::FileRange {
            stream_id,
            index,
            offset,
            len,
        } => vec![
            ("kind", JsScalar::Text("file-range")),
            ("streamId", JsScalar::Number(f64::from(*stream_id))),
            ("index", byte_count(*index)),
            ("offset", big_count(*offset)),
            ("length", JsScalar::Number(f64::from(*len))),
        ],
        ClipboardReport::RemoteList {
            text,
            image,
            files,
            other,
            intent,
        } => vec![
            ("kind", JsScalar::Text("remote-copy")),
            ("text", JsScalar::Bool(*text)),
            ("image", JsScalar::Bool(*image)),
            ("files", JsScalar::Bool(*files)),
            ("other", JsScalar::Bool(*other)),
            ("intent", JsScalar::Bool(*intent)),
        ],
        ClipboardReport::OfferAnswered { ok } => vec![
            ("kind", JsScalar::Text("offer-answered")),
            ("ok", JsScalar::Bool(*ok)),
        ],
        ClipboardReport::OfferDropped => vec![("kind", JsScalar::Text("offer-dropped"))],
        ClipboardReport::OfferGivenUp => vec![
            ("kind", JsScalar::Text("offer")),
            ("outcome", JsScalar::Text("given-up")),
            ("bytes", byte_count(0)),
            ("image", JsScalar::Bool(false)),
            ("files", JsScalar::Bool(false)),
            ("clear", JsScalar::Bool(false)),
        ],
        ClipboardReport::Leaving => vec![("kind", JsScalar::Text("leaving"))],
        ClipboardReport::Left => vec![("kind", JsScalar::Text("left"))],
        ClipboardReport::Started => vec![("kind", JsScalar::Text("started"))],
        ClipboardReport::Fetch {
            outcome,
            index,
            offset,
            len,
        } => {
            let (spelled, stream_id) = match *outcome {
                FileFetch::Sent { stream_id } => ("sent", stream_id),
                FileFetch::Busy => ("busy", 0),
                FileFetch::NoList => ("no-list", 0),
                FileFetch::NoSuchFile => ("no-such-file", 0),
                FileFetch::OutOfRange => ("out-of-range", 0),
                FileFetch::TooLong => ("too-long", 0),
                FileFetch::NoChannel => ("no-channel", 0),
                // `#[non_exhaustive]`: an outcome this build does not know,
                // which the page counts as refused.
                _ => ("unknown", 0),
            };
            vec![
                ("kind", JsScalar::Text("fetch")),
                ("outcome", JsScalar::Text(spelled)),
                ("streamId", JsScalar::Number(f64::from(stream_id))),
                ("index", byte_count(*index)),
                ("offset", big_count(*offset)),
                ("length", JsScalar::Number(f64::from(len.unwrap_or(0)))),
            ]
        }
        ClipboardReport::Offer {
            outcome,
            bytes,
            image,
            files,
            clear,
            held,
        } => {
            let mut fields = vec![
                ("kind", JsScalar::Text("offer")),
                ("outcome", JsScalar::Text(offer_outcome(outcome))),
                ("bytes", byte_count(*bytes)),
                ("image", JsScalar::Bool(*image)),
                ("files", JsScalar::Bool(*files)),
                ("clear", JsScalar::Bool(*clear)),
            ];
            if let Some(HeldOffer {
                leaving,
                answered,
                asked,
            }) = held
            {
                fields.push(("leaving", JsScalar::Bool(*leaving)));
                fields.push(("answered", JsScalar::Bool(*answered)));
                fields.push(("asked", JsScalar::Bool(*asked)));
            }
            fields
        }
    }
}

/// A byte count as a JS number. Any count of bytes this client holds is far
/// below the 2^53 an `f64` holds exactly, so the cast rounds nothing.
fn byte_count(bytes: usize) -> JsScalar {
    JsScalar::Number(bytes as f64)
}

/// A file's size or offset as a JS number. Exact to 2^53, past every size
/// this client exchanges (no huge-file support: under 4 GiB); the cast's
/// loss above that is the page's to notice, as `byte_count`'s is.
#[allow(clippy::cast_precision_loss)]
fn big_count(n: u64) -> JsScalar {
    JsScalar::Number(n as f64)
}

/// The keys of the page's `onH264(chunk)` argument other than `data`, the
/// AVCC bytes, each as the page spells it and with its value.
///
/// One object and not positional arguments, because this callback was about
/// to take eight: nothing checks the order of a JS call's arguments, so two
/// swapped numbers compile, load and draw a monitor in the wrong place, the
/// hazard `connect` removed from its own sixteen (`options.rs`). The keys are
/// listed here rather than spelled in `deliver_h264` so that `cargo test`
/// pins what the page reads, which the browser test of the built object
/// cannot on a machine without a browser.
///
/// `surfaceId` is which RDPGFX surface's stream the chunk continues, the key
/// a page with one decoder per surface chooses its decoder by; `visibleWidth`
/// and `visibleHeight` are that surface's size, how much of the decoded
/// picture from its top-left corner is surface rather than codec padding
/// (see [`H264NalEvent::visible_width`]).
pub fn h264_fields(nal: &H264NalEvent) -> [(&'static str, JsScalar); 7] {
    [
        ("x", JsScalar::Number(f64::from(nal.dest_left))),
        ("y", JsScalar::Number(f64::from(nal.dest_top))),
        ("isKey", JsScalar::Bool(nal.is_key)),
        ("frameId", JsScalar::Number(f64::from(nal.frame_id))),
        ("surfaceId", JsScalar::Number(f64::from(nal.surface_id))),
        (
            "visibleWidth",
            JsScalar::Number(f64::from(nal.visible_width)),
        ),
        (
            "visibleHeight",
            JsScalar::Number(f64::from(nal.visible_height)),
        ),
    ]
}

/// The rectangles of an `onH264` chunk's `rects`, in desktop pixels: what
/// of the picture its stream names as the server's (MS-RDPEGFX 2.2.4.4's
/// regionRects, `H264NalEvent::regions`), each placed at the picture's
/// origin and cut to its `clip` by core's `PictureClip::painted`, or `None`
/// for a picture that names none of its own, which is painted whole. A
/// picture with no clip paints nothing, so its list is empty. A Windows
/// server codes a video's rectangle alone and the rest of the picture
/// decodes to green (SC-19 of
/// docs/audit/2026-11-16-server-compatibility.md).
pub fn picture_rects(nal: &H264NalEvent, clip: Option<&PictureClip>) -> Option<Vec<DesktopPart>> {
    let regions = nal.regions.as_ref()?;
    Some(clip.map_or_else(Vec::new, |clip| {
        clip.painted(
            (nal.dest_left, nal.dest_top),
            regions.iter().map(|r| (r.left, r.top, r.right, r.bottom)),
        )
    }))
}

/// An `onH264` chunk's `kept`, for a picture the page keeps for core
/// rather than draws as it decodes (`H264NalEvent::kept`,
/// `docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md`): the
/// ticket `onPicture`'s steps and reads name it by. `None` for a picture
/// the page draws as it decodes, whose chunk has no such key.
pub fn kept_field(nal: &H264NalEvent) -> Option<(&'static str, JsScalar)> {
    nal.kept
        .map(|ticket| ("kept", JsScalar::Number(f64::from(ticket))))
}

/// `onPicture`'s object for one step of the pictures the page keeps
/// (`RdpEvent::Pictures`): `{ kind, ticket }`, `kind` `'show'` (draw the
/// kept picture now, in its rectangles, between the bitmaps before and
/// after) or `'release'` (core needs it no more), or `None` for a step
/// this build does not know. Listed here for the reason [`h264_fields`]
/// is.
pub fn picture_step_fields(step: PictureStep) -> Option<[(&'static str, JsScalar); 2]> {
    let (kind, ticket) = match step {
        PictureStep::Show(ticket) => ("show", ticket),
        PictureStep::Release(ticket) => ("release", ticket),
        _ => return None,
    };
    Some([
        ("kind", JsScalar::Text(kind)),
        ("ticket", JsScalar::Number(f64::from(ticket))),
    ])
}

/// `onPicture`'s object for a read core asks of a kept picture
/// (`RdpEvent::PictureRead`): `{ kind: 'read', ticket, x, y, width,
/// height }`, the rectangle of the decoded picture to copy in its own
/// pixels from its top-left corner, answered with
/// `RdpController.picture_pixels(ticket, pixels)`.
pub fn picture_read_fields(read: &Readback) -> [(&'static str, JsScalar); 6] {
    [
        ("kind", JsScalar::Text("read")),
        ("ticket", JsScalar::Number(f64::from(read.ticket))),
        ("x", JsScalar::Number(f64::from(read.left))),
        ("y", JsScalar::Number(f64::from(read.top))),
        ("width", JsScalar::Number(f64::from(read.width))),
        ("height", JsScalar::Number(f64::from(read.height))),
    ]
}

/// Where an `onH264` chunk's picture is painted, the two keys the chunk
/// carries beside [`h264_fields`]' (R11 of
/// `docs/design/2026-10-02-page-geometry-onto-core.md`): `part`, the index
/// in `onResize`'s parts of the one that holds the picture's origin, or
/// `null` for none; and `clip`'s keys, `{ x, y, width, height }` in desktop
/// pixels as [`part_fields`] spells a part, what of the picture to paint, or
/// `None` for a `clip` of `null`, nothing to paint, when `part` is `null`
/// too. Listed here for the reason [`h264_fields`] is.
pub fn clip_fields(
    clip: Option<&PictureClip>,
) -> (JsScalar, Option<[(&'static str, JsScalar); 4]>) {
    match clip {
        Some(clip) => (
            clip.part.map_or(JsScalar::Null, |part| {
                // As many parts as monitors, at most 16 (MS-RDPBCGR
                // 2.2.1.3.6); were one past a u32, it would name no part.
                JsScalar::Number(u32::try_from(part).map_or(f64::from(u32::MAX), f64::from))
            }),
            Some(part_fields(&clip.area)),
        ),
        None => (JsScalar::Null, None),
    }
}

/// Each monitor's part of the desktop, for the third argument of the page's
/// `onResize(width, height, parts)`.
///
/// With a layout `requested` at login there is one entry per monitor asked
/// for, in that order, matched to the server's by core's [`served_parts`],
/// and `None` for one the server gave no monitor. Without one, the server's
/// own monitors are the parts, one each, in the order it listed them; that is
/// empty when the ResetGraphics described none.
///
/// Every origin is measured from the top-left corner of the monitors' union,
/// where the pictures and the pointer start, not from the primary's corner
/// (MS-RDPBCGR 2.2.1.3.6.1 lets a monitor sit left of or above the primary).
pub fn resize_parts(
    requested: Option<&[Monitor]>,
    served: &[MonitorArea],
) -> Vec<Option<DesktopPart>> {
    match requested {
        Some(requested) => served_parts(requested, served),
        // Each served monitor asked for where it is, so `served_parts` finds
        // every one at its own position and measures it from the union's
        // corner: the one rule for that corner, rather than a second copy of
        // it here.
        None => {
            let as_served: Vec<Monitor> = served
                .iter()
                .map(|m| Monitor {
                    left: m.left,
                    top: m.top,
                    width: m.width,
                    height: m.height,
                    primary: m.primary,
                    scale: None,
                })
                .collect();
            served_parts(&as_served, served)
        }
    }
}

/// The keys of one entry of `onResize`'s `parts`, `{ x, y, width, height }`:
/// where the part starts on the desktop and how big it is, in desktop pixels.
/// Listed here for the reason [`h264_fields`] is.
pub fn part_fields(part: &DesktopPart) -> [(&'static str, JsScalar); 4] {
    [
        ("x", JsScalar::Number(f64::from(part.origin.0))),
        ("y", JsScalar::Number(f64::from(part.origin.1))),
        ("width", JsScalar::Number(f64::from(part.size.0))),
        ("height", JsScalar::Number(f64::from(part.size.1))),
    ]
}

/// The scalar arguments of the page's `onAudio(rate, channels, bits, pcm)`
/// callback, in that order.
pub fn audio_args(format: &AudioFormat) -> (u32, u32, u32) {
    (
        format.sample_rate,
        u32::from(format.channels),
        u32::from(format.bits_per_sample),
    )
}

/// What `onStatus(state, detail)` is told of core's
/// `RdpEvent::AudioAgreed(agreed)`: `('audio', 'agreed')` once an audio
/// format is agreed with the server, so the remote desktop's sound can play
/// here, and `('audio', 'none')` when none is any more (MS-RDPEA 2.2.2.2;
/// R3-11, RD-14 of docs/audit/2026-11-06-release-review/). Said only when it
/// changes: each login, a redirect's included, starts with none agreed and
/// unsaid, so the page draws the speaker on only after `'agreed'` and
/// forgets it at every Connect and `redirecting`. The one place the page's
/// spelling is made.
#[must_use]
pub fn audio_status(agreed: bool) -> (&'static str, &'static str) {
    ("audio", if agreed { "agreed" } else { "none" })
}

/// The `onStatus` arguments for what became of the one program a session
/// opened (docs/design/2026-12-28-one-program-in-the-tab.md): `('program',
/// 'started')`, `'running'` when it was in the session already, `'shown'`
/// once a window of it is there, `'closed'` once the last is gone, and
/// `'refused:'` with core's name for why. The one place the page's spelling
/// is made; an event core adds later is `None`, and not said.
#[must_use]
pub fn program_status(event: ProgramEvent) -> Option<(&'static str, String)> {
    let detail = match event {
        ProgramEvent::Started { already: false } => "started".into(),
        ProgramEvent::Started { already: true } => "running".into(),
        ProgramEvent::Refused(why) => format!("refused:{}", why.name()),
        ProgramEvent::Shown => "shown".into(),
        ProgramEvent::Closed => "closed".into(),
        _ => return None,
    };
    Some(("program", detail))
}

/// The codec name `onAudio` is given: `"pcm"` for interleaved PCM (the page's
/// existing path) or `"opus"` for one Opus packet the page decodes. The one
/// place an [`AudioCodec`] becomes the string the page reads.
pub fn audio_codec_str(codec: AudioCodec) -> &'static str {
    match codec {
        AudioCodec::Pcm => "pcm",
        AudioCodec::Opus => "opus",
    }
}

#[cfg(test)]
mod tests {
    use super::{
        audio_args, audio_codec_str, bitmap_args, clip_fields, clipboard_fields, h264_fields,
        kept_field, offer_outcome, outgoing, part_fields, picture_read_fields, picture_step_fields,
        redirect_route, resize_parts, ClipboardReport, HeldOffer, JsScalar, Outgoing, TaskEnd,
    };
    use super::{EndKind, EndStatus, SERVER_ENDED_REASON, SERVER_FAILED_REASON};
    use crate::socket::{WsClose, CLOSED_BEFORE_OPEN, ERROR_BEFORE_OPEN};
    use remo_core::bitmap::Bitmap;
    use remo_core::display::monitors::{DesktopPart, PictureClip};
    use remo_core::protocol::rdpsnd::{AudioCodec, AudioFormat};
    use remo_core::ErrorInfo;
    use remo_core::RedirectBudget;
    use remo_core::{
        ClipboardBytes, ClipboardEvent, ClipboardImage, ClipboardOffer, ClipboardText, NotCopied,
    };
    use remo_core::{H264NalEvent, PointerEvent, RdpError, RdpEvent, ServerRedirection};
    use remo_core::{Monitor, MonitorArea};
    use remo_core::{PictureStep, Readback};

    fn bitmap(left: i32, top: i32) -> Bitmap {
        Bitmap {
            dest_left: left,
            dest_top: top,
            dest_right: left + 1,
            dest_bottom: top + 1,
            width: 2,
            height: 3,
            bits_per_pixel: 32,
            data: vec![0; 24],
        }
    }

    /// An `onH264` chunk's `rects` (SC-19): the stream's rectangles on the
    /// desktop, cut to the picture's clip; none for a picture that names
    /// none of its own, and an empty list for one that names nothing or
    /// has no clip.
    #[test]
    fn a_pictures_rects_are_its_regions_on_the_desktop() {
        use super::picture_rects;
        use remo_core::display::monitors::picture_clip;
        use remo_core::protocol::rdpgfx::PictureRegion;
        let region = |left, top, right, bottom| PictureRegion {
            left,
            top,
            right,
            bottom,
        };
        let mut nal = H264NalEvent::new(vec![0, 0, 0, 1, 0x67]);
        (nal.dest_left, nal.dest_top) = (100, 50);
        (nal.visible_width, nal.visible_height) = (640, 480);
        let clip = picture_clip(&[], (1280, 800), (100, 50), (640, 480));
        assert_eq!(
            picture_rects(&nal, clip.as_ref()),
            None,
            "the whole picture"
        );
        nal.regions = Some(vec![region(16, 32, 336, 212), region(600, 400, 700, 500)]);
        let rects: Vec<_> = picture_rects(&nal, clip.as_ref())
            .unwrap()
            .iter()
            .map(|r| (r.origin, r.size))
            .collect();
        assert_eq!(rects, [((116, 82), (320, 180)), ((700, 450), (40, 80))]);
        assert_eq!(picture_rects(&nal, None), Some(Vec::new()), "no clip");
        nal.regions = Some(Vec::new());
        assert_eq!(picture_rects(&nal, clip.as_ref()), Some(Vec::new()));
    }

    #[test]
    fn bitmaps_h264_audio_and_pointer_events_reach_their_callbacks() {
        match outgoing(Ok(RdpEvent::Bitmap(vec![bitmap(4, 5)]))) {
            Outgoing::Bitmaps(b) => {
                assert_eq!(b.len(), 1);
                assert_eq!((b[0].dest_left, b[0].dest_top), (4, 5));
            }
            _ => panic!("bitmaps not delivered"),
        }
        let count = remo_core::bitmap::Painted::one(remo_core::bitmap::BitmapCodecs::CLEARCODEC);
        assert!(matches!(
            outgoing(Ok(RdpEvent::Painted(count))),
            Outgoing::Painted(painted) if painted == count
        ));
        let mut nal = H264NalEvent::new(vec![0, 0, 0, 1, 0x67]);
        (nal.dest_left, nal.dest_top, nal.is_key) = (-1, 2, true);
        match outgoing(Ok(RdpEvent::H264Nal(vec![nal]))) {
            Outgoing::H264(n) => {
                assert_eq!(n.len(), 1);
                assert_eq!((n[0].dest_left, n[0].dest_top, n[0].is_key), (-1, 2, true));
                assert_eq!(n[0].data, [0, 0, 0, 1, 0x67]);
            }
            _ => panic!("nals not delivered"),
        }
        let format = AudioFormat {
            channels: 2,
            sample_rate: 44100,
            bits_per_sample: 16,
            codec: AudioCodec::Pcm,
        };
        match outgoing(Ok(RdpEvent::Audio {
            format,
            data: vec![1, 2, 3, 4],
        })) {
            Outgoing::Audio { format, data } => {
                assert_eq!(audio_args(&format), (44100, 2, 16));
                assert_eq!(data, [1, 2, 3, 4]);
            }
            _ => panic!("audio not delivered"),
        }
        assert!(matches!(
            outgoing(Ok(RdpEvent::Pointer(PointerEvent::Hide))),
            Outgoing::Pointer(PointerEvent::Hide)
        ));
        assert!(matches!(
            outgoing(Ok(RdpEvent::Pointer(PointerEvent::Cached(3)))),
            Outgoing::Pointer(PointerEvent::Cached(3))
        ));
    }

    /// What the remote's clipboard brought reaches `onClipboard` as it came:
    /// a remote copy's text, already cleaned by core under the connection's
    /// mode, and a copy that did not arrive as text with its reason.
    #[test]
    fn a_remote_copy_and_a_copy_not_made_reach_on_clipboard() {
        let text = ClipboardText::from("hello world".to_string());
        match outgoing(Ok(RdpEvent::Clipboard(ClipboardEvent::RemoteText(
            text.clone(),
        )))) {
            Outgoing::Clipboard(ClipboardReport::Text(t)) => assert_eq!(t, text),
            _ => panic!("a remote text not delivered"),
        }
        for n in [
            NotCopied::NoText,
            NotCopied::TooLarge { bytes: 1_048_578 },
            NotCopied::Unsupported,
            NotCopied::Failed,
        ] {
            match outgoing(Ok(RdpEvent::Clipboard(ClipboardEvent::NotCopied(n)))) {
                Outgoing::Clipboard(ClipboardReport::NotCopied(got)) => assert_eq!(got, n),
                _ => panic!("{n:?} not delivered"),
            }
        }
    }

    /// A remote copy's image reaches `onClipboard` as core delivered it,
    /// a PNG or decoded pixels (D6 of docs/design/2026-10-17-clipboard-images.md).
    #[test]
    fn a_remote_image_reaches_on_clipboard() {
        for image in [png_image(), rgba_image()] {
            match outgoing(Ok(RdpEvent::Clipboard(ClipboardEvent::RemoteImage(
                image.clone(),
            )))) {
                Outgoing::Clipboard(ClipboardReport::Image(got)) => assert_eq!(got, image),
                _ => panic!("{image:?} not delivered"),
            }
        }
    }

    fn png_image() -> ClipboardImage {
        ClipboardImage::Png {
            width: 48,
            height: 32,
            png: ClipboardBytes::from(b"hunter2 png".to_vec()),
        }
    }

    fn rgba_image() -> ClipboardImage {
        ClipboardImage::Rgba {
            width: 2,
            height: 1,
            pixels: ClipboardBytes::from(b"hunter2!".to_vec()),
        }
    }

    /// An image's object: its kind, its format, its size and its
    /// dimensions, fixed spellings and numbers, so nothing of its bytes can
    /// cross under a key of this list; the delivery adds `png`, `rgba`,
    /// `jpeg` or `gif`.
    #[test]
    fn a_remote_image_crosses_as_its_format_its_size_and_its_dimensions() {
        for (image, format, bytes) in [
            (
                ClipboardImage::Jpeg {
                    width: 48,
                    height: 32,
                    jpeg: ClipboardBytes::from(b"hunter2 jpeg".to_vec()),
                },
                "jpeg",
                12.0,
            ),
            (
                ClipboardImage::Gif {
                    width: 48,
                    height: 32,
                    gif: ClipboardBytes::from(b"hunter2 gif".to_vec()),
                },
                "gif",
                11.0,
            ),
        ] {
            assert_eq!(
                clipboard_fields(&ClipboardReport::Image(image)),
                [
                    ("kind", JsScalar::Text("image")),
                    ("format", JsScalar::Text(format)),
                    ("bytes", JsScalar::Number(bytes)),
                    ("width", JsScalar::Number(48.0)),
                    ("height", JsScalar::Number(32.0)),
                ]
            );
        }
        assert_eq!(
            clipboard_fields(&ClipboardReport::Image(png_image())),
            [
                ("kind", JsScalar::Text("image")),
                ("format", JsScalar::Text("png")),
                ("bytes", JsScalar::Number(11.0)),
                ("width", JsScalar::Number(48.0)),
                ("height", JsScalar::Number(32.0)),
            ]
        );
        assert_eq!(
            clipboard_fields(&ClipboardReport::Image(rgba_image())),
            [
                ("kind", JsScalar::Text("image")),
                ("format", JsScalar::Text("rgba")),
                ("bytes", JsScalar::Number(8.0)),
                ("width", JsScalar::Number(2.0)),
                ("height", JsScalar::Number(1.0)),
            ]
        );
        assert_eq!(
            clipboard_fields(&ClipboardReport::NotCopied(NotCopied::Unsupported)),
            [
                ("kind", JsScalar::Text("not-copied")),
                ("reason", JsScalar::Text("unsupported")),
                ("bytes", JsScalar::Number(0.0)),
            ]
        );
    }

    /// An image offer's outcome is a text's with `image: true`, so the page
    /// counts images apart; a text's says `image: false`.
    #[test]
    fn an_image_offers_outcome_says_it_was_an_image() {
        for image in [false, true] {
            assert_eq!(
                clipboard_fields(&ClipboardReport::Offer {
                    outcome: ClipboardOffer::Sent,
                    bytes: 9,
                    image,
                    files: false,
                    clear: false,
                    held: None,
                }),
                [
                    ("kind", JsScalar::Text("offer")),
                    ("outcome", JsScalar::Text("sent")),
                    ("bytes", JsScalar::Number(9.0)),
                    ("image", JsScalar::Bool(image)),
                    ("files", JsScalar::Bool(false)),
                    ("clear", JsScalar::Bool(false)),
                ]
            );
        }
    }

    /// A large text given up is an offer that was not sent, with the
    /// fields every offer's report has.
    #[test]
    fn a_text_given_up_is_an_offer_not_sent() {
        assert_eq!(
            clipboard_fields(&ClipboardReport::OfferGivenUp),
            [
                ("kind", JsScalar::Text("offer")),
                ("outcome", JsScalar::Text("given-up")),
                ("bytes", JsScalar::Number(0.0)),
                ("image", JsScalar::Bool(false)),
                ("files", JsScalar::Bool(false)),
                ("clear", JsScalar::Bool(false)),
            ]
        );
    }

    /// An offer core found to be the one the remote clipboard holds already
    /// (docs/design/2026-12-11-an-offer-sent-once.md) is spelled
    /// `still-offered` and says where that offer's answer stands, `leaving`,
    /// `answered` and `asked`, which the page lets a paste's keys go by. No
    /// other outcome carries the three keys.
    #[test]
    fn an_offer_still_offered_says_where_its_answer_stands() {
        for (leaving, answered, asked) in [
            (false, true, true),
            (false, true, false),
            (true, true, true),
            (false, false, false),
        ] {
            for image in [false, true] {
                assert_eq!(
                    clipboard_fields(&ClipboardReport::Offer {
                        outcome: ClipboardOffer::StillOffered,
                        bytes: 66_002,
                        image,
                        files: false,
                        clear: false,
                        held: Some(HeldOffer {
                            leaving,
                            answered,
                            asked,
                        }),
                    }),
                    [
                        ("kind", JsScalar::Text("offer")),
                        ("outcome", JsScalar::Text("still-offered")),
                        ("bytes", JsScalar::Number(66_002.0)),
                        ("image", JsScalar::Bool(image)),
                        ("files", JsScalar::Bool(false)),
                        ("clear", JsScalar::Bool(false)),
                        ("leaving", JsScalar::Bool(leaving)),
                        ("answered", JsScalar::Bool(answered)),
                        ("asked", JsScalar::Bool(asked)),
                    ]
                );
            }
        }
        assert_eq!(
            offer_outcome(&ClipboardOffer::StillOffered),
            "still-offered"
        );
        assert_eq!(
            clipboard_fields(&ClipboardReport::Offer {
                outcome: ClipboardOffer::Sent,
                bytes: 4,
                image: false,
                files: false,
                clear: false,
                held: None,
            })
            .len(),
            6,
            "a sent offer says nothing of an answer"
        );
    }

    /// A text beginning to leave in slices, and its last slice gone, are
    /// each their kind alone: nothing of the text, not even its size.
    #[test]
    fn leaving_and_left_are_their_kinds_alone() {
        assert_eq!(
            clipboard_fields(&ClipboardReport::Leaving),
            [("kind", JsScalar::Text("leaving"))]
        );
        assert_eq!(
            clipboard_fields(&ClipboardReport::Left),
            [("kind", JsScalar::Text("left"))]
        );
    }

    /// A clear's outcome is an offer's, `{ kind: 'offer', outcome }`, with
    /// `clear: true` and no bytes, since nothing of the person's crosses
    /// (docs/design/2026-10-24-file-transfer-settings.md, 4): the page
    /// tells it from a text's offer by that key alone.
    #[test]
    fn a_clears_outcome_says_it_was_a_clear() {
        for (outcome, spelled) in [
            (ClipboardOffer::Sent, "sent"),
            (ClipboardOffer::NotReady, "not-ready"),
            (ClipboardOffer::NotShared, "not-shared"),
            (ClipboardOffer::NoChannel, "no-channel"),
        ] {
            assert_eq!(
                clipboard_fields(&ClipboardReport::Offer {
                    outcome,
                    bytes: 0,
                    image: false,
                    files: false,
                    clear: true,
                    held: None,
                }),
                [
                    ("kind", JsScalar::Text("offer")),
                    ("outcome", JsScalar::Text(spelled)),
                    ("bytes", JsScalar::Number(0.0)),
                    ("image", JsScalar::Bool(false)),
                    ("files", JsScalar::Bool(false)),
                    ("clear", JsScalar::Bool(true)),
                ],
                "{outcome:?}"
            );
        }
    }

    /// What a server list holds and the server's answer to an offer reach
    /// `onClipboard` as core reported them
    /// (docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 3):
    /// `{ kind: 'remote-copy', text, image, files, other, intent }` and `{
    /// kind: 'offer-answered', ok }`, booleans all, so nothing of a copy can
    /// cross under their keys, `text` included.
    #[test]
    fn a_remote_list_and_an_offers_answer_cross_as_their_kinds_and_booleans() {
        let listed = ClipboardEvent::RemoteList {
            text: true,
            image: false,
            files: true,
            other: false,
            intent: true,
        };
        match outgoing(Ok(RdpEvent::Clipboard(listed))) {
            Outgoing::Clipboard(report) => {
                assert_eq!(
                    report,
                    ClipboardReport::RemoteList {
                        text: true,
                        image: false,
                        files: true,
                        other: false,
                        intent: true,
                    }
                );
                assert_eq!(
                    clipboard_fields(&report),
                    [
                        ("kind", JsScalar::Text("remote-copy")),
                        ("text", JsScalar::Bool(true)),
                        ("image", JsScalar::Bool(false)),
                        ("files", JsScalar::Bool(true)),
                        ("other", JsScalar::Bool(false)),
                        ("intent", JsScalar::Bool(true)),
                    ]
                );
            }
            _ => panic!("a remote list not delivered"),
        }
        for ok in [true, false] {
            match outgoing(Ok(RdpEvent::Clipboard(ClipboardEvent::OfferAnswered {
                ok,
            }))) {
                Outgoing::Clipboard(report) => {
                    assert_eq!(report, ClipboardReport::OfferAnswered { ok });
                    assert_eq!(
                        clipboard_fields(&report),
                        [
                            ("kind", JsScalar::Text("offer-answered")),
                            ("ok", JsScalar::Bool(ok)),
                        ]
                    );
                }
                _ => panic!("an offer's answer, ok {ok}, not delivered"),
            }
        }
    }

    /// The object `onClipboard` gets, but for a text's `text`, which only the
    /// delivery sets: fixed spellings and a size, so nothing of a text can
    /// cross under another key (`JsScalar::Text` is `&'static str`).
    #[test]
    fn a_clipboard_report_crosses_as_its_kind_its_reason_and_a_size() {
        let text = ClipboardText::from("hunter2".to_string());
        assert_eq!(
            clipboard_fields(&ClipboardReport::Text(text)),
            [("kind", JsScalar::Text("text"))]
        );
        let not_copied = |n| clipboard_fields(&ClipboardReport::NotCopied(n));
        assert_eq!(
            not_copied(NotCopied::NoText),
            [
                ("kind", JsScalar::Text("not-copied")),
                ("reason", JsScalar::Text("no-text")),
                ("bytes", JsScalar::Number(0.0)),
            ]
        );
        assert_eq!(
            not_copied(NotCopied::TooLarge { bytes: 1_048_578 }),
            [
                ("kind", JsScalar::Text("not-copied")),
                ("reason", JsScalar::Text("too-large")),
                ("bytes", JsScalar::Number(1_048_578.0)),
            ]
        );
        assert_eq!(
            not_copied(NotCopied::TooManyFiles { count: 1025 }),
            [
                ("kind", JsScalar::Text("not-copied")),
                ("reason", JsScalar::Text("too-many-files")),
                ("bytes", JsScalar::Number(0.0)),
                ("count", JsScalar::Number(1025.0)),
            ]
        );
        assert_eq!(
            not_copied(NotCopied::Failed),
            [
                ("kind", JsScalar::Text("not-copied")),
                ("reason", JsScalar::Text("failed")),
                ("bytes", JsScalar::Number(0.0)),
            ]
        );
    }

    /// What became of a text the page offered: `{ kind: 'offer', outcome,
    /// bytes }`, each of core's outcomes spelled as the page's helpers read
    /// them, and `bytes` the text's size as CF_UNICODETEXT carries it.
    #[test]
    fn an_offers_outcome_crosses_as_its_spelling_and_the_texts_size() {
        for (outcome, spelled) in [
            (ClipboardOffer::Sent, "sent"),
            (ClipboardOffer::AlreadyThere, "already-there"),
            (ClipboardOffer::Empty, "empty"),
            (ClipboardOffer::NotReady, "not-ready"),
            (ClipboardOffer::TooLarge { bytes: 1_048_578 }, "too-large"),
            (ClipboardOffer::NotShared, "not-shared"),
            (ClipboardOffer::NoChannel, "no-channel"),
        ] {
            assert_eq!(offer_outcome(&outcome), spelled);
            assert_eq!(
                clipboard_fields(&ClipboardReport::Offer {
                    outcome,
                    bytes: 1_048_578,
                    image: false,
                    files: false,
                    clear: false,
                    held: None,
                }),
                [
                    ("kind", JsScalar::Text("offer")),
                    ("outcome", JsScalar::Text(spelled)),
                    ("bytes", JsScalar::Number(1_048_578.0)),
                    ("image", JsScalar::Bool(false)),
                    ("files", JsScalar::Bool(false)),
                    ("clear", JsScalar::Bool(false)),
                ],
                "{outcome:?}"
            );
        }
    }

    /// The file reports (docs/design/2026-10-22-files-through-the-clipboard.md,
    /// 10): fixed spellings, counts and sizes, so no name and no byte crosses
    /// under a key of this list; the delivery adds `files` and `data`.
    #[test]
    fn the_file_reports_cross_as_their_kinds_counts_and_sizes() {
        use remo_core::{
            ClipboardFile, ClipboardFileList, ClipboardFileOffer, FileFailed, FileFetch,
        };
        let list = ClipboardFileList::from(
            ClipboardFileOffer::new(vec![ClipboardFile {
                path: vec!["a".to_string(), "b.txt".to_string()],
                size: Some(44),
                directory: false,
                modified: None,
            }])
            .unwrap(),
        );
        assert_eq!(
            clipboard_fields(&ClipboardReport::Files(list)),
            [
                ("kind", JsScalar::Text("files")),
                ("count", JsScalar::Number(1.0)),
                ("bytes", JsScalar::Number(44.0)),
            ]
        );
        assert_eq!(
            clipboard_fields(&ClipboardReport::FileData {
                stream_id: 2,
                index: 1,
                offset: 1 << 20,
                bytes: ClipboardBytes::from(b"hunter2".to_vec()),
            }),
            [
                ("kind", JsScalar::Text("file-data")),
                ("streamId", JsScalar::Number(2.0)),
                ("index", JsScalar::Number(1.0)),
                ("offset", JsScalar::Number(1_048_576.0)),
                ("bytes", JsScalar::Number(7.0)),
            ]
        );
        assert_eq!(
            clipboard_fields(&ClipboardReport::FileSize {
                stream_id: 3,
                index: 0,
                size: 44,
            }),
            [
                ("kind", JsScalar::Text("file-size")),
                ("streamId", JsScalar::Number(3.0)),
                ("index", JsScalar::Number(0.0)),
                ("size", JsScalar::Number(44.0)),
            ]
        );
        for (reason, spelled, bytes) in [
            (FileFailed::Failed, "failed", 0.0),
            (
                FileFailed::TooLarge { bytes: 1_048_577 },
                "too-large",
                1_048_577.0,
            ),
        ] {
            assert_eq!(
                clipboard_fields(&ClipboardReport::FileFailed {
                    stream_id: 4,
                    reason
                }),
                [
                    ("kind", JsScalar::Text("file-failed")),
                    ("streamId", JsScalar::Number(4.0)),
                    ("reason", JsScalar::Text(spelled)),
                    ("bytes", JsScalar::Number(bytes)),
                ]
            );
        }
        assert_eq!(
            clipboard_fields(&ClipboardReport::FileRange {
                stream_id: 5,
                index: 2,
                offset: 131_072,
                len: 131_072,
            }),
            [
                ("kind", JsScalar::Text("file-range")),
                ("streamId", JsScalar::Number(5.0)),
                ("index", JsScalar::Number(2.0)),
                ("offset", JsScalar::Number(131_072.0)),
                ("length", JsScalar::Number(131_072.0)),
            ]
        );
        for (outcome, spelled, stream) in [
            (FileFetch::Sent { stream_id: 6 }, "sent", 6.0),
            (FileFetch::Busy, "busy", 0.0),
            (FileFetch::NoList, "no-list", 0.0),
            (FileFetch::NoSuchFile, "no-such-file", 0.0),
            (FileFetch::OutOfRange, "out-of-range", 0.0),
            (FileFetch::TooLong, "too-long", 0.0),
            (FileFetch::NoChannel, "no-channel", 0.0),
        ] {
            assert_eq!(
                clipboard_fields(&ClipboardReport::Fetch {
                    outcome,
                    index: 1,
                    offset: 0,
                    len: Some(1 << 20),
                }),
                [
                    ("kind", JsScalar::Text("fetch")),
                    ("outcome", JsScalar::Text(spelled)),
                    ("streamId", JsScalar::Number(stream)),
                    ("index", JsScalar::Number(1.0)),
                    ("offset", JsScalar::Number(0.0)),
                    ("length", JsScalar::Number(1_048_576.0)),
                ],
                "{outcome:?}"
            );
        }
        assert_eq!(
            clipboard_fields(&ClipboardReport::Fetch {
                outcome: FileFetch::Sent { stream_id: 7 },
                index: 0,
                offset: 0,
                len: None,
            })[5],
            ("length", JsScalar::Number(0.0)),
            "a size fetch"
        );
        assert_eq!(
            clipboard_fields(&ClipboardReport::Offer {
                outcome: ClipboardOffer::Sent,
                bytes: 44,
                image: false,
                files: true,
                clear: false,
                held: None,
            })[4],
            ("files", JsScalar::Bool(true))
        );
    }

    #[test]
    fn deactivation_and_errors_end_the_task_with_their_reason() {
        assert!(matches!(
            outgoing(Ok(RdpEvent::Deactivated)),
            Outgoing::End(TaskEnd::Deactivated)
        ));
        match outgoing(Err(RdpError::Protocol("bad PDU".into()))) {
            Outgoing::End(end) => {
                // Display, not Debug: this text is what the page shows.
                assert_eq!(end.reason(), "RDP event error: Protocol error: bad PDU")
            }
            _ => panic!("error did not end the task"),
        }
        assert!(matches!(
            outgoing(Err(RdpError::Closed)),
            Outgoing::End(TaskEnd::EventError(RdpError::Closed))
        ));
    }

    #[test]
    fn a_redirect_hands_the_pdu_to_the_reconnect_step() {
        let redirect = {
            let mut r = ServerRedirection::default();
            r.session_id = 7;
            r
        };
        match outgoing(Ok(RdpEvent::Redirect(Box::new(redirect)))) {
            Outgoing::Redirect(r) => assert_eq!(r.session_id, 7),
            _ => panic!("redirect not routed"),
        }
    }

    #[test]
    fn ready_leaves_the_redirect_budget_alone() {
        // The task feeds every event to `RedirectBudget::observe` before
        // routing it. `Ready` has no callback and must not clear the count
        // either, or the cap the loop relies on never fires
        // (REDIRECT-CAP-REGRESSION); a painted frame is what clears it.
        assert!(matches!(outgoing(Ok(RdpEvent::Ready)), Outgoing::Ready));
        let mut budget = remo_core::RedirectBudget::new();
        assert!(matches!(
            budget.follow(),
            remo_core::FollowRedirect::Follow(1)
        ));
        budget.observe(&RdpEvent::Ready);
        assert_eq!(
            budget.used(),
            1,
            "a login that worked is not a used session"
        );
        budget.observe(&RdpEvent::Bitmap(vec![Bitmap {
            dest_left: 0,
            dest_top: 0,
            dest_right: 0,
            dest_bottom: 0,
            width: 1,
            height: 1,
            bits_per_pixel: 32,
            data: vec![1, 2, 3, 4],
        }]));
        assert_eq!(budget.used(), 0, "the desktop was served");
    }

    #[test]
    fn a_resize_neither_ends_the_session_nor_reconnects() {
        // Whatever Resize maps to (WASM-08, below), it is not a session
        // end and not a redirect.
        assert!(!matches!(
            outgoing(Ok(RdpEvent::Resize {
                width: 1024,
                height: 768,
                monitors: vec![],
            })),
            Outgoing::End(_) | Outgoing::Redirect(_)
        ));
    }

    #[test]
    fn outgoing_from_event_maps_resize() {
        assert!(
            matches!(
                outgoing(Ok(RdpEvent::Resize {
                    width: 1024,
                    height: 768,
                    monitors: vec![],
                })),
                Outgoing::Resize {
                    width: 1024,
                    height: 768,
                    ..
                }
            ),
            "a server-side resize must reach the page so the canvas follows it"
        );
    }

    fn area(left: i32, top: i32, width: u32, height: u32, primary: bool) -> MonitorArea {
        MonitorArea {
            left,
            top,
            width,
            height,
            primary,
        }
    }

    fn part(x: i32, y: i32, width: u16, height: u16) -> DesktopPart {
        DesktopPart {
            origin: (x, y),
            size: (width, height),
        }
    }

    /// The monitors a ResetGraphics lists (MS-RDPEGFX 2.2.2.14) used to be
    /// dropped here, so a page could not know where each surface belongs.
    #[test]
    fn a_resize_keeps_the_servers_monitors() {
        let served = vec![
            area(0, 0, 1920, 1080, true),
            area(1920, 0, 1280, 720, false),
        ];
        match outgoing(Ok(RdpEvent::Resize {
            width: 3200,
            height: 1080,
            monitors: served.clone(),
        })) {
            Outgoing::Resize { monitors, .. } => assert_eq!(monitors, served),
            _ => panic!("a resize is a resize"),
        }
    }

    /// With a layout asked for, one part per requested monitor, in the order
    /// asked, found by position as core's `served_parts` finds them, and
    /// `None` for one the server did not serve. Origins are from the union's
    /// top-left corner, where the pictures and the pointer start, which with
    /// a monitor left of the primary is not the primary's.
    #[test]
    fn a_requested_layout_gets_one_part_per_monitor_it_asked_for() {
        let requested = [
            Monitor::primary(1920, 1080, None),
            Monitor {
                left: -1280,
                top: 0,
                width: 1280,
                height: 720,
                primary: false,
                scale: None,
            },
        ];
        let served = [
            area(-1280, 0, 1280, 720, false),
            area(0, 0, 1920, 1080, true),
        ];
        assert_eq!(
            resize_parts(Some(&requested), &served),
            [Some(part(1280, 0, 1920, 1080)), Some(part(0, 0, 1280, 720))]
        );
        // A server that kept one monitor: the other has no part to draw.
        assert_eq!(
            resize_parts(Some(&requested), &served[1..]),
            [Some(part(0, 0, 1920, 1080)), None]
        );
        // One that described none, as a ResetGraphics may.
        assert_eq!(resize_parts(Some(&requested), &[]), [None, None]);
    }

    /// With no layout asked for, the page is told what the server served,
    /// each monitor a part, from the same corner.
    #[test]
    fn without_a_layout_the_served_monitors_are_the_parts() {
        let served = [
            area(0, 0, 1920, 1080, true),
            area(-1280, -100, 1280, 720, false),
        ];
        assert_eq!(
            resize_parts(None, &served),
            [
                Some(part(1280, 100, 1920, 1080)),
                Some(part(0, 0, 1280, 720))
            ]
        );
        assert_eq!(resize_parts(None, &[]), []);
    }

    #[test]
    fn a_part_crosses_as_named_fields_each_from_its_own_source() {
        assert_eq!(
            part_fields(&part(-5, 7, 1920, 1080)),
            [
                ("x", JsScalar::Number(-5.0)),
                ("y", JsScalar::Number(7.0)),
                ("width", JsScalar::Number(1920.0)),
                ("height", JsScalar::Number(1080.0)),
            ]
        );
    }

    #[test]
    fn the_task_uses_the_core_redirect_budget_at_its_default_cap() {
        // The counting itself is core's and tested there
        // (remo-core/tests/client_redirect_budget.rs); what this pins is
        // that the page inherits that budget rather than a second one.
        assert_eq!(RedirectBudget::DEFAULT_MAX, 3);
        assert_eq!(
            TaskEnd::TooManyRedirects(RedirectBudget::new().max()).reason(),
            "giving up after 3 consecutive server redirections"
        );
    }

    /// A routing token routes the reconnect at the far end, so it goes back to
    /// the same target even when the PDU also names a host -- which is why
    /// `target_host` answers `None` for one.
    #[test]
    fn a_routing_token_reconnects_where_it_already_was() {
        let url = "ws://proxy:8081/ws?target=srv%3A3389";
        let by_token = {
            let mut r = ServerRedirection::default();
            r.load_balance_info = Some(b"Cookie: msts=1".to_vec());
            r.target_fqdn = Some("other.example".into());
            r
        };
        let route = redirect_route(url, &by_token);
        assert_eq!(route.url, url);
        assert_eq!(route.target, "srv:3389");
    }

    /// A redirection that names a host is followed to it, through the same
    /// proxy: the browser cannot open a socket anywhere else, so what changes
    /// is the `?target=` the proxy dials.
    #[test]
    fn a_named_host_is_followed_through_the_same_proxy() {
        let url = "ws://proxy:8081/ws?target=srv%3A3389";
        let by_host = {
            let mut r = ServerRedirection::default();
            r.target_fqdn = Some("other.example".into());
            r
        };
        let route = redirect_route(url, &by_host);
        assert_eq!(route.url, "ws://proxy:8081/ws?target=other.example%3A3389");
        assert_eq!(route.target, "other.example:3389");
    }

    /// The host is a server's bytes. One that will not go in a URL is not
    /// followed, and the reconnect goes where it already was rather than
    /// somewhere the server chose the spelling of.
    #[test]
    fn a_host_that_is_not_a_host_is_not_followed() {
        let url = "ws://proxy:8081/ws?target=srv%3A3389";
        let hostile = {
            let mut r = ServerRedirection::default();
            r.target_fqdn = Some("evil&log=trace".into());
            r
        };
        let route = redirect_route(url, &hostile);
        assert_eq!(route.url, url);
        assert_eq!(route.target, "srv:3389");
    }

    /// R1-58 (docs/audit/2026-11-06-release-review/): an IPv6 target, which
    /// the page's URL carries escaped, is named on the bar and in the log
    /// with its brackets, whether the redirect stays or follows a host it
    /// names; the URL is left as written.
    #[test]
    fn an_ipv6_target_is_named_with_its_brackets() {
        let url = "ws://proxy:8081/ws?target=%5B%3A%3A1%5D%3A3389";
        let route = redirect_route(url, &ServerRedirection::default());
        assert_eq!(route.url, url);
        assert_eq!(route.target, "[::1]:3389");

        let by_host = {
            let mut r = ServerRedirection::default();
            r.target_fqdn = Some("2001:db8::1".into());
            r
        };
        let route = redirect_route(url, &by_host);
        assert_eq!(
            route.url,
            "ws://proxy:8081/ws?target=%5B2001%3Adb8%3A%3A1%5D%3A3389"
        );
        assert_eq!(route.target, "[2001:db8::1]:3389");
    }

    #[test]
    fn a_proxy_url_without_a_target_has_nothing_to_report() {
        let by_host = {
            let mut r = ServerRedirection::default();
            r.target_fqdn = Some("other.example".into());
            r
        };
        let route = redirect_route("ws://proxy:8081/ws", &by_host);
        assert_eq!(route.url, "ws://proxy:8081/ws");
        assert_eq!(route.target, "");
    }

    #[test]
    fn bitmap_args_follow_the_on_bitmap_parameter_order() {
        let mut bmp = bitmap(10, 20);
        // The page is handed converted pixels, so the wire depth is the
        // wasm side's business alone and is not one of the arguments.
        bmp.bits_per_pixel = 16;
        assert_eq!(bitmap_args(&bmp), (10, 20, 2, 3));
        assert_eq!(bitmap_args(&bitmap(0, 0)), (0, 0, 2, 3));
    }

    #[test]
    fn bitmap_coords_cross_to_js_as_signed() {
        let (left, top, ..) = bitmap_args(&bitmap(-5, -7));
        assert_eq!(i64::from(left), -5);
        assert_eq!(i64::from(top), -7);
    }

    /// Every value is distinct, so a key given another key's value -- `x` and
    /// `y`, or the two visible sides, the swap positional arguments made
    /// easy -- fails here rather than drawing a monitor in the wrong place.
    #[test]
    fn an_h264_chunk_crosses_as_named_fields_each_from_its_own_source() {
        // 0x65 is an IDR slice, so `new` reads the unit as a keyframe.
        let mut nal = H264NalEvent::new(vec![0, 0, 0, 1, 0x65, 0x88]);
        (nal.surface_id, nal.dest_left, nal.dest_top) = (7, -30, 40);
        (nal.visible_width, nal.visible_height) = (1800, 2098);
        nal.frame_id = 41;
        assert_eq!(
            h264_fields(&nal),
            [
                ("x", JsScalar::Number(-30.0)),
                ("y", JsScalar::Number(40.0)),
                ("isKey", JsScalar::Bool(true)),
                ("frameId", JsScalar::Number(41.0)),
                ("surfaceId", JsScalar::Number(7.0)),
                ("visibleWidth", JsScalar::Number(1800.0)),
                ("visibleHeight", JsScalar::Number(2098.0)),
            ]
        );
    }

    /// A picture the page keeps for core names its ticket; a picture the
    /// page draws as it decodes has no such key. Each step and each read
    /// says what it is and of which ticket, each key from its own source.
    #[test]
    fn a_kept_picture_names_its_ticket_and_each_step_and_read_says_what_it_is() {
        let mut nal = H264NalEvent::new(vec![0, 0, 0, 1, 0x65, 0x88]);
        assert_eq!(kept_field(&nal), None);
        nal.kept = Some(9);
        assert_eq!(kept_field(&nal), Some(("kept", JsScalar::Number(9.0))));
        assert_eq!(
            picture_step_fields(PictureStep::Show(9)),
            Some([
                ("kind", JsScalar::Text("show")),
                ("ticket", JsScalar::Number(9.0))
            ])
        );
        assert_eq!(
            picture_step_fields(PictureStep::Release(4)),
            Some([
                ("kind", JsScalar::Text("release")),
                ("ticket", JsScalar::Number(4.0))
            ])
        );
        let read = Readback {
            ticket: 9,
            left: 216,
            top: 131,
            width: 848,
            height: 480,
        };
        assert_eq!(
            picture_read_fields(&read),
            [
                ("kind", JsScalar::Text("read")),
                ("ticket", JsScalar::Number(9.0)),
                ("x", JsScalar::Number(216.0)),
                ("y", JsScalar::Number(131.0)),
                ("width", JsScalar::Number(848.0)),
                ("height", JsScalar::Number(480.0)),
            ]
        );
    }

    /// `part` is the index of the part holding the picture, or `null`;
    /// `clip` is what of it to paint under `onResize`'s keys for a part, or
    /// `null` with `part` when nothing is painted.
    #[test]
    fn a_chunks_clip_crosses_as_its_part_and_rectangle_or_nulls() {
        let in_part = PictureClip {
            part: Some(1),
            area: part(1280, 0, 1280, 800),
        };
        assert_eq!(
            clip_fields(Some(&in_part)),
            (JsScalar::Number(1.0), Some(part_fields(&in_part.area)))
        );
        assert_eq!(
            part_fields(&in_part.area),
            [
                ("x", JsScalar::Number(1280.0)),
                ("y", JsScalar::Number(0.0)),
                ("width", JsScalar::Number(1280.0)),
                ("height", JsScalar::Number(800.0)),
            ]
        );
        let no_part = PictureClip {
            part: None,
            area: part(30, 40, 64, 64),
        };
        assert_eq!(
            clip_fields(Some(&no_part)),
            (JsScalar::Null, Some(part_fields(&no_part.area)))
        );
        assert_eq!(clip_fields(None), (JsScalar::Null, None));
    }

    #[test]
    fn audio_args_widen_the_u16_fields() {
        let format = AudioFormat {
            channels: u16::MAX,
            sample_rate: u32::MAX,
            bits_per_sample: 8,
            codec: AudioCodec::Pcm,
        };
        assert_eq!(audio_args(&format), (u32::MAX, 65535, 8));
    }

    #[test]
    fn audio_codec_str_names_each_codec() {
        assert_eq!(audio_codec_str(AudioCodec::Pcm), "pcm");
        assert_eq!(audio_codec_str(AudioCodec::Opus), "opus");
    }

    /// D-7: each kind of end, from what the task knows and what the socket's
    /// Close event said; the page reads `lost` for its reconnect and `lost`
    /// with a code other than 1011 for keeping a rejoin token
    /// (`connectionLost`, `rejoinDropped`).
    #[test]
    fn an_end_is_classified_by_the_servers_word_the_close_or_the_error() {
        let close = |code: u16, reason: &str| WsClose {
            code,
            reason: reason.into(),
        };
        let bare = |kind| EndStatus {
            kind,
            code: None,
            reason: String::new(),
        };
        assert_eq!(
            EndStatus::of_end(&TaskEnd::Disconnected, None),
            EndStatus::user()
        );
        assert_eq!(
            EndStatus::of_end(&TaskEnd::Disconnected, Some(&close(1006, ""))),
            EndStatus::user(),
            "a disconnect is the person's whatever the socket did after"
        );
        assert_eq!(
            EndStatus::of_end(&TaskEnd::Deactivated, None),
            bare(EndKind::Server)
        );
        // The server said why before it hung up: its code and words.
        let said = TaskEnd::EventError(RdpError::Disconnected(ErrorInfo(0x0C)));
        assert_eq!(
            EndStatus::of_end(&said, Some(&close(1000, SERVER_ENDED_REASON))),
            EndStatus {
                kind: EndKind::Server,
                code: Some(0x0C),
                reason: ErrorInfo(0x0C).to_string(),
            }
        );
        // The stream ended without a word: an ultimatum, or the leg closed.
        let closed = TaskEnd::EventError(RdpError::Closed);
        assert_eq!(EndStatus::of_end(&closed, None), bare(EndKind::Server));
        assert_eq!(
            EndStatus::of_end(&closed, Some(&close(1000, SERVER_ENDED_REASON))).kind,
            EndKind::Server
        );
        assert_eq!(
            EndStatus::of_end(&closed, Some(&close(1005, ""))).kind,
            EndKind::Server
        );
        // Lost on the way: the browser's leg, the target's leg, a socket
        // that never opened.
        let io = |text: &str| TaskEnd::EventError(RdpError::Io(text.into()));
        for (c, why) in [
            (1006, ""),
            (1001, "going away"),
            (1011, SERVER_FAILED_REASON),
        ] {
            let status = EndStatus::of_end(&io("websocket closed"), Some(&close(c, why)));
            assert_eq!(status.kind, EndKind::Lost, "{c} {why}");
            assert_eq!(status.code, Some(u32::from(c)));
            assert_eq!(status.reason, why);
        }
        for text in [
            CLOSED_BEFORE_OPEN,
            ERROR_BEFORE_OPEN,
            "timed out after 30s waiting for the proxy to open the connection",
        ] {
            assert_eq!(
                EndStatus::of_end(&TaskEnd::ReconnectFailed(text.into()), None),
                bare(EndKind::Lost),
                "{text}"
            );
            assert_eq!(
                EndStatus::of_end(&io(text), None),
                bare(EndKind::Lost),
                "{text}"
            );
        }
        // The proxy's own ends and refusals, by their Close frame.
        for (c, why) in [
            (1008, "target not allowed"),
            (1011, "no root certificates"),
            (1000, "idle"),
            (1000, "max duration"),
        ] {
            let status = EndStatus::of_end(&io("websocket closed"), Some(&close(c, why)));
            assert_eq!(status.kind, EndKind::Proxy, "{c} {why}");
            assert_eq!(
                (status.code, status.reason.as_str()),
                (Some(u32::from(c)), why)
            );
        }
        // What would happen again: a refusal, a PDU core could not read, a
        // budget spent, a redirected login refused.
        assert_eq!(
            EndStatus::of_end(&TaskEnd::EventError(RdpError::Protocol("bad".into())), None),
            bare(EndKind::Failed)
        );
        assert_eq!(
            EndStatus::of_end(&TaskEnd::TooManyRedirects(3), None),
            bare(EndKind::Failed)
        );
        assert_eq!(
            EndStatus::of_end(
                &TaskEnd::RedirectedLoginFailed(RdpError::Auth("NTLM".into())),
                Some(&close(1000, SERVER_ENDED_REASON))
            ),
            bare(EndKind::Failed),
            "a refusal is a refusal whatever the socket did after"
        );
        assert_eq!(
            EndStatus::of_error(&RdpError::Io("proxy error: stale".into()), None),
            bare(EndKind::Failed)
        );
        for kind in [
            EndKind::User,
            EndKind::Server,
            EndKind::Lost,
            EndKind::Proxy,
            EndKind::Failed,
        ] {
            assert_eq!(kind.name(), format!("{kind:?}").to_lowercase());
        }
    }

    #[test]
    fn only_a_user_disconnect_closes_without_a_reason() {
        assert_eq!(TaskEnd::Disconnected.reason(), "");
        assert_eq!(
            TaskEnd::Deactivated.reason(),
            "session deactivated by server"
        );
        assert_eq!(
            TaskEnd::EventError(RdpError::Closed).reason(),
            "RDP event error: Connection closed"
        );
        assert_eq!(
            TaskEnd::TooManyRedirects(3).reason(),
            "giving up after 3 consecutive server redirections"
        );
        assert_eq!(
            TaskEnd::ReconnectFailed("websocket closed before open".into()).reason(),
            "reconnect after server redirection failed: websocket closed before open"
        );
        assert_eq!(
            TaskEnd::RedirectedLoginFailed(RdpError::Auth("NTLM".into())).reason(),
            "redirected login failed: Authentication error: NTLM"
        );
    }
}
