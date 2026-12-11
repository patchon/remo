//! Clipboard sharing (MS-RDPECLIP) over the `cliprdr` static virtual channel:
//! text as CF_UNICODETEXT (13), both ways, and, for a login that asks
//! ([`LoginOptions::clipboard_images`](crate::LoginOptions::clipboard_images)),
//! images: PNG under the registered names `image/png` and `PNG`, bitmaps
//! as CF_DIBV5 (17) and CF_DIB (8) (`docs/design/2026-10-17-clipboard-images.md`),
//! and, since `docs/design/2026-10-25-clipboard-image-formats.md`, JPEG and
//! GIF under `image/jpeg` or `JFIF` and `image/gif` or `GIF`.
//!
//! What a frontend sees of it is here: the text and images it offers and
//! receives ([`ClipboardText`], [`ClipboardImage`], [`ClipboardImageOffer`],
//! [`ClipboardBytes`]), the two settings a connection chooses
//! ([`ClipboardDirection`] and [`ClipboardControls`]), what became of an
//! offer ([`ClipboardOffer`]) and of a remote copy ([`ClipboardEvent`],
//! [`NotCopied`]), and the limits. The PDUs, the CF_UNICODETEXT and DIB
//! codecs, the PNG size reader and the channel's state machine are
//! crate-private: nothing outside core names a PDU, and a frontend keeps no
//! copy of any rule here.
//!
//! The rules come from spikes against gnome-remote-desktop rather than from
//! the specification's defaults (`docs/design/2026-09-28-clipboard.md`):
//!
//! - **Offering is sending.** gnome-remote-desktop fetches an offered text as
//!   soon as the Format List arrives, not at a paste, so an offer is a
//!   transfer.
//! - **The first Format List is always empty**, whatever the local clipboard
//!   holds: a first offer overwrites the user's remote clipboard.
//! - **Clearing is offering the empty text**: gnome-remote-desktop sets its
//!   selection only for a Format List that names a format, and keeps the
//!   remote copy for an empty one
//!   (`docs/design/2026-10-24-file-transfer-settings.md`, 4).
//! - **Remote text is fetched when its list arrives**, a departure from
//!   MS-RDPECLIP 1.3.1.4's delayed rendering, which a browser cannot offer
//!   the local clipboard; but only within
//!   [`COPY_INTENT_WINDOW`] of a key or button event the session sent after
//!   the server answered the empty first list. A list the server sends
//!   before that answer is the remote clipboard as it stood at connect and
//!   is never fetched. gnome-remote-desktop sends that list just after its
//!   answer instead (11 ms after it, measured), and there it is kept out by
//!   copy intent alone: a key or button sent in between would make it look
//!   like the user's copy.
//! - **Only CF_UNICODETEXT is read** of text, never CF_TEXT (1), which the
//!   server passes through in whatever encoding the application chose.
//! - **An image wins a server list**: one that offers an image this client
//!   reads fetches the image and nothing else from it, PNG before CF_DIBV5
//!   before CF_DIB, since an application that copies an image lists its
//!   markup as text too. The fetch, copy-intent, direction and echo rules
//!   are the text's. A request the server fails is followed by one for the
//!   list's next image format, in that order, and never by its text: a
//!   client may ask again after a failed request (MS-RDPECLIP 2.2.5.2), and
//!   xrdp lists CF_DIBV5 and serves CF_DIB alone (SC-28 of
//!   docs/audit/2026-11-16-server-compatibility.md).
//! - **Remote text loses the control characters the connection's
//!   [`ClipboardControls`] names** before any frontend sees it.
//!
//! Clipboard contents are the user's. Nothing here logs them, at any level,
//! and every type that carries them prints its length (and an image its
//! dimensions) and nothing else.

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

pub(crate) mod dib;
pub(crate) mod files;
pub(crate) mod gif;
pub(crate) mod handler;
pub(crate) mod jpeg;
pub(crate) mod pdu;
pub(crate) mod png;

pub use files::{ClipboardFile, ClipboardFileList, ClipboardFileOffer, MAX_CLIPBOARD_FILES};
pub use pdu::ClipboardBytes;
pub use text::{ClipboardTextOffered, ClipboardTextPieces};
pub(crate) mod text;

/// The most bytes one File Contents Request asks for, either way, and so
/// the most one File Contents Response carries: 1 MiB. A download's response
/// is the 8-byte CLIPRDR_HEADER, the 4-byte streamId (2.2.5.4) and the data,
/// and a server may append product note <1>'s four uncounted bytes after it,
/// so a file fetch in flight admits [`MAX_CLIPRDR_FILE_MESSAGE_LEN`]
/// (docs/design/2026-10-22-files-through-the-clipboard.md, 5); an upload
/// sends no note <1> bytes and fits [`MAX_CLIPRDR_MESSAGE_LEN`]. This
/// client's fetches ask for no more; a server's request for more is FAILed
/// (MS-RDPECLIP 2.2.5.3 names no maximum; grd asks 128 KiB). The spike's
/// 1 MiB ranges ran at 48.6 MB/s on the LAN.
pub const MAX_FILE_RANGE_BYTES: u32 = 1 << 20;

/// The most of a server's range requests that wait on the frontend at
/// once, each answered by its own stream id; one past them is FAILed
/// unread. grd asks two 128 KiB ranges at a time (its FUSE mount passes the
/// kernel's readahead on), and refusing the second turned the file's
/// readahead off, each read error dividing it by four, so a copy went on at
/// 4 KiB a round trip (2026-10-23). Eight at [`MAX_FILE_RANGE_BYTES`] each
/// holds what the page may read for them to 8 MiB.
pub(crate) const MAX_PENDING_RANGES: usize = 8;

/// The largest text that crosses either way unless the login says otherwise
/// ([`LoginOptions::clipboard_text_limit`](crate::LoginOptions::clipboard_text_limit)),
/// in bytes as CF_UNICODETEXT encodes it ([`unicode_text_len`]): 2 MiB,
/// about a million characters.
///
/// A limit at all is this client's, not the specification's: MS-RDPECLIP
/// 2.2.1's `dataLen` is a UINT32, and a server could otherwise announce a
/// copy the client would have to buffer whole before it could refuse it. An
/// offer past the session's limit is [`ClipboardOffer::TooLarge`] and a
/// remote text past it is [`NotCopied::TooLarge`], each logged when it
/// bites. It was 1 MiB for every session until 2026-11-23, when a person
/// with more to paste asked what the number was for
/// (docs/design/2026-11-23-a-paste-in-slices.md, 1 and 14).
pub const DEFAULT_CLIPBOARD_TEXT_BYTES: usize = 2 << 20;

/// The most a session's text limit can be: 32 MiB, the image's cap
/// ([`MAX_CLIPBOARD_IMAGE_BYTES`]), which gnome-remote-desktop 46 and 51
/// and Windows 11 and Server 2025 take whole both ways (the same design,
/// 2). A limit asked for past it is this.
pub const MAX_CLIPBOARD_TEXT_BYTES: usize = 32 << 20;

