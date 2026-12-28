//! What a login is given, and how many redirections it may follow.
//!
//! `Credentials` and `LoginOptions` are what a frontend hands `login`, and
//! `LoginOptions::follow` is how it builds the options for the reconnect a
//! Server Redirection PDU asks for. `RedirectBudget` is the counter that says
//! when to stop following those, one rule rather than one per frontend
//! (WASM-10). All four are public API, re-exported from `client`
//! and from the crate root.

use crate::client::RdpEvent;
#[cfg(doc)]
use crate::client::RdpSession;
use crate::protocol::cliprdr::{ClipboardControls, ClipboardDirection};
use crate::protocol::lic::{License, LicenseDevice, LicenseNews};
use crate::protocol::rail::Program;
use crate::protocol::rdpedisp::DisplayScale;
use crate::protocol::redirection::{RedirectCredentials, ServerRedirection, REDIRECT_CREDENTIALS};
use std::rc::Rc;
use std::time::Duration;

/// A monotonic clock the frontend lends the session: the time since an
/// origin of the frontend's choosing, read whenever a rule needs "now".
///
/// The clipboard's request timeout, copy intent and echo window read it
/// (docs/design/2026-09-28-clipboard.md). It is lent rather than read by
/// core, which has a clock of its own on every target (`web_time::Instant`,
/// the keyframe throttle's), so that the frontend picks the time base and
/// a test can move time by hand to each window's edge without sleeping:
/// the browser hands in `performance.now()`, which is monotonic.
/// It must not go back ([`LoginOptions::clock`]). Without one those three
/// rules are not timed at all. `Rc` because the core is single-threaded and
/// the session keeps it for as long as it lives.
pub type Clock = Rc<dyn Fn() -> Duration>;

/// Login credentials. Deliberately no `Debug`: the password must never end up
/// in a log line.
///
/// Dropping a `Credentials` wipes all three strings, so the password does not
/// stay in the heap after the login that used it -- every clone made for a
/// redirect reconnect wipes its own copy the same way (SEC-18).
///
/// A wipe in `Drop` covers the whole struct going away, not a single field
/// being overwritten: assigning to `password` drops the previous `String`
/// through `String`'s own `Drop`, which does not clear it. The one place that
/// happens is `LoginOptions::follow_with`, where a redirect's one-time
/// password replaces the original. Fixing that needs the field to be a
/// `zeroize::Zeroizing<String>`, which changes the type every caller
/// constructs, so it is not done here.
#[derive(Clone)]
pub struct Credentials {
    /// NetBIOS or DNS domain to authenticate against. Empty for a local
    /// account; it is sent as the NTLM domain name and, when non-empty, as the
    /// `Domain` field of the Client Info PDU.
    pub domain: String,
    /// Account name, without the domain prefix: use `domain`/`user`, not
    /// `DOMAIN\\user` in this field.
    pub user: String,
    /// Cleartext password. NTLM proves it without sending it (the response
    /// is keyed from it); the Client Info PDU carries it in the clear, which
    /// is why the session is only safe over the TLS the transport sets up.
    /// Wiped on drop.
    pub password: String,
}

impl zeroize::Zeroize for Credentials {
    fn zeroize(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.domain);
        zeroize::Zeroize::zeroize(&mut self.user);
        zeroize::Zeroize::zeroize(&mut self.password);
    }
}

impl Drop for Credentials {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(self);
    }
}

// The `Drop` above wipes every field, which is what the marker promises.
impl zeroize::ZeroizeOnDrop for Credentials {}

/// What a redirected login signs in with when the server selects RDSTLS
/// (MS-RDPBCGR 5.4.5.3) rather than CredSSP: the Server Redirection PDU's
/// RedirectionGuid, UserName and Password (2.2.13.1), which the
/// Authentication Request with Password Credentials carries back (2.2.17.2).
///
/// The GUID and password are the PDU's bytes as they arrived, never
/// re-encoded; the user is the name it carried, half of grd's one-time
/// credential. So `Debug` prints lengths alone, and dropping one wipes all
/// three, as [`Credentials`] wipes its own.
#[derive(Clone)]
pub struct RdstlsCredentials {
    guid: Vec<u8>,
    user: String,
    password: Vec<u8>,
}

impl RdstlsCredentials {
    /// The three, as a redirect hands them over.
    #[must_use]
    pub fn new(guid: Vec<u8>, user: String, password: Vec<u8>) -> Self {
        RdstlsCredentials {
            guid,
            user,
            password,
        }
    }

    /// The credentials `redirect` carries for RDSTLS, or `None` when it
    /// lacks its RedirectionGuid, its UserName or its Password, any of
    /// which 2.2.17.2 needs.
    #[must_use]
    pub fn from_redirect(redirect: &ServerRedirection) -> Option<Self> {
        Some(RdstlsCredentials::new(
            redirect.redirection_guid.clone()?,
            redirect.username.clone()?,
            redirect.password_blob.clone()?,
        ))
    }

    /// RedirectionGuid, as the redirect carried it.
    #[must_use]
    pub fn guid(&self) -> &[u8] {
        &self.guid
    }

    /// The redirect's UserName.
    #[must_use]
    pub fn user(&self) -> &str {
        &self.user
    }

    /// The redirect's Password field, as it carried it.
    #[must_use]
    pub fn password(&self) -> &[u8] {
        &self.password
    }
}

