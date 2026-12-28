//! The session: login, the read loop, and the input methods.
//!
//! [`RdpSession`] is what a frontend holds. Everything else here supports it —
//! [`LoginOptions`] and [`Credentials`] going in, [`RdpEvent`] coming out, and
//! [`RedirectBudget`] for deciding when a server that keeps redirecting has
//! had enough chances.

use crate::bitmap::Bitmap;
use crate::core::io::*;
use crate::core::lines::{log_per_message, PerMessage};
use crate::error::RdpError;
use crate::protocol::autodetect::{self, AutoDetect};
use crate::protocol::cliprdr::handler::{CliprdrHandler, Output as ClipboardOutput};
use crate::protocol::cliprdr::{
    ClipboardBytes, ClipboardControls, ClipboardDirection, ClipboardFileOffer, ClipboardImageOffer,
    ClipboardOffer, ClipboardText, ClipboardTextOffered, ClipboardTextPieces, FileFetch,
    MAX_CLIPRDR_MESSAGE_LEN,
};
use crate::protocol::drdynvc::DrdynvcHandler;
use crate::protocol::drive::{DriveEntry, DriveFailure};
use crate::protocol::pdu::error_info::ErrorInfo;
use crate::protocol::pdu::input::{
    build_keyboard_event, build_mouse_event, build_mouse_x_event, build_sync_event,
    build_unicode_event, hwheel_flags, wheel_flags, wrap_input_pdu, KBDFLAGS_KEYUP,
    PTRFLAGS_BUTTON1, PTRFLAGS_BUTTON2, PTRFLAGS_BUTTON3, PTRFLAGS_DOWN, PTRFLAGS_MOVE,
    PTRXFLAGS_BUTTON1, PTRXFLAGS_BUTTON2, PTRXFLAGS_DOWN,
};
use crate::protocol::pdu::{
    keep_error_info, logon_needs_attention, save_session_info, status_info_code, SessionInfo,
    ShareControlHeader, ShareDataHeader, PDUTYPE2_FONTMAP, PDUTYPE2_INPUT,
    PDUTYPE2_SAVE_SESSION_INFO, PDUTYPE2_SET_ERROR_INFO_PDU, PDUTYPE2_STATUS_INFO_PDU,
    PDUTYPE2_UPDATE, PDUTYPE_DATAPDU, PDUTYPE_DEACTIVATEALLPDU, PDUTYPE_DEMANDACTIVEPDU,
    PDUTYPE_SERVER_REDIR_PKT, UPDATETYPE_BITMAP, UPDATETYPE_ORDERS,
};
use crate::protocol::rdpsnd::RdpsndHandler;
use crate::protocol::redirection::ServerRedirection;
use crate::protocol::t125::mcs::McsClient;
use crate::protocol::Transport;

mod bitmap_update;
// pub(crate) so that `testing` can write a server's chunks with the one
// chunk writer rather than a copy of it.
pub(crate) mod channel;
mod event;
mod fastpath;
mod login;
// `pub(crate)`: ClearCodec's NSCodec subcodec is this decoder (MS-RDPEGFX
// 2.2.4.1.1.3.1).
pub(crate) mod nscodec;
mod options;
mod pdu;
mod program;
mod surface;

use crate::protocol::pdu::caps::{
    INPUT_FLAG_FASTPATH_INPUT2, INPUT_FLAG_MOUSE_HWHEEL, INPUT_FLAG_UNICODE,
};
use crate::protocol::pdu::fastpath_input;
use crate::protocol::rdpedisp::{DisplayControl, DisplayScale, Monitor};
use bitmap_update::{parse_bitmap_update, UpdateBudget};
pub use event::{PointerEvent, RdpEvent};
use fastpath::parse_fastpath_updates;
pub use login::CONNECT_TIMEOUT;
pub use options::{
    Clock, Credentials, FollowRedirect, LicenseSink, LoginOptions, NetworkSink, RdstlsCredentials,
    RedirectBudget, Stage, StageSink,
};
use pdu::{
    build_allow_display_updates, build_data_pdu, build_force_refresh_pdus, next_share_control_pdu,
    PDUTYPE2_FRAME_ACKNOWLEDGE,
};

pub use channel::ClipboardEndHeld;
use channel::{
    virtual_channel_chunks, Outbox, Outcome, Reassembly, ShowProtocol, CHANNEL_CHUNK_LENGTH,
    DEVICE_SLICE_BYTES, SLICE_BYTES,
};

/// The most of one clipboard message a slice carries
/// ([`RdpSession::send_clipboard_slice`]): 64,000 bytes, 40 of the static
/// channel's chunks, which framed are one send of at most a TPKT frame's
/// 65,535 bytes, in the browser one websocket message
/// (docs/design/2026-11-23-a-paste-in-slices.md, 6).
pub const CLIPBOARD_SLICE_BYTES: usize = SLICE_BYTES;

/// The `cliprdr` static channel of a session that shares the clipboard
/// (MS-RDPECLIP): its id, the handler that holds the channel's state, and
/// the reassembly of its chunks, with the clipboard's own cap.
struct ClipboardChannel {
    id: u16,
    handler: CliprdrHandler,
    reassembly: Reassembly,
    /// The messages waiting to leave a slice at a time, for a frontend that
    /// asked for that ([`LoginOptions::clipboard_in_slices`]); `None` sends
    /// every message whole as it is made.
    outbox: Option<Outbox>,
    /// Whether a text's answer that leaves in slices keeps its last chunk
    /// back ([`LoginOptions::clipboard_end_held`]): the workaround for
    /// gnome-remote-desktop's four seconds
    /// (docs/design/2026-11-24-a-text-that-arrives-late.md).
    end_held: bool,
}

impl ClipboardChannel {
    /// The channel `id` of a login that shares the clipboard in `direction`,
    /// with what else `options` says of the clipboard.
    fn new(id: u16, direction: ClipboardDirection, options: &LoginOptions) -> Self {
        let mut handler = CliprdrHandler::new(
            direction,
            options.clipboard_controls,
            options.clipboard_images,
            options.clipboard_files,
        );
        handler.set_text_limit(options.clipboard_text_limit);
        ClipboardChannel {
            id,
            handler,
            reassembly: Reassembly::new("cliprdr", MAX_CLIPRDR_MESSAGE_LEN),
            outbox: options.clipboard_in_slices.then(Outbox::default),
            end_held: options.clipboard_end_held,
        }
    }
}

/// A live RDP connection: the whole protocol state machine over one
/// [`Transport`].
///
/// Build one with [`RdpSession::login`], which runs the entire connection
/// sequence (X.224 → TLS → NLA/NTLM → MCS/GCC → licensing → capability
/// exchange → activation) and only returns once the session is up. After that
/// the session is driven from two directions: [`recv_event`](Self::recv_event)
/// pulls the next thing the server did, and the `send_*` methods push input
/// back.
///
/// The session is single-threaded by design — nothing in this crate is `Send`
/// — so a frontend keeps it on one task and races `recv_event` against its own
/// input queue in a `select!`. Dropping the `recv_event` future is explicitly
/// supported; see that method for why, and note that
/// [`Transport::send`] carries a matching
/// contract that makes it safe.
///
/// A session ends when `recv_event` returns [`RdpEvent::Redirect`] or an
/// error, a logoff being [`RdpError::Closed`]. Neither is recoverable in place:
/// drop the session, and for a redirection open a fresh transport and log in
/// again with [`LoginOptions::follow`].
///
/// [`Transport`]: crate::protocol::Transport
pub struct RdpSession<T: Transport> {
    mcs: McsClient<T>,
    share_id: u32,
    io_channel: u16,
    user_channel: u16,
    width: u16,
    height: u16,
    kbd_layout: u32,
    /// The fast-path fragment chain being reassembled across PDUs
    frag_buf: fastpath::FragmentChain,
    /// The `rdpdr` channel's id, in a session that asked for sound, a
    /// printer or a folder and whose server assigned one: device
    /// redirection, whose initialization a Windows server waits for before
    /// it sets sound up (`protocol::rdpdr`).
    rdpdr_channel: Option<u16>,
    rdpdr_handler: crate::protocol::rdpdr::RdpdrHandler,
    rdpdr_reassembly: Reassembly,
    /// The device channel's messages past one slice, a shared folder's
    /// reads, and whatever waits behind one.
    rdpdr_outbox: Outbox,
    /// Whether the login asked for printing.
    printing: bool,
    /// Whether the login asked for a folder.
    folders: bool,
    /// The one program the session opened in place of a desktop, if its
    /// login named one.
    program: Option<program::ProgramChannel>,
    /// Channel ID assigned to the "rdpsnd" static virtual channel
    rdpsnd_channel: Option<u16>,
    /// RDPSND protocol state machine
    rdpsnd_handler: RdpsndHandler,
    /// The rdpsnd chunks of the message being put back together
    rdpsnd_reassembly: Reassembly,
    /// Channel ID assigned to the "drdynvc" static virtual channel
    drdynvc_channel: Option<u16>,
    /// Server-assigned MCS message channel (auto-detect, heartbeats), if any
    msg_channel: Option<u16>,
    /// Network auto-detection state; answers the server's measurement requests
    autodetect: AutoDetect,
    /// DRDYNVC protocol handler
    drdynvc_handler: DrdynvcHandler,
    /// The drdynvc chunks of the message being put back together
    drdynvc_reassembly: Reassembly,
    /// Pending audio events from DVC that haven't been delivered yet
    pending_audio: std::collections::VecDeque<crate::protocol::rdpsnd::AudioEvent>,
    /// Display events one drdynvc message produced beyond the one already
    /// returned (a frame can carry a resize, H.264 NALs and solid fills at
    /// once); `recv_event` drains these before reading from the network.
    pending_events: std::collections::VecDeque<RdpEvent>,
    /// Set when the activation sequence (Confirm Active .. FontList) has been
    /// sent in answer to a Demand Active inside `recv_event`; cleared when the
    /// server's FontMap arrives and SuppressOutput has been sent. Kept here,
    /// not on the future's stack, so a cancelled `recv_event` loses nothing.
    awaiting_fontmap: bool,
    /// The last Set Error Info PDU's code other than ERRINFO_NONE (MS-RDPBCGR
    /// 2.2.5.1.1), the login's included: the server's reason for the
    /// disconnect it sends just after, which turns that end from
    /// [`RdpError::Closed`] into [`RdpError::Disconnected`] (COR-006, D-11;
    /// R1-61).
    last_error_info: Option<ErrorInfo>,
    /// The last force-refresh (suppress→allow) sent to the server, and
    /// whether `request_keyframe` asked for another inside the window it
    /// opened; `None` until the first. Kept here so a request `recv_event`
    /// has not sent yet survives a cancelled call, as `pending_acks` do.
    last_force_refresh: Option<ForceRefresh>,
    /// Whether input goes out fast-path (MS-RDPBCGR 2.2.8.1.2). Set from the
    /// server's Input Capability Set at every Demand Active, because a
    /// deactivation-reactivation sequence (1.3.1.3) runs the capability
    /// exchange again and the answer may differ. (gnome-remote-desktop's
    /// handover from its system daemon to the user one is a Server
    /// Redirection, a new connection and login, not a re-activation.)
    fastpath_input: bool,
    /// Whether the server takes Unicode keyboard events
    /// (`INPUT_FLAG_UNICODE`), set with `fastpath_input` at every Demand
    /// Active.
    unicode_input: bool,
    /// Whether the server takes the horizontal wheel
    /// (`INPUT_FLAG_MOUSE_HWHEEL`), set with the two above; without it the
    /// event is dropped, said once (`hwheel_refused_said`), since
    /// MS-RDPBCGR 2.2.8.1.1.3.1.1.3 forbids sending it (COR-005).
    hwheel_input: bool,
    hwheel_refused_said: bool,
    /// Frame IDs that still need acknowledgment. When recv_event() is cancelled
    /// (input won the frontend's select!) between recv_data() returning and
    /// send_frame_acknowledge() completing, these IDs are preserved here so the next
    /// recv_event() call sends them before waiting for new data. Without this, unacknowledged
    /// frames cause the server to stop sending display updates (RDPGFX backpressure).
    /// An id is popped only after its ack has been sent, so a cancelled send is retried.
    pending_acks: std::collections::VecDeque<u32>,
    /// RDPGFX acknowledgements the frontend's decode reports made due
    /// (`frame_decoded`), as DYNVC_DATA PDUs waiting for the next
    /// `recv_event` to send them; popped only once sent, like `pending_acks`.
    pending_frame_acks: std::collections::VecDeque<Vec<u8>>,
    /// The clipboard's channel, when the login asked for it and the server
    /// assigned it; `None` is a session with no clipboard at all.
    clipboard: Option<ClipboardChannel>,
    /// The frontend's clock ([`LoginOptions::clock`]), which the clipboard's
    /// timeouts and windows read.
    clock: Option<Clock>,
    /// Where the stages go ([`LoginOptions::stage_sink`]): the login's, and
    /// the server's own words after it.
    stage_sink: Option<StageSink>,
    /// Where what the session hears of the network goes
    /// ([`LoginOptions::network_sink`]).
    network_sink: Option<NetworkSink>,
}

/// How long after one keyframe request the next may go out, as grdp does it:
/// a decoder that has lost sync asks on every frame, and each request makes
/// the server refresh the desktop.
const KEYFRAME_REQUEST_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

/// A keyframe request that went out, and whether
/// [`RdpSession::request_keyframe`] asked for another inside the window it
/// opened.
#[derive(Clone, Copy)]
struct ForceRefresh {
    sent_at: web_time::Instant,
    owed: bool,
}

impl ForceRefresh {
    /// Whether the next request may go out at `now`.
    fn window_passed(&self, now: web_time::Instant) -> bool {
        now.duration_since(self.sent_at) >= KEYFRAME_REQUEST_INTERVAL
    }
}

/// One input event, before it is encoded.
///
/// Slow-path and fast-path disagree about the event's own bytes as well as
/// everything around them -- a keyboard event is twelve bytes in one and two
/// in the other, with different flag values for the same meanings -- so the
/// session carries what the event *means* until it knows which to build.
#[derive(Clone, Copy)]
enum Input {
    Key { flags: u16, scancode: u8 },
    Pointer { flags: u16, x: u16, y: u16 },
    PointerX { flags: u16, x: u16, y: u16 },
    Sync { flags: u32 },
    Unicode { code: u16, release: bool },
}

/// Whether input may go out fast-path, given the server's `inputFlags`.
///
/// `None` is a Demand Active with no Input Capability Set this client could
/// read, which is the safe answer: slow-path works against every server, so
/// an unreadable capability costs bandwidth and nothing else.
fn fastpath_input_allowed(input_flags: Option<u16>) -> bool {
    input_flags.is_some_and(|flags| flags & INPUT_FLAG_FASTPATH_INPUT2 != 0)
}

/// Whether the server takes Unicode keyboard events, given its `inputFlags`;
/// `None`, no Input Capability Set read, is no.
fn unicode_input_allowed(input_flags: Option<u16>) -> bool {
    input_flags.is_some_and(|flags| flags & INPUT_FLAG_UNICODE != 0)
}

/// Whether the server takes the horizontal wheel, given its `inputFlags`;
/// `None`, no Input Capability Set read, is no.
fn hwheel_input_allowed(input_flags: Option<u16>) -> bool {
    input_flags.is_some_and(|flags| flags & INPUT_FLAG_MOUSE_HWHEEL != 0)
}

impl<T: Transport> RdpSession<T> {
    /// Report `stage` to the frontend's sink, if the login gave one
    /// (docs/design/2026-10-30-connect-progress.md).
    pub(crate) fn stage(&self, stage: Stage) {
        if let Some(sink) = &self.stage_sink {
            sink(stage);
        }
    }

    /// The server's own word on its progress, a Status Info PDU (2.2.5.2)
    /// or a Save Session Info PDU (2.2.10.1), read from `pdu` at `pos`,
    /// where its Share Data Header ended, and handed to the stage sink:
    /// `true` when `pdu_type2` was one of them, read or not. Logged at
    /// `debug`, a logon error at `warn`, through `lines`, its message's
    /// count of each kind; never a name a Logon Info carries.
    pub(crate) fn server_said(
        &self,
        pdu_type2: u8,
        pdu: &[u8],
        pos: usize,
        lines: &mut PerMessage,
    ) -> bool {
        match pdu_type2 {
            PDUTYPE2_STATUS_INFO_PDU => {
                match status_info_code(pdu, pos) {
                    Some(code) => {
                        log_per_message!(
                            lines,
                            Debug,
                            "server status",
                            "[client] server status 0x{code:08x}"
                        );
                        self.stage(Stage::ServerStatus(code));
                    }
                    None => log_per_message!(
                        lines,
                        Warn,
                        "short Status Info",
                        "[client] a Status Info PDU of {} bytes, too short for its code, ignored",
                        pdu.len()
                    ),
                }
                true
            }
            PDUTYPE2_SAVE_SESSION_INFO => {
                match save_session_info(pdu, pos) {
                    Some(SessionInfo::LoggedOn) => {
                        log_per_message!(
                            lines,
                            Debug,
                            "logged on",
                            "[client] the server says the logon happened"
                        );
                        self.stage(Stage::LoggedOn);
                    }
                    Some(SessionInfo::LogonErrors { kind, data }) => {
                        if logon_needs_attention(kind) {
                            log_per_message!(
                                lines,
                                Warn,
                                "logon error",
                                "[client] logon error notification: type 0x{kind:08x}, data 0x{data:08x}"
                            );
                        } else {
                            // What a Windows server says at every sign-in (SC-7).
                            log_per_message!(
                                lines,
                                Debug,
                                "logon notice",
                                "[client] the server says the logon continues (data 0x{data:08x})"
                            );
                        }
                        self.stage(Stage::LogonError { kind, data });
                    }
                    None => log_per_message!(
                        lines,
                        Warn,
                        "unreadable Save Session Info",
                        "[client] a Save Session Info PDU of {} bytes that could not be read, ignored",
                        pdu.len()
                    ),
                }
                true
            }
            _ => false,
        }
    }

    /// Tell the server to resume sending display updates, its line through
    /// `lines`, the count of the message whose Font Map ended the
    /// activation, since one indication may end hundreds (Q1-05).
    async fn send_suppress_output(&mut self, lines: &mut PerMessage) -> Result<(), RdpError> {
        let pdu =
            build_allow_display_updates(self.share_id, self.user_channel, self.width, self.height);
        log_per_message!(
            lines,
            Debug,
            "Suppress Output",
            "[client] sending SuppressOutput (ALLOW_DISPLAY_UPDATES)"
        );
        self.mcs.send_data(self.io_channel, &pdu).await
    }

    /// Send a suppress→allow SuppressOutput PDU pair to request a fresh IDR
    /// keyframe, and open the window no other pair goes out in.
    async fn send_force_refresh(&mut self, now: web_time::Instant) -> Result<(), RdpError> {
        log::debug!("[client] sending force refresh (suppress→allow) to request IDR");
        let (suppress, allow) =
            build_force_refresh_pdus(self.share_id, self.user_channel, self.width, self.height);
        self.mcs.send_data(self.io_channel, &suppress).await?;
        self.mcs.send_data(self.io_channel, &allow).await?;
        self.last_force_refresh = Some(ForceRefresh {
            sent_at: now,
            owed: false,
        });
        Ok(())
    }

    /// Ask the server for a fresh IDR keyframe (a suppress→allow SuppressOutput
    /// pair, MS-RDPBCGR 2.2.11.3.1), at most one pair every 2 seconds like
    /// grdp so a stalled decoder does not cause a suppress/allow storm. A
    /// frontend that decodes H.264 itself calls this when its decoder fails.
    ///
    /// A call inside the 2 s window is remembered, not dropped: the pair goes
    /// out at the start of the first [`recv_event`](Self::recv_event) after
    /// the window has passed, as a queued frame acknowledgement does. Any
    /// number of calls inside one window cost that one pair, because the pair
    /// names no surface: its allow half carries one `desktopRect`, the
    /// session's desktop size from (0, 0), so one pair is all the client can
    /// send whichever decoder asked. Whether gnome-remote-desktop answers it
    /// with a keyframe on every surface has not been measured. With a decoder
    /// per monitor the deferral is what matters: a second decoder failing
    /// within 2 s of the first would otherwise wait for a keyframe nobody
    /// asked for, while its frames are all reported and the server keeps
    /// sending deltas.
    ///
    /// The deferral is for a caller that asks once, as the page does when it
    /// restarts a decoder.
    ///
    /// Core has no timer, so the owed pair goes out only when `recv_event` is
    /// next called; a call already waiting for the server does not send it.
    /// The browser calls it again after every event and every input.
    /// `Ok(())` therefore says the pair was sent or is owed, not which.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if either half of the
    /// suppress→allow pair cannot be sent. The request is then not recorded,
    /// so the next call tries again at once.
    pub async fn request_keyframe(&mut self) -> Result<(), RdpError> {
        let now = web_time::Instant::now();
        if let Some(last) = self
            .last_force_refresh
            .as_mut()
            .filter(|last| !last.window_passed(now))
        {
            if !last.owed {
                log::debug!("[client] force refresh deferred: the last went out under 2 s ago");
            }
            last.owed = true;
            return Ok(());
        }
        self.send_force_refresh(now).await
    }

    /// Send the keyframe request made inside the last window, once that
    /// window has passed.
    async fn flush_owed_keyframe(&mut self) -> Result<(), RdpError> {
        let Some(last) = self.last_force_refresh.filter(|last| last.owed) else {
            return Ok(());
        };
        let now = web_time::Instant::now();
        if !last.window_passed(now) {
            return Ok(());
        }
        self.send_force_refresh(now).await
    }

    /// Ask the server for a `width` x `height` desktop (MS-RDPEDISP), at
    /// `scale` if the client knows its display's pixel ratio.
    ///
    /// `scale` is what makes a high-DPI desktop legible rather than merely
    /// large: a browser with four times the pixels asks for a desktop twice
    /// as wide and twice as tall *and* a 200% [`DisplayScale`], and the
    /// server's UI comes back the same apparent size with four times the
    /// detail. `None` declines, which is right for a client that cannot
    /// measure its ratio.
    ///
    /// There is nothing to wait for. If the server honours the request it
    /// reconfigures and sends an RDPGFX ResetGraphics, which arrives from
    /// `recv_event` as [`RdpEvent::Resize`] carrying the size it actually
    /// chose -- which may not be the one asked for. A frontend must draw
    /// what that event says and never what it requested, because those are
    /// two different facts and only one of them is observable.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] when this session cannot make the request at
    /// all: no display control channel (the server never opened one), caps
    /// that have not arrived yet, or a size MS-RDPEDISP or this server
    /// forbids. Otherwise the transport's error. Every one of them is a
    /// reason to show rather than a request that quietly went nowhere.
    pub async fn request_desktop_size(
        &mut self,
        width: u16,
        height: u16,
        scale: Option<DisplayScale>,
    ) -> Result<(), RdpError> {
        let dvc = self.drdynvc_handler.request_desktop_size(
            u32::from(width),
            u32::from(height),
            scale,
        )?;
        let (channel, chunks) = self.display_control_chunks(&dvc)?;
        // A zero pair asks for no scale (MS-RDPEDISP 2.2.2.2.1), not for 100%.
        log::debug!(
            "[client] requesting a {width}x{height} desktop {} (MS-RDPEDISP)",
            scale.map_or_else(
                || "with no scale".to_owned(),
                |s| format!("at scale {}", s.desktop())
            )
        );
        self.send_chunks(channel, &chunks).await
    }

    /// Ask the server for a desktop of several monitors (MS-RDPEDISP
    /// 2.2.2.2), each at its own position and scale, as
    /// [`request_desktop_size`](Self::request_desktop_size) asks for one.
    ///
    /// Exactly one monitor is `primary`, at (0, 0); the others are placed
    /// relative to it. The answer, if the server gives one, is an
    /// [`RdpEvent::Resize`] whose `monitors` say where the server put each
    /// one, and that is the layout to draw.
    ///
    /// # Errors
    ///
    /// As [`request_desktop_size`](Self::request_desktop_size), and a layout
    /// `build_monitor_layout` (`protocol::rdpedisp`)
    /// refuses: not exactly one primary, a primary away from the origin, or
    /// more monitors or area than this server takes.
    pub async fn request_monitor_layout(&mut self, monitors: &[Monitor]) -> Result<(), RdpError> {
        let dvc = self.drdynvc_handler.request_monitor_layout(monitors)?;
        let (channel, chunks) = self.display_control_chunks(&dvc)?;
        for m in monitors {
            log::debug!(
                "[client] requesting a {}x{} monitor at ({}, {}){} {} (MS-RDPEDISP)",
                m.width,
                m.height,
                m.left,
                m.top,
                if m.primary { ", primary," } else { "" },
                m.scale.map_or_else(
                    || "with no scale".to_owned(),
                    |s| format!("at scale {}", s.desktop())
                )
            );
        }
        self.send_chunks(channel, &chunks).await
    }

    /// The drdynvc channel and the static-channel chunks carrying `dvc`.
    fn display_control_chunks(&self, dvc: &[u8]) -> Result<(u16, Vec<Vec<u8>>), RdpError> {
        let channel = self.drdynvc_channel.ok_or_else(|| {
            RdpError::Protocol("no drdynvc channel: this session has no dynamic channels".into())
        })?;
        let chunks = virtual_channel_chunks(dvc, CHANNEL_CHUNK_LENGTH, ShowProtocol::Chunked)
            .ok_or_else(|| RdpError::Protocol("display control PDU is too long".into()))?;
        Ok((channel, chunks))
    }

    /// Send the chunks of one static channel message on `channel`, in order
    /// and back to back (MS-RDPBCGR 3.1.5.2.1), as `virtual_channel_chunks`
    /// cut them.
    async fn send_chunks(&mut self, channel: u16, chunks: &[Vec<u8>]) -> Result<(), RdpError> {
        self.mcs.send_data_chunks(channel, chunks).await
    }

    /// Where this session stands with display control, so a frontend can
    /// tell a request that may still work later from one that never will
    /// before it asks with [`request_desktop_size`](Self::request_desktop_size).
    pub fn display_control(&self) -> DisplayControl {
        if self.drdynvc_channel.is_none() {
            return DisplayControl::NoDynamicChannels;
        }
        self.drdynvc_handler.display_control()
    }

    async fn send_frame_acknowledge(&mut self, frame_id: u32) -> Result<(), RdpError> {
        let mut body = Vec::with_capacity(4);
        write_u32_le(&mut body, frame_id);
        let pdu = build_data_pdu(
            self.share_id,
            self.user_channel,
            PDUTYPE2_FRAME_ACKNOWLEDGE,
            &body,
        );
        log::trace!("[client] FastPath surface frame ack frame_id={}", frame_id);
        self.mcs.send_data(self.io_channel, &pdu).await
    }

    /// Receive the next display event from the server.
    ///
    /// Cancellation: the browser races this future against its input queue
    /// in a `futures_util::select!` and drops it whenever input wins.
    /// That is safe because every protocol state this method needs across a
    /// wait lives in `self`, never on the future's stack: partial PDUs stay in
    /// the TPKT buffer, frame acks in `pending_acks`, undelivered events in
    /// `pending_events`, a deferred keyframe request in `last_force_refresh`,
    /// the reactivation handshake in `awaiting_fontmap` and the clipboard's
    /// channel state in its handler.
    /// The only await that can park is the single `recv_data`:
    /// [`Transport::send`] commits its bytes in its first poll and never
    /// parks (the contract on the trait; both shipped transports queue what
    /// the socket does not take), so a dropped call can neither cut a PDU
    /// short nor skip the sends and state updates behind one. A Demand Active
    /// that arrives after the previous call was dropped is still answered on
    /// the next one.
    ///
    /// One call returns one event. A single message off the wire can produce
    /// several (a resize followed by the frames that need it), so the extras
    /// are queued and handed out by the following calls before any more bytes
    /// are read.
    ///
    /// # Errors
    ///
    /// - [`RdpError::Closed`] when the peer hangs up. This is the ordinary end
    ///   of a read loop, not a fault.
    /// - [`RdpError::Io`] if the transport fails.
    /// - [`RdpError::Protocol`] if the server sends a PDU this crate cannot
    ///   parse, or one that does not belong in the current state.
    ///
    /// Malformed payloads *inside* a channel — a bitmap that does not decode,
    /// an unknown codec, a truncated dynamic-channel PDU — are logged and
    /// skipped rather than returned as errors, so a single bad frame does not
    /// end a session.
    pub async fn recv_event(&mut self) -> Result<RdpEvent, RdpError> {
        let read = self.recv_event_inner().await;
        // The server said why before it hung up (a Set Error Info PDU):
        // the end carries its reason, on this read and every one after.
        read.map_err(|e| e.with_server_reason(self.last_error_info))
    }