/// The most one reassembled `cliprdr` message may hold while no copy is
/// awaited: a megabyte behind its 8-byte CLIPRDR_HEADER (MS-RDPECLIP
/// 2.2.1), and the four bytes that product note <1> says Windows Server
/// 2003 to 2012 R2 append to every clipboard PDU without counting them in
/// `dataLen`. What a server sends unasked is a Format List, a request or a
/// file list's answer, none of which is near it
/// ([`MAX_CLIPBOARD_FILES`] entries of 592 bytes are 606 KiB). A chain
/// announcing more is dropped at its first chunk.
pub const MAX_CLIPRDR_MESSAGE_LEN: usize = (1 << 20) + 8 + 4;

/// The most one reassembled `cliprdr` message may hold while a text is
/// awaited under a limit of `limit` bytes: the text behind the 8-byte
/// CLIPRDR_HEADER and product note <1>'s four bytes, as for
/// [`MAX_CLIPRDR_MESSAGE_LEN`]. The channel's reassembly takes a message
/// this large only while a text's answer is in flight or owed.
pub const fn cliprdr_text_message_len(limit: usize) -> usize {
    limit.saturating_add(8 + 4)
}

/// The largest image that crosses either way: 32 MiB, as a PNG's bytes or a
/// DIB's on the wire, and as the RGBA a DIB or a PNG's declared size decodes
/// to. A 3840 × 2160 DIB of 32 bits a pixel is 33,177,640 bytes, 31.6 MiB.
///
/// This client's number, as [`MAX_CLIPBOARD_TEXT_BYTES`] is. An image offer
/// past it is [`ClipboardOffer::TooLarge`] and a remote image past it is
/// [`NotCopied::TooLarge`]. The channel's reassembly takes a message this
/// large only while an image is awaited; otherwise the text's cap holds.
pub const MAX_CLIPBOARD_IMAGE_BYTES: usize = 32 << 20;

/// The most one reassembled `cliprdr` message may hold while an image is
/// awaited: [`MAX_CLIPBOARD_IMAGE_BYTES`] behind the 8-byte CLIPRDR_HEADER
/// and product note <1>'s four bytes, as for [`MAX_CLIPRDR_MESSAGE_LEN`].
pub const MAX_CLIPRDR_IMAGE_MESSAGE_LEN: usize = MAX_CLIPBOARD_IMAGE_BYTES + 8 + 4;

/// The most one reassembled `cliprdr` message may hold while a file fetch is
/// in flight: [`MAX_FILE_RANGE_BYTES`] of data behind the 8-byte
/// CLIPRDR_HEADER, the 4-byte streamId (MS-RDPECLIP 2.2.5.4) and product note
/// <1>'s four bytes, which Windows 7/8/8.1 and Server 2008 to 2012 R2 append
/// to every clipboard PDU without counting them in `dataLen`. Reading the
/// screen-sized text cap here dropped such a response as too large, so files
/// over about 1 MiB could not be saved (R1-63,
/// docs/audit/2026-11-06-release-review). A text answer (no streamId) fits
/// inside it.
pub const MAX_CLIPRDR_FILE_MESSAGE_LEN: usize = MAX_FILE_RANGE_BYTES as usize + 8 + 4 + 4;

/// How long a request for the remote text may wait with nothing arriving on
/// the channel before it is abandoned and reported as [`NotCopied::Failed`].
///
/// gnome-remote-desktop starts its answer within about 4 s of a request,
/// with FAIL if it could not read its own clipboard in time, unless its
/// clipboard is off or FreeRDP's cliprdr thread has ended; then it answers
/// nothing, and waiting for ever would hold every later remote copy behind a
/// request that will not be answered. An abandoned request is still owed its
/// answer, since every request is answered (MS-RDPECLIP 3.1.5.4.2) and
/// 2.2.5.2 carries no request id to match a late one by: one that comes after
/// all is counted off against it and taken for no later request's.
///
/// How long an answer takes to arrive once it has started is the link's, not
/// the server's: spike A's 100 kB copy came as 13 chunks of 16,256 bytes, and
/// one at [`MAX_CLIPBOARD_TEXT_BYTES`] would need about 1.7 Mbit/s for the
/// clipboard alone to be in within 5 s of its request, on the stream the
/// desktop's video shares. So the wait starts again at every chunk that
/// arrives on the channel without completing a message: this is 5 s with
/// nothing arriving, not 5 s to the whole answer, and a server that keeps
/// sending chunks keeps a request waiting. Measured by the clock the frontend
/// injects; without one, no request expires by age.
pub(crate) const CLIPBOARD_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// How soon after a key or button event the session sent a server's Format
/// List is taken as the user's own copy, and fetched.
///
/// A copy made through the session follows its key or click by 20 to 100 ms
/// (spike A). A list that follows none is the remote clipboard changing on
/// its own, a remote program or a clipboard manager, and writing that over
/// the local clipboard is not what the user asked for. Without a clock, any
/// key or button event since the server answered the empty first list
/// counts.
pub const COPY_INTENT_WINDOW: Duration = Duration::from_secs(2);

/// How long after a remote text was delivered an offer of the same text is
/// still taken for the frontend's own write coming back, and not sent.
///
/// A frontend that writes a remote text to the local clipboard hears about
/// its own write: Chrome's `clipboardchange` 3 to 7 ms later (spike B).
/// Offered back, it would replace the remote clipboard, often richer than
/// plain text, with the same text. While no newer server list has come, and
/// no offer of this client's, the remote clipboard still holds it anyway;
/// this window covers either coming in between.
pub(crate) const ECHO_WINDOW: Duration = Duration::from_secs(1);

/// Clipboard text, as a frontend offers it or receives it.
///
/// It prints its length and nothing else: `Debug` gives
/// `ClipboardText(<n> bytes)`, and there is no `Display`, no `Deref` and no
/// `AsRef<str>`, so the text is reached only by a call spelled
/// [`as_str`](Self::as_str) or `into_string`, never by a
/// `{}` or `{:?}` that happened to be in a log line.
///
/// ```
/// use remo_core::protocol::cliprdr::ClipboardText;
///
/// let text = ClipboardText::from(String::from("hunter2"));
/// assert_eq!(format!("{text:?}"), "ClipboardText(7 bytes)");
/// assert_eq!(text.as_str(), "hunter2");
/// ```
///
/// ```compile_fail
/// use remo_core::protocol::cliprdr::ClipboardText;
///
/// let text = ClipboardText::from(String::from("hunter2"));
/// let _ = format!("{text}"); // no Display
/// ```
///
/// ```compile_fail
/// use remo_core::protocol::cliprdr::ClipboardText;
///
/// let text = ClipboardText::from(String::from("hunter2"));
/// let _: &str = &text; // no Deref
/// ```
///
/// ```compile_fail
/// use remo_core::protocol::cliprdr::ClipboardText;
///
/// fn show(_: impl AsRef<str>) {}
/// show(ClipboardText::from(String::from("hunter2"))); // no AsRef<str>
/// ```
#[derive(Clone, PartialEq, Eq)]
pub struct ClipboardText(String);

