//! Play a session recording back to whoever connects, byte for byte: the
//! test suite's replay server (`docs/design/2026-11-17-the-test-suite.md`,
//! 3; the work is `support/replay.rs`).
//!
//!   cargo run -p remo-live --example session_replay -- FILE
//!       [--listen 127.0.0.1:3390] [--speed 1|4|max] [--no-holds]
//!       [--rest-ms 200] [--every-ms 1000] [--clock X,Y,CELL,BITS]
//!       [--suite client|aes-256-gcm|aes-256-gcm-tls12]
//!     session_replay FILE --graphics-out DIR
//!
//! `--suite` is the cipher suite its TLS takes: the client's first by
//! default, as gnome-remote-desktop takes it, or AES-256-GCM alone, under
//! TLS 1.3 as Windows Server 2025 and Windows 11 take it whatever the
//! client offers, or under TLS 1.2 as Windows 10, Server 2016 and 2019 do.
//!
//! With `--graphics-out` nothing is served: each connection's graphics
//! channel is written into DIR as a capture (`SERVER-NAME.N.gfx`, after
//! the recording's directory and its own name), for `make gfx_oracle` and
//! `make gfx_replay`: `make suite_decoders` runs the three.
//!
//! A client is given `remo-live/tests/fixtures/server_cert.pem` as its pin
//! and has to ask for the static channels the recording's login asked for
//! (`audio=1` in its meta: sound; a recording for the picture has none).
//!
//! Standard output, a line each: `recording` with the meta, `play N` and
//! its `hold-at N INDEX KIND MILLIS PDUS h264|exact` lines for each
//! connection (`h264` once an H.264 picture is among what was sent, from
//! where two correct clients agree only to within a bound), `listening
//! ADDRESS`, then
//! `accepted N PEER`, `hold N INDEX KIND MILLIS` each time it stops,
//! `played N SENT` once the last PDU has gone out, and `ended N SENT WHY`
//! when the client leaves. A line `go` on standard input releases a hold; with
//! `--no-holds` it plays through and stops nowhere.
//!
//! With `--clock X,Y,CELL,BITS`, where the recording's scene drew the
//! stage's clock (`support/clock.rs`), each connection also has a
//! `clock-at N PDU COUNT MILLIS` line for every PDU that brought the clock
//! a new count, and as such a PDU goes out, `clock N PDU COUNT
//! UNIX_MICROS`: the moment from which the page's showing of that count is
//! timed.

#[path = "support/replay.rs"]
mod replay;

use remo_core::session_capture;
use remo_core::{Credentials, LoginOptions};
use replay::{HoldRule, Said, Serve, Suite};
use std::io::BufRead as _;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::mpsc;

fn usage(why: &str) -> ! {
    eprintln!("session_replay: {why}");
    eprintln!(
        "usage: session_replay FILE [--listen ADDR] [--speed N|max] [--no-holds] \
         [--rest-ms N] [--every-ms N] [--clock X,Y,CELL,BITS] \
         [--suite client|aes-256-gcm|aes-256-gcm-tls12] | FILE --graphics-out DIR"
    );
    std::process::exit(2);
}

