//! Record everything a real server sends in a session, as a
//! `remo_core::session_capture` file: what the test suite replays
//! (`docs/design/2026-11-17-the-test-suite.md`, 3).
//!
//!   cargo run -p remo-live --example session_record
//!
//! with `live_login`'s `RDP_*` variables, and:
//!
//! - `SESSION_RECORD_OUT`: the file to write. Required. **It holds
//!   everything the server sent**: the remote screen, and a redirect's
//!   one-time credential. It is written for its owner alone, and the place
//!   for it in this checkout is `recordings/`, which git ignores.
//! - `SESSION_RECORD_SECONDS`: how long the session is recorded for, from
//!   its last login (12). A line `stop` on standard input ends it sooner.
//! - `SESSION_RECORD_AUDIO`: `1` names the sound channels at the login. Off
//!   by default: a recording made for the picture names the dynamic-channel
//!   static channel alone, so that FreeRDP's client can be played the same
//!   bytes, and a replay has to connect as its recording did.
//! - `SESSION_RECORD_SERVER`, `SESSION_RECORD_SCENE`: what it is a
//!   recording of, for its meta.
//! - `SESSION_RECORD_SIGN_IN`: a sign-in to type once the login is done,
//!   for a server that shows a window of its own first, as xrdp and
//!   gnome-remote-desktop do (`support/sign_in.rs` says the steps). What
//!   it types is named by a variable and never printed.
//!
//! It says `ready` on standard output once the session it records is logged
//! in and any sign-in typed, which is when a scene may begin.
//!
//! A redirect is followed, each connection recorded after the one before.
//! The harness acknowledges each frame at its END_FRAME and sends no input
//! but a sign-in's: what moves on the screen is the scene's to do, in the
//! guest.

#[path = "support/sign_in.rs"]
mod sign_in;

use remo_core::client::RdpEvent;
use remo_core::session_capture::{self, Record, Recording};
use remo_core::{Clock, RdpSession, CONNECT_TIMEOUT, KBDFLAGS_EXTENDED};
use remo_live::{dial, login_options, LiveConfig};
use sign_in::Step;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::BufRead as _;
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Redirects followed before the recorder gives up: grd does exactly one.
const MAX_REDIRECTS: usize = 3;

fn fail(why: &str) -> ! {
    eprintln!("session_record: {why}");
    std::process::exit(2);
}