impl ClipboardText {
    /// The text itself. The one way to borrow it, so that every place that
    /// reads clipboard contents says so.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The text itself, by value.
    pub(crate) fn into_string(self) -> String {
        self.0
    }

    /// The text's length in bytes of UTF-8: what `Debug` prints, and not the
    /// size on the wire, which is [`unicode_text_len`].
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the text is empty.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<String> for ClipboardText {
    fn from(text: String) -> Self {
        ClipboardText(text)
    }
}

impl fmt::Debug for ClipboardText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ClipboardText({} bytes)", self.0.len())
    }
}

/// An image from the remote's clipboard, as the frontend receives it.
///
/// It prints its kind, its dimensions and its length and nothing else, as
/// [`ClipboardBytes`] does: `Png(48x48, 2154 bytes)`.
#[non_exhaustive]
#[derive(Clone, PartialEq, Eq)]
pub enum ClipboardImage {
    /// PNG bytes as the remote sent them, undecoded, under `image/png` or
    /// `PNG`. `width` and `height` are what its IHDR declares (PNG 11.2.1),
    /// which [`MAX_CLIPBOARD_IMAGE_BYTES`] holds `width × height × 4` to, so
    /// that a small PNG cannot decode huge in the frontend.
    Png {
        /// The width its IHDR declares.
        width: u32,
        /// The height its IHDR declares.
        height: u32,
        /// The PNG, as the remote sent it.
        png: ClipboardBytes,
    },
    /// A CF_DIBV5 or CF_DIB decoded by core: RGBA, four bytes a pixel, the
    /// top row first, `width × height × 4` bytes.
    Rgba {
        /// Its width in pixels.
        width: u32,
        /// Its height in pixels.
        height: u32,
        /// RGBA, four bytes a pixel, the top row first.
        pixels: ClipboardBytes,
    },
    /// JPEG bytes as the remote sent them, undecoded, under `image/jpeg` or
    /// `JFIF` (docs/design/2026-10-25-clipboard-image-formats.md, 2).
    /// `width` and `height` are what its frame header declares (ITU-T T.81
    /// B.2.2), held to the cap as a PNG's IHDR is; the frontend decodes it.
    Jpeg {
        /// The width its frame header declares.
        width: u32,
        /// The height its frame header declares.
        height: u32,
        /// The JPEG, as the remote sent it.
        jpeg: ClipboardBytes,
    },
    /// GIF bytes as the remote sent them, undecoded, under `image/gif` or
    /// `GIF` (the same design). `width` and `height` are the union of its
    /// logical screen and its first image descriptor (GIF89a, 18 and 20),
    /// which is what a browser decodes of its first frame, held to the cap.
    Gif {
        /// The picture's width: the union of the logical screen and the
        /// first frame.
        width: u32,
        /// The picture's height: the union of the logical screen and the
        /// first frame.
        height: u32,
        /// The GIF, as the remote sent it.
        gif: ClipboardBytes,
    },
}

impl ClipboardImage {
    /// Its width in pixels.
    pub fn width(&self) -> u32 {
        match self {
            ClipboardImage::Png { width, .. }
            | ClipboardImage::Rgba { width, .. }
            | ClipboardImage::Jpeg { width, .. }
            | ClipboardImage::Gif { width, .. } => *width,
        }
    }

    /// Its height in pixels.
    pub fn height(&self) -> u32 {
        match self {
            ClipboardImage::Png { height, .. }
            | ClipboardImage::Rgba { height, .. }
            | ClipboardImage::Jpeg { height, .. }
            | ClipboardImage::Gif { height, .. } => *height,
        }
    }

    /// Its bytes: the PNG's, the JPEG's or the GIF's as they came, or the
    /// RGBA's.
    pub fn bytes(&self) -> &ClipboardBytes {
        match self {
            ClipboardImage::Png { png, .. } => png,
            ClipboardImage::Rgba { pixels, .. } => pixels,
            ClipboardImage::Jpeg { jpeg, .. } => jpeg,
            ClipboardImage::Gif { gif, .. } => gif,
        }
    }
}

impl fmt::Debug for ClipboardImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self {
            ClipboardImage::Png { .. } => "Png",
            ClipboardImage::Rgba { .. } => "Rgba",
            ClipboardImage::Jpeg { .. } => "Jpeg",
            ClipboardImage::Gif { .. } => "Gif",
        };
        write!(
            f,
            "{kind}({}x{}, {} bytes)",
            self.width(),
            self.height(),
            self.bytes().len()
        )
    }
}

/// The format an image was pasted as when it was not a PNG, offered to the
/// remote as itself beside the PNG and the bitmaps, so an application there
/// gets the file's own bytes and no second compression
/// (docs/design/2026-10-25-clipboard-image-formats.md, 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodedFormat {
    /// JPEG, listed under `image/jpeg` and `JFIF`.
    Jpeg,
    /// GIF, listed under `image/gif` and `GIF`.
    Gif,
}

/// An image a frontend offers the remote: the PNG it has, and the same
/// image's pixels, from which core builds the CF_DIBV5 and CF_DIB it also
/// offers; and, for an image pasted as a JPEG or GIF, the file's own bytes
/// ([`with_original`](Self::with_original)), offered first under its names.
///
/// Built only well formed: [`new`](Self::new) refuses pixels that are not
/// `width × height × 4` bytes. It prints its dimensions and its lengths.
#[derive(Clone, PartialEq, Eq)]
pub struct ClipboardImageOffer {
    pub(crate) png: ClipboardBytes,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: ClipboardBytes,
    pub(crate) original: Option<(EncodedFormat, ClipboardBytes)>,
    /// Made by a paste that may find the remote clipboard holding this
    /// picture from us already ([`offered_again`](Self::offered_again)).
    pub(crate) again: bool,
}

impl ClipboardImageOffer {
    /// The offer of `png`, whose pixels are `rgba`, `width × height`, RGBA,
    /// the top row first; `None` when a side is 0 or `rgba` is not `width ×
    /// height × 4` bytes long, so a malformed offer is never built.
    pub fn new(png: Vec<u8>, width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        // In u128, where two u32 sides and four bytes cannot overflow.
        let expected = u128::from(width) * u128::from(height) * 4;
        (width > 0 && height > 0 && rgba.len() as u128 == expected).then(|| ClipboardImageOffer {
            png: ClipboardBytes::from(png),
            width,
            height,
            rgba: ClipboardBytes::from(rgba),
            original: None,
            again: false,
        })
    }

    /// The same offer, made by a paste that may find the remote clipboard
    /// holding this very picture from us already: the browser's paste in
    /// Chrome's automatic mode, after the offer made as the picture was
    /// copied. It is then [`ClipboardOffer::StillOffered`] and sends nothing
    /// (docs/design/2026-12-11-an-offer-sent-once.md); an offer not marked
    /// so is always sent, since a copy made here makes the remote clipboard
    /// ours anew.
    pub fn offered_again(mut self) -> Self {
        self.again = true;
        self
    }

