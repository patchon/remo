//! The events a session hands its frontend, and the pointer shape one of
//! them carries.
//!
//! `RdpEvent` is what `recv_event` returns; `PointerEvent` is the pointer
//! update a fast-path PDU carries, with the conversion to RGBA a frontend
//! needs to draw a cursor. Both are public API, re-exported from `client`
//! and from the crate root.

use crate::bitmap::{Bitmap, Painted};
use crate::core::lines::{log_per_message, PerMessage};
use crate::protocol::cliprdr::ClipboardEvent;
use crate::protocol::drive::DriveEvent;
use crate::protocol::rail::ProgramEvent;
use crate::protocol::rdpeai::MicEvent;
use crate::protocol::rdpecam::CameraEvent;
use crate::protocol::rdpepc::PrinterEvent;
use crate::protocol::rdpeusb::UsbEvent;
use crate::protocol::rdpsnd::AudioFormat;
use crate::protocol::redirection::ServerRedirection;

#[cfg(doc)]
use crate::client::{RdpSession, RedirectBudget};

/// A change to the mouse pointer, decoded from the Pointer Update PDUs of
/// MS-RDPBCGR 2.2.9.1.1.4.
///
/// The server does not repaint the cursor every frame; it sends a shape once,
/// tells the client to keep it in a cache slot, and afterwards refers to the
/// slot. A frontend that ignores [`Cached`](Self::Cached) therefore loses the
/// cursor the second time the server switches back to a shape it has already
/// sent, so a frontend must keep the cache itself.
pub enum PointerEvent {
    /// Stop drawing a pointer at all: the server is showing no cursor over
    /// this surface.
    Hide,
    /// Draw the shape already stored in this cache slot. The index refers to a
    /// slot a previous [`Update`](Self::Update) filled; if the frontend has
    /// nothing there the sensible response is to leave the current pointer
    /// alone, not to clear it.
    Cached(u16),
    /// A new pointer shape, which the frontend both draws and stores in cache
    /// slot `idx`.
    Update {
        /// Cache slot this shape is to be stored in, for later
        /// [`Cached`](Self::Cached) updates to refer back to. Nothing on the
        /// wire bounds it, though the client advertises
        /// [`POINTER_CACHE_SIZE`](crate::display::pointer::POINTER_CACHE_SIZE)
        /// slots; [`PointerCache`](crate::display::pointer::PointerCache)
        /// keeps nothing past them, and a frontend keying anything else by it
        /// must range-check it first.
        idx: u16,
        /// Bits per pixel of `xor_data`. Only 1, 24 and 32 are convertible;
        /// [`to_rgba`](PointerEvent::to_rgba) returns `None` for anything
        /// else, and a session drops such an update when it reads it.
        xor_bpp: u16,
        /// X of the hotspot — the pixel inside the shape that sits under the
        /// actual pointer position — measured from the shape's left edge.
        /// A frontend draws the shape at `cursor_x - hot_x`.
        hot_x: u16,
        /// Y of the hotspot, measured from the shape's *top* edge. The masks
        /// below are stored bottom-up, but this is not.
        hot_y: u16,
        /// Shape width in pixels. Unbounded on the wire; [`to_rgba`]
        /// converts none wider or higher than 384, MS-RDPBCGR's largest.
        ///
        /// [`to_rgba`]: PointerEvent::to_rgba
        width: u16,
        /// Shape height in pixels, unbounded like
        /// `width`.
        height: u16,
        /// The 1-bpp transparency mask, bottom row first, each row padded to a
        /// 16-bit boundary. A set bit means the desktop shows through. Its
        /// length is the server's claim and may be shorter than the geometry
        /// needs.
        and_mask: Vec<u8>,
        /// The colour mask at `xor_bpp`, bottom row
        /// first and row-padded like `and_mask`. Its
        /// length is likewise unverified against the geometry.
        xor_data: Vec<u8>,
    },
}

/// The widest and highest pointer [`PointerEvent::to_rgba`] converts:
/// MS-RDPBCGR's largest, 384 x 384 (LARGE_POINTER_FLAG_384x384, 2.2.7.2.7).
///
/// `width` and `height` come off the wire as `u16` and nothing in the Pointer
/// Update PDU bounds them, so a 16-byte update with no mask data at all asks
/// for 65535 * 65535 * 4 bytes, which allocated and then zeroed kills the
/// process on a machine that overcommits. This client advertises
/// LARGE_POINTER_FLAG_384x384, and gnome-remote-desktop sends every cursor
/// over 96 px as a Large Pointer update (2.2.9.1.2.1.11), whose width and
/// height may be 384 at most, whatever a client advertises; 2.2.9.1.1.4.4
/// holds the New Pointer update to 96. So the bound is the spec's largest,
/// and no conforming server's cursor is lost to it. Until 2026-10-23 the
/// bound was 16 MiB of RGBA, 2048 x 2048, and the wasm keeps up to four
/// copies of a cursor a cache slot and view: 20 slots of that came to 1.4
/// GiB from a few hundred wire bytes (audit 2026-10-22, BUG-009). A pointer
/// past it is dropped, with a warning, when its PDU is read, and the
/// previous one stays on screen.
const MAX_POINTER_SIDE: u16 = 384;