/// A meta value: one line, with nothing that would begin another.
fn label(key: &str) -> String {
    std::env::var(key)
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

/// Type `keys`, each its scancode and whether Shift is held: a press and a
/// release in one Input PDU (`send_key_tap`), Shift pressed around those
/// that want it.
async fn type_keys<T: remo_core::protocol::Transport>(
    session: &mut RdpSession<T>,
    keys: &[(u8, bool)],
) -> Result<(), remo_core::RdpError> {
    const LEFT_SHIFT: u8 = 0x2A;
    for &(scancode, shift) in keys {
        if shift {
            session.send_key_down(0, LEFT_SHIFT).await?;
        }
        session.send_key_tap(0, scancode).await?;
        if shift {
            session.send_key_up(0, LEFT_SHIFT).await?;
        }
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    remo_log::init();
    let config =
        LiveConfig::from_env().unwrap_or_else(|e| fail(&format!("the RDP_* variables: {e}")));
    let out = std::env::var("SESSION_RECORD_OUT")
        .unwrap_or_else(|_| fail("SESSION_RECORD_OUT: the file to write"));
    let seconds: u64 = std::env::var("SESSION_RECORD_SECONDS").map_or(12, |s| {
        s.parse()
            .unwrap_or_else(|_| fail("SESSION_RECORD_SECONDS: a number"))
    });
    let audio = std::env::var("SESSION_RECORD_AUDIO").is_ok_and(|v| v == "1");
    let mut steps: VecDeque<Step> =
        sign_in::steps(&std::env::var("SESSION_RECORD_SIGN_IN").unwrap_or_default())
            .unwrap_or_else(|e| fail(&format!("SESSION_RECORD_SIGN_IN: {e}")))
            .into();

    let recording = Rc::new(RefCell::new(Vec::new()));
    session_capture::begin(&mut recording.borrow_mut());
    let made = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let meta = format!(
        "server={}\nscene={}\nwidth={}\nheight={}\naudio={}\nmade={made}\n",
        label("SESSION_RECORD_SERVER"),
        label("SESSION_RECORD_SCENE"),
        config.width,
        config.height,
        u8::from(audio),
    );
    session_capture::append(&mut recording.borrow_mut(), Record::Meta(&meta));
    let origin = Instant::now();
    let clock: Clock = Rc::new(move || origin.elapsed());

    // `stop` on standard input ends the recording before its seconds are
    // over: whoever runs the scene knows when it is done.
    let stopped = Arc::new(AtomicBool::new(false));
    {
        let stopped = Arc::clone(&stopped);
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                if line.is_ok_and(|l| l.trim() == "stop") {
                    stopped.store(true, Ordering::Relaxed);
                    break;
                }
            }
        });
    }

    let mut redirect = None;
    let mut events = 0usize;
    let mut ended = None;
    for attempt in 0..=MAX_REDIRECTS {
        let deadline = tokio::time::Instant::now() + CONNECT_TIMEOUT;
        let transport = dial(&config, redirect.as_ref(), deadline)
            .await
            .unwrap_or_else(|e| fail(&format!("connection {attempt}: {e}")));
        let transport = Recording::new(transport, Rc::clone(&recording), Rc::clone(&clock));
        let mut options = login_options(&config, redirect.as_ref());
        options.audio = audio;
        let mut session = RdpSession::login_with_deadline(
            transport,
            &options,
            tokio::time::sleep_until(deadline),
        )
        .await
        .unwrap_or_else(|e| fail(&format!("login {attempt}: {e}")));
        let start = Instant::now();
        let mut redirected = false;
        let mut said_ready = false;
        // When the sign-in's next step is due, and since when it is over.
        let mut next_step = Instant::now();
        let mut signed_in = start;
        while start.elapsed() < Duration::from_secs(seconds) && !stopped.load(Ordering::Relaxed) {
            // The sign-in, a step each time one is due, as far as its next
            // `redirect`: there it waits for the server's, which the read
            // below takes, and the steps after it are the next connection's.
            while steps.front().is_some_and(|s| *s != Step::Redirect) && Instant::now() >= next_step
            {
                let typed = match steps.pop_front() {
                    Some(Step::Wait(ms)) => {
                        next_step = Instant::now() + Duration::from_millis(ms);
                        Ok(())
                    }
                    Some(Step::Key { scancode, extended }) => {
                        let flags = if extended { KBDFLAGS_EXTENDED } else { 0 };
                        session.send_key_tap(flags, scancode).await
                    }
                    Some(Step::TypeEnv(name)) => {
                        let text = std::env::var(&name).unwrap_or_else(|_| {
                            fail(&format!("SESSION_RECORD_SIGN_IN: {name} is not set"))
                        });
                        let keys = sign_in::keys_for(&text).unwrap_or_else(|at| {
                            fail(&format!(
                                "SESSION_RECORD_SIGN_IN: character {at} of {name} has no key on a US \
                                 keyboard"
                            ))
                        });
                        type_keys(&mut session, &keys).await
                    }
                    Some(Step::Redirect) | None => Ok(()),
                };
                if let Err(e) = typed {
                    fail(&format!("the sign-in could not be typed: {e}"));
                }
                signed_in = Instant::now();
            }
            // Said once the first wait has passed with no redirect and
            // nothing of a sign-in left: the session a redirect ends is not
            // the one a scene plays in.
            if !said_ready && steps.is_empty() && signed_in.elapsed() > Duration::from_millis(1500)
            {
                said_ready = true;
                println!("ready");
            }
            // A still desktop sends nothing: wake to look at the time.
            match tokio::time::timeout(Duration::from_millis(100), session.recv_event()).await {
                Err(_) => {}
                Ok(Ok(RdpEvent::Redirect(r))) => {
                    // The redirect the sign-in says comes here, or one with
                    // no sign-in to say it.
                    match steps.front() {
                        Some(Step::Redirect) => {
                            steps.pop_front();
                        }
                        None => {}
                        Some(_) => fail(&format!(
                            "a redirect came with {} steps of the sign-in still to do before one",
                            steps.iter().take_while(|s| **s != Step::Redirect).count()
                        )),
                    }
                    redirect = Some(*r);
                    redirected = true;
                    break;
                }
                Ok(Ok(_)) => events += 1,
                Ok(Err(e)) => {
                    ended = Some(e.to_string());
                    break;
                }
            }
        }
        if !redirected {
            break;
        }
    }
    if !steps.is_empty() {
        fail(
            "the sign-in was not over when the recording was: no redirect came, or a step was left",
        );
    }

    let bytes = recording.borrow();
    if let Some(dir) = std::path::Path::new(&out)
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
    {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .unwrap_or_else(|e| fail(&format!("{}: {e}", dir.display())));
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&out)
        .unwrap_or_else(|e| fail(&format!("SESSION_RECORD_OUT: {e}")));
    file.write_all(&bytes)
        .unwrap_or_else(|e| fail(&format!("SESSION_RECORD_OUT: {e}")));
    println!("recorded {events} events, {} bytes, to {out}", bytes.len());
    if let Some(why) = ended {
        fail(&format!(
            "the session ended before its {seconds} s were over: {why}"
        ));
    }
}