    /// Whether the two are the same picture: their sizes first, then their
    /// PNG, their pixels and the file each was pasted from, whatever either
    /// was offered as.
    pub(crate) fn same_picture(&self, other: &ClipboardImageOffer) -> bool {
        (self.width, self.height, self.png.len(), self.rgba.len())
            == (other.width, other.height, other.png.len(), other.rgba.len())
            && self.png == other.png
            && self.rgba == other.rgba
            && self.original == other.original
    }

    /// The same offer with the file the image was pasted from, `bytes` of
    /// `format`, offered as itself under that format's names ahead of the
    /// PNG's; empty bytes add nothing.
    pub fn with_original(mut self, format: EncodedFormat, bytes: Vec<u8>) -> Self {
        self.original = (!bytes.is_empty()).then(|| (format, ClipboardBytes::from(bytes)));
        self
    }

    /// The format the image was pasted as, when it was a JPEG or GIF.
    pub(crate) fn original_format(&self) -> Option<EncodedFormat> {
        self.original.as_ref().map(|(format, _)| *format)
    }

    /// Its width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Its height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The size the offer is held to [`MAX_CLIPBOARD_IMAGE_BYTES`] by: the
    /// largest of the PNG, the CF_DIBV5 it would build (a 124-byte header
    /// and four bytes a pixel; the CF_DIB is the same less 84 bytes) and the
    /// original, where there is one.
    pub fn bytes(&self) -> usize {
        self.png
            .len()
            .max(self.rgba.len().saturating_add(124))
            .max(self.original.as_ref().map_or(0, |(_, bytes)| bytes.len()))
    }
}

impl fmt::Debug for ClipboardImageOffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ClipboardImageOffer({}x{}, png {} bytes, rgba {} bytes",
            self.width,
            self.height,
            self.png.len(),
            self.rgba.len()
        )?;
        if let Some((format, bytes)) = &self.original {
            write!(f, ", {format:?} {} bytes", bytes.len())?;
        }
        write!(f, ")")
    }
}

/// Which way text may cross, per connection.
///
/// A filter this client applies, as FreeRDP's `/clipboard:direction-to` is,
/// not something the server is told, so it can change mid-session. Whether
/// the channel exists at all is decided at login and is not a direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardDirection {
    /// Both ways.
    Both,
    /// From this computer to the remote only: the remote's text is never
    /// fetched.
    ToRemote,
    /// From the remote to this computer only: nothing local is offered.
    ToLocal,
    /// Neither way: the channel stays open (it cannot close mid-session),
    /// every server Format List is still answered OK, but nothing is
    /// fetched and nothing is offered. The clipboard off for a session
    /// (docs/design/2026-10-22-clipboard-paused.md); never a stored
    /// setting.
    Paused,
}

impl ClipboardDirection {
    /// Whether text offered here may go to the remote.
    pub fn allows_to_remote(self) -> bool {
        matches!(
            self,
            ClipboardDirection::Both | ClipboardDirection::ToRemote
        )
    }

    /// Whether the remote's text may come to this computer.
    pub fn allows_to_local(self) -> bool {
        matches!(self, ClipboardDirection::Both | ClipboardDirection::ToLocal)
    }

    /// What the connect line says of the clipboard, as the wasm's console
    /// and the live harness both log it at connect
    /// (docs/design/2026-09-28-clipboard.md, "Logging"): `clipboard: both
    /// ways, control characters: strip`, the mode left out when the
    /// direction is to the remote only, where it does nothing. Here once, so
    /// that no two callers can come to say the setting two ways. Words
    /// and spellings, never a character of any text.
    pub fn connect_line(self, controls: ClipboardControls) -> String {
        let words = self.words();
        if self.allows_to_local() {
            format!("clipboard: {words}, control characters: {controls}")
        } else {
            format!("clipboard: {words}")
        }
    }

    /// The direction in words, as a person reads it in a log line, where
    /// [`Display`](fmt::Display) is the spelling a setting is typed and
    /// stored in.
    fn words(self) -> &'static str {
        match self {
            ClipboardDirection::Both => "both ways",
            ClipboardDirection::ToRemote => "to the remote only",
            ClipboardDirection::ToLocal => "to this computer only",
            ClipboardDirection::Paused => "paused",
        }
    }
}

/// The one spelling the wasm's `connect()` key and the page's stored value
/// both use.
impl fmt::Display for ClipboardDirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ClipboardDirection::Both => "both",
            ClipboardDirection::ToRemote => "to-remote",
            ClipboardDirection::ToLocal => "to-local",
            ClipboardDirection::Paused => "paused",
        })
    }
}

/// Exactly the spellings `Display` writes: no trimming and no case folding,
/// so a setting reads one way wherever it is stored.
impl FromStr for ClipboardDirection {
    type Err = ParseClipboardDirectionError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "both" => Ok(ClipboardDirection::Both),
            "to-remote" => Ok(ClipboardDirection::ToRemote),
            "to-local" => Ok(ClipboardDirection::ToLocal),
            "paused" => Ok(ClipboardDirection::Paused),
            _ => Err(ParseClipboardDirectionError(())),
        }
    }
}

/// A [`ClipboardDirection`] spelled another way. It prints the spellings
/// that are accepted, so a frontend's refusal quotes it rather than keeping
/// a list of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseClipboardDirectionError(());

impl fmt::Display for ParseClipboardDirectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("one of both, to-remote, to-local or paused")
    }
}

impl std::error::Error for ParseClipboardDirectionError {}

/// Which control characters a remote text loses before any frontend sees
/// it: the user's choice, per connection.
///
/// CF_UNICODETEXT carries any character and MS-RDPECLIP has no opinion, but a
/// remote copy can carry an escape sequence into a local terminal: `ESC
/// [201~` ends bracketed paste (xterm's control sequences, "Bracketed Paste
/// Mode"), and what follows it runs as typed. Only the remote's text is
/// cleaned; text offered to the remote goes as it is.
///
/// | Characters | `Strip` | `StripBidi` | `Keep` |
/// |---|---|---|---|
/// | C0 controls but TAB and LF, U+0000 to U+0008 and U+000B to U+001F | removed | removed | kept |
/// | TAB and LF | kept | kept | kept |
/// | DEL, U+007F, and the C1 controls, U+0080 to U+009F | removed | removed | kept |
/// | UAX #9's embeddings, overrides and PDF, U+202A to U+202E | kept | removed | kept |
/// | UAX #9's isolates and PDI, U+2066 to U+2069 | kept | removed | kept |
/// | everything else, the implicit marks U+061C, U+200E and U+200F included | kept | kept | kept |
///
/// The first three rows are Unicode's general category Cc. Under every mode
/// the text ends at its first NUL and its line ends are LF, since those are
/// CF_UNICODETEXT's rules and not a filter.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipboardControls {
    /// Remove the C0 controls but TAB and LF, DEL and the C1 controls, so no
    /// escape sequence and no control key but TAB and LF reaches a local
    /// terminal. Bidirectional formatting characters stay. The default.
    #[default]
    Strip,
    /// [`Strip`](Self::Strip), and the bidirectional embeddings, overrides
    /// and isolates too, so a text displays in the order the bidirectional
    /// algorithm gives its characters. Right-to-left text that relied on them
    /// may display in another order than it did remotely.
    StripBidi,
    /// The text exactly as it was decoded. A server trusted with this can put
    /// `ESC [201~` and a command on the local clipboard, which a paste into a
    /// local terminal then runs.
    Keep,
}