/// Why a pointer update cannot be drawn: what [`PointerEvent::to_rgba`]
/// refuses. Returned rather than logged, so that the fast path writes it
/// under the line bound of the PDU the pointer came in and drops the
/// pointer there (CLAUDE.md, Logging conventions; BUG-006): `to_rgba`,
/// which a frontend calls once an event, would write one line a pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PointerFault {
    /// A width or height of 0: no pixels, and nothing to say.
    Empty,
    /// An `xor_bpp` outside 1, 24 and 32, which no frontend decoded.
    Depth(u16),
    /// A side past [`MAX_POINTER_SIDE`].
    TooLarge { width: u16, height: u16 },
}

impl PointerFault {
    /// Write this refusal's line, as one of the PDU's that `lines` holds
    /// to its bound. The texts and level are the ones `to_rgba` wrote.
    pub(crate) fn say(self, lines: &mut PerMessage) {
        match self {
            PointerFault::Empty => {}
            PointerFault::Depth(xor_bpp) => log_per_message!(
                lines,
                Warn,
                "pointer of a depth not drawn",
                "[pointer] unsupported xor_bpp={xor_bpp}"
            ),
            PointerFault::TooLarge { width, height } => log_per_message!(
                lines,
                Warn,
                "pointer too large",
                "[pointer] dropping a {width}x{height} pointer update, past the \
                 {MAX_POINTER_SIDE}x{MAX_POINTER_SIDE} pointer MS-RDPBCGR allows"
            ),
        }
    }
}

impl PointerEvent {
    /// Why this pointer cannot be drawn, or `None` when it can: the one
    /// rule, which a session applies when it reads the PDU (dropping what
    /// fails it) and [`to_rgba`](Self::to_rgba) when it converts. `Hide`
    /// and `Cached` carry no pixels of their own and are never refused.
    pub(crate) fn fault(&self) -> Option<PointerFault> {
        let PointerEvent::Update {
            xor_bpp,
            width,
            height,
            ..
        } = self
        else {
            return None;
        };
        if *width == 0 || *height == 0 {
            Some(PointerFault::Empty)
        } else if !matches!(xor_bpp, 1 | 24 | 32) {
            Some(PointerFault::Depth(*xor_bpp))
        } else if *width > MAX_POINTER_SIDE || *height > MAX_POINTER_SIDE {
            Some(PointerFault::TooLarge {
                width: *width,
                height: *height,
            })
        } else {
            None
        }
    }

