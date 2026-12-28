//! What `connect` logs in with: the numbers the page passed, turned into
//! core's [`LoginOptions`].
//!
//! Pure, so `cargo test` sees the login a page's request becomes. It used to
//! be built inside `connect`, which starts by opening a WebSocket and so
//! runs only in a browser; `options.rs` still reads the JS object, and this
//! is everything after that.

use remo_core::display::dpi::PixelRatio;
use remo_core::{
    ClipboardControls, ClipboardDirection, Clock, Credentials, DisplayScale, License,
    LicenseDevice, LicenseNews, LicenseSink, LoginOptions, Monitor, MonitorLayout, Program,
    RdpError, ServerRedirection, StageSink,
};
use remo_tls::PolicyKind;
use std::cell::RefCell;
use std::rc::Rc;

/// The display scale a page's percent asks for at login, or `None` for an
/// ordinary display.
///
/// The page passes `devicePixelRatio` as a percent: 200 on a Retina screen,
/// 100 or 0 on an ordinary one. Whether that is a scale at all, and which,
/// is core's rule for a display's ratio ([`PixelRatio::desktop_scale`]),
/// rather than a copy of it here: a
/// ratio that rounds to 100% is no scale, so an ordinary display's login
/// block leaves Client Core Data's optional tail off (MS-RDPBCGR 2.2.1.3.2)
/// and is the block it always was. 0 is no ratio, and so no scale either.
#[must_use]
pub fn login_scale(percent: u32) -> Option<DisplayScale> {
    PixelRatio::from_f64(f64::from(percent) / 100.0).and_then(PixelRatio::desktop_scale)
}

/// The line the console names the clipboard's setting with at connect, or
/// `None` for a session that does not share the clipboard: core's
/// [`ClipboardDirection::connect_line`], which the live checks' connect
/// line is too (docs/design/2026-09-28-clipboard.md, "Logging").
#[must_use]
pub fn clipboard_line(options: &LoginOptions) -> Option<String> {
    let direction = options.clipboard?;
    Some(direction.connect_line(options.clipboard_controls))
}

/// One monitor of `connect`'s `monitors`, in the page's numbers: a place and
/// a size on the remote desktop in device pixels, relative to the primary's
/// corner, and the display's pixel ratio as a percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorRequest {
    /// x of the top-left corner; negative left of the primary.
    pub left: i32,
    /// y of the top-left corner; negative above the primary.
    pub top: i32,
    /// Width in device pixels.
    pub width: u32,
    /// Height in device pixels.
    pub height: u32,
    /// Whether this is the primary monitor, which sits at (0, 0).
    pub primary: bool,
    /// The pixel ratio as a percent, 0 or 100 for an ordinary display; see
    /// [`login_scale`].
    pub scale: u32,
}

impl MonitorRequest {
    pub(crate) fn monitor(&self) -> Monitor {
        Monitor {
            left: self.left,
            top: self.top,
            width: self.width,
            height: self.height,
            primary: self.primary,
            scale: login_scale(self.scale),
        }
    }
}

/// What [`session::run`](crate::session::run) is given: the options the
/// first login runs with, and the monitors every resize's are matched to.
/// It also keeps the scale the session's desktop was last asked for, which
/// the scale of a one-desktop resize is worked out from
/// ([`resize_scale`](SessionLogin::resize_scale)).
///
/// One value rather than two arguments, so that `connect` and the tests of
/// the session loop take both from the same
/// [`LoginRequest::session_login`]. Passed separately, the layout was
/// `connect`'s to hand over, and `connect` runs only in a browser: it could
/// drop the layout and no test would see it.
///
/// Made two ways and no other, which is why the fields are not public: a
/// page's request through [`LoginRequest::session_login`], layout and all,
/// which is how `connect` makes every login, and options that came from no
/// request through [`SessionLogin::without_layout`], which only the session
/// loop's tests (`tests/session_loop.rs`) need and which is public for them
/// alone. A request's options are not handed out
/// on their own (`LoginRequest::login_options` is the crate's), because
/// they cannot say what the page asked for: they carry a layout of two
/// monitors or more, and one monitor goes out as Client Core Data alone and
/// leaves `monitors` empty, so `without_layout` could not tell that request
/// from none and would drop it.
pub struct SessionLogin {
    /// The options the first login runs with; each redirected login runs
    /// with `LoginOptions::follow` of the one before, which keeps the
    /// layout, and [`relayout`](SessionLogin::relayout) changes the layout
    /// they ask for, [`resize`](SessionLogin::resize) the one desktop.
    pub(crate) options: LoginOptions,
    /// The monitors the page asked for, as core's, one monitor included,
    /// which the server's are matched to on every resize
    /// ([`resize_parts`](crate::events::resize_parts)); `None` when it asked
    /// for none. The layout at connect, then each layout
    /// [`relayout`](SessionLogin::relayout) took, and for one monitor each
    /// desktop size [`resize`](SessionLogin::resize) took: a session that
    /// asked for one desktop never has one.
    pub(crate) requested: Option<Vec<Monitor>>,
    /// The scale the session's desktop was last asked for, which a resize's
    /// scale is worked out from ([`resize_scale`](Self::resize_scale)): each
    /// login's own, `options.scale`, and then each scale a one-desktop
    /// request core sent asked for ([`resize_sent`](Self::resize_sent)).
    /// `None` for none, which an ordinary display's login asks for.
    scale_asked: Option<DisplayScale>,
    /// The licences issued since the options were last changed at a redirect
    /// ([`set_license_sink`](Self::set_license_sink)).
    issued: Rc<RefCell<Vec<License>>>,
}

impl SessionLogin {
    /// The options the first login runs with.
    #[must_use]
    pub fn options(&self) -> &LoginOptions {
        &self.options
    }

    /// Where every login of this session reports its stages, a redirected
    /// login's included, since [`follow`](Self::follow) keeps it
    /// (docs/design/2026-10-30-connect-progress.md).
    pub fn set_stage_sink(&mut self, sink: StageSink) {
        self.options.stage_sink = Some(sink);
    }

    /// Where every login, a redirected one's included, reports what it hears
    /// of the network ([`LoginOptions::network_sink`]).
    pub fn set_network_sink(&mut self, sink: remo_core::NetworkSink) {
        self.options.network_sink = Some(sink);
    }

    /// Where every login, a redirected one's included, says what it hears of
    /// a licence ([`LoginOptions::license_sink`]). A licence issued is also
    /// kept here for the logins after it, a farm's broker redirecting to a
    /// server that asks for the same one, which a client holding it MUST be
    /// given back (MS-RDPELE 3.3.5.1).
    pub fn set_license_sink(&mut self, sink: LicenseSink) {
        let issued = self.issued.clone();
        self.options.license_sink = Some(Rc::new(move |news| {
            if let LicenseNews::Issued(license) = &news {
                issued.borrow_mut().push(license.clone());
            }
            sink(news);
        }));
    }

    /// Lend every login of this session `clock`, the host's, when it shares
    /// the clipboard: the clipboard's request timeout, copy intent and echo
    /// window read it (`LoginOptions::clock`), and core adds no clock of its
    /// own for a session given none, so without it no request would expire
    /// and every key since grd's answer would count as a copy
    /// (docs/design/2026-09-28-clipboard.md, "Public API"). Or when it opens
    /// one program: how long the server may take to say whose a window is
    /// (docs/design/2026-12-28-one-program-in-the-tab.md). Nothing else
    /// reads it, so a session with neither is lent none. Each redirected
    /// login keeps it, since [`follow`](Self::follow) does.
    pub fn lend_clock(&mut self, clock: Clock) {
        if self.options.clipboard.is_some() || self.options.program.is_some() {
            self.options.clock = Some(clock);
        }
    }