/// The one spelling the wasm's `connect()` key and the page's stored value
/// both use.
impl fmt::Display for ClipboardControls {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ClipboardControls::Strip => "strip",
            ClipboardControls::StripBidi => "strip-bidi",
            ClipboardControls::Keep => "keep",
        })
    }
}

/// Exactly the spellings `Display` writes: no trimming and no case folding,
/// so only the exact `keep` hands control characters on.
impl FromStr for ClipboardControls {
    type Err = ParseClipboardControlsError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "strip" => Ok(ClipboardControls::Strip),
            "strip-bidi" => Ok(ClipboardControls::StripBidi),
            "keep" => Ok(ClipboardControls::Keep),
            _ => Err(ParseClipboardControlsError(())),
        }
    }
}

/// A [`ClipboardControls`] spelled another way. It prints the spellings that
/// are accepted, so a frontend's refusal quotes it rather than keeping a
/// list of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseClipboardControlsError(());

impl fmt::Display for ParseClipboardControlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("one of strip, strip-bidi or keep")
    }
}

impl std::error::Error for ParseClipboardControlsError {}

/// What became of a text or an image a frontend offered to the remote.
///
/// A refusal is one of these and never an error, so a frontend's `?` on an
/// offer cannot end a session.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardOffer {
    /// The Format List went out, and the text or image is kept to answer
    /// the server's request for it, which gnome-remote-desktop makes at
    /// once.
    Sent,
    /// The text or image is the one last delivered from the remote, which
    /// the remote clipboard still holds or which is the frontend's own write
    /// coming back (`ECHO_WINDOW`); nothing was sent.
    AlreadyThere,
    /// The text or image is the offer core still holds, which the remote
    /// clipboard has from this client: nothing was sent and nothing changed,
    /// the server's requests answered from that offer as before, its answer
    /// under way included.
    ///
    /// Listed again, it would be uploaded again: gnome-remote-desktop drops
    /// the copy it holds and aborts its requests at every Format List of a
    /// client's (`grd-clipboard-rdp.c`, read in 51.0), and asks for the text
    /// anew, while the paste that offered it waits
    /// (docs/design/2026-12-11-an-offer-sent-once.md). Whatever takes the
    /// offer away, a server's newer list, a direction that no longer sends,
    /// a list the server failed, a restarted server clipboard, a clear or
    /// an offer of anything else, makes the next offer of the same text or
    /// image [`Sent`](Self::Sent) again. Files are offered as they come.
    StillOffered,
    /// The text is empty up to its first NUL, or the image's PNG is empty;
    /// nothing was sent. Emptying the remote clipboard is a call of its
    /// own, [`RdpSession::clear_clipboard`](crate::RdpSession::clear_clipboard),
    /// so that no empty paste does it by accident.
    Empty,
    /// The channel is not ready yet (no Monitor Ready); nothing was sent and
    /// nothing is kept.
    NotReady,
    /// The text is past [`MAX_CLIPBOARD_TEXT_BYTES`], or the image past
    /// [`MAX_CLIPBOARD_IMAGE_BYTES`]; nothing was sent.
    TooLarge {
        /// Its size as it would have gone on the wire: for an image, the
        /// larger of its PNG and its CF_DIB.
        bytes: usize,
    },
    /// The connection's [`ClipboardDirection`] does not let data go to the
    /// remote, or, for an image, the login did not ask for images.
    NotShared,
    /// The session has no clipboard channel: it was not asked for at login,
    /// or the server assigned none.
    NoChannel,
}