    /// The pointer's pixels as top-down RGBA, one byte per channel, `width *
    /// height * 4` bytes long.
    ///
    /// MS-RDPBCGR 2.2.9.1.1.4.4 stores a pointer as two bottom-up masks: an
    /// AND mask of one bit per pixel, its rows padded to a 16-bit boundary,
    /// and an XOR mask at `xor_bpp`, its rows padded the same way. The rules
    /// this applies:
    ///
    /// - 1 bpp is the AND/XOR truth table: `0,0` opaque black, `0,1` opaque
    ///   white, `1,0` transparent, `1,1` the screen inverted (below).
    /// - 24 bpp is BGR, rows padded to an even byte count; the AND bit
    ///   decides transparency, but for a white pixel under the AND bit 1,
    ///   the screen inverted.
    /// - 32 bpp is BGRA. The specification gives the XOR mask's depth and
    ///   says nothing of an alpha channel (2.2.9.1.1.4.5), so the rule is
    ///   what the servers send (SC-14 of
    ///   docs/audit/2026-11-16-server-compatibility.md):
    ///   - With an alpha that is not zero anywhere in it, the picture has an
    ///     alpha channel and each pixel's alpha is its own; the AND mask is
    ///     not read. Windows and gnome-remote-desktop send alpha 0 with the
    ///     AND bit 1, or no AND mask, and read the same either way.
    ///     xorgxrdp sends an X cursor that has alpha under an AND mask of
    ///     zeros, and read against that mask every transparent pixel was
    ///     opaque black: a black square round the pointer.
    ///   - With no alpha anywhere, the AND bit decides, as at 24 bpp, a white
    ///     pixel under the AND bit 1 included: zeros read as alpha would
    ///     make such a pointer invisible.
    ///   - With no alpha, no colour and an AND mask that leaves nothing
    ///     out, the masks alone say an opaque black rectangle the pointer's
    ///     whole size. That is a hidden X cursor as xorgxrdp sends it, and
    ///     it is drawn as nothing.
    /// - A pixel that inverts the screen, as Windows' own cursors read the
    ///   masks (Win32's CreateCursor: the AND bit 1 under an XOR of all
    ///   ones), is drawn black, and every transparent pixel touching one at
    ///   a side or a corner white: a browser cursor cannot invert, black
    ///   alone vanishes on a dark field, and Windows sends its text cursor
    ///   as such pixels alone, which read by the AND bit were nothing (SC-33
    ///   of docs/audit/2026-11-16-server-compatibility.md). Any other
    ///   colour under the AND bit 1 stays transparent.
    /// - A mask shorter than the geometry implies is not an error: a missing
    ///   AND byte reads as 1 (transparent) and a missing XOR byte as 0.
    ///
    /// `None` for `Hide` and `Cached`, which carry no pixels, for an empty
    /// pointer, for an `xor_bpp` outside 1, 24 and 32, and for a pointer
    /// whose RGBA buffer would pass the crate's pointer size cap. It writes
    /// no line: a session drops such a pointer when it reads the PDU, its
    /// warning one of that PDU's lines, held to their bound (CLAUDE.md,
    /// Logging conventions), so an `Update` that `recv_event` returned
    /// always converts.
    pub fn to_rgba(&self) -> Option<Vec<u8>> {
        if self.fault().is_some() {
            return None;
        }
        let PointerEvent::Update {
            xor_bpp,
            width,
            height,
            and_mask,
            xor_data,
            ..
        } = self
        else {
            return None;
        };
        let w = usize::from(*width);
        let h = usize::from(*height);
        // AND mask rows are padded to a 16-bit boundary.
        let and_stride = ((w + 15) >> 4) << 1;

        // The bit is 1 where the desktop shows through. Past the end of the
        // mask it reads as 1, so a short mask leaves the rest transparent.
        let and_bit = |x: usize, y: usize| -> u8 {
            let src_y = h - 1 - y; // stored bottom-up
            let o = src_y * and_stride + (x >> 3);
            match and_mask.get(o) {
                Some(byte) => (byte >> (7 - (x & 7))) & 1,
                None => 1,
            }
        };

        let len = w.checked_mul(h)?.checked_mul(4)?;
        let mut rgba = vec![0u8; len];
        // The pixels that invert the screen, by index, drawn last.
        let mut inverting = Vec::new();

        match xor_bpp {
            1 => {
                let xor_stride = and_stride;
                for y in 0..h {
                    let src_y = h - 1 - y;
                    for x in 0..w {
                        let o = (y * w + x) * 4;
                        let xor_bit = match xor_data.get(xor_stride * src_y + (x >> 3)) {
                            Some(byte) => (byte >> (7 - (x & 7))) & 1,
                            None => 0,
                        };
                        // and=1 xor=0 is transparent, and the buffer is
                        // already zeroed there.
                        match (and_bit(x, y), xor_bit) {
                            (0, 1) => rgba[o..o + 4].copy_from_slice(&[255, 255, 255, 255]),
                            (0, _) => rgba[o + 3] = 255,
                            (_, 1) => inverting.push(y * w + x),
                            _ => {}
                        }
                    }
                }
            }
            24 => {
                // Rows are padded to an even byte count.
                let stride = ((w * 3 + 1) >> 1) << 1;
                for y in 0..h {
                    let src_y = h - 1 - y;
                    for x in 0..w {
                        let s = src_y * stride + x * 3;
                        let Some(bgr) = xor_data.get(s..s + 3) else {
                            continue;
                        };
                        if and_bit(x, y) == 0 {
                            let o = (y * w + x) * 4;
                            rgba[o..o + 4].copy_from_slice(&[bgr[2], bgr[1], bgr[0], 255]);
                        } else if bgr == [255, 255, 255] {
                            inverting.push(y * w + x);
                        }
                    }
                }
            }
            _ => {
                let stride = w * 4;
                // Whether the picture has an alpha channel: any pixel of it
                // with an alpha that is not zero.
                let has_alpha = xor_data
                    .get(..len)
                    .unwrap_or(xor_data)
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|bgra| bgra[3] != 0);
                for y in 0..h {
                    let src_y = h - 1 - y;
                    for x in 0..w {
                        let s = src_y * stride + x * 4;
                        let Some(bgra) = xor_data.get(s..s + 4) else {
                            continue;
                        };
                        let (b, g, r, a) = (bgra[0], bgra[1], bgra[2], bgra[3]);
                        let o = (y * w + x) * 4;
                        if has_alpha {
                            // Alpha 0 is transparent: the buffer is zeroed.
                            if a != 0 {
                                rgba[o..o + 4].copy_from_slice(&[r, g, b, a]);
                            }
                        } else if and_bit(x, y) == 0 {
                            rgba[o..o + 4].copy_from_slice(&[r, g, b, 255]);
                        } else if [r, g, b] == [255, 255, 255] {
                            inverting.push(y * w + x);
                        }
                    }
                }
                // No alpha, no colour and nothing the mask leaves out: a
                // hidden cursor as xorgxrdp sends one, not a black square.
                // An inverting pixel is still clear here, so it is never
                // taken for part of one.
                if !has_alpha && rgba.as_chunks::<4>().0.iter().all(|p| *p == [0, 0, 0, 255]) {
                    rgba.fill(0);
                }
            }
        }
        outline_inverting(&mut rgba, &inverting, w, h);
        Some(rgba)
    }
}

