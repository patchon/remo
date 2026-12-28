//! One program instead of a desktop (MS-RDPERP, "RAIL"; Microsoft calls it
//! RemoteApp; docs/design/2026-12-28-one-program-in-the-tab.md).
//!
//! Two streams say what happens: the `rail` static channel (2.2.2), where
//! the client asks for the program, and window orders in the Orders update
//! (2.2.1.3, `orders.rs`), where the server tells which windows there are.
//! This client does not ask for Enhanced RemoteApp (1.3.3), so the server
//! draws the program into the desktop's own picture, as any other session's,
//! and the orders are read only for what to do about the windows:
//!
//! - The program is asked for once the server has listed the windows it
//!   already has, and only when none of them is that program's: a session
//!   left with the program running is given back as it was, and asking again
//!   would open a second window (measured on Windows 11, 2026-12-28).
//! - A window that can fill the desktop is made to, once. What the person
//!   does with it afterwards stands.
//! - There is no taskbar, so a minimised window could never be reached
//!   again. When none is left on screen, the one minimised first comes back:
//!   minimising goes to the program's next window.
//!
//! A window's title is never read (`orders.rs`), and a program's arguments,
//! which may name the person's document, are in no log line.

pub(crate) mod orders;

use crate::core::lines::{log_per_message, PerMessage};
use orders::{read_orders, Desktop, Fields, Order, Stopped};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

/// The static virtual channel's name (2.1).
pub(crate) const RAIL: &str = "rail";
/// Its options in Client Network Data (MS-RDPBCGR 2.2.1.3.4.1): initialized,
/// encrypted as RDP data is, and its header shown to the server's end, which
/// "expects that the Channel PDU Header ... is visible for all data that
/// flows over the RAIL virtual channel" (1.5).
pub(crate) const RAIL_OPTIONS: u32 = 0xC020_0000;
/// The most a message of the channel may be. The longest a server sends is
/// the Server Get Application ID Extended Response, 1,052 bytes (2.2.2.8.2).
pub(crate) const MAX_RAIL_MESSAGE_LEN: usize = 4096;

/// The windows kept: a server that names more is told nothing of the rest.
/// Windows Server 2025 named about ten of its own beside the program's.
const MAX_WINDOWS: usize = 1024;
/// The windows whose process is asked after, at most, before the program is
/// asked for.
const MAX_ASKED: usize = 32;
/// How long the server has to say whose they are, which it only "MAY" do
/// (3.3.5.2.7.1), before the program is asked for all the same. Windows
/// answered within milliseconds.
const ASKED_WAIT: Duration = Duration::from_secs(3);

// 2.2.2.1, the orderTypes this client reads or writes.
const TS_RAIL_ORDER_EXEC: u16 = 0x0001;
const TS_RAIL_ORDER_SYSPARAM: u16 = 0x0003;
const TS_RAIL_ORDER_SYSCOMMAND: u16 = 0x0004;
const TS_RAIL_ORDER_HANDSHAKE: u16 = 0x0005;
const TS_RAIL_ORDER_CLIENTSTATUS: u16 = 0x000B;
const TS_RAIL_ORDER_ACTIVATE: u16 = 0x0002;
const TS_RAIL_ORDER_GET_APPID_REQ: u16 = 0x000E;
const TS_RAIL_ORDER_GET_APPID_RESP: u16 = 0x000F;
const TS_RAIL_ORDER_HANDSHAKE_EX: u16 = 0x0013;
const TS_RAIL_ORDER_GET_APPID_RESP_EX: u16 = 0x0018;
const TS_RAIL_ORDER_EXEC_RESULT: u16 = 0x0080;

/// The Handshake PDU's buildNumber (2.2.2.2.1): "Windows implementations
/// ignore any incompatibility resulting from checking" it (note 32). Windows
/// 7's, the build that first spoke this version of the protocol.
const BUILD_NUMBER: u32 = 7601;
/// This client shows no window icons, so none need be sent (2.2.2.2.2).
const TS_RAIL_CLIENTSTATUS_SUPPRESS_ICON_ORDERS: u32 = 0x0000_0400;
/// "Restores the meaning of the left and right mouse buttons to their
/// original meanings" (2.2.2.4.1).
const SPI_SETMOUSEBUTTONSWAP: u32 = 0x0000_0021;
/// The environment variables in Arguments are the server's to expand
/// (2.2.2.3.1).
const TS_RAIL_EXEC_FLAG_EXPAND_ARGUMENTS: u16 = 0x0008;
const SC_MAXIMIZE: u16 = 0xF030;
const SC_RESTORE: u16 = 0xF120;

// Window styles and show states, Win32's own numbers, which the orders carry
// (2.2.1.3.1.2.1).
const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_EX_APPWINDOW: u32 = 0x0004_0000;
const SHOW_HIDDEN: u8 = 0x00;
const SHOW_MINIMIZED: u8 = 0x02;
const SHOW_IN_PLACE: u8 = 0x05;

/// The longest ExeOrFile, in bytes (2.2.2.3.1).
const MAX_NAME_BYTES: usize = 520;
/// The longest Arguments, in bytes (2.2.2.3.1).
const MAX_ARGUMENTS_BYTES: usize = 16_000;

/// The program a login asks for in place of a desktop
/// ([`LoginOptions::program`](crate::LoginOptions::program)).
#[derive(Clone, PartialEq, Eq)]
pub struct Program {
    name: String,
    arguments: String,
}

impl std::fmt::Debug for Program {
    /// The arguments by their length: they may name the person's document.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Program {{ name: {:?}, arguments: {} chars }}",
            self.name,
            self.arguments.chars().count()
        )
    }
}

/// Why a [`Program`] cannot be asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BadProgram {
    /// It has no name.
    #[error("a program needs a name")]
    NoName,
    /// ExeOrFile holds 520 bytes.
    #[error("the program's name is over 260 characters")]
    LongName,
    /// Arguments holds 16,000 bytes.
    #[error("the program's arguments are over 8000 characters")]
    LongArguments,
    /// A NUL would end the text there.
    #[error("a program's name and arguments hold no NUL")]
    Nul,
}

impl Program {
    /// The program an administrator allows under the short name `name`
    /// (`notepad`, sent as `||notepad`), or by its path on the server when
    /// `name` holds a `\`, `/` or `:`; started with `arguments`.
    ///
    /// # Errors
    ///
    /// [`BadProgram`] for an empty name, a NUL, or a text past the field's
    /// limit (MS-RDPERP 2.2.2.3.1).
    pub fn new(name: &str, arguments: &str) -> Result<Self, BadProgram> {
        let name = name.trim();
        if name.trim_start_matches('|').is_empty() {
            return Err(BadProgram::NoName);
        }
        if name.contains('\0') || arguments.contains('\0') {
            return Err(BadProgram::Nul);
        }
        let as_given = name.starts_with("||") || name.contains(['\\', '/', ':']);
        let program = Program {
            name: if as_given {
                name.to_owned()
            } else {
                format!("||{name}")
            },
            arguments: arguments.trim().to_owned(),
        };
        if program.name.encode_utf16().count() * 2 > MAX_NAME_BYTES {
            return Err(BadProgram::LongName);
        }
        if program.arguments.encode_utf16().count() * 2 > MAX_ARGUMENTS_BYTES {
            return Err(BadProgram::LongArguments);
        }
        Ok(program)
    }

