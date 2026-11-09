//! The binary as a test spawns it: one copy of the harness `proxy_cli.rs`
//! and `proxy_logging.rs` share (PX-29, inventory 2026-10-17), which had
//! drifted apart when each kept its own.

use super::BINARY_PATIENCE;
use std::io::Read;
use std::net::SocketAddr;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;

/// A spawned proxy and everything it has logged so far. The log is drained
/// by a thread rather than read at the end, so a test can wait for a line
/// while the child keeps running.
pub struct Proxy {
    pub child: Child,
    log: Arc<Mutex<String>>,
    reader: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Proxy {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn spawn(args: &[&str]) -> Proxy {
    spawn_with_env(args, &[])
}

/// `spawn` with the child's environment changed: each variable set to its
/// value, or removed where the value is `None`, after `RUST_LOG=info`, so a
/// `RUST_LOG` here replaces it.
pub fn spawn_with_env(args: &[&str], env: &[(&str, Option<&str>)]) -> Proxy {
    let mut command = Command::new(env!("CARGO_BIN_EXE_remo-proxy"));
    command.args(args).env("RUST_LOG", "info");
    for (key, value) in env {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        };
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let log = Arc::new(Mutex::new(String::new()));
    let sink = Arc::clone(&log);
    let mut stderr = child.stderr.take().expect("stderr is piped");
    // The child writes its log to a pipe: nobody reading it until the end
    // of the test would both stall a talkative child and leave the test
    // with no way to tell that the child is up.
    let reader = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = stderr.read(&mut buf) {
            if n == 0 {
                return;
            }
            sink.lock()
                .unwrap()
                .push_str(&String::from_utf8_lossy(&buf[..n]));
        }
    });
    Proxy {
        child,
        log,
        reader: Some(reader),
    }
}

impl Proxy {
    /// Everything the child has logged so far.
    pub fn log(&self) -> String {
        self.log.lock().unwrap().clone()
    }

    /// Wait until the child says it is listening, and return the address it
    /// bound -- which is where every test here talks to it.
    ///
    /// The child is spawned on port 0 and the kernel gives it a free port
    /// while it holds the socket, so nothing can take that port in between;
    /// picking a port in the test by binding one and releasing it again left
    /// exactly that window, and anything else binding a port meanwhile --
    /// another test here, another test binary of a `make check` -- got it
    /// and the child exited with "Address already in use" before listening.
    ///
    /// The child's own line is also the one thing that says the listener is
    /// this child's. The needle is the URL the line ends with, which the
    /// warning about binding every interface does not carry.
    pub async fn wait_until_listening(&mut self) -> SocketAddr {
        let deadline = Instant::now() + BINARY_PATIENCE;
        loop {
            let log = self.log();
            if let Some(addr) = listening_addr(&log) {
                return addr;
            }
            if let Ok(Some(status)) = self.child.try_wait() {
                panic!("the proxy exited with {status} before listening:\n{log}");
            }
            assert!(
                Instant::now() < deadline,
                "the proxy never listened:\n{log}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Wait for the child's listener, then connect to it and say where.
    pub async fn connect(&mut self) -> (SocketAddr, TcpStream) {
        let addr = self.wait_until_listening().await;
        let stream = TcpStream::connect(addr)
            .await
            .unwrap_or_else(|e| panic!("connecting to {addr} failed: {e}\n{}", self.log()));
        (addr, stream)
    }

    /// Wait until `needle` shows up in the child's log, or fail with
    /// everything it did say.
    pub async fn wait_for_log(&mut self, needle: &str) -> String {
        let deadline = Instant::now() + BINARY_PATIENCE;
        loop {
            let log = self.log();
            if log.contains(needle) {
                return log;
            }
            assert!(Instant::now() < deadline, "{needle:?} never logged:\n{log}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Wait for the startup lines, then kill the child and return them:
    /// what the tests that are only about those lines need.
    pub async fn kill_and_take_log_once_listening(&mut self) -> String {
        let _ = self.wait_until_listening().await;
        self.kill_and_take_log()
    }

    /// Kill the child and return everything it logged.
    pub fn kill_and_take_log(&mut self) -> String {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // The child's last line may still be in the pipe, or halfway into
        // the reader's buffer; the reader ends at the pipe's EOF, so
        // joining it is what makes the log complete.
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        self.log()
    }
}

/// What every spawned proxy here is told to listen on: the loopback, and a
/// port the kernel picks while the child holds the socket. Nothing can take
/// that port between the choice and the bind, which is the race a port
/// chosen in the test had.
pub const LOOPBACK_ANY_PORT: &str = "127.0.0.1:0";

/// The address in the child's startup line, once it has logged one.
///
/// The binary logs the address its listener really has, which is what makes
/// `--listen 127.0.0.1:0` usable here: the kernel picks a free port for the
/// child's own socket and the child says which.
pub fn listening_addr(log: &str) -> Option<SocketAddr> {
    log.lines()
        .find_map(|l| l.split_once("listening on http"))
        .and_then(|(_, rest)| rest.trim_start_matches('s').strip_prefix("://"))
        .and_then(|addr| addr.trim().parse().ok())
}
