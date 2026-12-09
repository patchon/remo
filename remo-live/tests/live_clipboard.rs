//! Clipboard sharing against a real server, which no other test in the tree
//! does: `make check` proves the clipboard against core's scripted server,
//! and only gnome-remote-desktop says whether grd, mutter and the
//! applications in the session take what this client sends and give back
//! what it expects. This is the "make live_clipboard" check of
//! docs/design/2026-09-28-clipboard.md ("Desk checks", "Automated, headless
//! on testhost"), built from spike A's two harnesses against the API the clipboard has
//! now: the harness's `connect` logs in, with the clipboard on, images asked for as
//! the browser asks for them and its clock lent, and the harness drives
//! `RdpSession` itself. Checks 12 and 13 are the image design's
//! (docs/design/2026-10-17-clipboard-images.md, "Desk checks").
//!
//! Ignored, so `make check` compiles it and never runs it: it needs the
//! server and a test account, it logs that account in and out, and it types
//! into the session. Run it only while the account has no session
//! (`loginctl list-users`; it refuses otherwise), with GNOME Software's
//! update check off for the account (spike A's near miss: a polkit dialog
//! took a paste), and with:
//!
//! - the variables for the system credential and the certificate
//!   (`RDP_HOST`, `RDP_PORT`, `RDP_USER`, `RDP_PASSWORD`, `RDP_SERVER_PIN`),
//!   as `make live_login` takes them; the clipboard settings are the
//!   harness's own;
//! - `RDP_TEST_USER` and `RDP_TEST_PASSWORD`, the OS account the greeter
//!   logs in (testhost's `.env`); the password is typed from the variable and
//!   never printed;
//! - `LIVE_CLIPBOARD_NOT_LISTED=X,Y`, where the greeter's "Not listed?"
//!   button is on the desktop `RDP_WINDOW_SIZE` asks for (1280x800 unless it
//!   says otherwise), which no test here can know, and
//!   `LIVE_CLIPBOARD_NOT_LISTED_AGAIN=X,Y` where it is at check 7's second
//!   greeter, when the account's first login moved it (the same otherwise).
//!   The browser client logged in at the same size shows where it is. The
//!   harness decodes no video, so it takes no screenshots: the checks read
//!   their results back through the clipboard, never off the screen.
//!
//! It runs every check of the design's list in one session of the test
//! account, in an order that keeps each one's clipboard its own, reports
//! each as passed, failed or skipped, and fails if one failed. What it cannot
//! set up it names and skips: checks 8, 12 and 13 need `wl-copy` and
//! `wl-paste` (Fedora's `wl-clipboard`) on the host, 12 and 13 the
//! `fedora-logos` PNG they copy, and check 9 needs the system journal
//! readable. At the greeter nothing is ever submitted after a paste: the
//! field is cleared before the account's name is typed into it. The session
//! is logged out at the end through `gnome-session-quit` typed in a
//! terminal, and the run checks that it went. A run that stops after the
//! login, its connection lost or a step it could not take, has no session
//! left to type into and says so: log the account out by hand then
//! (`loginctl terminate-user`).
//!
//! The run installs the process's logger, at `trace` whatever `RUST_LOG`
//! says, so that check 10 sees every record the binary's log would hold,
//! behind the same cap on libraries (`remo_log::install`); what reaches
//! stderr still follows `RUST_LOG`. The capture keeps the `[cliprdr]` lines
//! the checks read, a count of the `[TPKT]` dumps, and every record that
//! holds a form of one of the run's markers, and nothing else.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use log::{LevelFilter, Log, Metadata, Record};
use remo_core::client::{RdpEvent, RdpSession};
use remo_core::testing::marker_forms;
use remo_core::{
    unicode_text_len, ClipboardControls, ClipboardDirection, ClipboardEvent, ClipboardImage,
    ClipboardImageOffer, ClipboardOffer, ClipboardText, NotCopied, ServerRedirection,
    CONNECT_TIMEOUT, KBDFLAGS_EXTENDED,
};
use remo_live::{connect, LiveConfig, NativeTransport};
use std::collections::VecDeque;
use std::hash::{BuildHasher, RandomState};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Session = RdpSession<NativeTransport>;

/// The largest text the check's session takes either way
/// (`LoginOptions::clipboard_text_limit`): a megabyte, what every session
/// took when the check's sizes were chosen and run against
/// gnome-remote-desktop, where a login unless it says otherwise now has
/// 2 MiB.
const TEXT_LIMIT: usize = 1 << 20;

/// How long the whole run may take: two logins through the greeter, a
/// 1.6 MB copy and the waits between the checks.
const DEADLINE: Duration = Duration::from_secs(15 * 60);

// Set 1 scancodes (MS-RDPBCGR 2.2.8.1.1.3.1.1.1) the harness presses; `x` is
// an E0 key, sent with KBDFLAGS_EXTENDED.
const CTRL: u8 = 0x1D;
const SHIFT: u8 = 0x2A;
const KEY_A: u8 = 0x1E;
const KEY_C: u8 = 0x2E;
const KEY_N: u8 = 0x31;
const KEY_V: u8 = 0x2F;
const ENTER: u8 = 0x1C;
const ESCAPE: u8 = 0x01;

/// The log-out typed into the session's terminal. `--force`, because Text
/// Editor holds the checks' unsaved documents, and without it GNOME shows
/// its dialog and logs out only after 60 s (the run of 2026-10-01).
const LOG_OUT: &str = "gnome-session-quit --logout --no-prompt --force";
const BACKSPACE: u8 = 0x0E;
const X_DELETE: u8 = 0x53;
const X_SUPER: u8 = 0x5B;
/// Right Alt, AltGr on the Swedish layout: an E0 key.
const X_ALTGR: u8 = 0x38;

/// The picture checks 12 and 13 copy each way: a PNG of `fedora-logos`, so
/// on the server, and read here too, since the harness runs on that host
/// (docs/design/2026-10-17-clipboard-images.md, "Desk checks").
const IMAGE_FIXTURE: &str = "/usr/share/icons/hicolor/48x48/apps/fedora-logo-icon.png";

/// Check 13's read-back, typed in the session's terminal: the types the
/// session's clipboard lists for our offer, then the SHA-256 of what it
/// gives for `image/png`, both copied as one text while the image is still
/// what the clipboard holds.
const IMAGE_READ_BACK: &str =
    "(wl-paste --list-types; wl-paste --type image/png | sha256sum) | wl-copy";

// ---- the run's log -----------------------------------------------------------

/// What the run's log held that the checks read.
struct Seen {
    /// Every form of every marker, by the marker's name, registered before
    /// the marker is used anywhere.
    needles: Vec<(String, String)>,
    /// Every `[cliprdr]` record, as `LEVEL target: message`.
    cliprdr: Vec<String>,
    /// How many `[TPKT]` dumps there were: the transport's trace, which is
    /// what would print a channel's bytes.
    tpkt: usize,
    /// A record that held a marker's form: its level and target, the
    /// marker's name and the form. Never the record itself.
    hits: Vec<String>,
}

static SEEN: Mutex<Seen> = Mutex::new(Seen {
    needles: Vec::new(),
    cliprdr: Vec::new(),
    tpkt: 0,
    hits: Vec::new(),
});