impl std::fmt::Debug for RdstlsCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RdstlsCredentials")
            .field("guid", &format_args!("<{} bytes>", self.guid.len()))
            .field(
                "user",
                &format_args!("<{} chars>", self.user.chars().count()),
            )
            .field("password", &format_args!("<{} bytes>", self.password.len()))
            .finish()
    }
}

impl zeroize::Zeroize for RdstlsCredentials {
    fn zeroize(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.guid);
        zeroize::Zeroize::zeroize(&mut self.user);
        zeroize::Zeroize::zeroize(&mut self.password);
    }
}

impl Drop for RdstlsCredentials {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(self);
    }
}

// The `Drop` above wipes every field, which is what the marker promises.
impl zeroize::ZeroizeOnDrop for RdstlsCredentials {}

/// What the login, and the session after it, is doing, for a frontend's
/// progress line (docs/design/2026-10-30-connect-progress.md). Reported
/// through [`LoginOptions::stage_sink`] as each phase begins, and from the
/// server's own words where it has any: a Status Info PDU (MS-RDPBCGR
/// 2.2.5.2), which a server sends only to a client that set
/// `RNS_UD_CS_SUPPORT_STATUSINFO_PDU`, or a Save Session Info PDU
/// (2.2.10.1), asked for with `INFO_LOGONNOTIFY` and `INFO_LOGONERRORS`.
/// gnome-remote-desktop sends neither. [`Stage::name`] is the spelling a
/// frontend keys its words on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stage {
    /// The X.224 Connection Request is on its way.
    Negotiating,
    /// TLS is being set up.
    Securing,
    /// CredSSP or RDSTLS is signing in.
    Authenticating,
    /// MCS, the channels and Client Info.
    Connecting,
    /// Licensing, and the wait for Demand Active.
    Licensing,
    /// Demand Active to Font Map.
    Activating,
    /// The Font Map came: the session is ready.
    Ready,
    /// The server's Status Info PDU (2.2.5.2): its `statusCode`, such as
    /// TS_STATUS_FINDING_DESTINATION (0x401) or TS_STATUS_VM_STARTING
    /// (0x503).
    ServerStatus(u32),
    /// The server's Save Session Info PDU (2.2.10.1.1) says the logon
    /// happened: a Logon Info, a Plain Notify, or a Logon Info Extended
    /// without errors. Nothing of the names it may carry is read.
    LoggedOn,
    /// The server's Logon Errors Info (2.2.10.1.1.4.1.1): its
    /// `ErrorNotificationType` and `ErrorNotificationData`.
    LogonError {
        /// `ErrorNotificationType`: an NTSTATUS, or LOGON_MSG_* (0xFFFFFFF8
        /// to 0xFFFFFFFE) and ERROR_CODE_ACCESS_DENIED (0xFFFFFFFF).
        kind: u32,
        /// `ErrorNotificationData`: a session id, or LOGON_FAILED_BAD_PASSWORD
        /// (0), LOGON_FAILED_UPDATE_PASSWORD (1), LOGON_FAILED_OTHER (2) or
        /// LOGON_WARNING (3).
        data: u32,
    },
}

impl Stage {
    /// The names of the stages that carry no number, in the order a login
    /// reports them, then the logon's; a frontend's words are held to them.
    pub const NAMES: [&'static str; 8] = [
        "negotiating",
        "securing",
        "authenticating",
        "connecting",
        "licensing",
        "activating",
        "ready",
        "logged-on",
    ];

    /// The stage's name: one of [`Stage::NAMES`], `status:<code>` for a
    /// server status (the code in decimal), `logon-error:<type>:<data>`
    /// for a logon error.
    pub fn name(&self) -> String {
        match self {
            Stage::Negotiating => "negotiating".into(),
            Stage::Securing => "securing".into(),
            Stage::Authenticating => "authenticating".into(),
            Stage::Connecting => "connecting".into(),
            Stage::Licensing => "licensing".into(),
            Stage::Activating => "activating".into(),
            Stage::Ready => "ready".into(),
            Stage::ServerStatus(code) => format!("status:{code}"),
            Stage::LoggedOn => "logged-on".into(),
            Stage::LogonError { kind, data } => format!("logon-error:{kind}:{data}"),
        }
    }
}

/// Where a login reports its [`Stage`]s: a frontend's closure, shared
/// (`Rc`, since the core is single-threaded) so the options stay `Clone` and
/// a redirected login's options carry it on.
pub type StageSink = std::rc::Rc<dyn Fn(Stage)>;

/// Where a login's licensing is heard of (`LoginOptions::license_sink`): a
/// frontend's closure, shared as the [`StageSink`] is.
pub type LicenseSink = std::rc::Rc<dyn Fn(LicenseNews)>;

/// Where a session reports what it has heard of the network
/// ([`NetworkSeen`](crate::protocol::autodetect::NetworkSeen)), each time a
/// round-trip request or a Network Characteristics Result changes it, and
/// at the start of each login, whose counts start at 0: a frontend's
/// closure, shared as the [`StageSink`] is.
pub type NetworkSink = std::rc::Rc<dyn Fn(crate::protocol::autodetect::NetworkSeen)>;