    async fn recv_event_inner(&mut self) -> Result<RdpEvent, RdpError> {
        // Flush any frame ACKs that were not sent because the previous recv_event()
        // call was cancelled (input won the frontend's select!) between
        // recv_data() returning and send_frame_acknowledge() completing.
        // Without this, the server stops sending display updates after a few missed ACKs.
        self.flush_pending_acks().await?;
        self.flush_pending_frame_acks().await?;
        self.flush_owed_keyframe().await?;

        loop {
            // Deliver what the previous message produced before reading more
            if let Some(ev) = self.pending_events.pop_front() {
                return Ok(ev);
            }
            if let Some(ev) = self.pending_audio.pop_front() {
                return Ok(RdpEvent::Audio {
                    format: ev.format,
                    data: ev.data,
                });
            }

            let (ch, data) = self.mcs.recv_data().await?;
            // A continuous bandwidth measurement counts every byte the server
            // sends (PROTO-010); the message channel's PDUs are counted where
            // they are read, behind their security header.
            if Some(ch) != self.msg_channel {
                self.autodetect.received(data.len());
            }

            // Core has no timer, so a clipboard request whose answer stopped
            // coming is seen to have expired when the session next reads
            // something, and never before a read: what is waiting to be read
            // may be that answer, which the clipboard's channel looks at
            // before the time (`handle_cliprdr_data`).
            if !self.clipboard.as_ref().is_some_and(|c| c.id == ch) {
                self.tick_clipboard().await?;
            }
            self.tick_program().await?;

            // `McsClient::recv_data` reports a fast-path update under this
            // sentinel because such a PDU carries no MCS framing and so has no
            // channel id of its own; no real channel can collide with it.
            if ch == 0xFFFF {
                log::trace!("[recv_event] FastPath data_len={}", data.len());
                let mut budget = UpdateBudget::new();
                let result = parse_fastpath_updates(&data, &mut self.frag_buf, &mut budget);
                let picture = budget.picture();
                budget.finish();
                self.pending_acks.extend(result.frame_ids.iter().copied());
                self.flush_pending_acks().await?;
                self.handle_orders(result.orders).await?;
                // Everything the PDU carried goes out, bitmaps first and then
                // every pointer in the order sent (CL-3); the loop's top
                // delivers the queue before reading again.
                let bitmaps = result.bitmaps;
                log::trace!("[recv_event] FastPath bitmaps={}", bitmaps.len());
                if !bitmaps.is_empty() {
                    self.pending_events.push_back(RdpEvent::Bitmap(bitmaps));
                }
                // The PDU as the one picture it painted, after its bitmaps.
                self.pending_events.extend(picture.map(RdpEvent::Painted));
                self.pending_events
                    .extend(result.pointers.into_iter().map(RdpEvent::Pointer));
                continue;
            }

            if Some(ch) == self.msg_channel {
                answer_message_channel(
                    &mut self.mcs,
                    &mut self.autodetect,
                    self.network_sink.as_ref(),
                    ch,
                    &data,
                )
                .await?;
                continue;
            }

            // Dispatch rdpsnd static virtual channel data: whether a format
            // is agreed, once its answer has gone out, ahead of any sound.
            if Some(ch) == self.rdpsnd_channel {
                let agreed = self.audio_agreed();
                let event = self.handle_rdpsnd_data(&data).await?;
                self.say_audio_agreed(agreed);
                self.pending_audio.extend(event);
                continue;
            }

            // Device redirection: its initialization, and what the server
            // asks of the printer and the folder.
            if Some(ch) == self.rdpdr_channel {
                self.handle_rdpdr_data(&data).await?;
                continue;
            }

            if self.is_rail(ch) {
                self.handle_rail_data(&data).await?;
                continue;
            }

            if self.clipboard.as_ref().is_some_and(|c| c.id == ch) {
                self.handle_cliprdr_data(&data).await?;
                continue;
            }

            // Dispatch drdynvc static virtual channel data, an audio
            // channel's agreement as on rdpsnd.
            if Some(ch) == self.drdynvc_channel {
                let agreed = self.audio_agreed();
                let (graphics, audio_events, painted) = self.handle_drdynvc_data(&data).await?;
                self.say_audio_agreed(agreed);
                for ev in audio_events {
                    self.pending_audio.push_back(ev);
                }
                self.queue_graphics(graphics, painted);
                continue;
            }

            // Share-control PDUs arrive on the I/O channel and nowhere else;
            // the MCS channel is what says which. Anything else here is data
            // for a static virtual channel this client does not speak, and
            // parsing it as a share-control header lets those bytes steer the
            // session -- one that starts like a Demand Active has us answer
            // with a ConfirmActive burst and adopt its share id. Benignly, it
            // also produced `unhandled pdu_type=0x0000` 87 times in one
            // session against gnome-remote-desktop.
            if ch != self.io_channel {
                log::trace!(
                    "[recv_event] {} bytes on channel {}, which this client does not speak",
                    data.len(),
                    ch
                );
                continue;
            }

            log::trace!("[recv_event] ch={} data_len={}", ch, data.len());

            // One indication may carry several Share Control PDUs, each the
            // length its totalLength says (MS-RDPBCGR 2.2.8.1.1.1.1); the
            // walk reads every one, or the second is lost (inventory
            // 2026-10-17). A redirect ends the session, so the walk too.
            // The indication is one message of the server's, whose lines
            // are each kind's first 16 and one counting the rest, however
            // the walk ends (CLAUDE.md, Logging conventions; R3-03), and
            // whose Update PDUs, as many as fit, decode within one budget,
            // as a fast-path PDU's updates do (BUG-010; Q2-08).
            let mut lines = PerMessage::default();
            let mut budget = UpdateBudget::new();
            let walked = self.walk_io_pdus(&data, &mut lines, &mut budget).await;
            // The indication as the one picture it painted, after the
            // bitmaps its Update PDUs queued.
            self.pending_events
                .extend(budget.picture().map(RdpEvent::Painted));
            budget.finish();
            lines.finish("client");
            if let Some(event) = walked? {
                return Ok(event);
            }
        }
    }

    /// Every Share Control PDU of one I/O channel indication, through
    /// [`handle_io_pdu`](Self::handle_io_pdu) with the indication's count
    /// of lines and decoded-bytes budget, until one ends the walk with an
    /// event (a redirect).
    async fn walk_io_pdus(
        &mut self,
        data: &[u8],
        lines: &mut PerMessage,
        budget: &mut UpdateBudget,
    ) -> Result<Option<RdpEvent>, RdpError> {
        let mut offset = 0;
        while let Some((pdu, next)) = next_share_control_pdu(data, offset) {
            if let Some(event) = self.handle_io_pdu(pdu, lines, budget).await? {
                return Ok(Some(event));
            }
            offset = next;
        }
        Ok(None)
    }

    /// One Share Control PDU of the I/O channel (MS-RDPBCGR 2.2.8.1.1.1.1).
    /// A Demand Active is answered, a Data PDU's bitmap update queued on
    /// `pending_events`, and a Server Redirection returned, since it ends
    /// the session. Anything malformed is logged and skipped: the server's
    /// bytes steer nothing. Its lines go through `lines`, its indication's
    /// count of each kind, and a bitmap update's rects through `budget`,
    /// which every Update PDU of the indication shares.
    async fn handle_io_pdu(
        &mut self,
        pdu: &[u8],
        lines: &mut PerMessage,
        budget: &mut UpdateBudget,
    ) -> Result<Option<RdpEvent>, RdpError> {
        let mut pos = 0;
        let hdr = match ShareControlHeader::parse(pdu, &mut pos) {
            Ok(h) => h,
            Err(e) => {
                log_per_message!(
                    lines,
                    Warn,
                    "unreadable Share Control Header",
                    "[recv_event] ShareControlHeader parse error: {:?}",
                    e
                );
                return Ok(None);
            }
        };

        log::trace!("[recv_event] pdu_type=0x{:04x}", hdr.pdu_type);

        match hdr.pdu_type {
            PDUTYPE_DEACTIVATEALLPDU => {
                // The server re-runs activation instead of dropping the
                // connection and follows up with a new Demand Active, which
                // the arm below answers. Nothing is awaited here, so an
                // input event between the two PDUs cannot lose the handshake.
                log_per_message!(
                    lines,
                    Debug,
                    "Deactivate All",
                    "[recv_event] Deactivate All received, waiting for Demand Active"
                );
            }
            PDUTYPE_DEMANDACTIVEPDU => {
                if self
                    .answer_demand_active(pdu, pos, "recv_event", lines)
                    .await?
                {
                    self.awaiting_fontmap = true;
                }
            }
            PDUTYPE_DATAPDU => {
                let dh = match ShareDataHeader::parse(pdu, &mut pos) {
                    Ok(h) => h,
                    Err(e) => {
                        log_per_message!(
                            lines,
                            Warn,
                            "unreadable Share Data Header",
                            "[recv_event] ShareDataHeader parse error: {:?}",
                            e
                        );
                        return Ok(None);
                    }
                };
                log::trace!("[recv_event] pduType2={}", dh.pdu_type2);
                if self.server_said(dh.pdu_type2, pdu, pos, lines) {
                    return Ok(None);
                }
                if dh.pdu_type2 == PDUTYPE2_FONTMAP && self.awaiting_fontmap {
                    log_per_message!(
                        lines,
                        Debug,
                        "Font Map",
                        "[recv_event] FontMap received: reactivation complete"
                    );
                    self.awaiting_fontmap = false;
                    self.send_suppress_output(lines).await?;
                    return Ok(None);
                }
                if dh.pdu_type2 == PDUTYPE2_SET_ERROR_INFO_PDU {
                    keep_error_info(pdu, pos, &mut self.last_error_info, lines);
                }
                if dh.pdu_type2 == PDUTYPE2_UPDATE && pos + 2 <= pdu.len() {
                    let update_type = u16::from_le_bytes([pdu[pos], pdu[pos + 1]]);
                    pos += 2;
                    log::trace!("[recv_event] update_type=0x{:04x}", update_type);
                    if update_type == UPDATETYPE_BITMAP {
                        let bitmaps = parse_bitmap_update(pdu, &mut pos, budget);
                        log::trace!("[recv_event] slow-path bitmaps={}", bitmaps.len());
                        if !bitmaps.is_empty() {
                            self.pending_events.push_back(RdpEvent::Bitmap(bitmaps));
                        }
                    }
                    // TS_UPDATE_ORDERS_PDU_DATA (MS-RDPEGDI 2.2.2.1): two
                    // octets of padding on each side of numberOrders.
                    if update_type == UPDATETYPE_ORDERS && self.program.is_some() {
                        if let Some((head, orders)) =
                            pdu.get(pos..).and_then(|d| d.split_first_chunk::<6>())
                        {
                            let number = u16::from_le_bytes([head[2], head[3]]);
                            let updates = vec![(number, orders.to_vec())];
                            self.handle_orders(updates).await?;
                        }
                    }
                }
            }
            PDUTYPE_SERVER_REDIR_PKT => match ServerRedirection::parse(&pdu[pos..]) {
                Err(e) => log_per_message!(
                    lines,
                    Warn,
                    "malformed redirection",
                    "[client] malformed server redirection PDU ignored: {e}"
                ),
                Ok(r) if r.is_informational() => log_per_message!(
                    lines,
                    Info,
                    "informational redirection",
                    "[client] informational server redirection ignored (LB_NOREDIRECT) session_id=0x{:08x}",
                    r.session_id
                ),
                Ok(r) => {
                    // The user by its length, as the password: after
                    // grd's handover it is half of a one-time credential
                    // (MS-RDPBCGR 2.2.13.1; CLAUDE.md, Logging conventions).
                    log::info!(
                        "[client] server redirection received: session_id=0x{:08x} flags=0x{:08x} target={:?} user={} chars routing_token={} bytes password={} chars",
                        r.session_id,
                        r.flags,
                        r.target_host(),
                        r.username.as_ref().map_or(0, |u| u.chars().count()),
                        r.load_balance_info.as_ref().map_or(0, Vec::len),
                        r.password.as_ref().map_or(0, |p| p.chars().count())
                    );
                    return Ok(Some(RdpEvent::Redirect(Box::new(r))));
                }
            },
            _ => {
                log_per_message!(
                    lines,
                    Debug,
                    "unhandled share PDU",
                    "[recv_event] unhandled pdu_type=0x{:04x}",
                    hdr.pdu_type
                );
            }
        }
        Ok(None)
    }

    /// The frontend has finished with one H.264 event of RDPGFX frame
    /// `frame_id` ([`H264NalEvent::frame_id`](crate::protocol::rdpgfx::H264NalEvent::frame_id)):
    /// decoded it, or dropped it. With [`LoginOptions::ack_frames_when_decoded`]
    /// a frame of raw H.264 is acknowledged only once every one of its events
    /// has been reported, which is what makes the server wait for a decoder
    /// that is behind (MS-RDPEGFX 2.2.2.13; measured against
    /// gnome-remote-desktop in `docs/design/2026-09-23-frame-acks.md`).
    ///
    /// Report every event, whatever became of it: one never reported leaves
    /// its frame unacknowledged, and the server stops sending. The
    /// acknowledgement goes out at the start of the next
    /// [`recv_event`](Self::recv_event); this call only queues it, so it
    /// cannot be cancelled half-way. A frame that is not waiting is ignored.
    pub fn frame_decoded(&mut self, frame_id: u32) {
        self.pending_frame_acks
            .extend(self.drdynvc_handler.frame_decoded(frame_id));
    }

    /// The pixels of a kept picture an [`RdpEvent::PictureRead`] asked
    /// for, under its ticket: `width` x `height` of them, red first, four
    /// bytes each, or `None` where the decoder gave none (the picture was
    /// dropped, refused or lost with its decoder). Called once for every
    /// such read; the picture's frame was reported with
    /// [`frame_decoded`](Self::frame_decoded) as any picture is.
    ///
    /// Core puts them on what was kept of the picture on its surface, which
    /// it composes itself, and goes on with what waited on the graphics
    /// channel, the command that took from the picture first
    /// (`docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md`):
    /// the bitmaps and events that makes come from the next
    /// [`recv_event`](Self::recv_event) calls, before anything is read, and
    /// a frame's acknowledgement goes out there. Like `frame_decoded`, this
    /// call only queues, so it cannot be cancelled half-way. A ticket that
    /// is not waited for, or pixels of another size than asked, change
    /// nothing but the wait's end.
    pub fn picture_pixels(&mut self, ticket: u32, pixels: Option<&[u8]>) {
        let out = self.drdynvc_handler.picture_pixels(ticket, pixels);
        self.pending_frame_acks.extend(out.outgoing);
        let graphics = GraphicsOut {
            bitmaps: out.bitmaps,
            h264_nals: out.h264_nals,
            steps: out.picture_steps,
            reads: out.picture_reads,
            reset: out.reset,
        };
        self.queue_graphics(graphics, out.painted);
    }

    /// Queue what the graphics channel made as the events a frontend gets,
    /// and take a reset's size as the session's.
    fn queue_graphics(&mut self, graphics: GraphicsOut, painted: crate::bitmap::Painted) {
        if let Some(reset) = &graphics.reset {
            self.width = reset.width;
            self.height = reset.height;
        }
        self.pending_events.extend(queue_drdynvc_events(graphics));
        // The pictures that ended in this message, after its bitmaps.
        if !painted.is_empty() {
            self.pending_events.push_back(RdpEvent::Painted(painted));
        }
    }

    async fn flush_pending_frame_acks(&mut self) -> Result<(), RdpError> {
        let Some(channel) = self.drdynvc_channel else {
            self.pending_frame_acks.clear();
            return Ok(());
        };
        while let Some(dvc) = self.pending_frame_acks.front() {
            if let Some(chunks) =
                virtual_channel_chunks(dvc, CHANNEL_CHUNK_LENGTH, ShowProtocol::Chunked)
            {
                self.send_chunks(channel, &chunks).await?;
            }
            self.pending_frame_acks.pop_front();
        }
        Ok(())
    }

    /// Send every queued RDPGFX frame ack, popping each id only once its ack
    /// has gone out so a cancelled send is retried on the next call.
    async fn flush_pending_acks(&mut self) -> Result<(), RdpError> {
        while let Some(&frame_id) = self.pending_acks.front() {
            self.send_frame_acknowledge(frame_id).await?;
            self.pending_acks.pop_front();
        }
        Ok(())
    }

    /// Whether an audio format is agreed with the server now, on `rdpsnd`
    /// or on an audio dynamic channel open now: whether one of them last
    /// answered with a Client Audio Formats and Version PDU listing a format
    /// (MS-RDPEA 1.3.2.1, 2.2.2.2).
    fn audio_agreed(&self) -> bool {
        self.rdpsnd_handler.agreed() || self.drdynvc_handler.audio_agreed()
    }

    /// Queue [`RdpEvent::AudioAgreed`] when [`audio_agreed`](Self::audio_agreed)
    /// differs from `before`, what it was when the message just handled
    /// arrived on `rdpsnd` or `drdynvc`. Only those two channels' messages
    /// change it (an answer that went out, a dynamic channel closed or opened
    /// again) and each is handled whole with nothing that parks between
    /// `before` and this, so `before` is what the frontend was last told,
    /// and a session starts with none agreed and nothing said.
    fn say_audio_agreed(&mut self, before: bool) {
        let agreed = self.audio_agreed();
        if agreed == before {
            return;
        }
        if agreed {
            log::info!("[client] audio format agreed with the server");
        } else {
            log::info!("[client] no audio format agreed with the server any more");
        }
        self.pending_events.push_back(RdpEvent::AudioAgreed(agreed));
    }

    /// Handle data arriving on the rdpsnd virtual channel.
    /// Reassembles fragmented channel PDUs (MS-RDPBCGR virtual channel fragmentation)
    /// then passes the complete payload to the RDPSND state machine.
    ///
    /// A transport error sending the reply ends the session, as it does on
    /// the I/O channel (CH-25).
    async fn handle_rdpsnd_data(
        &mut self,
        data: &[u8],
    ) -> Result<Option<crate::protocol::rdpsnd::AudioEvent>, RdpError> {
        let pushed = self.rdpsnd_reassembly.push(data);
        // A lost chain is settled before the chunk that ended it is read:
        // a wave awaited is the message lost, not the one that came next.
        if pushed.cut || matches!(pushed.outcome, Outcome::Dropped { .. }) {
            self.rdpsnd_handler.message_lost();
        }
        let Some(assembled) = message_or_drop("rdpsnd", channel::MAX_CHANNEL_MESSAGE_LEN, pushed)
        else {
            return Ok(None);
        };
        let (response, event) = self.rdpsnd_handler.process_data(&assembled);

        if !response.is_empty() {
            let chunks =
                virtual_channel_chunks(&response, CHANNEL_CHUNK_LENGTH, ShowProtocol::Chunked);
            if let (Some(chunks), Some(ch)) = (chunks, self.rdpsnd_channel) {
                self.send_chunks(ch, &chunks).await?;
            }
        }

        Ok(event)
    }

    /// A chunk of the `rdpdr` channel: reassembled, handed to the
    /// initialization (`protocol::rdpdr`), and its answers sent in order. A
    /// message lost in reassembly is dropped with its warning; a transport
    /// error sending an answer ends the session, as on every channel.
    async fn handle_rdpdr_data(&mut self, data: &[u8]) -> Result<(), RdpError> {
        let cap = self.rdpdr_handler.message_cap();
        self.rdpdr_reassembly.set_cap(cap);
        let open = self.rdpdr_reassembly.assembling();
        let pushed = self.rdpdr_reassembly.push(data);
        // A chain that is over without its message is a message lost.
        let ended = open && !self.rdpdr_reassembly.assembling();
        let lost = pushed.cut || matches!(pushed.outcome, Outcome::Dropped { .. });
        let message = message_or_drop(crate::protocol::rdpdr::RDPDR, cap, pushed);
        if lost || (ended && message.is_none()) {
            self.rdpdr_handler.message_lost();
        }
        self.rdpdr_handler.set_unsent(self.rdpdr_outbox.unsent());
        let replies = message.map_or_else(Vec::new, |m| self.rdpdr_handler.process(&m));
        self.send_rdpdr(replies).await
    }

    /// Queue what the devices brought and send `messages` on `rdpdr`, each a
    /// static channel message of its own: at once, but one past a slice, and
    /// whatever comes while one waits, which leave by
    /// [`send_device_slice`](Self::send_device_slice) in the order they came.
    async fn send_rdpdr(&mut self, messages: Vec<Vec<u8>>) -> Result<(), RdpError> {
        self.pending_events.extend(
            self.rdpdr_handler
                .take_events()
                .into_iter()
                .map(RdpEvent::Printer),
        );
        self.pending_events.extend(
            self.rdpdr_handler
                .take_drive_events()
                .into_iter()
                .map(|(drive, event)| RdpEvent::Drive { drive, event }),
        );
        for message in messages {
            if message.len() > DEVICE_SLICE_BYTES || !self.rdpdr_outbox.is_empty() {
                self.rdpdr_outbox.push(message.into());
                continue;
            }
            // Never SHOW_PROTOCOL here: the reason is at `ShowProtocol::Never`.
            let chunks =
                virtual_channel_chunks(&message, CHANNEL_CHUNK_LENGTH, ShowProtocol::Never);
            if let (Some(chunks), Some(ch)) = (chunks, self.rdpdr_channel) {
                self.send_chunks(ch, &chunks).await?;
            }
        }
        Ok(())
    }

    /// Put a printer called `name` in the session, whose jobs come as
    /// [`RdpEvent::Printer`]
    /// (docs/design/2026-12-27-printing-to-this-computer.md). At any time:
    /// before the server is ready for devices it goes with their list. `id`
    /// is the frontend's, a new one each time a printer is shared again.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] when this session's login did not ask for
    /// printing, the server assigned no device channel, or a printer is
    /// shared already; otherwise the transport's.
    pub async fn share_printer(&mut self, id: u32, name: &str) -> Result<(), RdpError> {
        if !self.printing || self.rdpdr_channel.is_none() {
            return Err(RdpError::Protocol(
                "this session has no channel for a printer".into(),
            ));
        }
        let Some(messages) = self.rdpdr_handler.share_printer(id, name) else {
            return Err(RdpError::Protocol("a printer is shared already".into()));
        };
        self.send_rdpdr(messages).await
    }

    /// Take the printer out of the session. A job it was printing fails.
    ///
    /// # Errors
    ///
    /// The transport's.
    pub async fn unshare_printer(&mut self) -> Result<(), RdpError> {
        let messages = self.rdpdr_handler.unshare_printer();
        self.send_rdpdr(messages).await
    }

    /// Put a folder called `name` in the session, read-only, what the
    /// server wants of it coming as [`RdpEvent::Drive`]
    /// (docs/design/2026-12-28-a-folder-of-this-computers.md). At any time,
    /// as [`share_printer`](Self::share_printer). `id` is the frontend's, a
    /// new one each time a folder is shared again: an answer names it, so
    /// that a late one for a folder taken back is nobody's.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] when this session's login did not ask for a
    /// folder, the server assigned no device channel, a folder is shared
    /// already or `id` is the printer's; otherwise the transport's.
    pub async fn share_drive(&mut self, id: u32, name: &str) -> Result<(), RdpError> {
        if !self.folders || self.rdpdr_channel.is_none() {
            return Err(RdpError::Protocol(
                "this session has no channel for a folder".into(),
            ));
        }
        let Some(messages) = self.rdpdr_handler.share_drive(id, name) else {
            return Err(RdpError::Protocol("a folder is shared already".into()));
        };
        self.send_rdpdr(messages).await
    }

    /// The id of the folder in the session, or `None` for none.
    pub fn shared_drive(&self) -> Option<u32> {
        self.rdpdr_handler.drive()
    }

    /// Take the folder out of the session. A read whose answer has not begun
    /// to leave is refused in its place; the rest of one that has goes, since
    /// the channel's next message can only follow it.
    ///
    /// # Errors
    ///
    /// The transport's.
    pub async fn unshare_drive(&mut self, id: u32) -> Result<(), RdpError> {
        if self.rdpdr_handler.drive() != Some(id) {
            return Ok(());
        }
        self.rdpdr_outbox
            .replace_unbegun(|message| crate::protocol::rdpdr::refusal_of(message, id));
        let messages = self.rdpdr_handler.unshare_drive();
        self.send_rdpdr(messages).await
    }

    /// Answer [`DriveAsk::Find`](crate::protocol::drive::DriveAsk::Find)
    /// `ask` of the folder `drive`. An answer nobody waits for any more is
    /// dropped, here and in the other three.
    ///
    /// # Errors
    ///
    /// The transport's.
    pub async fn drive_found(
        &mut self,
        drive: u32,
        ask: u32,
        found: DriveEntry,
    ) -> Result<(), RdpError> {
        let messages = self.rdpdr_handler.drive_found(drive, ask, found);
        self.send_rdpdr(messages).await
    }

    /// Answer [`DriveAsk::List`](crate::protocol::drive::DriveAsk::List)
    /// `ask` of the folder `drive`, in the order to list it.
    ///
    /// # Errors
    ///
    /// The transport's.
    pub async fn drive_listed(
        &mut self,
        drive: u32,
        ask: u32,
        listed: Vec<DriveEntry>,
    ) -> Result<(), RdpError> {
        let messages = self.rdpdr_handler.drive_listed(drive, ask, listed);
        self.send_rdpdr(messages).await
    }

    /// Answer [`DriveAsk::Read`](crate::protocol::drive::DriveAsk::Read)
    /// `ask` of the folder `drive` with every byte it asked for: any other
    /// number of them is refused as a file that changed. One past a slice
    /// waits, and leaves by [`send_device_slice`](Self::send_device_slice).
    ///
    /// # Errors
    ///
    /// The transport's.
    pub async fn drive_read(&mut self, drive: u32, ask: u32, read: &[u8]) -> Result<(), RdpError> {
        let messages = self.rdpdr_handler.drive_read(drive, ask, read);
        self.send_rdpdr(messages).await
    }

    /// Say why `ask` of the folder `drive`, whatever it asked, has no
    /// answer.
    ///
    /// # Errors
    ///
    /// The transport's.
    pub async fn drive_failed(
        &mut self,
        drive: u32,
        ask: u32,
        why: DriveFailure,
    ) -> Result<(), RdpError> {
        let messages = self.rdpdr_handler.drive_failed(drive, ask, why);
        self.send_rdpdr(messages).await
    }

    /// How many slices of the device channel's messages wait to leave: 0
    /// until [`drive_read`](Self::drive_read) is given more than one holds.
    /// While it is not 0 the frontend owes
    /// [`send_device_slice`](Self::send_device_slice) calls, as far apart as
    /// what else the connection carries needs.
    pub fn device_slices_waiting(&self) -> usize {
        self.rdpdr_outbox.slices()
    }

    /// Send the next slice of the device channel's waiting messages, as
    /// [`send_clipboard_slice`](Self::send_clipboard_slice) the clipboard's.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the slice.
    pub async fn send_device_slice(&mut self) -> Result<(), RdpError> {
        // Never SHOW_PROTOCOL here: the reason is at `ShowProtocol::Never`.
        let chunks = self.rdpdr_outbox.next_slice(ShowProtocol::Never);
        match (chunks, self.rdpdr_channel) {
            (Some(chunks), Some(channel)) => self.send_chunks(channel, &chunks).await,
            _ => Ok(()),
        }
    }

    /// Handle data arriving on the drdynvc virtual channel.
    /// Reassembles fragmented channel PDUs then passes the complete payload
    /// to the DrdynvcHandler, returns any decoded bitmaps and audio events.
    ///
    /// A transport error sending a reply ends the session, as it does on
    /// the I/O channel (CH-25), and so does a graphics payload whose ZGFX
    /// stream is lost (`zgfx::STREAM_LOST`, DEC-REQ-004): no later picture
    /// could be decoded as the server sent it.
    async fn handle_drdynvc_data(
        &mut self,
        data: &[u8],
    ) -> Result<
        (
            GraphicsOut,
            Vec<crate::protocol::rdpsnd::AudioEvent>,
            crate::bitmap::Painted,
        ),
        RdpError,
    > {
        let pushed = self.drdynvc_reassembly.push(data);
        // A lost chain is settled before the chunk that ended it is read, as
        // on rdpsnd: it may have carried a graphics payload, which ZGFX's
        // history then lacks, so with a graphics channel open the session
        // ends here (DEC-REQ-004).
        if pushed.cut || matches!(pushed.outcome, Outcome::Dropped { .. }) {
            self.drdynvc_handler.static_message_lost()?;
        }
        let Some(assembled) = message_or_drop("drdynvc", channel::MAX_CHANNEL_MESSAGE_LEN, pushed)
        else {
            return Ok((
                GraphicsOut::default(),
                vec![],
                crate::bitmap::Painted::default(),
            ));
        };
        let mut out = self.drdynvc_handler.process(&assembled)?;
        self.queue_device_events(&mut out);

        // Send any outgoing DRDYNVC PDUs (CAPS response, FRAME_ACK, audio replies, etc.)
        for resp in out.outgoing {
            let chunks = virtual_channel_chunks(&resp, CHANNEL_CHUNK_LENGTH, ShowProtocol::Chunked);
            if let (Some(chunks), Some(ch)) = (chunks, self.drdynvc_channel) {
                self.send_chunks(ch, &chunks).await?;
            }
        }

        Ok((
            GraphicsOut {
                bitmaps: out.bitmaps,
                h264_nals: out.h264_nals,
                steps: out.picture_steps,
                reads: out.picture_reads,
                reset: out.reset,
            },
            out.audio,
            out.painted,
        ))
    }

    /// Queue what the devices' channels told the frontend
    /// (docs/design/2026-12-03-camera-microphone-and-usb.md), in the order
    /// each channel said it, as [`RdpEvent::Camera`], [`RdpEvent::Microphone`]
    /// and [`RdpEvent::Usb`].
    fn queue_device_events(&mut self, out: &mut crate::protocol::drdynvc::DvcOutput) {
        self.pending_events
            .extend(out.camera.drain(..).map(RdpEvent::Camera));
        self.pending_events
            .extend(out.microphone.drain(..).map(RdpEvent::Microphone));
        self.pending_events
            .extend(out.usb.drain(..).map(RdpEvent::Usb));
    }

    /// Send what a device call made on `drdynvc` and queue what it told the
    /// frontend. Every DVC PDU is a static channel message of its own
    /// (MS-RDPEDYC 3.1.5.1), and they go in one send, gathered into whole
    /// TPKT frames as a static message's chunks are (`Tpkt::send_all`), so a
    /// camera's keyframe of a hundred kilobytes is a few sends, not one a
    /// DVC PDU, and nothing of the session's comes between its PDUs.
    async fn send_device_output(
        &mut self,
        mut out: crate::protocol::drdynvc::DvcOutput,
    ) -> Result<(), RdpError> {
        self.queue_device_events(&mut out);
        if out.outgoing.is_empty() {
            return Ok(());
        }
        let Some(channel) = self.drdynvc_channel else {
            return Ok(());
        };
        let mut chunks = Vec::new();
        for pdu in &out.outgoing {
            if let Some(cut) =
                virtual_channel_chunks(pdu, CHANNEL_CHUNK_LENGTH, ShowProtocol::Chunked)
            {
                chunks.extend(cut);
            }
        }
        self.send_chunks(channel, &chunks).await
    }