/// What the remote's clipboard brought, as the session reports it.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardEvent {
    /// A remote copy's text, after the clean-up the connection's
    /// [`ClipboardControls`] names; never empty.
    RemoteText(ClipboardText),
    /// A remote copy's image, in a session whose login asked for images.
    RemoteImage(ClipboardImage),
    /// A remote copy that was fetched and did not arrive.
    NotCopied(NotCopied),
    /// A remote copy's files, in a session whose login asked for files:
    /// the list, whose contents the frontend fetches with
    /// [`RdpSession::fetch_file_range`](crate::RdpSession::fetch_file_range)
    /// (docs/design/2026-10-22-files-through-the-clipboard.md, 2).
    RemoteFiles(ClipboardFileList),
    /// A range of a remote file, answering the fetch `stream_id` names:
    /// `bytes` from `offset` of the list's entry `index`, fewer than asked
    /// for at the file's end.
    FileData {
        /// The fetch it answers.
        stream_id: u32,
        /// The list's entry.
        index: usize,
        /// Where in the file the bytes start.
        offset: u64,
        /// The bytes, at most what was asked for.
        bytes: ClipboardBytes,
    },
    /// A remote file's size, answering the fetch `stream_id` names.
    FileSize {
        /// The fetch it answers.
        stream_id: u32,
        /// The list's entry.
        index: usize,
        /// Its size in bytes.
        size: u64,
    },
    /// A fetch that got no answer it could deliver.
    FileFailed {
        /// The fetch that failed.
        stream_id: u32,
        /// Why.
        reason: FileFailed,
    },
    /// The remote clipboard changed: a server Format List (MS-RDPECLIP
    /// 2.2.3.1) that this client answered OK (3.1.5.2.2), whether or not it
    /// is fetched, so a copy made on the remote desktop with the mouse
    /// alone is seen too (docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md,
    /// 3). It names the kinds of format listed, by id and registered name,
    /// whatever this login fetches, and never a byte of the data; a list
    /// of no formats is all `false`. It comes before whatever the list's
    /// fetch brings.
    RemoteList {
        /// The list has CF_UNICODETEXT (13).
        text: bool,
        /// The list has a format this client reads as an image: PNG,
        /// under `image/png` or `PNG`, CF_DIBV5 (17) or CF_DIB (8).
        image: bool,
        /// The list has `FileGroupDescriptorW`, a copy of files.
        files: bool,
        /// The list has any other format, CF_TEXT (1) among them, which
        /// grd lists beside CF_UNICODETEXT for a text.
        other: bool,
        /// The list follows the session's own key or button event by at
        /// most [`COPY_INTENT_WINDOW`] (by any time, with no clock), after
        /// the server answered the empty first list: the copy intent a
        /// fetch needs, judged whatever the direction, so a frontend can
        /// tell a copy the person made on the remote desktop from a list
        /// the server sent on its own, such as grd's at connect, even when
        /// nothing of it may come here. It says nothing of whether the
        /// list is fetched.
        intent: bool,
    },
    /// The server answered the Format List of this client's latest offer,
    /// text, image or files, with a Format List Response (MS-RDPECLIP
    /// 2.2.3.2): `ok` for CB_RESPONSE_OK, after which the remote clipboard
    /// holds the offer (grd sets its selection before it answers, so a
    /// paste on the remote desktop then reads it), and `false` for
    /// CB_RESPONSE_FAIL, or for an OK to an offer forgotten since by a
    /// direction that no longer sends to the remote, after either of which
    /// this client answers the server's requests for the offer with FAIL
    /// (3.1.5.2.4)
    /// (docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 1 and
    /// 3). Not for the empty list sent at Monitor Ready, whose answer is
    /// the copy-intent rule's, nor for an older offer's list while a newer
    /// one awaits its answer: the server answers lists in order, and an
    /// older answer says nothing of the newer offer.
    OfferAnswered {
        /// CB_RESPONSE_OK for an offer this client still holds.
        ok: bool,
    },
    /// The server's clipboard has started: its first Monitor Ready
    /// (MS-RDPECLIP 2.2.2.2) of this login, before which every offer is
    /// [`ClipboardOffer::NotReady`]. A server may name the channel at the
    /// login and start its clipboard much later: xrdp's is its desktop
    /// session's, so at its own sign-in window there is none (SC-10 of
    /// docs/audit/2026-11-16-server-compatibility.md), and a frontend that
    /// shows the clipboard as shared from the channel alone shows what does
    /// not work yet. Once a login, before anything else that message
    /// makes; a later Monitor Ready, a restart, is not said this way.
    Started,
    /// A message of the clipboard's waits to leave in slices, in a session
    /// whose login asked for that
    /// ([`LoginOptions::clipboard_in_slices`](crate::LoginOptions::clipboard_in_slices)):
    /// from here the frontend owes
    /// [`RdpSession::send_clipboard_slice`](crate::RdpSession::send_clipboard_slice)
    /// calls until
    /// [`RdpSession::clipboard_slices_waiting`](crate::RdpSession::clipboard_slices_waiting)
    /// is 0. Said when a message starts to wait with none waiting before
    /// it, so once however many wait; it is what brings a frontend out of
    /// [`RdpSession::recv_event`](crate::RdpSession::recv_event), where it
    /// would otherwise wait for the server with the slices unsent. Nothing
    /// for the person to hear of.
    SlicesWaiting,
    /// The server sent Monitor Ready again (MS-RDPECLIP 2.2.2.2), as a
    /// restarted rdpclip.exe does, and this client began the channel again
    /// (3.2.5.1.2), forgetting the offer of this computer's it held and the
    /// server's requests for it that waited on the frontend
    /// ([`FileRangeRequested`](Self::FileRangeRequested)), which go
    /// unanswered: the restarted server asks nothing of them. So a send of
    /// files ends here unfinished, and no answer to the offer's Format List
    /// is reported after it. Only when it forgot one or the other, never at
    /// the first Monitor Ready; a fetch in flight ends before it, as
    /// [`NotCopied::Failed`] or [`FileFailed`](Self::FileFailed) (Q2-10 of
    /// docs/audit/2026-11-06-release-review/).
    OfferDropped,
    /// The server asks for `len` bytes from `offset` of entry `index` of the
    /// files the frontend offered, under `stream_id`: the frontend answers
    /// with [`RdpSession::file_range`](crate::RdpSession::file_range) or
    /// [`file_range_failed`](crate::RdpSession::file_range_failed)
    /// (decision 6). Up to 8 requests may wait on the frontend at once, each
    /// answered or failed by its own `stream_id`; one past that, or a second
    /// request on a `stream_id` already waiting, is FAILed (decided
    /// 2026-10-23).
    FileRangeRequested {
        /// The request, to name in the answer.
        stream_id: u32,
        /// The offer's entry.
        index: usize,
        /// Where in the file the bytes start.
        offset: u64,
        /// How many bytes at most.
        len: u32,
    },
}

/// Why a fetch of a remote file's range or size got no answer to deliver.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileFailed {
    /// The server failed the request, or its answer was lost, malformed,
    /// stopped coming for `CLIPBOARD_REQUEST_TIMEOUT`, or became stale
    /// because the remote clipboard moved on.
    Failed,
    /// The answer announced or carried more than a range may hold
    /// ([`MAX_FILE_RANGE_BYTES`] of data, behind the header, stream id and
    /// product note <1>'s four bytes) and was dropped unread or refused.
    TooLarge {
        /// The data's size as the chain announced it, or as it arrived.
        bytes: usize,
    },
}

/// What a fetch of a remote file's range or size came to. A refusal is one
/// of these and never an error.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileFetch {
    /// The File Contents Request went out under `stream_id`; its answer
    /// comes as [`ClipboardEvent::FileData`], [`ClipboardEvent::FileSize`]
    /// or [`ClipboardEvent::FileFailed`] naming it.
    Sent {
        /// The id its answer names.
        stream_id: u32,
    },
    /// One fetch is in flight already; ask again once it has answered.
    Busy,
    /// No file list is held: none was delivered, the remote clipboard has
    /// moved on since, or the direction lets nothing come here.
    NoList,
    /// `index` is past the list, or names a directory.
    NoSuchFile,
    /// The range does not lie within the file's known size (3.1.5.4.5), or
    /// `len` is 0.
    OutOfRange,
    /// `len` is past [`MAX_FILE_RANGE_BYTES`].
    TooLong,
    /// The session has no clipboard channel, or its login did not ask for
    /// files.
    NoChannel,
}

/// Why a remote copy that was fetched is not delivered.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotCopied {
    /// The copy has no format this client reads (no text, and, in a session
    /// with images, no image either), or its text has nothing left once the
    /// connection's [`ClipboardControls`] removed its control characters.
    NoText,
    /// The copy is past [`MAX_CLIPBOARD_TEXT_BYTES`], or, for an image, past
    /// [`MAX_CLIPBOARD_IMAGE_BYTES`].
    TooLarge {
        /// The size of its data in bytes, as its format carries it: a
        /// response's dataLen, or, for one too large to be read at all, the
        /// length its chain announced less the 8-byte CLIPRDR_HEADER; for an
        /// image whose bytes fit, the `width × height × 4` it decodes to.
        bytes: usize,
    },
    /// The copy is a file list of more entries than [`MAX_CLIPBOARD_FILES`]:
    /// said by the count, since its bytes are under every byte cap (until
    /// 2026-10-23 it was [`TooLarge`](Self::TooLarge) by the list's size,
    /// which the page set against the text cap; audit 2026-10-22).
    TooManyFiles {
        /// The `cItems` the list announced.
        count: usize,
    },
    /// The copy is an image this client cannot read: a DIB of another depth
    /// or compression (MS-WMF 2.1.1.3, 2.1.1.7), or bytes listed as PNG that
    /// do not start as one.
    Unsupported,
    /// The server failed the request, or its answer was lost: cut short,
    /// malformed, or stopped coming, nothing of it arriving on the channel
    /// for `CLIPBOARD_REQUEST_TIMEOUT`.
    Failed,
}