/// Everything `RdpSession::login` needs besides the transport.
///
/// `routing_token`, `redirected_session_id` and `rdstls` are set on a
/// reconnect that follows a Server Redirection PDU, see
/// [`LoginOptions::follow`], and the routing token alone on one that rejoins
/// a session after a drop, see [`LoginOptions::rejoin`].
///
/// # Examples
///
/// ```
/// use remo_core::{Credentials, LoginOptions};
///
/// let mut options = LoginOptions::new(
///     Credentials {
///         domain: String::new(),
///         user: "alice".into(),
///         password: "hunter2".into(),
///     },
///     1280,
///     800,
/// );
/// // Defaults worth knowing: en-US layout, first login.
/// assert_eq!(options.kbd_layout, 0x0409);
/// assert_eq!(options.redirected_session_id, 0);
///
/// // Swedish layout instead, for a server that reads it.
/// options.kbd_layout = 0x041D;
/// ```
#[derive(Clone)]
pub struct LoginOptions {
    /// Who to log in as. Moved into the session and wiped when it is dropped.
    pub credentials: Credentials,
    /// Requested desktop width in pixels. The server may hand back something
    /// else during activation, and a later [`RdpEvent::Resize`] overrides it
    /// again, so treat it as a request rather than a setting.
    pub width: u16,
    /// Requested desktop height in pixels, with the same caveat as `width`.
    pub height: u16,
    /// The active input locale identifier sent in Client Core Data
    /// (MS-RDPBCGR 2.2.1.3.2), e.g. `0x0409` for en-US or `0x041D` for
    /// sv-SE. The browser sends each key's place, not its character
    /// (2.2.8.1.1.3.1.1.1), so this names the layout the user types on, for
    /// a server that reads it; what a server does with it is its own
    /// choice: gnome-remote-desktop typed through its own Swedish layout
    /// with `0x0409` sent (measured 2026-10-01).
    pub kbd_layout: u32,
    /// Whether to negotiate audio output.
    ///
    /// `true` asks for the `rdpsnd` static channel and accepts the server's
    /// `AUDIO_PLAYBACK_DVC`; `false` names neither, and Client Info says
    /// INFO_NOAUDIOPLAYBACK (MS-RDPBCGR 2.2.1.11.1.1). Nothing weaker works
    /// against a server that captures on demand: gnome-remote-desktop starts
    /// capturing the session's audio, and takes over the default sink, as
    /// soon as the channel exists, whether or not anything plays it.
    pub audio: bool,
    /// Whether to offer Opus (`WAVE_FORMAT_OPUS`) back to a server that
    /// offers it, as well as PCM.
    ///
    /// Set it only when the frontend can decode Opus (RFC 6716): core never
    /// decodes, it hands each Opus block up as one packet. With it set and
    /// the server offering Opus, the server is led to send Opus
    /// (gnome-remote-desktop at 48 kHz stereo), a fraction of PCM's
    /// bandwidth; otherwise PCM plays, as before. Needs [`audio`](Self::audio)
    /// on to mean anything (`docs/design/2026-11-01-sound-settings.md`).
    pub audio_opus: bool,
    /// The display scale to ask for at login (MS-RDPBCGR 2.2.1.3.2), or
    /// `None` for an ordinary display.
    ///
    /// This is what makes a high-DPI session arrive *already* scaled rather
    /// than connecting at one size and being asked for another a moment
    /// later, which the user sees as the picture rebuilding itself. The same
    /// pair can be sent mid-session over MS-RDPEDISP; sending it here is how
    /// the first frame is right.
    pub scale: Option<DisplayScale>,
    /// Several monitors to ask for at login (MS-RDPBCGR 2.2.1.3.6), or
    /// `None` for one.
    ///
    /// When the server takes them, the session's desktop is the monitors'
    /// union and `width`/`height` are not used (Client Core Data carries the
    /// union only while it fits within 8192 each way, and the primary's size
    /// otherwise, [`crate::protocol::t125::gcc::MonitorLayout`]); the first
    /// [`RdpEvent::Resize`] says which layout it chose. A server whose
    /// X.224 Connection Confirm does not advertise Extended Client Data
    /// Blocks, which the spec says MUST NOT be sent this layout, is asked for
    /// the primary monitor alone, with a warning.
    pub monitors: Option<crate::protocol::t125::gcc::MonitorLayout>,
    /// Acknowledge an RDPGFX frame of raw H.264 only once the frontend has
    /// reported it decoded through `RdpSession::frame_decoded`, rather than
    /// when it arrives. For a frontend that decodes H.264 itself and
    /// asynchronously, the browser's `VideoDecoder`: the acknowledgement is
    /// what paces the server, and measured against gnome-remote-desktop a
    /// decoder of 20 frames a second fell 39 s behind a 60 fps stream
    /// without it and stayed within 92 ms with it
    /// (`docs/design/2026-09-23-frame-acks.md`). Off by default, when each
    /// frame is acknowledged at its END_FRAME, as soon as core has handed its
    /// pictures on.
    pub ack_frames_when_decoded: bool,
    /// Share the clipboard, and which way text may cross (MS-RDPECLIP), or
    /// `None` not to.
    ///
    /// `Some` names the `cliprdr` static channel in Client Network Data
    /// (MS-RDPBCGR 2.2.1.3.4), and naming it is what makes the server open
    /// its clipboard, so the channel is fixed for the session, as `audio`'s
    /// is. The direction is a filter this client applies and can change
    /// mid-session with `RdpSession::set_clipboard_direction`. Off by
    /// default: a server with the channel reads what is offered and can
    /// replace the local clipboard (docs/design/2026-09-28-clipboard.md,
    /// "Security").
    pub clipboard: Option<ClipboardDirection>,
    /// Which control characters a remote text loses before the frontend
    /// sees it; read only when `clipboard` is `Some`. `Strip` in
    /// [`LoginOptions::new`], and changeable mid-session with
    /// `RdpSession::set_clipboard_controls`, since no PDU carries it.
    pub clipboard_controls: ClipboardControls,
    /// The largest text that crosses either way, in bytes as CF_UNICODETEXT
    /// carries it ([`unicode_text_len`](crate::unicode_text_len)); read only
    /// when `clipboard` is `Some`.
    /// [`DEFAULT_CLIPBOARD_TEXT_BYTES`](crate::DEFAULT_CLIPBOARD_TEXT_BYTES),
    /// 2 MiB, in [`LoginOptions::new`], held to
    /// [`MAX_CLIPBOARD_TEXT_BYTES`](crate::MAX_CLIPBOARD_TEXT_BYTES), 32 MiB,
    /// and changeable mid-session with
    /// `RdpSession::set_clipboard_text_limit`, since no PDU carries it. An
    /// offer past it is `ClipboardOffer::TooLarge` and a remote text past
    /// it `NotCopied::TooLarge`
    /// (docs/design/2026-11-23-a-paste-in-slices.md, 14).
    pub clipboard_text_limit: usize,
    /// Fetch and offer images too, as PNG and CF_DIB, not text alone
    /// (docs/design/2026-10-17-clipboard-images.md, D1); read only when
    /// `clipboard` is `Some`. Off in [`LoginOptions::new`]: a frontend that
    /// cannot put an image on the local clipboard leaves it off, so nothing
    /// crosses the link it cannot use. Fixed for the session, and kept by
    /// [`follow`](Self::follow).
    pub clipboard_images: bool,
    /// Fetch and offer files too, as MS-RDPECLIP file streams
    /// (docs/design/2026-10-22-files-through-the-clipboard.md, 1); read only
    /// when `clipboard` is `Some`. The client then advertises
    /// CB_STREAM_FILECLIP_ENABLED and CB_FILECLIP_NO_FILE_PATHS. Off in
    /// [`LoginOptions::new`]; fixed for the session, and kept by
    /// [`follow`](Self::follow).
    pub clipboard_files: bool,
    /// Whether the clipboard's large messages leave a slice at a time, when
    /// the frontend says (docs/design/2026-11-23-a-paste-in-slices.md, 6);
    /// read only when `clipboard` is `Some`. A frontend that sets it owes
    /// the session a call of
    /// [`RdpSession::send_clipboard_slice`](crate::RdpSession::send_clipboard_slice)
    /// for as long as
    /// [`RdpSession::clipboard_slices_waiting`](crate::RdpSession::clipboard_slices_waiting)
    /// is not 0, between which its other work runs: a browser's sound and
    /// typing share one thread with a paste, and a text of a megabyte sent
    /// in one go held that thread long enough to be heard. Off in
    /// [`LoginOptions::new`], and a session then sends every message whole
    /// as it is made; kept by [`follow`](Self::follow).
    pub clipboard_in_slices: bool,
    /// Whether the last chunk of a text's answer that leaves in slices is
    /// held back until the frontend lets it go; read only with
    /// [`clipboard_in_slices`](Self::clipboard_in_slices).
    ///
    /// **A workaround for gnome-remote-desktop, not a rule of RDP's**
    /// (docs/design/2026-11-24-a-text-that-arrives-late.md, SC-35 of
    /// docs/audit/2026-11-16-server-compatibility.md). gnome-remote-desktop
    /// waits four seconds from its Format Data Request for the whole answer
    /// (`MAX_WAIT_TIME_MS` in its `grd-clipboard-rdp.c`), sees nothing of an
    /// answer still arriving, drops one that lands later, and asks again
    /// when the application pastes: a text whose upload took longer was
    /// pasted as nothing and uploaded twice. MS-RDPECLIP sets no such
    /// deadline and gives a client no way to ask for time. But an answer
    /// names no request (2.2.5.2), and a channel message completes at its
    /// last chunk (MS-RDPBCGR 3.1.5.2.1): with every chunk but the last
    /// already at the server, the last one completes the answer to the
    /// application's own request within a round trip. So a frontend that
    /// can tell that a text has arrived late keeps the last chunk for that
    /// request: [`RdpSession::clipboard_end_held`](crate::RdpSession::clipboard_end_held)
    /// says when one is held, and
    /// [`RdpSession::send_clipboard_end`](crate::RdpSession::send_clipboard_end)
    /// lets it go. Off in [`LoginOptions::new`]; kept by
    /// [`follow`](Self::follow).
    pub clipboard_end_held: bool,
    /// Whether the session accepts the server's camera channels (MS-RDPECAM;
    /// docs/design/2026-12-03-camera-microphone-and-usb.md): the enumerator,
    /// and each camera's channel once the frontend has announced the camera
    /// with [`RdpSession::add_camera`](crate::RdpSession::add_camera).
    /// Accepting shares nothing: a camera exists in the session only once the
    /// frontend adds one. Off in [`LoginOptions::new`]; kept by
    /// [`follow`](Self::follow) and [`rejoin`](Self::rejoin).
    pub camera: bool,
    /// Whether the session takes a microphone (MS-RDPEAI): Client Info then
    /// sets `INFO_AUDIOCAPTURE` (MS-RDPBCGR 2.2.1.11.1.1), without which
    /// neither gnome-remote-desktop nor Windows opens `AUDIO_INPUT`, and the
    /// session accepts that channel. What the server hears is what the
    /// frontend sends with [`RdpSession::microphone_data`](crate::RdpSession::microphone_data).
    /// Off in [`LoginOptions::new`]; kept by [`follow`](Self::follow) and
    /// [`rejoin`](Self::rejoin).
    pub microphone: bool,
    /// Whether the session accepts the server's USB channels (MS-RDPEUSB,
    /// `URBDRC`). Accepting shares nothing: a device goes only once the
    /// frontend adds one with [`RdpSession::usb_add`](crate::RdpSession::usb_add).
    /// Off in [`LoginOptions::new`]; kept by [`follow`](Self::follow) and
    /// [`rejoin`](Self::rejoin).
    pub usb: bool,
    /// Whether the frontend may put a printer in the session
    /// (MS-RDPEPC; docs/design/2026-12-27-printing-to-this-computer.md): the
    /// login names the `rdpdr` static channel, and `rdpsnd` with it even
    /// with [`audio`](Self::audio) off, without which a Windows server
    /// starts no device redirection; the session is silent all the same.
    /// Nothing is in the session until
    /// [`RdpSession::share_printer`](crate::RdpSession::share_printer). Off in
    /// [`LoginOptions::new`]; kept by [`follow`](Self::follow) and
    /// [`rejoin`](Self::rejoin).
    pub printer: bool,
    /// Whether the frontend may put a folder of this computer's in the
    /// session, read-only (MS-RDPEFS;
    /// docs/design/2026-12-28-a-folder-of-this-computers.md): the same
    /// channels are named as for [`printer`](Self::printer), and nothing is
    /// in the session until
    /// [`RdpSession::share_drive`](crate::RdpSession::share_drive). Off in
    /// [`LoginOptions::new`]; kept by [`follow`](Self::follow) and
    /// [`rejoin`](Self::rejoin).
    pub drive: bool,
    /// The one program to open in place of a desktop (MS-RDPERP;
    /// docs/design/2026-12-28-one-program-in-the-tab.md), or `None` for the
    /// desktop. The session then has
    /// [`RdpEvent::Program`](crate::RdpEvent::Program), and a server that
    /// opens no single programs ends the login. `None` in
    /// [`LoginOptions::new`]; kept by [`follow`](Self::follow) and
    /// [`rejoin`](Self::rejoin).
    pub program: Option<Program>,
    /// What this client is to a licence server (MS-RDPELE), for a Remote
    /// Desktop Session Host that asks for a client access licence; `None`
    /// refuses such a server. A licence server hands each device one licence
    /// and finds it again by this, so a frontend gives the same value at
    /// every login. `None` in [`LoginOptions::new`]; kept by
    /// [`follow`](Self::follow) and [`rejoin`](Self::rejoin).
    pub license_device: Option<LicenseDevice>,
    /// The licences this device was issued at earlier logins, as the frontend
    /// kept them: a server that asks for one of them is given it back.
    /// Empty in [`LoginOptions::new`]; kept by [`follow`](Self::follow) and
    /// [`rejoin`](Self::rejoin).
    pub licenses: Vec<License>,
    /// Where a server's asking for a licence and the licence it issues are
    /// said, for the frontend to keep the device's identity and the licence
    /// for the next login, or `None` for nowhere. Carried as
    /// [`license_device`](Self::license_device) is.
    pub license_sink: Option<LicenseSink>,
    /// The frontend's [`Clock`], or `None`: then no clipboard request
    /// expires by age, every key or button event since the server answered
    /// the first Format List counts as the user's copy intent, and an offer
    /// of the text last delivered is held back only until the remote
    /// clipboard moves on, with no echo window after it.
    ///
    /// The clock must not go back, so a wall clock will not do. The
    /// clipboard reads a time before one it recorded as no time since it,
    /// so a clock stepped back would hold a request past its timeout, and
    /// keep a key pressed before the step counting as copy intent and the
    /// echo window open, for as long as the step.
    pub clock: Option<Clock>,
    /// Where the login reports what it is doing, or `None` for nowhere
    /// (docs/design/2026-10-30-connect-progress.md). Carried by
    /// [`follow`](Self::follow) and [`rejoin`](Self::rejoin), so a redirected
    /// login's stages reach the same line.
    pub stage_sink: Option<StageSink>,
    /// Where the session reports what it hears of the network, or `None`
    /// for nowhere (docs/design/2026-11-04-monitor.md): during the login and
    /// after it, as each round-trip request or result is handled, whether or
    /// not an event follows. Carried by [`follow`](Self::follow) and
    /// [`rejoin`](Self::rejoin); each login's counts start at 0, which the
    /// login tells it before it reads anything, so a redirected login does
    /// not leave the earlier server's numbers standing.
    pub network_sink: Option<NetworkSink>,
    /// LoadBalanceInfo from a Server Redirection PDU, sent verbatim as the
    /// X.224 routing token instead of the mstshash cookie.
    pub routing_token: Option<Vec<u8>>,
    /// SessionID from a Server Redirection PDU, echoed in Client Cluster Data.
    pub redirected_session_id: u32,
    /// What to sign in with over RDSTLS, which the login then asks for
    /// beside TLS and CredSSP (MS-RDPBCGR 5.4.5.3), or `None` not to ask for
    /// it. [`follow`](Self::follow) sets it from a redirect that carries
    /// them; [`without_rdstls`](Self::without_rdstls) takes it away, for a
    /// connection whose server certificate is not checked, since RDSTLS
    /// hands the one-time password over in the clear inside TLS (D3 of
    /// docs/design/2026-10-21-rejoin-after-a-drop.md).
    pub rdstls: Option<RdstlsCredentials>,
}