    /// Whether `id`, a window's Application ID or its process' image name as
    /// a server gives them, names this program: the file is its, or one of
    /// the words an ID is made of is, with or without Microsoft's `Windows`
    /// before it. A program the server lists under a name of its own
    /// (`Word 2026`) is not known by it.
    fn is_named_by(&self, id: &str) -> bool {
        fn file(path: &str) -> String {
            let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
            let file = file.to_lowercase();
            file.strip_suffix(".exe").map(str::to_owned).unwrap_or(file)
        }
        let name = file(self.name.trim_start_matches('|'));
        let id = file(id);
        id == name
            || id
                .split(['.', '_', '!'])
                .any(|word| word == name || word.strip_prefix("windows") == Some(&name))
    }
}

/// What became of the program, for the frontend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProgramEvent {
    /// The server started it, or it was running in the session already.
    Started {
        /// It was running already, and was not asked for again.
        already: bool,
    },
    /// The server did not start it.
    Refused(ProgramRefusal),
    /// A window of a program is there: the first, or the first again after
    /// [`Closed`](Self::Closed).
    Shown,
    /// The last window is gone. The server ends such a session by itself,
    /// about 20 s later on Windows; one that leaves before it does leaves a
    /// signed-in session behind (measured 2026-12-28).
    Closed,
}

/// The Server Execute Result PDU's ExecResult (2.2.2.3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProgramRefusal {
    /// RAIL_EXEC_E_HOOK_NOT_LOADED: "the server is not monitoring the
    /// current input desktop".
    NotReady,
    /// RAIL_EXEC_E_DECODE_FAILED: the request was malformed.
    Malformed,
    /// RAIL_EXEC_E_NOT_IN_ALLOWLIST: "blocked by policy from being launched
    /// on the server". Windows says it of a program that does not exist too.
    NotAllowed,
    /// RAIL_EXEC_E_FILE_NOT_FOUND.
    NotFound,
    /// RAIL_EXEC_E_FAIL: "an unspecified error occurred on the server".
    Failed,
    /// RAIL_EXEC_E_SESSION_LOCKED.
    SessionLocked,
    /// A code the specification does not have.
    Other(u16),
}

impl ProgramRefusal {
    /// The refusal `code` is, or `None` for RAIL_EXEC_S_OK.
    fn from_code(code: u16) -> Option<Self> {
        Some(match code {
            0x0000 => return None,
            0x0001 => ProgramRefusal::NotReady,
            0x0002 => ProgramRefusal::Malformed,
            0x0003 => ProgramRefusal::NotAllowed,
            0x0005 => ProgramRefusal::NotFound,
            0x0006 => ProgramRefusal::Failed,
            0x0007 => ProgramRefusal::SessionLocked,
            other => ProgramRefusal::Other(other),
        })
    }

    /// Its name for a frontend, one word each.
    pub fn name(self) -> &'static str {
        match self {
            ProgramRefusal::NotReady => "not-ready",
            ProgramRefusal::Malformed => "malformed",
            ProgramRefusal::NotAllowed => "not-allowed",
            ProgramRefusal::NotFound => "not-found",
            ProgramRefusal::Failed => "failed",
            ProgramRefusal::SessionLocked => "session-locked",
            ProgramRefusal::Other(_) => "other",
        }
    }
}

/// What a window order has said of a window so far.
#[derive(Debug, Default)]
struct Window {
    owner: u32,
    style: u32,
    ex_style: u32,
    show: u8,
    size: (u32, u32),
    /// It has been made to fill the desktop, or did already.
    filled: bool,
    /// Named in the list under way.
    listed: bool,
}

impl Window {
    fn take(&mut self, fields: &Fields) {
        if let Some(owner) = fields.owner {
            self.owner = owner;
        }
        if let Some((style, ex_style)) = fields.style {
            self.style = style;
            self.ex_style = ex_style;
        }
        if let Some(show) = fields.show {
            self.show = show;
        }
        if let Some(size) = fields.size {
            self.size = size;
        }
    }

    /// Whether it is a program's window, on screen or minimised, by the rule
    /// a taskbar goes by (Win32, "Managing Taskbar Buttons": unowned and no
    /// tool window, or one that asks to be there). Menus and dialogs belong
    /// to another window, and the server's own windows are hidden, empty or
    /// tool windows.
    fn is_programs(&self) -> bool {
        self.show != SHOW_HIDDEN
            && self.size.0 > 0
            && self.size.1 > 0
            && (self.ex_style & WS_EX_APPWINDOW != 0
                || (self.owner == 0 && self.ex_style & WS_EX_TOOLWINDOW == 0))
    }
}

/// How far the asking for the program has come.
#[derive(Debug, PartialEq, Eq)]
enum Launch {
    /// The handshake or the server's list of windows is not complete.
    Waiting,
    /// The processes of the windows already there are being asked after.
    Looking(BTreeSet<u32>),
    /// The program is asked for, or was there already.
    Done,
}

/// The `rail` channel and the window orders, client side, for one session.
pub(crate) struct RailHandler {
    program: Program,
    launch: Launch,
    /// The Handshake is answered: "The client MUST NOT process any other
    /// virtual channel PDUs unless" one has come (3.2.5.2.1.2).
    shaken: bool,
    /// The server's list of its windows has been complete once.
    listed: bool,
    /// A list is under way.
    listing: bool,
    /// The server is not watching its desktop, a lock screen's or an
    /// elevation prompt's: what it says of windows meanwhile is no word on
    /// the program's.
    unmonitored: bool,
    /// When the windows already there were asked after, on the caller's
    /// clock, as [`tick`](Self::tick) first saw it.
    looking_since: Option<Duration>,
    /// Execute PDUs not answered yet.
    asked: u32,
    windows: BTreeMap<u32, Window>,
    /// The minimised windows, the one minimised first at the front.
    minimised: Vec<u32>,
    /// The window asked back on screen, until the server says it is there.
    restoring: Option<u32>,
    /// A program's window is there, as the frontend was told.
    shown: bool,
    /// The program has been asked for and no window has come of it yet.
    starting: bool,
    events: Vec<ProgramEvent>,
    lines: PerMessage,
}

impl RailHandler {
    pub(crate) fn new(program: Program) -> Self {
        RailHandler {
            program,
            launch: Launch::Waiting,
            shaken: false,
            listed: false,
            listing: false,
            unmonitored: false,
            looking_since: None,
            asked: 0,
            windows: BTreeMap::new(),
            minimised: Vec::new(),
            restoring: None,
            shown: false,
            starting: false,
            events: Vec::new(),
            lines: PerMessage::default(),
        }
    }