/// Draws each pixel `inverting` names in `rgba`, a `w` x `h` picture, black,
/// and each transparent pixel touching one at a side or a corner white: a
/// pixel that inverts the screen, which a browser cursor cannot, as it shows
/// on a light field and on a dark one alike (SC-33). A pixel the pointer
/// paints keeps its colour.
fn outline_inverting(rgba: &mut [u8], inverting: &[usize], w: usize, h: usize) {
    const BLACK: [u8; 4] = [0, 0, 0, 255];
    const WHITE: [u8; 4] = [255, 255, 255, 255];
    for &at in inverting {
        if let Some(pixel) = rgba.get_mut(at * 4..at * 4 + 4) {
            pixel.copy_from_slice(&BLACK);
        }
    }
    for &at in inverting {
        let (x, y) = (at % w, at / w);
        for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
            for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                let o = (ny * w + nx) * 4;
                if let Some(pixel) = rgba.get_mut(o..o + 4) {
                    if pixel[3] == 0 {
                        pixel.copy_from_slice(&WHITE);
                    }
                }
            }
        }
    }
}

/// One thing the server did, as [`RdpSession::recv_event`] hands it to the
/// frontend.
///
/// The read loop is a `while let Ok(event) = session.recv_event().await`: each
/// call returns the next event, and [`RdpError::Closed`] ends the loop, which
/// is how a logoff arrives. One variant ends the session rather than
/// describe it, [`Redirect`](Self::Redirect); [`Deactivated`](Self::Deactivated)
/// is reserved and never returned; the rest are display, audio and pointer
/// output the frontend paints or plays, the clipboard's news, and whether
/// sound is set up ([`AudioAgreed`](Self::AudioAgreed)).
///
/// Display output arrives as [`Bitmap`](Self::Bitmap) and, once the
/// graphics pipeline sends H.264, as [`H264Nal`](Self::H264Nal), which the
/// frontend decodes itself: core links no codec.
///
/// # Examples
///
/// Classifying events the way a frontend's loop does:
///
/// ```
/// use remo_core::RdpEvent;
///
/// // The end of the connection sequence is not yet the desktop.
/// assert!(!RdpEvent::Ready.is_session_output());
/// // Nor is an update that carries no pixels.
/// assert!(!RdpEvent::Bitmap(Vec::new()).is_session_output());
/// // Nor is sound set up: a server agrees a format without serving a desktop.
/// assert!(!RdpEvent::AudioAgreed(true).is_session_output());
/// // A resize is: only a server that is serving sends one.
/// assert!(RdpEvent::Resize { width: 1280, height: 800, monitors: vec![] }.is_session_output());
/// ```
///
/// A newer core may add a variant, when it reads something from the server
/// that none of these carries, so a match on this enum outside the crate
/// needs a wildcard arm, and that arm is where a frontend meets an event it
/// does not know yet:
///
/// ```
/// use remo_core::RdpEvent;
///
/// fn kind(event: &RdpEvent) -> &'static str {
///     match event {
///         RdpEvent::Ready => "ready",
///         RdpEvent::Bitmap(_) | RdpEvent::H264Nal(_) => "picture",
///         RdpEvent::Pictures(_) | RdpEvent::PictureRead(_) => "kept picture",
///         RdpEvent::Painted(_) => "pictures counted",
///         RdpEvent::Resize { .. } => "resize",
///         RdpEvent::Deactivated | RdpEvent::Redirect(_) => "end",
///         RdpEvent::Audio { .. } | RdpEvent::AudioAgreed(_) => "audio",
///         RdpEvent::Pointer(_) => "pointer",
///         RdpEvent::Clipboard(_) => "clipboard",
///         RdpEvent::Camera(_) | RdpEvent::Microphone(_) | RdpEvent::Usb(_) => "device",
///         RdpEvent::Printer(_) => "printer",
///         RdpEvent::Drive { .. } => "drive",
///         RdpEvent::Program(_) => "program",
///         _ => "unknown",
///     }
/// }
///
/// assert_eq!(kind(&RdpEvent::Ready), "ready");
/// ```
///
/// Without it the match does not compile, however many variants it names:
///
// The arms below are the ones above less the wildcard, and every variant has
// one, so that the wildcard is the only thing this example lacks and the
// attribute the only reason it fails. A new variant gets an arm in both, or
// `tests::the_failing_example_lacks_only_the_wildcard` fails.
/// ```compile_fail,E0004
/// use remo_core::RdpEvent;
///
/// fn kind(event: &RdpEvent) -> &'static str {
///     match event {
///         RdpEvent::Ready => "ready",
///         RdpEvent::Bitmap(_) | RdpEvent::H264Nal(_) => "picture",
///         RdpEvent::Pictures(_) | RdpEvent::PictureRead(_) => "kept picture",
///         RdpEvent::Painted(_) => "pictures counted",
///         RdpEvent::Resize { .. } => "resize",
///         RdpEvent::Deactivated | RdpEvent::Redirect(_) => "end",
///         RdpEvent::Audio { .. } | RdpEvent::AudioAgreed(_) => "audio",
///         RdpEvent::Pointer(_) => "pointer",
///         RdpEvent::Clipboard(_) => "clipboard",
///         RdpEvent::Camera(_) | RdpEvent::Microphone(_) | RdpEvent::Usb(_) => "device",
///         RdpEvent::Printer(_) => "printer",
///         RdpEvent::Drive { .. } => "drive",
///         RdpEvent::Program(_) => "program",
///     }
/// }
/// ```
///
/// [`RdpSession::recv_event`]: crate::client::RdpSession::recv_event
/// [`RdpError::Closed`]: crate::error::RdpError::Closed
#[non_exhaustive]
pub enum RdpEvent {
    /// The connection sequence finished and this session is up. Queued by
    /// [`RdpSession::login`] once it has consumed the server's Font Map PDU,
    /// the last PDU of the Connection Finalization phase (MS-RDPBCGR 1.3.1.1
    /// phase 10, section 2.2.1.22), so it is the first event `recv_event`
    /// returns and it needs nothing further from the server.
    ///
    /// Exactly one per successful `login`, and that is all it says: the
    /// connection sequence completed. It is *not* proof that the session
    /// became usable, because a server that redirects straight back also
    /// completes it — see [`RdpEvent::is_session_output`] and
    /// [`RedirectBudget::observe`]. A deactivation-reactivation sequence
    /// (MS-RDPBCGR 1.3.1.3) inside `recv_event` re-runs activation on a
    /// session that was already up, so it does not repeat the event.
    Ready,
    /// Rectangles of decoded pixels to paint onto the session's output, in the
    /// order the server sent them. May be empty, which is why
    /// [`is_session_output`](Self::is_session_output) does not count an empty
    /// one. Paint them in order: later rectangles may overlap earlier ones.
    Bitmap(Vec<Bitmap>),
    /// Pictures core decoded itself have ended, each already handed on as
    /// [`Bitmap`](Self::Bitmap)s: a count for a frontend that shows how
    /// many pictures it drew and in which codecs, and nothing to paint
    /// ([`Painted`]). It follows the bitmaps of the message that ended the
    /// picture, and comes alone when that message painted nothing itself,
    /// as an END_FRAME sent apart from its frame's bitmaps does. Never
    /// empty. H.264 pictures are the frontend's own to count.
    Painted(Painted),
    /// Undecoded H.264 access units, for the frontend to decode: core links
    /// no codec. In the browser the decoder is the page's `VideoDecoder`.
    ///
    /// They are not one stream: each RDPGFX surface has its own, and with
    /// several monitors gnome-remote-desktop sends one surface per monitor,
    /// so one event can carry access units of several. Give each
    /// [`surface_id`] a decoder of its own and feed it that surface's units
    /// in the order received; they depend on each other, not on the other
    /// surfaces'.
    ///
    /// [`surface_id`]: crate::protocol::rdpgfx::H264NalEvent::surface_id
    H264Nal(Vec<crate::protocol::rdpgfx::H264NalEvent>),
    /// What to do with the pictures a frontend keeps for core
    /// ([`H264NalEvent::kept`](crate::protocol::rdpgfx::H264NalEvent::kept)),
    /// in this order and in its place among the [`Bitmap`](Self::Bitmap)
    /// events around it: show a kept picture there, or let it go
    /// (`docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md`).
    /// Never empty.
    Pictures(Vec<crate::protocol::rdpgfx::PictureStep>),
    /// Core asks for the pixels of a picture the frontend keeps, and
    /// dispatches nothing more of the graphics channel until the frontend
    /// answers with [`RdpSession::picture_pixels`](crate::RdpSession::picture_pixels),
    /// once, with none where its decoder gave none.
    PictureRead(crate::protocol::rdpgfx::Readback),
    /// The server changed the desktop size. The frontend resizes its output
    /// surface to match; everything already painted is stale, and the server
    /// will repaint. Only an RDPGFX ResetGraphics (MS-RDPEGFX 2.2.2.14)
    /// emits it, which is how display control's answer comes (MS-RDPEDISP).
    /// A deactivation-reactivation (MS-RDPBCGR 1.3.1.3) at other dimensions
    /// emits none: core reads only the Demand Active's shareId and input
    /// flags, and which size one would report in a session of several
    /// monitors is undecided until a server needs it.
    Resize {
        /// New desktop width in pixels.
        width: u16,
        /// New desktop height in pixels.
        height: u16,
        /// Where each of the server's monitors is on that desktop, when an
        /// RDPGFX ResetGraphics said (MS-RDPEGFX 2.2.2.14). This is the
        /// server's layout, which need not be the one
        /// [`request_monitor_layout`](crate::client::RdpSession::request_monitor_layout)
        /// asked for. Empty when the server described no monitors, or
        /// described them in a way the spec does not allow.
        monitors: Vec<crate::protocol::rdpgfx::MonitorArea>,
    },
    /// Reserved: core never returns it today (CH-53). A Deactivate All
    /// (MS-RDPBCGR 2.2.3.1) is the start of a reactivation, which
    /// [`recv_event`](crate::client::RdpSession::recv_event) answers itself
    /// when the Demand Active follows, and a logoff or an administrative
    /// disconnect arrives as [`RdpError::Closed`](crate::RdpError::Closed).
    /// It stays in this published enum so a frontend that matches it keeps
    /// building; were it ever returned, the session would be finished.
    Deactivated,
    /// The server asks us to reconnect (MS-RDPBCGR 2.2.13.1). This session is
    /// finished: drop it, open a new transport to `redirect.target_host()` (or
    /// the same host when it is `None`) and call `RdpSession::login` again with
    /// `options.follow(&redirect)`.
    Redirect(Box<ServerRedirection>),
    /// A block of audio from the `rdpsnd` static virtual channel (MS-RDPEA).
    /// `data` is PCM samples or one encoded packet, as `format.codec` names;
    /// core never decodes, so a frontend reads the codec and decodes a
    /// compressed block itself (or drops it) rather than misinterpreting it.
    Audio {
        /// Codec, sample rate, channel count and sample width for `data`, as
        /// agreed during the `rdpsnd` format handshake.
        format: AudioFormat,
        /// The audio bytes: interleaved PCM, or one packet for a compressed
        /// codec. May be empty.
        data: Vec<u8>,
    },
    /// Whether an audio format is agreed with the server now, said each time
    /// that changes (MS-RDPEA). Audio output's initialization sequence
    /// establishes "a list of audio formats common to both the client and
    /// the server", and all audio is sent in a format of that list (1.3.2.1,
    /// 2.2.2): the client's Client Audio Formats and Version PDU carries it
    /// (2.2.2.2), and each wave names its format by an index into it
    /// (3.1.1.2).
    ///
    /// `true` once such a PDU listing at least one format has gone out on
    /// the `rdpsnd` static channel or on an audio dynamic channel
    /// (`AUDIO_PLAYBACK_DVC`, `AUDIO_PLAYBACK_LOSSY_DVC`): from then on the
    /// server can send sound this client hands on as
    /// [`Audio`](Self::Audio). `false` when no channel holds such a list any
    /// more: a later Server Audio Formats PDU, which restarts the protocol
    /// (3.2.5.2.1.7), was answered with no format this client can take, or
    /// the dynamic channel that held the list was closed or opened again.
    ///
    /// A session starts with none agreed and says nothing until one is, so
    /// a frontend shows sound as not set up from each login (a redirect's
    /// included) until it hears `true`; a session that asked for no audio
    /// ([`LoginOptions::audio`](crate::client::LoginOptions::audio)) never
    /// says it. A Close PDU (2.2.3.9, "audio streaming has stopped") leaves
    /// the list as it is: core plays the waves that come after one in it, a
    /// stated departure from 3.2.5.2.1.7, which has a client render none
    /// until the server restarts the protocol, since servers send them so
    /// (xrdp's chansrv sends Wave PDUs after a Close with no new Server
    /// Audio Formats PDU).
    AudioAgreed(bool),
    /// The mouse pointer changed shape, moved into a cached shape, or was
    /// hidden. Purely cosmetic: a frontend may ignore it and still have a
    /// working session.
    Pointer(PointerEvent),
    /// What the remote's clipboard brought (MS-RDPECLIP): a copy's text,
    /// already cleaned of the control characters the connection's
    /// [`ClipboardControls`](crate::protocol::cliprdr::ClipboardControls)
    /// names, or why a copy that was fetched did not arrive. Only a session
    /// whose login named the `cliprdr` static channel sends it.
    Clipboard(ClipboardEvent),
    /// What the camera channels say (MS-RDPECAM): the server takes cameras
    /// or no longer does, a camera it started or stopped, a sample it asks
    /// for (`docs/design/2026-12-03-camera-microphone-and-usb.md`). Only a
    /// session whose login set [`LoginOptions::camera`](crate::client::LoginOptions::camera)
    /// sends it.
    Camera(CameraEvent),
    /// What the audio input channel says (MS-RDPEAI): formats agreed, the
    /// server recording in a format, or not any more. Only a session whose
    /// login set [`LoginOptions::microphone`](crate::client::LoginOptions::microphone)
    /// sends it.
    Microphone(MicEvent),
    /// What the USB channels say (MS-RDPEUSB): the server takes devices or
    /// no longer does, a device added or taken back, an operation to run on
    /// a device or one cancelled. Only a session whose login set
    /// [`LoginOptions::usb`](crate::client::LoginOptions::usb) sends it.
    Usb(UsbEvent),
    /// What the shared printer brought (MS-RDPEPC): the server took or
    /// refused it, and its jobs as they come. Only a session given a printer
    /// ([`RdpSession::share_printer`](crate::RdpSession::share_printer))
    /// sends it.
    Printer(PrinterEvent),
    /// What the shared folder brought (MS-RDPEFS): the server took or
    /// refused it, or asks for something of it. Only a session given a
    /// folder ([`RdpSession::share_drive`](crate::RdpSession::share_drive))
    /// sends it.
    Drive {
        /// Which: the id it was shared under.
        drive: u32,
        /// What.
        event: DriveEvent,
    },
    /// What became of the one program the session opened in place of a
    /// desktop (MS-RDPERP). Only a session whose login set
    /// [`LoginOptions::program`](crate::client::LoginOptions::program) sends
    /// it.
    Program(ProgramEvent),
}