impl LoginOptions {
    /// Options with today's defaults: US keyboard layout, audio on,
    /// no clipboard (and `strip` for its controls), no clock, one desktop at
    /// no scale, frames acknowledged at END_FRAME, no routing token.
    pub fn new(credentials: Credentials, width: u16, height: u16) -> Self {
        LoginOptions {
            credentials,
            width,
            height,
            kbd_layout: 0x0409,
            audio: true,
            audio_opus: false,
            routing_token: None,
            redirected_session_id: 0,
            rdstls: None,
            scale: None,
            monitors: None,
            ack_frames_when_decoded: false,
            clipboard: None,
            clipboard_controls: ClipboardControls::Strip,
            clipboard_text_limit: crate::DEFAULT_CLIPBOARD_TEXT_BYTES,
            clipboard_images: false,
            clipboard_files: false,
            clipboard_in_slices: false,
            clipboard_end_held: false,
            camera: false,
            microphone: false,
            usb: false,
            printer: false,
            drive: false,
            program: None,
            license_device: None,
            licenses: Vec::new(),
            license_sink: None,
            clock: None,
            stage_sink: None,
            network_sink: None,
        }
    }

    /// Report `stage` to the sink, if there is one.
    pub(crate) fn stage(&self, stage: Stage) {
        if let Some(sink) = &self.stage_sink {
            sink(stage);
        }
    }