fn seen<T>(read: impl FnOnce(&Seen) -> T) -> T {
    read(&SEEN.lock().expect("the capture's lock"))
}

/// The `[cliprdr]` records that contain `needle`.
fn cliprdr_lines(needle: &str) -> usize {
    cliprdr_lines_since(0, needle)
}

/// The `[cliprdr]` records from the `mark`th on that contain `needle`.
fn cliprdr_lines_since(mark: usize, needle: &str) -> usize {
    seen(|s| {
        s.cliprdr
            .iter()
            .skip(mark)
            .filter(|l| l.contains(needle))
            .count()
    })
}

/// The handler's line at every Monitor Ready: the channel is ready.
fn inits() -> usize {
    cliprdr_lines("[cliprdr] ready:")
}

/// The capture, in front of the logger the binary would have.
struct Tee<L> {
    inner: L,
}

impl<L: Log> Log for Tee<L> {
    fn enabled(&self, _: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        let line = format!("{} {}: {}", record.level(), record.target(), record.args());
        if let Ok(mut seen) = SEEN.lock() {
            if line.contains("[cliprdr]") {
                seen.cliprdr.push(line.clone());
            }
            if line.contains("[TPKT]") {
                seen.tpkt += 1;
            }
            let hits: Vec<String> = seen
                .needles
                .iter()
                .filter(|(_, form)| line.contains(form.as_str()))
                .map(|(name, form)| {
                    format!(
                        "{} {}: the {name} marker as {form:?}",
                        record.level(),
                        record.target()
                    )
                })
                .collect();
            seen.hits.extend(hits);
        }
        if self.inner.enabled(record.metadata()) {
            self.inner.log(record);
        }
    }

    fn flush(&self) {
        self.inner.flush();
    }
}

// ---- the run's texts ---------------------------------------------------------

/// Every text the run offers or expects back, each starting with a token
/// drawn for the run and a tag of its own, so that the first eight bytes a
/// dump would print are this marker's and no other text's.
struct Markers {
    greeter: String,
    small: String,
    large: String,
    past_cap: String,
    twice: String,
    next: String,
    controls: String,
    intent: String,
    session: String,
}

impl Markers {
    fn new() -> Self {
        let token = run_token();
        let lines = |tag: &str, bytes: usize| {
            let mut text = format!("{token}{tag}");
            let mut n = 0;
            while text.len() < bytes {
                n += 1;
                text.push_str(&format!("\nline {n:05} åäö 🦀 of the {tag} marker"));
            }
            text
        };
        // The one character past the cap: every character here is one
        // UTF-16 unit, so the text's size on the wire is 2 × (length + 1).
        let past_cap_len = TEXT_LIMIT / 2;
        let mut past_cap = format!("{token}pc");
        past_cap.extend(std::iter::repeat_n('x', past_cap_len - past_cap.len()));
        // 400,000 characters, 800 kB on the wire: pasted twice and copied
        // back as one text it is 1.6 MB, past the cap.
        // All ASCII, so its length in bytes is its length in characters.
        let mut twice = format!("{token}tw");
        while twice.len() < 400_000 - 64 {
            twice.push_str("\n0123456789 abcdefghijklmnopqrstuvwxyz 0123456789");
        }
        let pad = 400_000 - twice.len();
        twice.extend(std::iter::repeat_n('.', pad));
        Markers {
            greeter: format!("{token}gr greeter åäö 🦀"),
            small: lines("sm", 5_000),
            large: lines("lg", 100_000),
            past_cap,
            twice,
            next: format!("{token}nx the copy after the cap"),
            controls: format!(
                "{token}cc part1 \u{1b}[201~ part2 \u{3} part3 \u{9b} part4 \u{7f} part5 \t \
                 part6 \u{202e} part7 \u{2067} part8"
            ),
            intent: format!("{token}in"),
            session: format!("{token}ss the session's own copy"),
        }
    }

    fn all(&self) -> [(&'static str, &str); 9] {
        [
            ("greeter", &self.greeter),
            ("5 kB", &self.small),
            ("100 kB", &self.large),
            ("past the cap", &self.past_cap),
            ("400,000-character", &self.twice),
            ("next", &self.next),
            ("control", &self.controls),
            ("copy intent", &self.intent),
            ("session", &self.session),
        ]
    }
}

/// Six lowercase letters drawn for the run from the standard library's
/// random hash keys, as the crate has no random number generator.
fn run_token() -> String {
    let seed = RandomState::new().hash_one(SystemTime::now());
    (0..6)
        .map(|i| char::from(b'a' + ((seed >> (i * 8)) % 26) as u8))
        .collect()
}

/// `text` as core hands it on under `mode`: without the C0 controls but TAB
/// and LF, DEL and the C1 controls, and under `strip-bidi` the embeddings,
/// overrides and isolates too. Written out here from the ranges, as the
/// design asks, rather than by core's function.
fn cleaned(text: &str, mode: ClipboardControls) -> String {
    let control = |c: char| {
        let u = u32::from(c);
        (u <= 0x1F && c != '\t' && c != '\n') || (0x7F..=0x9F).contains(&u)
    };
    let bidi = |c: char| {
        let u = u32::from(c);
        (0x202A..=0x202E).contains(&u) || (0x2066..=0x2069).contains(&u)
    };
    text.chars()
        .filter(|&c| match mode {
            ClipboardControls::Keep => true,
            ClipboardControls::StripBidi => !control(c) && !bidi(c),
            _ => !control(c),
        })
        .collect()
}

/// The characters of the control marker that a paste into Text Editor may
/// not keep: whether it does is not measured (the design's check 11).
const SPECIALS: [char; 7] = [
    '\u{1b}', '\u{3}', '\u{9b}', '\u{7f}', '\t', '\u{202e}', '\u{2067}',
];

/// Whether `got` is `want`, or `want` without some of [`SPECIALS`], which
/// are then named: the check compares what is left.
fn compare_controls(got: &str, want: &str) -> Result<String, String> {
    if got == want {
        return Ok("equal".into());
    }
    let dropped: Vec<char> = SPECIALS
        .iter()
        .copied()
        .filter(|&c| want.contains(c) && !got.contains(c))
        .collect();
    let rest: String = want.chars().filter(|c| !dropped.contains(c)).collect();
    let names = dropped
        .iter()
        .map(|c| format!("U+{:04X}", u32::from(*c)))
        .collect::<Vec<_>>()
        .join(", ");
    if !dropped.is_empty() && got == rest {
        Ok(format!(
            "equal once {names} are taken out, which Text Editor did not keep on the paste: \
             that case moves to the desk"
        ))
    } else {
        Err(format!(
            "{} characters where {} were expected; missing {}",
            got.chars().count(),
            want.chars().count(),
            if names.is_empty() {
                "none of the controls"
            } else {
                &names
            }
        ))
    }
}

// ---- the report --------------------------------------------------------------

enum Outcome {
    Pass(String),
    Fail(String),
    Skip(String),
}

#[derive(Default)]
struct Report(Vec<(String, Outcome)>);

impl Report {
    fn record(&mut self, check: &str, outcome: Outcome) {
        let (word, why) = match &outcome {
            Outcome::Pass(why) => ("passed", why),
            Outcome::Fail(why) => ("FAILED", why),
            Outcome::Skip(why) => ("skipped", why),
        };
        eprintln!("[live-clipboard] check {check}: {word}: {why}");
        self.0.push((check.to_string(), outcome));
    }