    /// Have every login of this session send the clipboard's large
    /// messages a slice at a time, when it shares the clipboard
    /// (`LoginOptions::clipboard_in_slices`,
    /// docs/design/2026-11-23-a-paste-in-slices.md, 6). The session loop
    /// asks for it, since the loop is what then owes core the slices. Each
    /// redirected login keeps it, since [`follow`](Self::follow) does.
    ///
    /// With them goes the last chunk of a text's answer held back
    /// (`LoginOptions::clipboard_end_held`), which the same loop lets go:
    /// the workaround for gnome-remote-desktop's four seconds
    /// (docs/design/2026-11-24-a-text-that-arrives-late.md, `late.rs`).
    pub fn send_clipboard_in_slices(&mut self) {
        if self.options.clipboard.is_some() {
            self.options.clipboard_in_slices = true;
            self.options.clipboard_end_held = true;
        }
    }

    /// Make `direction`, which the page chose mid-session, the one every
    /// redirected login asks for, but only in a session that asked for the
    /// clipboard at connect: one that started without the channel does not
    /// name it at its next login, whatever the page set, since turning the
    /// clipboard on is a reconnect, as audio is
    /// (docs/design/2026-09-28-clipboard.md, "wasm").
    pub fn set_clipboard_direction(&mut self, direction: ClipboardDirection) {
        if self.options.clipboard.is_some() {
            self.options.clipboard = Some(direction);
        }
    }

    /// Make `controls`, which the page chose mid-session, the mode every
    /// redirected login cleans remote text under, by the direction's rule:
    /// only in a session that asked for the clipboard at connect, since in
    /// any other nothing reads it.
    pub fn set_clipboard_controls(&mut self, controls: ClipboardControls) {
        if self.options.clipboard.is_some() {
            self.options.clipboard_controls = controls;
        }
    }

    /// Make `bytes`, which the page chose mid-session, the largest text
    /// every redirected login lets cross, by the direction's rule: only in
    /// a session that asked for the clipboard at connect.
    pub fn set_clipboard_text_limit(&mut self, bytes: usize) {
        if self.options.clipboard.is_some() {
            self.options.clipboard_text_limit = bytes;
        }
    }

    /// Make the options the next login runs with those that follow
    /// `redirect` (MS-RDPBCGR 2.2.13.1): [`LoginOptions::follow`] of these,
    /// which keeps the layout or desktop, the clipboard's settings and the
    /// clock, so the redirected login asks for what the session last asked
    /// for ([`relayout`](Self::relayout), [`resize`](Self::resize)). The one
    /// place the session task changes its options at a redirect, so a test
    /// sees the options that login runs with.
    ///
    /// The desktop that login reaches was asked for its options' scale
    /// (Client Core Data, MS-RDPBCGR 2.2.1.3.2), whatever a resize of the
    /// session before it sent, so that is the scale a resize after it
    /// starts from.
    pub fn follow(&mut self, redirect: &ServerRedirection) {
        for license in self.issued.take() {
            let held = std::mem::take(&mut self.options.licenses);
            self.options.licenses = license.kept_with(held);
        }
        self.options = self.options.follow(redirect);
        self.scale_asked = self.options.scale;
    }

    /// Take RDSTLS away from the next login (`LoginOptions::without_rdstls`),
    /// answering whether it had it to lose.
    pub fn without_rdstls(&mut self) -> bool {
        let had = self.options.rdstls.is_some();
        self.options = self.options.clone().without_rdstls();
        had
    }

    /// The scale a one-desktop resize asks for (MS-RDPEDISP 2.2.2.2.1) on a
    /// display whose pixel ratio is `percent`, as the page passes it: 200
    /// on a Retina display, 100 on an ordinary one, and 0 to say nothing.
    ///
    /// Core's rule for a running session's desktop,
    /// [`PixelRatio::scale_to_ask`], of the scale the desktop was last asked for (D3 of
    /// docs/design/2026-10-02-page-geometry-onto-core.md). A percent past
    /// 100 asks for its own scale, as at login ([`login_scale`]). One from 1
    /// to 100 asks for none, a zero pair that the server MUST ignore, unless
    /// the desktop was last asked for a scale over 100%, which it asks back
    /// to 100% outright, since a pair the server ignores need not undo it.
    /// 0 is no ratio, so it asks for none whatever the desktop has.
    ///
    /// Asking records nothing: a request core then refuses before sending
    /// asked the server for nothing, so its retry asks for the same.
    #[must_use]
    pub fn resize_scale(&self, percent: u32) -> Option<DisplayScale> {
        PixelRatio::from_f64(f64::from(percent) / 100.0)?.scale_to_ask(self.scale_asked)
    }

    /// Note that core sent a one-desktop request for `scale`, which the
    /// desktop has from then on as far as anything here can tell: MS-RDPEDISP
    /// has no acknowledgement, so a request sent and ignored counts as
    /// asked. A request for no scale leaves the scale before it, since its
    /// zero pair asks the server to change nothing (2.2.2.2.1).
    ///
    /// Called only once core has sent the request, not when the page queues
    /// it or the session task holds it for display control: a first ask for
    /// 100% made while display control's caps are pending would then count,
    /// and the request sent once they come would not ask again (R13).
    pub fn resize_sent(&mut self, scale: Option<DisplayScale>) {
        self.scale_asked = scale.or(self.scale_asked);
    }

    /// Make a `width` x `height` desktop at `percent`, a one-desktop size
    /// the page asked for mid-session (`InputEvent::DesktopSize`), the one
    /// every redirected login asks for, whether or not it is ever sent or
    /// answered, as [`relayout`](Self::relayout) does for a layout. grd's
    /// system connection never opens display control, so a resize at its
    /// greeter is held and never sent, and the redirect into the account's
    /// session is what carries it. `percent` becomes Client Core
    /// Data's scale (MS-RDPBCGR 2.2.1.3.2) as `connect()`'s does,
    /// [`login_scale`]: none for 0 or 100.
    ///
    /// The scale a resize works from ([`resize_scale`](Self::resize_scale))
    /// is not touched: it is what the server was last sent, and taking a
    /// desktop for the next login sends nothing. [`follow`](Self::follow)
    /// starts it from this login's scale.
    ///
    /// A session that asked for one monitor is one desktop, as `connect()`
    /// sends it and as the page's `sizeLocked` has it, so its desktop size is
    /// kept too, and the monitor its resizes are matched to becomes that
    /// desktop, the one `connect()` would have been given for it.
    ///
    /// # Errors
    ///
    /// The warning the session task logs, and nothing changes, for a session
    /// that asked for two monitors or more: `desktop size request for WxH not
    /// kept for a redirected login: this session has N monitors`. Its
    /// resizes are matched to that layout, and one desktop asked for at the
    /// next login would fold it into one; the page asks such a session for
    /// no desktop size (`sizeLocked`).
    pub fn resize(&mut self, width: u16, height: u16, percent: u32) -> Result<(), String> {
        if let Some(requested) = &mut self.requested {
            if requested.len() > 1 {
                return Err(format!(
                    "desktop size request for {width}x{height} not kept for a redirected login: \
                     this session has {} monitors",
                    requested.len()
                ));
            }
            // MonitorLayout::new took the lone monitor only as the primary
            // at the origin (MS-RDPBCGR 2.2.1.3.6), so that is where it is.
            *requested = vec![MonitorRequest {
                left: 0,
                top: 0,
                width: u32::from(width),
                height: u32::from(height),
                primary: true,
                scale: percent,
            }
            .monitor()];
        }
        self.options.width = width;
        self.options.height = height;
        self.options.scale = login_scale(percent);
        Ok(())
    }

    /// A login that asked for no layout, whose resizes' parts are the
    /// server's own monitors; `None` for options that carry one.
    ///
    /// Refused rather than taken, because a login made here would send the
    /// layout and then match the server's answer to no layout: the page
    /// would get the parts in the server's order, and no `null` for a
    /// monitor it asked for and was not served. Options with a layout come
    /// from a [`LoginRequest`], whose
    /// [`session_login`](LoginRequest::session_login) keeps both. It cannot
    /// see a one-monitor request in its options, which is why a request's
    /// options are not public on their own.
    #[must_use]
    pub fn without_layout(options: LoginOptions) -> Option<Self> {
        if options.monitors.is_some() {
            return None;
        }
        Some(Self {
            scale_asked: options.scale,
            options,
            requested: None,
            issued: Rc::default(),
        })
    }