    /// Whether the frontend may put a device of `rdpdr`'s in the session.
    pub(crate) fn redirects(&self) -> bool {
        self.printer || self.drive
    }

    /// The options for the reconnect that follows `redirect`, using the
    /// crate-wide [`REDIRECT_CREDENTIALS`] toggle.
    pub fn follow(&self, redirect: &ServerRedirection) -> LoginOptions {
        self.follow_with(redirect, REDIRECT_CREDENTIALS)
    }

    /// Like [`LoginOptions::follow`] with an explicit credential mode.
    ///
    /// Rules (FreeRDP's rdp_redirection_apply_settings): with `OneTime` the
    /// username and password are replaced when the PDU carries them; the
    /// domain is replaced only when LB_DOMAIN is present; the routing token
    /// becomes the raw LoadBalanceInfo (or is cleared when absent); the
    /// session id is copied; the RDSTLS credentials are the redirect's
    /// ([`RdstlsCredentials::from_redirect`]), or none when it lacks them;
    /// size, keyboard layout, audio (and `audio_opus`), scale, monitors,
    /// `ack_frames_when_decoded`, the clipboard's direction,
    /// control-character mode, text limit, images, files and slices, the
    /// devices (camera, microphone, USB, printer, folder), the one program,
    /// what this client is to a licence server and the clock are kept.
    /// With `Original` the first login's username and password are kept.
    ///
    /// Crate-private on purpose: `caps.rs` always advertises the osType of
    /// [`REDIRECT_CREDENTIALS`], and gnome-remote-desktop picks the credentials
    /// it expects on the reconnect from that osType, so a caller choosing a
    /// different mode here would fail NLA. [`LoginOptions::follow`] is the
    /// public entry point.
    pub(crate) fn follow_with(
        &self,
        redirect: &ServerRedirection,
        mode: RedirectCredentials,
    ) -> LoginOptions {
        let mut next = self.clone();
        if mode.uses_one_time_credentials() {
            if let Some(user) = &redirect.username {
                next.credentials.user = user.clone();
            }
            if let Some(password) = &redirect.password {
                next.credentials.password = password.clone();
            }
        }
        if let Some(domain) = &redirect.domain {
            next.credentials.domain = domain.clone();
        }
        next.routing_token = redirect.load_balance_info.clone();
        next.redirected_session_id = redirect.session_id;
        next.rdstls = RdstlsCredentials::from_redirect(redirect);
        next
    }