    fn check(&mut self, check: &str, passed: bool, why: String) {
        self.record(
            check,
            if passed {
                Outcome::Pass(why)
            } else {
                Outcome::Fail(why)
            },
        );
    }

    fn failures(&self) -> Vec<String> {
        self.0
            .iter()
            .filter_map(|(check, outcome)| match outcome {
                Outcome::Fail(why) => Some(format!("{check}: {why}")),
                _ => None,
            })
            .collect()
    }
}

// ---- the session -------------------------------------------------------------

/// The session the checks drive, following every Server Redirection itself,
/// and every clipboard event it delivered, in order, until a check takes it.
struct Harness {
    config: LiveConfig,
    /// The connection the checks drive: `None` only inside
    /// [`Harness::connect`], between closing one connection and logging in
    /// the next, and a login that fails ends the run.
    session: Option<Session>,
    hop: usize,
    redirects: usize,
    clipboard: VecDeque<ClipboardEvent>,
    /// Every clipboard event the current connection has delivered, from
    /// its login on, whatever a check has taken from `clipboard` since.
    this_connection: Vec<ClipboardEvent>,
    /// How many `[cliprdr]` records there were when the current
    /// connection's login began, for [`cliprdr_lines_since`].
    login_mark: usize,
    /// Whether the terminal has the keys, as far as [`Harness::open`] set
    /// it: an Esc into it is readline's Meta prefix, which would turn the
    /// next command's first letter into a Meta chord.
    in_terminal: bool,
}

async fn login(
    config: &LiveConfig,
    redirect: Option<&ServerRedirection>,
    hop: usize,
) -> Result<Session, String> {
    eprintln!("[live-clipboard] hop {hop}: connecting");
    let session = connect(config, redirect, CONNECT_TIMEOUT)
        .await
        .map_err(|e| format!("the login at hop {hop} failed: {e}"))?;
    eprintln!("[live-clipboard] hop {hop}: logged in");
    Ok(session)
}

/// Whether a check reads `event`, and so whether it is queued where a check
/// takes what a copy brought. What a server list holds, the answer to an
/// offer, an offer a restarted server clipboard dropped (Monitor Ready
/// again, MS-RDPECLIP 2.2.2.2; Q2-10 of
/// docs/audit/2026-11-06-release-review/) and the clipboard's start (the
/// first Monitor Ready) say nothing a check reads (the
/// page's summary, its drop and its send are theirs,
/// docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md), and a
/// list's kinds come before what its fetch brings, so queued they would
/// stand where a check takes a text.
fn a_check_reads(event: &ClipboardEvent) -> bool {
    !matches!(
        event,
        ClipboardEvent::RemoteList { .. }
            | ClipboardEvent::OfferAnswered { .. }
            | ClipboardEvent::OfferDropped
            | ClipboardEvent::Started
    )
}

impl Harness {
    async fn start(config: LiveConfig) -> Result<Self, String> {
        let session = login(&config, None, 0).await?;
        Ok(Harness {
            config,
            session: Some(session),
            hop: 0,
            redirects: 0,
            clipboard: VecDeque::new(),
            this_connection: Vec::new(),
            login_mark: 0,
            in_terminal: false,
        })
    }

    fn session(&mut self) -> &mut Session {
        self.session
            .as_mut()
            .expect("a connection, since a login that fails ends the run")
    }

    /// Close the connection there is, then log in, from the start with no
    /// `redirect`: the old one goes before the new one opens, as spike A
    /// did, so grd never holds two of this run's
    /// connections at once. Core has no public disconnect, so the close is
    /// dropping the session, whose TCP connection closes with it.
    async fn connect(&mut self, redirect: Option<&ServerRedirection>) -> Result<(), String> {
        drop(self.session.take());
        self.this_connection.clear();
        self.login_mark = seen(|s| s.cliprdr.len());
        self.session = Some(login(&self.config, redirect, self.hop).await?);
        Ok(())
    }

    /// Disconnect, which leaves the session running on the server, and log
    /// in from the start again: check 7's "after disconnecting". Spike A
    /// sent a Disconnect Provider Ultimatum here; this run can only close
    /// the TCP connection, and waits a moment after it so that grd has
    /// seen the close before the next connection arrives.
    async fn reconnect(&mut self) -> Result<(), String> {
        drop(self.session.take());
        tokio::time::sleep(Duration::from_secs(1)).await;
        self.hop = 0;
        self.connect(None).await
    }

    /// Read what the server sends for `dur`.
    async fn pump(&mut self, dur: Duration) -> Result<(), String> {
        let until = Instant::now() + dur;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            let event = match tokio::time::timeout(left, self.session().recv_event()).await {
                Err(_) => return Ok(()),
                Ok(Err(e)) => return Err(format!("the session at hop {} ended: {e}", self.hop)),
                Ok(Ok(event)) => event,
            };
            match event {
                RdpEvent::Redirect(r) => {
                    eprintln!("[live-clipboard] hop {}: redirected", self.hop);
                    self.hop += 1;
                    self.redirects += 1;
                    self.connect(Some(&r)).await?;
                }
                // Said, not fatal. Core reserves this and never returns it
                // today (CH-53): grd's handover is a Redirect (CH-66), and a
                // connection that ends is the read's error above.
                RdpEvent::Deactivated => {
                    eprintln!("[live-clipboard] hop {}: deactivated", self.hop);
                }
                RdpEvent::Clipboard(event) if a_check_reads(&event) => {
                    self.this_connection.push(event.clone());
                    self.clipboard.push_back(event);
                }
                _ => {}
            }
        }
    }

    /// Read until `done` holds, for at most `within`.
    async fn pump_until(
        &mut self,
        within: Duration,
        done: impl Fn(&Harness) -> bool,
    ) -> Result<bool, String> {
        let until = Instant::now() + within;
        while !done(self) {
            if Instant::now() >= until {
                return Ok(false);
            }
            self.pump(Duration::from_millis(100)).await?;
        }
        Ok(true)
    }