    /// Item 7: make `monitors`, a layout the page asked for mid-session,
    /// this session's layout from now on, whether or not it is ever sent
    /// or answered (`docs/design/2026-09-29-use-all-screens-follow.md`,
    /// "Redirects"). It replaces both the monitors every resize is matched
    /// to and what every redirected login asks for, which `LoginOptions::follow`
    /// then carries into each, made by the same code as the layout at
    /// connect: the union as the desktop, the primary's scale, and Client
    /// Monitor Data for two monitors or more. A pending layout wins: a login
    /// that asked for the old layout after the user had changed it would
    /// snap the desktop back.
    ///
    /// # Errors
    ///
    /// The warning the session task logs, naming the request, and nothing
    /// changes: for a layout [`MonitorLayout::new`] refuses (MS-RDPBCGR
    /// 2.2.1.3.6), `monitor layout request not sent: ` and its reason; and
    /// for a session that asked for one desktop, which has no layout to
    /// replace, `monitor layout request for WxH not sent: this session has
    /// one desktop`, W x H the layout's union.
    pub fn relayout(&mut self, monitors: &[MonitorRequest]) -> Result<(), String> {
        let requested: Vec<Monitor> = monitors.iter().map(MonitorRequest::monitor).collect();
        let layout = MonitorLayout::new(&requested).map_err(|e| {
            let why = match e {
                RdpError::Protocol(why) => why,
                other => other.to_string(),
            };
            format!("monitor layout request not sent: {why}")
        })?;
        if self.requested.is_none() {
            let (width, height) = layout.size();
            return Err(format!(
                "monitor layout request for {width}x{height} not sent: this session has one \
                 desktop"
            ));
        }
        ask_for(&mut self.options, layout);
        self.requested = Some(requested);
        Ok(())
    }
}

/// Make `options` ask for `layout`, at connect and at every
/// [`SessionLogin::relayout`]: the desktop its union, which is the session's
/// desktop on a server that takes the layout (core's login puts it in Client
/// Core Data only while it fits within 8192 each way, the primary's size
/// otherwise), and Client Core Data's
/// scale (MS-RDPBCGR 2.2.1.3.2) the primary's, `MonitorLayout::primary_scale`,
/// so that a server that takes no monitor data is asked for exactly the
/// primary. Several monitors go out as Client Monitor Data, and as Client
/// Monitor Extended Data when one has a scale (2.2.1.3.6, 2.2.1.3.10). One
/// monitor does not: it is the desktop a single display always asked for,
/// and sent as Client Core Data alone it is the login block that display
/// always sent, byte for byte.
fn ask_for(options: &mut LoginOptions, layout: MonitorLayout) {
    (options.width, options.height) = layout.size();
    options.scale = layout.primary_scale();
    options.monitors = Some(layout).filter(|l| l.monitors().len() > 1);
}

/// Everything `connect({...})` is given that the login uses: the whole
/// options object but the proxy URL and the callbacks.
///
/// Whether a redirected login may sign in over RDSTLS after a connection
/// whose TLS ran under `policy`: only when the server's certificate was
/// checked, by the frame's trust anchors or its pins (D3 of
/// docs/design/2026-10-21-rejoin-after-a-drop.md). RDSTLS hands the
/// redirect's one-time password over in the clear inside TLS, where CredSSP
/// gives a terminating man in the middle only an NTLMv2 response, so the
/// insecure policy, and a connection whose policy is not known, sign in
/// over CredSSP instead.
#[must_use]
pub fn rdstls_allowed(policy: Option<PolicyKind>) -> bool {
    matches!(policy, Some(PolicyKind::Roots | PolicyKind::Pins))
}

/// Holds the password, so it has no `Debug`; [`session_login`] moves it into
/// core's [`Credentials`], which wipes it when the session is done with it,
/// and a request dropped before that, a refused layout's, wipes it too (audit
/// 2026-10-22: it was freed unwiped, in a wasm memory that never shrinks).
///
/// [`session_login`]: LoginRequest::session_login
pub struct LoginRequest {
    /// Logon domain, which is ordinarily empty.
    pub domain: String,
    /// Logon user.
    pub user: String,
    /// Logon password.
    pub password: String,
    /// Desktop width to ask for, in the display's own pixels.
    pub width: u16,
    /// Desktop height to ask for, in the display's own pixels.
    pub height: u16,
    /// Whether to name the `rdpsnd` channel at all.
    pub audio: bool,
    /// Whether to offer Opus back when the server offers it, from the page's
    /// `AudioDecoder` capability probe (`connect()`'s `audioOpus`). Needs
    /// `audio` to mean anything; `LoginOptions::audio_opus`.
    pub audio_opus: bool,
    /// The display's pixel ratio as a percent, 0 or 100 for an ordinary
    /// display; see [`login_scale`].
    pub scale: u32,
    /// The monitors to ask for, or `None` for the one desktop `width`,
    /// `height` and `scale` describe. When given, it replaces those three:
    /// see [`session_login`](Self::session_login).
    pub monitors: Option<Vec<MonitorRequest>>,
    /// Which way clipboard text may cross, or `None` not to name the
    /// `cliprdr` channel at all (`connect()`'s `clipboard: 'off'`); see
    /// `LoginOptions::clipboard`.
    pub clipboard: Option<ClipboardDirection>,
    /// Which control characters a remote text loses before the page sees
    /// it; read only when `clipboard` is `Some`. See
    /// `LoginOptions::clipboard_controls`.
    pub clipboard_controls: ClipboardControls,
    /// The largest text that crosses either way, in bytes on the wire
    /// (`connect()`'s `clipboardTextLimit`, core's default when the page
    /// names none); read only when `clipboard` is `Some`. See
    /// `LoginOptions::clipboard_text_limit`.
    pub clipboard_text_limit: usize,
    /// The routing token of a lost session to rejoin, or `None` for a fresh
    /// connect: the first login is then `LoginOptions::rejoin` of the rest
    /// (docs/design/2026-10-21-rejoin-after-a-drop.md, D4).
    pub rejoin: Option<Vec<u8>>,
    /// Whether the login takes cameras (`connect()`'s `camera`; see
    /// `LoginOptions::camera`).
    pub camera: bool,
    /// Whether the login takes a microphone (`connect()`'s `microphone`; see
    /// `LoginOptions::microphone`).
    pub microphone: bool,
    /// Whether the login takes USB devices (`connect()`'s `usb`; see
    /// `LoginOptions::usb`).
    pub usb: bool,
    /// Whether the session may have a printer (`connect()`'s `printer`; see
    /// `LoginOptions::printer`).
    pub printer: bool,
    /// Whether the session may have a folder of this computer's
    /// (`connect()`'s `drive`; see `LoginOptions::drive`).
    pub drive: bool,
    /// The one program to open in place of a desktop (`connect()`'s
    /// `program`; see `LoginOptions::program`).
    pub program: Option<Program>,
    /// What this browser is to a licence server (`connect()`'s `license`;
    /// see `LoginOptions::license_device`), or `None` to refuse a server
    /// that asks for a licence.
    pub license_device: Option<LicenseDevice>,
    /// The licences this browser keeps (see `LoginOptions::licenses`).
    pub licenses: Vec<License>,
}

impl LoginRequest {
    /// The monitors `monitors` asks for, as core's, unchecked; `None` when
    /// the page gave none. A single one is here too, though it is not sent
    /// as a layout: it is still what the server's monitors are matched to.
    #[must_use]
    pub fn requested_monitors(&self) -> Option<Vec<Monitor>> {
        self.monitors
            .as_ref()
            .map(|ms| ms.iter().map(MonitorRequest::monitor).collect())
    }

    /// The layout `monitors` asks for, held to MS-RDPBCGR 2.2.1.3.6 by
    /// [`MonitorLayout::new`], or `None` when the page gave none.
    ///
    /// # Errors
    ///
    /// A message for the page, naming `monitors` and the rule the layout
    /// breaks: none or more than 16 monitors, not exactly one primary, the
    /// primary away from (0, 0), an empty monitor, or a union outside
    /// 200..=32,766 either way.
    pub(crate) fn layout(&self) -> Result<Option<MonitorLayout>, String> {
        let Some(monitors) = self.requested_monitors() else {
            return Ok(None);
        };
        MonitorLayout::new(&monitors)
            .map(Some)
            .map_err(|e| match e {
                RdpError::Protocol(why) => format!("connect: `monitors`: {why}"),
                other => format!("connect: `monitors`: {other}"),
            })
    }