/// The size of `text` as CF_UNICODETEXT carries it, which is what
/// [`MAX_CLIPBOARD_TEXT_BYTES`] is held to: the text up to its first U+0000,
/// with every LF not already after a CR made CR-LF, as UTF-16LE, and the
/// closing NUL.
///
/// Exported so a frontend can hold an offer to the cap with core's rule
/// before it queues it. For a text with no U+0000 it is at least `2 × (length
/// in UTF-16 units + 1)`, a bound a frontend can check without calling this.
pub fn unicode_text_len(text: &str) -> usize {
    // The closing NUL is the one unit the count leaves out.
    text::wire_unit_count(text)
        .saturating_add(1)
        .saturating_mul(2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::str::FromStr;
    use std::time::Duration;

    #[test]
    fn a_text_prints_its_length_and_never_itself() {
        let text = ClipboardText::from("hunter2 åäö".to_string());
        assert_eq!(format!("{text:?}"), "ClipboardText(14 bytes)");
        assert_eq!(format!("{text:#?}"), "ClipboardText(14 bytes)");
    }

    #[test]
    fn a_text_is_reached_only_through_its_accessors() {
        let text = ClipboardText::from("a\nb".to_string());
        assert_eq!(text.as_str(), "a\nb");
        assert_eq!(text.len(), 3);
        assert!(!text.is_empty());
        assert!(ClipboardText::from(String::new()).is_empty());
        assert_eq!(text.clone(), text);
        assert_eq!(text.into_string(), "a\nb");
    }

    #[test]
    fn an_event_carrying_text_prints_no_text() {
        let event = ClipboardEvent::RemoteText(ClipboardText::from("hunter2".to_string()));
        let printed = format!("{event:?}");
        assert!(!printed.contains("hunter2"), "{printed}");
        assert_eq!(printed, "RemoteText(ClipboardText(7 bytes))");
        let not = ClipboardEvent::NotCopied(NotCopied::TooLarge { bytes: 9 });
        assert_eq!(format!("{not:?}"), "NotCopied(TooLarge { bytes: 9 })");
    }

    /// No byte of an image prints, whichever way it is reached by `{:?}`.
    #[test]
    fn an_image_prints_its_kind_and_size_and_never_itself() {
        let marker = b"hunter2".repeat(4);
        let png = ClipboardImage::Png {
            width: 48,
            height: 48,
            png: ClipboardBytes::from(marker.clone()),
        };
        let rgba = ClipboardImage::Rgba {
            width: 7,
            height: 1,
            pixels: ClipboardBytes::from(marker.clone()),
        };
        assert_eq!(format!("{png:?}"), "Png(48x48, 28 bytes)");
        assert_eq!(format!("{rgba:#?}"), "Rgba(7x1, 28 bytes)");
        let event = ClipboardEvent::RemoteImage(png.clone());
        assert_eq!(format!("{event:?}"), "RemoteImage(Png(48x48, 28 bytes))");
        let offer = ClipboardImageOffer::new(marker.clone(), 7, 1, marker.clone()).unwrap();
        assert_eq!(
            format!("{offer:?}"),
            "ClipboardImageOffer(7x1, png 28 bytes, rgba 28 bytes)"
        );
        for printed in [
            format!("{png:?}"),
            format!("{rgba:?}"),
            format!("{event:?}"),
            format!("{offer:?}"),
            format!("{offer:#?}"),
        ] {
            assert!(!printed.contains("hunter2"), "{printed}");
            assert!(!printed.contains("68, 75"), "{printed}");
        }
        assert_eq!((png.width(), png.height(), png.bytes().len()), (48, 48, 28));
        assert_eq!(rgba.bytes().as_slice(), &marker[..]);
    }

    /// An offer is built only well formed, and its size is the larger of
    /// what it would put on the wire.
    #[test]
    fn an_image_offer_is_built_only_with_its_pixels_whole() {
        assert!(ClipboardImageOffer::new(vec![1], 2, 2, vec![0; 16]).is_some());
        assert!(ClipboardImageOffer::new(vec![1], 2, 2, vec![0; 15]).is_none());
        assert!(ClipboardImageOffer::new(vec![1], 2, 2, vec![0; 17]).is_none());
        assert!(ClipboardImageOffer::new(vec![1], 0, 2, vec![]).is_none());
        assert!(ClipboardImageOffer::new(vec![1], 2, 0, vec![]).is_none());
        assert!(ClipboardImageOffer::new(vec![1], u32::MAX, u32::MAX, vec![]).is_none());
        let offer = ClipboardImageOffer::new(vec![0; 200], 2, 2, vec![0; 16]).unwrap();
        assert_eq!((offer.width(), offer.height(), offer.bytes()), (2, 2, 200));
        // The CF_DIBV5 it would build: a 124-byte header and the pixels.
        let offer = ClipboardImageOffer::new(vec![0; 10], 2, 2, vec![0; 16]).unwrap();
        assert_eq!(offer.bytes(), 140);
    }

    #[test]
    fn an_offers_outcome_names_a_size_and_nothing_else() {
        let offer = ClipboardOffer::TooLarge { bytes: 1_048_578 };
        assert_eq!(format!("{offer:?}"), "TooLarge { bytes: 1048578 }");
        assert_ne!(ClipboardOffer::Sent, ClipboardOffer::AlreadyThere);
    }

    #[test]
    fn a_direction_is_spelled_one_way_everywhere() {
        for (direction, spelling) in [
            (ClipboardDirection::Both, "both"),
            (ClipboardDirection::ToRemote, "to-remote"),
            (ClipboardDirection::ToLocal, "to-local"),
            (ClipboardDirection::Paused, "paused"),
        ] {
            assert_eq!(direction.to_string(), spelling);
            assert_eq!(ClipboardDirection::from_str(spelling), Ok(direction));
        }
    }

    #[test]
    fn a_direction_spelled_any_other_way_is_refused_with_the_list() {
        for bad in [
            "Both",
            "both ",
            "BOTH",
            "to_remote",
            "toremote",
            "",
            "off",
            "none",
            "Paused",
            "pause",
        ] {
            let err = ClipboardDirection::from_str(bad).unwrap_err();
            assert_eq!(
                err.to_string(),
                "one of both, to-remote, to-local or paused"
            );
        }
    }

    #[test]
    fn a_direction_says_which_way_text_may_go() {
        assert!(ClipboardDirection::Both.allows_to_remote());
        assert!(ClipboardDirection::Both.allows_to_local());
        assert!(ClipboardDirection::ToRemote.allows_to_remote());
        assert!(!ClipboardDirection::ToRemote.allows_to_local());
        assert!(!ClipboardDirection::ToLocal.allows_to_remote());
        assert!(ClipboardDirection::ToLocal.allows_to_local());
        // Paused: the channel open, nothing crossing it either way
        // (docs/design/2026-10-22-clipboard-paused.md, 1).
        assert!(!ClipboardDirection::Paused.allows_to_remote());
        assert!(!ClipboardDirection::Paused.allows_to_local());
    }

    /// The words the connect lines name a direction with
    /// (docs/design/2026-09-28-clipboard.md, "Logging"), beside the spelling
    /// a setting is stored and typed in.
    #[test]
    fn a_direction_in_words_is_what_the_connect_lines_say() {
        assert_eq!(ClipboardDirection::Both.words(), "both ways");
        assert_eq!(ClipboardDirection::ToRemote.words(), "to the remote only");
        assert_eq!(ClipboardDirection::ToLocal.words(), "to this computer only");
        assert_eq!(ClipboardDirection::Paused.words(), "paused");
    }

    /// The whole of what a connect line logs of the clipboard
    /// (docs/design/2026-09-28-clipboard.md, "Logging"): the direction, and
    /// the mode wherever remote text comes here, which to the remote only it
    /// never does.
    #[test]
    fn the_connect_line_names_the_mode_only_where_remote_text_comes_here() {
        use ClipboardControls::{Keep, Strip, StripBidi};
        use ClipboardDirection::{Both, Paused, ToLocal, ToRemote};
        for (direction, controls, line) in [
            (
                Both,
                Strip,
                "clipboard: both ways, control characters: strip",
            ),
            (
                Both,
                StripBidi,
                "clipboard: both ways, control characters: strip-bidi",
            ),
            (
                ToLocal,
                Keep,
                "clipboard: to this computer only, control characters: keep",
            ),
            (ToRemote, Strip, "clipboard: to the remote only"),
            (ToRemote, StripBidi, "clipboard: to the remote only"),
            (ToRemote, Keep, "clipboard: to the remote only"),
            (Paused, Strip, "clipboard: paused"),
            (Paused, Keep, "clipboard: paused"),
        ] {
            assert_eq!(direction.connect_line(controls), line);
        }
    }

    #[test]
    fn the_control_character_modes_are_spelled_one_way_everywhere() {
        for (controls, spelling) in [
            (ClipboardControls::Strip, "strip"),
            (ClipboardControls::StripBidi, "strip-bidi"),
            (ClipboardControls::Keep, "keep"),
        ] {
            assert_eq!(controls.to_string(), spelling);
            assert_eq!(ClipboardControls::from_str(spelling), Ok(controls));
        }
    }

    #[test]
    fn a_mode_spelled_any_other_way_is_refused_with_the_list() {
        for bad in [
            "Strip",
            "strip ",
            " strip",
            "STRIP",
            "strip_bidi",
            "stripbidi",
            "Keep",
            "",
            "none",
        ] {
            let err = ClipboardControls::from_str(bad).unwrap_err();
            assert_eq!(err.to_string(), "one of strip, strip-bidi or keep");
        }
    }

    #[test]
    fn the_default_mode_is_the_strictest_one_that_keeps_text_readable() {
        assert_eq!(ClipboardControls::default(), ClipboardControls::Strip);
    }

    #[test]
    fn the_limits_are_the_designs_numbers() {
        assert_eq!(DEFAULT_CLIPBOARD_TEXT_BYTES, 2_097_152);
        assert_eq!(MAX_CLIPBOARD_TEXT_BYTES, 33_554_432);
        // The 8-byte CLIPRDR_HEADER and MS-RDPECLIP note <1>'s four bytes.
        assert_eq!(MAX_CLIPRDR_MESSAGE_LEN, 1_048_576 + 12);
        assert_eq!(cliprdr_text_message_len(2_097_152), 2_097_164);
        assert_eq!(cliprdr_text_message_len(usize::MAX), usize::MAX);
        // A file list at its most is within what a message with no copy
        // may hold: 4 bytes and 592 an entry (MS-RDPECLIP 2.2.5.2.3).
        const { assert!(8 + 4 + 592 * MAX_CLIPBOARD_FILES <= MAX_CLIPRDR_MESSAGE_LEN) };
        assert_eq!(CLIPBOARD_REQUEST_TIMEOUT, Duration::from_secs(5));
        assert_eq!(COPY_INTENT_WINDOW, Duration::from_secs(2));
        assert_eq!(ECHO_WINDOW, Duration::from_secs(1));
        assert_eq!(MAX_CLIPBOARD_IMAGE_BYTES, 33_554_432);
        assert_eq!(
            MAX_CLIPRDR_IMAGE_MESSAGE_LEN,
            MAX_CLIPBOARD_IMAGE_BYTES + 12
        );
        // A 1 MiB file range, its 8-byte header, 4-byte streamId and note
        // <1>'s four bytes (R1-63): larger than the text cap, so a file fetch
        // in flight lifts the reassembly cap to it.
        assert_eq!(
            MAX_CLIPRDR_FILE_MESSAGE_LEN,
            MAX_FILE_RANGE_BYTES as usize + 16
        );
        const { assert!(MAX_CLIPRDR_FILE_MESSAGE_LEN > MAX_CLIPRDR_MESSAGE_LEN) };
        // A 3840 x 2160 DIB of 32 bpp fits, with its 40-byte header.
        const { assert!(40 + 3840 * 2160 * 4 <= MAX_CLIPBOARD_IMAGE_BYTES) };
    }

    #[test]
    fn a_texts_size_is_what_it_takes_on_the_wire() {
        // UTF-16 units, each two bytes, and the closing NUL.
        assert_eq!(unicode_text_len(""), 2);
        assert_eq!(unicode_text_len("hello world"), 24); // MS-RDPECLIP 4.4.2's dataLen
        assert_eq!(unicode_text_len("a\nb"), 10); // a CR LF b NUL
        assert_eq!(unicode_text_len("a\r\nb"), 10);
        assert_eq!(unicode_text_len("\n"), 6);
        assert_eq!(unicode_text_len("\r"), 4);
        assert_eq!(unicode_text_len("\n\n"), 10);
        assert_eq!(unicode_text_len("\r\r\n"), 8);
        assert_eq!(unicode_text_len("😀"), 6); // one surrogate pair
        assert_eq!(unicode_text_len("åäö"), 8);
        assert_eq!(unicode_text_len("a\0bcdef"), 4); // cut at the first NUL
        assert_eq!(unicode_text_len("\0"), 2);
    }

    proptest! {
        /// The page's bound before it hands a text to the wasm: for a text
        /// with no U+0000, `2 × (UTF-16 units + 1)` is never more than the
        /// size the cap is held to, so the bound refuses nothing core would
        /// take.
        #[test]
        fn the_pages_bound_is_a_lower_bound_on_the_size(text in "[^\u{0}]{0,64}") {
            let units = text.encode_utf16().count();
            prop_assert!(unicode_text_len(&text) >= 2 * (units + 1));
        }
    }
}