impl RdpEvent {
    /// Whether this event is the server serving the desktop, rather than a
    /// step of the connection sequence or the end of the session.
    ///
    /// [`RdpSession::login`] returns once the server's Font Map PDU has ended
    /// the Connection Finalization phase (MS-RDPBCGR 1.3.1.1 phase 10,
    /// section 2.2.1.22) and then asks the server to start sending display
    /// updates (Suppress Output, MS-RDPBCGR 2.2.11.3.1). Everything below is
    /// a PDU only a server that answers is sending; `Ready` says the sequence
    /// finished, which a server that redirects straight back also does, and
    /// `Deactivated` and `Redirect` end the session rather than use it.
    ///
    /// An empty update carries no desktop, so it does not count: it is a PDU
    /// a server can send without running a session at all.
    pub fn is_session_output(&self) -> bool {
        match self {
            RdpEvent::Bitmap(bitmaps) => !bitmaps.is_empty(),
            RdpEvent::H264Nal(nals) => !nals.is_empty(),
            RdpEvent::Pictures(steps) => !steps.is_empty(),
            RdpEvent::Audio { data, .. } => !data.is_empty(),
            RdpEvent::Resize { .. } | RdpEvent::Pointer(_) => true,
            // A server can offer clipboard lists without serving a desktop,
            // and a remote program can change the remote clipboard on its own.
            // An audio format agreed is a channel set up, which a server can
            // do as well without serving one: only the sound itself counts.
            RdpEvent::Ready
            | RdpEvent::Deactivated
            | RdpEvent::Redirect(_)
            | RdpEvent::Clipboard(_)
            | RdpEvent::AudioAgreed(_)
            // A device's channel is set up, or used, by a server that need
            // not be serving a desktop: the person's camera, microphone or
            // USB device is theirs, not the session's output.
            | RdpEvent::Camera(_)
            | RdpEvent::Microphone(_)
            | RdpEvent::Usb(_)
            | RdpEvent::Printer(_)
            | RdpEvent::Drive { .. }
            // Told beside the picture, never the picture itself.
            | RdpEvent::Program(_)
            // A count of what `Bitmap` events already carried.
            | RdpEvent::Painted(_)
            // A question of core's, about a picture already handed on.
            | RdpEvent::PictureRead(_) => false,
        }
    }
}