    /// These options without RDSTLS: the login asks for TLS and CredSSP
    /// only, and signs in with [`credentials`](Self::credentials). For a
    /// redirected login over a connection whose server certificate is not
    /// checked (D3 of docs/design/2026-10-21-rejoin-after-a-drop.md): RDSTLS
    /// hands the one-time password over in the clear inside TLS, where
    /// CredSSP gives a terminating man in the middle only an NTLMv2
    /// response.
    #[must_use]
    pub fn without_rdstls(mut self) -> Self {
        self.rdstls = None;
        self
    }

    /// The options that rejoin a session after a drop: these, the person's
    /// own, with `token` as the routing token, no RDSTLS and no redirected
    /// session id (D4 of docs/design/2026-10-21-rejoin-after-a-drop.md).
    ///
    /// `token` is the routing token of the lost session's last login, which
    /// grd routes to the handover daemon that last had the session. That
    /// daemon takes the person's credential over CredSSP from a Windows NT
    /// client that did not ask for RDSTLS ([`REDIRECT_CREDENTIALS`]), and the
    /// one-time credential a redirect carried is spent, so none is sent.
    #[must_use]
    pub fn rejoin(&self, token: Vec<u8>) -> LoginOptions {
        let mut next = self.clone();
        next.routing_token = Some(token);
        next.rdstls = None;
        next.redirected_session_id = 0;
        next
    }
}