    /// What `connect` runs its session with: the options the first login
    /// runs with, and the monitors every resize's are matched to,
    /// [`requested_monitors`].
    ///
    /// With `monitors`, the layout is the whole of what is asked for, and
    /// `width`, `height` and `scale` are not used: the desktop is the
    /// monitors' union on a server that takes the layout (core's login puts
    /// it in Client Core Data only while it fits within 8192 each way, the
    /// primary's size otherwise), and Client Core Data's scale (MS-RDPBCGR
    /// 2.2.1.3.2) is
    /// the primary's. A server that takes no
    /// monitor data is asked for the primary alone, and then that is exactly
    /// the primary's size at the primary's scale. Several monitors go out as
    /// Client Monitor Data, and as Client Monitor Extended Data when one has a
    /// scale (2.2.1.3.6, 2.2.1.3.10). One monitor does not: it is the desktop
    /// a single display always asked for, and sent as Client Core Data alone
    /// it is the login block that display always sent, byte for byte.
    ///
    /// [`requested_monitors`]: Self::requested_monitors
    ///
    /// # Errors
    ///
    /// A layout `layout` refuses.
    pub fn session_login(self) -> Result<SessionLogin, String> {
        let requested = self.requested_monitors();
        let options = self.login_options()?;
        Ok(SessionLogin {
            scale_asked: options.scale,
            options,
            requested,
            issued: Rc::default(),
        })
    }

    /// The options the first login runs with, and every redirected one after
    /// it through `LoginOptions::follow`, which keeps the layout; what they
    /// hold is [`session_login`](Self::session_login)'s to say.
    ///
    /// The crate's, not public: outside it these options would travel
    /// without the request's monitors, and a one-monitor request would reach
    /// [`SessionLogin::without_layout`] looking like none.
    ///
    /// # Errors
    ///
    /// A layout `layout` refuses.
    pub(crate) fn login_options(mut self) -> Result<LoginOptions, String> {
        let layout = self.layout()?;
        let mut options = LoginOptions::new(
            Credentials {
                domain: std::mem::take(&mut self.domain),
                user: std::mem::take(&mut self.user),
                password: std::mem::take(&mut self.password),
            },
            self.width,
            self.height,
        );
        options.audio = self.audio;
        options.audio_opus = self.audio_opus;
        options.clipboard = self.clipboard;
        options.clipboard_controls = self.clipboard_controls;
        options.clipboard_text_limit = self.clipboard_text_limit;
        // The devices the page can serve in this browser
        // (docs/design/2026-12-03-camera-microphone-and-usb.md, 2): accepting
        // their channels shares nothing until the person shares a device.
        options.camera = self.camera;
        options.microphone = self.microphone;
        options.usb = self.usb;
        // Naming the channel shares nothing either: the printer comes with
        // the person's switch (docs/design/2026-12-27-printing-to-this-computer.md)
        // and the folder once they pick one
        // (docs/design/2026-12-28-a-folder-of-this-computers.md).
        options.printer = self.printer;
        options.drive = self.drive;
        options.program = self.program.take();
        // Told to a server only once it asks for a licence
        // (docs/design/2026-12-28-remote-desktop-licensing.md).
        options.license_device = self.license_device.take();
        options.licenses = std::mem::take(&mut self.licenses);
        // The page reads and writes `image/png` (the Clipboard API's
        // mandatory type), so images follow the clipboard switch and no
        // control of their own (D1 of docs/design/2026-10-17-clipboard-images.md).
        options.clipboard_images = self.clipboard.is_some();
        // Files too, under the same switch and direction
        // (docs/design/2026-10-22-files-through-the-clipboard.md, 1).
        options.clipboard_files = self.clipboard.is_some();
        // The page decodes H.264 itself, asynchronously, so a frame is
        // acknowledged when its VideoDecoder has output it, not on arrival:
        // that is what paces the server to the page
        // (docs/design/2026-09-23-frame-acks.md).
        options.ack_frames_when_decoded = true;
        options.scale = login_scale(self.scale);
        if let Some(layout) = layout {
            ask_for(&mut options, layout);
        }
        Ok(match self.rejoin.take() {
            Some(token) => options.rejoin(token),
            None => options,
        })
    }
}