#[cfg(test)]
mod pointer_tests {
    use super::*;
    use proptest::prelude::*;

    fn update(xor_bpp: u16, width: u16, height: u16) -> PointerEvent {
        PointerEvent::Update {
            idx: 0,
            xor_bpp,
            hot_x: 0,
            hot_y: 0,
            width,
            height,
            and_mask: Vec::new(),
            xor_data: Vec::new(),
        }
    }

    /// `to_rgba` writes no line (CLAUDE.md, Logging conventions): a
    /// frontend calls it once an event, so a line of its own is one a
    /// pointer, past any PDU's bound. Its refusals are `fault`'s, which
    /// the fast path writes when it reads the pointer's PDU.
    #[test]
    fn to_rgba_writes_no_line_of_its_own() {
        crate::test_log::install();
        for pointer in [
            update(8, 4, 4),
            update(32, 385, 1),
            update(32, 1, 385),
            update(32, 0, 1),
        ] {
            assert_eq!(pointer.to_rgba(), None);
        }
        assert_eq!(crate::test_log::records_above_trace(), []);
    }

    /// The pointers a frontend can draw are the ones `fault` passes, and
    /// only those: one rule, which the fast path applies when it reads
    /// the PDU and `to_rgba` when it converts.
    #[test]
    fn fault_names_every_pointer_to_rgba_refuses() {
        assert_eq!(update(8, 4, 4).fault(), Some(PointerFault::Depth(8)));
        assert_eq!(
            update(32, 385, 2).fault(),
            Some(PointerFault::TooLarge {
                width: 385,
                height: 2
            })
        );
        assert_eq!(update(24, 3, 0).fault(), Some(PointerFault::Empty));
        assert_eq!(update(1, 384, 384).fault(), None);
        assert_eq!(PointerEvent::Hide.fault(), None);
        assert_eq!(PointerEvent::Cached(3).fault(), None);
    }

