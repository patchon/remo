//! An RDP client protocol library: everything a client needs to speak
//! Remote Desktop Protocol, and nothing that does I/O.
//!
//! # What this crate is
//!
//! The protocol core of a working RDP client. It implements the connection
//! sequence, authentication, the display and audio channels and the input
//! path, and it does all of that over a [`Transport`] the caller supplies. It
//! opens no sockets, links no codec and draws no pixels, which is what lets
//! the same code run in a browser under wasm32 and natively (the live checks
//! in `remo-live`). The geometry a frontend needs around it, pixel ratios,
//! monitor layouts and pointer scales, is [`display`]. The browser takes it
//! from there through the wasm crate, so that the page keeps no copy.
//!
//! Specifications implemented here: MS-RDPBCGR (the base protocol),
//! MS-RDPEGFX (the graphics pipeline), MS-RDPEDYC (dynamic virtual channels),
//! MS-RDPEA (audio), MS-RDPECLIP (the clipboard: text, images and files),
//! MS-RDPEDISP (display control), MS-RDPEFS (device redirection: a folder,
//! read-only) with MS-RDPEPC (a printer), MS-RDPECAM (a camera), MS-RDPEAI (a
//! microphone), MS-RDPEUSB (USB devices), MS-NLMP (NTLM) and MS-CSSP
//! (CredSSP).
//!
//! # Using it
//!
//! Implement [`Transport`] over whatever carries bytes — a TCP socket, a
//! WebSocket — then:
//!
//! 1. [`RdpSession::login`] with a [`LoginOptions`], which runs the whole
//!    connection sequence and returns once the session is up.
//! 2. Loop on [`RdpSession::recv_event`], painting each [`RdpEvent`].
//! 3. Call the `send_key_*` and `send_mouse_*` methods for input.
//!
//! The loop ends when `recv_event` returns [`RdpEvent::Redirect`] or an error
//! (a logoff is [`RdpError::Closed`]). A redirection is not a failure: drop
//! the session, open a new transport and log in again with
//! [`LoginOptions::follow`], bounded by a [`RedirectBudget`] so a server that
//! redirects in a loop cannot spin the client.
//!
//! # Rules this crate keeps
//!
//! - **Nothing panics on wire data.** Every parser here reads bytes a peer
//!   chose. Malformed input produces [`RdpError::Protocol`] or is logged and
//!   skipped; no slicing, indexing or allocation happens on a length that has
//!   not been checked against the buffer it describes first.
//! - **Single-threaded by design.** Nothing is `Send` or `Sync`, and the
//!   async traits are `#[async_trait(?Send)]`, because wasm32 has no threads.
//! - **No I/O, no codec, no renderer.** H.264 leaves undecoded as
//!   [`RdpEvent::H264Nal`], for the frontend to decode.
//!
//! [`Transport`]: protocol::Transport

// This crate is a published library, and its items are read by someone working
// out what a field means on the wire, so an undocumented public item is a bug
// like any other. `make lint` runs clippy with -D warnings, so this is a hard
// gate in practice.
// Outside a test module nothing here is `unsafe`: sec.rs's two blocks read
// `MaybeUninit` bytes a test filled (RA-01), under an `expect` of their own.
#![cfg_attr(not(test), forbid(unsafe_code))]
#![warn(missing_docs)]
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![cfg_attr(
    test,
    allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap
    )
)]

pub mod avc;
pub mod bitmap;
pub mod client;
pub mod core;
pub mod display;
pub mod error;
pub mod protocol;
#[cfg(test)]
pub(crate) mod test_log;
// The scripted server peer. Its builders take caller-sized payloads, so a
// length is converted with `try_from` and a panic, never an `as` that wraps.
#[cfg(any(test, feature = "testing"))]
pub mod testing;
// What a server sent on the graphics channel, recorded by a harness for the
// codecs' tests. Never in a build that ships: a capture is the remote screen.
#[cfg(any(test, feature = "testing"))]
pub mod gfx_capture;
// Everything a server sent in a session, recorded by a harness for the test
// suite's replays. Never in a build that ships, for the same reason.
#[cfg(any(test, feature = "testing"))]
pub mod session_capture;

pub use client::{
    ClipboardEndHeld, Clock, Credentials, FollowRedirect, LicenseSink, LoginOptions, NetworkSink,
    PointerEvent, RdpEvent, RdpSession, RdstlsCredentials, RedirectBudget, Stage, StageSink,
    CLIPBOARD_SLICE_BYTES, CONNECT_TIMEOUT,
};
pub use error::RdpError;
pub use protocol::cliprdr::{
    unicode_text_len, ClipboardBytes, ClipboardControls, ClipboardDirection, ClipboardEvent,
    ClipboardFile, ClipboardFileList, ClipboardFileOffer, ClipboardImage, ClipboardImageOffer,
    ClipboardOffer, ClipboardText, ClipboardTextOffered, ClipboardTextPieces, EncodedFormat,
    FileFailed, FileFetch, NotCopied, ParseClipboardControlsError, ParseClipboardDirectionError,
    DEFAULT_CLIPBOARD_TEXT_BYTES, MAX_CLIPBOARD_FILES, MAX_CLIPBOARD_IMAGE_BYTES,
    MAX_CLIPBOARD_TEXT_BYTES, MAX_FILE_RANGE_BYTES,
};
pub use protocol::lic::{License, LicenseDevice, LicenseNews, MAX_LICENSES};
pub use protocol::pdu::error_info::ErrorInfo;
pub use protocol::pdu::input::{KBDFLAGS_EXTENDED, KBDFLAGS_EXTENDED1};
pub use protocol::rail::{BadProgram, Program, ProgramEvent, ProgramRefusal};
pub use protocol::rdpedisp::{DisplayControl, DisplayScale, Monitor};
pub use protocol::rdpgfx::{H264NalEvent, MonitorArea, PictureRegion, PictureStep, Readback};
pub use protocol::redirection::ServerRedirection;
pub use protocol::t125::gcc::MonitorLayout;
