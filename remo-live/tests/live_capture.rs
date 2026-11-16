//! Record what a real server sends on the graphics channel, as a
//! `remo_core::gfx_capture` file: the fixture the tests of the graphics
//! codecs replay (`docs/design/2026-11-16-a-picture-from-every-server.md`).
//!
//! Ignored, as every check against a real server is. Run it with
//! `make live_capture` and `live_login`'s variables, plus:
//!
//! - `LIVE_CAPTURE_OUT`: the file to write. Required. **It holds what was on
//!   the remote screen**, so it is written for its owner alone and belongs
//!   outside this tree.
//! - `LIVE_CAPTURE_SECONDS`: how long the session is recorded for (12).
//! - `LIVE_CAPTURE_SIGN_IN`: `1` types the account's password and Enter into
//!   the remote screen three seconds in, for a server that takes no password
//!   at the login and shows a sign-in window of its own (xrdp).
//!
//! The session is stirred a little so there is something to record: a click
//! in the middle of the desktop a third of the way in, and the Windows key
//! two thirds in, which opens a menu on every desktop here. A redirect is
//! followed, and the file is the last session's.

use remo_core::client::RdpEvent;
use remo_core::{gfx_capture, CONNECT_TIMEOUT, KBDFLAGS_EXTENDED};
use remo_live::{connect, LiveConfig};
use std::cell::RefCell;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Redirects followed before the test gives up: grd does exactly one.
const MAX_REDIRECTS: usize = 3;

/// The set-1 scancode of a letter or a digit on a US keyboard, the layout
/// the login names, and whether Shift goes with it.
fn scancode(c: char) -> Option<(u8, bool)> {
    const LETTERS: [u8; 26] = [
        0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18,
        0x19, 0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C,
    ];
    match c {
        '1'..='9' => Some((0x02 + (c as u8 - b'1'), false)),
        '0' => Some((0x0B, false)),
        'a'..='z' => Some((LETTERS[usize::from(c as u8 - b'a')], false)),
        'A'..='Z' => Some((LETTERS[usize::from(c as u8 - b'A')], true)),
        _ => None,
    }
}

const SHIFT: u8 = 0x2A;
const ENTER: u8 = 0x1C;
const WINDOWS: u8 = 0x5B;
const LEFT_BUTTON: u8 = 1;

#[test]
fn a_scancode_is_the_us_keys() {
    assert_eq!(scancode('a'), Some((0x1E, false)));
    assert_eq!(scancode('Z'), Some((0x2C, true)));
    assert_eq!(scancode('1'), Some((0x02, false)));
    assert_eq!(scancode('0'), Some((0x0B, false)));
    assert_eq!(scancode('-'), None);
}

#[tokio::test]
#[ignore = "needs a real RDP server: make live_capture"]
async fn a_real_servers_graphics_are_recorded() {
    remo_log::init();
    let config = LiveConfig::from_env().unwrap_or_else(|e| panic!("the RDP_* variables: {e}"));
    let out = std::env::var("LIVE_CAPTURE_OUT").expect("LIVE_CAPTURE_OUT: the file to write");
    let seconds: u64 = std::env::var("LIVE_CAPTURE_SECONDS")
        .map_or(12, |s| s.parse().expect("LIVE_CAPTURE_SECONDS: a number"));
    let sign_in = std::env::var("LIVE_CAPTURE_SIGN_IN").is_ok_and(|v| v == "1");
    let password = std::env::var("RDP_PASSWORD").unwrap_or_default();
    assert!(
        !sign_in || password.chars().all(|c| scancode(c).is_some()),
        "LIVE_CAPTURE_SIGN_IN types letters and digits alone"
    );

    let capture = Rc::new(RefCell::new(Vec::new()));
    let mut redirect = None;
    let mut messages = 0usize;
    for attempt in 0..=MAX_REDIRECTS {
        let mut session = connect(&config, redirect.as_ref(), CONNECT_TIMEOUT)
            .await
            .unwrap_or_else(|e| panic!("login {attempt} failed: {e}"));
        // Each session's graphics channel starts its compressor's history
        // over, so a capture is one session's: the last one's.
        capture.borrow_mut().clear();
        gfx_capture::begin(&mut capture.borrow_mut());
        let count = Rc::new(RefCell::new(0usize));
        let (into, counted) = (Rc::clone(&capture), Rc::clone(&count));
        session.tap_graphics(Box::new(move |message| {
            gfx_capture::append(&mut into.borrow_mut(), message);
            *counted.borrow_mut() += 1;
        }));

        let start = Instant::now();
        let end = Duration::from_secs(seconds);
        // What is still to be done to the session, each at its moment.
        let mut steps = vec![
            (Duration::from_secs(3), "sign in"),
            (end / 3, "click"),
            (end * 2 / 3, "menu"),
        ];
        steps.retain(|(_, what)| sign_in || *what != "sign in");
        let mut redirected = false;
        while start.elapsed() < end {
            if let Some(i) = steps.iter().position(|(at, _)| start.elapsed() >= *at) {
                let (_, what) = steps.remove(i);
                let done = async {
                    match what {
                        "sign in" => {
                            for c in password.chars() {
                                let (code, shift) = scancode(c).expect("checked above");
                                if shift {
                                    session.send_key_down(0, SHIFT).await?;
                                }
                                session.send_key_tap(0, code).await?;
                                if shift {
                                    session.send_key_up(0, SHIFT).await?;
                                }
                            }
                            session.send_key_tap(0, ENTER).await
                        }
                        "click" => {
                            let (x, y) = (config.width / 2, config.height / 2);
                            session.send_mouse_move(x, y).await?;
                            session.send_mouse_button(LEFT_BUTTON, true, x, y).await?;
                            session.send_mouse_button(LEFT_BUTTON, false, x, y).await
                        }
                        _ => session.send_key_tap(KBDFLAGS_EXTENDED, WINDOWS).await,
                    }
                };
                done.await.unwrap_or_else(|e| panic!("{what}: {e}"));
                continue;
            }
            // A still desktop sends nothing: wake for the next step.
            let event =
                tokio::time::timeout(Duration::from_millis(250), session.recv_event()).await;
            match event {
                Err(_) => {}
                Ok(Ok(RdpEvent::Redirect(r))) => {
                    redirect = Some(*r);
                    redirected = true;
                    break;
                }
                Ok(Ok(_)) => {}
                Ok(Err(e)) => panic!("session {attempt} failed: {e}"),
            }
        }
        messages = *count.borrow();
        if !redirected {
            break;
        }
    }

    let bytes = capture.borrow();
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&out)
        .unwrap_or_else(|e| panic!("LIVE_CAPTURE_OUT: {e}"));
    file.write_all(&bytes)
        .unwrap_or_else(|e| panic!("LIVE_CAPTURE_OUT: {e}"));
    eprintln!(
        "recorded {messages} graphics messages, {} bytes, over {seconds} s",
        bytes.len()
    );
}