    /// Announce a camera the person shares, under an id the frontend chose,
    /// offering `media_types` (MS-RDPECAM's Device Added Notification).
    /// The server then opens the camera's channel and asks core, not the
    /// frontend, what the camera offers; what needs the camera comes back
    /// as [`RdpEvent::Camera`] (a stream started, a sample wanted).
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] when this session takes no camera, the server
    /// has not opened its camera channel, the id is shared already, or the
    /// name or media types cannot be carried; otherwise the transport's.
    pub async fn add_camera(
        &mut self,
        camera: crate::protocol::rdpecam::CameraId,
        name: &str,
        media_types: &[crate::protocol::rdpecam::MediaType],
    ) -> Result<(), RdpError> {
        let out = self.drdynvc_handler.add_camera(camera, name, media_types)?;
        self.send_device_output(out).await
    }

    /// The person stopped sharing a camera (Device Removed Notification).
    ///
    /// # Errors
    ///
    /// The transport's.
    pub async fn remove_camera(
        &mut self,
        camera: crate::protocol::rdpecam::CameraId,
    ) -> Result<(), RdpError> {
        let out = self.drdynvc_handler.remove_camera(camera);
        self.send_device_output(out).await
    }

    /// One access unit for the sample an [`RdpEvent::Camera`] asked for
    /// (MS-RDPECAM's Sample Response). Its bytes are the person's camera
    /// picture: nothing logs them.
    ///
    /// # Errors
    ///
    /// The transport's.
    pub async fn camera_sample(
        &mut self,
        camera: crate::protocol::rdpecam::CameraId,
        stream: u8,
        bytes: &[u8],
    ) -> Result<(), RdpError> {
        let out = self.drdynvc_handler.camera_sample(camera, stream, bytes);
        self.send_device_output(out).await
    }

    /// No sample could be made for what the server asked (Sample Error
    /// Response).
    ///
    /// # Errors
    ///
    /// The transport's.
    pub async fn camera_sample_failed(
        &mut self,
        camera: crate::protocol::rdpecam::CameraId,
        stream: u8,
    ) -> Result<(), RdpError> {
        let out = self.drdynvc_handler.camera_sample_failed(camera, stream);
        self.send_device_output(out).await
    }

    /// One packet of the microphone in the format the server opened
    /// (MS-RDPEAI's Incoming Data and Data PDUs), silence while the person
    /// has not shared it. Nothing while the server does not record. Its
    /// bytes are the person's: nothing logs them.
    ///
    /// # Errors
    ///
    /// The transport's.
    pub async fn microphone_data(&mut self, bytes: &[u8]) -> Result<(), RdpError> {
        let out = self.drdynvc_handler.microphone_data(bytes);
        self.send_device_output(out).await
    }

    /// Share a USB device under an id the frontend chose (MS-RDPEUSB's
    /// ADD_VIRTUAL_CHANNEL now, its ADD_DEVICE on the channel the server
    /// opens for it). What needs the device comes back as
    /// [`RdpEvent::Usb`] requests, answered with
    /// [`usb_complete`](Self::usb_complete).
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] when this session takes no USB device, the
    /// server has not opened its USB channel, the id is shared already, or
    /// the descriptors cannot be read; otherwise the transport's.
    pub async fn usb_add(
        &mut self,
        device: crate::protocol::rdpeusb::UsbId,
        info: &crate::protocol::rdpeusb::UsbDeviceInfo,
    ) -> Result<(), RdpError> {
        let out = self.drdynvc_handler.usb_add(device, info)?;
        self.send_device_output(out).await
    }

    /// The person stopped sharing a USB device.
    ///
    /// # Errors
    ///
    /// The transport's.
    pub async fn usb_remove(
        &mut self,
        device: crate::protocol::rdpeusb::UsbId,
    ) -> Result<(), RdpError> {
        let out = self.drdynvc_handler.usb_remove(device);
        self.send_device_output(out).await
    }

    /// The frontend's answer to a USB request an [`RdpEvent::Usb`] asked for.
    /// A transfer's bytes are the person's: nothing logs them.
    ///
    /// # Errors
    ///
    /// The transport's.
    pub async fn usb_complete(
        &mut self,
        device: crate::protocol::rdpeusb::UsbId,
        request: u32,
        completion: &crate::protocol::rdpeusb::UsbCompletion,
    ) -> Result<(), RdpError> {
        let out = self
            .drdynvc_handler
            .usb_complete(device, request, completion);
        self.send_device_output(out).await
    }

    /// Offer `text`, the local clipboard's, to the remote (MS-RDPECLIP
    /// 3.1.4.1): a Format List of one entry, CF_UNICODETEXT, and the text
    /// kept to answer the server's request for it.
    ///
    /// **Offering is sending**: gnome-remote-desktop fetches an offered text
    /// as soon as the list arrives, not at a paste, so offer only what the
    /// user meant to hand the remote session. The text goes as it is; only
    /// the remote's text is cleaned of control characters.
    ///
    /// What became of the offer is the [`ClipboardOffer`], and a refusal is
    /// one of those, never an error, so a frontend's `?` on it cannot end a
    /// session: [`NoChannel`](ClipboardOffer::NoChannel) for a session that
    /// did not name the channel or was given none, `NotShared` when the
    /// direction keeps text here, `NotReady` before the server's Monitor
    /// Ready (the offer is not kept), `Empty`, `TooLarge` past
    /// [`MAX_CLIPBOARD_TEXT_BYTES`](crate::protocol::cliprdr::MAX_CLIPBOARD_TEXT_BYTES),
    /// `AlreadyThere` for the text last delivered from the remote while
    /// the remote clipboard still holds it, or within
    /// `ECHO_WINDOW` (`protocol::cliprdr`) of its
    /// delivery, when the offer is the frontend's own write coming back.
    /// A text handed over whole is never
    /// [`StillOffered`](ClipboardOffer::StillOffered): it is a copy made
    /// here, which makes the remote clipboard ours anew, so its list goes
    /// even when this client's offer holds that very text; a paste that may
    /// find it there is offered in pieces compared with the text held
    /// ([`share_clipboard_pieces`](Self::share_clipboard_pieces)).
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the Format List.
    pub async fn share_clipboard_text(
        &mut self,
        text: &ClipboardText,
    ) -> Result<ClipboardOffer, RdpError> {
        let now = self.now();
        let Some(clipboard) = self.clipboard.as_mut() else {
            return Ok(ClipboardOffer::NoChannel);
        };
        let (outcome, out) = clipboard.handler.offer(text, now);
        self.clipboard_offer_output(out).await?;
        Ok(outcome)
    }

    /// [`share_clipboard_text`](Self::share_clipboard_text) for a text
    /// handed over a piece at a time ([`ClipboardTextPieces`]), which is how
    /// a frontend with one thread offers a large one: counted and encoded as
    /// its pieces came, a turn of the frontend's each, so that this call
    /// only compares it and sends its Format List
    /// (docs/design/2026-11-23-a-paste-in-slices.md, 12). The outcomes and
    /// the rules are the text's, `TooLarge` also for pieces made with a cap
    /// of their own that they passed, and
    /// [`StillOffered`](ClipboardOffer::StillOffered) for pieces compared as
    /// they came with the offer still held
    /// ([`ClipboardTextPieces::compare_with`] with
    /// [`clipboard_text_offered`](Self::clipboard_text_offered)) and found
    /// to be its text: nothing is sent, and an answer under way is left as
    /// it is (docs/design/2026-12-11-an-offer-sent-once.md). A frontend
    /// compares only a paste that may find the remote clipboard holding its
    /// text from us already, the browser's in Chrome's automatic mode;
    /// pieces never compared are a new offer, whatever they hold.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the Format List.
    pub async fn share_clipboard_pieces(
        &mut self,
        text: ClipboardTextPieces,
    ) -> Result<ClipboardOffer, RdpError> {
        let now = self.now();
        let Some(clipboard) = self.clipboard.as_mut() else {
            return Ok(ClipboardOffer::NoChannel);
        };
        let (outcome, out) = clipboard.handler.offer_pieces(text, now);
        self.clipboard_offer_output(out).await?;
        Ok(outcome)
    }

    /// Empty the remote clipboard
    /// (docs/design/2026-10-24-file-transfer-settings.md, 4): an offer of the
    /// empty text, a Format List of CF_UNICODETEXT alone (MS-RDPECLIP
    /// 2.2.3.1) whose request is answered with its closing NUL alone
    /// (2.2.5.2), so a paste on the remote desktop inserts nothing. An empty
    /// Format List would not do: gnome-remote-desktop 51 sets its selection
    /// only for a list that names a format, so the remote copy would stay.
    ///
    /// Its own call, since [`share_clipboard_text`](Self::share_clipboard_text)
    /// refuses an empty text as `Empty`, so that a frontend cannot clear by
    /// accident. Otherwise it is an offer like any other: it replaces what
    /// this client offered, a text, an image or files, failing every range
    /// request of those files still awaiting its answer; it drops the file
    /// list last delivered from the remote; the text or image last
    /// delivered may be offered again after it, as after any offer; and the
    /// server's answer to its list is reported as
    /// [`ClipboardEvent::OfferAnswered`](crate::ClipboardEvent::OfferAnswered).
    /// The outcomes are an offer's where they apply: `Sent`,
    /// [`NoChannel`](ClipboardOffer::NoChannel), `NotShared` when the
    /// direction keeps data here, and `NotReady` before the server's
    /// Monitor Ready.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the Format List.
    pub async fn clear_clipboard(&mut self) -> Result<ClipboardOffer, RdpError> {
        let now = self.now();
        let Some(clipboard) = self.clipboard.as_mut() else {
            return Ok(ClipboardOffer::NoChannel);
        };
        let (outcome, out) = clipboard.handler.clear(now);
        self.clipboard_offer_output(out).await?;
        Ok(outcome)
    }

    /// Offer `image`, the local clipboard's, to the remote (MS-RDPECLIP
    /// 3.1.4.1), in a session whose login asked for images
    /// ([`LoginOptions::clipboard_images`]): a Format List of three entries,
    /// `image/png` and `PNG` for the PNG and CF_DIB for the pixels, and the
    /// image kept to answer the server's request for any of them
    /// (docs/design/2026-10-17-clipboard-images.md).
    ///
    /// The outcomes are the text's ([`share_clipboard_text`](Self::share_clipboard_text)),
    /// with `NotShared` also for a login that did not ask for images,
    /// `TooLarge` past
    /// [`MAX_CLIPBOARD_IMAGE_BYTES`](crate::protocol::cliprdr::MAX_CLIPBOARD_IMAGE_BYTES)
    /// by the larger of the PNG and the CF_DIB it would build, `Empty` for an
    /// empty PNG, `AlreadyThere` for the image last delivered from the
    /// remote, by its PNG's bytes or its pixels, and `StillOffered` for an
    /// image the frontend marked as offered again
    /// ([`ClipboardImageOffer::offered_again`]) that this client's offer
    /// still holds, its PNG, pixels and pasted file the same.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the Format List.
    pub async fn share_clipboard_image(
        &mut self,
        image: ClipboardImageOffer,
    ) -> Result<ClipboardOffer, RdpError> {
        let now = self.now();
        let Some(clipboard) = self.clipboard.as_mut() else {
            return Ok(ClipboardOffer::NoChannel);
        };
        let (outcome, out) = clipboard.handler.offer_image(image, now);
        self.clipboard_offer_output(out).await?;
        Ok(outcome)
    }

    /// Offer `files`, this computer's, to the remote (MS-RDPECLIP 3.1.4.1),
    /// in a session whose login asked for files
    /// ([`LoginOptions::clipboard_files`]): a Format List of one entry, the
    /// file list, kept to answer the server's request for it and for each
    /// file's size; each request for a range of a file comes back as
    /// [`ClipboardEvent::FileRangeRequested`](crate::ClipboardEvent::FileRangeRequested), which the frontend answers with
    /// [`file_range`](Self::file_range) or
    /// [`file_range_failed`](Self::file_range_failed)
    /// (docs/design/2026-10-22-files-through-the-clipboard.md, 6). A server
    /// whose clipboard starts over, sending Monitor Ready again, has the
    /// offer and the requests waiting on the frontend forgotten, reported as
    /// [`ClipboardEvent::OfferDropped`](crate::ClipboardEvent::OfferDropped).
    ///
    /// The outcomes are the text's but `Empty`, `TooLarge` and
    /// `AlreadyThere`, which an offer [`ClipboardFileOffer::new`] built
    /// cannot be; `NotShared` also for a login that did not ask for files.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the Format List.
    pub async fn share_clipboard_files(
        &mut self,
        files: ClipboardFileOffer,
    ) -> Result<ClipboardOffer, RdpError> {
        let now = self.now();
        let Some(clipboard) = self.clipboard.as_mut() else {
            return Ok(ClipboardOffer::NoChannel);
        };
        let (outcome, out) = clipboard.handler.offer_files(files, now);
        self.clipboard_offer_output(out).await?;
        Ok(outcome)
    }

    /// Ask the remote for `len` bytes from `offset` of entry `index` of the
    /// file list last delivered ([`ClipboardEvent::RemoteFiles`](crate::ClipboardEvent::RemoteFiles)), at most
    /// [`MAX_FILE_RANGE_BYTES`](crate::protocol::cliprdr::MAX_FILE_RANGE_BYTES)
    /// and within the file's size: one File Contents Request, one at a time,
    /// answered as [`ClipboardEvent::FileData`](crate::ClipboardEvent::FileData) or
    /// [`ClipboardEvent::FileFailed`](crate::ClipboardEvent::FileFailed) under the stream id
    /// [`FileFetch::Sent`] names (docs/design/2026-10-22-files-through-the-clipboard.md, 5).
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the request.
    pub async fn fetch_file_range(
        &mut self,
        index: usize,
        offset: u64,
        len: u32,
    ) -> Result<FileFetch, RdpError> {
        let now = self.now();
        let Some(clipboard) = self.clipboard.as_mut() else {
            return Ok(FileFetch::NoChannel);
        };
        let (outcome, out) = clipboard.handler.fetch_file_range(index, offset, len, now);
        self.clipboard_output(out).await?;
        Ok(outcome)
    }

    /// Ask the remote for the size of entry `index`, for an entry whose
    /// descriptor gave none, answered as [`ClipboardEvent::FileSize`](crate::ClipboardEvent::FileSize) or
    /// [`ClipboardEvent::FileFailed`](crate::ClipboardEvent::FileFailed).
    ///
    /// # Errors
    ///
    /// As [`fetch_file_range`](Self::fetch_file_range).
    pub async fn fetch_file_size(&mut self, index: usize) -> Result<FileFetch, RdpError> {
        let now = self.now();
        let Some(clipboard) = self.clipboard.as_mut() else {
            return Ok(FileFetch::NoChannel);
        };
        let (outcome, out) = clipboard.handler.fetch_file_size(index, now);
        self.clipboard_output(out).await?;
        Ok(outcome)
    }

    /// Answer the server's request `stream_id` for a range of an offered
    /// file ([`ClipboardEvent::FileRangeRequested`](crate::ClipboardEvent::FileRangeRequested)) with `bytes`: at most
    /// what it asked for, fewer at the file's end. An answer for a request
    /// no longer waiting sends nothing.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the response.
    pub async fn file_range(&mut self, stream_id: u32, bytes: Vec<u8>) -> Result<(), RdpError> {
        let now = self.now();
        let Some(clipboard) = self.clipboard.as_mut() else {
            return Ok(());
        };
        let out = clipboard
            .handler
            .file_range(stream_id, ClipboardBytes::from(bytes), now);
        self.clipboard_output(out).await
    }

    /// Tell the server its request `stream_id` for a range cannot be
    /// answered (3.1.5.4.7's FAIL).
    ///
    /// # Errors
    ///
    /// As [`file_range`](Self::file_range).
    pub async fn file_range_failed(&mut self, stream_id: u32) -> Result<(), RdpError> {
        let now = self.now();
        let Some(clipboard) = self.clipboard.as_mut() else {
            return Ok(());
        };
        let out = clipboard.handler.file_range_failed(stream_id, now);
        self.clipboard_output(out).await
    }

    /// Which way clipboard text may cross from now on, mid-session.
    ///
    /// No PDU carries it: it is a filter this client applies, as FreeRDP's
    /// `/clipboard:direction-to` is. Turned away from the remote, the text
    /// last offered is forgotten, so the server's next request for it gets
    /// FAIL; turned away from this computer, an answer already asked for is
    /// dropped when it comes, and lists that came meanwhile are not fetched
    /// afterwards, which would write the remote's older clipboard over the
    /// local one.
    ///
    /// `false`, and nothing changed, when the session has no clipboard
    /// channel: whether it has one was settled at login, by
    /// [`LoginOptions::clipboard`], and a direction cannot open it.
    #[must_use]
    pub fn set_clipboard_direction(&mut self, direction: ClipboardDirection) -> bool {
        let Some(clipboard) = self.clipboard.as_mut() else {
            return false;
        };
        clipboard.handler.set_direction(direction);
        true
    }

    /// Which control characters remote text loses from now on, mid-session:
    /// the next text delivered is cleaned under `controls`, an answer
    /// already asked for included, and nothing already delivered changes.
    /// No PDU carries it.
    ///
    /// `false`, and nothing changed, when the session has no clipboard
    /// channel.
    #[must_use]
    pub fn set_clipboard_controls(&mut self, controls: ClipboardControls) -> bool {
        let Some(clipboard) = self.clipboard.as_mut() else {
            return false;
        };
        clipboard.handler.set_controls(controls);
        true
    }

    /// Change the largest text that crosses either way, in bytes as
    /// CF_UNICODETEXT carries it, held to
    /// [`MAX_CLIPBOARD_TEXT_BYTES`](crate::MAX_CLIPBOARD_TEXT_BYTES): the
    /// next offer is measured against it, and the next text delivered, an
    /// answer already asked for included. No PDU carries it, and nothing
    /// already offered or delivered changes.
    ///
    /// `false`, and nothing changed, when the session has no clipboard
    /// channel.
    #[must_use]
    pub fn set_clipboard_text_limit(&mut self, bytes: usize) -> bool {
        let Some(clipboard) = self.clipboard.as_mut() else {
            return false;
        };
        clipboard.handler.set_text_limit(bytes);
        true
    }

    /// The largest text that crosses either way in this session, in bytes
    /// as CF_UNICODETEXT carries it; `None` for a session with no clipboard
    /// channel.
    #[must_use]
    pub fn clipboard_text_limit(&self) -> Option<usize> {
        self.clipboard
            .as_ref()
            .map(|clipboard| clipboard.handler.text_limit())
    }

    /// What the server concluded of the network in its latest Network
    /// Characteristics Result (MS-RDPBCGR 2.2.14.1.5), or `None` before
    /// its first, which a server that runs no auto-detection never sends.
    /// The browser's Automatic typing reads its average round trip
    /// (docs/design/2026-11-04-typing-modes.md).
    #[must_use]
    pub fn network(&self) -> Option<autodetect::NetworkCharacteristics> {
        self.autodetect.network()
    }

    /// How many Network Characteristics Results the server has sent this
    /// login, so a fresh one is told from the last
    /// ([`AutoDetect::network_results`](autodetect::AutoDetect::network_results)).
    #[must_use]
    pub fn network_results(&self) -> u64 {
        self.autodetect.network_results()
    }

    /// How many RTT Measure Requests the server has sent this login
    /// ([`AutoDetect::rtt_requests`](autodetect::AutoDetect::rtt_requests)).
    #[must_use]
    pub fn rtt_requests(&self) -> u64 {
        self.autodetect.rtt_requests()
    }

    /// Hand every message of the graphics channel to `tap` before it is
    /// decoded (`DrdynvcHandler::set_graphics_tap`). A harness's, never a
    /// frontend's: the `testing` feature alone has it.
    #[cfg(any(test, feature = "testing"))]
    pub fn tap_graphics(&mut self, tap: crate::protocol::drdynvc::GraphicsTap) {
        self.drdynvc_handler.set_graphics_tap(tap);
    }

    /// Whether the graphics channel has a frame open: begun and not yet
    /// ended (`RdpgfxHandler::frame_open`). A harness's, never a
    /// frontend's: the test suite's replay stops a session only where
    /// this is false, since a picture is whole only between frames.
    #[cfg(any(test, feature = "testing"))]
    pub fn graphics_frame_open(&self) -> bool {
        self.drdynvc_handler.graphics_frame_open()
    }

    /// Whether this session has the clipboard channel: its login asked for
    /// it ([`LoginOptions::clipboard`]) and the server gave it an id login
    /// took (MS-RDPBCGR 2.2.1.4.4). Asking is not having: a server may
    /// assign no `cliprdr` id, and login takes one another channel of the
    /// session already has, or the fast-path marker, as none, so a frontend
    /// that shows the clipboard as shared reads this rather than what it
    /// asked for. Settled at login; a direction or a mode cannot change it.
    #[must_use]
    pub fn has_clipboard(&self) -> bool {
        self.clipboard.is_some()
    }

    /// The frontend's clock, read now; `None` without one.
    fn now(&self) -> Option<std::time::Duration> {
        self.clock.as_ref().map(|clock| clock())
    }

    /// One chunk on the `cliprdr` channel: put back together with the rest of
    /// its message, and whatever became of it handed to the handler, a chain
    /// lost on the way included, since the handler may be waiting on it for
    /// an answer, and a chunk that completed nothing too, since the wait for
    /// that answer is measured from the last thing the channel delivered.
    async fn handle_cliprdr_data(&mut self, data: &[u8]) -> Result<(), RdpError> {
        let now = self.now();
        let Some(clipboard) = self.clipboard.as_mut() else {
            return Ok(());
        };
        // The cap follows what the channel awaits, by the rule
        // `CliprdrHandler::expected_cap` states.
        clipboard
            .reassembly
            .set_cap(clipboard.handler.expected_cap());
        let pushed = clipboard.reassembly.push(data);
        // The lost chain came before the chunk that ended it, so it is
        // settled first, knowing whether that chunk began something, which
        // then came before any request the loss sends.
        let lost = if pushed.cut {
            let began =
                !matches!(pushed.outcome, Outcome::Partial) || clipboard.reassembly.assembling();
            clipboard.handler.on_cut(now, began)
        } else {
            ClipboardOutput::default()
        };
        let read = match pushed.outcome {
            Outcome::Message(message) => clipboard.handler.on_message(message, now),
            Outcome::Dropped { announced, lead } => clipboard.handler.on_dropped(
                usize::try_from(announced).unwrap_or(usize::MAX),
                lead,
                now,
            ),
            Outcome::Partial => clipboard.handler.on_chunk(now),
        };
        self.clipboard_output(lost).await?;
        self.clipboard_output(read).await
    }

    /// Let the clipboard's handler see the time after a read on another
    /// channel: a request with nothing on its own for
    /// `CLIPBOARD_REQUEST_TIMEOUT` is abandoned here.
    async fn tick_clipboard(&mut self) -> Result<(), RdpError> {
        let now = self.now();
        let Some(clipboard) = self.clipboard.as_mut() else {
            return Ok(());
        };
        let out = clipboard.handler.tick(now);
        self.clipboard_output(out).await
    }

    /// A key or button event went out: the user's copy intent, which is what
    /// makes the server's next Format List worth fetching (decision 8 of
    /// docs/design/2026-09-28-clipboard.md).
    async fn clipboard_input(&mut self) -> Result<(), RdpError> {
        let now = self.now();
        let Some(clipboard) = self.clipboard.as_mut() else {
            return Ok(());
        };
        let out = clipboard.handler.on_input(now);
        self.clipboard_output(out).await
    }

    /// What one call into the clipboard's handler came to: its events queued
    /// for `recv_event` to hand out, and its messages sent on the channel at
    /// once, each through the one chunker. SHOW_PROTOCOL goes on every chunk,
    /// a message's single one included, as FreeRDP's client sends it for a
    /// channel whose options carry it (`libfreerdp/core/channels.c`); a
    /// third-party report has a Windows host ignore cliprdr PDUs without it.
    ///
    /// For a frontend that asked for slices
    /// ([`LoginOptions::clipboard_in_slices`]) a message past one slice
    /// waits in the channel's [`Outbox`] instead, and so does every message
    /// made while one waits, since a channel's messages may not share their
    /// chunks' order (MS-RDPBCGR 3.1.5.2.1).
    ///
    /// # The workaround for gnome-remote-desktop's four seconds
    ///
    /// For a login that set [`LoginOptions::clipboard_end_held`], two rules
    /// are applied here, both of
    /// docs/design/2026-11-24-a-text-that-arrives-late.md and neither a
    /// rule of RDP's. gnome-remote-desktop drops an answer that completes
    /// more than four seconds after its Format Data Request and asks again
    /// when the application pastes; an answer names no request (MS-RDPECLIP
    /// 2.2.5.2), so it takes the next one to complete for whichever request
    /// is current.
    ///
    /// - A text's or an image's answer past one slice waits as one whose
    ///   last chunk is held back ([`Outbox::push_answer`]), for the frontend
    ///   to let go ([`send_clipboard_end`](Self::send_clipboard_end)).
    /// - **A request that comes while the answer to one for the same format
    ///   is under way gets no answer of its own**: the one under way is it,
    ///   and a held end goes at once. For the same format alone: a request
    ///   for another gets its own answer, behind the end. This departs from MS-RDPECLIP's one response a
    ///   request, and is stated as that: a server that asks again before it
    ///   has its answer has stopped waiting for the first request, as
    ///   gnome-remote-desktop has, and a second answer would upload the
    ///   text again for nothing.
    ///
    /// Whatever else the channel has to send first sends a held end, a
    /// channel's messages leaving in order.
    async fn clipboard_output(&mut self, out: ClipboardOutput) -> Result<(), RdpError> {
        self.pending_events
            .extend(out.events.into_iter().map(RdpEvent::Clipboard));
        let asked = self.now();
        for (index, message) in out.messages.into_iter().enumerate() {
            let answer = out.answer.filter(|answer| answer.message == index);
            // The two rules of the workaround, before the message is
            // placed: what it finds held, and whether it is sent at all.
            let (end_goes, sent_already) = match self
                .clipboard
                .as_mut()
                .and_then(|clipboard| clipboard.outbox.as_mut())
            {
                Some(outbox) => {
                    let held = outbox.end_held().is_some();
                    let asked_again =
                        answer.is_some_and(|answer| outbox.answer_waits(answer.format));
                    if held || asked_again {
                        outbox.let_end_go();
                    }
                    (held, asked_again)
                }
                None => (false, false),
            };
            if end_goes {
                self.send_clipboard_slice().await?;
            }
            if sent_already {
                log::debug!(
                    "[cliprdr] the server asked again before it had its answer: \
                     the answer under way is this request's, and no second one is sent \
                     (the workaround for gnome-remote-desktop's 4 s wait)"
                );
                continue;
            }
            let Some(clipboard) = self.clipboard.as_mut() else {
                return Ok(());
            };
            let channel = clipboard.id;
            let hold_end = answer.filter(|_| clipboard.end_held && message.len() > SLICE_BYTES);
            if let Some(outbox) = clipboard.outbox.as_mut() {
                if !outbox.is_empty() || message.len() > SLICE_BYTES {
                    log::trace!("[cliprdr] {} bytes wait to leave in slices", message.len());
                    // Said once, when the first starts to wait: it brings
                    // the frontend out of `recv_event` to send them.
                    if outbox.is_empty() {
                        self.pending_events
                            .push_back(RdpEvent::Clipboard(crate::ClipboardEvent::SlicesWaiting));
                    }
                    match hold_end {
                        Some(answer) => {
                            outbox.push_answer(message, answer.format, asked, answer.early);
                        }
                        None => outbox.push(message),
                    }
                    continue;
                }
            }
            if let Some(chunks) = virtual_channel_chunks(
                message.as_slice(),
                CHANNEL_CHUNK_LENGTH,
                ShowProtocol::Always,
            ) {
                log::trace!(
                    "[cliprdr] {} bytes sent in {} chunks",
                    message.len(),
                    chunks.len()
                );
                self.send_chunks(channel, &chunks).await?;
            }
        }
        Ok(())
    }

    /// An offer's output: what is leaving in slices goes first, whole and at
    /// once, and then the offer's Format List. A frontend sends the paste
    /// chord's keys straight after an offer, and a list still waiting
    /// behind an earlier message's slices would reach the server after
    /// them, where the remote desktop would paste what it had before. An
    /// offer that sends nothing, [`ClipboardOffer::StillOffered`] among
    /// them, leaves what is leaving as it is: the answer under way is the
    /// offer's own, and the frontend waits for it to leave before the keys
    /// (docs/design/2026-12-11-an-offer-sent-once.md).
    async fn clipboard_offer_output(&mut self, out: ClipboardOutput) -> Result<(), RdpError> {
        if !out.messages.is_empty() {
            while self.clipboard_slices_waiting() > 0 {
                self.send_clipboard_slice().await?;
            }
        }
        self.clipboard_output(out).await
    }

    /// The text this client's offer holds, which the remote clipboard has
    /// from it: `None` with no clipboard, no offer, or an offer of an image
    /// or files. A frontend that takes a large text in pieces compares them
    /// with it as they come ([`ClipboardTextPieces::compare_with`]), so that
    /// an offer of the same text is [`ClipboardOffer::StillOffered`] without
    /// a pass over it at the offer (docs/design/2026-12-11-an-offer-sent-once.md).
    /// It prints its size alone.
    pub fn clipboard_text_offered(&self) -> Option<ClipboardTextOffered> {
        self.clipboard
            .as_ref()
            .and_then(|c| c.handler.text_offered())
    }

    /// Whether this client's latest offer's Format List still awaits the
    /// server's answer (MS-RDPECLIP 2.2.3.2). A frontend that waits for
    /// that answer before it pastes knows, for an offer that came to
    /// [`ClipboardOffer::StillOffered`], whether the answer is still to
    /// come or came before.
    pub fn clipboard_offer_awaits_answer(&self) -> bool {
        self.clipboard
            .as_ref()
            .is_some_and(|c| c.handler.awaits_answer())
    }

    /// Whether the server has asked for the offer this client holds since
    /// its Format List went, a request answered with the offer's data; false
    /// with none held. gnome-remote-desktop asks for an offered text or image
    /// within milliseconds of its answer to the list, and a Windows server
    /// only at the paste, so a frontend holds the keys of a paste still
    /// offered ([`ClipboardOffer::StillOffered`]) for that request while the
    /// list is answered and this is false
    /// (docs/design/2026-12-11-an-offer-sent-once.md).
    pub fn clipboard_offer_asked(&self) -> bool {
        self.clipboard
            .as_ref()
            .is_some_and(|c| c.handler.offer_asked())
    }

    /// Say that the answer to the offer this client holds went after the
    /// server had most likely stopped waiting for it, as a frontend's watch
    /// of a held last chunk judged it (the workaround for
    /// gnome-remote-desktop's four seconds,
    /// docs/design/2026-11-24-a-text-that-arrives-late.md): the server may
    /// then hold no copy of it, so the same offer made again is sent anew
    /// rather than found still offered ([`ClipboardOffer::StillOffered`]),
    /// and its list has the server read it again
    /// (docs/design/2026-12-11-an-offer-sent-once.md). Nothing is sent; the
    /// offer still answers the server's requests.
    pub fn clipboard_answer_late(&mut self) {
        if let Some(c) = self.clipboard.as_mut() {
            c.handler.answer_late();
        }
    }

    /// How many slices of the clipboard's messages wait to leave: 0 unless
    /// the login asked for slices ([`LoginOptions::clipboard_in_slices`])
    /// and a message past one slice has been made since. While it is not 0
    /// the frontend owes [`send_clipboard_slice`](Self::send_clipboard_slice)
    /// calls, as far apart as its other work needs.
    pub fn clipboard_slices_waiting(&self) -> usize {
        self.clipboard
            .as_ref()
            .and_then(|c| c.outbox.as_ref())
            .map_or(0, Outbox::slices)
    }

    /// Send the next slice of the clipboard's waiting messages: at most
    /// [`CLIPBOARD_SLICE_BYTES`] of the
    /// message at the front, in one send. Nothing is sent when nothing
    /// waits.
    ///
    /// Like every send it commits its bytes in its first poll, so a slice
    /// goes whole or not at all.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the slice.
    pub async fn send_clipboard_slice(&mut self) -> Result<(), RdpError> {
        let Some(clipboard) = self.clipboard.as_mut() else {
            return Ok(());
        };
        let channel = clipboard.id;
        let Some(chunks) = clipboard
            .outbox
            .as_mut()
            .and_then(|outbox| outbox.next_slice(ShowProtocol::Always))
        else {
            return Ok(());
        };
        log::trace!("[cliprdr] a slice of {} chunks sent", chunks.len());
        self.send_chunks(channel, &chunks).await
    }

    /// The text's or image's answer whose last chunk is held back now,
    /// every chunk before it having left: `None` unless the login set
    /// [`LoginOptions::clipboard_end_held`] and such an answer has been
    /// sent since. While it is `Some` the frontend owes
    /// [`send_clipboard_end`](Self::send_clipboard_end), when it judges the
    /// server ready for it; core sends it itself only when the channel has
    /// something else to send, or the server asks for the text again.
    ///
    /// **The workaround for gnome-remote-desktop's four seconds**
    /// (docs/design/2026-11-24-a-text-that-arrives-late.md): a frontend
    /// that finds the text arrived more than four seconds after
    /// [`ClipboardEndHeld::asked`] keeps the end until the paste's keys
    /// have gone, so that it completes the answer to the request the
    /// application then makes.
    pub fn clipboard_end_held(&self) -> Option<ClipboardEndHeld> {
        self.clipboard
            .as_ref()
            .and_then(|c| c.outbox.as_ref())
            .and_then(Outbox::end_held)
    }

    /// Send the last chunk [`clipboard_end_held`](Self::clipboard_end_held)
    /// says is held back, in one send. Nothing is sent when none is held.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// it.
    pub async fn send_clipboard_end(&mut self) -> Result<(), RdpError> {
        let Some(outbox) = self
            .clipboard
            .as_mut()
            .and_then(|c| c.outbox.as_mut())
            .filter(|outbox| outbox.end_held().is_some())
        else {
            return Ok(());
        };
        outbox.let_end_go();
        log::debug!("[cliprdr] the answer's last chunk, held back, goes");
        self.send_clipboard_slice().await
    }

    /// Send one input event in whichever form this session negotiated.
    ///
    /// The two differ in the event's own encoding *and* in every layer around
    /// it, so what is kept until here is the event's meaning rather than its
    /// bytes: building the slow-path form and then discarding it would spend
    /// the allocation this exists to save.
    async fn send_input_event(&mut self, event: Input) -> Result<(), RdpError> {
        self.send_input_events(&[event]).await
    }

    /// `events` in one Input PDU, in order: nothing on the way can part
    /// them, since a PDU arrives whole or not at all.
    async fn send_input_events(&mut self, events: &[Input]) -> Result<(), RdpError> {
        if self.fastpath_input {
            let fp: Vec<Vec<u8>> = events
                .iter()
                .map(|event| match *event {
                    Input::Key { flags, scancode } => {
                        fastpath_input::keyboard_event(flags, scancode)
                    }
                    Input::Pointer { flags, x, y } => fastpath_input::pointer_event(flags, x, y),
                    Input::PointerX { flags, x, y } => fastpath_input::pointer_x_event(flags, x, y),
                    Input::Sync { flags } => fastpath_input::sync_event(flags),
                    Input::Unicode { code, release } => {
                        fastpath_input::unicode_event(code, release)
                    }
                })
                .collect();
            // At most two events a PDU, each well under the length field, so
            // this can only fail on a bug here -- and a PDU whose length
            // disagrees with its body would desynchronise the stream, so it
            // is an error rather than a cast.
            let pdu = fastpath_input::build_input_pdu(&fp).ok_or_else(|| {
                RdpError::Protocol("input event could not be framed as fast-path".into())
            })?;
            return self.mcs.send_fastpath(&pdu).await;
        }
        let slow: Vec<Vec<u8>> = events
            .iter()
            .map(|event| match *event {
                Input::Key { flags, scancode } => build_keyboard_event(flags, scancode),
                Input::Pointer { flags, x, y } => build_mouse_event(flags, x, y),
                Input::PointerX { flags, x, y } => build_mouse_x_event(flags, x, y),
                Input::Sync { flags } => build_sync_event(flags),
                Input::Unicode { code, release } => build_unicode_event(code, release),
            })
            .collect();
        let body = wrap_input_pdu(&slow);
        let pdu = build_data_pdu(self.share_id, self.user_channel, PDUTYPE2_INPUT, &body);
        self.mcs.send_data(self.io_channel, &pdu).await
    }

    /// Press `scancode`, a PC/XT set 1 make code: a fast-path keyboard event
    /// (MS-RDPBCGR 2.2.8.1.2.2.1) when the server's Input Capability Set
    /// offers fast-path input, a slow-path Input PDU otherwise.
    ///
    /// `flags` carries the `KBDFLAGS_*` bits the key needs —
    /// [`KBDFLAGS_EXTENDED`] for the E0-prefixed keys (arrows, right Ctrl and
    /// Alt, Insert..PageDown, keypad Enter, the Windows keys) and zero for the
    /// rest. Whatever is passed here must be repeated to
    /// [`send_key_up`](Self::send_key_up), or the server releases a different
    /// key.
    ///
    /// The server translates the scancode through the keyboard layout given in
    /// [`LoginOptions::kbd_layout`], so the caller sends positions, not
    /// characters.
    ///
    /// In a session that shares the clipboard, a key or button event, press
    /// or release, is the user's copy intent: a server Format List that
    /// follows it within
    /// [`COPY_INTENT_WINDOW`](crate::protocol::cliprdr::COPY_INTENT_WINDOW)
    /// is fetched, and one that follows none is the remote clipboard changing
    /// on its own and is not.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the PDU. Nothing here validates the scancode: an unmapped one is sent
    /// and ignored by the server.
    ///
    /// [`KBDFLAGS_EXTENDED`]: crate::KBDFLAGS_EXTENDED
    /// [`LoginOptions::kbd_layout`]: crate::LoginOptions::kbd_layout
    pub async fn send_key_down(&mut self, flags: u16, scancode: u8) -> Result<(), RdpError> {
        self.send_input_event(Input::Key { flags, scancode })
            .await?;
        self.clipboard_input().await
    }

    /// Release `scancode`. `extra_flags` must repeat the press's flags
    /// (`KBDFLAGS_EXTENDED` for E0-prefixed keys) or the server releases a
    /// different key and the pressed one stays held.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the PDU.
    pub async fn send_key_up(&mut self, extra_flags: u16, scancode: u8) -> Result<(), RdpError> {
        self.send_input_event(Input::Key {
            flags: KBDFLAGS_KEYUP | extra_flags,
            scancode,
        })
        .await?;
        self.clipboard_input().await
    }

    /// Press and release `scancode` in one Input PDU, `flags` as
    /// [`send_key_down`](Self::send_key_down) takes them: a key tapped, the
    /// two events in the order a keyboard gives them (MS-RDPBCGR 2.2.8.1.2,
    /// numEvents; 2.2.8.1.1.3.1, numberEvents).
    ///
    /// Sent as two PDUs, a press and its release can be parted on the way: a
    /// network that holds back the second leaves the key held, and a remote
    /// desktop that repeats a held key itself, as GNOME does after 500 ms,
    /// types it again until the release arrives. One PDU arrives whole or
    /// not at all. The browser sends a short tap so when the person asks it
    /// to (docs/design/2026-10-26-island.md, Keyboard).
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the PDU.
    pub async fn send_key_tap(&mut self, flags: u16, scancode: u8) -> Result<(), RdpError> {
        let release = KBDFLAGS_KEYUP | flags;
        self.send_input_events(&[
            Input::Key { flags, scancode },
            Input::Key {
                flags: release,
                scancode,
            },
        ])
        .await?;
        self.clipboard_input().await
    }

    /// Type the character `code`, one UTF-16 code unit: its press and its
    /// release as Unicode keyboard events (MS-RDPBCGR 2.2.8.1.2.2.2
    /// fast-path, 2.2.8.1.1.3.1.1.2 slow-path) in one Input PDU, as
    /// [`send_key_tap`](Self::send_key_tap) is a key tapped (2.2.8.1.2,
    /// numEvents; 2.2.8.1.1.3.1, numberEvents). What a phone's on-screen
    /// keyboard and the browser's Keys give, whose keys the page cannot
    /// know.
    ///
    /// A character is never held, so there is no press or release of one
    /// alone: sent as two PDUs, a character whose release went into a
    /// connection that had just dropped stayed pressed on the remote
    /// desktop, which repeated it until the client was back (measured for a
    /// key on GNOME, 2026-12-07: 25 times in the 1.2 s of a reconnect;
    /// docs/design/2026-11-04-typing-modes.md, the revision of that day).
    /// One PDU arrives whole or not at all.
    ///
    /// Answers `false` and sends nothing to a server whose latest Demand
    /// Active lacks `INPUT_FLAG_UNICODE`: a character not taken is an
    /// outcome, not an error that could end a session. Like a key, it is
    /// the user's copy intent in a session that shares the clipboard.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the PDU.
    pub async fn send_unicode_tap(&mut self, code: u16) -> Result<bool, RdpError> {
        if !self.unicode_input {
            return Ok(false);
        }
        self.send_input_events(&[
            Input::Unicode {
                code,
                release: false,
            },
            Input::Unicode {
                code,
                release: true,
            },
        ])
        .await?;
        self.clipboard_input().await?;
        Ok(true)
    }

    /// Tell the server which toggle keys are active (`TS_SYNC_*` flags); the
    /// server sets its own Caps/Num/Scroll Lock state to match.
    ///
    /// Worth sending when the session gains focus: the server's idea of the
    /// toggles otherwise drifts from the local keyboard's.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the PDU.
    pub async fn send_sync(&mut self, toggle_flags: u32) -> Result<(), RdpError> {
        self.send_input_event(Input::Sync {
            flags: toggle_flags,
        })
        .await
    }

    /// Move the pointer to `(x, y)`, in pixels from the top-left of the
    /// desktop.
    ///
    /// Coordinates are absolute, not deltas: RDP has no relative pointer mode
    /// on this path. A frontend whose canvas is scaled must map back to
    /// desktop pixels itself, and must clamp — coordinates outside the desktop
    /// are sent as given.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the PDU.
    pub async fn send_mouse_move(&mut self, x: u16, y: u16) -> Result<(), RdpError> {
        self.send_input_event(Input::Pointer {
            flags: PTRFLAGS_MOVE,
            x,
            y,
        })
        .await
    }

    /// Press or release a button: 1 left, 2 right, 3 middle, 4 and 5 the X1/X2
    /// side buttons (sent as TS_POINTERX_EVENT). Other values send nothing.
    ///
    /// `x` and `y` are absolute desktop pixels and are sent with the button
    /// event, so a click does not need a preceding
    /// [`send_mouse_move`](Self::send_mouse_move).
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the PDU. An out-of-range `button` returns `Ok(())` having sent nothing.
    pub async fn send_mouse_button(
        &mut self,
        button: u8,
        down: bool,
        x: u16,
        y: u16,
    ) -> Result<(), RdpError> {
        let event = match button {
            1..=3 => {
                let btn_flag = match button {
                    1 => PTRFLAGS_BUTTON1,
                    2 => PTRFLAGS_BUTTON2,
                    _ => PTRFLAGS_BUTTON3,
                };
                let flags = if down {
                    btn_flag | PTRFLAGS_DOWN
                } else {
                    btn_flag
                };
                Input::Pointer { flags, x, y }
            }
            4 | 5 => {
                let btn_flag = if button == 4 {
                    PTRXFLAGS_BUTTON1
                } else {
                    PTRXFLAGS_BUTTON2
                };
                let flags = if down {
                    btn_flag | PTRXFLAGS_DOWN
                } else {
                    btn_flag
                };
                Input::PointerX { flags, x, y }
            }
            _ => return Ok(()),
        };
        self.send_input_event(event).await?;
        self.clipboard_input().await
    }

    /// Vertical wheel rotation in units of 120 per notch; negative is down.
    ///
    /// The rotation goes on the wire in a 9-bit signed field, so `delta` is
    /// clamped to `-256..=255` — just over two notches per call. A frontend
    /// accumulating pixel-precise scroll deltas should bank them and send one
    /// call per 120 units rather than one large call.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the PDU.
    pub async fn send_mouse_wheel(&mut self, delta: i16) -> Result<(), RdpError> {
        self.send_input_event(Input::Pointer {
            flags: wheel_flags(delta),
            x: 0,
            y: 0,
        })
        .await
    }

    /// Horizontal wheel rotation in units of 120 per notch; negative is left.
    /// Clamped like [`send_mouse_wheel`](Self::send_mouse_wheel).
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] or [`RdpError::Closed`] if the transport cannot take
    /// the PDU.
    pub async fn send_mouse_hwheel(&mut self, delta: i16) -> Result<(), RdpError> {
        if !self.hwheel_input {
            if !self.hwheel_refused_said {
                self.hwheel_refused_said = true;
                log::debug!(
                    "[client] horizontal wheel dropped: the server's Input Capability Set has no \
                     TS_INPUT_FLAG_MOUSE_HWHEEL"
                );
            }
            return Ok(());
        }
        self.send_input_event(Input::Pointer {
            flags: hwheel_flags(delta),
            x: 0,
            y: 0,
        })
        .await
    }
}