    /// What came of the program since the last call, in order.
    pub(crate) fn take_events(&mut self) -> Vec<ProgramEvent> {
        std::mem::take(&mut self.events)
    }

    /// Ask for the program now, whatever is there: the person starts it
    /// again, or the server gave no list to wait for. Nothing before the
    /// handshake.
    pub(crate) fn start(&mut self) -> Vec<Vec<u8>> {
        if !self.shaken {
            return Vec::new();
        }
        vec![self.exec()]
    }

    /// The time on the caller's clock, whenever the session reads something:
    /// a server that has not said within [`ASKED_WAIT`] whose the windows
    /// already there are is asked for the program.
    pub(crate) fn tick(&mut self, now: Option<Duration>) -> Vec<Vec<u8>> {
        let (Launch::Looking(_), Some(now)) = (&self.launch, now) else {
            return Vec::new();
        };
        let since = *self.looking_since.get_or_insert(now);
        if now.saturating_sub(since) < ASKED_WAIT {
            return Vec::new();
        }
        log::debug!("[rail] the server has not said whose they are, asking for the program");
        vec![self.exec()]
    }

    /// Take one reassembled message of the channel and answer with the
    /// messages to send back, in order. One that cannot be read is said and
    /// ends nothing.
    pub(crate) fn process(&mut self, message: &[u8]) -> Vec<Vec<u8>> {
        let replies = self.answer(message);
        self.lines.finish("rail");
        replies
    }

    fn answer(&mut self, message: &[u8]) -> Vec<Vec<u8>> {
        // TS_RAIL_PDU_HEADER (2.2.2.1): orderType, then orderLength, "the
        // length of the Virtual Channel PDU", which the channel's own framing
        // has already said.
        let (Some(order), Some(_length), body) = (
            u16_at(message, 0),
            u16_at(message, 2),
            message.get(4..).unwrap_or_default(),
        ) else {
            log_per_message!(
                self.lines,
                Debug,
                "short message",
                "[rail] a message of {} bytes has no header, ignored",
                message.len()
            );
            return Vec::new();
        };
        match order {
            TS_RAIL_ORDER_HANDSHAKE | TS_RAIL_ORDER_HANDSHAKE_EX => self.on_handshake(),
            _ if !self.shaken => {
                log_per_message!(
                    self.lines,
                    Debug,
                    "message before the handshake",
                    "[rail] order 0x{order:04x} before the handshake, ignored"
                );
                Vec::new()
            }
            TS_RAIL_ORDER_EXEC_RESULT => {
                self.on_exec_result(body);
                Vec::new()
            }
            TS_RAIL_ORDER_GET_APPID_RESP | TS_RAIL_ORDER_GET_APPID_RESP_EX => self.on_app_id(body),
            other => {
                log::trace!("[rail] order 0x{other:04x} of {} bytes", message.len());
                Vec::new()
            }
        }
    }

    /// The Handshake or HandshakeEx PDU: answered with a Handshake PDU
    /// (3.1.5.2), the Client Information PDU, and one system parameter, of
    /// which some "SHOULD be sent at the start of every ... connection"
    /// (3.2.5.2.3.1). It is the one this client knows to be true: a browser
    /// says which button was meant, a left-handed person's already swapped,
    /// so the server is not to swap them again. The desktop's size it is not
    /// told as a work area: told once, a program filled the old size again
    /// after the desktop grew (measured 2026-12-28).
    fn on_handshake(&mut self) -> Vec<Vec<u8>> {
        if self.shaken {
            log_per_message!(
                self.lines,
                Debug,
                "second handshake",
                "[rail] another handshake, answered again"
            );
        }
        self.shaken = true;
        let mut buttons = SPI_SETMOUSEBUTTONSWAP.to_le_bytes().to_vec();
        buttons.push(0);
        let mut replies = vec![
            pdu(TS_RAIL_ORDER_HANDSHAKE, &BUILD_NUMBER.to_le_bytes()),
            pdu(
                TS_RAIL_ORDER_CLIENTSTATUS,
                &TS_RAIL_CLIENTSTATUS_SUPPRESS_ICON_ORDERS.to_le_bytes(),
            ),
            pdu(TS_RAIL_ORDER_SYSPARAM, &buttons),
        ];
        // The windows may have been listed before the handshake.
        replies.extend(self.after_orders());
        replies
    }

    /// Server Execute Result PDU (2.2.2.3.2), matched with the Execute PDUs
    /// sent (3.2.5.2.2.2) by there being one unanswered: this client asks
    /// for one program alone.
    fn on_exec_result(&mut self, body: &[u8]) {
        let (Some(result), Some(raw)) = (u16_at(body, 2), u32_at(body, 4)) else {
            log::warn!(
                "[rail] an execute result of {} bytes is cut short, ignored",
                body.len()
            );
            return;
        };
        if self.asked == 0 {
            log_per_message!(
                self.lines,
                Debug,
                "result not asked for",
                "[rail] an execute result nothing asked for, ignored"
            );
            return;
        }
        self.asked -= 1;
        self.events.push(match ProgramRefusal::from_code(result) {
            None => {
                log::info!("[rail] the server started {:?}", self.program.name);
                ProgramEvent::Started { already: false }
            }
            Some(refusal) => {
                log::warn!(
                    "[rail] the server did not start {:?}: {} (ExecResult 0x{result:04x}, \
                     RawResult 0x{raw:08x})",
                    self.program.name,
                    refusal.name()
                );
                ProgramEvent::Refused(refusal)
            }
        });
    }

    /// The answer to a Client Get Application ID PDU, extended or not
    /// (2.2.2.8.1, 2.2.2.8.2): whose window it is, by its Application ID,
    /// which "identifies and groups windows", and in the extended one by its
    /// process' image name too. Windows 11 and Server 2025 send the short
    /// one (measured 2026-12-28).
    fn on_app_id(&mut self, body: &[u8]) -> Vec<Vec<u8>> {
        let Some(id) = u32_at(body, 0) else {
            log::debug!("[rail] an application id with no window, ignored");
            return Vec::new();
        };
        let Launch::Looking(asked) = &mut self.launch else {
            return Vec::new();
        };
        if !asked.remove(&id) {
            return Vec::new();
        }
        let none_left = asked.is_empty();
        // WindowId; then ApplicationId, of 520 bytes; then in the extended
        // one ProcessId and ProcessImageName.
        let named = [4, 4 + 520 + 4]
            .iter()
            .filter_map(|at| body.get(*at..).map(|field| text_until_nul(field, 520)))
            .any(|said| self.program.is_named_by(&said));
        if named {
            log::info!(
                "[rail] {:?} is running in this session already, brought back as it was",
                self.program.name
            );
            self.launch = Launch::Done;
            self.events.push(ProgramEvent::Started { already: true });
            return Vec::new();
        }
        log::debug!("[rail] window 0x{id:x} is another program's");
        if none_left {
            return vec![self.exec()];
        }
        Vec::new()
    }