    proptest! {
        #[test]
        fn to_rgba_converts_exactly_what_fault_passes(
            xor_bpp in prop_oneof![Just(1u16), Just(24), Just(32), any::<u16>()],
            width in prop_oneof![0u16..4, 380u16..390, any::<u16>()],
            height in prop_oneof![0u16..4, 380u16..390, any::<u16>()],
        ) {
            let pointer = update(xor_bpp, width, height);
            prop_assert_eq!(pointer.to_rgba().is_some(), pointer.fault().is_none());
        }
    }
}

#[cfg(test)]
mod tests {
    // `#[non_exhaustive]` binds only other crates, so nothing compiled in this
    // one notices it go, and the doctest that shows it cannot tell that
    // failure from another: stable rustdoc does not check the error code
    // after `compile_fail`, and an example that misses a variant's arm fails
    // to compile with or without the attribute. So these read this file's
    // text, as `tests/no_direct_output.rs` reads the crate's.
    const SOURCE: &str = include_str!("event.rs");
    const DECLARATION: &str = "pub enum RdpEvent {";

    /// `RdpEvent`'s doc comment and attributes, the lines above its
    /// declaration back to the item before it.
    fn preamble() -> Vec<&'static str> {
        let mut lines: Vec<&str> = SOURCE
            .lines()
            .take_while(|line| *line != DECLARATION)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .take_while(|line| line.starts_with("//") || line.starts_with("#["))
            .collect();
        lines.reverse();
        lines
    }

    /// Each variant's name, from the declaration: the body's lines at one
    /// indent that open with a name, which leaves out doc comments,
    /// attributes and a struct variant's fields.
    fn variants() -> Vec<&'static str> {
        SOURCE
            .lines()
            .skip_while(|line| *line != DECLARATION)
            .skip(1)
            .take_while(|line| *line != "}")
            .filter_map(|line| line.strip_prefix("    "))
            .filter(|line| line.starts_with(|c: char| c.is_ascii_uppercase()))
            .filter_map(|line| line.split(|c: char| !is_ident(c)).next())
            .collect()
    }

    /// Each fenced example in the doc comment, as its info string and the
    /// match arms in it. A `//` line between doc lines is not part of the
    /// doc, so it is skipped rather than read as one.
    fn examples() -> Vec<(&'static str, Vec<&'static str>)> {
        let mut out = Vec::new();
        let mut open: Option<(&str, Vec<&str>)> = None;
        for line in preamble() {
            let Some(doc) = line.strip_prefix("///") else {
                continue;
            };
            let doc = doc.strip_prefix(' ').unwrap_or(doc);
            match (open.take(), doc.strip_prefix("```")) {
                (None, Some(info)) => open = Some((info, Vec::new())),
                (Some(example), Some("")) => out.push(example),
                (Some((info, mut arms)), _) => {
                    if doc.contains("=>") {
                        arms.push(doc);
                    }
                    open = Some((info, arms));
                }
                (None, None) => {}
            }
        }
        assert!(
            open.is_none(),
            "an example in RdpEvent's docs is not closed"
        );
        out
    }

    fn is_ident(c: char) -> bool {
        c.is_ascii_alphanumeric() || c == '_'
    }

    fn is_wildcard(arm: &str) -> bool {
        arm.trim_start().starts_with("_ =>")
    }

    /// Whether an arm names `variant` as a whole path, so that `Bitmap` is
    /// not found in `BitmapV2`.
    fn names(arms: &[&str], variant: &str) -> bool {
        let path = format!("RdpEvent::{variant}");
        arms.iter().any(|arm| {
            arm.match_indices(&path)
                .any(|(at, _)| !arm[at + path.len()..].starts_with(is_ident))
        })
    }

    #[test]
    fn the_reader_finds_every_shape_of_variant() {
        let variants = variants();
        for shape in ["Ready", "Bitmap", "Resize"] {
            assert!(
                variants.contains(&shape),
                "{shape} not read from {variants:?}"
            );
        }
        assert!(!variants.contains(&"width"), "a field read as a variant");
    }

    #[test]
    fn rdp_event_is_non_exhaustive() {
        assert!(
            preamble().contains(&"#[non_exhaustive]"),
            "RdpEvent lost #[non_exhaustive], so a variant core adds breaks every \
             frontend's match (decision 6, docs/design/2026-09-28-clipboard.md)"
        );
    }

    #[test]
    fn the_failing_example_lacks_only_the_wildcard() {
        let examples = examples();
        let failing: Vec<_> = examples
            .iter()
            .filter(|(info, _)| info.starts_with("compile_fail"))
            .collect();
        let [(_, failing)] = failing.as_slice() else {
            panic!(
                "RdpEvent's docs have {} compile_fail examples, not one",
                failing.len()
            );
        };
        let (_, twin) = examples
            .iter()
            .find(|(info, arms)| info.is_empty() && arms.iter().any(|arm| is_wildcard(arm)))
            .expect("an example in RdpEvent's docs with a wildcard arm");
        let unnamed: Vec<_> = variants()
            .into_iter()
            .filter(|variant| !names(twin, variant))
            .collect();
        assert!(
            unnamed.is_empty(),
            "RdpEvent's doc examples have no arm for {unnamed:?}, so the compile_fail \
             one fails for that as well as for the attribute: give it one in both"
        );
        let mut less_wildcard = twin.clone();
        less_wildcard.retain(|arm| !is_wildcard(arm));
        assert_eq!(less_wildcard.len() + 1, twin.len(), "one wildcard arm");
        assert_eq!(
            *failing, less_wildcard,
            "the compile_fail example's arms are not the other's less the wildcard"
        );
    }
}