impl Drop for LoginRequest {
    /// Whatever credential is still here goes through core's
    /// [`Credentials`], whose own `Drop` wipes it.
    fn drop(&mut self) {
        drop(Credentials {
            domain: std::mem::take(&mut self.domain),
            user: std::mem::take(&mut self.user),
            password: std::mem::take(&mut self.password),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{clipboard_line, login_scale, LoginRequest, MonitorRequest, SessionLogin};
    use remo_core::{
        ClipboardControls, ClipboardDirection, Clock, DisplayScale, Monitor, Program,
        ServerRedirection,
    };
    use std::rc::Rc;
    use std::time::Duration;

    fn request(scale: u32) -> LoginRequest {
        LoginRequest {
            camera: false,
            microphone: false,
            usb: false,
            printer: false,
            drive: false,
            program: None,
            license_device: None,
            licenses: Vec::new(),
            domain: "CORP".into(),
            user: "alice".into(),
            password: "hunter2".into(),
            width: 2560,
            height: 1600,
            audio: false,
            audio_opus: false,
            scale,
            monitors: None,
            clipboard: None,
            clipboard_controls: ClipboardControls::Strip,
            clipboard_text_limit: remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES,
            rejoin: None,
        }
    }

    /// MS-RDPELE 3.3.5.1: a server a redirect leads to is given back the
    /// licence the server before it issued, in the place of the one held for
    /// the same product. Native alone, as core's `testing` is.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_redirected_login_holds_the_licence_the_one_before_was_issued() {
        use remo_core::testing::license_information;
        use remo_core::{License, LicenseDevice, LicenseNews};
        let license = |version, bytes: &[u8]| {
            License::from_bytes(license_information(version, b"example.net\0", bytes))
                .expect("a licence")
        };
        let (old, other, new) = (license(1, b"old"), license(2, b"other"), license(1, b"new"));
        let device = LicenseDevice {
            hardware: [7; 16],
            name: "remo-070707".into(),
        };
        let mut asked = request(100);
        asked.license_device = Some(device.clone());
        asked.licenses = vec![old, other.clone()];
        let mut login = asked.session_login().expect("one desktop");
        let heard = Rc::new(std::cell::RefCell::new(Vec::new()));
        login.set_license_sink(Rc::new({
            let heard = heard.clone();
            move |news| heard.borrow_mut().push(news)
        }));
        let sink = login.options().license_sink.clone().expect("a sink");
        sink(LicenseNews::Asked);
        sink(LicenseNews::Issued(new.clone()));
        assert_eq!(
            *heard.borrow(),
            [LicenseNews::Asked, LicenseNews::Issued(new.clone())]
        );
        for _ in 0..2 {
            login.follow(&ServerRedirection::default());
            assert_eq!(login.options().licenses, [other.clone(), new.clone()]);
            assert_eq!(login.options().license_device, Some(device.clone()));
            assert!(login.options().license_sink.is_some());
        }
    }

    /// D4 of docs/design/2026-10-21-rejoin-after-a-drop.md: a rejoin's first
    /// login is the page's request with the lost session's routing token,
    /// the person's credential and nothing of a redirect's.
    #[test]
    fn rdstls_only_after_a_connection_whose_certificate_was_checked() {
        use super::rdstls_allowed;
        use remo_tls::PolicyKind;
        assert!(rdstls_allowed(Some(PolicyKind::Roots)));
        assert!(rdstls_allowed(Some(PolicyKind::Pins)));
        assert!(!rdstls_allowed(Some(PolicyKind::Insecure)));
        assert!(!rdstls_allowed(None));
    }

    #[test]
    fn without_rdstls_takes_it_from_the_next_login_and_says_whether_it_had_it() {
        let mut session = request(100).session_login().expect("no layout");
        let handover = {
            let mut r = handover();
            r.redirection_guid = Some(b"g".to_vec());
            r.username = Some("otu".into());
            r.password = Some("p".into());
            r.password_blob = Some(b"p\0\0\0".to_vec());
            r
        };
        session.follow(&handover);
        assert!(session.options().rdstls.is_some());
        assert!(session.without_rdstls());
        assert!(session.options().rdstls.is_none());
        assert!(!session.without_rdstls());
        assert_eq!(session.options().redirected_session_id, 7);
    }

    #[test]
    fn a_rejoin_logs_in_with_the_token_and_the_persons_credential() {
        let token = b"Cookie: msts=4242\r\n".to_vec();
        let mut rejoin = request(200);
        rejoin.rejoin = Some(token.clone());
        let session = rejoin.session_login().expect("no layout");
        let options = session.options();
        assert_eq!(options.routing_token, Some(token));
        assert!(options.rdstls.is_none());
        assert_eq!(options.redirected_session_id, 0);
        assert_eq!(options.credentials.user, "alice");
        assert_eq!(options.credentials.password, "hunter2");
        let fresh = request(200).login_options().expect("no layout");
        assert_eq!(fresh.routing_token, None);
        assert_eq!(options.scale, fresh.scale, "nothing else changes");
        assert!(options.ack_frames_when_decoded);
    }

    fn monitor(left: i32, top: i32, width: u32, height: u32, scale: u32) -> MonitorRequest {
        MonitorRequest {
            left,
            top,
            width,
            height,
            primary: (left, top) == (0, 0),
            scale,
        }
    }

    /// A Mac laptop's 1600x1000 points at 200% beside a 1280x720 display, as
    /// device pixels: the primary left, the other to its right.
    fn two_monitors() -> Vec<MonitorRequest> {
        vec![
            monitor(0, 0, 3200, 2000, 200),
            monitor(3200, 0, 1280, 720, 0),
        ]
    }

    /// A login made from options is one without a layout, so options that
    /// carry one are refused rather than turned into a session that sends
    /// the layout and matches the server's answer to none. Until this
    /// refusal, `From<LoginOptions>` took them and `onResize`'s parts came
    /// out in the server's order.
    #[test]
    fn options_that_carry_a_layout_are_not_a_login_without_one() {
        let mut r = request(0);
        r.monitors = Some(two_monitors());
        let options = r.login_options().expect("a layout the spec allows");
        assert!(options.monitors.is_some(), "the options carry the layout");
        assert!(SessionLogin::without_layout(options).is_none());

        let plain = request(200).login_options().expect("no layout");
        let login = SessionLogin::without_layout(plain).expect("no layout to lose");
        assert!(login.requested.is_none());
    }

    #[test]
    fn two_monitors_go_out_as_a_layout_whose_union_is_the_desktop() {
        let mut r = request(0);
        r.monitors = Some(two_monitors());
        let options = r.login_options().expect("a layout the spec allows");
        let layout = options.monitors.expect("sent as Client Monitor Data");
        assert_eq!(
            layout.monitors(),
            [
                Monitor {
                    left: 0,
                    top: 0,
                    width: 3200,
                    height: 2000,
                    primary: true,
                    scale: DisplayScale::new(200, 100),
                },
                Monitor {
                    left: 3200,
                    top: 0,
                    width: 1280,
                    height: 720,
                    primary: false,
                    scale: None,
                },
            ]
        );
        // The layout replaces `width`, `height` and `scale`: the desktop is
        // the union, and Client Core Data's scale is the primary's, which is
        // also what a server that takes no monitor data is then asked for.
        assert_eq!((options.width, options.height), (4480, 2000));
        assert_eq!(options.scale, DisplayScale::new(200, 100));
    }

    /// One monitor is sent the way a single display always was, as Client
    /// Core Data alone: nothing in Client Monitor Data would be news to the
    /// server, and leaving it off keeps the login block byte for byte.
    #[test]
    fn one_monitor_asks_for_what_its_size_and_scale_always_did() {
        let mut r = request(0);
        (r.width, r.height) = (640, 480);
        r.monitors = Some(vec![monitor(0, 0, 2560, 1600, 200)]);
        let one = r.login_options().expect("one monitor at the origin");
        assert!(one.monitors.is_none());
        assert_eq!((one.width, one.height), (2560, 1600));
        assert_eq!(one.scale, DisplayScale::new(200, 100));

        let plain = request(200).login_options().expect("no layout");
        assert_eq!((plain.width, plain.height), (one.width, one.height));
        assert_eq!(plain.scale, one.scale);
    }

    /// `MonitorLayout::new` holds a layout to MS-RDPBCGR 2.2.1.3.6, and what
    /// it refuses is the page's mistake, reported before any connection
    /// opens and naming the key.
    #[test]
    fn a_layout_the_spec_forbids_is_refused_naming_monitors() {
        let cases = [
            vec![],
            // Two primaries.
            vec![
                monitor(0, 0, 1280, 800, 0),
                MonitorRequest {
                    primary: true,
                    ..monitor(1280, 0, 1280, 800, 0)
                },
            ],
            // No primary.
            vec![MonitorRequest {
                primary: false,
                ..monitor(0, 0, 1280, 800, 0)
            }],
            // The primary away from the origin.
            vec![MonitorRequest {
                primary: true,
                ..monitor(10, 0, 1280, 800, 0)
            }],
            vec![monitor(0, 0, 0, 800, 0)],
            vec![
                monitor(0, 0, 1280, 800, 0),
                monitor(1280, 0, 32_000, 800, 0),
            ],
        ];
        for monitors in cases {
            let described = format!("{monitors:?}");
            let mut r = request(0);
            r.monitors = Some(monitors);
            let err = r.login_options().err().expect(&described);
            assert!(
                err.starts_with("connect: `monitors`"),
                "{described}: {err:?}"
            );
        }
    }

    /// The scale used to be worked out in `connect` with a 100% filter of
    /// its own. It now comes from core's, and for every percent up to 1000,
    /// and samples past it to the most a `u32` holds, it is that rule's
    /// scale: `DisplayScale::from_ratio` clamped into MS-RDPBCGR 2.2.1.3.2's
    /// 100..=500, less a 100% that is no scale at all. A mid-session resize
    /// past 100% asks for the same (`SessionLogin::resize_scale`), so login
    /// and a resize agree on a percent past 1000 as well.
    #[test]
    fn every_percent_the_page_can_pass_asks_for_the_scale_it_always_did() {
        let past_1000 = [1001, 1500, 10_000, 1_000_000, u32::MAX - 1, u32::MAX];
        for percent in (0..=1000).chain(past_1000) {
            let before =
                DisplayScale::from_ratio(f64::from(percent) / 100.0).filter(|s| s.desktop() != 100);
            assert_eq!(login_scale(percent), before, "{percent}%");
        }
        // A devicePixelRatio of 15, Windows at 300% zoomed to 500%.
        assert_eq!(login_scale(1500), DisplayScale::new(500, 100));
        assert_eq!(login_scale(u32::MAX), DisplayScale::new(500, 100));
    }

    /// A monitor's scale is the same percent and goes through the same
    /// clamp, however large.
    #[test]
    fn a_monitor_scale_past_500_asks_for_500() {
        let mut r = request(0);
        r.monitors = Some(vec![
            monitor(0, 0, 3200, 2000, u32::MAX),
            monitor(3200, 0, 1280, 720, 1500),
        ]);
        let options = r.login_options().expect("a layout the spec allows");
        let layout = options.monitors.expect("sent as Client Monitor Data");
        let scales: Vec<_> = layout.monitors().iter().map(|m| m.scale).collect();
        assert_eq!(scales, [DisplayScale::new(500, 100); 2]);
        assert_eq!(options.scale, DisplayScale::new(500, 100));
    }

    /// No scale, not a 100% one, so an ordinary display's login block leaves
    /// Client Core Data's optional tail off (MS-RDPBCGR 2.2.1.3.2).
    #[test]
    fn an_ordinary_display_asks_for_no_scale_at_all() {
        assert_eq!(login_scale(0), None);
        assert_eq!(login_scale(100), None);
        assert_eq!(login_scale(200), DisplayScale::new(200, 100));
    }

    /// Spike 2's window in Use all screens (item 7): the laptop's monitor
    /// 2400 x 1910 at 200%, the external display's to its right and 384 px higher.
    fn followed() -> Vec<MonitorRequest> {
        vec![
            monitor(0, 0, 2400, 1910, 200),
            monitor(2400, -384, 3840, 1600, 0),
        ]
    }

    fn with_monitors(monitors: Vec<MonitorRequest>) -> LoginRequest {
        let mut r = request(0);
        r.monitors = Some(monitors);
        r
    }

    /// Item 7: a layout asked for mid-session is the session's from then on,
    /// in the options every redirected login follows and in the monitors
    /// every resize is matched to, made by the same code as the login's:
    /// the union as the desktop, the primary's scale, and Client Monitor
    /// Data for two monitors or more. Nothing else of the login changes.
    #[test]
    fn a_relayout_is_the_login_the_same_request_would_have_made() {
        let mut login = with_monitors(two_monitors())
            .session_login()
            .expect("a layout the spec allows");
        login
            .relayout(&followed())
            .expect("a layout the spec allows");

        let fresh = with_monitors(followed());
        let requested = fresh.requested_monitors();
        let expected = fresh.login_options().expect("a layout the spec allows");
        let options = login.options();
        assert_eq!((options.width, options.height), (6240, 2294));
        assert_eq!(
            (options.width, options.height),
            (expected.width, expected.height)
        );
        assert_eq!(options.scale, expected.scale);
        assert_eq!(options.scale, DisplayScale::new(200, 100));
        assert_eq!(options.monitors, expected.monitors);
        assert!(options.monitors.is_some(), "sent as Client Monitor Data");
        assert_eq!(login.requested, requested);

        assert_eq!(options.credentials.domain, "CORP");
        assert_eq!(options.credentials.user, "alice");
        assert_eq!(options.credentials.password, "hunter2");
        assert!(!options.audio);
        assert!(options.ack_frames_when_decoded);
    }

    /// One monitor goes out as the single desktop it is, as at login.
    #[test]
    fn a_relayout_to_one_monitor_asks_for_it_as_one_desktop() {
        let mut login = with_monitors(two_monitors())
            .session_login()
            .expect("a layout the spec allows");
        login
            .relayout(&[monitor(0, 0, 2400, 1910, 200)])
            .expect("one monitor at the origin");
        let options = login.options();
        assert!(options.monitors.is_none());
        assert_eq!((options.width, options.height), (2400, 1910));
        assert_eq!(options.scale, DisplayScale::new(200, 100));
        assert_eq!(login.requested.as_ref().map(Vec::len), Some(1));
    }

    /// Client Core Data's scale is the primary's wherever the primary is
    /// listed, at connect and at a relayout: here the primary is the second
    /// monitor, an ordinary display, after one at 200%.
    #[test]
    fn the_desktops_scale_is_the_primarys_wherever_it_is_listed() {
        let primary_second = vec![
            monitor(-2400, 83, 2400, 1910, 200),
            monitor(0, 0, 3840, 1600, 0),
        ];
        let options = with_monitors(primary_second.clone())
            .login_options()
            .expect("a layout the spec allows");
        assert_eq!(options.scale, None);

        let mut login = with_monitors(two_monitors())
            .session_login()
            .expect("a layout the spec allows");
        assert_eq!(login.options().scale, DisplayScale::new(200, 100));
        login
            .relayout(&primary_second)
            .expect("a layout the spec allows");
        assert_eq!(login.options().scale, None);
    }

    /// What the login has, as the fields relayout may change.
    fn asked(login: &SessionLogin) -> (u16, u16, Option<DisplayScale>, bool, Option<Vec<Monitor>>) {
        let o = login.options();
        (
            o.width,
            o.height,
            o.scale,
            o.monitors.is_some(),
            login.requested.clone(),
        )
    }

    /// A session that asked for one desktop has no layout to replace, and
    /// a layout MS-RDPBCGR 2.2.1.3.6 forbids is none: each is refused with
    /// the warning the session task logs, naming the request, and the login
    /// is as it was.
    #[test]
    fn a_relayout_is_refused_for_one_desktop_and_for_a_layout_the_spec_forbids() {
        let mut one = request(200).session_login().expect("no layout");
        let before = asked(&one);
        let err = one.relayout(&followed()).expect_err("one desktop");
        assert_eq!(
            err,
            "monitor layout request for 6240x2294 not sent: this session has one desktop"
        );
        assert_eq!(asked(&one), before);

        let mut two = with_monitors(two_monitors())
            .session_login()
            .expect("a layout the spec allows");
        let before = asked(&two);
        for bad in [
            vec![],
            vec![monitor(0, 0, 2400, 1910, 200), monitor(0, 0, 3840, 1600, 0)],
            vec![
                monitor(0, 0, 2400, 1910, 200),
                monitor(2400, 0, 32_000, 800, 0),
            ],
        ] {
            let described = format!("{bad:?}");
            let err = two.relayout(&bad).expect_err(&described);
            assert!(
                err.starts_with("monitor layout request not sent: monitor layout "),
                "{described}: {err}"
            );
            assert_eq!(asked(&two), before, "{described}");
        }
    }

    /// Core has no fallback for a session given no clock, so every login of
    /// a session that shares the clipboard, the first and each redirected
    /// one, carries the one the host lends; a session without the clipboard
    /// has nothing that reads one and is lent none.
    #[test]
    fn a_session_sharing_the_clipboard_lends_every_login_the_hosts_clock() {
        let clock = || -> Clock { Rc::new(|| Duration::from_secs(7)) };
        let redirect = {
            let mut r = ServerRedirection::default();
            r.session_id = 7;
            r
        };

        let mut sharing = request(0).session_login().expect("no layout");
        sharing.options.clipboard = Some(ClipboardDirection::Both);
        sharing.lend_clock(clock());
        let read = |login: &SessionLogin| login.options().clock.as_ref().map(|now| now());
        assert_eq!(read(&sharing), Some(Duration::from_secs(7)), "the first");
        sharing.follow(&redirect);
        assert_eq!(read(&sharing), Some(Duration::from_secs(7)), "a redirect's");

        let mut off = request(0).session_login().expect("no layout");
        off.lend_clock(clock());
        assert!(off.options().clock.is_none());
        off.follow(&redirect);
        assert!(off.options().clock.is_none());

        let mut one = request(0);
        one.program = Some(Program::new("notepad", "").expect("a program"));
        let mut one = one.session_login().expect("no layout");
        one.lend_clock(clock());
        one.follow(&redirect);
        assert_eq!(read(&one), Some(Duration::from_secs(7)), "one program's");
        assert!(one.options().program.is_some(), "a redirect keeps it");
    }

    #[test]
    fn a_session_sharing_the_clipboard_sends_its_large_messages_in_slices() {
        let redirect = {
            let mut r = ServerRedirection::default();
            r.session_id = 7;
            r
        };
        let mut sharing = request(0).session_login().expect("no layout");
        sharing.options.clipboard = Some(ClipboardDirection::Both);
        assert!(!sharing.options().clipboard_in_slices, "the loop's to ask");
        assert!(!sharing.options().clipboard_end_held, "the loop's to ask");
        sharing.send_clipboard_in_slices();
        assert!(sharing.options().clipboard_in_slices, "the first");
        // The workaround for gnome-remote-desktop's four seconds goes with
        // the slices, the loop being what lets a held end go.
        assert!(sharing.options().clipboard_end_held, "the first");
        sharing.follow(&redirect);
        assert!(sharing.options().clipboard_in_slices, "a redirect's");
        assert!(sharing.options().clipboard_end_held, "a redirect's");

        let mut off = request(0).session_login().expect("no layout");
        off.send_clipboard_in_slices();
        assert!(!off.options().clipboard_in_slices);
        assert!(!off.options().clipboard_end_held);
    }

    /// The clipboard's switch and direction, and its control-character mode,
    /// go into the login as the page passed them; with the switch off the
    /// mode is kept too, though nothing reads it (`LoginOptions::clipboard`
    /// `None` names no `cliprdr` channel).
    #[test]
    fn the_login_shares_the_clipboard_as_the_page_asked() {
        let mut r = request(0);
        r.clipboard = Some(ClipboardDirection::ToLocal);
        r.clipboard_controls = ClipboardControls::Keep;
        let options = r.login_options().expect("no layout");
        assert_eq!(options.clipboard, Some(ClipboardDirection::ToLocal));
        assert_eq!(options.clipboard_controls, ClipboardControls::Keep);

        let mut r = request(0);
        r.clipboard_controls = ClipboardControls::StripBidi;
        let options = r.login_options().expect("no layout");
        assert_eq!(options.clipboard, None);
        assert_eq!(options.clipboard_controls, ClipboardControls::StripBidi);
    }

    /// Images follow the clipboard switch (D1 of
    /// docs/design/2026-10-17-clipboard-images.md): a session sharing the
    /// clipboard asks core for images at its first login and at each
    /// redirected one, whatever the direction, and one that does not asks
    /// for none.
    #[test]
    fn a_session_sharing_the_clipboard_asks_for_images_at_every_login() {
        let redirect = {
            let mut r = ServerRedirection::default();
            r.session_id = 7;
            r
        };
        for direction in [
            ClipboardDirection::Both,
            ClipboardDirection::ToRemote,
            ClipboardDirection::ToLocal,
        ] {
            let mut r = request(0);
            r.clipboard = Some(direction);
            let mut sharing = r.session_login().expect("no layout");
            assert!(sharing.options().clipboard_images, "{direction:?}");
            assert!(sharing.options().clipboard_files, "{direction:?} files");
            sharing.follow(&redirect);
            assert!(
                sharing.options().clipboard_images,
                "{direction:?} redirected"
            );
            assert!(
                sharing.options().clipboard_files,
                "{direction:?} redirected, files"
            );
        }

        let mut off = request(0).session_login().expect("no layout");
        assert!(!off.options().clipboard_images);
        assert!(!off.options().clipboard_files);
        off.follow(&redirect);
        assert!(!off.options().clipboard_images);
        assert!(!off.options().clipboard_files);
    }

    /// A direction the page chose mid-session is what every redirected
    /// login asks for, and a session that started without the channel does
    /// not name it at its next login, whatever the page set.
    #[test]
    fn a_direction_set_mid_session_is_the_next_logins_only_with_the_channel() {
        let mut sharing = request(0).session_login().expect("no layout");
        sharing.options.clipboard = Some(ClipboardDirection::Both);
        sharing.set_clipboard_direction(ClipboardDirection::ToRemote);
        assert_eq!(
            sharing.options().clipboard,
            Some(ClipboardDirection::ToRemote)
        );

        let mut off = request(0).session_login().expect("no layout");
        off.set_clipboard_direction(ClipboardDirection::Both);
        assert_eq!(off.options().clipboard, None);
    }

    /// A control-character mode the page chose mid-session is what every
    /// redirected login cleans remote text under, in a session that asked
    /// for the clipboard at connect, as the direction is.
    #[test]
    fn a_mode_set_mid_session_is_the_next_logins_only_with_the_channel() {
        let mut sharing = request(0).session_login().expect("no layout");
        sharing.options.clipboard = Some(ClipboardDirection::Both);
        sharing.set_clipboard_controls(ClipboardControls::Keep);
        assert_eq!(
            sharing.options().clipboard_controls,
            ClipboardControls::Keep
        );

        let mut off = request(0).session_login().expect("no layout");
        off.set_clipboard_controls(ClipboardControls::Keep);
        assert_eq!(off.options().clipboard_controls, ClipboardControls::Strip);
    }

    /// The text limit the page names at connect is the login's, and one it
    /// chooses mid-session is every redirected login's, in a session that
    /// asked for the clipboard, as the mode is.
    #[test]
    fn the_text_limit_is_the_logins_and_a_change_the_next_logins() {
        let mut r = request(0);
        r.clipboard = Some(ClipboardDirection::Both);
        r.clipboard_text_limit = 8 << 20;
        let mut sharing = r.session_login().expect("no layout");
        assert_eq!(sharing.options().clipboard_text_limit, 8 << 20);
        sharing.set_clipboard_text_limit(32 << 20);
        assert_eq!(sharing.options().clipboard_text_limit, 32 << 20);

        let mut off = request(0).session_login().expect("no layout");
        assert_eq!(
            off.options().clipboard_text_limit,
            remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES
        );
        off.set_clipboard_text_limit(8 << 20);
        assert_eq!(
            off.options().clipboard_text_limit,
            remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES
        );
    }

    /// The console names the clipboard's setting at connect, as the
    /// live checks' connect line does: the direction in words and the
    /// mode as core spells it, the mode left out where the direction lets
    /// no text come here, and nothing at all with the clipboard off
    /// (docs/design/2026-09-28-clipboard.md, "Logging").
    #[test]
    fn the_connect_line_names_the_direction_and_the_mode_where_it_acts() {
        let line = |clipboard, controls| {
            let mut r = request(0);
            r.clipboard = clipboard;
            r.clipboard_controls = controls;
            clipboard_line(&r.login_options().expect("no layout"))
        };
        for (controls, spelled) in [
            (ClipboardControls::Strip, "strip"),
            (ClipboardControls::StripBidi, "strip-bidi"),
            (ClipboardControls::Keep, "keep"),
        ] {
            assert_eq!(
                line(Some(ClipboardDirection::Both), controls).as_deref(),
                Some(format!("clipboard: both ways, control characters: {spelled}").as_str())
            );
            assert_eq!(
                line(Some(ClipboardDirection::ToLocal), controls).as_deref(),
                Some(
                    format!("clipboard: to this computer only, control characters: {spelled}")
                        .as_str()
                )
            );
            assert_eq!(
                line(Some(ClipboardDirection::ToRemote), controls).as_deref(),
                Some("clipboard: to the remote only")
            );
            assert_eq!(line(None, controls), None);
        }
    }

    #[test]
    fn the_login_asks_for_what_the_page_passed() {
        let options = request(200).login_options().expect("no layout to refuse");
        assert_eq!(options.credentials.domain, "CORP");
        assert_eq!(options.credentials.user, "alice");
        assert_eq!(options.credentials.password, "hunter2");
        assert_eq!((options.width, options.height), (2560, 1600));
        assert!(!options.audio);
        assert_eq!(options.scale, DisplayScale::new(200, 100));
        assert!(options.monitors.is_none());
        // The page decodes H.264 itself, asynchronously, so a frame is
        // acknowledged when its decoder is done with it and not on arrival.
        assert!(options.ack_frames_when_decoded);
    }

    // The scale a resize asks for: D3 and R13 of
    // docs/design/2026-10-02-page-geometry-onto-core.md. The same cases run
    // through the session loop in tests/session_loop.rs, by the bytes sent.
    // Two cases run there alone: that a request held for display control
    // records its scale when it is sent, not when it is held
    // (`a_request_held_while_caps_are_pending_goes_out_once_they_come`), and
    // that one core refused records nothing
    // (`a_request_refused_for_its_size_is_not_held`). Whether a request is
    // recorded is session.rs's choice of when to call `resize_sent`, which
    // no test of these two methods reaches, and asking cannot record, since
    // `resize_scale` takes `&self`.

    /// On an ordinary display a resize asks for no scale, a zero pair on the
    /// wire, where it asked for 100%: a desktop logged in with none has
    /// nothing to undo, at any percent from 1 to 100.
    #[test]
    fn a_resize_on_an_ordinary_display_asks_for_no_scale() {
        for login in [0, 100] {
            let mut session = request(login).session_login().expect("no layout");
            for percent in 1..=100 {
                assert_eq!(session.resize_scale(percent), None, "{login}: {percent}");
            }
            session.resize_sent(None);
            assert_eq!(session.resize_scale(100), None, "{login}");
        }
    }

    /// A desktop logged in at 200% is asked back to 100% by a resize at any
    /// percent from 1 to 100, once: with that request sent it has 100%, and
    /// the next has nothing to undo.
    #[test]
    fn a_desktop_logged_in_at_200_is_asked_back_to_100_once() {
        let mut session = request(200).session_login().expect("no layout");
        for percent in 1..=100 {
            assert_eq!(
                session.resize_scale(percent),
                DisplayScale::new(100, 100),
                "{percent}"
            );
        }
        session.resize_sent(DisplayScale::new(100, 100));
        assert_eq!(session.resize_scale(100), None);
    }

    /// A percent past 100 asks for the scale it always did, the percent
    /// clamped into MS-RDPEDISP 2.2.2.2.1's 100..=500, whatever the desktop
    /// was last asked for.
    #[test]
    fn a_resize_past_100_asks_for_the_scale_it_always_did() {
        let past_1000 = [1001, 1500, 10_000, 1_000_000, u32::MAX - 1, u32::MAX];
        for login in [0, 100, 200] {
            let mut session = request(login).session_login().expect("no layout");
            for sent in [
                None,
                DisplayScale::new(100, 100),
                DisplayScale::new(300, 100),
            ] {
                session.resize_sent(sent);
                for percent in (101..=1000).chain(past_1000) {
                    let before = DisplayScale::from_ratio(f64::from(percent) / 100.0);
                    assert_eq!(
                        session.resize_scale(percent),
                        before,
                        "{login}, {sent:?}: {percent}"
                    );
                }
            }
        }
    }

    /// 0 is the page saying nothing, so a resize at 0 asks for no scale even
    /// of a desktop at 200%, and leaves that 200% the scale the next request
    /// has to undo.
    #[test]
    fn percent_0_asks_for_no_scale_whatever_the_desktop_has() {
        let mut session = request(200).session_login().expect("no layout");
        assert_eq!(session.resize_scale(0), None);
        session.resize_sent(None);
        assert_eq!(session.resize_scale(100), DisplayScale::new(100, 100));
    }

    /// A redirected login asks for its options' scale, and a resize after it
    /// starts from that, whatever a request before it sent: 200% here as at
    /// the first login, since nothing changed the options (as in a session
    /// of several monitors, whose options a desktop size leaves alone), so the
    /// desktop it reaches has 200% again and is asked back to 100% again,
    /// though the session before it had been.
    #[test]
    fn a_redirected_login_is_asked_back_to_100_again() {
        let mut session = request(200).session_login().expect("no layout");
        session.resize_sent(session.resize_scale(100));
        assert_eq!(session.resize_scale(100), None);

        session.follow(&{
            let mut r = ServerRedirection::default();
            r.session_id = 7;
            r
        });
        assert_eq!(session.options().scale, DisplayScale::new(200, 100));
        assert_eq!(session.resize_scale(100), DisplayScale::new(100, 100));
    }

    /// A login made from options with no layout starts from their scale too.
    #[test]
    fn a_login_without_a_layout_starts_from_its_options_scale() {
        let options = request(200).login_options().expect("no layout");
        let session = SessionLogin::without_layout(options).expect("no layout to lose");
        assert_eq!(session.resize_scale(100), DisplayScale::new(100, 100));

        let options = request(100).login_options().expect("no layout");
        let session = SessionLogin::without_layout(options).expect("no layout to lose");
        assert_eq!(session.resize_scale(100), None);
    }

    // The desktop a redirected login asks for: CLAUDE.md, "A redirected
    // login asks for the desktop the session last asked for". The same runs
    // through the session loop in tests/session_loop.rs, by the Client Core
    // Data each login sends.

    /// grd's handover from its system connection to the account's session.
    fn handover() -> ServerRedirection {
        {
            let mut r = ServerRedirection::default();
            r.session_id = 7;
            r
        }
    }

    /// A desktop size the page asks for is what the next login asks for,
    /// its percent made a scale by login's rule, whether core sent the
    /// request or not: grd's system connection never opens display control,
    /// so a resize at its greeter is held and never sent, and the redirect
    /// into the account's session is what carries it. Nothing else of the
    /// login changes.
    #[test]
    fn a_desktop_size_asked_is_the_next_logins_sent_or_not() {
        for sent in [true, false] {
            let mut session = request(100).session_login().expect("no layout");
            session.resize(1600, 900, 200).expect("one desktop");
            if sent {
                session.resize_sent(session.resize_scale(200));
            }
            session.follow(&handover());

            let mut fresh = request(200);
            (fresh.width, fresh.height) = (1600, 900);
            let expected = fresh.login_options().expect("no layout");
            let options = session.options();
            assert_eq!((options.width, options.height), (1600, 900), "{sent}");
            assert_eq!(options.scale, expected.scale, "{sent}");
            assert_eq!(options.scale, DisplayScale::new(200, 100), "{sent}");
            assert!(options.monitors.is_none(), "{sent}");
            assert!(session.requested.is_none(), "{sent}");

            assert_eq!(options.credentials.user, "alice");
            assert_eq!(options.credentials.password, "hunter2");
            assert!(options.ack_frames_when_decoded);
        }
    }

    /// 0 is the page saying nothing, at a resize as at connect, and 100 is
    /// an ordinary display: either way the next login asks for no scale, and
    /// its Client Core Data leaves the tail off (MS-RDPBCGR 2.2.1.3.2), though
    /// the session logged in at 200%.
    #[test]
    fn a_desktop_size_asked_at_0_or_100_logs_in_again_with_no_scale() {
        for percent in [0, 100] {
            let mut session = request(200).session_login().expect("no layout");
            session.resize(1280, 800, percent).expect("one desktop");
            session.follow(&handover());
            let options = session.options();
            assert_eq!((options.width, options.height), (1280, 800), "{percent}");
            assert_eq!(options.scale, None, "{percent}");
        }
    }

    /// Taking a desktop for the next login asks the server for nothing, so
    /// the scale a resize works from is still the one last sent: a request
    /// at 100 held for display control leaves a desktop logged in at 200%
    /// to be asked back to 100% when it is sent (R13), though the next
    /// login would ask for no scale.
    #[test]
    fn a_desktop_size_taken_for_the_next_login_leaves_the_scale_last_sent() {
        let mut session = request(200).session_login().expect("no layout");
        session.resize(1280, 800, 100).expect("one desktop");
        assert_eq!(session.options().scale, None);
        assert_eq!(session.resize_scale(100), DisplayScale::new(100, 100));
    }

    /// A session that asked for two monitors or more keeps asking for them:
    /// its parts are matched to that layout, and the page asks such a
    /// session for no desktop size (`sizeLocked` in `static/store.mjs`),
    /// since one would fold the layout into one desktop. Refused with the
    /// warning the session task logs, naming the count as `sizeLocked`
    /// does, and the login is as it was, as `relayout` refuses a layout for
    /// one desktop.
    #[test]
    fn a_desktop_size_asked_of_a_session_of_several_monitors_is_refused() {
        let mut login = with_monitors(two_monitors())
            .session_login()
            .expect("a layout the spec allows");
        let before = asked(&login);
        let err = login.resize(1600, 900, 100).expect_err("two monitors");
        assert_eq!(
            err,
            "desktop size request for 1600x900 not kept for a redirected login: this session \
             has 2 monitors"
        );
        assert_eq!(asked(&login), before);
    }

    /// One monitor is the one desktop it is, as at connect, which sends it
    /// as Client Core Data alone, and as the page has it (`sizeLocked` lets
    /// its Size control and Fit ask): a desktop size asked of it is the next
    /// login's, and the monitor every resize is matched to becomes that
    /// desktop, as though `connect()` had been given it.
    #[test]
    fn a_desktop_size_asked_of_a_one_monitor_session_is_the_next_logins() {
        let mut login = with_monitors(vec![monitor(0, 0, 2560, 1600, 200)])
            .session_login()
            .expect("one monitor at the origin");
        login.resize(1600, 900, 100).expect("one desktop");
        login.follow(&handover());

        let fresh = with_monitors(vec![monitor(0, 0, 1600, 900, 100)]);
        let requested = fresh.requested_monitors();
        let expected = fresh.login_options().expect("one monitor at the origin");
        let options = login.options();
        assert_eq!((options.width, options.height), (1600, 900));
        assert_eq!(options.scale, None);
        assert_eq!(options.scale, expected.scale);
        assert!(
            options.monitors.is_none(),
            "one desktop, no Client Monitor Data"
        );
        assert_eq!(login.requested, requested);
    }
}