/// How many Server Redirection PDUs (MS-RDPBCGR 2.2.13.1) a frontend follows
/// before it gives up.
///
/// A redirection ends the session and asks the client to log in again, so a
/// server that sends one every time turns a client into a reconnect loop. The
/// count is *consecutive*, and what ends a run is a session that was
/// genuinely used: [`RedirectBudget::observe`] clears the count on the first
/// event that only a server serving the desktop produces. A server that hands
/// a working session over once an hour is therefore never cut off, while one
/// that logs a client in and redirects it again is stopped after
/// [`RedirectBudget::max`] attempts.
///
/// [`RdpEvent::Ready`] deliberately does *not* clear it. Every redirection is
/// preceded by a successful login — `recv_event` is the only place one is
/// acted on, and one that arrives before activation is refused — so a budget
/// cleared by a login that worked is handed a fresh one before it can ever be
/// spent, and the cap never fires (REDIRECT-CAP-REGRESSION).
///
/// The browser used to keep a count of its own, which never reset, so the
/// fourth handover of a long-lived session was refused (WASM-10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RedirectBudget {
    max: u32,
    used: u32,
}

/// What [`RedirectBudget::follow`] answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowRedirect {
    /// Follow this redirection. The value is how many have now been followed
    /// in a row, for the log line the frontend writes.
    Follow(u32),
    /// The budget is spent: report it and end the session instead of
    /// reconnecting again.
    GiveUp,
}

impl RedirectBudget {
    /// Redirections followed in a row by default.
    pub const DEFAULT_MAX: u32 = 3;

    /// A budget of [`RedirectBudget::DEFAULT_MAX`] redirections.
    pub fn new() -> Self {
        RedirectBudget::with_max(RedirectBudget::DEFAULT_MAX)
    }

    /// A budget of `max` redirections; `0` follows none.
    pub fn with_max(max: u32) -> Self {
        RedirectBudget { max, used: 0 }
    }

    /// The cap, for the message a frontend shows when it gives up.
    pub fn max(&self) -> u32 {
        self.max
    }

    /// Redirections followed in a row: the count that
    /// [`RedirectBudget::observe`] clears when a session was genuinely used.
    pub fn used(&self) -> u32 {
        self.used
    }

    /// Spend one redirection. A refused one is not followed, so it does not
    /// count and the state does not move.
    pub fn follow(&mut self) -> FollowRedirect {
        if self.used >= self.max {
            return FollowRedirect::GiveUp;
        }
        self.used += 1;
        FollowRedirect::Follow(self.used)
    }

    /// Note one event a frontend took from [`RdpSession::recv_event`], ahead
    /// of routing it. A run of redirections ends where a session was
    /// genuinely used, so the count starts again at the first event for which
    /// [`RdpEvent::is_session_output`] holds and at nothing else.
    ///
    /// This is the whole reset rule, and there is no other way to clear the
    /// count, so no caller can drift from another over what "in a row"
    /// means (WASM-10).
    pub fn observe(&mut self, event: &RdpEvent) {
        if event.is_session_output() {
            self.used = 0;
        }
    }
}