    /// The next clipboard event, waiting at most `within` for one.
    async fn next_clipboard(&mut self, within: Duration) -> Result<Option<ClipboardEvent>, String> {
        let until = Instant::now() + within;
        loop {
            if let Some(event) = self.clipboard.pop_front() {
                return Ok(Some(event));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            self.pump(left.min(Duration::from_millis(50))).await?;
        }
    }

    async fn key(&mut self, flags: u16, scancode: u8, down: bool) -> Result<(), String> {
        let sent = if down {
            self.session().send_key_down(flags, scancode).await
        } else {
            self.session().send_key_up(flags, scancode).await
        };
        sent.map_err(|e| format!("a key could not be sent: {e}"))
    }

    /// Press `keys` in order and release them in reverse.
    async fn chord(&mut self, keys: &[(u16, u8)]) -> Result<(), String> {
        for &(flags, scancode) in keys {
            self.key(flags, scancode, true).await?;
        }
        for &(flags, scancode) in keys.iter().rev() {
            self.key(flags, scancode, false).await?;
        }
        self.pump(Duration::from_millis(100)).await
    }

    async fn tap(&mut self, flags: u16, scancode: u8) -> Result<(), String> {
        self.chord(&[(flags, scancode)]).await
    }

    async fn ctrl(&mut self, scancode: u8) -> Result<(), String> {
        self.chord(&[(0, CTRL), (0, scancode)]).await
    }

    /// Type `text` on the session's Swedish layout; a `secret` is never named
    /// in what goes wrong.
    async fn type_text(&mut self, text: &str, secret: bool) -> Result<(), String> {
        for c in text.chars() {
            let Some((scancode, modifier)) = se_key(c) else {
                return Err(if secret {
                    "a character of the password has no key on the harness's layout".into()
                } else {
                    format!("{c:?} has no key on the harness's layout")
                });
            };
            let held = match modifier {
                Modifier::None => None,
                Modifier::Shift => Some((0, SHIFT)),
                Modifier::AltGr => Some((KBDFLAGS_EXTENDED, X_ALTGR)),
            };
            if let Some((flags, key)) = held {
                self.key(flags, key, true).await?;
            }
            self.key(0, scancode, true).await?;
            self.key(0, scancode, false).await?;
            if let Some((flags, key)) = held {
                self.key(flags, key, false).await?;
            }
            self.pump(Duration::from_millis(25)).await?;
        }
        Ok(())
    }

    async fn click(&mut self, (x, y): (u16, u16)) -> Result<(), String> {
        let failed = |e| format!("a click could not be sent: {e}");
        self.session().send_mouse_move(x, y).await.map_err(failed)?;
        self.pump(Duration::from_millis(100)).await?;
        self.session()
            .send_mouse_button(1, true, x, y)
            .await
            .map_err(failed)?;
        self.session()
            .send_mouse_button(1, false, x, y)
            .await
            .map_err(failed)?;
        self.pump(Duration::from_millis(100)).await
    }

    async fn offer(&mut self, text: &str) -> Result<ClipboardOffer, String> {
        self.session()
            .share_clipboard_text(&ClipboardText::from(text.to_string()))
            .await
            .map_err(|e| format!("the offer could not be sent: {e}"))
    }

    /// Open an application through the Activities overview, or bring its
    /// window forward when it has one. Esc first: GNOME opens a new session
    /// in the overview, where Super closes it and the search typed next
    /// goes nowhere (the first run against grd, 2026-10-01, opened no Text
    /// Editor at the first login and did at the reconnect's). Out of the
    /// overview Esc does nothing a check reads, but in the terminal, which
    /// gets none (the macOS harness's rule too).
    async fn open(&mut self, search: &str) -> Result<(), String> {
        if !self.in_terminal {
            self.tap(0, ESCAPE).await?;
            self.pump(Duration::from_millis(500)).await?;
        }
        self.in_terminal = search == "ptyxis";
        self.tap(KBDFLAGS_EXTENDED, X_SUPER).await?;
        self.pump(Duration::from_millis(1500)).await?;
        self.type_text(search, false).await?;
        self.pump(Duration::from_millis(1500)).await?;
        self.tap(0, ENTER).await?;
        self.pump(Duration::from_secs(4)).await
    }

    /// Put `text` through Text Editor: offered, fetched by grd, pasted into
    /// the emptied document, copied back with Ctrl+A, Ctrl+C, and the
    /// clipboard event that copy brought. The offer must be `Sent`.
    async fn through_editor(&mut self, text: &str) -> Result<Option<ClipboardEvent>, String> {
        self.ctrl(KEY_A).await?;
        self.tap(KBDFLAGS_EXTENDED, X_DELETE).await?;
        // Emptying a document of 1.6 MB takes Text Editor a moment.
        self.pump(Duration::from_secs(1)).await?;
        self.clipboard.clear();
        let asked = cliprdr_lines("the server asked for format 13, answered with");
        match self.offer(text).await? {
            ClipboardOffer::Sent => {}
            other => return Err(format!("the offer was {other:?}, not Sent")),
        }
        // grd fetches an offer at once (spike A): paste only once it has.
        let fetched = self
            .pump_until(Duration::from_secs(10), |_| {
                cliprdr_lines("the server asked for format 13, answered with") > asked
            })
            .await?;
        if !fetched {
            return Err("grd did not fetch the offer within 10 s".into());
        }
        let settle = Duration::from_millis(1000 + text.len() as u64 / 100);
        self.ctrl(KEY_V).await?;
        self.pump(settle).await?;
        self.copy_back(text.len()).await
    }

    /// Ctrl+A, Ctrl+C in the focused application, and the clipboard event it
    /// brought, if any within a time that grows with the text.
    async fn copy_back(&mut self, bytes: usize) -> Result<Option<ClipboardEvent>, String> {
        self.clipboard.clear();
        self.ctrl(KEY_A).await?;
        self.ctrl(KEY_C).await?;
        self.next_clipboard(Duration::from_millis(2000 + bytes as u64 / 200))
            .await
    }

    /// Through the greeter as the test account: "Not listed?" at
    /// `not_listed` unless its field is open already, its name, its
    /// password. The field is emptied first, so nothing a check pasted is
    /// ever submitted.
    async fn log_in_at_greeter(
        &mut self,
        account: &Account,
        not_listed: Option<(u16, u16)>,
    ) -> Result<(), String> {
        if let Some(button) = not_listed {
            self.click(button).await?;
            self.pump(Duration::from_secs(2)).await?;
        }
        self.ctrl(KEY_A).await?;
        self.tap(0, BACKSPACE).await?;
        self.type_text(&account.user, false).await?;
        self.tap(0, ENTER).await?;
        self.pump(Duration::from_secs(3)).await?;
        self.type_text(&account.password, true).await?;
        let redirects = self.redirects;
        let inits_before = inits();
        self.tap(0, ENTER).await?;
        // grd hands the connection to the user's session with a redirect,
        // whose clipboard starts again with its own Monitor Ready.
        if !self
            .pump_until(Duration::from_secs(60), |h| h.redirects > redirects)
            .await?
        {
            return Err("no redirect to the user's session within 60 s of the login".into());
        }
        if !self
            .pump_until(Duration::from_secs(30), |_| inits() > inits_before)
            .await?
        {
            return Err("the user's session's clipboard did not become ready".into());
        }
        Ok(())
    }

    /// From a first login to the greeter: grd's system daemon redirects about
    /// 2.5 s after it (docs/testing/test-server.md), and the greeter's clipboard is
    /// ready once its Monitor Ready came.
    async fn reach_the_greeter(&mut self) -> Result<(), String> {
        let redirects = self.redirects;
        let inits_before = inits();
        if !self
            .pump_until(Duration::from_secs(20), |h| h.redirects > redirects)
            .await?
        {
            return Err("grd's system daemon did not redirect within 20 s".into());
        }
        if !self
            .pump_until(Duration::from_secs(20), |_| inits() > inits_before)
            .await?
        {
            return Err("the greeter's clipboard did not become ready".into());
        }
        self.pump(Duration::from_secs(5)).await?;
        Ok(())
    }
}

/// The modifier a character's key is pressed with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Modifier {
    None,
    Shift,
    AltGr,
}