/// The message a chunk completed on rdpsnd, rdpdr or drdynvc, which wait for no
/// answer, so a chain cut on the way is nothing to them. A chain dropped
/// over the cap is theirs to say: `Reassembly` answers `Dropped` without a
/// word, and this is the chain's one line.
fn message_or_drop(channel: &str, cap: usize, pushed: channel::Pushed) -> Option<Vec<u8>> {
    if let Outcome::Dropped { announced, .. } = pushed.outcome {
        log::warn!(
            "[{channel}] channel PDU announces {announced} bytes, more than the {cap} a message can hold, dropped"
        );
    }
    pushed.message()
}

/// What the graphics channel made of one message, or of an answer to a
/// read, for [`queue_drdynvc_events`].
#[derive(Default)]
struct GraphicsOut {
    bitmaps: Vec<Bitmap>,
    h264_nals: Vec<crate::protocol::rdpgfx::H264NalEvent>,
    /// The kept pictures' steps, each at the number of `bitmaps` before it.
    steps: Vec<(usize, crate::protocol::rdpgfx::PictureStep)>,
    reads: Vec<crate::protocol::rdpgfx::Readback>,
    reset: Option<crate::protocol::rdpgfx::GraphicsReset>,
}

/// The events one drdynvc message produced, in delivery order: the resize
/// first (the frontend must resize before it draws), then raw H.264 NALs,
/// then the bitmaps with the steps of the pictures the frontend keeps
/// among them, each where the graphics handler placed it, and last the
/// reads core asked. `recv_event` hands them out one per call.
///
/// The resize and the NALs go by kind, not by the wire's order (CH-47):
/// within one message a picture of a surface before a ResetGraphics
/// arrives after the Resize. Only grd's shape needs that order, where it
/// does not happen: grd sends ResetGraphics in a message of its own. A NAL
/// goes before the step that shows its picture, which a later message can
/// carry but no earlier one; on a surface core composes, a picture is
/// drawn at its step, in its place among the bitmaps
/// (`docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md`).
fn queue_drdynvc_events(out: GraphicsOut) -> std::collections::VecDeque<RdpEvent> {
    let mut events = std::collections::VecDeque::new();
    if let Some(reset) = out.reset {
        events.push_back(RdpEvent::Resize {
            width: reset.width,
            height: reset.height,
            monitors: reset.monitors,
        });
    }
    if !out.h264_nals.is_empty() {
        events.push_back(RdpEvent::H264Nal(out.h264_nals));
    }
    let mut steps = out.steps.into_iter().peekable();
    let mut run = Vec::new();
    for (i, bitmap) in out.bitmaps.into_iter().enumerate() {
        if steps.peek().is_some_and(|&(at, _)| at <= i) {
            if !run.is_empty() {
                events.push_back(RdpEvent::Bitmap(std::mem::take(&mut run)));
            }
            let mut group = Vec::new();
            while let Some((_, step)) = steps.next_if(|&(at, _)| at <= i) {
                group.push(step);
            }
            events.push_back(RdpEvent::Pictures(group));
        }
        run.push(bitmap);
    }
    if !run.is_empty() {
        events.push_back(RdpEvent::Bitmap(run));
    }
    let rest: Vec<_> = steps.map(|(_, step)| step).collect();
    if !rest.is_empty() {
        events.push_back(RdpEvent::Pictures(rest));
    }
    events.extend(out.reads.into_iter().map(RdpEvent::PictureRead));
    events
}

