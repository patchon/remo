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
//!
//! It says `ready` on standard output once the session it records is logged
//! in, which is when a scene may begin.
//!
//! A redirect is followed, each connection recorded after the one before.
//! The harness acknowledges each frame at its END_FRAME and sends no input:
//! what moves on the screen is the scene's to do, in the guest.

use remo_core::client::RdpEvent;
use remo_core::session_capture::{self, Record, Recording};
use remo_core::{Clock, RdpSession, CONNECT_TIMEOUT};
use remo_live::{dial, login_options, LiveConfig};
use std::cell::RefCell;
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
        while start.elapsed() < Duration::from_secs(seconds) && !stopped.load(Ordering::Relaxed) {
            // Said once the first wait has passed with no redirect: the
            // session a redirect ends is not the one a scene plays in.
            if !said_ready && start.elapsed() > Duration::from_millis(1500) {
                said_ready = true;
                println!("ready");
            }
            // A still desktop sends nothing: wake to look at the time.
            match tokio::time::timeout(Duration::from_millis(250), session.recv_event()).await {
                Err(_) => {}
                Ok(Ok(RdpEvent::Redirect(r))) => {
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