impl Default for RedirectBudget {
    fn default() -> Self {
        RedirectBudget::new()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::testing::options;

    pub(crate) fn redirect() -> ServerRedirection {
        {
            let mut r = ServerRedirection::default();
            r.username = Some("qM0<=i/r>'&a~BuS".into());
            r.password = Some("p4ss".into());
            r.load_balance_info = Some(b"Cookie: msts=1\r\n".to_vec());
            r.session_id = 7;
            r
        }
    }

    #[test]
    fn follow_applies_the_redirect_credentials_and_routing_token() {
        let options = options();
        let next = options.follow_with(&redirect(), RedirectCredentials::OneTime);
        assert_eq!(next.credentials.domain, "CORP");
        assert_eq!(next.credentials.user, "qM0<=i/r>'&a~BuS");
        assert_eq!(next.credentials.password, "p4ss");
        assert_eq!(
            next.routing_token.as_deref(),
            Some(&b"Cookie: msts=1\r\n"[..])
        );
        assert_eq!(next.redirected_session_id, 7);
        assert_eq!((next.width, next.height), (1280, 800));
        assert_eq!(next.kbd_layout, 0x041d);
        // the original is untouched
        assert_eq!(options.credentials.user, "alice");
        assert_eq!(options.credentials.password, "secret");
        assert!(options.routing_token.is_none());
        assert_eq!(options.redirected_session_id, 0);
    }

    #[test]
    fn follow_uses_the_crate_wide_toggle() {
        let next = options().follow(&redirect());
        let expected = options().follow_with(&redirect(), REDIRECT_CREDENTIALS);
        assert_eq!(next.credentials.user, expected.credentials.user);
        assert_eq!(next.credentials.password, expected.credentials.password);
        assert_eq!(next.routing_token, expected.routing_token);
    }

    #[test]
    fn follow_keeps_the_original_password_and_domain_when_the_redirect_has_none() {
        let r = {
            let mut r = ServerRedirection::default();
            r.username = Some("u".into());
            r
        };
        let next = options().follow_with(&r, RedirectCredentials::OneTime);
        assert_eq!(next.credentials.user, "u");
        assert_eq!(next.credentials.password, "secret");
        assert_eq!(next.credentials.domain, "CORP");
        assert_eq!(next.routing_token, None);
        assert_eq!(next.redirected_session_id, 0);
    }

    #[test]
    fn follow_replaces_the_domain_only_when_given() {
        let r = {
            let mut r = ServerRedirection::default();
            r.domain = Some("OTHER".into());
            r
        };
        let next = options().follow_with(&r, RedirectCredentials::OneTime);
        assert_eq!(next.credentials.domain, "OTHER");
        assert_eq!(next.credentials.user, "alice");
    }

    /// What grd's handover carries for RDSTLS: the GUID, the one-time user
    /// and the Password field's bytes, which `parse` keeps beside its text.
    fn handover() -> ServerRedirection {
        {
            let mut r = redirect();
            r.redirection_guid = Some(b"G\0U\0I\0D\0\0\0".to_vec());
            r.password_blob = Some(b"p\x004\0s\0s\0\0\0".to_vec());
            r
        }
    }

    #[test]
    fn follow_signs_in_with_rdstls_when_the_redirect_has_a_guid_a_user_and_a_password() {
        let options = options();
        assert!(options.rdstls.is_none(), "a first login has none");
        let next = options.follow(&handover());
        let rdstls = next.rdstls.as_ref().expect("RDSTLS credentials");
        assert_eq!(rdstls.guid(), b"G\0U\0I\0D\0\0\0");
        assert_eq!(rdstls.user(), "qM0<=i/r>'&a~BuS");
        assert_eq!(rdstls.password(), b"p\x004\0s\0s\0\0\0");
        // Kept by a clone, as every redirected login's options are.
        assert_eq!(next.clone().rdstls.unwrap().guid(), rdstls.guid());
    }

    #[test]
    fn follow_signs_in_without_rdstls_when_the_redirect_lacks_any_of_the_three() {
        let without = [
            {
                let mut r = handover();
                r.redirection_guid = None;
                r
            },
            {
                let mut r = handover();
                r.username = None;
                r
            },
            {
                let mut r = handover();
                r.password = None;
                r.password_blob = None;
                r
            },
        ];
        for redirect in &without {
            assert!(options().follow(redirect).rdstls.is_none(), "{redirect:?}");
        }
        // A second redirect without them leaves none of the first's.
        let twice = options().follow(&handover()).follow(&without[0]);
        assert!(twice.rdstls.is_none());
    }

    #[test]
    fn without_rdstls_drops_the_credentials_and_nothing_else() {
        let next = options().follow(&handover()).without_rdstls();
        assert!(next.rdstls.is_none());
        assert_eq!(
            next.routing_token.as_deref(),
            Some(&b"Cookie: msts=1\r\n"[..])
        );
        assert_eq!(next.redirected_session_id, 7);
    }

    /// D4 of docs/design/2026-10-21-rejoin-after-a-drop.md: the person's own
    /// options, with the routing token of the session that was lost and
    /// nothing of a redirect's.
    #[test]
    fn rejoin_is_the_persons_login_with_a_routing_token() {
        let mut options = options();
        options.width = 1920;
        options.audio = false;
        let token = b"Cookie: msts=4242\r\n".to_vec();
        let rejoin = options.rejoin(token.clone());
        assert_eq!(rejoin.credentials.user, "alice");
        assert_eq!(rejoin.credentials.password, "secret");
        assert_eq!(rejoin.credentials.domain, "CORP");
        assert_eq!(rejoin.routing_token, Some(token.clone()));
        assert!(rejoin.rdstls.is_none());
        assert_eq!(rejoin.redirected_session_id, 0);
        assert_eq!(rejoin.width, 1920);
        assert!(!rejoin.audio);

        // From options that followed a handover: the one-time credential is
        // spent, and the session id was the redirect's.
        let rejoin = options.follow(&handover()).rejoin(token.clone());
        assert!(rejoin.rdstls.is_none());
        assert_eq!(rejoin.redirected_session_id, 0);
        assert_eq!(rejoin.routing_token, Some(token));
    }

    #[test]
    fn rdstls_credentials_debug_prints_lengths_alone() {
        let next = options().follow(&handover());
        let shown = format!("{:?}", next.rdstls.unwrap());
        assert_eq!(
            shown,
            "RdstlsCredentials { guid: <10 bytes>, user: <16 chars>, password: <10 bytes> }"
        );
    }

    #[test]
    fn follow_with_original_credentials_keeps_the_first_login() {
        let next = options().follow_with(&redirect(), RedirectCredentials::Original);
        assert_eq!(next.credentials.user, "alice");
        assert_eq!(next.credentials.password, "secret");
        assert_eq!(
            next.routing_token.as_deref(),
            Some(&b"Cookie: msts=1\r\n"[..])
        );
        assert_eq!(next.redirected_session_id, 7);
    }
}