    /// Take the window orders of one Orders update, `number` of them in
    /// `data`, and answer with the messages to send on the channel.
    pub(crate) fn take_orders(&mut self, number: u16, data: &[u8]) -> Vec<Vec<u8>> {
        let mut read = Vec::new();
        let end = read_orders(number, data, |order| read.push(order));
        for order in read {
            self.take_order(order);
        }
        match end {
            Ok(()) => {}
            Err(Stopped::AnotherOrder { control }) => log_per_message!(
                self.lines,
                Debug,
                "another drawing order",
                "[rail] a drawing order 0x{control:02x} this client never offered, the rest of its update dropped"
            ),
            Err(Stopped::Malformed { size, left }) => log_per_message!(
                self.lines,
                Warn,
                "malformed window order",
                "[rail] a window order of {size} bytes with {left} left cannot be read, the rest of its update dropped"
            ),
        }
        let replies = self.after_orders();
        self.lines.finish("rail");
        replies
    }

    fn take_order(&mut self, order: Order) {
        match order {
            Order::Window { id, fields } => {
                if !self.windows.contains_key(&id) && self.windows.len() >= MAX_WINDOWS {
                    log_per_message!(
                        self.lines,
                        Warn,
                        "window past the limit",
                        "[rail] more than {MAX_WINDOWS} windows, the rest not followed"
                    );
                    return;
                }
                let listing = self.listing;
                let window = self.windows.entry(id).or_default();
                let was = window.show;
                window.take(&fields);
                window.listed |= listing;
                if window.show != was {
                    log_per_message!(
                        self.lines,
                        Debug,
                        "window",
                        "[rail] window 0x{id:x}: show {}, {}x{}, style 0x{:08x}",
                        window.show,
                        window.size.0,
                        window.size.1,
                        window.style
                    );
                    let minimised = window.show == SHOW_MINIMIZED;
                    if minimised != self.minimised.contains(&id) {
                        if minimised {
                            self.minimised.push(id);
                        } else {
                            self.minimised.retain(|m| *m != id);
                        }
                    }
                }
            }
            Order::Deleted { id } => self.forget(id),
            Order::Desktop(desktop) => self.take_desktop(desktop),
            Order::Unshown => {}
        }
    }

    fn forget(&mut self, id: u32) {
        self.windows.remove(&id);
        self.minimised.retain(|m| *m != id);
        if self.restoring == Some(id) {
            self.restoring = None;
        }
        if let Launch::Looking(asked) = &mut self.launch {
            asked.remove(&id);
        }
    }

    /// The desktop's flags (2.2.1.3.3.2). While the server watches none, a
    /// lock screen's or an elevation prompt's, what was there still is; the
    /// list it sends when it watches again says what is left.
    fn take_desktop(&mut self, desktop: Desktop) {
        if desktop.list_began {
            self.listing = true;
            for window in self.windows.values_mut() {
                window.listed = false;
            }
        }
        if desktop.list_completed {
            if self.listing {
                let gone: Vec<u32> = self
                    .windows
                    .iter()
                    .filter(|(_, window)| !window.listed)
                    .map(|(id, _)| *id)
                    .collect();
                for id in gone {
                    self.forget(id);
                }
            }
            self.listing = false;
            self.listed = true;
        }
        self.unmonitored = desktop.unmonitored;
        if desktop.unmonitored {
            log_per_message!(
                self.lines,
                Debug,
                "desktop not watched",
                "[rail] the server is not watching its desktop, a lock screen's perhaps"
            );
        }
    }

    /// What the windows as they now are ask for: the program, when the list
    /// is complete; a window to fill the desktop; one to come back on
    /// screen; and the word to the frontend.
    fn after_orders(&mut self) -> Vec<Vec<u8>> {
        if self.listing || self.unmonitored || !self.shaken {
            return Vec::new();
        }
        let mut replies = self.launch_when_listed();
        // On screen since before these orders.
        let mut others = self
            .windows
            .values()
            .any(|w| w.filled && w.is_programs() && w.show != SHOW_MINIMIZED);
        for (id, window) in &mut self.windows {
            if !window.is_programs() || window.filled || window.show == SHOW_MINIMIZED {
                continue;
            }
            window.filled = true;
            if window.show == SHOW_IN_PLACE && window.style & WS_MAXIMIZEBOX != 0 {
                replies.push(system_command(*id, SC_MAXIMIZE));
            }
            if matches!(self.launch, Launch::Done) && (self.starting || !others) {
                self.starting = false;
                replies.push(activate(*id));
            }
            others = true;
        }
        if let Some(id) = self.restoring {
            if self.windows.get(&id).map(|w| w.show) != Some(SHOW_MINIMIZED) {
                self.restoring = None;
                replies.push(activate(id));
            }
        }
        let programs = || self.windows.values().filter(|w| w.is_programs());
        let shown = programs().next().is_some();
        let on_screen = programs().any(|w| w.show != SHOW_MINIMIZED);
        if shown && !on_screen && self.restoring.is_none() {
            let back = self
                .minimised
                .iter()
                .find(|id| self.windows.get(id).is_some_and(Window::is_programs));
            if let Some(id) = back.copied() {
                self.restoring = Some(id);
                replies.push(system_command(id, SC_RESTORE));
            }
        }
        if shown != self.shown {
            self.shown = shown;
            self.events.push(if shown {
                ProgramEvent::Shown
            } else {
                ProgramEvent::Closed
            });
        }
        replies
    }

    /// Ask for the program once the handshake is answered and the windows
    /// already there are listed: whose they are first, when there are any.
    fn launch_when_listed(&mut self) -> Vec<Vec<u8>> {
        if !self.shaken || !self.listed || self.listing {
            return Vec::new();
        }
        match &self.launch {
            Launch::Waiting => {
                let there: BTreeSet<u32> = self
                    .windows
                    .iter()
                    .filter(|(_, window)| window.is_programs())
                    .map(|(id, _)| *id)
                    .take(MAX_ASKED)
                    .collect();
                if there.is_empty() {
                    return vec![self.exec()];
                }
                log::debug!(
                    "[rail] {} windows in the session already, asking whose they are",
                    there.len()
                );
                let asks = there
                    .iter()
                    .map(|id| pdu(TS_RAIL_ORDER_GET_APPID_REQ, &id.to_le_bytes()))
                    .collect();
                self.launch = Launch::Looking(there);
                asks
            }
            // Each window asked after has closed meanwhile.
            Launch::Looking(asked) if asked.is_empty() => vec![self.exec()],
            Launch::Looking(_) | Launch::Done => Vec::new(),
        }
    }

    /// The Client Execute PDU (2.2.2.3.1) for the program.
    fn exec(&mut self) -> Vec<u8> {
        self.launch = Launch::Done;
        self.asked = self.asked.saturating_add(1);
        self.starting = true;
        log::info!("[rail] asking the server for {:?}", self.program);
        exec_pdu(&self.program)
    }
}

