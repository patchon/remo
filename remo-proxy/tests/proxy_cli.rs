//! The binary as a user runs it: flag validation, exit codes and the two
//! listeners. Each test spawns target/debug/remo-proxy and kills it on
//! drop.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use common::binary::*;
use common::*;
use futures_util::SinkExt;
use remo_tls::PolicyKind;
use std::process::Command;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;

/// Run to completion and return (exit code, stdout, stderr).
fn run(args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_remo-proxy"))
        .args(args)
        .env("RUST_LOG", "info")
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The configuration guide's flags table, as the first cell of each of its
/// rows, one a line, without its backticks: `--allow <HOST[:PORT]>`, `-h`,
/// and the bold group names, which no flag starts with.
fn readme_options_block() -> String {
    let guide = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../docs/configuration.md"
    ))
    .unwrap();
    let table = guide
        .split("\n## The proxy's flags")
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .expect("docs/configuration.md has the proxy's flags table");
    table
        .lines()
        .filter(|line| line.starts_with('|'))
        .filter_map(|row| row.split('|').nth(1))
        .map(|cell| cell.trim().replace('`', ""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `text` lists `flag` as an entry of its own: a line that starts,
/// after the spaces clap indents its entries with, with the flag, or with
/// names it is joined to by `/` or a comma (clap's `-h, --help`). Found
/// anywhere else it is not an entry: `--allow` starts `--allow-cidr` and
/// `--allowed-origin`, and `--max-sessions` starts
/// `--max-sessions-per-client` and is named in the help of two other flags.
fn lists_flag(text: &str, flag: &str) -> bool {
    text.lines().any(|line| {
        line.trim_start()
            .split([' ', '/'])
            .take_while(|name| name.starts_with('-'))
            .any(|name| name.trim_end_matches(',') == flag)
    })
}

/// The matcher on the two texts the test below reads: a flag whose entry's
/// line is taken out is missing, however many longer flags start with it
/// or name it in their own text (R1-79,
/// docs/audit/2026-11-06-release-review/).
#[test]
fn a_flag_is_listed_only_by_its_own_entry() {
    let block = readme_options_block();
    let (code, help, _) = run(&["--help"]);
    assert_eq!(code, Some(0));
    let without = |text: &str, entry: &str| -> String {
        text.lines()
            .filter(|line| !line.trim_start().starts_with(entry))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(lists_flag(&block, "--allow"), "{block}");
    assert!(!lists_flag(
        &without(&block, "--allow <HOST[:PORT]>"),
        "--allow"
    ));
    assert!(lists_flag(&help, "--max-sessions"), "{help}");
    assert!(!lists_flag(
        &without(&help, "--max-sessions <N>"),
        "--max-sessions"
    ));
    // A flag whose cell is its name alone, and clap's flag that ends its line.
    assert!(lists_flag(&block, "--insecure-server-tls"), "{block}");
    assert!(lists_flag(&help, "--insecure-server-tls"), "{help}");
}

/// Every flag `Args` declares is in `--help` and in the configuration guide's
/// flags table: derived from clap, not written by hand, since a hand list
/// missed three flags and the docs went without `--log-browser-debug` for
/// two days with nothing reading it (TEST-001, DOC-010,
/// docs/audit/2026-10-30-full-review/).
#[test]
fn help_and_the_readme_list_every_flag() {
    use clap::CommandFactory;
    let flags: Vec<String> = remo_proxy::Args::command()
        .get_arguments()
        .filter_map(|arg| arg.get_long().map(|long| format!("--{long}")))
        .filter(|flag| flag != "--help")
        .collect();
    assert!(flags.len() >= 20, "{flags:?}");
    let (code, stdout, _) = run(&["--help"]);
    assert_eq!(code, Some(0));
    let block = readme_options_block();
    for flag in &flags {
        assert!(lists_flag(&stdout, flag), "help lacks {flag}:\n{stdout}");
        assert!(
            lists_flag(&block, flag),
            "docs/configuration.md's flags table lacks {flag}:\n{block}"
        );
    }
    assert!(
        stdout.contains("127.0.0.1:8081"),
        "help shows the loopback default:\n{stdout}"
    );
    // A directory as well as a file, since remo-tls reads one the way
    // SSL_CERT_DIR is read.
    assert!(
        stdout.contains("--server-ca <PATH>"),
        "--server-ca takes a path:\n{stdout}"
    );
}

/// `-h` is clap's short page and `--help` its long one, told apart by the
/// spelling on the command line; a reading that took every argument for
/// `--help` (cargo-mutants, 2026-10-30) rendered the long page for both.
#[test]
fn the_short_help_is_shorter_than_the_long_one() {
    let (code, short, _) = run(&["-h"]);
    assert_eq!(code, Some(0));
    let (code, long, _) = run(&["--help"]);
    assert_eq!(code, Some(0));
    assert!(short.contains("--listen") && long.contains("--listen"));
    assert!(
        short.len() < long.len(),
        "short {} bytes, long {} bytes",
        short.len(),
        long.len()
    );
}

/// The long help of `--<flag>`, as `--help` prints it, its lines joined.
fn long_help_of(flag: &str) -> String {
    use clap::CommandFactory;
    remo_proxy::Args::command()
        .get_arguments()
        .find(|arg| arg.get_long() == Some(flag))
        .and_then(|arg| arg.get_long_help())
        .map(|help| {
            help.to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_else(|| panic!("--{flag} has no long help"))
}

/// R1-68 (docs/audit/2026-11-06-release-review/): the help said the
/// forwarded address was believed "for the log and nothing else", while it
/// has keyed `--max-sessions-per-client` since DEC-042: an operator who
/// widened `--trusted-proxy` on that word let any client in the range
/// spread its sessions over addresses it wrote itself.
#[test]
fn the_trusted_proxy_help_names_both_uses_of_the_forwarded_address() {
    let help = long_help_of("trusted-proxy");
    assert!(help.contains("--max-sessions-per-client"), "{help}");
    assert!(!help.contains("nothing else"), "{help}");
    assert!(help.contains("no check is skipped because of it"), "{help}");
}

/// Q2-04 (docs/audit/2026-11-06-release-review/): the help and the README
/// gave as the reason for the /64 that it is one host's or household's. A
/// /64 is the prefix of a link (RFC 4291 2.5.1 and 2.5.4), so where the
/// proxy, or the gateway it trusts, sees a LAN's clients without NAT,
/// every IPv6 client of one link shares one count while each IPv4 address
/// counts alone, and the operator who set the flag on an intranet was told
/// nothing of it.
#[test]
fn the_per_client_help_says_what_a_64_holds_on_a_lan() {
    let help = long_help_of("max-sessions-per-client");
    let readme =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/proxy.md")).unwrap();
    let section = readme
        .split("### Concurrent sessions")
        .nth(1)
        .and_then(|rest| rest.split("\n### ").next())
        .expect("docs/proxy.md's Concurrent sessions");
    let section = section.split_whitespace().collect::<Vec<_>>().join(" ");
    for (place, text) in [("--help", help.as_str()), ("the README", section.as_str())] {
        for says in [
            "the prefix of the link it is on",
            "a LAN's clients without NAT",
            "every IPv6 client on one link counts as one",
            "each IPv4 address counts alone",
        ] {
            assert!(text.contains(says), "{place} lacks {says:?}: {text}");
        }
        assert!(
            !text.contains("one host or household holds every address of its /64"),
            "{place}: {text}"
        );
    }
}

/// R1-68 as well: the page's Debug has been Logs since 2026-10-29, and
/// Statistics sends its numbers through the same lines since 2026-10-30.
#[test]
fn the_debug_lines_help_names_what_sends_them() {
    let help = long_help_of("log-browser-debug");
    assert!(!help.contains("page's Debug"), "{help}");
    for pane in ["Logs", "Statistics"] {
        assert!(help.contains(pane), "the help lacks {pane}: {help}");
    }
}

/// R1-15 (docs/audit/2026-11-06-release-review/): the help sent the
/// operator to "the page's status line" for a refused server's pin, a line
/// the page draws nowhere; the refusal, the pin in it, is in the page's
/// Logs, which the Details button under its card opens.
#[test]
fn the_server_pin_help_says_where_the_page_shows_the_pin() {
    use clap::CommandFactory;
    let help = long_help_of("server-pin");
    assert!(help.contains("Logs"), "{help}");
    let page = remo_proxy::Args::command().render_long_help().to_string();
    let page = page.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(!page.contains("status line"), "{page}");
}

#[test]
fn tls_cert_without_key_exits_2_with_one_error_line() {
    let (code, _, stderr) = run(&["--tls-cert", "c.pem"]);
    assert_eq!(code, Some(2));
    assert!(
        stderr.contains("--tls-cert was given without --tls-key"),
        "{stderr}"
    );
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[test]
fn tls_key_without_cert_exits_2() {
    let (code, _, stderr) = run(&["--tls-key", "k.pem"]);
    assert_eq!(code, Some(2));
    assert!(
        stderr.contains("--tls-key was given without --tls-cert"),
        "{stderr}"
    );
}

#[test]
fn unreadable_certificate_exits_2_and_names_the_file() {
    let (code, _, stderr) = run(&[
        "--listen",
        "127.0.0.1:0",
        "--tls-cert",
        "/no/such/cert.pem",
        "--tls-key",
        "/no/such/key.pem",
    ]);
    assert_eq!(code, Some(2));
    assert!(stderr.contains("/no/such/cert.pem"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[test]
fn an_unreadable_server_ca_exits_2_and_names_the_file() {
    // PRX-09: a --server-ca that is not there means the proxy would verify
    // against less than the operator asked for, so it stops instead.
    let (code, _, stderr) = run(&["--listen", "127.0.0.1:0", "--server-ca", "/no/such/ca.pem"]);
    assert_eq!(code, Some(2));
    assert!(stderr.contains("/no/such/ca.pem"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[test]
fn a_server_ca_that_is_not_a_certificate_exits_2() {
    let key = fixture("rsa-key.pem");
    let (code, _, stderr) = run(&[
        "--listen",
        "127.0.0.1:0",
        "--server-ca",
        key.to_str().unwrap(),
    ]);
    assert_eq!(code, Some(2));
    assert!(stderr.contains("no CERTIFICATE block"), "{stderr}");
}

#[test]
fn server_ca_and_insecure_server_tls_together_are_a_usage_error() {
    let (code, _, stderr) = run(&["--server-ca", "ca.pem", "--insecure-server-tls"]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}

/// Wait for the child to exit, failing if it listens first: a configuration
/// the proxy refuses has to stop it before it binds. Its status and its log.
async fn exit_before_listening(proxy: &mut Proxy) -> (std::process::ExitStatus, String) {
    let deadline = Instant::now() + BINARY_PATIENCE;
    let status = loop {
        if let Ok(Some(status)) = proxy.child.try_wait() {
            break status;
        }
        let log = proxy.log();
        assert!(
            listening_addr(&log).is_none(),
            "the proxy listened with a configuration it should have refused:\n{log}"
        );
        assert!(
            Instant::now() < deadline,
            "the proxy neither exited nor listened:\n{log}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    (status, proxy.kill_and_take_log())
}

/// One error line, exit 2 and no panic: how the proxy refuses a
/// configuration (PRX-19), here for a policy its frame cannot carry.
fn assert_refused_with_one_error_line(status: std::process::ExitStatus, log: &str, says: &str) {
    assert_eq!(status.code(), Some(2), "{log}");
    let errors: Vec<&str> = log.lines().filter(|l| l.contains(" ERROR ")).collect();
    assert_eq!(errors.len(), 1, "{log}");
    assert!(errors[0].contains(says), "{log}");
    assert!(!log.contains("panicked"), "{log}");
}

/// The frame carries at most 64 pins (BT-P5). A 65th used to start the
/// proxy and close every session `1011 no root certificates`, a cause it
/// was not. The frame every session will be sent is written once at
/// start-up, so a policy it cannot carry stops the proxy as a --server-ca
/// that is not there does, with one line saying why.
#[tokio::test]
async fn more_pins_than_the_frame_carries_stop_the_proxy() {
    // Base64 of 32 bytes is 43 characters and a pad; digits are in its
    // alphabet, and an `A` last leaves no stray bits.
    let pins: Vec<String> = (0..65).map(|i| format!("sha256//{i:042}A=")).collect();
    let mut args = vec![
        "--listen",
        LOOPBACK_ANY_PORT,
        "--allow-cidr",
        "127.0.0.0/8:3389",
    ];
    for pin in &pins {
        args.extend(["--server-pin", pin.as_str()]);
    }
    let mut proxy = spawn(&args);
    let (status, log) = exit_before_listening(&mut proxy).await;
    assert_refused_with_one_error_line(status, &log, "pin count 65");
}

/// The same for anchors: the frame carries at most 1,024 of them and 1 MiB
/// in all, and the --server-ca certificates go into it on top of the system
/// roots.
#[tokio::test]
async fn a_server_ca_bundle_the_frame_cannot_carry_stops_the_proxy() {
    let dir = tempfile::tempdir().unwrap();
    for (bundle, says) in [
        (server_ca_bundle(dir.path(), 1025, 5), "root count"),
        (
            server_ca_bundle(dir.path(), 70, 16_000),
            "over the cap of 1048576",
        ),
    ] {
        let mut proxy = spawn(&[
            "--listen",
            LOOPBACK_ANY_PORT,
            "--allow-cidr",
            "127.0.0.0/8:3389",
            "--server-ca",
            bundle.to_str().unwrap(),
        ]);
        let (status, log) = exit_before_listening(&mut proxy).await;
        assert_refused_with_one_error_line(status, &log, says);
    }
}

/// The size of the frame `paths` make with the system roots for a target
/// named `name`, as the one writer writes it.
fn frame_len(paths: &[std::path::PathBuf], name: &str) -> usize {
    remo_tls::ServerTls::verifying(paths)
        .unwrap()
        .policy_frame(name)
        .unwrap()
        .bytes
        .len()
}

/// The start-up check has to hold the frame to its cap for every name a
/// session may bring, and a frame's name runs to 253 bytes, the longest DNS
/// name rustls takes (RFC 1035 section 2.3.4 less the length bytes), where
/// `localhost` is 9. A bundle that fits with `localhost` and not with a
/// longer name passed start-up and failed every long-named session. This
/// one is tuned on this machine's system roots to leave the frame 120 bytes
/// under 1 MiB with `localhost`, less than the 244 a longest name adds.
#[tokio::test]
async fn a_bundle_that_fits_only_a_short_name_stops_the_proxy() {
    const SPARE: usize = 120;
    const LONGEST_NAME: usize = 253;
    // Anchors of 8,000-byte subjects, as many as leave between 2 and about
    // 10 KB to fill, so that the one tuned anchor after them stays inside
    // an anchor field's cap of 16,384.
    const BULK_SUBJECT: usize = 8_000;
    let dir = tempfile::tempdir().unwrap();
    let system = frame_len(&[], "localhost");
    let one = frame_len(
        &[server_ca_bundle(dir.path(), 1, BULK_SUBJECT)],
        "localhost",
    ) - system;
    let target = remo_tls::MAX_FRAME - SPARE;
    let bulk = server_ca_bundle(dir.path(), (target - system - 2_000) / one, BULK_SUBJECT);
    let mut subject = target - frame_len(std::slice::from_ref(&bulk), "localhost") - 400;
    let mut tail = server_ca_bundle(dir.path(), 1, subject);
    for _ in 0..6 {
        let len = frame_len(&[bulk.clone(), tail.clone()], "localhost");
        if len == target {
            break;
        }
        subject = subject + target - len;
        tail = server_ca_bundle(dir.path(), 1, subject);
    }
    let len = frame_len(&[bulk.clone(), tail.clone()], "localhost");
    assert!(
        len <= remo_tls::MAX_FRAME && len + LONGEST_NAME - "localhost".len() > remo_tls::MAX_FRAME,
        "the bundle did not land between the two names' caps: {len} bytes"
    );

    let mut proxy = spawn(&[
        "--listen",
        LOOPBACK_ANY_PORT,
        "--allow-cidr",
        "127.0.0.0/8:3389",
        "--server-ca",
        bulk.to_str().unwrap(),
        "--server-ca",
        tail.to_str().unwrap(),
    ]);
    let (status, log) = exit_before_listening(&mut proxy).await;
    assert_refused_with_one_error_line(status, &log, "over the cap of 1048576");
}

/// The start-up check reads the files the operator names, the
/// `--server-ca` files and the system bundle `SSL_CERT_FILE` or
/// `SSL_CERT_DIR` names, and one that never answers, a FIFO or a hung
/// mount, held the proxy before it listened, its last line pointing nowhere
/// near the bundle. The reads get --connect-timeout, and past it the proxy
/// stops as it does for any other operator's mistake (PRX-19), with one
/// error line naming where to look. The FIFOs here have no writer, so the
/// child's read never returns: the child exits, or is killed when its
/// `Proxy` drops, and no thread of this test waits on them.
///
/// Two tests, the system bundle and a `--server-ca` file, so that their
/// seconds of waiting run side by side rather than one after the other.
#[tokio::test]
async fn a_system_bundle_that_never_answers_stops_the_proxy_at_the_connect_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = fifo_in(dir.path());
    let args = ["--listen", LOOPBACK_ANY_PORT, "--connect-timeout", "1"];
    assert_stops_at_the_connect_timeout(&args, &fifo).await;
}

/// The same for a `--server-ca` file, beside a system bundle that answers.
#[tokio::test]
async fn a_server_ca_that_never_answers_stops_the_proxy_at_the_connect_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = fifo_in(dir.path());
    let bundle = fixture("rsa-cert.pem");
    let args = [
        "--listen",
        LOOPBACK_ANY_PORT,
        "--connect-timeout",
        "1",
        "--server-ca",
        &fifo,
    ];
    assert_stops_at_the_connect_timeout(&args, bundle.to_str().unwrap()).await;
}

/// A FIFO with no writer in `dir`, a file whose read never returns.
fn fifo_in(dir: &std::path::Path) -> String {
    let fifo = dir.join("roots.pem");
    let made = Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(made.success(), "mkfifo failed");
    fifo.to_str().unwrap().to_owned()
}

/// The proxy started with `args` and `system` as its system bundle stops
/// before it listens, at --connect-timeout's one second, with one error
/// line naming every place a root is read from.
async fn assert_stops_at_the_connect_timeout(args: &[&str], system: &str) {
    let mut proxy = spawn_with_env(
        args,
        &[("SSL_CERT_FILE", Some(system)), ("SSL_CERT_DIR", None)],
    );
    let (status, log) = exit_before_listening(&mut proxy).await;
    assert_refused_with_one_error_line(status, &log, "not read within 1s");
    for name in ["--server-ca", "SSL_CERT_FILE", "SSL_CERT_DIR"] {
        assert!(
            log.contains(name),
            "{args:?}: the error names no {name}:\n{log}"
        );
    }
}

/// The HTTPS listener's certificate and key are read before the bind, and a
/// FIFO there held the proxy as a FIFO among the roots did (COR-003,
/// docs/audit/2026-10-30-full-review/): the same deadline, the same one
/// line, naming the two flags.
#[tokio::test]
async fn an_identity_that_never_answers_stops_the_proxy_at_the_connect_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("cert.pem");
    let made = Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(made.success(), "mkfifo failed");
    let fifo = fifo.to_str().unwrap();
    let key = fixture("grd-key.pem");
    let mut proxy = spawn(&[
        "--listen",
        LOOPBACK_ANY_PORT,
        "--connect-timeout",
        "1",
        "--tls-cert",
        fifo,
        "--tls-key",
        key.to_str().unwrap(),
    ]);
    let (status, log) = exit_before_listening(&mut proxy).await;
    assert_refused_with_one_error_line(status, &log, "not read within 1s");
    for name in ["--tls-cert", "--tls-key"] {
        assert!(log.contains(name), "the error names no {name}:\n{log}");
    }
}

/// With no root to send the proxy still starts, since a root may yet be
/// added to the system bundle, which every session reads again; but the
/// operator learns at start-up, not at the first session, that until then
/// every session closes `1011 no root certificates`.
#[tokio::test]
async fn no_root_to_send_is_said_at_startup() {
    let mut proxy = spawn_with_env(
        &[
            "--listen",
            LOOPBACK_ANY_PORT,
            "--allow-cidr",
            "127.0.0.0/8:3389",
        ],
        &[
            (
                "SSL_CERT_FILE",
                Some("/nonexistent/remo-proxy-test/roots.pem"),
            ),
            ("SSL_CERT_DIR", None),
        ],
    );
    let log = proxy.kill_and_take_log_once_listening().await;
    let warning = log
        .lines()
        .find(|l| l.contains("no root certificates to verify the server against"))
        .unwrap_or_else(|| panic!("no start-up line about the roots in:\n{log}"));
    assert!(warning.contains(" WARN "), "{warning}");
    assert!(
        warning.contains("every session closes 1011 no root certificates"),
        "{warning}"
    );
}

#[tokio::test]
async fn insecure_server_tls_warns_at_startup() {
    let mut proxy = spawn(&["--listen", LOOPBACK_ANY_PORT, "--insecure-server-tls"]);
    proxy.wait_until_listening().await;
    let log = proxy.log();
    assert!(
        log.contains("WARN") && log.contains("--insecure-server-tls"),
        "the startup log says the browser is told not to check the server's certificate:\n{log}"
    );
}

#[tokio::test]
async fn insecure_server_tls_warns_on_every_session_that_dials() {
    // PRX-09: the startup line is said once, but it is each session's
    // credentials that travel into a connection nothing authenticated, so
    // the session that is told not to check says so too, named by its peer
    // and target, and its policy frame says the same to the browser.
    let mut proxy = spawn(&[
        "--listen",
        LOOPBACK_ANY_PORT,
        "--allow-cidr",
        "127.0.0.0/8",
        "--insecure-server-tls",
    ]);
    let addr = proxy.wait_until_listening().await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let _srv = listener.accept().await.unwrap();
    assert_eq!(
        expect_policy_frame(&mut ws).await.kind(),
        PolicyKind::Insecure
    );

    let log = proxy
        .wait_for_log(remo_proxy::INSECURE_SERVER_TLS_WARNING)
        .await;
    let warning = log
        .lines()
        .filter(|l| l.contains(remo_proxy::INSECURE_SERVER_TLS_WARNING))
        .find(|l| l.contains(&format!(" -> {:?}]", target.to_string())))
        .unwrap_or_else(|| panic!("no session warning for {target} in:\n{log}"));
    assert!(warning.contains(" WARN "), "{warning}");
}

/// The `client -> target` a session names itself by in the log, from its
/// `session opened` line: the client is the peer's ephemeral port, which
/// only the proxy knows.
fn session_to(log: &str, target: &str) -> String {
    log.lines()
        .filter_map(|l| l.split_once("session opened: "))
        .map(|(_, session)| session.trim())
        .find(|session| session.ends_with(&format!(" -> {target:?}")))
        .map(str::to_string)
        .unwrap_or_else(|| panic!("no session to {target} opened in:\n{log}"))
}

/// The line the session to `target` logged whose text after the session's
/// tag starts with `what`.
fn session_line<'a>(log: &'a str, target: &str, what: &str) -> Option<&'a str> {
    let session = session_to(log, target);
    log.lines()
        .find(|l| l.contains(&format!("[{session}] {what}")))
}

/// Hold the close line of the session to `target` to `reason` and to the
/// nought counters of a session that relayed nothing, once the child has
/// logged it.
async fn assert_closed_having_relayed_nothing(proxy: &mut Proxy, target: &str, reason: &str) {
    let log = proxy
        .wait_for_log(&format!(" -> {target:?} ({reason}, "))
        .await;
    let session = session_to(&log, target);
    let closed = log
        .lines()
        .find(|l| l.contains(&format!("session closed: {session} (")))
        .unwrap_or_else(|| panic!("no close line for {session} in:\n{log}"));
    assert!(
        closed.ends_with(&format!(
            "session closed: {session} ({reason}, browser -> server 0 frames / 0 bytes, \
             server -> browser 0 frames / 0 bytes)"
        )),
        "{closed}"
    );
}

/// Answer the close just taken and read the stream to its end, as a
/// browser's network stack does at once: the relay waits up to 5 s for
/// that answer before it lets the socket go and writes the session's close
/// line (R4-01), and a clean end is the closing handshake finished.
async fn answer_the_close(ws: &mut Ws) {
    assert_eq!(drain_to_end(ws).await, None, "clean close after the close");
}

/// Verification is on and there is no root to send: the system's are a
/// file that is not there, and no --server-ca names one, so the policy
/// frame cannot be built and the session closes `1011 no root certificates`
/// rather than send a frame that can verify nothing, with the message
/// `root_store` gives at ERROR, since every session fails this way until the
/// operator names a root. The session opened, so it ends with the close line
/// that carries its counters (TLS-04), which are nought: nothing was relayed.
#[tokio::test]
async fn a_session_with_no_root_to_send_closes_and_writes_its_close_line() {
    let mut proxy = spawn_with_env(
        &["--listen", LOOPBACK_ANY_PORT, "--allow-cidr", "127.0.0.0/8"],
        &[
            (
                "SSL_CERT_FILE",
                Some("/nonexistent/remo-proxy-test/roots.pem"),
            ),
            ("SSL_CERT_DIR", None),
        ],
    );
    let addr = proxy.wait_until_listening().await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    // The dial comes first, and succeeds: it is the frame that cannot be made.
    let (mut srv, _) = listener.accept().await.unwrap();
    assert_eq!(connected_to(&expect_step(&mut ws).await), target);
    match next_message(&mut ws).await {
        Some(Ok(Message::Close(Some(frame)))) => {
            assert_eq!(
                frame.code,
                tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode::Error
            );
            assert_eq!(frame.reason, "no root certificates");
        }
        other => panic!("expected a Close frame, got {other:?}"),
    }
    answer_the_close(&mut ws).await;
    assert_eq!(read_to_eof(&mut srv).await, b"");
    // The session's own line, by its tag: the start-up warning says "no root
    // certificates" too, and waiting for those words alone could return
    // before this line was written.
    let log = proxy
        .wait_for_log(&format!(
            " -> {:?}] no root certificates",
            target.to_string()
        ))
        .await;
    let line = session_line(&log, &target.to_string(), "no root certificates")
        .unwrap_or_else(|| panic!("no configuration error for {target} in:\n{log}"));
    assert!(line.contains(" ERROR "), "{line}");
    assert!(line.contains("--server-ca"), "{line}");
    assert_closed_having_relayed_nothing(&mut proxy, &target.to_string(), "no root certificates")
        .await;
}

/// A target that answers as something other than RDP is refused at its
/// first byte (decided 2026-10-10), and the operator's log says which side
/// it was: a WARN line naming the session and the target, with none of the
/// target's bytes, and the close line with the reason and nought counted
/// either way, since nothing of what was refused is relayed or counted.
#[tokio::test]
async fn a_target_that_is_not_rdp_is_refused_and_the_log_names_the_side() {
    const BANNER: &str = "SSH-2.0-remo-not-rdp-marker";
    let mut proxy = spawn(&["--listen", LOOPBACK_ANY_PORT, "--allow-cidr", "127.0.0.0/8"]);
    let addr = proxy.wait_until_listening().await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (mut srv, _) = listener.accept().await.unwrap();
    srv.write_all(format!("{BANNER}\r\n").as_bytes())
        .await
        .unwrap();
    expect_policy_frame(&mut ws).await;
    match next_message(&mut ws).await {
        Some(Ok(Message::Close(Some(frame)))) => {
            assert_eq!(
                frame.code,
                tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode::Error
            );
            assert_eq!(frame.reason, "target is not RDP");
        }
        other => panic!("expected a Close frame, got {other:?}"),
    }
    answer_the_close(&mut ws).await;
    let log = proxy
        .wait_for_log(&format!(
            " -> {:?} (target is not RDP, ",
            target.to_string()
        ))
        .await;
    let line = session_line(&log, &target.to_string(), "target is not RDP")
        .unwrap_or_else(|| panic!("no refusal line for {target} in:\n{log}"));
    assert!(line.contains(" WARN "), "{line}");
    assert!(
        !log.contains(BANNER),
        "the target's bytes are in the log:\n{log}"
    );
    assert_closed_having_relayed_nothing(&mut proxy, &target.to_string(), "target is not RDP")
        .await;
}

/// The session's tag is in every line the session logs, and it held the
/// `?target=` text as the browser wrote it, so a `%0A` there began a line
/// of the browser's own writing in the operator's log (BT-P11; PRX-13 for
/// the connect line). Two targets that log the tag before any dial, one
/// with no port and one with. The second reached the allowlist's `target not
/// allowed`, whose reason quoted the host as well, until the name a frame
/// carries was checked before the dial (BT-P5's follow-up): a host with a
/// newline is no name rustls takes, so both are `malformed target` now, and
/// no host with a control character reaches the allowlist's lines.
#[tokio::test]
async fn a_newline_in_the_target_begins_no_line_of_its_own() {
    let mut proxy = spawn(&[
        "--listen",
        LOOPBACK_ANY_PORT,
        "--allow-cidr",
        "127.0.0.0/8:3389",
    ]);
    let addr = proxy.wait_until_listening().await;
    for target in [
        "evil%0A1999-01-01%20forged",
        "evil%0A1999-01-01%20forged:3390",
    ] {
        let mut ws = ws_connect(addr, &format!("target={target}")).await;
        match next_message(&mut ws).await {
            Some(Ok(Message::Close(Some(_)))) => {}
            other => panic!("{target}: expected the relay's close, got {other:?}"),
        }
    }
    let deadline = Instant::now() + BINARY_PATIENCE;
    while proxy.log().matches("malformed target").count() < 2 {
        assert!(
            Instant::now() < deadline,
            "two refusals never logged:\n{}",
            proxy.log()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let log = proxy.kill_and_take_log();
    let forged: Vec<&str> = log
        .lines()
        .filter(|l| l.starts_with("1999-01-01"))
        .collect();
    assert!(
        forged.is_empty(),
        "lines of the browser's writing: {forged:#?}\n{log}"
    );
    // The two refusals were logged, the newline in them escaped.
    let refusals: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("malformed target"))
        .collect();
    assert_eq!(refusals.len(), 2, "{log}");
    for line in refusals {
        assert!(line.contains("evil\\n1999-01-01 forged"), "{line}");
    }
}

/// The browser's side of the shape check, as the operator's log has it
/// (BT-P8): a warn line naming the session and what the browser did, for a
/// first message that is not RDP's and for a second sent before the target
/// answered, and none of the browser's bytes.
#[tokio::test]
async fn a_browser_that_is_not_rdp_is_refused_and_the_log_names_the_side() {
    const MARKER: &str = "remo-not-rdp-marker";
    let mut proxy = spawn(&["--listen", LOOPBACK_ANY_PORT, "--allow-cidr", "127.0.0.0/8"]);
    let addr = proxy.wait_until_listening().await;

    let (first, listener) = target_listener().await;
    let mut ws = ws_target(addr, &first.to_string()).await;
    let _srv = listener.accept().await.unwrap();
    ws.send(Message::Binary(
        format!("GET /{MARKER} HTTP/1.1\r\n\r\n")
            .into_bytes()
            .into(),
    ))
    .await
    .unwrap();
    expect_policy_frame(&mut ws).await;
    match next_message(&mut ws).await {
        Some(Ok(Message::Close(Some(frame)))) => assert_eq!(frame.reason, "unexpected message"),
        other => panic!("expected a Close frame, got {other:?}"),
    }
    answer_the_close(&mut ws).await;

    let (second, listener) = target_listener().await;
    let mut ws = ws_target(addr, &second.to_string()).await;
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    let (mut srv, _) = listener.accept().await.unwrap();
    read_tpkt(&mut srv).await;
    expect_policy_frame(&mut ws).await;
    match next_message(&mut ws).await {
        Some(Ok(Message::Close(Some(frame)))) => assert_eq!(frame.reason, "unexpected message"),
        other => panic!("expected a Close frame, got {other:?}"),
    }
    answer_the_close(&mut ws).await;

    assert_closed_having_relayed_nothing(&mut proxy, &first.to_string(), "unexpected message")
        .await;
    let log = proxy
        .wait_for_log(&format!(
            " -> {:?} (unexpected message, ",
            second.to_string()
        ))
        .await;
    for (target, what) in [
        (first, "browser's first message is not RDP"),
        (second, "browser sent again before the target answered"),
    ] {
        let line = session_line(&log, &target.to_string(), what)
            .unwrap_or_else(|| panic!("no {what:?} line for {target} in:\n{log}"));
        assert!(line.contains(" WARN "), "{line}");
    }
    assert!(
        !log.contains(MARKER),
        "the browser's bytes are in the log:\n{log}"
    );
}

/// A page refused for its version marker (BT-W3) is named in the log by
/// its client, at `warn`, and by nothing it sent: the marker's value is
/// the page's text and never reaches the log, nor does any other part of
/// the query beyond the target the connect line already names.
#[tokio::test]
async fn a_page_refused_for_its_marker_is_logged_by_its_client_alone() {
    const MARKER: &str = "remo-page-marker-text";
    let mut proxy = spawn(&[
        "--listen",
        LOOPBACK_ANY_PORT,
        "--allow-cidr",
        "127.0.0.0/8:3389",
    ]);
    let addr = proxy.wait_until_listening().await;
    for query in [
        format!("target=127.0.0.1:3389&policy={MARKER}"),
        format!("target=127.0.0.1:3389&page={MARKER}"),
    ] {
        let stream = TcpStream::connect(addr).await.unwrap();
        let client = stream.local_addr().unwrap();
        let (mut ws, _) = tokio_tungstenite::client_async(
            ws_request_from_an_older_page(addr, &query, Some(&own_origin(addr))),
            tokio_tungstenite::MaybeTlsStream::Plain(stream),
        )
        .await
        .unwrap();
        match next_message(&mut ws).await {
            Some(Ok(Message::Close(Some(frame)))) => {
                assert!(
                    frame.reason.starts_with("page from an"),
                    "{query}: {frame:?}"
                );
            }
            other => panic!("{query}: expected the relay's close, got {other:?}"),
        }
        let log = proxy
            .wait_for_log(&format!("rejecting websocket client {client}: "))
            .await;
        let line = log
            .lines()
            .find(|l| l.contains(&format!("rejecting websocket client {client}: ")))
            .unwrap();
        assert!(line.contains(" WARN "), "{line}");
    }
    let log = proxy.kill_and_take_log();
    assert!(
        !log.contains(MARKER),
        "the page's query is in the log:\n{log}"
    );
}

#[test]
fn a_bad_listen_address_is_a_usage_error() {
    let (code, _, stderr) = run(&["--listen", "nowhere"]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(stderr.contains("--listen"), "{stderr}");
}

#[tokio::test]
async fn binding_every_interface_warns_at_startup() {
    // PRX-01: 0.0.0.0 makes the relay reachable past the auth gateway. The
    // proxy still starts (the operator may mean it) but says so once.
    // An allowlist, so the only warning is the one about the bind.
    let mut proxy = spawn(&["--listen", "0.0.0.0:0", "--allow", "rdp.example:3389"]);
    let wildcard = proxy.wait_until_listening().await.to_string();
    let out = proxy.kill_and_take_log();
    let warning = out
        .lines()
        .find(|l| l.contains(" WARN "))
        .unwrap_or_else(|| panic!("no warning line in:\n{out}"));
    assert!(
        warning.ends_with(&format!(
            "listening on every interface ({wildcard}): anything that reaches this port \
             bypasses the auth gateway; bind 127.0.0.1 unless that is intended"
        )),
        "{warning}"
    );
    assert!(
        out.contains(&format!("listening on http://{wildcard}")),
        "{out}"
    );
}

#[tokio::test]
async fn binding_loopback_with_an_allowlist_does_not_warn() {
    let mut proxy = spawn(&["--listen", LOOPBACK_ANY_PORT, "--allow", "rdp.example:3389"]);
    let out = proxy.kill_and_take_log_once_listening().await;
    assert!(!out.contains(" WARN "), "{out}");
    assert!(out.contains("allowing target rdp.example:3389"), "{out}");
}

/// A rule without a port reaches every port of what it names, and the
/// relay's check of RDP's first bytes leaves any service there that acts on
/// its input, whatever it answers, and every one that speaks TPKT (BT-P6),
/// so each such rule is named at startup, and none that gives its port.
#[tokio::test]
async fn a_rule_without_a_port_is_warned_about_at_startup() {
    let mut proxy = spawn(&[
        "--listen",
        LOOPBACK_ANY_PORT,
        "--allow",
        "rdp.example",
        "--allow",
        "rdp2.example:3389",
        "--allow",
        "192.0.2.10",
        "--allow-cidr",
        "10.0.0.0/8",
        "--allow-cidr",
        "192.168.0.0/16:3389",
    ]);
    let out = proxy.kill_and_take_log_once_listening().await;
    let warnings: Vec<&str> = out
        .lines()
        .filter(|l| l.contains(" WARN ") && l.contains("names no port"))
        .collect();
    assert_eq!(warnings.len(), 3, "{out}");
    for (warning, rule) in warnings
        .iter()
        .zip(["rdp.example ", "192.0.2.10/32 ", "10.0.0.0/8 "])
    {
        assert!(warning.contains(&format!("rule {rule}")), "{warning}");
        assert!(warning.contains(":3389"), "{warning}");
    }
}

#[tokio::test]
async fn the_default_origin_line_says_only_what_is_checked() {
    // PRX-03: with no --allowed-origin the rule is that the Origin equals
    // the Host of the same request, and Host is a header the client writes
    // too. Telling the operator the page came from this proxy would say
    // the check is stronger than it is, and pinning Host at the gateway --
    // which is what actually closes the gap -- would look unnecessary.
    let mut proxy = spawn(&["--listen", LOOPBACK_ANY_PORT, "--allow", "rdp.example"]);
    let out = proxy.kill_and_take_log_once_listening().await;
    let line = out
        .lines()
        .find(|l| l.contains("no --allowed-origin given"))
        .unwrap_or_else(|| panic!("no line about the default origin rule in:\n{out}"));
    assert!(
        line.ends_with(
            "no --allowed-origin given: /ws accepts only an Origin equal to the Host the \
             request was sent to"
        ),
        "{line}"
    );
}

#[tokio::test]
async fn no_allowlist_warns_at_startup_and_refuses_every_target() {
    // PRX-02: the binary still serves the page, but says at startup that no
    // session can be opened, and the relay refuses before connecting.
    let mut proxy = spawn(&["--listen", LOOPBACK_ANY_PORT]);
    let addr = proxy.wait_until_listening().await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    match next_message(&mut ws).await {
        Some(Ok(tokio_tungstenite::tungstenite::Message::Close(Some(frame)))) => {
            assert_eq!(
                frame.code,
                tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode::Policy
            );
            assert_eq!(frame.reason, "target not allowed");
        }
        other => panic!("expected a Close frame, got {other:?}"),
    }
    let accepted = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
    assert!(accepted.is_err(), "the target must never be connected to");
    let out = proxy.kill_and_take_log();
    let warning = out
        .lines()
        .find(|l| l.contains(" WARN "))
        .unwrap_or_else(|| panic!("no warning line in:\n{out}"));
    assert!(
        warning
            .ends_with("no --allow or --allow-cidr given: every websocket target will be refused"),
        "{warning}"
    );
    assert!(out.contains("target not allowed: "), "{out}");
}

#[test]
fn a_bad_allow_value_is_a_usage_error() {
    for args in [
        ["--allow", "10.0.0.0/8"],
        ["--allow", "rdp.example:0"],
        ["--allow-cidr", "10.0.0.5/8"],
        ["--allow-cidr", "rdp.example"],
    ] {
        let (code, _, stderr) = run(&args);
        assert_eq!(code, Some(2), "{args:?}: {stderr}");
        assert!(stderr.contains(args[1]), "{args:?}: {stderr}");
    }
}

#[tokio::test]
async fn http_listener_serves_the_page_and_logs_the_request() {
    let mut proxy = spawn(&["--listen", LOOPBACK_ANY_PORT]);
    let (addr, mut stream) = proxy.connect().await;
    let resp = http_get_over(&mut stream, "/").await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("cache-control"), Some("no-store"));

    // The startup line and the access-log line, in the shared log format.
    let out = proxy.kill_and_take_log();
    assert!(
        out.contains(&format!("listening on http://{addr}")),
        "{out}"
    );
    assert!(
        out.contains("http \"GET\" \"/\" -> 200 for 127.0.0.1:"),
        "{out}"
    );
}

/// The operator reads at startup whether the browser is told every step of
/// the dial (`docs/design/2026-10-19-connect-details.md`): named when the
/// flag is on, and not otherwise, since by default PRX-02 stands.
#[tokio::test]
async fn the_startup_line_names_dial_steps_when_they_are_on() {
    const SAID: &str = ", sending the browser every dial step";
    let mut proxy = spawn(&["--listen", LOOPBACK_ANY_PORT, "--show-dial-steps"]);
    proxy.wait_until_listening().await;
    let log = proxy.log();
    let line = log
        .lines()
        .find(|l| l.contains("concurrent connections"))
        .unwrap_or_else(|| panic!("no startup line in:\n{log}"));
    assert!(line.ends_with(SAID), "{line}");

    let mut proxy = spawn(&["--listen", LOOPBACK_ANY_PORT]);
    proxy.wait_until_listening().await;
    let log = proxy.log();
    assert!(!log.contains("dial step"), "{log}");
}

#[tokio::test]
async fn the_startup_line_names_the_port_the_kernel_chose() {
    // --listen with port 0 asks the kernel for a free port, so the line has
    // to name the address the listener really has: the requested one says
    // ":0", which is neither where the proxy is nor anything to connect to.
    let mut proxy = spawn(&["--listen", LOOPBACK_ANY_PORT]);
    let addr = proxy.wait_until_listening().await;
    assert_eq!(addr.ip(), std::net::Ipv4Addr::LOCALHOST);
    assert_ne!(addr.port(), 0, "the line must name the chosen port");

    // And it is the address the proxy answers on.
    let mut stream = TcpStream::connect(addr)
        .await
        .unwrap_or_else(|e| panic!("connecting to {addr} failed: {e}\n{}", proxy.log()));
    assert_eq!(http_get_over(&mut stream, "/").await.status, 200);
}

#[tokio::test]
async fn the_log_names_the_client_a_trusted_proxy_forwarded_for() {
    // PRX-12: behind a gateway the peer is the gateway, so without the
    // header every line names it and abuse cannot be attributed.
    let mut proxy = spawn(&[
        "--listen",
        LOOPBACK_ANY_PORT,
        "--trusted-proxy",
        "127.0.0.1",
    ]);
    let (_, mut stream) = proxy.connect().await;
    let resp = http_get_over_with(&mut stream, "/", &[("X-Forwarded-For", "1.2.3.4")]).await;
    assert_eq!(resp.status, 200);

    let out = proxy.kill_and_take_log();
    assert!(
        out.contains("believing X-Forwarded-For from 127.0.0.1/32"),
        "{out}"
    );
    // The proxy that vouched for the client is named too, so the line can
    // be followed back into the gateway's own log.
    assert!(
        out.contains("http \"GET\" \"/\" -> 200 for 1.2.3.4 via 127.0.0.1:"),
        "{out}"
    );
}

#[tokio::test]
async fn the_log_ignores_a_forwarded_header_from_an_untrusted_peer() {
    // PRX-12: the header is a request header, so with no --trusted-proxy
    // it says nothing and the peer is what the line names.
    let mut proxy = spawn(&["--listen", LOOPBACK_ANY_PORT]);
    let (_, mut stream) = proxy.connect().await;
    let resp = http_get_over_with(&mut stream, "/", &[("X-Forwarded-For", "1.2.3.4")]).await;
    assert_eq!(resp.status, 200);

    let out = proxy.kill_and_take_log();
    assert!(
        out.contains("http \"GET\" \"/\" -> 200 for 127.0.0.1:"),
        "{out}"
    );
    assert!(!out.contains("1.2.3.4"), "{out}");
}

#[tokio::test]
async fn static_flag_serves_files_from_the_directory() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("extra.txt"), b"from disk").unwrap();
    let mut proxy = spawn(&[
        "--listen",
        LOOPBACK_ANY_PORT,
        "--static",
        &dir.path().display().to_string(),
    ]);
    let (_, mut stream) = proxy.connect().await;
    let resp = http_get_over(&mut stream, "/extra.txt").await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body, b"from disk");
}

#[tokio::test]
async fn https_listener_serves_the_page() {
    let cert = fixture("rsa-cert.pem");
    let key = fixture("rsa-key.pem");
    let mut proxy = spawn(&[
        "--listen",
        LOOPBACK_ANY_PORT,
        "--tls-cert",
        cert.to_str().unwrap(),
        "--tls-key",
        key.to_str().unwrap(),
    ]);
    let (addr, tcp) = proxy.connect().await;
    // Like a browser after the one-time warning, the client takes the
    // self-signed fixture: remo-tls's --insecure-server-tls.
    let mut tls = remo_tls::ServerTls::insecure()
        .connect("localhost", tcp)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(http_get_over(&mut tls, "/").await.status, 200);

    let out = proxy.kill_and_take_log();
    assert!(
        out.contains(&format!("listening on https://{addr}")),
        "{out}"
    );
}

/// SEC-004 (audit 2026-10-22): on its own HTTPS listener the proxy knows the
/// page's scheme, so the default Origin rule refuses a plaintext Origin on
/// the same name, and the startup line says the Origin must be https.
#[tokio::test]
async fn the_https_listener_refuses_a_plaintext_origin_under_the_default_rule() {
    let cert = fixture("rsa-cert.pem");
    let key = fixture("rsa-key.pem");
    let mut proxy = spawn(&[
        "--listen",
        LOOPBACK_ANY_PORT,
        "--tls-cert",
        cert.to_str().unwrap(),
        "--tls-key",
        key.to_str().unwrap(),
    ]);
    let mut statuses = Vec::new();
    for origin in ["http://test", "https://test"] {
        let (_, tcp) = proxy.connect().await;
        let mut tls = remo_tls::ServerTls::insecure()
            .connect("localhost", tcp)
            .await
            .unwrap_or_else(|e| panic!("{e}"));
        statuses.push(raw_upgrade_status_over(&mut tls, "/ws", &[("Origin", origin)]).await);
    }
    assert_eq!(statuses, [403, 101]);

    let out = proxy.kill_and_take_log();
    let line = out
        .lines()
        .find(|l| l.contains("no --allowed-origin given"))
        .unwrap_or_else(|| panic!("no line about the default origin rule in:\n{out}"));
    assert!(
        line.ends_with(
            "no --allowed-origin given: /ws accepts only an https Origin equal to the Host \
             the request was sent to"
        ),
        "{line}"
    );
}

/// T2.6 of the proxy TLS design: a --tls-key that does not belong to its
/// --tls-cert stops the proxy before it binds, with exit 2 and a line
/// naming both files, as a missing file does (PRX-19). Under OpenSSL the
/// pair loaded and the proxy listened, failing every handshake.
#[tokio::test]
async fn a_key_that_is_not_its_certificates_exits_2_naming_both_files() {
    let cert = fixture("rsa-cert.pem");
    let key = fixture("ec-key.pem");
    let mut proxy = spawn(&[
        "--listen",
        LOOPBACK_ANY_PORT,
        "--tls-cert",
        cert.to_str().unwrap(),
        "--tls-key",
        key.to_str().unwrap(),
    ]);
    let (status, log) = exit_before_listening(&mut proxy).await;
    assert_eq!(status.code(), Some(2), "{log}");
    assert!(log.contains(cert.to_str().unwrap()), "{log}");
    assert!(log.contains(key.to_str().unwrap()), "{log}");
    assert!(!log.contains("panicked"), "{log}");
}

#[tokio::test]
async fn bind_failure_names_the_address() {
    // PRX-19: a port another process holds is an operator's mistake, not a
    // bug in the proxy, so it ends the process the way a bad flag does --
    // one line naming the address, exit 2, no backtrace.
    let holder = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = holder.local_addr().unwrap();
    let (code, _, stderr) = run(&["--listen", &addr.to_string()]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(stderr.contains(&addr.to_string()), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[tokio::test]
async fn the_binary_relays_a_websocket_session() {
    let mut proxy = spawn(&["--listen", LOOPBACK_ANY_PORT, "--allow-cidr", "127.0.0.0/8"]);
    let addr = proxy.wait_until_listening().await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    ws.send(Message::Binary(connection_request(1).into()))
        .await
        .unwrap();
    let (mut srv, _) = listener.accept().await.unwrap();
    let cr = read_tpkt(&mut srv).await;
    assert_eq!(cr, connection_request(1));
    srv.write_all(&plain_connection_confirm()).await.unwrap();
    // The frame first, then what the target wrote.
    expect_policy_frame(&mut ws).await;
    assert_eq!(expect_binary(&mut ws).await, plain_connection_confirm());
    let mut hello = [0u8; 2];
    ws.send(Message::Binary(b"hi".to_vec().into()))
        .await
        .unwrap();
    srv.read_exact(&mut hello).await.unwrap();
    assert_eq!(&hello, b"hi");
}

#[tokio::test]
async fn a_capped_session_ends_at_the_cap_and_the_lines_say_so() {
    // PRX-20: the cap's two operator-facing lines, which only the binary
    // prints and which the README states as the contract -- the startup
    // line names the cap when it is on, and the close line says which arm
    // of the relay ended the session. A misspelled reason, or the cap
    // wired to the "idle" arm's string, is invisible to every in-process
    // test, so it is asserted here against the real binary.
    const MAX: Duration = Duration::from_secs(1);
    let mut proxy = spawn(&[
        "--listen",
        LOOPBACK_ANY_PORT,
        "--allow-cidr",
        "127.0.0.0/8",
        "--max-session-duration",
        "1",
    ]);
    let addr = proxy.wait_until_listening().await;

    // The clock starts before the session does. The relay's cap runs from
    // the moment it starts copying, which is before the test reads the CC
    // back, so a clock started after that measures less than the session
    // really ran -- under parallel load by more than the slack, and the
    // assertion below failed with "the session ended after 998.553239ms,
    // before the cap". From here it can only over-measure, which is the
    // safe direction: a relay that ended the session early still shows a
    // `ran` short of the cap.
    let started = Instant::now();
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    let mut srv = accept_and_confirm(&listener, &plain_connection_confirm()).await;
    expect_policy_frame(&mut ws).await;
    assert_eq!(expect_binary(&mut ws).await, plain_connection_confirm());

    // The browser keeps sending, so every frame pushes the idle deadline
    // out and only the cap can end this session.
    let chatter = tokio::spawn(async move {
        while ws.send(Message::Binary(b"x".to_vec().into())).await.is_ok() {
            tokio::time::sleep(MAX / 5).await;
        }
    });
    tokio::time::timeout(MAX * 10, wait_for_end(&mut srv))
        .await
        .expect("the cap ends the session even while both sides talk");
    let ran = started.elapsed();
    assert!(
        ran >= MAX,
        "the session ended after {ran:?}, before the cap"
    );
    chatter.abort();

    // The relay lets go of the server's socket before it gives the browser
    // its close (BT-P1), and writes its close line after that, so the EOF
    // above does not mean the line is written yet.
    proxy.wait_for_log("session closed: ").await;
    let out = proxy.kill_and_take_log();
    let closed = out
        .lines()
        .find(|l| l.contains("session closed: "))
        .unwrap_or_else(|| panic!("no close line in:\n{out}"));
    assert!(
        closed.contains("(max duration, "),
        "the close line must name the cap as the reason: {closed}"
    );
    assert!(
        out.contains(&format!(", and after {MAX:?} however busy")),
        "the startup line must name the cap that is on:\n{out}"
    );
}

/// SIGTERM and SIGINT end the proxy at once with exit status 0 and a line
/// naming the signal (CLAUDE.md, "SIGTERM and SIGINT end the proxy"). In a
/// container the proxy is PID 1, which an unhandled SIGTERM leaves running
/// until podman kills it; outside one the default action kills it by the
/// signal, so the exit status is what tells a handled signal apart.
#[tokio::test]
async fn sigterm_and_sigint_end_the_proxy_with_status_0_and_a_line() {
    for (sig, name) in [("TERM", "SIGTERM"), ("INT", "SIGINT")] {
        let mut proxy = spawn(&["--listen", LOOPBACK_ANY_PORT, "--allow-cidr", "127.0.0.0/8"]);
        proxy.wait_until_listening().await;
        let pid = proxy.child.id().to_string();
        let sent = Command::new("kill")
            .args(["-s", sig, &pid])
            .status()
            .unwrap();
        assert!(sent.success(), "kill -s {sig} {pid}");
        let deadline = Instant::now() + BINARY_PATIENCE;
        let status = loop {
            if let Some(status) = proxy.child.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "{name}: the proxy did not exit");
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        assert_eq!(
            status.code(),
            Some(0),
            "{name}: {status:?}\n{}",
            proxy.log()
        );
        let wanted = format!("stopping on {name}");
        let deadline = Instant::now() + BINARY_PATIENCE;
        while !proxy.log().contains(&wanted) {
            assert!(
                Instant::now() < deadline,
                "{name}: no line {wanted:?} in\n{}",
                proxy.log()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// Each flag's default is said once on the short help page: a doc comment
/// that names the default beside clap's own `[default: …]` said it twice
/// (`--max-sessions-per-client`, found by the README's check of 2026-11-07).
#[test]
fn the_short_help_names_each_default_once() {
    let (code, out, _) = run(&["-h"]);
    assert_eq!(code, Some(0));
    for line in out.lines() {
        assert!(
            line.matches("default").count() <= 1,
            "a default said twice: {line}"
        );
    }
}

/// `--version` and `-V` print one line and exit 0, the convention every
/// command-line program keeps: the package's version first, and the commit
/// when the build had one (`version_line` in build.rs).
#[test]
fn version_prints_one_line_naming_the_package_version() {
    let (code, long, err) = run(&["--version"]);
    assert_eq!(code, Some(0), "{err}");
    let (code, short, _) = run(&["-V"]);
    assert_eq!(code, Some(0));
    assert_eq!(long, short);
    assert!(
        long.starts_with(concat!("remo-proxy ", env!("CARGO_PKG_VERSION")))
            && long.ends_with('\n')
            && long.lines().count() == 1,
        "{long:?}"
    );
    assert!(err.is_empty(), "nothing logged: {err}");
}