/// Scancode and modifier for one character on the Swedish layout the test
/// session uses (`org.gnome.desktop.input-sources` is `('xkb', 'se')`), as
/// spike A's session harness typed it.
fn se_key(c: char) -> Option<(u8, Modifier)> {
    let (scancode, shift) = match c {
        // AltGr and the key left of Z: the one character typed that needs it.
        '|' => return Some((0x56, Modifier::AltGr)),
        _ => se_key_plain(c)?,
    };
    Some((
        scancode,
        if shift {
            Modifier::Shift
        } else {
            Modifier::None
        },
    ))
}

/// Scancode and shift for a character typed without AltGr.
fn se_key_plain(c: char) -> Option<(u8, bool)> {
    const LETTERS: &[u8; 26] = &[
        0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18,
        0x19, 0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C,
    ];
    Some(match c {
        'a'..='z' => (LETTERS[(c as u8 - b'a') as usize], false),
        'A'..='Z' => (LETTERS[(c as u8 - b'A') as usize], true),
        '1'..='9' => (c as u8 - b'1' + 0x02, false),
        '0' => (0x0B, false),
        ' ' => (0x39, false),
        '.' => (0x34, false),
        ',' => (0x33, false),
        '-' => (0x35, false),
        '+' => (0x0C, false),
        '<' => (0x56, false),
        '>' => (0x56, true),
        ':' => (0x34, true),
        ';' => (0x33, true),
        '_' => (0x35, true),
        '!' => (0x02, true),
        '"' => (0x03, true),
        '#' => (0x04, true),
        '%' => (0x06, true),
        '&' => (0x07, true),
        '/' => (0x08, true),
        '(' => (0x09, true),
        ')' => (0x0A, true),
        '=' => (0x0B, true),
        '?' => (0x0C, true),
        'å' => (0x1A, false),
        'ä' => (0x28, false),
        'ö' => (0x27, false),
        'Å' => (0x1A, true),
        'Ä' => (0x28, true),
        'Ö' => (0x27, true),
        _ => return None,
    })
}

// ---- the host ----------------------------------------------------------------

/// The OS account the greeter logs in, and where its "Not listed?" is: at
/// the first greeter, and at the second, check 7's, where the account's
/// first login may have added it to the greeter's list and moved the button.
struct Account {
    user: String,
    password: String,
    not_listed: (u16, u16),
    not_listed_again: (u16, u16),
}

impl Account {
    fn from_env() -> Result<Self, String> {
        let var = |key: &str| std::env::var(key).map_err(|_| format!("{key} is not set"));
        let point = |key: &str, value: String| {
            value
                .split_once(',')
                .and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?)))
                .ok_or(format!("{key} is not X,Y in desktop pixels"))
        };
        let not_listed = point(
            "LIVE_CLIPBOARD_NOT_LISTED",
            var("LIVE_CLIPBOARD_NOT_LISTED")?,
        )?;
        let not_listed_again = match std::env::var("LIVE_CLIPBOARD_NOT_LISTED_AGAIN") {
            Ok(value) => point("LIVE_CLIPBOARD_NOT_LISTED_AGAIN", value)?,
            Err(_) => not_listed,
        };
        Ok(Account {
            user: var("RDP_TEST_USER")?,
            password: var("RDP_TEST_PASSWORD")?,
            not_listed,
            not_listed_again,
        })
    }
}