/// Write each connection's graphics channel into `dir` as
/// `SERVER-NAME.N.gfx`, a capture as `make live_capture` writes one, readable by
/// its owner alone: it holds what was on the remote screen, as the
/// recording does.
fn write_graphics(dir: &str, recording: &str, plays: &[replay::Play], options: &LoginOptions) {
    use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
    // Named as a run's directory is: the server's directory and the scene.
    let path = std::path::Path::new(recording);
    let part = |p: Option<&std::ffi::OsStr>| p.and_then(|s| s.to_str()).map(str::to_owned);
    let name = [
        part(path.parent().and_then(|p| p.file_name())),
        part(path.file_stem()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("-");
    if let Err(e) = std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
    {
        usage(&format!("{dir}: {e}"));
    }
    for (i, play) in plays.iter().enumerate() {
        let capture = replay::graphics_of(&play.confirm, &play.pdus, &play.login(options));
        let file = format!("{dir}/{name}.{i}.gfx");
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&file)
            .and_then(|mut f| std::io::Write::write_all(&mut f, &capture));
        match written {
            Ok(()) => println!("graphics {i} {file} {}", capture.len()),
            Err(e) => usage(&format!("{file}: {e}")),
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    // `RUST_LOG` names what the first pass, core's own run of the recording
    // that finds its holds, says of it: with
    // `remo_core::protocol::rdpgfx=trace`, every graphics command it holds.
    remo_log::init();
    let mut args = std::env::args().skip(1);
    let mut file = None;
    let mut listen = "127.0.0.1:3390".to_owned();
    let mut how = Serve {
        speed: Some(1.0),
        hold: true,
        suite: Suite::default(),
    };
    let mut graphics_out = None;
    let mut strip = None;
    let mut rule = HoldRule::default();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| {
            args.next()
                .unwrap_or_else(|| usage(&format!("{name} needs a value")))
        };
        match arg.as_str() {
            "--listen" => listen = value("--listen"),
            "--speed" => {
                let speed = value("--speed");
                how.speed = match speed.as_str() {
                    "max" => None,
                    n => Some(
                        n.parse::<f64>()
                            .ok()
                            .filter(|s| *s > 0.0)
                            .unwrap_or_else(|| usage("--speed is a number over 0, or max")),
                    ),
                };
            }
            "--no-holds" => how.hold = false,
            "--suite" => {
                how.suite = Suite::parse(&value("--suite")).unwrap_or_else(|| {
                    usage("--suite is client, aes-256-gcm or aes-256-gcm-tls12")
                });
            }
            "--graphics-out" => graphics_out = Some(value("--graphics-out")),
            "--clock" => {
                strip = Some(
                    replay::clock::Strip::parse(&value("--clock")).unwrap_or_else(|e| usage(&e)),
                );
            }
            "--rest-ms" => {
                rule.rest_ms = value("--rest-ms")
                    .parse()
                    .unwrap_or_else(|_| usage("--rest-ms is a number"));
            }
            "--every-ms" => {
                rule.every_ms = value("--every-ms")
                    .parse()
                    .unwrap_or_else(|_| usage("--every-ms is a number"));
            }
            _ if file.is_none() && !arg.starts_with("--") => file = Some(arg),
            _ => usage(&format!("{arg}: not an option")),
        }
    }
    let path = file.unwrap_or_else(|| usage("no recording named"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| usage(&format!("{path}: {e}")));
    let session =
        session_capture::session(&bytes).unwrap_or_else(|e| usage(&format!("{path}: {e}")));

    // The login core's own run of the recording makes: the size and the
    // static channels its meta names.
    let number = |key: &str, otherwise: u16| {
        session
            .meta(key)
            .and_then(|v| v.parse().ok())
            .unwrap_or(otherwise)
    };
    let mut options = LoginOptions::new(
        Credentials {
            domain: String::new(),
            user: "replay".to_owned(),
            password: String::new(),
        },
        number("width", 1280),
        number("height", 800),
    );
    options.audio = session.meta("audio") == Some("1");

    let meta: Vec<String> = session
        .meta
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    println!("recording {}", meta.join(" "));
    let plays = replay::prepare(&session.connections, &options, &rule, strip)
        .unwrap_or_else(|e| usage(&format!("{path}: {e}")));
    if plays.is_empty() {
        usage(&format!("{path}: no connection of it reached TLS"));
    }
    // Each connection's graphics channel as a capture, and nothing served:
    // what `make gfx_oracle` and `make gfx_replay` hold core's decoders to
    // FreeRDP's by, stream for stream.
    if let Some(dir) = graphics_out {
        write_graphics(&dir, &path, &plays, &options);
        return;
    }
    for (i, play) in plays.iter().enumerate() {
        println!(
            "play {i} pdus={} credssp={} holds={}",
            play.pdus.len(),
            play.credssp,
            play.holds.len()
        );
        for (index, hold) in play.holds.iter().enumerate() {
            println!(
                "hold-at {i} {index} {} {} {} {}",
                hold.kind.name(),
                hold.millis,
                hold.pdus,
                if hold.h264 { "h264" } else { "exact" }
            );
        }
        for (pdu, count) in &play.marks {
            println!("clock-at {i} {pdu} {count} {}", play.pdus[*pdu].0);
        }
        if let Some(why) = &play.stopped {
            println!("warning play {i}: core's own run of the recording ended early: {why}");
        }
    }

    let listener = TcpListener::bind(&listen)
        .await
        .unwrap_or_else(|e| usage(&format!("{listen}: {e}")));
    println!(
        "listening {}",
        listener.local_addr().map_or(listen, |a| a.to_string())
    );
    let (said_tx, mut said) = mpsc::unbounded_channel();
    let (go, go_rx) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            match line.as_deref().map(str::trim) {
                Ok("go") => {
                    if go.send(()).is_err() {
                        break;
                    }
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    });
    tokio::spawn(replay::serve(
        listener,
        Arc::new(plays),
        how,
        said_tx,
        go_rx,
    ));
    while let Some(event) = said.recv().await {
        match event {
            Said::Accepted { play, peer } => println!("accepted {play} {peer}"),
            Said::Hold { play, index, hold } => {
                println!("hold {play} {index} {} {}", hold.kind.name(), hold.millis);
            }
            Said::Clock {
                play,
                pdu,
                count,
                at,
            } => {
                let micros = at
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_micros());
                println!("clock {play} {pdu} {count} {micros}");
            }
            Said::Played { play, sent } => println!("played {play} {sent}"),
            Said::Ended { play, sent, why } => {
                println!("ended {play} {sent} {}", why.as_deref().unwrap_or("-"));
            }
        }
    }
}