/// Handle a PDU the server sent on its MCS message channel.
///
/// Today that is network auto-detection: measurement requests are answered
/// right away, everything else is logged and dropped.
async fn answer_message_channel<T: Transport>(
    mcs: &mut McsClient<T>,
    autodetect: &mut AutoDetect,
    network_sink: Option<&NetworkSink>,
    channel: u16,
    data: &[u8],
) -> Result<(), RdpError> {
    if autodetect::is_heartbeat(data) {
        // A Heartbeat PDU (MS-RDPBCGR 2.2.16.1): counted for a frontend
        // that takes missed ones for a lost connection, and told as the
        // requests are. One a second from a still Windows desktop, so
        // per-PDU detail.
        match autodetect.heartbeat(data) {
            Ok(beat) => {
                log::trace!("[client] heartbeat {beat:?}");
                if let Some(sink) = network_sink {
                    sink(autodetect.seen());
                }
            }
            Err(e) => log::debug!("[client] heartbeat not understood: {e}"),
        }
        return Ok(());
    }
    if !autodetect::is_request(data) {
        autodetect.received(data.len().saturating_sub(autodetect::SECURITY_HEADER_LEN));
        log::debug!(
            "[client] ignoring {} bytes on message channel {} (head {:02x?})",
            data.len(),
            channel,
            &data[..data.len().min(8)]
        );
        return Ok(());
    }
    let before = autodetect.seen();
    let handled = autodetect.handle(data);
    // What the session has heard of the network, told as it changes, a
    // request's count or a result, whether or not an event follows.
    if let Some(sink) = network_sink {
        let seen = autodetect.seen();
        if seen != before {
            sink(seen);
        }
    }
    match handled {
        Ok(Some(response)) => {
            log::trace!(
                "[client] auto-detect response {} bytes on channel {}",
                response.len(),
                channel
            );
            mcs.send_data(channel, &response).await?;
        }
        Ok(None) => {}
        Err(e) => log::warn!("[client] auto-detect request not understood: {e}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::pdu::{
        PDUTYPE2_CONTROL, PDUTYPE2_FONTLIST, PDUTYPE2_SUPPRESS_OUTPUT, PDUTYPE2_SYNCHRONIZE,
        PDUTYPE_CONFIRMACTIVEPDU,
    };
    use crate::protocol::rdpsnd::AudioFormat;
    use crate::protocol::tpkt::Tpkt;
    use crate::protocol::x224::X224;

    use crate::protocol::pdu::error_info::ErrorInfo;
    /// The scripted server and its transport live in `crate::testing`, so
    /// the wasm can drive its own session loop against the same peer
    /// (`remo-wasm/tests/session_loop.rs`).
    pub(crate) use crate::testing::{
        block_on, deactivate_all, demand_active, demand_active_with_desktop,
        demand_active_with_fastpath, demand_active_with_input, mcs_indication, poll_once,
        x224_data, Inbox, Scripted, Sent, IO_CHANNEL, PASSWORD, USER_CHANNEL,
    };

    /// Little-endian `u16` fields, the shape most of the wire is built from.
    pub(crate) fn u16s(values: &[u16]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    use std::collections::VecDeque;
    use std::rc::Rc;
    use std::task::Poll;
    use std::time::Duration;

    pub(crate) fn session() -> (RdpSession<Scripted>, Inbox, Sent) {
        let inbox: Inbox = Rc::default();
        let sent: Sent = Rc::default();
        let transport = Scripted::over(inbox.clone(), sent.clone());
        let mut mcs = McsClient::new(X224::new(Tpkt::new(transport)));
        mcs.user_channel = USER_CHANNEL;
        mcs.set_io_channel(IO_CHANNEL);
        let session = RdpSession {
            mcs,
            share_id: 0x0001_0001,
            io_channel: IO_CHANNEL,
            user_channel: USER_CHANNEL,
            width: 1280,
            height: 800,
            kbd_layout: 0x0409,
            frag_buf: fastpath::FragmentChain::default(),
            rdpsnd_channel: None,
            rdpsnd_handler: RdpsndHandler::new(),
            rdpsnd_reassembly: Reassembly::new("rdpsnd", channel::MAX_CHANNEL_MESSAGE_LEN),
            rdpdr_channel: None,
            rdpdr_handler: crate::protocol::rdpdr::RdpdrHandler::new(),
            rdpdr_outbox: Outbox::for_devices(),
            printing: false,
            folders: false,
            program: None,
            rdpdr_reassembly: Reassembly::new(
                crate::protocol::rdpdr::RDPDR,
                crate::protocol::rdpdr::MAX_RDPDR_MESSAGE_LEN,
            ),
            drdynvc_channel: None,
            msg_channel: None,
            autodetect: AutoDetect::new(),
            drdynvc_handler: DrdynvcHandler::new(),
            drdynvc_reassembly: Reassembly::new("drdynvc", channel::MAX_CHANNEL_MESSAGE_LEN),
            pending_audio: VecDeque::new(),
            pending_events: VecDeque::new(),
            awaiting_fontmap: false,
            last_error_info: None,
            last_force_refresh: None,
            pending_acks: VecDeque::new(),
            pending_frame_acks: VecDeque::new(),
            // Slow-path unless a test says otherwise, which is what a server
            // advertising no input capability set gets.
            fastpath_input: false,
            unicode_input: false,
            hwheel_input: false,
            hwheel_refused_said: false,
            clipboard: None,
            clock: None,
            stage_sink: None,
            network_sink: None,
        };
        (session, inbox, sent)
    }

    /// Poll a fresh `recv_event` once and assert it parked waiting for data.
    pub(crate) fn recv_event_pends(session: &mut RdpSession<Scripted>) {
        let mut fut = Box::pin(session.recv_event());
        assert!(poll_once(&mut fut).is_pending());
    }

    /// (pduType, pduType2) of one recorded client→server frame.
    pub(crate) fn share_control(frame: &[u8]) -> (u16, Option<u8>) {
        // TPKT(4) + X.224 DT(3) + MCS: type, initiator(2), channel(2), 0x70, PER length
        let mut pos = 4 + 3 + 6;
        pos += if frame[pos] & 0x80 != 0 { 2 } else { 1 };
        let hdr = ShareControlHeader::parse(frame, &mut pos).unwrap();
        let pdu_type2 = (hdr.pdu_type == PDUTYPE_DATAPDU)
            .then(|| ShareDataHeader::parse(frame, &mut pos).unwrap().pdu_type2);
        (hdr.pdu_type, pdu_type2)
    }

    /// The desktop the Confirm Active in `frames` names: its Bitmap
    /// Capability Set's desktopWidth and desktopHeight, found by the set's
    /// fixed head (type 2, length 28, 32 bpp, the three receive flags).
    pub(crate) fn confirmed_desktop(frames: &[Vec<u8>]) -> Option<(u16, u16)> {
        let head = [
            0x02, 0x00, 0x1C, 0x00, 0x20, 0x00, 0x01, 0x00, 0x01, 0x00, 0x01, 0x00,
        ];
        frames.iter().find_map(|f| {
            f.windows(head.len()).position(|w| w == head).map(|i| {
                let at = i + head.len();
                (
                    u16::from_le_bytes([f[at], f[at + 1]]),
                    u16::from_le_bytes([f[at + 2], f[at + 3]]),
                )
            })
        })
    }

    /// The TS_INPUT_PDU_DATA body of a recorded Input PDU.
    pub(crate) fn input_body(frame: &[u8]) -> &[u8] {
        let mut pos = 4 + 3 + 6;
        pos += if frame[pos] & 0x80 != 0 { 2 } else { 1 };
        let hdr = ShareControlHeader::parse(frame, &mut pos).unwrap();
        assert_eq!(hdr.pdu_type, PDUTYPE_DATAPDU);
        let dh = ShareDataHeader::parse(frame, &mut pos).unwrap();
        assert_eq!(dh.pdu_type2, PDUTYPE2_INPUT);
        &frame[pos..]
    }

    #[test]
    fn demand_active_after_a_cancelled_deactivate_all_is_still_confirmed() {
        let (mut session, inbox, sent) = session();

        // Deactivate All arrives alone; recv_event consumes it and parks.
        inbox
            .borrow_mut()
            .extend(mcs_indication(IO_CHANNEL, &deactivate_all(0x0001_0001)));
        recv_event_pends(&mut session);
        assert!(sent.borrow().is_empty());

        // The future was dropped (an input event won the select!). The Demand
        // Active then arrives and a fresh recv_event must still answer it.
        inbox
            .borrow_mut()
            .extend(mcs_indication(IO_CHANNEL, &demand_active(0x0002_0002)));
        recv_event_pends(&mut session);

        let kinds: Vec<_> = sent.borrow().iter().map(|f| share_control(f)).collect();
        assert_eq!(
            kinds,
            [
                (PDUTYPE_CONFIRMACTIVEPDU, None),
                (PDUTYPE_DATAPDU, Some(PDUTYPE2_SYNCHRONIZE)),
                (PDUTYPE_DATAPDU, Some(PDUTYPE2_CONTROL)),
                (PDUTYPE_DATAPDU, Some(PDUTYPE2_CONTROL)),
                (PDUTYPE_DATAPDU, Some(PDUTYPE2_FONTLIST)),
            ]
        );
        assert_eq!(session.share_id, 0x0002_0002);
        assert!(session.awaiting_fontmap);

        // Dropped again while waiting for FontMap; the FontMap arrives as an
        // ordinary Data PDU and must still trigger SuppressOutput.
        let fontmap = build_data_pdu(0x0002_0002, IO_CHANNEL, PDUTYPE2_FONTMAP, &[0u8; 8]);
        inbox
            .borrow_mut()
            .extend(mcs_indication(IO_CHANNEL, &fontmap));
        recv_event_pends(&mut session);
        assert_eq!(
            share_control(sent.borrow().last().unwrap()),
            (PDUTYPE_DATAPDU, Some(PDUTYPE2_SUPPRESS_OUTPUT))
        );
        assert!(!session.awaiting_fontmap);
        assert_eq!(sent.borrow().len(), 6);
    }

    #[test]
    fn a_fontmap_outside_reactivation_sends_nothing() {
        let (mut session, inbox, sent) = session();
        let fontmap = build_data_pdu(0x0001_0001, IO_CHANNEL, PDUTYPE2_FONTMAP, &[0u8; 8]);
        inbox
            .borrow_mut()
            .extend(mcs_indication(IO_CHANNEL, &fontmap));
        recv_event_pends(&mut session);
        assert!(sent.borrow().is_empty());
    }

    #[test]
    fn recv_event_logs_nothing_above_trace_per_pdu() {
        crate::test_log::install();
        let (mut session, inbox, _) = session();

        // Idle: entering and waiting used to be logged at debug.
        recv_event_pends(&mut session);
        assert_eq!(crate::test_log::records_above_trace(), []);

        // An uninteresting Data PDU (Control): parsed, ignored, still quiet.
        let control = build_data_pdu(0x0001_0001, IO_CHANNEL, PDUTYPE2_CONTROL, &[0u8; 8]);
        inbox
            .borrow_mut()
            .extend(mcs_indication(IO_CHANNEL, &control));
        recv_event_pends(&mut session);
        assert_eq!(crate::test_log::records_above_trace(), []);
    }

    #[test]
    fn drdynvc_events_are_queued_in_delivery_order() {
        let bitmap = || Bitmap {
            dest_left: 0,
            dest_top: 0,
            dest_right: 1,
            dest_bottom: 1,
            width: 1,
            height: 1,
            bits_per_pixel: 32,
            data: vec![0; 4],
        };
        let nal = || crate::protocol::rdpgfx::H264NalEvent::new(vec![0, 0, 0, 1, 0x65]);

        let mut q = queue_drdynvc_events(GraphicsOut {
            bitmaps: vec![bitmap()],
            h264_nals: vec![nal()],
            ..GraphicsOut::default()
        });
        assert!(matches!(q.pop_front(), Some(RdpEvent::H264Nal(n)) if n.len() == 1));
        assert!(matches!(q.pop_front(), Some(RdpEvent::Bitmap(b)) if b.len() == 1));
        assert!(q.is_empty());

        // A kept picture's steps where the handler placed them among the
        // bitmaps, and the read after everything.
        use crate::protocol::rdpgfx::{PictureStep, Readback};
        let read = Readback {
            ticket: 9,
            left: 0,
            top: 0,
            width: 2,
            height: 2,
        };
        let mut q = queue_drdynvc_events(GraphicsOut {
            bitmaps: vec![bitmap(), bitmap(), bitmap()],
            steps: vec![
                (0, PictureStep::Show(4)),
                (2, PictureStep::Release(3)),
                (2, PictureStep::Show(5)),
                (3, PictureStep::Release(4)),
            ],
            reads: vec![read],
            ..GraphicsOut::default()
        });
        assert!(
            matches!(q.pop_front(), Some(RdpEvent::Pictures(p)) if p == [PictureStep::Show(4)])
        );
        assert!(matches!(q.pop_front(), Some(RdpEvent::Bitmap(b)) if b.len() == 2));
        assert!(matches!(
            q.pop_front(),
            Some(RdpEvent::Pictures(p)) if p == [PictureStep::Release(3), PictureStep::Show(5)]
        ));
        assert!(matches!(q.pop_front(), Some(RdpEvent::Bitmap(b)) if b.len() == 1));
        assert!(
            matches!(q.pop_front(), Some(RdpEvent::Pictures(p)) if p == [PictureStep::Release(4)])
        );
        assert!(matches!(q.pop_front(), Some(RdpEvent::PictureRead(r)) if r == read));
        assert!(q.is_empty());

        let primary = crate::protocol::rdpgfx::MonitorArea {
            left: 0,
            top: 0,
            width: 640,
            height: 480,
            primary: true,
        };
        let reset = crate::protocol::rdpgfx::GraphicsReset {
            width: 640,
            height: 480,
            monitors: vec![primary],
        };
        let mut q = queue_drdynvc_events(GraphicsOut {
            h264_nals: vec![nal()],
            reset: Some(reset),
            ..GraphicsOut::default()
        });
        assert!(matches!(
            q.pop_front(),
            Some(RdpEvent::Resize {
                width: 640,
                height: 480,
                monitors,
            }) if monitors == [primary]
        ));
        assert!(matches!(q.pop_front(), Some(RdpEvent::H264Nal(_))));
        assert!(q.is_empty());

        assert!(queue_drdynvc_events(GraphicsOut::default()).is_empty());
    }

    #[test]
    fn force_refresh_is_a_suppress_then_allow_pair_with_the_desktop_rect() {
        let (suppress, allow) = build_force_refresh_pdus(0x0001_0001, USER_CHANNEL, 1280, 800);
        // ShareControlHeader(6) + ShareDataHeader(12) + body
        assert_eq!(suppress.len(), 18 + 4);
        assert_eq!(suppress[14], PDUTYPE2_SUPPRESS_OUTPUT);
        assert_eq!(suppress[18], 0x00);
        assert_eq!(allow.len(), 18 + 12);
        assert_eq!(allow[14], PDUTYPE2_SUPPRESS_OUTPUT);
        assert_eq!(allow[18], 0x01);
        assert_eq!(&allow[22..30], &[0, 0, 0, 0, 0xFF, 0x04, 0x1F, 0x03]);
    }

    /// No inclusive rectangle (MS-RDPBCGR 2.2.11.1) is empty, so a desktop
    /// of no pixels gets the smallest one there is, at the origin, rather
    /// than a `width - 1` that goes below zero.
    #[test]
    fn a_zero_size_desktop_asks_for_the_one_pixel_rectangle() {
        let (_, allow) = build_force_refresh_pdus(0x0001_0001, USER_CHANNEL, 0, 0);
        assert_eq!(&allow[22..30], &[0; 8]);
    }

    #[test]
    fn request_keyframe_is_rate_limited() {
        let (mut session, _, sent) = session();
        block_on(session.request_keyframe()).unwrap();
        block_on(session.request_keyframe()).unwrap();
        let kinds: Vec<_> = sent.borrow().iter().map(|f| share_control(f)).collect();
        assert_eq!(
            kinds,
            [
                (PDUTYPE_DATAPDU, Some(PDUTYPE2_SUPPRESS_OUTPUT)),
                (PDUTYPE_DATAPDU, Some(PDUTYPE2_SUPPRESS_OUTPUT)),
            ]
        );
    }

    /// Move the last keyframe request `by` into the past, as if that much
    /// time had gone by since it was sent.
    pub(crate) fn backdate_last_keyframe(session: &mut RdpSession<Scripted>, by: Duration) {
        let last = session.last_force_refresh.as_mut().unwrap();
        last.sent_at = last.sent_at.checked_sub(by).unwrap();
    }

    /// How many SuppressOutput PDUs the client has sent: two per keyframe
    /// request, the suppress and the allow.
    pub(crate) fn suppress_outputs(sent: &Sent) -> usize {
        sent.borrow()
            .iter()
            .filter(|f| share_control(f) == (PDUTYPE_DATAPDU, Some(PDUTYPE2_SUPPRESS_OUTPUT)))
            .count()
    }

    /// With a decoder per monitor, a second decoder that fails inside the
    /// window must still get its keyframe: the request is kept and goes out
    /// at the start of the first `recv_event` after the window, as a queued
    /// frame acknowledgement does. However many asked, that is one pair.
    #[test]
    fn a_keyframe_request_inside_the_window_goes_out_once_it_has_passed() {
        let (mut session, _, sent) = session();
        block_on(session.request_keyframe()).unwrap();
        assert_eq!(suppress_outputs(&sent), 2);

        block_on(session.request_keyframe()).unwrap();
        block_on(session.request_keyframe()).unwrap();
        recv_event_pends(&mut session);
        assert_eq!(suppress_outputs(&sent), 2, "still inside the window");

        backdate_last_keyframe(&mut session, Duration::from_secs(2));
        recv_event_pends(&mut session);
        assert_eq!(
            suppress_outputs(&sent),
            4,
            "the requests made inside the window, as one pair"
        );
        recv_event_pends(&mut session);
        assert_eq!(suppress_outputs(&sent), 4, "and only once");

        // The pair that went out opened a window of its own.
        block_on(session.request_keyframe()).unwrap();
        recv_event_pends(&mut session);
        assert_eq!(suppress_outputs(&sent), 4);
    }

    #[test]
    fn the_keyframe_window_is_two_seconds_from_the_last_pair() {
        let sent_at = web_time::Instant::now();
        let last = ForceRefresh {
            sent_at,
            owed: true,
        };
        assert!(!last.window_passed(sent_at));
        assert!(!last.window_passed(sent_at + Duration::from_millis(1999)));
        assert!(last.window_passed(sent_at + Duration::from_secs(2)));
        // A clock read before the pair went out is inside its window, not a panic.
        assert!(!last.window_passed(sent_at.checked_sub(Duration::from_secs(1)).unwrap()));
    }

    #[test]
    fn send_sync_wraps_one_sync_event() {
        let (mut session, _, sent) = session();
        block_on(session.send_sync(0x04)).unwrap();
        let sent = sent.borrow();
        let body = input_body(&sent[0]);
        assert_eq!(body.len(), 4 + 12);
        assert_eq!(&body[..4], &[1, 0, 0, 0]);
        assert_eq!(body[4..], build_sync_event(0x04));
    }

    #[test]
    fn key_up_repeats_the_press_flags() {
        let (mut session, _, sent) = session();
        block_on(session.send_key_up(0x0100, 0x4B)).unwrap();
        let sent = sent.borrow();
        let body = input_body(&sent[0]);
        assert_eq!(
            &body[4..],
            &[0, 0, 0, 0, 0x04, 0x00, 0x00, 0x81, 0x4B, 0, 0, 0]
        );
    }

    #[test]
    fn wheel_down_is_encoded_as_negative_120() {
        let (mut session, _, sent) = session();
        session.hwheel_input = true;
        block_on(session.send_mouse_wheel(-120)).unwrap();
        block_on(session.send_mouse_hwheel(120)).unwrap();
        let sent = sent.borrow();
        assert_eq!(&input_body(&sent[0])[10..12], &0x0388u16.to_le_bytes());
        assert_eq!(&input_body(&sent[1])[10..12], &0x0478u16.to_le_bytes());
    }

    #[test]
    fn side_buttons_are_x_button_events_and_unknown_buttons_send_nothing() {
        let (mut session, _, sent) = session();
        block_on(session.send_mouse_button(4, true, 10, 20)).unwrap();
        block_on(session.send_mouse_button(5, false, 10, 20)).unwrap();
        block_on(session.send_mouse_button(9, true, 10, 20)).unwrap();
        block_on(session.send_mouse_button(0, true, 10, 20)).unwrap();
        let sent = sent.borrow();
        assert_eq!(sent.len(), 2);
        assert_eq!(
            &input_body(&sent[0])[4..],
            &[0, 0, 0, 0, 0x02, 0x80, 0x01, 0x80, 10, 0, 20, 0]
        );
        assert_eq!(
            &input_body(&sent[1])[4..],
            &[0, 0, 0, 0, 0x02, 0x80, 0x02, 0x00, 10, 0, 20, 0]
        );
    }

    /// The pure parsers and builders behind `recv_event` and `login`.
    use crate::client::nscodec::clamp_i16_to_u8;

    #[test]
    fn clamp_thresholds() {
        assert_eq!(clamp_i16_to_u8(-1), 0);
        assert_eq!(clamp_i16_to_u8(0), 0);
        assert_eq!(clamp_i16_to_u8(255), 255);
        assert_eq!(clamp_i16_to_u8(300), 255);
    }

    /// The clipboard through a whole session at `trace`, where the capture
    /// logger can see every line core writes, the transport's dumps below
    /// the channel included.
    mod clipboard {
        use super::*;
        use crate::protocol::cliprdr::pdu::{ClipboardBytes, Pdu};
        use crate::protocol::cliprdr::text::encode_unicode_text;
        use crate::protocol::cliprdr::ClipboardEvent;
        use crate::testing::{
            marker_forms, options, static_channel, Harness, Script, CLIPRDR_CHANNEL,
            GRD_CLIPRDR_CAPS, RDPECLIP_4_1_2, RDPECLIP_4_1_6, RDPECLIP_4_4_1,
        };

        fn events(session: &mut RdpSession<Scripted>) -> Vec<RdpEvent> {
            let mut out = Vec::new();
            loop {
                let mut fut = Box::pin(session.recv_event());
                match poll_once(&mut fut) {
                    Poll::Ready(event) => out.push(event.unwrap()),
                    Poll::Pending => return out,
                }
            }
        }

        /// No log record at any level carries the clipboard's text, either
        /// way: an offer, grd's request for it, a server list, the fetch and
        /// its answer, with a marker as the text. The lines the test expects
        /// are looked for first, so a capture that is not the installed
        /// logger fails it rather than passing it; then every form in which a
        /// line could print the marker (`marker_forms`) is looked for in every
        /// record, and in each `{:?}` that carries the text.
        #[test]
        fn no_log_record_carries_the_text_either_way() {
            crate::test_log::install();
            let marker = "clipmarkerZ9åäö";
            let (server, transport) = Harness::new(&Script::with_clipboard(true).complete());
            let mut o = options();
            o.clipboard = Some(ClipboardDirection::Both);
            let mut session = block_on(RdpSession::login(transport, &o)).unwrap();
            let cliprdr = |pdu: &[u8]| server.push(&static_channel(CLIPRDR_CHANNEL, pdu));
            cliprdr(&GRD_CLIPRDR_CAPS);
            cliprdr(&RDPECLIP_4_1_2);
            cliprdr(&RDPECLIP_4_1_6);
            events(&mut session);

            let offered = crate::protocol::cliprdr::ClipboardText::from(marker.to_string());
            let outcome = block_on(session.share_clipboard_text(&offered)).unwrap();
            assert_eq!(outcome, crate::protocol::cliprdr::ClipboardOffer::Sent);
            cliprdr(&RDPECLIP_4_1_6);
            cliprdr(&RDPECLIP_4_4_1);
            events(&mut session);

            block_on(session.send_key_down(0, 0x2E)).unwrap();
            let listed = Pdu::FormatList(vec![crate::protocol::cliprdr::pdu::Format {
                id: 13,
                name: String::new(),
            }]);
            cliprdr(&listed.build(true));
            let answer = Pdu::FormatDataResponse(Some(encode_unicode_text(marker)));
            cliprdr(&answer.build(true));
            let delivered: Vec<String> = events(&mut session)
                .into_iter()
                .filter_map(|e| match e {
                    RdpEvent::Clipboard(ClipboardEvent::RemoteText(t)) => {
                        Some(t.as_str().to_string())
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(delivered, [marker]);

            let records = crate::test_log::records();
            let channel = format!("channel={CLIPRDR_CHANNEL} user data");
            for (expected, prefix) in [
                (
                    "the request",
                    "[cliprdr] Format Data Request for CF_UNICODETEXT sent",
                ),
                (
                    "the answer to grd",
                    "[cliprdr] the server asked for format 13",
                ),
                ("a dump of what went out", "[TPKT] send"),
                ("a dump of what came in", "[TPKT] recv"),
            ] {
                assert!(
                    records.iter().any(|(_, m)| m.starts_with(prefix)
                        && (!prefix.starts_with("[TPKT]") || m.contains(&channel))),
                    "{expected} not captured: {records:?}"
                );
            }
            let printed = [
                format!("{offered:?}"),
                format!("{:?}", encode_unicode_text(marker)),
                format!("{answer:?}"),
                format!("{:?}", ClipboardBytes::from(marker.as_bytes().to_vec())),
            ];
            for form in marker_forms(marker) {
                assert!(
                    records.iter().all(|(_, m)| !m.contains(&form)),
                    "{form:?} logged"
                );
                for p in &printed {
                    assert!(!p.contains(&form), "{form:?} in {p}");
                }
            }
        }
    }

    /// `recv_event` over a scripted transport: every server PDU kind it
    /// dispatches and everything it sends back.
    mod session {
        use super::*;
        use crate::client::bitmap_update::{BITMAP_COMPRESSION, NO_BITMAP_COMPRESSION_HDR};
        use crate::client::channel::{CHANNEL_FLAG_FIRST, CHANNEL_FLAG_LAST};
        use crate::client::fastpath::tests::large_pointer;
        use crate::client::fastpath::{
            FASTPATH_UPDATETYPE_BITMAP, FASTPATH_UPDATETYPE_CACHED,
            FASTPATH_UPDATETYPE_LARGE_POINTER, FASTPATH_UPDATETYPE_PTR_NULL,
            FASTPATH_UPDATETYPE_SURFCMDS,
        };
        use crate::client::surface::{CMDTYPE_FRAME_MARKER, SURFCMD_FRAMEACTION_END};
        use crate::protocol::autodetect::SEC_AUTODETECT_REQ;
        use crate::protocol::rdpepc::PrinterEvent;
        use crate::protocol::redirection::{
            LB_LOAD_BALANCE_INFO, LB_NOREDIRECT, LB_USERNAME, SEC_REDIRECTION_PKT,
        };

        const RDPSND_CHANNEL: u16 = 1005;
        const DRDYNVC_CHANNEL: u16 = 1006;
        const MSG_CHANNEL: u16 = 1007;

        /// Poll a fresh `recv_event` once and return its event.
        fn recv_event_ready(session: &mut RdpSession<Scripted>) -> Result<RdpEvent, RdpError> {
            let mut fut = Box::pin(session.recv_event());
            match poll_once(&mut fut) {
                Poll::Ready(r) => r,
                Poll::Pending => panic!("recv_event pended with the event scripted"),
            }
        }

        /// The next event, which is the count of the pictures just delivered.
        fn recv_painted(session: &mut RdpSession<Scripted>) -> crate::bitmap::Painted {
            match recv_event_ready(session).unwrap() {
                RdpEvent::Painted(painted) => painted,
                _ => panic!("expected the pictures' count"),
            }
        }

        /// A FastPath update PDU (MS-RDPBCGR 2.2.9.1.2) as it arrives on the
        /// wire: fpOutputHeader, length, then the updates.
        fn fastpath_frame(updates: &[u8]) -> Vec<u8> {
            let mut frame = vec![0x00];
            let total = updates.len() + 3;
            frame.push(0x80 | (total >> 8) as u8);
            frame.push(total as u8);
            frame.extend_from_slice(updates);
            frame
        }

        fn fp_update(code: u8, data: &[u8]) -> Vec<u8> {
            let mut out = vec![code];
            out.extend_from_slice(&(data.len() as u16).to_le_bytes());
            out.extend_from_slice(data);
            out
        }

        /// One uncompressed 32-bpp TS_BITMAP_DATA of uniform pixels, so the
        /// bottom-up flip leaves it as it is.
        fn one_pixel_rect(width: u16, height: u16) -> Vec<u8> {
            let px = vec![0xAB; width as usize * height as usize * 4];
            let mut r = u16s(&[
                0,
                0,
                width - 1,
                height - 1,
                width,
                height,
                32,
                0,
                px.len() as u16,
            ]);
            r.extend_from_slice(&px);
            r
        }

        fn bitmap_update_body(rects: &[Vec<u8>]) -> Vec<u8> {
            let mut body = u16s(&[rects.len() as u16]);
            for r in rects {
                body.extend_from_slice(r);
            }
            body
        }

        fn frame_marker(action: u16, frame_id: u32) -> Vec<u8> {
            let mut out = u16s(&[CMDTYPE_FRAME_MARKER, action]);
            out.extend_from_slice(&frame_id.to_le_bytes());
            out
        }

        /// The frame id of a recorded TS_FRAME_ACKNOWLEDGE_PDU.
        fn frame_ack_id(frame: &[u8]) -> u32 {
            let mut pos = 4 + 3 + 6;
            pos += if frame[pos] & 0x80 != 0 { 2 } else { 1 };
            ShareControlHeader::parse(frame, &mut pos).unwrap();
            let dh = ShareDataHeader::parse(frame, &mut pos).unwrap();
            assert_eq!(dh.pdu_type2, PDUTYPE2_FRAME_ACKNOWLEDGE);
            read_u32_le(frame, &mut pos)
        }

        /// (channel, payload) of a recorded client→server MCS Send Data Request.
        fn mcs_request(frame: &[u8]) -> (u16, Vec<u8>) {
            assert_eq!(&frame[4..7], &[0x02, 0xF0, 0x80]);
            assert_eq!(frame[7] >> 2, 25, "MCS_SEND_DATA_REQUEST");
            let channel = u16::from_be_bytes([frame[10], frame[11]]);
            let mut pos = 13;
            pos += if frame[pos] & 0x80 != 0 { 2 } else { 1 };
            (channel, frame[pos..].to_vec())
        }

        /// A static virtual channel PDU (MS-RDPBCGR 2.2.6.1): length, flags, data.
        fn vchan(total_len: u32, flags: u32, data: &[u8]) -> Vec<u8> {
            let mut out = total_len.to_le_bytes().to_vec();
            out.extend_from_slice(&flags.to_le_bytes());
            out.extend_from_slice(data);
            out
        }

        #[test]
        fn fastpath_bitmap_update_is_delivered_without_an_ack() {
            let (mut session, inbox, sent) = session();
            let mut payload = u16s(&[UPDATETYPE_BITMAP]);
            payload.extend_from_slice(&bitmap_update_body(&[one_pixel_rect(1, 1)]));
            inbox.borrow_mut().extend(fastpath_frame(&fp_update(
                FASTPATH_UPDATETYPE_BITMAP,
                &payload,
            )));
            match recv_event_ready(&mut session).unwrap() {
                RdpEvent::Bitmap(b) => {
                    assert_eq!(b.len(), 1);
                    assert_eq!(b[0].data, [0xAB; 4]);
                }
                _ => panic!("expected a bitmap"),
            }
            assert!(sent.borrow().is_empty());
        }

        /// The legacy path names no frame, so a message that painted is the
        /// picture a frontend counts: after its bitmaps, once, with the
        /// codecs its rects came in, and none for a message that painted
        /// nothing.
        #[test]
        fn a_message_of_bitmaps_is_followed_by_its_count_as_one_picture() {
            let (mut session, inbox, _) = session();
            // Two rects in one fast-path PDU: uncompressed, and Interleaved
            // RLE at 16 bits a pixel (a white run of one pixel).
            let rle = BITMAP_COMPRESSION | NO_BITMAP_COMPRESSION_HDR;
            let mut white = u16s(&[0, 0, 0, 0, 1, 1, 16, rle, 1]);
            white.push(0xFD);
            let mut payload = u16s(&[UPDATETYPE_BITMAP]);
            payload.extend_from_slice(&bitmap_update_body(&[one_pixel_rect(1, 1), white]));
            inbox.borrow_mut().extend(fastpath_frame(&fp_update(
                FASTPATH_UPDATETYPE_BITMAP,
                &payload,
            )));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Bitmap(b) if b.len() == 2
            ));
            let painted = recv_painted(&mut session);
            assert_eq!(painted.pictures, 1);
            assert_eq!(
                painted.codecs.names().collect::<Vec<_>>(),
                ["Uncompressed", "RLE"]
            );
            recv_event_pends(&mut session);

            // A PDU that paints nothing counts nothing.
            inbox.borrow_mut().extend(fastpath_frame(&fp_update(
                FASTPATH_UPDATETYPE_PTR_NULL,
                &[],
            )));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Pointer(PointerEvent::Hide)
            ));
            recv_event_pends(&mut session);
        }

        #[test]
        fn a_large_fastpath_bitmap_counts_as_a_screen_refresh() {
            let (mut session, inbox, _) = session();
            let mut payload = u16s(&[UPDATETYPE_BITMAP]);
            // 250x250 cannot travel uncompressed (bitmapLength is a UINT16),
            // so an RLE rect: a 16-bpp stream of one background run, which
            // the decoder fills out to the rect's size.
            let body = [0x00, 0xFF, 0xFF];
            let mut rect = u16s(&[
                0,
                0,
                249,
                249,
                250,
                250,
                16,
                BITMAP_COMPRESSION | NO_BITMAP_COMPRESSION_HDR,
                body.len() as u16,
            ]);
            rect.extend_from_slice(&body);
            payload.extend_from_slice(&bitmap_update_body(&[rect]));
            let frame = fp_update(FASTPATH_UPDATETYPE_BITMAP, &payload);
            // Split into FIRST + LAST, as a large update arrives.
            let (a, b) = frame[3..].split_at(10);
            let mut first = vec![0x20 | FASTPATH_UPDATETYPE_BITMAP];
            first.extend_from_slice(&(a.len() as u16).to_le_bytes());
            first.extend_from_slice(a);
            let mut last = vec![0x10 | FASTPATH_UPDATETYPE_BITMAP];
            last.extend_from_slice(&(b.len() as u16).to_le_bytes());
            last.extend_from_slice(b);
            inbox.borrow_mut().extend(fastpath_frame(&first));
            recv_event_pends(&mut session);
            assert_eq!(session.frag_buf.len(), a.len());
            inbox.borrow_mut().extend(fastpath_frame(&last));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Bitmap(b) if b[0].width == 250
            ));
            assert!(session.frag_buf.is_empty());
        }

        #[test]
        fn surface_frame_end_markers_are_acknowledged_before_the_bitmaps_are_delivered() {
            let (mut session, inbox, sent) = session();
            let mut cmds = frame_marker(0, 7);
            cmds.extend_from_slice(&frame_marker(SURFCMD_FRAMEACTION_END, 7));
            cmds.extend_from_slice(&frame_marker(SURFCMD_FRAMEACTION_END, 8));
            inbox.borrow_mut().extend(fastpath_frame(&fp_update(
                FASTPATH_UPDATETYPE_SURFCMDS,
                &cmds,
            )));
            // No bitmap came out of it: recv_event acks and keeps waiting.
            recv_event_pends(&mut session);
            let acks: Vec<u32> = sent.borrow().iter().map(|f| frame_ack_id(f)).collect();
            assert_eq!(acks, [7, 8]);
            assert!(session.pending_acks.is_empty());
        }

        #[test]
        fn acks_left_over_from_a_cancelled_call_are_flushed_first() {
            let (mut session, _, sent) = session();
            session.pending_acks.extend([3, 4]);
            recv_event_pends(&mut session);
            let acks: Vec<u32> = sent.borrow().iter().map(|f| frame_ack_id(f)).collect();
            assert_eq!(acks, [3, 4]);
            assert!(session.pending_acks.is_empty());
        }

        /// A fast-path update is per-PDU detail, so `trace` (Logging
        /// conventions): at `debug` the wasm handed one line a pointer change
        /// or a FIRST fragment to the card's Details, which keeps 2,000, and
        /// they pushed out the login's own lines (audit 2026-10-22).
        #[test]
        fn fast_path_updates_log_nothing_above_trace() {
            crate::test_log::install();
            let (mut session, inbox, _) = session();
            inbox.borrow_mut().extend(fastpath_frame(&fp_update(
                FASTPATH_UPDATETYPE_CACHED,
                &[7, 0],
            )));
            let mut first = vec![(FASTPATH_UPDATETYPE_BITMAP & 0x0F) | (0x02 << 4)];
            first.extend_from_slice(&2u16.to_le_bytes());
            first.extend_from_slice(&[1, 0]);
            inbox.borrow_mut().extend(fastpath_frame(&first));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Pointer(PointerEvent::Cached(7))
            ));
            recv_event_pends(&mut session);
            assert_eq!(crate::test_log::records_above_trace(), []);
        }

        #[test]
        fn pointer_updates_are_delivered_as_pointer_events() {
            let (mut session, inbox, _) = session();
            let mut updates = fp_update(FASTPATH_UPDATETYPE_PTR_NULL, &[]);
            updates.extend_from_slice(&fp_update(FASTPATH_UPDATETYPE_CACHED, &[5, 0]));
            inbox.borrow_mut().extend(fastpath_frame(&updates));
            // One PDU, two pointer updates: both are delivered, in order
            // (CL-3: the last one used to win).
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Pointer(PointerEvent::Hide)
            ));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Pointer(PointerEvent::Cached(5))
            ));
            inbox.borrow_mut().extend(fastpath_frame(&fp_update(
                FASTPATH_UPDATETYPE_PTR_NULL,
                &[],
            )));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Pointer(PointerEvent::Hide)
            ));
            // A Large Pointer update (MS-RDPBCGR 2.2.9.1.2.1.11), then the
            // Cached Pointer update naming its slot, as grd sends a cursor
            // over 96 px (PROTO-012): the shape, then the slot.
            let xor = vec![0x7F; 100 * 10 * 4];
            let mut updates = fp_update(
                FASTPATH_UPDATETYPE_LARGE_POINTER,
                &large_pointer([32, 4, 50, 5, 100, 10], &xor, &[]),
            );
            updates.extend_from_slice(&fp_update(FASTPATH_UPDATETYPE_CACHED, &[4, 0]));
            inbox.borrow_mut().extend(fastpath_frame(&updates));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Pointer(PointerEvent::Update {
                    idx: 4,
                    width: 100,
                    height: 10,
                    ..
                })
            ));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Pointer(PointerEvent::Cached(4))
            ));
            recv_event_pends(&mut session);
        }

        /// CL-3 (inventory 2026-10-17): a pointer in a fast-path PDU hid
        /// that PDU's bitmaps. Both come out: the bitmaps, then the pointer.
        #[test]
        fn a_pointer_does_not_hide_the_bitmaps_of_its_pdu() {
            let (mut session, inbox, _) = session();
            let mut payload = u16s(&[UPDATETYPE_BITMAP]);
            payload.extend_from_slice(&bitmap_update_body(&[one_pixel_rect(1, 1)]));
            let mut updates = fp_update(FASTPATH_UPDATETYPE_BITMAP, &payload);
            updates.extend_from_slice(&fp_update(FASTPATH_UPDATETYPE_PTR_NULL, &[]));
            inbox.borrow_mut().extend(fastpath_frame(&updates));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Bitmap(b) if b.len() == 1
            ));
            assert_eq!(recv_painted(&mut session).pictures, 1);
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Pointer(PointerEvent::Hide)
            ));
            recv_event_pends(&mut session);
        }

        #[test]
        fn slow_path_bitmap_updates_are_delivered() {
            let (mut session, inbox, _) = session();
            let mut body = u16s(&[UPDATETYPE_BITMAP]);
            body.extend_from_slice(&bitmap_update_body(&[one_pixel_rect(1, 1)]));
            let pdu = build_data_pdu(0x0001_0001, IO_CHANNEL, PDUTYPE2_UPDATE, &body);
            inbox.borrow_mut().extend(mcs_indication(IO_CHANNEL, &pdu));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Bitmap(b) if b.len() == 1
            ));
            let painted = recv_painted(&mut session);
            assert_eq!(painted.pictures, 1);
            assert_eq!(painted.codecs.names().collect::<Vec<_>>(), ["Uncompressed"]);

            // Other update types, and a bitmap update with no rects, are skipped.
            let pdu = build_data_pdu(0x0001_0001, IO_CHANNEL, PDUTYPE2_UPDATE, &u16s(&[0x0002]));
            inbox.borrow_mut().extend(mcs_indication(IO_CHANNEL, &pdu));
            let pdu = build_data_pdu(
                0x0001_0001,
                IO_CHANNEL,
                PDUTYPE2_UPDATE,
                &u16s(&[UPDATETYPE_BITMAP, 0]),
            );
            inbox.borrow_mut().extend(mcs_indication(IO_CHANNEL, &pdu));
            recv_event_pends(&mut session);
            assert!(inbox.borrow().is_empty());
        }

        /// One MCS Send Data Indication may carry several Share Control
        /// PDUs, each the length its `totalLength` says (MS-RDPBCGR
        /// 2.2.8.1.1.1.1); the inventory of 2026-10-17 found only the first
        /// was read. An error-info PDU ahead of two bitmap updates in one
        /// indication: both updates come out, in order.
        #[test]
        fn every_share_control_pdu_in_one_indication_is_read() {
            let (mut session, inbox, _) = session();
            let first = build_data_pdu(0x0001_0001, IO_CHANNEL, 0x2F, &0u32.to_le_bytes());
            let mut body = u16s(&[UPDATETYPE_BITMAP]);
            body.extend_from_slice(&bitmap_update_body(&[one_pixel_rect(1, 1)]));
            let second = build_data_pdu(0x0001_0001, IO_CHANNEL, PDUTYPE2_UPDATE, &body);
            let mut body = u16s(&[UPDATETYPE_BITMAP]);
            body.extend_from_slice(&bitmap_update_body(&[one_pixel_rect(2, 2)]));
            let third = build_data_pdu(0x0001_0001, IO_CHANNEL, PDUTYPE2_UPDATE, &body);
            inbox
                .borrow_mut()
                .extend(mcs_indication(IO_CHANNEL, &[first, second, third].concat()));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Bitmap(b) if b.len() == 1 && b[0].width == 1
            ));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Bitmap(b) if b.len() == 1 && b[0].width == 2
            ));
            // One indication is one message of the server's: one picture.
            assert_eq!(recv_painted(&mut session).pictures, 1);
            recv_event_pends(&mut session);
            assert!(inbox.borrow().is_empty());
        }

        /// A `totalLength` the walk cannot follow ends the indication there:
        /// one below the header's six bytes, one past what came, and 0x8000,
        /// a T.128 FlowPDU that MUST be ignored (2.2.8.1.1.1.1). What
        /// preceded it was read; the PDU itself and the rest are not.
        #[test]
        fn a_share_control_pdu_with_a_bad_total_length_ends_the_indication() {
            crate::test_log::install();
            let (mut session, inbox, _) = session();
            let mut body = u16s(&[UPDATETYPE_BITMAP]);
            body.extend_from_slice(&bitmap_update_body(&[one_pixel_rect(1, 1)]));
            let bitmap = build_data_pdu(0x0001_0001, IO_CHANNEL, PDUTYPE2_UPDATE, &body);
            for bad in [0u16, 5, 0x8000, u16::MAX] {
                let mut cut = bitmap.clone();
                cut[..2].copy_from_slice(&bad.to_le_bytes());
                // Second: the first comes out, the cut one and what follows do not.
                inbox.borrow_mut().extend(mcs_indication(
                    IO_CHANNEL,
                    &[bitmap.clone(), cut.clone(), bitmap.clone()].concat(),
                ));
                assert!(
                    matches!(
                        recv_event_ready(&mut session).unwrap(),
                        RdpEvent::Bitmap(b) if b.len() == 1
                    ),
                    "totalLength {bad:#06x}"
                );
                assert_eq!(recv_painted(&mut session).pictures, 1);
                recv_event_pends(&mut session);
                // First: nothing comes out of the indication.
                inbox
                    .borrow_mut()
                    .extend(mcs_indication(IO_CHANNEL, &[cut, bitmap.clone()].concat()));
                recv_event_pends(&mut session);
                assert!(inbox.borrow().is_empty());
            }
            let warnings: Vec<String> = crate::test_log::records()
                .into_iter()
                .filter(|(l, _)| *l == log::Level::Warn)
                .map(|(_, m)| m)
                .collect();
            // Two warnings each for 0, 5 and 0xFFFF; a FlowPDU is not a warning.
            assert_eq!(warnings.len(), 6, "{warnings:?}");
            assert!(warnings
                .iter()
                .all(|w| w.starts_with("[client] Share Control PDU totalLength=")));
        }

        /// CH-50 (inventory 2026-10-17): the session goes on after a Set
        /// Error Info, so it is not an `error` line: ERRINFO_NONE at debug,
        /// every other code a warning naming it (MS-RDPBCGR 2.2.5.1.1).
        #[test]
        fn error_info_pdus_are_logged_by_code_and_skipped() {
            crate::test_log::install();
            let (mut session, inbox, sent) = session();
            for code in [5u32, 0] {
                let pdu = build_data_pdu(0x0001_0001, IO_CHANNEL, 0x2F, &code.to_le_bytes());
                inbox.borrow_mut().extend(mcs_indication(IO_CHANNEL, &pdu));
            }
            recv_event_pends(&mut session);
            assert!(sent.borrow().is_empty());
            let records = crate::test_log::records();
            assert!(!records.iter().any(|(l, _)| *l == log::Level::Error));
            assert!(records.iter().any(|(l, m)| *l == log::Level::Warn
                && m == "[client] Set Error Info PDU: errorInfo=0x00000005: another user connected to the server, forcing the disconnection of the current connection (ERRINFO_DISCONNECTED_BY_OTHERCONNECTION, 0x00000005)"));
            assert!(records.iter().any(|(l, m)| *l == log::Level::Debug
                && m == "[client] Set Error Info PDU: errorInfo=0x00000000: no error has occurred (ERRINFO_NONE, 0x00000000)"));
        }

        /// COR-006 (D-11): a server that ends a session says why in a Set
        /// Error Info PDU just before it disconnects (MS-RDPBCGR 2.2.5.1.1),
        /// and the session keeps the last code it read, so the end is
        /// `Disconnected` with the specification's meaning rather than
        /// `Closed`, on this read and on any after it. Without the PDU, or
        /// with ERRINFO_NONE, the end is `Closed` as before.
        #[test]
        fn a_set_error_info_before_the_disconnect_is_the_sessions_end_reason() {
            let ultimatum = x224_data(&[0x21, 0x80]);
            let error_info = |code: u32| {
                mcs_indication(
                    IO_CHANNEL,
                    &build_data_pdu(0x0001_0001, IO_CHANNEL, 0x2F, &code.to_le_bytes()),
                )
            };
            let (mut rdp, inbox, _) = session();
            inbox.borrow_mut().extend(error_info(0x0C));
            // A server hangs up once; the scripted one is told twice so the
            // second read ends the same way the first did.
            inbox.borrow_mut().extend(ultimatum.clone());
            inbox.borrow_mut().extend(ultimatum.clone());
            for _ in 0..2 {
                let Err(end) = block_on(rdp.recv_event()) else {
                    panic!("the ultimatum ends the session");
                };
                assert!(
                    matches!(end, RdpError::Disconnected(ErrorInfo(0x0C))),
                    "{end:?}"
                );
                assert_eq!(
                    end.to_string(),
                    "the server ended the session: the disconnection was initiated by the user logging off his or her session on the server (ERRINFO_LOGOFF_BY_USER, 0x0000000c)"
                );
            }
            let (mut rdp, inbox, _) = session();
            inbox.borrow_mut().extend(ultimatum.clone());
            assert!(matches!(block_on(rdp.recv_event()), Err(RdpError::Closed)));
            let (mut rdp, inbox, _) = session();
            inbox.borrow_mut().extend(error_info(0));
            inbox.borrow_mut().extend(ultimatum);
            assert!(matches!(block_on(rdp.recv_event()), Err(RdpError::Closed)));
        }

        /// One MCS indication carries as many Share Control PDUs as fit
        /// (MS-RDPBCGR 2.2.8.1.1.1.1), some 2,978 Status Info PDUs in
        /// 64 KiB, and the walk wrote a line for each, every one at `debug`
        /// or above and so a row of the page's Logs. Its lines are one
        /// message's now (CLAUDE.md, Logging conventions): each kind's
        /// first 16, then one line counting the rest, and the next
        /// indication starts over. What each PDU does is unchanged: every
        /// status reaches the stage sink, the last code is the session's
        /// reason, and every Demand Active is answered (R3-03,
        /// docs/audit/2026-11-06-release-review/).
        #[test]
        fn one_indications_share_pdus_write_a_bounded_number_of_lines() {
            use crate::protocol::pdu::PDUTYPE2_STATUS_INFO_PDU;
            use std::cell::RefCell;
            crate::test_log::install();
            let (mut session, inbox, sent) = session();
            let stages: Rc<RefCell<Vec<Stage>>> = Rc::default();
            session.stage_sink = Some(Rc::new({
                let stages = stages.clone();
                move |stage| stages.borrow_mut().push(stage)
            }));
            let share = 0x0001_0001;
            let mut pdus = Vec::new();
            for n in 0..100u32 {
                let status = (0x400 + n).to_le_bytes();
                pdus.push(build_data_pdu(
                    share,
                    IO_CHANNEL,
                    PDUTYPE2_STATUS_INFO_PDU,
                    &status,
                ));
                pdus.push(build_data_pdu(
                    share,
                    IO_CHANNEL,
                    0x2F,
                    &(n + 1).to_le_bytes(),
                ));
                pdus.push(build_data_pdu(share, IO_CHANNEL, 0x2F, &0u32.to_le_bytes()));
                pdus.push(deactivate_all(share));
                pdus.push(ShareControlHeader::build(
                    PDUTYPE_CONFIRMACTIVEPDU,
                    IO_CHANNEL,
                    0,
                ));
            }
            for _ in 0..20 {
                pdus.push(demand_active(share));
            }
            inbox
                .borrow_mut()
                .extend(mcs_indication(IO_CHANNEL, &pdus.concat()));
            recv_event_pends(&mut session);

            let records = crate::test_log::records();
            for (level, start, kind, more) in [
                (
                    log::Level::Debug,
                    "[client] server status 0x",
                    "server status",
                    84,
                ),
                (
                    log::Level::Warn,
                    "[client] Set Error Info PDU",
                    "Set Error Info",
                    84,
                ),
                (
                    log::Level::Debug,
                    "[client] Set Error Info PDU",
                    "ERRINFO_NONE",
                    84,
                ),
                (
                    log::Level::Debug,
                    "[recv_event] Deactivate All",
                    "Deactivate All",
                    84,
                ),
                (
                    log::Level::Debug,
                    "[recv_event] unhandled pdu_type",
                    "unhandled share PDU",
                    84,
                ),
                (
                    log::Level::Debug,
                    "[recv_event] Demand Active",
                    "Demand Active",
                    4,
                ),
                (
                    log::Level::Debug,
                    "[client] Confirm Active sent",
                    "Confirm Active",
                    4,
                ),
            ] {
                let written = records
                    .iter()
                    .filter(|(l, m)| *l == level && m.starts_with(start))
                    .count();
                assert_eq!(written, 16, "{kind}: {records:?}");
                let count =
                    format!("[client] {more} more {kind} lines in this message, not written");
                let counted = records
                    .iter()
                    .filter(|(l, m)| *l == level && *m == count)
                    .count();
                assert_eq!(counted, 1, "{count}: {records:?}");
            }
            assert_eq!(stages.borrow().len(), 100, "every status heard");
            assert_eq!(
                session.last_error_info,
                Some(ErrorInfo(100)),
                "the last code"
            );
            assert_eq!(sent.borrow().len(), 20 * 5, "every Demand Active answered");
            assert!(session.awaiting_fontmap);

            crate::test_log::install();
            inbox
                .borrow_mut()
                .extend(mcs_indication(IO_CHANNEL, &deactivate_all(share)));
            recv_event_pends(&mut session);
            assert_eq!(
                crate::test_log::records_above_trace().len(),
                1,
                "the next indication writes its first line of a kind"
            );
        }

        /// The Font Map that ends a reactivation (MS-RDPBCGR 1.3.1.3) is
        /// answered with a Suppress Output PDU allowing display updates
        /// (2.2.11.3.1), whose line was written outside the indication's
        /// count, so one indication of a hundred (Demand Active, Font Map)
        /// pairs wrote a hundred. It is one of the message's lines now,
        /// and every reactivation is still answered (Q1-05,
        /// docs/audit/2026-11-06-release-review/).
        #[test]
        fn one_indications_reactivations_write_a_bounded_number_of_suppress_output_lines() {
            crate::test_log::install();
            let (mut session, inbox, sent) = session();
            let share = 0x0001_0001;
            let fontmap = build_data_pdu(share, IO_CHANNEL, PDUTYPE2_FONTMAP, &[0; 8]);
            let pair = [demand_active(share), fontmap].concat();
            inbox
                .borrow_mut()
                .extend(mcs_indication(IO_CHANNEL, &pair.repeat(100)));
            recv_event_pends(&mut session);

            let records = crate::test_log::records_above_trace();
            let written = records
                .iter()
                .filter(|(l, m)| {
                    *l == log::Level::Debug && m.starts_with("[client] sending SuppressOutput")
                })
                .count();
            assert_eq!(written, 16, "{records:?}");
            let count = "[client] 84 more Suppress Output lines in this message, not written";
            let counted = records
                .iter()
                .filter(|(l, m)| *l == log::Level::Debug && m == count)
                .count();
            assert_eq!(counted, 1, "{records:?}");
            let allowed = sent
                .borrow()
                .iter()
                .filter(|f| share_control(f) == (PDUTYPE_DATAPDU, Some(PDUTYPE2_SUPPRESS_OUTPUT)))
                .count();
            assert_eq!(allowed, 100, "every reactivation answered");
            assert!(!session.awaiting_fontmap);
        }

        /// A slow-path Update PDU (MS-RDPBCGR 2.2.9.1.1.3) of one I/O
        /// channel indication.
        fn slow_path_update(rect: Vec<u8>) -> Vec<u8> {
            let mut body = u16s(&[UPDATETYPE_BITMAP]);
            body.extend_from_slice(&bitmap_update_body(&[rect]));
            build_data_pdu(0x0001_0001, IO_CHANNEL, PDUTYPE2_UPDATE, &body)
        }

        /// Every slow-path Update PDU of an indication had a budget of its
        /// own, and with it a count of lines, so the indication's bitmap
        /// lines were bounded by how many PDUs fit: a hundred rects, each
        /// running past its PDU, wrote a hundred warnings, every one a row
        /// of the page's Logs. The indication's Update PDUs share one
        /// budget now, as a fast-path PDU's updates do, so its bitmap lines
        /// are one message's (CLAUDE.md, Logging conventions; Q2-08,
        /// docs/audit/2026-11-06-release-review/).
        #[test]
        fn one_indications_update_pdus_write_a_bounded_number_of_bitmap_lines() {
            use crate::client::bitmap_update::tests::{assert_bounded, Kind};
            crate::test_log::install();
            let (mut session, inbox, _) = session();
            // A TS_BITMAP_DATA whose bitmapLength, 1, runs past its PDU,
            // which ends with the header (2.2.9.1.1.3.1.2.2).
            let past = slow_path_update(u16s(&[0, 0, 0, 0, 1, 1, 32, 0, 1]));
            inbox
                .borrow_mut()
                .extend(mcs_indication(IO_CHANNEL, &past.repeat(100)));
            recv_event_pends(&mut session);
            assert_bounded(&[Kind {
                starts: "[bitmap] bitmap_len=1 exceeds remaining data",
                target: "remo_core::client::bitmap_update",
                level: log::Level::Warn,
                name: "bitmap rect past its update",
                sent: 100,
            }]);
        }

        /// DEC-011's budget bounded what an Update PDU's rects decode to,
        /// and an indication carries as many Update PDUs as fit: 40-byte
        /// PDUs of one zero-length RLE rect of 4096 x 2048 at 24 bpp, a
        /// whole zero tile of 24 MiB each, asked some 38 GiB of one 64 KiB
        /// indication, every bitmap held in `pending_events` before the
        /// first was handed out. The indication's Update PDUs share one
        /// budget now, `MAX_UPDATE_BYTES` as a fast-path PDU's updates do:
        /// a rect past it is skipped unallocated, one warning says so for
        /// the indication, and the walk goes on, each PDU's bitmaps still
        /// an event of their own, in order (BUG-010; Q2-08,
        /// docs/audit/2026-11-06-release-review/).
        #[test]
        fn one_indications_update_pdus_share_one_decoded_bytes_budget() {
            crate::test_log::install();
            let (mut session, inbox, _) = session();
            let large = |flags: u16, data: &[u8]| {
                let mut rect = u16s(&[0, 0, 4095, 2047, 4096, 2048, 24, flags, data.len() as u16]);
                rect.extend_from_slice(data);
                rect
            };
            let mut pdus = vec![slow_path_update(one_pixel_rect(1, 1))];
            // Ten charges of 24 MiB, 240 of the budget's 256: each rect is
            // charged before it is decoded and then refused unallocated,
            // its four bytes too few for its rows.
            pdus.extend(std::iter::repeat_n(slow_path_update(large(0, &[0; 4])), 10));
            // A zero-length RLE stream, which decodes to a whole zero tile
            // of 24 MiB: more than the 16 left.
            pdus.push(slow_path_update(large(
                BITMAP_COMPRESSION | NO_BITMAP_COMPRESSION_HDR,
                &[],
            )));
            pdus.push(slow_path_update(one_pixel_rect(2, 2)));
            inbox
                .borrow_mut()
                .extend(mcs_indication(IO_CHANNEL, &pdus.concat()));
            let mut events = Vec::new();
            for _ in 0..2 {
                let RdpEvent::Bitmap(bitmaps) = recv_event_ready(&mut session).unwrap() else {
                    panic!("a bitmap event");
                };
                events.push(
                    bitmaps
                        .iter()
                        .map(|b| (b.width, b.height))
                        .collect::<Vec<_>>(),
                );
            }
            assert_eq!(
                events,
                [[(1, 1)], [(2, 2)]],
                "each PDU's bitmaps an event, and the rect past the budget not decoded"
            );
            // The rects refused and the one dropped are of no picture's codec.
            let painted = recv_painted(&mut session);
            assert_eq!(painted.pictures, 1);
            assert_eq!(painted.codecs.names().collect::<Vec<_>>(), ["Uncompressed"]);
            recv_event_pends(&mut session);
            let dropped: Vec<_> = crate::test_log::records()
                .into_iter()
                .filter(|(_, m)| m.contains(" dropped: they would decode past "))
                .collect();
            assert_eq!(
                dropped,
                [(
                    log::Level::Warn,
                    "[bitmap] 1 rects of one message dropped: they would decode past the \
                     268435456 bytes one message may"
                        .to_owned()
                )]
            );
        }

        #[test]
        fn malformed_headers_and_unknown_pdus_are_skipped_with_a_log_line() {
            crate::test_log::install();
            let (mut session, inbox, sent) = session();
            let mut inbox_mut = inbox.borrow_mut();
            // ShareControlHeader too short
            inbox_mut.extend(mcs_indication(IO_CHANNEL, &[1, 2, 3]));
            // Data PDU with a truncated ShareDataHeader (its totalLength
            // true to the six bytes sent, or the walk refuses it unread)
            inbox_mut.extend(mcs_indication(
                IO_CHANNEL,
                &ShareControlHeader::build(PDUTYPE_DATAPDU, IO_CHANNEL, 0),
            ));
            // Demand Active without a share id
            inbox_mut.extend(mcs_indication(
                IO_CHANNEL,
                &ShareControlHeader::build(PDUTYPE_DEMANDACTIVEPDU, IO_CHANNEL, 0),
            ));
            // An unhandled type (Confirm Active from the server makes no sense)
            inbox_mut.extend(mcs_indication(
                IO_CHANNEL,
                &ShareControlHeader::build(PDUTYPE_CONFIRMACTIVEPDU, IO_CHANNEL, 0),
            ));
            drop(inbox_mut);
            recv_event_pends(&mut session);
            assert!(inbox.borrow().is_empty());
            assert!(sent.borrow().is_empty());
            assert_eq!(session.share_id, 0x0001_0001);
            let warnings: Vec<String> = crate::test_log::records()
                .into_iter()
                .filter(|(l, _)| *l == log::Level::Warn)
                .map(|(_, m)| m)
                .collect();
            assert_eq!(warnings.len(), 3, "{warnings:?}");
            assert!(warnings[0].starts_with("[recv_event] ShareControlHeader parse error"));
            assert!(warnings[1].starts_with("[recv_event] ShareDataHeader parse error"));
            assert_eq!(warnings[2], "[recv_event] Demand Active too short, ignored");
        }

        /// A Server Redirection PDU (MS-RDPBCGR 2.2.13.1) with the given flags
        /// and fields, already wrapped in its ShareControlHeader.
        fn redirect_pdu(redir_flags: u32, fields: &[&[u8]]) -> Vec<u8> {
            let mut packet = Vec::new();
            packet.extend_from_slice(&SEC_REDIRECTION_PKT.to_le_bytes()); // flags
            let mut rest = 0x0000_0099u32.to_le_bytes().to_vec(); // sessionID
            rest.extend_from_slice(&redir_flags.to_le_bytes());
            for f in fields {
                rest.extend_from_slice(&(f.len() as u32).to_le_bytes());
                rest.extend_from_slice(f);
            }
            packet.extend_from_slice(&((rest.len() + 4) as u16).to_le_bytes()); // length
            packet.extend_from_slice(&rest);
            let mut body = vec![0, 0]; // pad2Octets
            body.extend_from_slice(&packet);
            [
                ShareControlHeader::build(PDUTYPE_SERVER_REDIR_PKT, IO_CHANNEL, body.len()),
                body,
            ]
            .concat()
        }

        #[test]
        fn a_server_redirection_ends_the_session_with_a_redirect_event() {
            crate::test_log::install();
            let (mut session, inbox, _) = session();
            let user: Vec<u8> = "bob\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
            let pdu = redirect_pdu(
                LB_LOAD_BALANCE_INFO | LB_USERNAME,
                &[b"Cookie: msts=1\r\n", &user],
            );
            inbox.borrow_mut().extend(mcs_indication(IO_CHANNEL, &pdu));
            match recv_event_ready(&mut session).unwrap() {
                RdpEvent::Redirect(r) => {
                    assert_eq!(r.session_id, 0x99);
                    assert_eq!(r.username.as_deref(), Some("bob"));
                    assert_eq!(
                        r.load_balance_info.as_deref(),
                        Some(&b"Cookie: msts=1\r\n"[..])
                    );
                    assert_eq!(r.target_host(), None);
                }
                _ => panic!("expected a redirect"),
            }
            let info: Vec<String> = crate::test_log::records()
                .into_iter()
                .filter(|(l, _)| *l == log::Level::Info)
                .map(|(_, m)| m)
                .collect();
            assert_eq!(info.len(), 1);
            assert!(
                info[0].starts_with("[client] server redirection received: session_id=0x00000099")
            );
            assert!(info[0].contains("routing_token=16 bytes password=0 chars"));
            // The redirect's user by its length only: after grd's handover it
            // is half of a one-time credential (CLAUDE.md, Logging
            // conventions).
            assert!(info[0].contains("user=3 chars"), "{}", info[0]);
            assert!(!info[0].contains("bob"), "{}", info[0]);
        }

        #[test]
        fn informational_and_malformed_redirections_are_ignored() {
            crate::test_log::install();
            let (mut session, inbox, _) = session();
            inbox.borrow_mut().extend(mcs_indication(
                IO_CHANNEL,
                &redirect_pdu(LB_NOREDIRECT, &[]),
            ));
            // A body cut short under a header true to it: the walk hands it
            // on and the redirect parser is what refuses it.
            let whole = redirect_pdu(LB_USERNAME, &[]);
            let body = &whole[6..whole.len() - 2];
            let malformed = [
                ShareControlHeader::build(PDUTYPE_SERVER_REDIR_PKT, IO_CHANNEL, body.len()),
                body.to_vec(),
            ]
            .concat();
            inbox
                .borrow_mut()
                .extend(mcs_indication(IO_CHANNEL, &malformed));
            recv_event_pends(&mut session);
            let records = crate::test_log::records();
            assert!(records.iter().any(|(l, m)| *l == log::Level::Info
                && m.starts_with("[client] informational server redirection ignored")));
            assert!(records.iter().any(|(l, m)| *l == log::Level::Warn
                && m.starts_with("[client] malformed server redirection PDU ignored")));
        }

        #[test]
        fn a_disconnect_ultimatum_closes_and_an_empty_pdu_is_a_protocol_error() {
            let (mut session, inbox, _) = session();
            let mut frame = vec![0x03, 0x00, 0x00, 0x0B, 0x02, 0xF0, 0x80];
            frame.extend_from_slice(&[8 << 2, 0x00, 0x00, 0x00]); // DPum, reason
            inbox.borrow_mut().extend(frame);
            assert!(matches!(
                recv_event_ready(&mut session),
                Err(RdpError::Closed)
            ));

            inbox
                .borrow_mut()
                .extend([0x03, 0x00, 0x00, 0x07, 0x02, 0xF0, 0x80]);
            assert!(matches!(
                recv_event_ready(&mut session),
                Err(RdpError::Protocol(m)) if m == "MCS recv_data: empty"
            ));
        }

        #[test]
        fn pending_events_and_audio_are_delivered_before_reading_the_network() {
            let (mut session, inbox, _) = session();
            session.pending_events.push_back(RdpEvent::Resize {
                width: 640,
                height: 480,
                monitors: vec![],
            });
            session.pending_events.push_back(RdpEvent::Deactivated);
            session
                .pending_audio
                .push_back(crate::protocol::rdpsnd::AudioEvent {
                    format: AudioFormat {
                        channels: 2,
                        sample_rate: 44_100,
                        bits_per_sample: 16,
                        codec: crate::protocol::rdpsnd::AudioCodec::Pcm,
                    },
                    data: vec![1, 2],
                });
            // The inbox holds a DPum that must not be read yet.
            let mut frame = vec![0x03, 0x00, 0x00, 0x0B, 0x02, 0xF0, 0x80];
            frame.extend_from_slice(&[8 << 2, 0x00, 0x00, 0x00]);
            inbox.borrow_mut().extend(frame);

            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Resize {
                    width: 640,
                    height: 480,
                    ..
                }
            ));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Deactivated
            ));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Audio { format, data } if format.channels == 2 && data == [1, 2]
            ));
            assert!(matches!(
                recv_event_ready(&mut session),
                Err(RdpError::Closed)
            ));
        }

        /// An RDP_RTT_REQUEST (MS-RDPBCGR 2.2.14.1.1) on the message channel.
        fn rtt_request(seq: u16) -> Vec<u8> {
            let mut pdu = SEC_AUTODETECT_REQ.to_le_bytes().to_vec();
            pdu.extend_from_slice(&[0, 0, 0x06, 0x00]);
            pdu.extend_from_slice(&seq.to_le_bytes());
            pdu.extend_from_slice(&0x0001u16.to_le_bytes());
            pdu
        }

        #[test]
        fn the_servers_network_result_is_kept_for_the_page() {
            // docs/design/2026-11-04-typing-modes.md: the round trip the
            // server measured, which the browser's Automatic typing reads.
            use crate::protocol::autodetect::{NetworkCharacteristics, NetworkSeen};
            use std::cell::RefCell;
            use std::rc::Rc;
            let (mut session, inbox, sent) = session();
            session.msg_channel = Some(MSG_CHANNEL);
            assert_eq!(session.network(), None, "nothing before a result");
            // The sink hears each as it is handled, whether or not an event
            // follows: on a still desktop none does (the maintainer's look
            // of 2026-11-04, the round trip's line stopping).
            let heard: Rc<RefCell<Vec<NetworkSeen>>> = Rc::default();
            session.network_sink = Some(Rc::new({
                let heard = heard.clone();
                move |seen| heard.borrow_mut().push(seen)
            }));
            // A result is a measurement once the server has asked for a
            // round trip (SC-18), so the request comes first.
            inbox
                .borrow_mut()
                .extend(mcs_indication(MSG_CHANNEL, &rtt_request(6)));
            recv_event_pends(&mut session);
            assert_eq!(sent.borrow().len(), 1, "the request's answer");
            let mut pdu = SEC_AUTODETECT_REQ.to_le_bytes().to_vec();
            pdu.extend_from_slice(&[0, 0, 0x12, 0x00]);
            pdu.extend_from_slice(&7u16.to_le_bytes());
            pdu.extend_from_slice(&0x08C0u16.to_le_bytes());
            for field in [3u32, 121_320, 950] {
                pdu.extend_from_slice(&field.to_le_bytes());
            }
            inbox.borrow_mut().extend(mcs_indication(MSG_CHANNEL, &pdu));
            recv_event_pends(&mut session);
            assert_eq!(sent.borrow().len(), 1, "a result needs no answer");
            assert_eq!(session.network_results(), 1);
            assert_eq!(session.rtt_requests(), 1);
            let latest = Some(NetworkCharacteristics {
                base_rtt_ms: Some(3),
                bandwidth_kbps: Some(121_320),
                average_rtt_ms: 950,
            });
            assert_eq!(
                *heard.borrow(),
                vec![
                    NetworkSeen {
                        latest: None,
                        results: 0,
                        rtt_requests: 1,
                        rtt_requests_unprompted: 0,
                        ..Default::default()
                    },
                    NetworkSeen {
                        latest,
                        results: 1,
                        rtt_requests: 1,
                        rtt_requests_unprompted: 0,
                        ..Default::default()
                    }
                ],
                "each heard once"
            );
            inbox
                .borrow_mut()
                .extend(mcs_indication(MSG_CHANNEL, &rtt_request(8)));
            recv_event_pends(&mut session);
            assert_eq!(
                heard.borrow().last(),
                Some(&NetworkSeen {
                    latest,
                    results: 1,
                    rtt_requests: 2,
                    rtt_requests_unprompted: 1,
                    ..Default::default()
                }),
                "and a request straight after the last, its result aside"
            );
            assert_eq!(
                session.network(),
                Some(NetworkCharacteristics {
                    base_rtt_ms: Some(3),
                    bandwidth_kbps: Some(121_320),
                    average_rtt_ms: 950,
                })
            );
        }

        /// A Heartbeat PDU on the message channel (MS-RDPBCGR 2.2.16.1) is
        /// counted and told to the network sink as it comes, with no event
        /// and no answer: a still desktop sends nothing else.
        #[test]
        fn a_heartbeat_on_the_message_channel_is_told_to_the_network_sink() {
            use crate::protocol::autodetect::{Heartbeat, NetworkSeen};
            use std::cell::RefCell;
            use std::rc::Rc;
            let (mut session, inbox, sent) = session();
            session.msg_channel = Some(MSG_CHANNEL);
            let heard: Rc<RefCell<Vec<NetworkSeen>>> = Rc::default();
            session.network_sink = Some(Rc::new({
                let heard = heard.clone();
                move |seen| heard.borrow_mut().push(seen)
            }));
            let beat = [0x00, 0x40, 0x00, 0x00, 0x00, 0x01, 0x08, 0x0c];
            for _ in 0..2 {
                inbox
                    .borrow_mut()
                    .extend(mcs_indication(MSG_CHANNEL, &beat));
            }
            // One cut short is none, and ends nothing.
            inbox
                .borrow_mut()
                .extend(mcs_indication(MSG_CHANNEL, &beat[..6]));
            recv_event_pends(&mut session);
            assert!(sent.borrow().is_empty(), "a heartbeat needs no answer");
            let latest = Some(Heartbeat {
                period_s: 1,
                warn_after: 8,
                reconnect_after: 12,
            });
            assert_eq!(
                heard
                    .borrow()
                    .iter()
                    .map(|seen| (seen.heartbeats, seen.heartbeat))
                    .collect::<Vec<_>>(),
                [(1, latest), (2, latest)]
            );
        }

        #[test]
        fn auto_detect_requests_on_the_message_channel_are_answered() {
            crate::test_log::install();
            let (mut session, inbox, sent) = session();
            session.msg_channel = Some(MSG_CHANNEL);
            let mut inbox_mut = inbox.borrow_mut();
            inbox_mut.extend(mcs_indication(MSG_CHANNEL, &rtt_request(0x1234)));
            // not an auto-detect request: ignored
            inbox_mut.extend(mcs_indication(MSG_CHANNEL, &[0x00, 0x00, 0x00, 0x00, 1, 2]));
            // flagged as a request but truncated: warned
            inbox_mut.extend(mcs_indication(MSG_CHANNEL, &rtt_request(1)[..6]));
            drop(inbox_mut);
            recv_event_pends(&mut session);
            let sent = sent.borrow();
            assert_eq!(sent.len(), 1);
            let (channel, payload) = mcs_request(&sent[0]);
            assert_eq!(channel, MSG_CHANNEL);
            assert_eq!(
                payload,
                crate::protocol::autodetect::build_rtt_response(0x1234)
            );
            let records = crate::test_log::records();
            assert!(records.iter().any(|(l, m)| *l == log::Level::Debug
                && m.starts_with("[client] ignoring 6 bytes on message channel 1007")));
            assert!(records.iter().any(|(l, m)| *l == log::Level::Warn
                && m.starts_with("[client] auto-detect request not understood")));
        }

        /// A Server Audio Formats PDU (MS-RDPEA 2.2.2.1) with one 16-bit
        /// stereo PCM format.
        fn server_formats() -> Vec<u8> {
            let mut body = vec![0u8; 14];
            body.extend_from_slice(&1u16.to_le_bytes()); // wNumberOfFormats
            body.push(0); // cLastBlockConfirmed
            body.extend_from_slice(&6u16.to_le_bytes()); // wVersion
            body.push(0); // bPad
            body.extend_from_slice(&u16s(&[1, 2])); // PCM, 2 channels
            body.extend_from_slice(&44_100u32.to_le_bytes());
            body.extend_from_slice(&176_400u32.to_le_bytes());
            body.extend_from_slice(&u16s(&[4, 16, 0]));
            let mut pdu = vec![0x07, 0];
            pdu.extend_from_slice(&(body.len() as u16).to_le_bytes());
            pdu.extend_from_slice(&body);
            pdu
        }

        /// A Wave2 PDU (MS-RDPEA 2.2.3.10) carrying `samples`.
        fn wave2(samples: &[u8]) -> Vec<u8> {
            let mut body = u16s(&[0x0102, 0]); // wTimeStamp, wFormatNo
            body.push(9); // cBlockNo
            body.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0]); // bPad, dwAudioTimeStamp
            body.extend_from_slice(samples);
            let mut pdu = vec![0x0D, 0];
            pdu.extend_from_slice(&(body.len() as u16).to_le_bytes());
            pdu.extend_from_slice(&body);
            pdu
        }

        /// Device redirection's initialization on its own channel
        /// (`protocol::rdpdr`): the server's announce is answered with the
        /// reply and the client's name, in order, as one static channel
        /// message each, and no event comes of it.
        #[test]
        fn the_rdpdr_initialization_is_answered_on_its_channel() {
            const RDPDR_CHANNEL: u16 = 1011;
            let (mut session, inbox, sent) = session();
            session.rdpdr_channel = Some(RDPDR_CHANNEL);
            let announce = [0x72, 0x44, 0x6e, 0x49, 0x01, 0x00, 0x0c, 0x00, 7, 0, 0, 0];
            let logged_on = [0x72, 0x44, 0x4c, 0x55];
            let mut inbox_mut = inbox.borrow_mut();
            inbox_mut.extend(mcs_indication(
                RDPDR_CHANNEL,
                &vchan(
                    announce.len() as u32,
                    CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST,
                    &announce,
                ),
            ));
            inbox_mut.extend(mcs_indication(
                RDPDR_CHANNEL,
                &vchan(
                    logged_on.len() as u32,
                    CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST,
                    &logged_on,
                ),
            ));
            drop(inbox_mut);
            recv_event_pends(&mut session);
            let sent = sent.borrow();
            let packets: Vec<(u16, Vec<u8>)> = sent
                .iter()
                .map(|frame| {
                    let (channel, payload) = mcs_request(frame);
                    // Past the channel PDU header: length and flags.
                    (channel, payload[8..12].to_vec())
                })
                .collect();
            assert_eq!(
                packets,
                [
                    (RDPDR_CHANNEL, vec![0x72, 0x44, 0x43, 0x43]),
                    (RDPDR_CHANNEL, vec![0x72, 0x44, 0x4e, 0x43]),
                    (RDPDR_CHANNEL, vec![0x72, 0x44, 0x41, 0x44]),
                ],
                "the announce reply, the name, and the device list at the logged-on packet"
            );
        }

        /// A printer shared during a session: announced on its channel, and
        /// a job's parts handed on as events, a write of 256 KiB, as
        /// Windows sends them, taken whole.
        #[test]
        fn a_print_job_reaches_the_frontend() {
            const RDPDR_CHANNEL: u16 = 1011;
            let (mut session, inbox, sent) = session();
            session.rdpdr_channel = Some(RDPDR_CHANNEL);
            assert!(block_on(session.share_printer(1, "remo")).is_err());
            session.printing = true;
            block_on(session.share_printer(1, "remo")).unwrap();
            assert!(block_on(session.share_printer(2, "remo")).is_err());
            let request = |file: u32, major: u32, body: &[u8]| {
                let mut m = vec![0x72, 0x44, 0x52, 0x49];
                for field in [1, file, 0, major, 0] {
                    m.extend_from_slice(&u32::to_le_bytes(field));
                }
                m.extend_from_slice(body);
                m
            };
            let page = vec![7u8; 256 * 1024];
            let mut write = (page.len() as u32).to_le_bytes().to_vec();
            write.extend_from_slice(&[0; 28]);
            write.extend_from_slice(&page);
            let messages = [
                request(0, 0, &[0; 32]),
                request(1, 4, &write),
                request(1, 2, &[0; 32]),
            ];
            for message in &messages {
                let total = message.len() as u32;
                let pieces: Vec<_> = message.chunks(16_000).collect();
                for (i, piece) in pieces.iter().enumerate() {
                    let mut flags = if i == 0 { CHANNEL_FLAG_FIRST } else { 0 };
                    if i + 1 == pieces.len() {
                        flags |= CHANNEL_FLAG_LAST;
                    }
                    inbox
                        .borrow_mut()
                        .extend(mcs_indication(RDPDR_CHANNEL, &vchan(total, flags, piece)));
                }
            }
            let mut events = Vec::new();
            for _ in 0..3 {
                match block_on(session.recv_event()).unwrap() {
                    RdpEvent::Printer(event) => events.push(event),
                    _ => panic!("not the printer's event"),
                }
            }
            assert_eq!(
                events,
                [
                    PrinterEvent::Started { job: 1 },
                    PrinterEvent::Data {
                        job: 1,
                        bytes: page.into()
                    },
                    PrinterEvent::Ended { job: 1 },
                ]
            );
            assert_eq!(sent.borrow().len(), 3, "each request is answered");
        }

        /// A folder shared during a session: a read past one slice leaves a
        /// slice at a time, no chunk of it with SHOW_PROTOCOL, whatever comes
        /// meanwhile waits behind it, and a folder taken back sends the rest
        /// of what has begun and refuses the read behind it.
        #[test]
        fn a_folders_read_leaves_in_slices_and_never_shows_the_protocol() {
            use crate::client::channel::DEVICE_SLICE_BYTES;
            use crate::protocol::drive::{DriveAsk, DriveEvent};
            const RDPDR_CHANNEL: u16 = 1011;
            let (mut session, inbox, sent) = session();
            session.rdpdr_channel = Some(RDPDR_CHANNEL);
            assert!(block_on(session.share_drive(3, "work")).is_err());
            session.folders = true;
            block_on(session.share_drive(3, "work")).unwrap();
            assert!(block_on(session.share_drive(4, "work")).is_err());
            let request = |completion: u32, file: u32, major: u32, body: &[u8]| {
                let mut m = vec![0x72, 0x44, 0x52, 0x49];
                for field in [3, file, completion, major, 0] {
                    m.extend_from_slice(&u32::to_le_bytes(field));
                }
                m.extend_from_slice(body);
                inbox.borrow_mut().extend(mcs_indication(
                    RDPDR_CHANNEL,
                    &vchan(m.len() as u32, CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST, &m),
                ));
            };
            let next = |session: &mut RdpSession<_>| match recv_event_ready(session).unwrap() {
                RdpEvent::Drive {
                    drive: 3,
                    event: DriveEvent::Ask { ask, what },
                } => (ask, what),
                _ => panic!("not the folder's question"),
            };
            // A Create of `\\a` with FILE_OPEN (MS-RDPEFS 2.2.1.4.1).
            let mut create = vec![0; 20];
            for field in [1u32, 0, 6] {
                create.extend_from_slice(&field.to_le_bytes());
            }
            create.extend_from_slice(&[b'\\', 0, b'a', 0, 0, 0]);
            request(1, 0, 0, &create);
            let (ask, what) = next(&mut session);
            let DriveAsk::Find { file, .. } = what else {
                panic!("{what:?}");
            };
            let size = 3 * DEVICE_SLICE_BYTES as u32;
            let entry = DriveEntry {
                name: "a".into(),
                folder: false,
                size: size.into(),
                modified: 0,
            };
            // An answer for another folder's question is nobody's.
            block_on(session.drive_found(2, ask, entry.clone())).unwrap();
            assert!(sent.borrow().is_empty());
            block_on(session.drive_found(3, ask, entry)).unwrap();
            assert_eq!(sent.borrow_mut().drain(..).len(), 1);

            let mut read = size.to_le_bytes().to_vec();
            read.extend_from_slice(&[0; 28]);
            request(2, file, 3, &read);
            request(3, file, 3, &read);
            let bytes = vec![7u8; size as usize];
            for _ in 0..2 {
                let (ask, _) = next(&mut session);
                block_on(session.drive_read(3, ask, &bytes)).unwrap();
            }
            assert!(sent.borrow().is_empty(), "nothing leaves by itself");
            // 48,000 bytes and 20 of headers are four slices.
            assert_eq!(session.device_slices_waiting(), 8);
            block_on(session.send_device_slice()).unwrap();
            // Its frames, which go in one send (`Tpkt::send_all`).
            assert_eq!(sent.borrow().len(), 10);
            // A question about the file, answered meanwhile, waits its turn.
            request(4, file, 5, &5u32.to_le_bytes());
            recv_event_pends(&mut session);
            assert_eq!(sent.borrow().len(), 10);
            assert_eq!(session.device_slices_waiting(), 8);

            block_on(session.unshare_drive(9)).unwrap();
            assert_eq!(session.device_slices_waiting(), 8, "another folder's id");
            block_on(session.unshare_drive(3)).unwrap();
            while session.device_slices_waiting() > 0 {
                block_on(session.send_device_slice()).unwrap();
            }
            block_on(session.send_device_slice()).unwrap();
            let mut reassembly = Reassembly::new("rdpdr", 1 << 20);
            let mut messages = Vec::new();
            let all = sent.borrow().concat();
            let mut at = 0;
            while at < all.len() {
                // A TPKT frame's length (RFC 1006 section 6).
                let len = usize::from(u16::from_be_bytes([all[at + 2], all[at + 3]]));
                let (channel, chunk) = mcs_request(&all[at..at + len]);
                at += len;
                assert_eq!(channel, RDPDR_CHANNEL);
                assert_eq!(chunk[4] & 0x10, 0, "CHANNEL_FLAG_SHOW_PROTOCOL");
                if let Outcome::Message(message) = reassembly.push(&chunk).outcome {
                    messages.push(message);
                }
            }
            let seen: Vec<(u32, u32, usize)> = messages
                .iter()
                .map(|m| {
                    let field = |at| u32::from_le_bytes(m[at..at + 4].try_into().unwrap());
                    (field(8), field(12), m.len())
                })
                .collect();
            // The first read whole, then the second and the question that
            // waited refused as a device that is gone.
            assert_eq!(
                seen,
                [
                    (2, 0, 20 + size as usize),
                    (3, 0xC000_000E, 20),
                    (4, 0xC000_000E, 20),
                ]
            );
        }

        #[test]
        fn rdpsnd_pdus_are_reassembled_answered_and_turned_into_audio() {
            let (mut session, inbox, sent) = session();
            session.rdpsnd_channel = Some(RDPSND_CHANNEL);
            let formats = server_formats();
            let (a, b) = formats.split_at(10);
            let mut inbox_mut = inbox.borrow_mut();
            inbox_mut.extend(mcs_indication(
                RDPSND_CHANNEL,
                &vchan(formats.len() as u32, CHANNEL_FLAG_FIRST, a),
            ));
            inbox_mut.extend(mcs_indication(
                RDPSND_CHANNEL,
                &vchan(formats.len() as u32, CHANNEL_FLAG_LAST, b),
            ));
            drop(inbox_mut);
            // The answer lists the format, so a format is agreed and said
            // (MS-RDPEA 2.2.2.2), and nothing else comes of it.
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::AudioAgreed(true)
            ));
            recv_event_pends(&mut session);
            {
                let sent = sent.borrow();
                assert_eq!(sent.len(), 1);
                let (channel, payload) = mcs_request(&sent[0]);
                assert_eq!(channel, RDPSND_CHANNEL);
                assert_eq!(&payload[4..8], &[3, 0, 0, 0], "FIRST | LAST");
                assert_eq!(payload[8], 0x07, "SNDC_FORMATS");
                assert_eq!(
                    u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize,
                    payload.len() - 8
                );
            }

            let wave = wave2(&[1, 2, 3, 4]);
            inbox.borrow_mut().extend(mcs_indication(
                RDPSND_CHANNEL,
                &vchan(
                    wave.len() as u32,
                    CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST,
                    &wave,
                ),
            ));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::Audio { format, data }
                    if format.channels == 2 && format.sample_rate == 44_100 && data == [1, 2, 3, 4]
            ));
            let sent = sent.borrow();
            assert_eq!(sent.len(), 2);
            assert_eq!(mcs_request(&sent[1]).1[8], 0x05, "SNDC_WAVECONFIRM");
        }

        /// Each change of whether an audio format is agreed is a milestone of
        /// the session's, one `info` line (CLAUDE.md, Logging conventions),
        /// and a list answered again as before says nothing (R3-11, RD-14
        /// of docs/audit/2026-11-06-release-review/).
        #[test]
        fn each_change_of_the_audio_agreement_is_one_info_line() {
            crate::test_log::install();
            let (mut session, inbox, _) = session();
            session.rdpsnd_channel = Some(RDPSND_CHANNEL);
            let whole = |pdu: &[u8]| {
                mcs_indication(
                    RDPSND_CHANNEL,
                    &vchan(
                        pdu.len() as u32,
                        CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST,
                        pdu,
                    ),
                )
            };
            // The same list with its one format's wFormatTag, the first
            // field after the 24 bytes of SNDPROLOG and the PDU's head,
            // made ADPCM, which this client does not take.
            let mut adpcm = server_formats();
            adpcm[24] = 0x02;

            inbox.borrow_mut().extend(whole(&server_formats()));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::AudioAgreed(true)
            ));
            inbox.borrow_mut().extend(whole(&server_formats()));
            recv_event_pends(&mut session);
            inbox.borrow_mut().extend(whole(&adpcm));
            assert!(matches!(
                recv_event_ready(&mut session).unwrap(),
                RdpEvent::AudioAgreed(false)
            ));
            let lines: Vec<String> = crate::test_log::records()
                .into_iter()
                .filter(|(level, _)| *level == log::Level::Info)
                .map(|(_, line)| line)
                .collect();
            assert_eq!(
                lines,
                [
                    "[client] audio format agreed with the server",
                    "[client] no audio format agreed with the server any more",
                ]
            );
        }

        /// A WaveInfo PDU (MS-RDPEA 2.2.3.3) for format 0: its Wave PDU
        /// (2.2.3.4) is the channel's next message.
        fn wave_info() -> Vec<u8> {
            let mut body = u16s(&[0x0A0B, 0]); // wTimeStamp, wFormatNo
            body.push(3); // cBlockNo
            body.extend_from_slice(&[0, 0, 0]); // bPad
            body.extend_from_slice(&[0xEE; 4]); // Data: the wave's first four bytes
            let mut pdu = vec![0x02, 0];
            pdu.extend_from_slice(&(body.len() as u16).to_le_bytes());
            pdu.extend_from_slice(&body);
            pdu
        }

        /// A Wave PDU whose chain the reassembly loses takes the
        /// expectation with it: the channel's next message is read as a
        /// PDU of its own, not as that wave's body (audit 2026-10-22,
        /// BUG-023). Each way a chain is lost is tried, the cut that comes
        /// with the next message in the same chunk included.
        #[test]
        fn a_wave_body_lost_in_reassembly_is_not_taken_from_the_next_message() {
            let wave = wave2(&[1, 2, 3, 4]);
            let whole = vchan(
                wave.len() as u32,
                CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST,
                &wave,
            );
            let lost: [(&str, Vec<Vec<u8>>); 4] = [
                (
                    "a bulk-compressed Wave PDU",
                    vec![vchan(
                        10,
                        CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST | 0x0020_0000,
                        &[0; 10],
                    )],
                ),
                (
                    "a LAST short of the length",
                    vec![
                        vchan(100, CHANNEL_FLAG_FIRST, &[0; 10]),
                        vchan(100, CHANNEL_FLAG_LAST, &[0; 10]),
                    ],
                ),
                (
                    "a length past the cap",
                    vec![vchan(u32::MAX, CHANNEL_FLAG_FIRST, &[0; 10])],
                ),
                (
                    "a FIRST before the LAST",
                    vec![vchan(100, CHANNEL_FLAG_FIRST, &[0; 10])],
                ),
            ];
            for (how, chunks) in lost {
                let (mut session, inbox, sent) = session();
                session.rdpsnd_channel = Some(RDPSND_CHANNEL);
                let formats = server_formats();
                let mut inbox_mut = inbox.borrow_mut();
                for pdu in [formats, wave_info()] {
                    inbox_mut.extend(mcs_indication(
                        RDPSND_CHANNEL,
                        &vchan(
                            pdu.len() as u32,
                            CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST,
                            &pdu,
                        ),
                    ));
                }
                for chunk in chunks {
                    inbox_mut.extend(mcs_indication(RDPSND_CHANNEL, &chunk));
                }
                inbox_mut.extend(mcs_indication(RDPSND_CHANNEL, &whole));
                drop(inbox_mut);
                assert!(
                    matches!(
                        recv_event_ready(&mut session),
                        Ok(RdpEvent::AudioAgreed(true))
                    ),
                    "{how}: the formats' answer agreed one first"
                );
                match recv_event_ready(&mut session) {
                    Ok(RdpEvent::Audio { data, .. }) => {
                        assert_eq!(data, [1, 2, 3, 4], "{how}: the Wave2's own samples");
                    }
                    Ok(_) => panic!("{how}: expected the Wave2's audio, got another event"),
                    Err(e) => panic!("{how}: expected the Wave2's audio, got {e}"),
                }
                let sent = sent.borrow();
                let confirms: Vec<Vec<u8>> = sent
                    .iter()
                    .map(|frame| mcs_request(frame).1)
                    .filter(|payload| payload[8] == 0x05)
                    .collect();
                assert_eq!(confirms.len(), 1, "{how}: one confirm, the Wave2's");
                assert_eq!(
                    &confirms[0][12..15],
                    &[0x02, 0x01, 9],
                    "{how}: the Wave2's wTimeStamp and cBlockNo"
                );
            }
        }

        #[test]
        fn short_channel_pdus_are_dropped_with_a_warning() {
            crate::test_log::install();
            let (mut session, inbox, sent) = session();
            session.rdpsnd_channel = Some(RDPSND_CHANNEL);
            session.drdynvc_channel = Some(DRDYNVC_CHANNEL);
            let mut inbox_mut = inbox.borrow_mut();
            inbox_mut.extend(mcs_indication(RDPSND_CHANNEL, &[1, 2, 3, 4, 5, 6, 7]));
            inbox_mut.extend(mcs_indication(DRDYNVC_CHANNEL, &[1, 2, 3]));
            drop(inbox_mut);
            recv_event_pends(&mut session);
            assert!(sent.borrow().is_empty());
            let warnings: Vec<String> = crate::test_log::records()
                .into_iter()
                .filter(|(l, _)| *l == log::Level::Warn)
                .map(|(_, m)| m)
                .collect();
            assert_eq!(
                warnings,
                [
                    "[rdpsnd] channel data too short: 7 bytes",
                    "[drdynvc] channel data too short: 3 bytes",
                ]
            );
        }

        /// docs/design/2026-12-03-camera-microphone-and-usb.md: what a
        /// camera channel says reaches the frontend as `RdpEvent::Camera`
        /// from the drdynvc message that said it, and a sample the frontend
        /// makes leaves on drdynvc as the DVC PDUs that carry it, each a
        /// static channel message of one chunk (MS-RDPEDYC 3.1.5.1), in order.
        #[test]
        fn a_camera_sample_leaves_as_its_dvc_pdus_and_the_cameras_news_is_an_event() {
            let (mut session, _, sent) = session();
            session.drdynvc_channel = Some(DRDYNVC_CHANNEL);
            session.drdynvc_handler.set_devices(true, false, false);
            let message = |dvc: &[u8]| {
                let mut chunk = u32::try_from(dvc.len()).unwrap().to_le_bytes().to_vec();
                chunk.extend_from_slice(&3u32.to_le_bytes());
                chunk.extend_from_slice(dvc);
                chunk
            };
            let mut create = vec![0x10, 5];
            create.extend_from_slice(b"RDCamera_Device_Enumerator\0");
            block_on(session.handle_drdynvc_data(&message(&create))).unwrap();
            block_on(session.handle_drdynvc_data(&message(&[0x30, 5, 0x02, 0x04]))).unwrap();
            assert!(matches!(
                session.pending_events.pop_front(),
                Some(RdpEvent::Camera(
                    crate::protocol::rdpecam::CameraEvent::Ready
                ))
            ));
            let media = crate::protocol::rdpecam::MediaType {
                format: crate::protocol::rdpecam::VideoFormat::H264,
                width: 640,
                height: 480,
                frame_rate_numerator: 30,
                frame_rate_denominator: 1,
                pixel_aspect_ratio_numerator: 1,
                pixel_aspect_ratio_denominator: 1,
                flags: 0x01,
            };
            block_on(session.add_camera(1, "Camera", &[media])).unwrap();
            let mut create = vec![0x10, 6];
            create.extend_from_slice(b"RDCamera_Device_1\0");
            block_on(session.handle_drdynvc_data(&message(&create))).unwrap();
            let mut start = vec![0x30, 6, 0x02, 0x0F, 0x00, 0x01];
            for v in [640u32, 480, 30, 1, 1, 1] {
                start.extend_from_slice(&v.to_le_bytes());
            }
            start.push(0x01);
            block_on(session.handle_drdynvc_data(&message(&[0x30, 6, 0x02, 0x07]))).unwrap();
            block_on(session.handle_drdynvc_data(&message(&start))).unwrap();
            block_on(session.handle_drdynvc_data(&message(&[0x30, 6, 0x02, 0x11, 0x00]))).unwrap();
            let events: Vec<_> = session.pending_events.drain(..).collect();
            assert!(events.iter().any(|e| matches!(
                e,
                RdpEvent::Camera(crate::protocol::rdpecam::CameraEvent::SampleWanted {
                    camera: 1,
                    stream: 0
                })
            )));

            sent.borrow_mut().clear();
            let sample: Vec<u8> = (0..4000u32).map(|i| (i % 249) as u8).collect();
            block_on(session.camera_sample(1, 0, &sample)).unwrap();
            let mut response = vec![0x02, 0x12, 0x00];
            response.extend_from_slice(&sample);
            let pdus: Vec<Vec<u8>> =
                crate::testing::sent_on_channel(&sent.borrow(), DRDYNVC_CHANNEL)
                    .into_iter()
                    .map(|chunk| {
                        assert_eq!(chunk.flags & 0x03, 0x03, "one chunk a message");
                        chunk.data
                    })
                    .collect();
            let mut whole = Vec::new();
            for pdu in &pdus {
                // DATA_FIRST (cmd 2, Sp 1: a 16-bit length) then DATA (cmd 3),
                // each on channel 6.
                let skip = if pdu[0] >> 4 == 2 { 4 } else { 2 };
                assert_eq!(pdu[1], 6);
                whole.extend_from_slice(&pdu[skip..]);
            }
            assert!(pdus.len() >= 3);
            assert_eq!(whole, response);
        }

        /// docs/design/2026-09-23-frame-acks.md: a frame the page decodes is
        /// acknowledged when the page says so, on the next `recv_event`.
        #[test]
        fn a_decoded_frames_acknowledgement_goes_out_on_the_next_recv_event() {
            let (mut session, _, sent) = session();
            session.drdynvc_channel = Some(DRDYNVC_CHANNEL);
            session.drdynvc_handler.set_ack_frames_when_decoded(true);
            let mut create = vec![0x10, 3];
            create.extend_from_slice(b"Microsoft::Windows::RDS::Graphics\0");
            session.drdynvc_handler.process(&create).unwrap();
            // START_FRAME 5, one AVC420 WTS1 on surface 0, END_FRAME 5, raw
            // (ZGFX uncompressed) on channel 3.
            let gfx = |cmd: u16, body: &[u8]| {
                let mut p = cmd.to_le_bytes().to_vec();
                p.extend_from_slice(&0u16.to_le_bytes());
                p.extend_from_slice(&((8 + body.len()) as u32).to_le_bytes());
                p.extend_from_slice(body);
                p
            };
            let mut surface = 0u16.to_le_bytes().to_vec();
            surface.extend_from_slice(&[16, 0, 16, 0, 0x20]);
            let mut start = 0u32.to_le_bytes().to_vec();
            start.extend_from_slice(&5u32.to_le_bytes());
            let mut bmp = 1u32.to_le_bytes().to_vec();
            bmp.extend_from_slice(&[0, 0, 0, 0, 16, 0, 16, 0, 0, 0]);
            bmp.extend_from_slice(&[0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00]);
            let mut wts = vec![0, 0, 0x0B, 0, 0x20, 0, 0, 0, 0, 16, 0, 16, 0];
            wts.extend_from_slice(&(bmp.len() as u32).to_le_bytes());
            wts.extend_from_slice(&bmp);
            let mut data = vec![0x30, 3, 0xE0, 0x04];
            for part in [
                gfx(0x0009, &surface),
                gfx(0x000B, &start),
                gfx(0x0001, &wts),
                gfx(0x000C, &5u32.to_le_bytes()),
            ] {
                data.extend(part);
            }
            let out = session.drdynvc_handler.process(&data).unwrap();
            assert_eq!(out.h264_nals.len(), 1);
            assert!(out.outgoing.is_empty());

            session.frame_decoded(5);
            assert!(
                sent.borrow().is_empty(),
                "nothing sent from the call itself"
            );
            recv_event_pends(&mut session);
            let sent = sent.borrow();
            assert_eq!(sent.len(), 1);
            let (channel, payload) = mcs_request(&sent[0]);
            assert_eq!(channel, DRDYNVC_CHANNEL);
            // CHANNEL_PDU_HEADER (8), DYNVC_DATA header and id (2), then the
            // acknowledgement: cmdId 0x000D, frameId 5 at +12.
            assert_eq!(payload[10..12], [0x0D, 0x00]);
            assert_eq!(payload[22..26], 5u32.to_le_bytes());
        }

        /// docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md: a
        /// picture on a surface core paints is kept by the frontend, and a
        /// copy out of it reads it; the frontend's answer only queues: what
        /// core then hands on, the picture's steps among the bitmaps and
        /// what waited, comes from the next `recv_event` calls, and the
        /// frame's acknowledgement goes out there.
        #[test]
        fn a_kept_pictures_pixels_let_the_copy_go_on_and_its_frame_is_acknowledged_on_the_next_recv_event(
        ) {
            use crate::protocol::rdpgfx::PictureStep;
            let (mut session, _, sent) = session();
            session.drdynvc_channel = Some(DRDYNVC_CHANNEL);
            session.drdynvc_handler.set_ack_frames_when_decoded(true);
            let mut create = vec![0x10, 3];
            create.extend_from_slice(b"Microsoft::Windows::RDS::Graphics\0");
            session.drdynvc_handler.process(&create).unwrap();
            let gfx = |cmd: u16, body: &[u8]| {
                let mut p = cmd.to_le_bytes().to_vec();
                p.extend_from_slice(&0u16.to_le_bytes());
                p.extend_from_slice(&((8 + body.len()) as u32).to_le_bytes());
                p.extend_from_slice(body);
                p
            };
            // Surface 0, 16 x 16, shown at the desktop's origin.
            let mut surface = 0u16.to_le_bytes().to_vec();
            surface.extend_from_slice(&[16, 0, 16, 0, 0x20]);
            let map = [0u8; 12];
            // The whole of it painted uncompressed: the surface is core's.
            let mut paint = vec![0, 0, 0, 0, 0x20, 0, 0, 0, 0, 16, 0, 16, 0];
            paint.extend_from_slice(&(16u32 * 16 * 4).to_le_bytes());
            paint.extend_from_slice(&[0x33; 16 * 16 * 4]);
            let mut start = 0u32.to_le_bytes().to_vec();
            start.extend_from_slice(&5u32.to_le_bytes());
            // An AVC420 picture whose stream names (4, 4)-(12, 12).
            let mut bmp = 1u32.to_le_bytes().to_vec();
            bmp.extend_from_slice(&[4, 0, 4, 0, 12, 0, 12, 0, 0, 0]);
            bmp.extend_from_slice(&[0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00]);
            let mut wts = vec![0, 0, 0x0B, 0, 0x20, 0, 0, 0, 0, 16, 0, 16, 0];
            wts.extend_from_slice(&(bmp.len() as u32).to_le_bytes());
            wts.extend_from_slice(&bmp);
            // A copy of the picture's (4, 4)-(8, 8) to (12, 12), then a fill
            // beside it, which waits behind the copy.
            let copy = [0u8, 0, 0, 0, 4, 0, 4, 0, 8, 0, 8, 0, 1, 0, 12, 0, 12, 0];
            let fill = [0u8, 0, 9, 9, 9, 0xFF, 1, 0, 0, 0, 0, 0, 2, 0, 2, 0];
            let mut data = vec![0x30, 3, 0xE0, 0x04];
            for part in [
                gfx(0x0009, &surface),
                gfx(0x000F, &map),
                gfx(0x0001, &paint),
                gfx(0x000B, &start),
                gfx(0x0001, &wts),
                gfx(0x0005, &copy),
                gfx(0x0004, &fill),
                gfx(0x000C, &5u32.to_le_bytes()),
            ] {
                data.extend(part);
            }
            let out = session.drdynvc_handler.process(&data).unwrap();
            assert_eq!(out.bitmaps.len(), 1, "what was painted before the frame");
            let ticket = out.h264_nals[0].kept.expect("the picture is kept");
            assert!(out.picture_steps.is_empty(), "shown with its frame");
            let read = out.picture_reads[0];
            assert_eq!(
                (read.ticket, read.left, read.top, read.width, read.height),
                (ticket, 4, 4, 8, 8)
            );
            assert!(out.outgoing.is_empty());
            assert!(session.drdynvc_handler.awaits_picture());

            // The page decoded the picture, then read it.
            session.frame_decoded(5);
            session.picture_pixels(ticket, Some(&[10u8, 20, 30, 255].repeat(8 * 8)));
            assert!(
                sent.borrow().is_empty(),
                "nothing sent from the calls themselves"
            );
            assert!(!session.drdynvc_handler.awaits_picture());
            let RdpEvent::Pictures(steps) = recv_event_ready(&mut session).unwrap() else {
                panic!("expected the picture's steps first");
            };
            assert_eq!(
                steps,
                [PictureStep::Show(ticket), PictureStep::Release(ticket)]
            );
            let RdpEvent::Bitmap(bitmaps) = recv_event_ready(&mut session).unwrap() else {
                panic!("expected the copy and the fill as bitmaps");
            };
            assert_eq!(
                bitmaps
                    .iter()
                    .map(|b| (b.dest_left, b.dest_top, b.width, b.height))
                    .collect::<Vec<_>>(),
                [(12, 12, 4, 4), (0, 0, 2, 2)]
            );
            assert_eq!(bitmaps[0].data, [30u8, 20, 10, 255].repeat(4 * 4));
            assert_eq!(recv_painted(&mut session).pictures, 1, "one frame");
            {
                let sent = sent.borrow();
                assert_eq!(sent.len(), 1, "the frame's acknowledgement");
                let (channel, payload) = mcs_request(&sent[0]);
                assert_eq!(channel, DRDYNVC_CHANNEL);
                assert_eq!(payload[10..12], [0x0D, 0x00]);
                assert_eq!(payload[22..26], 5u32.to_le_bytes());
            }

            // An answer nobody waits for is nothing.
            session.picture_pixels(ticket, None);
            recv_event_pends(&mut session);
            assert_eq!(sent.borrow().len(), 1);
        }

        /// DEC-REQ-004 (audit 2026-10-22): a graphics payload ZGFX cannot
        /// read whole leaves its history short of the server's for the rest
        /// of the connection, so `recv_event` returns the lost stream's
        /// error, which names ZGFX, rather than go on drawing garbage; and
        /// every graphics payload after it is refused the same way.
        #[test]
        fn a_lost_zgfx_stream_ends_the_session_with_an_error_naming_it() {
            let (mut session, inbox, _sent) = session();
            session.drdynvc_channel = Some(crate::testing::DRDYNVC_CHANNEL);
            inbox
                .borrow_mut()
                .extend(crate::testing::gfx_channel_open());
            inbox
                .borrow_mut()
                .extend(crate::testing::gfx_zgfx_payload(&[0xE2, 1, 2, 3]));
            let Err(RdpError::Protocol(text)) = recv_event_ready(&mut session) else {
                panic!("the session went on past a lost ZGFX stream");
            };
            assert!(
                text.starts_with(crate::protocol::zgfx::STREAM_LOST),
                "{text}"
            );
            assert!(text.contains("descriptor 0xE2"), "{text}");
            inbox
                .borrow_mut()
                .extend(crate::testing::gfx_reset_graphics(800, 600));
            assert!(
                matches!(recv_event_ready(&mut session), Err(RdpError::Protocol(_))),
                "a good payload after it is refused as well"
            );
        }

        /// A graphics payload lost below the DVC layer, in the static
        /// `drdynvc` channel's own reassembly (MS-RDPBCGR 3.1.5.2.2), is as
        /// lost to ZGFX's history as one the decoder refused. Which dynamic
        /// channel the chain was for cannot be told, so with a graphics
        /// channel open the session ends (DEC-REQ-004), each way a chain is
        /// lost, the chunk that ended it unread; without one it goes on.
        #[test]
        fn a_drdynvc_chain_lost_with_a_graphics_channel_open_ends_the_session() {
            let lost: [(&str, Vec<Vec<u8>>); 4] = [
                (
                    "a bulk-compressed chunk",
                    vec![vchan(
                        10,
                        CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST | 0x0020_0000,
                        &[0; 10],
                    )],
                ),
                (
                    "a LAST short of the length",
                    vec![
                        vchan(100, CHANNEL_FLAG_FIRST, &[0x30, 4, 0xE0, 0x04]),
                        vchan(100, CHANNEL_FLAG_LAST, &[0; 10]),
                    ],
                ),
                (
                    "a length past the cap",
                    vec![vchan(u32::MAX, CHANNEL_FLAG_FIRST, &[0; 10])],
                ),
                (
                    "a FIRST before the LAST",
                    vec![vchan(100, CHANNEL_FLAG_FIRST, &[0x30, 4, 0xE0, 0x04])],
                ),
            ];
            for (how, chunks) in lost {
                for graphics in [true, false] {
                    let (mut session, inbox, _sent) = session();
                    session.drdynvc_channel = Some(crate::testing::DRDYNVC_CHANNEL);
                    if graphics {
                        inbox
                            .borrow_mut()
                            .extend(crate::testing::gfx_channel_open());
                    }
                    for chunk in &chunks {
                        inbox
                            .borrow_mut()
                            .extend(mcs_indication(crate::testing::DRDYNVC_CHANNEL, chunk));
                    }
                    // The open chain is cut by this message at the latest.
                    inbox
                        .borrow_mut()
                        .extend(crate::testing::gfx_channel_open());
                    if !graphics {
                        recv_event_pends(&mut session);
                        continue;
                    }
                    let Err(RdpError::Protocol(text)) = recv_event_ready(&mut session) else {
                        panic!("{how}: the session went on");
                    };
                    assert!(
                        text.starts_with(crate::protocol::zgfx::STREAM_LOST)
                            && text.contains("a graphics message was lost"),
                        "{how}: {text}"
                    );
                }
            }
        }

        /// MS-RDPEGFX 2.2.2.14 caps a ResetGraphics at 32766 pixels each way
        /// and sets no minimum, and 3.3.5.14 has the client resize to it, so
        /// a zero-size one is a desktop the session takes. Both allow
        /// rectangles are built from that size afterwards, the keyframe
        /// request's and the one a reactivation sends after its FontMap.
        #[test]
        fn a_zero_size_desktop_from_the_server_leaves_both_allow_rectangles_whole() {
            let (mut session, inbox, sent) = session();
            session.drdynvc_channel = Some(crate::testing::DRDYNVC_CHANNEL);
            inbox
                .borrow_mut()
                .extend(crate::testing::gfx_channel_open());
            inbox
                .borrow_mut()
                .extend(crate::testing::gfx_reset_graphics(0, 0));
            assert!(matches!(
                recv_event_ready(&mut session),
                Ok(RdpEvent::Resize {
                    width: 0,
                    height: 0,
                    ..
                })
            ));
            // allowDisplayUpdates, pad3Octets, then desktopRect: the last
            // twelve bytes of an allow PDU.
            let last_allow = |sent: &Sent| {
                let sent = sent.borrow();
                let last = sent.last().unwrap();
                assert_eq!(
                    share_control(last),
                    (PDUTYPE_DATAPDU, Some(PDUTYPE2_SUPPRESS_OUTPUT))
                );
                last[last.len() - 12..].to_vec()
            };
            let one_pixel = [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

            block_on(session.request_keyframe()).unwrap();
            assert_eq!(last_allow(&sent), one_pixel, "the keyframe request's");

            session.awaiting_fontmap = true;
            let fontmap = build_data_pdu(session.share_id, IO_CHANNEL, PDUTYPE2_FONTMAP, &[0; 8]);
            inbox
                .borrow_mut()
                .extend(mcs_indication(IO_CHANNEL, &fontmap));
            recv_event_pends(&mut session);
            assert_eq!(last_allow(&sent), one_pixel, "the reactivation's");
        }

        #[test]
        fn a_monitor_layout_goes_out_on_the_drdynvc_channel() {
            use crate::protocol::rdpedisp::{build_monitor_layout, Monitor};
            let (mut session, _, sent) = session();
            session.drdynvc_channel = Some(DRDYNVC_CHANNEL);
            // The server opens display control as channel 3 (MS-RDPEDYC
            // 2.2.2.1) and sends its caps (MS-RDPEDISP 2.2.2.1).
            let mut create = vec![0x10, 3];
            create.extend_from_slice(b"Microsoft::Windows::RDS::DisplayControl\0");
            session.drdynvc_handler.process(&create).unwrap();
            let mut caps = vec![0x30, 3];
            for v in [5u32, 20, 16, 8192, 8192] {
                caps.extend_from_slice(&v.to_le_bytes());
            }
            session.drdynvc_handler.process(&caps).unwrap();
            let DisplayControl::Ready(caps) = session.display_control() else {
                panic!("{:?}", session.display_control());
            };

            let layout = [
                Monitor::primary(2600, 1600, None),
                Monitor {
                    left: 2600,
                    top: 0,
                    width: 1920,
                    height: 1080,
                    primary: false,
                    scale: None,
                },
            ];
            let mut request = Box::pin(session.request_monitor_layout(&layout));
            assert!(matches!(poll_once(&mut request), Poll::Ready(Ok(()))));
            drop(request);

            let sent = sent.borrow();
            let (channel, payload) = mcs_request(&sent[sent.len() - 1]);
            assert_eq!(channel, DRDYNVC_CHANNEL);
            let mut dvc = vec![0x30, 3];
            dvc.extend_from_slice(&build_monitor_layout(&layout, &caps).unwrap());
            assert_eq!(
                payload,
                vchan(
                    dvc.len() as u32,
                    CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST,
                    &dvc
                )
            );
        }

        /// A display control request's debug line names the scale it asks
        /// for, and one that asks for none says so: its zero pair asks for no
        /// scale at all (MS-RDPEDISP 2.2.2.2.1), not for 100%, and it is most
        /// of an ordinary display's requests since the browser asks by
        /// `PixelRatio::scale_to_ask` (R13 of
        /// docs/design/2026-10-02-page-geometry-onto-core.md).
        #[test]
        fn a_display_control_request_logs_the_scale_it_asks_for_or_none() {
            use crate::protocol::rdpedisp::Monitor;
            let (mut session, _, _) = session();
            session.drdynvc_channel = Some(DRDYNVC_CHANNEL);
            // Display control opened as channel 3 (MS-RDPEDYC 2.2.2.1), and
            // its caps (MS-RDPEDISP 2.2.2.1).
            let mut create = vec![0x10, 3];
            create.extend_from_slice(b"Microsoft::Windows::RDS::DisplayControl\0");
            session.drdynvc_handler.process(&create).unwrap();
            let mut caps = vec![0x30, 3];
            for v in [5u32, 20, 16, 8192, 8192] {
                caps.extend_from_slice(&v.to_le_bytes());
            }
            session.drdynvc_handler.process(&caps).unwrap();

            crate::test_log::install();
            for scale in [None, DisplayScale::new(200, 100)] {
                let mut request = Box::pin(session.request_desktop_size(1280, 800, scale));
                assert!(matches!(poll_once(&mut request), Poll::Ready(Ok(()))));
            }
            let layout = [
                Monitor::primary(2600, 1600, DisplayScale::new(200, 100)),
                Monitor {
                    left: 2600,
                    top: 0,
                    width: 1920,
                    height: 1080,
                    primary: false,
                    scale: None,
                },
            ];
            let mut request = Box::pin(session.request_monitor_layout(&layout));
            assert!(matches!(poll_once(&mut request), Poll::Ready(Ok(()))));
            drop(request);

            let lines: Vec<String> = crate::test_log::records()
                .into_iter()
                .filter(|(l, m)| *l == log::Level::Debug && m.starts_with("[client] requesting"))
                .map(|(_, m)| m)
                .collect();
            assert_eq!(
                lines,
                [
                    "[client] requesting a 1280x800 desktop with no scale (MS-RDPEDISP)",
                    "[client] requesting a 1280x800 desktop at scale 200 (MS-RDPEDISP)",
                    "[client] requesting a 2600x1600 monitor at (0, 0), primary, at scale 200 \
                     (MS-RDPEDISP)",
                    "[client] requesting a 1920x1080 monitor at (2600, 0) with no scale \
                     (MS-RDPEDISP)",
                ]
            );
        }

        #[test]
        fn drdynvc_capabilities_are_answered_on_the_drdynvc_channel() {
            let (mut session, inbox, sent) = session();
            session.drdynvc_channel = Some(DRDYNVC_CHANNEL);
            let caps = [0x50, 0x00, 0x02, 0x00]; // CAPABILITIES, version 2
            let (a, b) = caps.split_at(1);
            let mut inbox_mut = inbox.borrow_mut();
            inbox_mut.extend(mcs_indication(
                DRDYNVC_CHANNEL,
                &vchan(4, CHANNEL_FLAG_FIRST, a),
            ));
            inbox_mut.extend(mcs_indication(DRDYNVC_CHANNEL, &vchan(4, 0, &[])));
            inbox_mut.extend(mcs_indication(
                DRDYNVC_CHANNEL,
                &vchan(4, CHANNEL_FLAG_LAST, b),
            ));
            // and the next message, in one chunk, is read whole after it
            inbox_mut.extend(mcs_indication(
                DRDYNVC_CHANNEL,
                &vchan(4, CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST, &caps),
            ));
            drop(inbox_mut);
            recv_event_pends(&mut session);
            let sent = sent.borrow();
            assert_eq!(sent.len(), 2);
            for frame in sent.iter() {
                let (channel, payload) = mcs_request(frame);
                assert_eq!(channel, DRDYNVC_CHANNEL);
                assert_eq!(
                    payload,
                    vchan(
                        4,
                        CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST,
                        &[0x50, 0x00, 0x02, 0x00]
                    )
                );
            }
        }

        /// The warnings a test logged, in order.
        fn warnings() -> Vec<String> {
            crate::test_log::records()
                .into_iter()
                .filter(|(l, _)| *l == log::Level::Warn)
                .map(|(_, m)| m)
                .collect()
        }

        /// A chain that runs past the length its FIRST announced is dropped
        /// once, with one warning, and the channel reads the next message.
        /// How much it buffers on the way is `Reassembly`'s own test, in
        /// `channel.rs`.
        #[test]
        fn client_channel_reassembly_is_capped() {
            crate::test_log::install();
            let (mut session, inbox, sent) = session();
            session.rdpsnd_channel = Some(RDPSND_CHANNEL);
            session.drdynvc_channel = Some(DRDYNVC_CHANNEL);
            let chunk = [0x55u8; 64];
            let mut inbox_mut = inbox.borrow_mut();
            for channel in [RDPSND_CHANNEL, DRDYNVC_CHANNEL] {
                inbox_mut.extend(mcs_indication(
                    channel,
                    &vchan(8, CHANNEL_FLAG_FIRST, &chunk[..8]),
                ));
                for _ in 0..32 {
                    inbox_mut.extend(mcs_indication(channel, &vchan(8, 0, &chunk)));
                }
            }
            let caps = [0x50, 0x00, 0x02, 0x00]; // CAPABILITIES, version 2
            inbox_mut.extend(mcs_indication(
                DRDYNVC_CHANNEL,
                &vchan(4, CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST, &caps),
            ));
            drop(inbox_mut);
            recv_event_pends(&mut session);
            assert_eq!(
                warnings(),
                [
                    "[rdpsnd] fragment chain exceeds the announced 8 bytes (buffered 8 + 64 bytes), dropped",
                    "[drdynvc] fragment chain exceeds the announced 8 bytes (buffered 8 + 64 bytes), dropped",
                ],
                "one warning per dropped chain, not one per chunk of it"
            );
            let sent = sent.borrow();
            assert_eq!(sent.len(), 1, "the CAPABILITIES after it is answered");
            assert_eq!(mcs_request(&sent[0]).0, DRDYNVC_CHANNEL);
        }

        #[test]
        fn client_channel_reassembly_rejects_an_oversized_announcement() {
            // A FIRST announcing u32::MAX would make the announced length a
            // useless cap, so it must not open a chain at all, and the channel
            // must still take the next well-formed PDU. The rest of the chain
            // is skipped without a word: warning for each of its chunks
            // would be 640 lines for a 10 MB chain in 16,256-byte chunks.
            crate::test_log::install();
            let (mut session, inbox, sent) = session();
            session.rdpsnd_channel = Some(RDPSND_CHANNEL);
            session.drdynvc_channel = Some(DRDYNVC_CHANNEL);
            let chunk = [0x55u8; 64];
            let mut inbox_mut = inbox.borrow_mut();
            for channel in [RDPSND_CHANNEL, DRDYNVC_CHANNEL] {
                inbox_mut.extend(mcs_indication(
                    channel,
                    &vchan(u32::MAX, CHANNEL_FLAG_FIRST, &chunk),
                ));
                for _ in 0..32 {
                    inbox_mut.extend(mcs_indication(channel, &vchan(u32::MAX, 0, &chunk)));
                }
            }
            let caps = [0x50, 0x00, 0x02, 0x00]; // CAPABILITIES, version 2
            inbox_mut.extend(mcs_indication(
                DRDYNVC_CHANNEL,
                &vchan(4, CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST, &caps),
            ));
            drop(inbox_mut);
            recv_event_pends(&mut session);
            assert_eq!(
                warnings(),
                [
                    "[rdpsnd] channel PDU announces 4294967295 bytes, more than the 65539 a message can hold, dropped",
                    "[drdynvc] channel PDU announces 4294967295 bytes, more than the 65539 a message can hold, dropped",
                ],
                "one warning per dropped chain, not one per chunk of it"
            );
            let sent = sent.borrow();
            assert_eq!(
                sent.len(),
                1,
                "the CAPABILITIES after the flood is answered"
            );
            assert_eq!(mcs_request(&sent[0]).0, DRDYNVC_CHANNEL);
        }

        #[test]
        fn input_events_are_slow_path_input_pdus_on_the_io_channel() {
            let (mut session, _, sent) = session();
            block_on(session.send_key_down(0, 0x1E)).unwrap();
            block_on(session.send_mouse_move(100, 200)).unwrap();
            block_on(session.send_mouse_button(1, true, 1, 2)).unwrap();
            block_on(session.send_mouse_button(2, false, 3, 4)).unwrap();
            block_on(session.send_mouse_button(3, true, 5, 6)).unwrap();
            let sent = sent.borrow();
            let bodies: Vec<Vec<u8>> = sent.iter().map(|f| input_body(f)[4..].to_vec()).collect();
            assert_eq!(bodies[0], build_keyboard_event(0, 0x1E));
            assert_eq!(bodies[1], build_mouse_event(PTRFLAGS_MOVE, 100, 200));
            assert_eq!(
                bodies[2],
                build_mouse_event(PTRFLAGS_BUTTON1 | PTRFLAGS_DOWN, 1, 2)
            );
            assert_eq!(bodies[3], build_mouse_event(PTRFLAGS_BUTTON2, 3, 4));
            assert_eq!(
                bodies[4],
                build_mouse_event(PTRFLAGS_BUTTON3 | PTRFLAGS_DOWN, 5, 6)
            );
            for f in sent.iter() {
                assert_eq!(mcs_request(f).0, IO_CHANNEL);
            }
        }

        /// To a server without fast-path input every key, character and
        /// pointer event goes as a slow-path Input PDU on the I/O channel,
        /// whose user data the trace dumps show; its events are what the
        /// person types, a password into the remote greeter or Keys' text,
        /// which no line carries at any level (CLAUDE.md, Logging
        /// conventions). Through the session's own input methods, so the
        /// builders and the redaction are held to one another, as
        /// `login_at_trace_never_dumps_the_password` holds Client Info's
        /// (R1-59, docs/audit/2026-11-06-release-review/).
        #[test]
        fn slow_path_input_reaches_no_trace_dump() {
            crate::test_log::install();
            let (mut session, _, sent) = session();
            session.unicode_input = true;
            let typed = "S3cret";
            for code in typed.encode_utf16() {
                assert!(block_on(session.send_unicode_tap(code)).unwrap());
            }
            block_on(session.send_key_down(0, 0x1F)).unwrap();
            block_on(session.send_key_up(0, 0x1F)).unwrap();
            block_on(session.send_key_tap(0, 0x1F)).unwrap();
            let pdus = sent.borrow().len();
            assert_eq!(pdus, typed.len() + 3, "each went slow-path, a PDU a call");
            let records = crate::test_log::records();
            for layer in ["[X224] send", "[TPKT] send"] {
                let redacted = records
                    .iter()
                    .filter(|(_, m)| m.starts_with(layer) && m.contains("input events"))
                    .count();
                assert_eq!(redacted, pdus, "{layer}: {records:?}");
            }
            // Each event as its bytes read: messageType, keyboardFlags
            // (KBDFLAGS_RELEASE 0x8000 on a release), then the code.
            let mut forms = vec![
                "04 00 00 00 1f 00".to_owned(),
                "04 00 00 80 1f 00".to_owned(),
            ];
            for code in typed.encode_utf16() {
                let [lo, hi] = code.to_le_bytes();
                forms.push(format!("05 00 00 00 {lo:02x} {hi:02x}"));
                forms.push(format!("05 00 00 80 {lo:02x} {hi:02x}"));
            }
            for (_, line) in &records {
                for form in &forms {
                    assert!(!line.contains(form.as_str()), "{form} in {line}");
                }
            }
        }

        #[test]
        fn fastpath_input_is_only_offered_by_the_flag_that_means_it() {
            // 0x0008 is INPUT_FLAG_FASTPATH_INPUT, which only RDP 5.0 and
            // 5.1 servers send; every server since says 0x0020. A client
            // that checked the wrong bit would send slow-path to all of
            // them and never know.
            assert!(!fastpath_input_allowed(None));
            assert!(!fastpath_input_allowed(Some(0x0001)));
            assert!(!fastpath_input_allowed(Some(0x0008)));
            assert!(fastpath_input_allowed(Some(0x0020)));
            // What the spec's own annotated Demand Active carries.
            assert!(fastpath_input_allowed(Some(0x0035)));
        }

        #[test]
        fn unicode_input_is_only_offered_by_the_flag_that_means_it() {
            assert!(!unicode_input_allowed(None));
            // Fast-path, the side buttons and scancodes, but no 0x0010.
            assert!(!unicode_input_allowed(Some(0x0025)));
            // The spec's annotated Demand Active has it.
            assert!(unicode_input_allowed(Some(0x0035)));
            assert!(unicode_input_allowed(Some(0x0010)));
            // What grd advertises (the spike of 2026-10-20).
            assert!(unicode_input_allowed(Some(0x013D)));
        }

        #[test]
        fn the_horizontal_wheel_is_only_offered_by_the_flag_that_means_it() {
            assert!(!hwheel_input_allowed(None));
            // This client's own set until 2026-10-30, and the spec's annotated
            // Demand Active: neither has 0x0100.
            assert!(!hwheel_input_allowed(Some(0x003D)));
            assert!(!hwheel_input_allowed(Some(0x0035)));
            assert!(hwheel_input_allowed(Some(0x0100)));
            // What grd advertises (the spike of 2026-10-20).
            assert!(hwheel_input_allowed(Some(0x013D)));
        }

        #[test]
        fn a_server_without_the_horizontal_wheel_is_sent_none() {
            // MS-RDPBCGR 2.2.8.1.1.3.1.1.3: PTRFLAGS_HWHEEL "MUST NOT be sent
            // to a server that does not indicate support" (COR-005).
            let (mut session, _, sent) = session();
            session.fastpath_input = true;
            block_on(session.send_mouse_hwheel(120)).unwrap();
            block_on(session.send_mouse_hwheel(-120)).unwrap();
            assert!(
                sent.borrow().is_empty(),
                "nothing on the wire, and no error"
            );
            session.hwheel_input = true;
            block_on(session.send_mouse_hwheel(120)).unwrap();
            assert_eq!(sent.borrow().len(), 1);
        }

        #[test]
        fn a_character_tap_is_one_pdu_holding_its_press_and_its_release() {
            // As a key's tap: sent as two PDUs, a character whose release
            // went into a connection that had just dropped stayed pressed
            // on the remote desktop, which repeated it until the client was
            // back (the maintainer, 2026-12-07).
            let (mut session, _, sent) = session();
            session.unicode_input = true;
            assert!(block_on(session.send_unicode_tap(0x00E5)).unwrap());
            session.fastpath_input = true;
            assert!(block_on(session.send_unicode_tap(0x00E5)).unwrap());
            let sent = sent.borrow();
            assert_eq!(sent.len(), 2, "one PDU each way");
            // Slow-path: numEvents 2, then the press and the release, each
            // 2.2.8.1.1.3.1.1.2's event.
            let mut both = vec![2, 0, 0, 0];
            both.extend(build_unicode_event(0x00E5, false));
            both.extend(build_unicode_event(0x00E5, true));
            assert_eq!(input_body(&sent[0]), &both[..]);
            // Fast-path: numEvents 2 in the header's middle bits, then the
            // press and the release (0x01), each event code 4 over its unit.
            assert_eq!(
                sent[1],
                vec![0b0000_1000, 8, 0x80, 0xE5, 0x00, 0x81, 0xE5, 0x00]
            );
        }

        #[test]
        fn a_server_without_unicode_input_is_sent_no_character_tap() {
            let (mut session, _, sent) = session();
            session.fastpath_input = true;
            assert!(!block_on(session.send_unicode_tap(0x0061)).unwrap());
            assert!(
                sent.borrow().is_empty(),
                "nothing on the wire, and no error"
            );
        }

        #[test]
        fn a_demand_active_says_whether_characters_may_go() {
            let (mut session, inbox, _) = session();
            assert!(!session.unicode_input);
            inbox.borrow_mut().extend(mcs_indication(
                IO_CHANNEL,
                &demand_active_with_input(0x0002_0002, 0x013D),
            ));
            recv_event_pends(&mut session);
            assert!(
                session.unicode_input && session.fastpath_input && session.hwheel_input,
                "grd's flags"
            );
            inbox
                .borrow_mut()
                .extend(mcs_indication(IO_CHANNEL, &demand_active(0x0002_0003)));
            recv_event_pends(&mut session);
            assert!(
                !session.unicode_input && !session.hwheel_input,
                "taken away by a re-activation without it"
            );
        }

        /// A Demand Active's Bitmap Capability Set names the desktop in the
        /// session (MS-RDPBCGR 2.2.7.1.2): a reactivation at another size is
        /// confirmed at that size, the session's own size with it, said
        /// once at `info`; no event is made of it (PROTO-014). A side of 0 is
        /// no desktop and is kept out with a warning (D-12).
        #[test]
        fn a_demand_active_at_another_size_is_confirmed_at_that_size() {
            crate::test_log::install();
            let (mut session, inbox, sent) = session();
            assert_eq!((session.width, session.height), (1280, 800));
            inbox.borrow_mut().extend(mcs_indication(
                IO_CHANNEL,
                &demand_active_with_desktop(0x0002_0002, 1024, 768),
            ));
            recv_event_pends(&mut session);
            assert_eq!((session.width, session.height), (1024, 768));
            assert_eq!(
                confirmed_desktop(&sent.borrow()),
                Some((1024, 768)),
                "the Confirm Active's Bitmap set"
            );
            let said: Vec<String> = crate::test_log::records()
                .into_iter()
                .filter(|(l, m)| *l == log::Level::Info && m.contains("desktop is 1024x768"))
                .map(|(_, m)| m)
                .collect();
            assert_eq!(said.len(), 1, "{said:?}");
            sent.borrow_mut().clear();
            inbox.borrow_mut().extend(mcs_indication(
                IO_CHANNEL,
                &demand_active_with_desktop(0x0002_0003, 0, 768),
            ));
            recv_event_pends(&mut session);
            assert_eq!(
                (session.width, session.height),
                (1024, 768),
                "a width of 0 is no desktop"
            );
            assert_eq!(confirmed_desktop(&sent.borrow()), Some((1024, 768)));
            assert!(
                crate::test_log::records()
                    .iter()
                    .any(|(l, m)| *l == log::Level::Warn && m.contains("names a 0x768 desktop")),
                "the warning"
            );
        }

        #[test]
        fn fastpath_input_goes_out_without_tpkt_mcs_or_a_share_header() {
            let (mut session, _, sent) = session();
            session.fastpath_input = true;
            block_on(session.send_key_down(0, 0x1E)).unwrap();
            block_on(session.send_mouse_move(683, 367)).unwrap();

            let sent = sent.borrow();
            assert_eq!(sent.len(), 2);
            // A key press: fpInputHeader, length, then the two-byte event.
            assert_eq!(sent[0], vec![0b0000_0100, 4, 0x00, 0x1E]);
            // The move is the spec's own annotated example, under a header.
            assert_eq!(
                sent[1],
                vec![0b0000_0100, 9, 0x20, 0x00, 0x08, 0xab, 0x02, 0x6f, 0x01]
            );
            for frame in sent.iter() {
                assert_ne!(frame[0], 0x03, "a TPKT version byte would be read as one");
                assert_eq!(frame[0] & 0x03, 0, "action must say fast-path");
                assert_eq!(usize::from(frame[1]), frame.len(), "length counts all");
            }
        }

        #[test]
        fn a_key_tap_is_one_pdu_holding_its_press_and_its_release() {
            // A tap's two events in one PDU cannot be parted on the way, so
            // a network that stalls between them cannot leave the key held
            // for the remote desktop to repeat (the maintainer, 2026-10-28).
            let (mut session, _, sent) = session();
            block_on(session.send_key_tap(0x0100, 0x4B)).unwrap();
            session.fastpath_input = true;
            block_on(session.send_key_tap(0x0100, 0x4B)).unwrap();
            let sent = sent.borrow();
            assert_eq!(sent.len(), 2, "one PDU each way");
            // Slow-path: numEvents 2, then the press and the release, each
            // the twelve bytes of 2.2.8.1.1.3.1.1.1 with the press's flags.
            assert_eq!(
                input_body(&sent[0]),
                &[
                    2, 0, 0, 0, //
                    0, 0, 0, 0, 0x04, 0x00, 0x00, 0x01, 0x4B, 0, 0, 0, //
                    0, 0, 0, 0, 0x04, 0x00, 0x00, 0x81, 0x4B, 0, 0, 0,
                ]
            );
            // Fast-path: numEvents 2 in the header's middle bits, then the
            // two-byte events, EXTENDED (0x02) and RELEASE (0x01).
            assert_eq!(sent[1], vec![0b0000_1000, 6, 0x02, 0x4B, 0x03, 0x4B]);
        }

        #[test]
        fn the_same_events_are_far_smaller_than_slow_path() {
            // The whole point, asserted rather than left to the bench: the
            // bench says how long it takes, this says it is the same events.
            let (mut slow, _, slow_sent) = session();
            let (mut fast, _, fast_sent) = session();
            fast.fastpath_input = true;
            for s in [&mut slow, &mut fast] {
                block_on(s.send_key_down(0, 0x1E)).unwrap();
                block_on(s.send_key_up(0, 0x1E)).unwrap();
                block_on(s.send_mouse_move(100, 200)).unwrap();
            }
            let bytes = |frames: &Sent| -> usize { frames.borrow().iter().map(Vec::len).sum() };
            assert_eq!(bytes(&slow_sent), 48 * 3, "the slow-path baseline");
            assert_eq!(bytes(&fast_sent), 4 + 4 + 9);
        }

        #[test]
        fn every_event_kind_has_a_fastpath_form() {
            let (mut session, _, sent) = session();
            session.fastpath_input = true;
            session.hwheel_input = true;
            block_on(session.send_sync(0x02)).unwrap();
            block_on(session.send_mouse_button(1, true, 5, 6)).unwrap();
            block_on(session.send_mouse_button(4, true, 5, 6)).unwrap();
            block_on(session.send_mouse_wheel(120)).unwrap();
            block_on(session.send_mouse_hwheel(-120)).unwrap();

            let sent = sent.borrow();
            // eventCode is the high three bits: sync 3, mouse 1, mousex 2.
            let codes: Vec<u8> = sent.iter().map(|f| f[2] >> 5).collect();
            assert_eq!(codes, vec![3, 1, 2, 1, 1]);
            // Sync spends one byte where slow-path spends twelve: the
            // toggles ride in the header's own flag bits.
            assert_eq!(sent[0], vec![0b0000_0100, 3, 0x62]);
        }

        #[test]
        fn a_demand_active_switches_the_session_to_fastpath() {
            // The capability arrives mid-session too: a Deactivate All and a
            // new Demand Active run the capability exchange again
            // (MS-RDPBCGR 1.3.1.3), and the answer may differ.
            let (mut session, inbox, sent) = session();
            assert!(!session.fastpath_input);
            inbox.borrow_mut().extend(mcs_indication(
                IO_CHANNEL,
                &demand_active_with_fastpath(0x0002_0002),
            ));
            recv_event_pends(&mut session);
            assert!(session.fastpath_input, "the new caps say fast-path");
            assert_eq!(session.share_id, 0x0002_0002);

            sent.borrow_mut().clear();
            block_on(session.send_key_down(0, 0x1E)).unwrap();
            assert_eq!(sent.borrow()[0], vec![0b0000_0100, 4, 0x00, 0x1E]);
        }

        #[test]
        fn a_demand_active_without_the_capability_stays_slow_path() {
            let (mut session, inbox, _) = session();
            session.fastpath_input = true;
            inbox
                .borrow_mut()
                .extend(mcs_indication(IO_CHANNEL, &demand_active(0x0002_0002)));
            recv_event_pends(&mut session);
            assert!(
                !session.fastpath_input,
                "a re-activation that drops the capability takes it away too"
            );
        }

        #[test]
        fn request_keyframe_sends_again_after_two_seconds() {
            let (mut session, _, sent) = session();
            block_on(session.request_keyframe()).unwrap();
            assert_eq!(sent.borrow().len(), 2);
            backdate_last_keyframe(&mut session, Duration::from_secs(3));
            block_on(session.request_keyframe()).unwrap();
            assert_eq!(sent.borrow().len(), 4);
        }

        #[test]
        fn a_failed_send_surfaces_from_recv_event() {
            let (mut session, _, sent) = session();
            session.pending_acks.push_back(1);
            session.mcs.x224.tpkt_mut().transport_mut().broken.set(true);
            match block_on(session.recv_event()) {
                Err(RdpError::Io(m)) => assert_eq!(m, "boom"),
                Err(e) => panic!("unexpected error {e}"),
                Ok(_) => panic!("recv_event succeeded on a broken transport"),
            }
            assert_eq!(session.pending_acks, [1], "the ack is retried next time");
            assert!(sent.borrow().is_empty());
        }

        #[test]
        fn a_failed_send_on_rdpsnd_or_drdynvc_ends_the_session_too() {
            // CH-25: the same transport error on the I/O channel ends the
            // session; on these two it was logged and swallowed.
            let formats = server_formats();
            let caps = [0x50, 0x00, 0x02, 0x00]; // DYNVC_CAPS version 2
            for (channel, pdu) in [(RDPSND_CHANNEL, &formats[..]), (DRDYNVC_CHANNEL, &caps[..])] {
                let (mut session, inbox, _) = session();
                session.rdpsnd_channel = Some(RDPSND_CHANNEL);
                session.drdynvc_channel = Some(DRDYNVC_CHANNEL);
                inbox.borrow_mut().extend(mcs_indication(
                    channel,
                    &vchan(
                        pdu.len() as u32,
                        CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST,
                        pdu,
                    ),
                ));
                session.mcs.x224.tpkt_mut().transport_mut().broken.set(true);
                match block_on(session.recv_event()) {
                    Err(RdpError::Io(m)) => assert_eq!(m, "boom"),
                    Err(e) => panic!("unexpected error {e} on channel {channel}"),
                    Ok(_) => panic!("recv_event succeeded on channel {channel}"),
                }
            }
        }

        /// Polls `recv_event` until it pends or fails, at most `limit` times:
        /// every event the inbox makes, and nothing past it.
        fn drain_events(session: &mut RdpSession<Scripted>, limit: usize) {
            for _ in 0..limit {
                let mut fut = Box::pin(session.recv_event());
                match poll_once(&mut fut) {
                    Poll::Ready(Ok(_)) => {}
                    Poll::Ready(Err(_)) | Poll::Pending => return,
                }
            }
        }

        proptest::proptest! {
            /// CH-55: the share-control dispatch (Demand Active, Data,
            /// redirection, error info) reads server bytes; whatever an
            /// I/O channel PDU holds, `recv_event` returns or fails, never
            /// panics.
            #[test]
            fn arbitrary_io_channel_pdus_never_panic(
                pdus in proptest::collection::vec(
                    proptest::collection::vec(proptest::prelude::any::<u8>(), 0..300),
                    1..4,
                ),
            ) {
                let (mut session, inbox, _) = session();
                for pdu in &pdus {
                    inbox.borrow_mut().extend(mcs_indication(IO_CHANNEL, pdu));
                }
                drain_events(&mut session, 64);
            }

            /// The same for share-control PDUs that start well formed, so the
            /// fuzzing reaches the arms behind the header.
            #[test]
            fn share_control_pdus_with_arbitrary_bodies_never_panic(
                pdu_type in proptest::prop_oneof![
                    proptest::strategy::Just(0x11u16), // Demand Active
                    proptest::strategy::Just(0x16), // Deactivate All
                    proptest::strategy::Just(0x17), // Data
                    proptest::strategy::Just(0x1A), // Server Redirection
                    proptest::prelude::any::<u16>(),
                ],
                body in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..300),
            ) {
                let mut pdu = ((body.len() + 6) as u16).to_le_bytes().to_vec();
                pdu.extend_from_slice(&pdu_type.to_le_bytes());
                pdu.extend_from_slice(&USER_CHANNEL.to_le_bytes());
                pdu.extend_from_slice(&body);
                let (mut session, inbox, _) = session();
                inbox.borrow_mut().extend(mcs_indication(IO_CHANNEL, &pdu));
                drain_events(&mut session, 64);
            }

            /// And for fast-path output: arbitrary updates in a well-formed
            /// frame.
            #[test]
            fn arbitrary_fastpath_updates_never_panic(
                updates in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..400),
            ) {
                let (mut session, inbox, _) = session();
                inbox.borrow_mut().extend(fastpath_frame(&updates));
                drain_events(&mut session, 64);
            }
        }
    }
}