fn exec_pdu(program: &Program) -> Vec<u8> {
    let name = utf16(&program.name);
    let arguments = utf16(&program.arguments);
    let flags = if arguments.is_empty() {
        0
    } else {
        TS_RAIL_EXEC_FLAG_EXPAND_ARGUMENTS
    };
    let mut body = Vec::with_capacity(8 + name.len() + arguments.len());
    // Flags, ExeOrFileLength, WorkingDirLength (none given: the program's own
    // choice), ArgumentsLen. `Program::new` holds both lengths to theirs.
    for field in [flags, length(&name), 0, length(&arguments)] {
        body.extend_from_slice(&field.to_le_bytes());
    }
    body.extend_from_slice(&name);
    body.extend_from_slice(&arguments);
    pdu(TS_RAIL_ORDER_EXEC, &body)
}

/// Client Activate PDU (2.2.2.6.1): the keyboard to `window`.
fn activate(window: u32) -> Vec<u8> {
    log::debug!("[rail] activating window 0x{window:x}");
    let mut body = window.to_le_bytes().to_vec();
    body.push(1);
    pdu(TS_RAIL_ORDER_ACTIVATE, &body)
}

/// Client System Command PDU (2.2.2.6.3).
fn system_command(window: u32, command: u16) -> Vec<u8> {
    log::debug!("[rail] system command 0x{command:04x} to window 0x{window:x}");
    let mut body = window.to_le_bytes().to_vec();
    body.extend_from_slice(&command.to_le_bytes());
    pdu(TS_RAIL_ORDER_SYSCOMMAND, &body)
}

/// A message under its TS_RAIL_PDU_HEADER (2.2.2.1).
fn pdu(order: u16, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&order.to_le_bytes());
    out.extend_from_slice(&length(body).saturating_add(4).to_le_bytes());
    out.extend_from_slice(body);
    out
}