/// Whether `user` has a session on this host, which is the server's:
/// `loginctl list-users`, whose second column is the name.
fn has_session(user: &str) -> Result<bool, String> {
    let out = Command::new("loginctl")
        .args(["list-users", "--no-legend"])
        .output()
        .map_err(|e| format!("loginctl: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .any(|line| line.split_whitespace().nth(1) == Some(user)))
}

/// Whether a command is on this host's PATH.
fn on_path(command: &str) -> bool {
    Command::new("sh")
        .args(["-c", &format!("command -v {command}")])
        .output()
        .is_ok_and(|out| out.status.success())
}

/// grd's journal since `since` at priority warning and above, as the lines
/// check 9 looks for, or why it could not be read.
fn journal_complaints(since: u64) -> Result<Vec<String>, String> {
    let out = Command::new("journalctl")
        .args([
            "-p",
            "warning",
            "--since",
            &format!("@{since}"),
            "--no-pager",
            "-o",
            "cat",
        ])
        .output()
        .map_err(|e| format!("journalctl: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    // Without the right group journalctl shows the caller's own journal and
    // says so in a hint, which is not grd's.
    let partial = |s: &str| s.contains("not seeing messages from other users");
    if !out.status.success() || partial(&stderr) || partial(&stdout) {
        return Err(format!(
            "the system journal is not readable here ({}); run as a member of \
             systemd-journal or wheel",
            stderr.trim()
        ));
    }
    Ok(stdout
        .lines()
        .filter(|line| {
            line.contains("[RDP.CLIPRDR]")
                || line.contains("CheckEventHandle failed")
                || line.contains("Converting clipboard content failed")
        })
        .map(str::to_string)
        .collect())
}

/// A PNG's width and height from its IHDR (PNG 5.2, the signature; 11.2.1,
/// IHDR first, its width and height big-endian after the chunk's length and
/// type), for the pixels check 13's offer carries beside the PNG.
fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if png.get(..8)? != SIGNATURE || png.get(12..16)? != b"IHDR" {
        return None;
    }
    let be = |at: usize| Some(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?));
    Some((be(16)?, be(20)?))
}

/// The fixture's SHA-256 in hex, as `sha256sum` prints it, since the crate
/// has no hash of its own to spare a dependency for.
fn sha256_hex(path: &str) -> Result<String, String> {
    let out = Command::new("sha256sum")
        .arg(path)
        .output()
        .map_err(|e| format!("sha256sum: {e}"))?;
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .filter(|hex| hex.len() == 64)
        .map(str::to_string)
        .ok_or_else(|| format!("sha256sum printed no digest for {path}"))
}

/// The lines of `text` that are a media type, which is all of check 13's
/// read-back but its digest's line: what the report names of it.
fn media_types(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| {
            l.split_once('/').is_some_and(|(a, b)| {
                !a.is_empty() && !b.is_empty() && !l.contains(char::is_whitespace)
            })
        })
        .collect()
}

/// Checks 13 and 12, typed into the terminal that has the keys: an image
/// offered and read back by the session as its types and its digest, then
/// an image copied in the session and delivered here.
async fn image_checks(h: &mut Harness, report: &mut Report) -> Result<(), String> {
    let fixture = match std::fs::read(IMAGE_FIXTURE) {
        Ok(bytes) => bytes,
        Err(e) => {
            for check in ["13 an image to the remote", "12 an image from the remote"] {
                report.record(
                    check,
                    Outcome::Skip(format!(
                        "{IMAGE_FIXTURE} cannot be read here ({e}): fedora-logos"
                    )),
                );
            }
            return Ok(());
        }
    };
    let digest = sha256_hex(IMAGE_FIXTURE)?;
    let (width, height) =
        png_size(&fixture).ok_or_else(|| format!("{IMAGE_FIXTURE} has no IHDR"))?;

    // 13. To the remote: the PNG with pixels of its size (grd asks for the
    //     PNG under `image/png`, never the DIB, for a reader of image/png),
    //     listed by the session as image/png, and given back byte for byte.
    let pixels = vec![0; width as usize * height as usize * 4];
    let offer = ClipboardImageOffer::new(fixture.clone(), width, height, pixels)
        .ok_or("the fixture's offer could not be built")?;
    let outcome = h
        .session()
        .share_clipboard_image(offer)
        .await
        .map_err(|e| format!("the image offer could not be sent: {e}"))?;
    report.check(
        "13 an image offered",
        outcome == ClipboardOffer::Sent,
        format!("{outcome:?}"),
    );
    h.pump(Duration::from_secs(2)).await?;
    h.clipboard.clear();
    h.type_text(IMAGE_READ_BACK, false).await?;
    h.tap(0, ENTER).await?;
    let back = h.next_clipboard(Duration::from_secs(10)).await?;
    match &back {
        Some(ClipboardEvent::RemoteText(t)) => {
            let types = media_types(t.as_str());
            let listed = types.contains(&"image/png");
            let same = t.as_str().lines().any(|l| l.starts_with(digest.as_str()));
            report.check(
                "13 the session lists image/png",
                listed,
                format!("the session's types: {}", types.join(", ")),
            );
            report.check(
                "13 the session's image/png is the fixture",
                same,
                format!("the fixture's SHA-256 read back: {same}"),
            );
        }
        other => report.record(
            "13 an image to the remote",
            Outcome::Fail(format!("the read-back came as {other:?}")),
        ),
    }

    // 12. From the remote: a PNG copied in the session arrives as that PNG.
    h.clipboard.clear();
    h.type_text(
        &format!("wl-copy --type image/png < {IMAGE_FIXTURE}"),
        false,
    )
    .await?;
    h.tap(0, ENTER).await?;
    let back = h.next_clipboard(Duration::from_secs(10)).await?;
    report.check(
        "12 an image from the remote",
        matches!(&back, Some(ClipboardEvent::RemoteImage(image))
            if matches!(image, ClipboardImage::Png { .. })
                && image.width() == width
                && image.height() == height
                && image.bytes().as_slice() == fixture.as_slice()),
        format!(
            "{back:?}, the fixture is {width}x{height}, {} bytes",
            fixture.len()
        ),
    );
    Ok(())
}

// ---- the checks --------------------------------------------------------------

async fn run(report: &mut Report, markers: &Markers, started: u64) -> Result<(), String> {
    let account = Account::from_env()?;
    if has_session(&account.user)? {
        return Err(
            "the test account has a session running (loginctl list-users): log it out first".into(),
        );
    }
    // The clipboard both ways, and control characters kept from the login
    // on: check 11 needs one session logged in with `keep`, and no other
    // marker holds a control character.
    let mut config = LiveConfig::from_env().map_err(|e| format!("the RDP_* variables: {e}"))?;
    config.clipboard = Some(ClipboardDirection::Both);
    config.clipboard_controls = ClipboardControls::Keep;
    config.clipboard_text_limit = TEXT_LIMIT;

    let mut h = Harness::start(config).await?;
    h.reach_the_greeter().await?;

    // 1. At the greeter: an offer after Ready is sent, pasted into "Not
    //    listed?" and copied back exact within 2 s.
    let offer = h.offer(&markers.greeter).await?;
    report.check(
        "1 greeter, offer",
        offer == ClipboardOffer::Sent,
        format!("{offer:?}"),
    );
    h.pump(Duration::from_millis(500)).await?;
    h.click(account.not_listed).await?;
    h.pump(Duration::from_secs(2)).await?;
    h.ctrl(KEY_V).await?;
    h.pump(Duration::from_secs(1)).await?;
    h.clipboard.clear();
    h.ctrl(KEY_A).await?;
    h.ctrl(KEY_C).await?;
    let back = h.next_clipboard(Duration::from_secs(2)).await?;
    report.check(
        "1 greeter, copied back",
        matches!(&back, Some(ClipboardEvent::RemoteText(t)) if t.as_str() == markers.greeter),
        format!("{back:?}"),
    );

    // 2. Logged in as the test account, the user's session's connection is
    //    ready again (a second init), and nothing was offered on it before
    //    the harness offers: its first Format List was the empty one.
    // Check 1 left "Not listed?"'s field open, with the focus in it.
    h.log_in_at_greeter(&account, None).await?;
    h.pump(Duration::from_secs(5)).await?;
    // Core's own lines say an empty list went at each Monitor Ready and no
    // list of ours with a format in it went since; grd's requests say it
    // from the other end, since grd fetches an offered format at once
    // (spike A), so a first list that offered anything would show here as
    // a request whatever core's lines claim.
    let mark = h.login_mark;
    let ready = cliprdr_lines_since(mark, "[cliprdr] ready:");
    let empty = cliprdr_lines_since(mark, "[cliprdr] Format List of 0 formats sent");
    let offered = cliprdr_lines_since(mark, "[cliprdr] Format List of 1 format sent");
    let fetched = cliprdr_lines_since(mark, "[cliprdr] the server asked for format");
    let empties_in_the_run = cliprdr_lines("[cliprdr] Format List of 0 formats sent");
    report.check(
        "2 the user's session is ready again",
        inits() >= 2
            && empties_in_the_run == inits()
            && ready >= 1
            && empty == ready
            && offered == 0
            && fetched == 0,
        format!(
            "{} inits and {empties_in_the_run} empty Format Lists in the run; on the new \
             connection {ready} init(s), {empty} empty Format List(s), {offered} offer(s) \
             sent and {fetched} request(s) from grd",
            inits()
        ),
    );

    h.open("text editor").await?;
    h.ctrl(KEY_N).await?;
    h.pump(Duration::from_secs(1)).await?;

    // 3. A 5 kB and a 100 kB text go out, are pasted and come back equal.
    let mut last_remote = None;
    for (name, text) in [("5 kB", &markers.small), ("100 kB", &markers.large)] {
        let back = h.through_editor(text).await?;
        let equal = matches!(&back, Some(ClipboardEvent::RemoteText(t)) if t.as_str() == text);
        if let Some(ClipboardEvent::RemoteText(t)) = back.clone() {
            last_remote = Some(t);
        }
        report.check(
            &format!("3 {name} through Text Editor"),
            equal,
            format!("{back:?}"),
        );
    }

    // 5. The text just received, offered back, is already there.
    match last_remote {
        Some(text) => {
            let offer = h.offer(text.as_str()).await?;
            report.check(
                "5 the received text offered back",
                offer == ClipboardOffer::AlreadyThere,
                format!("{offer:?}"),
            );
        }
        None => report.record(
            "5 the received text offered back",
            Outcome::Skip("check 3 received no text".into()),
        ),
    }

    // 4. An offer one character past the cap is refused; a copy of 1.6 MB is
    //    TooLarge with one warning; the next copy arrives.
    let offer = h.offer(&markers.past_cap).await?;
    let past = unicode_text_len(&markers.past_cap);
    report.check(
        "4 an offer one character past the cap",
        offer == ClipboardOffer::TooLarge { bytes: past },
        format!("{offer:?}, {past} bytes against the {TEXT_LIMIT}-byte cap"),
    );
    let warnings = cliprdr_lines("-byte cap, not copied");
    h.ctrl(KEY_A).await?;
    h.tap(KBDFLAGS_EXTENDED, X_DELETE).await?;
    match h.offer(&markers.twice).await? {
        ClipboardOffer::Sent => {
            h.pump(Duration::from_secs(5)).await?;
            h.ctrl(KEY_V).await?;
            h.pump(Duration::from_secs(8)).await?;
            h.ctrl(KEY_V).await?;
            h.pump(Duration::from_secs(8)).await?;
            let back = h.copy_back(1_600_000).await?;
            let one_warning = cliprdr_lines("-byte cap, not copied") - warnings == 1;
            report.check(
                "4 a 1.6 MB copy",
                matches!(
                    back,
                    Some(ClipboardEvent::NotCopied(NotCopied::TooLarge { bytes }))
                        if bytes > TEXT_LIMIT
                ) && one_warning,
                format!("{back:?}, one warning: {one_warning}"),
            );
        }
        other => report.record(
            "4 a 1.6 MB copy",
            Outcome::Fail(format!("the 400,000-character offer was {other:?}")),
        ),
    }
    let back = h.through_editor(&markers.next).await?;
    report.check(
        "4 the copy after it",
        matches!(&back, Some(ClipboardEvent::RemoteText(t)) if t.as_str() == markers.next),
        format!("{back:?}"),
    );

    // 6. To the remote only, a copy after a press brings nothing in 2 s; to
    //    this computer only, an offer is not shared.
    let changed = h
        .session()
        .set_clipboard_direction(ClipboardDirection::ToRemote);
    let back = h.copy_back(0).await?;
    report.check(
        "6 to the remote only",
        changed && back.is_none(),
        format!("{back:?}"),
    );
    let changed = h
        .session()
        .set_clipboard_direction(ClipboardDirection::ToLocal);
    let offer = h.offer(&markers.next).await?;
    report.check(
        "6 to this computer only",
        changed && offer == ClipboardOffer::NotShared,
        format!("{offer:?}"),
    );
    let _ = h
        .session()
        .set_clipboard_direction(ClipboardDirection::Both);

    // 11. Control characters, one case per mode, in the session logged in
    //     with `keep`: an offer is never cleaned, so the marker goes whole.
    match h.through_editor(&markers.controls).await? {
        Some(ClipboardEvent::RemoteText(text)) => {
            let kept = compare_controls(
                text.as_str(),
                &cleaned(&markers.controls, ClipboardControls::Keep),
            );
            report.check("11 keep", kept.is_ok(), kept.unwrap_or_else(|e| e));
            for mode in [ClipboardControls::StripBidi, ClipboardControls::Strip] {
                let changed = h.session().set_clipboard_controls(mode);
                let back = h.copy_back(markers.controls.len()).await?;
                let outcome = match &back {
                    Some(ClipboardEvent::RemoteText(t)) if changed => {
                        compare_controls(t.as_str(), &cleaned(&markers.controls, mode))
                    }
                    other => Err(format!("{other:?}")),
                };
                report.check(
                    &format!("11 {mode}"),
                    outcome.is_ok(),
                    outcome.unwrap_or_else(|e| e),
                );
            }
        }
        other => report.record(
            "11 keep, strip-bidi and strip",
            Outcome::Fail(format!("the control marker came back as {other:?}")),
        ),
    }
    let _ = h.session().set_clipboard_controls(ClipboardControls::Keep);

    // 8. A copy a command makes 5 s after the last key brings nothing: copy
    //    intent is 2 s.
    if on_path("wl-copy") {
        h.open("ptyxis").await?;
        let lists = cliprdr_lines("server Format List of");
        h.type_text(&format!("sleep 5; wl-copy {}", markers.intent), false)
            .await?;
        h.tap(0, ENTER).await?;
        h.clipboard.clear();
        h.pump(Duration::from_secs(9)).await?;
        let listed = cliprdr_lines("server Format List of") > lists;
        let got = h.clipboard.pop_front();
        report.check(
            "8 a copy with no key in the last 2 s",
            listed && got.is_none(),
            format!("a server Format List came: {listed}; delivered: {got:?}"),
        );
        // 13 and 12, in that order, in the same terminal: the image last
        // offered is never the one delivered next, so the echo rule has no
        // part in either.
        image_checks(&mut h, report).await?;
    } else {
        let why = "wl-copy is not on this host (Fedora's wl-clipboard, a dnf install the \
                   maintainer approves)";
        for check in [
            "8 a copy with no key in the last 2 s",
            "13 an image to the remote",
            "12 an image from the remote",
        ] {
            report.record(check, Outcome::Skip(why.into()));
        }
    }

    // 7. After a reconnect into the same session, nothing arrives before the
    //    first press although Text Editor owns the clipboard, and Ctrl+V
    //    pastes the session's own last copy: the empty first Format List
    //    overwrote nothing.
    h.open("text editor").await?;
    let back = h.through_editor(&markers.session).await?;
    if !matches!(&back, Some(ClipboardEvent::RemoteText(t)) if t.as_str() == markers.session) {
        report.record(
            "7 after a reconnect",
            Outcome::Fail(format!(
                "the session's copy did not come back first: {back:?}"
            )),
        );
    } else {
        h.reconnect().await?;
        h.reach_the_greeter().await?;
        h.log_in_at_greeter(&account, Some(account.not_listed_again))
            .await?;
        h.pump(Duration::from_secs(5)).await?;
        // Everything the user's session's connection delivered, from its
        // login on: log_in_at_greeter returns after its Monitor Ready, and
        // grd's list of the clipboard at connect comes about 13 ms after
        // that (spike A), so a fetch of it would be in before this line.
        let early = h.this_connection.clone();
        let lists = cliprdr_lines_since(h.login_mark, "server Format List of");
        h.open("text editor").await?;
        h.ctrl(KEY_A).await?;
        h.tap(KBDFLAGS_EXTENDED, X_DELETE).await?;
        h.ctrl(KEY_V).await?;
        h.pump(Duration::from_secs(1)).await?;
        let pasted = h.copy_back(markers.session.len()).await?;
        report.check(
            "7 after a reconnect",
            early.is_empty()
                && matches!(&pasted, Some(ClipboardEvent::RemoteText(t))
                    if t.as_str() == markers.session),
            format!(
                "before the first press: {lists} server list(s) and {early:?} delivered; \
                 pasted back: {pasted:?}"
            ),
        );
    }

    // Log the account out through its session, and see that it went.
    h.ctrl(KEY_A).await?;
    h.tap(KBDFLAGS_EXTENDED, X_DELETE).await?;
    h.open("ptyxis").await?;
    h.type_text(LOG_OUT, false).await?;
    h.tap(0, ENTER).await?;
    let _ = h.pump(Duration::from_secs(10)).await;
    let mut gone = false;
    for _ in 0..30 {
        if !has_session(&account.user)? {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    report.check(
        "the test account logged out",
        gone,
        if gone {
            "no session left".into()
        } else {
            "a session is still running: log it out by hand".into()
        },
    );
    drop(h);

    // 9. grd's journal for the run has no clipboard complaint at warning.
    match journal_complaints(started) {
        Ok(lines) => report.check(
            "9 grd's journal",
            lines.is_empty(),
            if lines.is_empty() {
                "no [RDP.CLIPRDR] line, no CheckEventHandle failure".into()
            } else {
                lines.join(" | ")
            },
        ),
        Err(why) => report.record("9 grd's journal", Outcome::Skip(why)),
    }
    Ok(())
}

#[tokio::test]
#[ignore = "needs a real RDP server and a test account: make live_clipboard"]
async fn a_real_server_shares_the_clipboard_both_ways() {
    let markers = Markers::new();
    {
        let mut seen = SEEN.lock().expect("the capture's lock");
        for (name, text) in markers.all() {
            for form in marker_forms(text) {
                seen.needles.push((name.to_string(), form));
            }
        }
    }
    let stderr = remo_log::builder(std::env::var("RUST_LOG").ok().as_deref()).build();
    remo_log::install(Tee { inner: stderr }, LevelFilter::Trace)
        .expect("the only logger this process installs");
    let started = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("a clock after 1970")
        .as_secs();

    let mut report = Report::default();
    match tokio::time::timeout(DEADLINE, run(&mut report, &markers, started)).await {
        Ok(Ok(())) => {}
        Ok(Err(why)) => report.record("the run", Outcome::Fail(why)),
        Err(_) => report.record(
            "the run",
            Outcome::Fail(format!("not finished within {DEADLINE:?}")),
        ),
    }

    // 10. No record at any level held any form of any marker, which counts
    //     only once the capture is shown to have seen the channel's lines and
    //     the transport's dumps.
    let (cliprdr, tpkt, hits) = seen(|s| (s.cliprdr.len(), s.tpkt, s.hits.clone()));
    report.check(
        "10 no marker in the log",
        cliprdr > 0 && tpkt > 0 && hits.is_empty(),
        format!(
            "{cliprdr} [cliprdr] lines and {tpkt} [TPKT] dumps captured; {}",
            if hits.is_empty() {
                "no marker in any record".to_string()
            } else {
                hits.join(" | ")
            }
        ),
    );

    let failures = report.failures();
    assert!(
        failures.is_empty(),
        "{} check(s) failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// ---- the harness itself, which make check runs --------------------------------
//
// The run above needs the server; what it builds and expects does not, and a
// wrong expectation would read as grd's fault on a run that costs a login.

#[test]
fn the_markers_are_what_the_checks_say_they_are() {
    let m = Markers::new();
    // Check 4: one UTF-16 unit past the cap, and 400,000 characters that
    // are within it alone and past it pasted twice.
    assert_eq!(unicode_text_len(&m.past_cap), TEXT_LIMIT + 2);
    assert_eq!(m.twice.chars().count(), 400_000);
    assert!(unicode_text_len(&m.twice) <= TEXT_LIMIT);
    assert!(2 * unicode_text_len(&m.twice) > TEXT_LIMIT);
    // Check 3's sizes.
    assert!(m.small.len() >= 5_000 && m.small.len() < 6_000);
    assert!(m.large.len() >= 100_000 && m.large.len() < 101_000);
    // Each marker's first eight bytes, what a dump prints, are its own.
    let mut heads: Vec<&[u8]> = m
        .all()
        .iter()
        .map(|(_, text)| &text.as_bytes()[..8])
        .collect();
    heads.sort_unstable();
    heads.dedup();
    assert_eq!(heads.len(), m.all().len());
    // The greeter's field is one line, and nothing typed has a character
    // the Swedish layout's table lacks.
    assert!(!m.greeter.contains('\n'));
    for typed in [
        format!("sleep 5; wl-copy {}", m.intent),
        LOG_OUT.to_string(),
        "text editor".to_string(),
        "ptyxis".to_string(),
        IMAGE_READ_BACK.to_string(),
        format!("wl-copy --type image/png < {IMAGE_FIXTURE}"),
    ] {
        assert!(typed.chars().all(|c| se_key(c).is_some()), "{typed:?}");
    }
    // Check 11's marker carries every character its cases name.
    for c in SPECIALS {
        assert!(m.controls.contains(c), "U+{:04X}", u32::from(c));
    }
}

/// The design's own example ("Tests in core"), so the harness's ranges are
/// the table's.
#[test]
fn the_expected_texts_are_the_designs_table() {
    let text = "a\u{1b}[201~b\u{9b}c\u{7f}\td\ne\u{202e}f\u{2067}g";
    assert_eq!(
        cleaned(text, ClipboardControls::Strip),
        "a[201~bc\td\ne\u{202e}f\u{2067}g"
    );
    assert_eq!(
        cleaned(text, ClipboardControls::StripBidi),
        "a[201~bc\td\nefg"
    );
    assert_eq!(cleaned(text, ClipboardControls::Keep), text);
    // The implicit marks stay under every mode.
    let marks = "\u{61c}\u{200e}\u{200f}";
    for mode in [
        ClipboardControls::Strip,
        ClipboardControls::StripBidi,
        ClipboardControls::Keep,
    ] {
        assert_eq!(cleaned(marks, mode), marks);
    }
}

#[test]
fn a_control_text_editor_did_not_keep_is_named_and_the_rest_compared() {
    let want = "p1 \u{1b}[201~ p2 \t p3";
    assert!(compare_controls(want, want).is_ok());
    let without_tab = "p1 \u{1b}[201~ p2  p3";
    let note = compare_controls(without_tab, want).expect("the rest is equal");
    assert!(note.contains("U+0009"), "{note}");
    assert!(compare_controls("p1 [201~ p2 \t p4", want).is_err());
    assert!(compare_controls("p1 \u{1b}[201~ p2 \t p3 and more", want).is_err());
}

#[test]
fn the_image_checks_read_what_they_say() {
    // PNG 5.2's signature, then IHDR's length, type, width 48 and height 32.
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&48u32.to_be_bytes());
    png.extend_from_slice(&32u32.to_be_bytes());
    assert_eq!(png_size(&png), Some((48, 32)));
    assert_eq!(png_size(&png[..20]), None);
    let mut not_png = png.clone();
    not_png[1] = b'Q';
    assert_eq!(png_size(&not_png), None);
    assert_eq!(se_key('|'), Some((0x56, Modifier::AltGr)));
    assert_eq!(se_key('>'), Some((0x56, Modifier::Shift)));
    assert_eq!(se_key('a'), Some((0x1E, Modifier::None)));
    let read_back = "image/png\nimage/bmp\n0123abcd  -\n";
    assert_eq!(media_types(read_back), ["image/png", "image/bmp"]);
}

/// What a copy brought, or did not, is queued for the checks; what a server
/// list holds, the answer to an offer and an offer a restarted server
/// clipboard dropped (Q2-10 of docs/audit/2026-11-06-release-review/) are
/// not, so none stands where a check takes a copy's text.
#[test]
fn only_what_a_copy_brought_is_queued_for_the_checks() {
    for skipped in [
        ClipboardEvent::RemoteList {
            text: true,
            image: false,
            files: false,
            other: true,
            intent: false,
        },
        ClipboardEvent::OfferAnswered { ok: true },
        ClipboardEvent::OfferAnswered { ok: false },
        ClipboardEvent::OfferDropped,
        ClipboardEvent::Started,
    ] {
        assert!(!a_check_reads(&skipped), "{skipped:?} queued");
    }
    for queued in [
        ClipboardEvent::RemoteText(ClipboardText::from("copied".to_string())),
        ClipboardEvent::NotCopied(NotCopied::Failed),
    ] {
        assert!(a_check_reads(&queued), "{queued:?} not queued");
    }
}