/// A length for the wire. Every body built here is of fixed size or held to
/// its field's limit, far under 64 KiB.
fn length(bytes: &[u8]) -> u16 {
    u16::try_from(bytes.len()).unwrap_or(u16::MAX)
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// The UTF-16 text a field of `size` bytes holds, up to its NUL.
fn text_until_nul(field: &[u8], size: usize) -> String {
    let (pairs, _) = field.get(..size).unwrap_or(field).as_chunks::<2>();
    let units = pairs
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .take_while(|unit| *unit != 0);
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    let b = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let b = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

#[cfg(test)]
mod tests {
    use super::orders::{build_deleted, build_desktop, build_window};
    use super::*;
    use proptest::prelude::*;

    const LIST_BEGAN: Desktop = Desktop {
        unmonitored: false,
        hooked: true,
        list_began: true,
        list_completed: false,
    };
    const LIST_COMPLETED: Desktop = Desktop {
        unmonitored: false,
        hooked: false,
        list_began: false,
        list_completed: true,
    };
    /// The HandshakeEx PDU of Windows Server 2025 (measured 2026-12-28).
    const HANDSHAKE_EX: [u8; 12] = [0x13, 0, 0x0c, 0, 0, 0, 0, 0, 0x7e, 0, 0, 0];
    const EXEC_OK: [u8; 12] = [0x80, 0, 0x0c, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    /// Notepad's window as Windows names it: unowned, with a maximise box.
    fn notepad_window() -> Fields {
        Fields {
            owner: Some(0),
            style: Some((0x000F_0000, 0)),
            show: Some(SHOW_IN_PLACE),
            size: Some((946, 572)),
        }
    }

    fn shows(show: u8) -> Fields {
        Fields {
            show: Some(show),
            ..Fields::default()
        }
    }

    fn give(rail: &mut RailHandler, orders: &[Vec<u8>]) -> Vec<Vec<u8>> {
        rail.take_orders(u16::try_from(orders.len()).unwrap(), &orders.concat())
    }

    fn handler() -> RailHandler {
        RailHandler::new(Program::new("notepad", "").unwrap())
    }

    /// A session whose program has been asked for and started, its window
    /// `7` there and told to fill the desktop.
    fn running() -> RailHandler {
        let mut rail = handler();
        rail.process(&HANDSHAKE_EX);
        assert_eq!(give(&mut rail, &empty_list()).len(), 1);
        rail.process(&EXEC_OK);
        give(&mut rail, &[build_window(7, true, &notepad_window())]);
        give(&mut rail, &[build_window(7, false, &shows(3))]);
        rail.take_events();
        rail
    }

    fn empty_list() -> [Vec<u8>; 2] {
        [build_desktop(LIST_BEGAN), build_desktop(LIST_COMPLETED)]
    }

    fn order_of(message: &[u8]) -> u16 {
        u16_at(message, 0).unwrap()
    }

    /// 2.2.2.8.1: WindowId, ApplicationId.
    fn app_id(window: u32, id: &str) -> Vec<u8> {
        let mut body = window.to_le_bytes().to_vec();
        let mut field = utf16(id);
        field.resize(520, 0);
        body.extend(field);
        pdu(TS_RAIL_ORDER_GET_APPID_RESP, &body)
    }

    /// 2.2.2.8.2: WindowId, ApplicationId, ProcessId, ProcessImageName.
    fn app_id_ex(window: u32, image: &str) -> Vec<u8> {
        let mut body = window.to_le_bytes().to_vec();
        body.extend([0; 520 + 4]);
        let mut name = utf16(image);
        name.resize(520, 0);
        body.extend(name);
        pdu(TS_RAIL_ORDER_GET_APPID_RESP_EX, &body)
    }

    /// 4.5.3 and 4.5.6, the captures' own bytes.
    #[test]
    fn the_specifications_messages_are_built_as_captured() {
        assert_eq!(
            system_command(0x0002_0052, 0xF020),
            [0x04, 0x00, 0x0a, 0x00, 0x52, 0x00, 0x02, 0x00, 0x20, 0xf0]
        );
        assert_eq!(
            activate(0x0001_014E),
            [0x02, 0x00, 0x09, 0x00, 0x4e, 0x01, 0x01, 0x00, 0x01]
        );
        assert_eq!(
            pdu(TS_RAIL_ORDER_GET_APPID_REQ, &0x0002_0052_u32.to_le_bytes()),
            [0x0E, 0x00, 0x08, 0x00, 0x52, 0x00, 0x02, 0x00]
        );
    }

    /// 4.3.1's capture, less the working directory this client leaves out.
    #[test]
    fn the_program_is_asked_for_as_the_specification_captured_it() {
        let program = Program::new("iexplore", "www.bing.com").unwrap();
        let mut expected = vec![0x01, 0x00, 0x38, 0x00];
        expected.extend([0x08, 0x00, 0x14, 0x00, 0x00, 0x00, 0x18, 0x00]);
        expected.extend(utf16("||iexplore"));
        expected.extend(utf16("www.bing.com"));
        assert_eq!(exec_pdu(&program), expected);
        // No arguments: none to expand.
        let bare = exec_pdu(&Program::new("notepad", " ").unwrap());
        assert_eq!(bare[4..12], [0, 0, 18, 0, 0, 0, 0, 0]);
    }

    /// 4.3.2's capture: `||WrongApp`, not in the allow list.
    #[test]
    fn the_specifications_refusal_is_read() {
        let capture = [
            0x80, 0x00, 0x24, 0x00, 0x08, 0x00, 0x03, 0x00, 0x15, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x14, 0x00, 0x7c, 0x00, 0x7c, 0x00, 0x57, 0x00, 0x72, 0x00, 0x6f, 0x00, 0x6e, 0x00,
            0x67, 0x00, 0x41, 0x00, 0x70, 0x00, 0x70, 0x00,
        ];
        let mut rail = handler();
        rail.process(&HANDSHAKE_EX);
        give(&mut rail, &empty_list());
        assert!(rail.process(&capture).is_empty());
        assert_eq!(
            rail.take_events(),
            [ProgramEvent::Refused(ProgramRefusal::NotAllowed)]
        );
        // Nothing is asked for now, so a second result says nothing.
        rail.process(&capture);
        assert_eq!(rail.take_events(), []);
    }

    #[test]
    fn a_name_goes_as_the_servers_short_name_or_as_the_path_it_is() {
        let sent = |name| Program::new(name, "").unwrap().name;
        assert_eq!(sent(" notepad "), "||notepad");
        assert_eq!(sent("||notepad"), "||notepad");
        assert_eq!(sent("Word 2026"), "||Word 2026");
        assert_eq!(sent(r"C:\Windows\notepad.exe"), r"C:\Windows\notepad.exe");
        assert_eq!(Program::new(" ", ""), Err(BadProgram::NoName));
        assert_eq!(Program::new("||", ""), Err(BadProgram::NoName));
        assert_eq!(Program::new("a\0b", ""), Err(BadProgram::Nul));
        assert_eq!(Program::new("a", "b\0"), Err(BadProgram::Nul));
        assert!(Program::new(&"a".repeat(258), "").is_ok());
        assert_eq!(
            Program::new(&"a".repeat(259), ""),
            Err(BadProgram::LongName)
        );
        assert!(Program::new("a", &"b".repeat(8000)).is_ok());
        assert_eq!(
            Program::new("a", &"b".repeat(8001)),
            Err(BadProgram::LongArguments)
        );
    }

    #[test]
    fn a_programs_arguments_are_printed_by_their_length_alone() {
        let program = Program::new("winword", "salaries.docx").unwrap();
        let printed = format!("{program:?}");
        assert_eq!(
            printed,
            r#"Program { name: "||winword", arguments: 13 chars }"#
        );
    }

    #[test]
    fn a_fresh_session_is_asked_for_the_program_once_its_list_is_complete() {
        let mut rail = handler();
        // Nothing before the handshake, whatever comes.
        assert!(rail.start().is_empty());
        assert!(rail.process(&EXEC_OK).is_empty());
        let answers = rail.process(&HANDSHAKE_EX);
        assert_eq!(
            answers,
            [
                vec![0x05, 0, 8, 0, 0xB1, 0x1D, 0, 0],
                vec![0x0B, 0, 8, 0, 0, 4, 0, 0],
                vec![0x03, 0, 9, 0, 0x21, 0, 0, 0, 0],
            ]
        );
        assert!(give(&mut rail, &[build_desktop(LIST_BEGAN)]).is_empty());
        let asked = give(&mut rail, &[build_desktop(LIST_COMPLETED)]);
        assert_eq!(asked, [exec_pdu(&rail.program)]);
        assert_eq!(rail.take_events(), []);
        rail.process(&EXEC_OK);
        assert_eq!(
            rail.take_events(),
            [ProgramEvent::Started { already: false }]
        );
        // A later list, after a lock screen say, asks for nothing more.
        assert!(give(&mut rail, &empty_list()).is_empty());
    }

    /// The list may be complete before the handshake comes.
    #[test]
    fn the_handshake_asks_when_the_list_came_first() {
        let mut rail = handler();
        assert!(give(&mut rail, &empty_list()).is_empty());
        let answers = rail.process(&HANDSHAKE_EX);
        assert_eq!(answers.last(), Some(&exec_pdu(&rail.program)));
    }

    /// Asked for again, Windows 11 opened a second Notepad beside the one
    /// left running (measured 2026-12-28).
    #[test]
    fn a_program_left_running_is_not_asked_for_again() {
        let mut rail = handler();
        rail.process(&HANDSHAKE_EX);
        let asks = give(
            &mut rail,
            &[
                build_desktop(LIST_BEGAN),
                build_window(7, true, &notepad_window()),
                build_window(9, true, &notepad_window()),
                build_desktop(LIST_COMPLETED),
            ],
        );
        let of = |order| asks.iter().filter(|m| order_of(m) == order).count();
        assert_eq!(of(TS_RAIL_ORDER_GET_APPID_REQ), 2);
        assert_eq!(of(TS_RAIL_ORDER_EXEC), 0);
        assert!(rail
            .process(&app_id_ex(7, r"C:\Windows\explorer.exe"))
            .is_empty());
        assert!(rail
            .process(&app_id_ex(9, r"C:\Windows\System32\NOTEPAD.EXE"))
            .is_empty());
        assert_eq!(
            rail.take_events(),
            [ProgramEvent::Shown, ProgramEvent::Started { already: true }]
        );
    }

    /// A window's application id names its program: a path to the file,
    /// which Windows makes for a program that gives none, or an id of the
    /// maker's own with the name in it. The first is 4.5.7's capture, the
    /// second Windows 11's Notepad.
    #[test]
    fn an_application_id_names_its_program() {
        let is = |name: &str, id: &str| Program::new(name, "").unwrap().is_named_by(id);
        for (name, id) in [
            ("notepad", "microsoft.windows.notepad"),
            ("notepad", "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"),
            (
                "notepad",
                r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\notepad.exe",
            ),
            ("Notepad", r"C:\Windows\System32\NOTEPAD.EXE"),
            (
                r"C:\Windows\System32\notepad.exe",
                "microsoft.windows.notepad",
            ),
            ("winword", "Microsoft.Office.WINWORD.EXE.15"),
            ("node.js", r"C:\Tools\node.js.exe"),
        ] {
            assert!(is(name, id), "{name}: {id}");
        }
        for (name, id) in [
            ("notepad", ""),
            ("notepad", "Microsoft.Windows.Explorer"),
            ("notepad", r"C:\notepad\other.exe"),
            ("note", "microsoft.windows.notepad"),
            ("Word 2026", "Microsoft.Office.WINWORD.EXE.15"),
        ] {
            assert!(!is(name, id), "{name}: {id}");
        }
    }

    #[test]
    fn a_program_left_running_is_known_by_its_application_id() {
        let mut rail = handler();
        rail.process(&HANDSHAKE_EX);
        give(
            &mut rail,
            &[
                build_desktop(LIST_BEGAN),
                build_window(7, true, &notepad_window()),
                build_desktop(LIST_COMPLETED),
            ],
        );
        assert!(rail
            .process(&app_id(7, "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"))
            .is_empty());
        assert_eq!(
            rail.take_events(),
            [ProgramEvent::Shown, ProgramEvent::Started { already: true }]
        );
    }

    #[test]
    fn another_program_left_running_does_not_stand_for_this_one() {
        let left_running = || {
            let mut rail = handler();
            rail.process(&HANDSHAKE_EX);
            give(
                &mut rail,
                &[
                    build_desktop(LIST_BEGAN),
                    build_window(7, true, &notepad_window()),
                    build_desktop(LIST_COMPLETED),
                ],
            );
            rail
        };
        let mut rail = left_running();
        let asked = rail.process(&app_id_ex(7, "excel.exe"));
        assert_eq!(asked, [exec_pdu(&rail.program)]);
        // Nor does an answer that names no process, an older server's.
        let mut rail = left_running();
        let short = pdu(TS_RAIL_ORDER_GET_APPID_RESP, &[7, 0, 0, 0]);
        assert_eq!(rail.process(&short), [exec_pdu(&rail.program)]);
        // Nor one that closes before its answer.
        let mut rail = left_running();
        assert_eq!(
            give(&mut rail, &[build_deleted(7)]),
            [exec_pdu(&rail.program)]
        );
        // Nor a server that never answers, once the frontend has waited.
        let mut rail = left_running();
        assert_eq!(rail.start(), [exec_pdu(&rail.program)]);
        assert!(rail.process(&app_id_ex(7, "excel.exe")).is_empty());
    }

    #[test]
    fn a_window_fills_the_desktop_once_and_then_does_as_the_person_says() {
        let mut rail = handler();
        rail.process(&HANDSHAKE_EX);
        give(&mut rail, &empty_list());
        let sent = give(&mut rail, &[build_window(7, true, &notepad_window())]);
        assert_eq!(sent, [system_command(7, SC_MAXIMIZE), activate(7)]);
        assert_eq!(rail.take_events(), [ProgramEvent::Shown]);
        assert!(give(&mut rail, &[build_window(7, false, &shows(3))]).is_empty());
        // The person's own press on its middle button.
        assert!(give(&mut rail, &[build_window(7, false, &shows(5))]).is_empty());
    }

    #[test]
    fn a_window_with_no_maximise_box_and_one_that_is_no_programs_are_left_alone() {
        let mut rail = handler();
        rail.process(&HANDSHAKE_EX);
        give(&mut rail, &empty_list());
        // Character Map's, as Windows 11 names it.
        let fixed = Fields {
            style: Some((0x800A_0000, 0)),
            size: Some((477, 430)),
            ..notepad_window()
        };
        assert_eq!(
            give(&mut rail, &[build_window(7, true, &fixed)]),
            [activate(7)]
        );
        assert_eq!(rail.take_events(), [ProgramEvent::Shown]);
        // A menu of its, the server's own empty and hidden windows, and a
        // tool window: none is a window of a program's own.
        let others = [
            Fields {
                owner: Some(7),
                style: Some((0x8000_0000, 0x88)),
                ..notepad_window()
            },
            Fields {
                size: Some((0, 0)),
                ..notepad_window()
            },
            Fields {
                show: Some(SHOW_HIDDEN),
                ..notepad_window()
            },
            Fields {
                style: Some((0x000F_0000, WS_EX_TOOLWINDOW)),
                ..notepad_window()
            },
        ];
        for (n, fields) in others.iter().enumerate() {
            let id = 100 + u32::try_from(n).unwrap();
            assert!(give(&mut rail, &[build_window(id, true, fields)]).is_empty());
        }
        give(&mut rail, &[build_deleted(7)]);
        assert_eq!(rail.take_events(), [ProgramEvent::Closed]);
    }

    /// There is no taskbar to bring a window back from.
    /// The keyboard goes to the window that comes after the program was
    /// asked for, and to one that comes where no other is, its splash
    /// window gone. Any other is the server's to give it to.
    #[test]
    fn the_programs_window_gets_the_keyboard() {
        let mut rail = running();
        let second = give(&mut rail, &[build_window(8, true, &notepad_window())]);
        assert_eq!(second, [system_command(8, SC_MAXIMIZE)]);
        give(&mut rail, &[build_deleted(7), build_deleted(8)]);
        let alone = give(&mut rail, &[build_window(9, true, &notepad_window())]);
        assert_eq!(alone, [system_command(9, SC_MAXIMIZE), activate(9)]);
        rail.start();
        let asked_for = give(&mut rail, &[build_window(10, true, &notepad_window())]);
        assert_eq!(asked_for, [system_command(10, SC_MAXIMIZE), activate(10)]);
        // One there from the start is in front already, or is not the one
        // that was.
        let mut rail = handler();
        rail.process(&HANDSHAKE_EX);
        let listed = give(
            &mut rail,
            &[
                build_desktop(LIST_BEGAN),
                build_window(7, true, &notepad_window()),
                build_desktop(LIST_COMPLETED),
            ],
        );
        assert!(!listed.contains(&activate(7)));
    }

    #[test]
    fn a_minimised_program_comes_back() {
        let mut rail = running();
        let sent = give(&mut rail, &[build_window(7, false, &shows(SHOW_MINIMIZED))]);
        assert_eq!(sent, [system_command(7, SC_RESTORE)]);
        // Asked once, not at every order until it is back: Windows 10 says
        // twice that it is minimised, and asked twice it came back smaller
        // than the desktop. Then given the keyboard, which Windows Server
        // 2025 left with nothing (both measured 2026-12-28).
        assert!(give(&mut rail, &[build_desktop(Desktop::default())]).is_empty());
        let second = build_window(7, false, &shows(SHOW_MINIMIZED));
        assert!(give(&mut rail, &[second]).is_empty());
        assert_eq!(
            give(&mut rail, &[build_window(7, false, &shows(3))]),
            [activate(7)]
        );
        assert!(give(&mut rail, &[build_window(7, false, &shows(5))]).is_empty());
        let again = give(&mut rail, &[build_window(7, false, &shows(SHOW_MINIMIZED))]);
        assert_eq!(again, [system_command(7, SC_RESTORE)]);
        assert_eq!(rail.take_events(), []);
    }

    #[test]
    fn minimising_goes_round_a_programs_windows() {
        let mut rail = running();
        give(&mut rail, &[build_window(8, true, &notepad_window())]);
        give(&mut rail, &[build_window(8, false, &shows(3))]);
        // The other one is under it, so nothing is asked.
        assert!(give(&mut rail, &[build_window(8, false, &shows(SHOW_MINIMIZED))]).is_empty());
        let sent = give(&mut rail, &[build_window(7, false, &shows(SHOW_MINIMIZED))]);
        assert_eq!(sent, [system_command(8, SC_RESTORE)]);
        let back = give(&mut rail, &[build_window(8, false, &shows(3))]);
        assert_eq!(back, [activate(8)]);
        let sent = give(&mut rail, &[build_window(8, false, &shows(SHOW_MINIMIZED))]);
        assert_eq!(sent, [system_command(7, SC_RESTORE)]);
        // The one asked back closes instead: the other is.
        assert_eq!(
            give(&mut rail, &[build_deleted(7)]),
            [system_command(8, SC_RESTORE)]
        );
    }

    #[test]
    fn the_last_window_closing_is_said_and_the_program_can_be_asked_for_again() {
        let mut rail = running();
        assert!(give(&mut rail, &[build_deleted(7)]).is_empty());
        assert_eq!(rail.take_events(), [ProgramEvent::Closed]);
        assert_eq!(rail.start(), [exec_pdu(&rail.program)]);
        rail.process(&EXEC_OK);
        let sent = give(&mut rail, &[build_window(8, true, &notepad_window())]);
        // Windows Server 2025 left the keyboard with nothing here
        // (measured 2026-12-28).
        assert_eq!(sent, [system_command(8, SC_MAXIMIZE), activate(8)]);
        assert_eq!(
            rail.take_events(),
            [
                ProgramEvent::Started { already: false },
                ProgramEvent::Shown
            ]
        );
    }

    /// 2.2.1.3.3.2.1: a window the new list does not name is gone, and
    /// nothing is said of the time between.
    #[test]
    fn a_list_started_over_leaves_the_windows_it_names() {
        let mut rail = running();
        let unmonitored = Desktop {
            unmonitored: true,
            ..Desktop::default()
        };
        give(&mut rail, &[build_desktop(unmonitored)]);
        give(&mut rail, &[build_desktop(LIST_BEGAN)]);
        give(&mut rail, &[build_window(7, true, &shows(3))]);
        give(&mut rail, &[build_desktop(LIST_COMPLETED)]);
        assert_eq!(rail.take_events(), []);
        give(&mut rail, &empty_list());
        assert_eq!(rail.take_events(), [ProgramEvent::Closed]);
    }

    #[test]
    fn a_server_that_names_windows_without_end_is_followed_to_the_limit() {
        crate::test_log::install();
        let mut rail = running();
        for id in 0..2 * u32::try_from(MAX_WINDOWS).unwrap() {
            let fixed = Fields {
                style: Some((0, 0)),
                ..notepad_window()
            };
            give(&mut rail, &[build_window(1000 + id, true, &fixed)]);
        }
        assert_eq!(rail.windows.len(), MAX_WINDOWS);
    }

    #[test]
    fn a_server_that_never_says_whose_a_window_is_gets_three_seconds() {
        let mut rail = handler();
        rail.process(&HANDSHAKE_EX);
        let at = |s| Some(Duration::from_secs(s));
        assert!(rail.tick(at(1)).is_empty());
        give(
            &mut rail,
            &[
                build_desktop(LIST_BEGAN),
                build_window(7, true, &notepad_window()),
                build_desktop(LIST_COMPLETED),
            ],
        );
        assert!(rail.tick(None).is_empty());
        assert!(rail.tick(at(10)).is_empty());
        assert!(rail.tick(at(12)).is_empty());
        assert_eq!(rail.tick(at(13)), [exec_pdu(&rail.program)]);
        assert!(rail.tick(at(20)).is_empty());
    }

    /// A lock screen's desktop is not the program's: what goes there is not
    /// the program closing.
    #[test]
    fn nothing_is_judged_while_the_server_watches_no_desktop() {
        let mut rail = running();
        let unmonitored = Desktop {
            unmonitored: true,
            ..Desktop::default()
        };
        give(&mut rail, &[build_desktop(unmonitored), build_deleted(7)]);
        assert_eq!(rail.take_events(), []);
        give(
            &mut rail,
            &[
                build_desktop(LIST_BEGAN),
                build_window(7, true, &notepad_window()),
                build_desktop(LIST_COMPLETED),
            ],
        );
        assert_eq!(rail.take_events(), []);
    }

    /// The titles of windows and the arguments are the person's.
    #[test]
    fn no_line_carries_a_title_or_an_argument() {
        crate::test_log::install();
        let mut rail = RailHandler::new(Program::new("winword", "salaries.docx").unwrap());
        rail.process(&HANDSHAKE_EX);
        give(&mut rail, &empty_list());
        // A window named by its title alone, with 2.2.1.2.1's string.
        let title = utf16("salaries.docx - Word");
        let mut order = vec![0x2E, 0, 0, 0x04, 0, 0, 0x11, 7, 0, 0, 0];
        order.extend(length(&title).to_le_bytes());
        order.extend(title);
        let size = length(&order).to_le_bytes();
        order[1..3].copy_from_slice(&size);
        rail.take_orders(1, &order);
        rail.process(&[0x80, 0, 0x0c, 0, 0, 0, 3, 0, 0x15, 0, 0, 0]);
        let said: String = crate::test_log::records()
            .into_iter()
            .map(|(_, text)| text + "\n")
            .collect();
        assert!(said.contains("winword"), "the capture is live: {said}");
        for form in crate::testing::marker_forms("salaries") {
            assert!(!said.contains(&form), "{form} in {said}");
        }
    }

    proptest! {
        #[test]
        fn arbitrary_messages_and_orders_never_panic(
            steps in proptest::collection::vec(
                (any::<bool>(), any::<u16>(), proptest::collection::vec(any::<u8>(), 0..64)),
                0..24,
            ),
        ) {
            let mut rail = handler();
            rail.process(&HANDSHAKE_EX);
            for (order, number, bytes) in steps {
                if order {
                    rail.take_orders(number, &bytes);
                } else {
                    rail.process(&bytes);
                }
            }
        }

        /// Whatever the windows do, the events alternate and end as the
        /// windows are.
        #[test]
        fn shown_and_closed_take_turns(
            steps in proptest::collection::vec((0u32..4, 0u8..4), 0..40),
        ) {
            let mut rail = handler();
            rail.process(&HANDSHAKE_EX);
            give(&mut rail, &empty_list());
            let mut shown = false;
            for (id, what) in steps {
                let order = match what {
                    0 => build_deleted(id),
                    1 => build_window(id, true, &notepad_window()),
                    2 => build_window(id, false, &shows(SHOW_MINIMIZED)),
                    _ => build_window(id, false, &shows(3)),
                };
                give(&mut rail, &[order]);
                for event in rail.take_events() {
                    prop_assert_eq!(event == ProgramEvent::Shown, !shown);
                    shown = !shown;
                }
                prop_assert_eq!(shown, rail.windows.values().any(Window::is_programs));
            }
        }
    }
}
