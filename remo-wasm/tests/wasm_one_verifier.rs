// Native-only: these read the crate's own sources and manifest. The browser
// tests are the `*_browser.rs` files, run by `wasm-pack test`.
#![cfg(not(target_arch = "wasm32"))]

//! Guard: the check of the RDP server's certificate is `remo-tls`'s, and
//! this crate keeps no copy of it.
//!
//! The browser does the server's TLS itself since
//! `docs/design/2026-10-09-browser-tls.md`, through `remo-tls`'s
//! `web::Client`, which checks the server inside the handshake by the policy
//! the proxy sends. A second copy drifts: the X.509 walker (SEC-11), the
//! pointer AND/XOR converter and the GCC Connect Response parser each did,
//! and each time the tests pointed at the copy the live path did not use.
//! This scans `src/` the way `wasm_one_annexb.rs`, `wasm_one_geometry.rs`
//! and `remo-live/tests/live_one_verifier.rs` do, and fails if the crate
//! names rustls's verifier trait or the module it lives in, installs a
//! verifier, or names a rustls client configuration at all: each is a check
//! `remo-tls` does not see. The list is the proxy's stricter one
//! (`mod one_verifier` in `remo-proxy/src/tests.rs`): the names
//! themselves and not the phrases a copy writes with them, so an alias does
//! not hide one.
//!
//! Nor does it write the policy frame the client is built from: the frame
//! is the proxy's word on how to check the server, and one made here could
//! say `insecure` whatever the proxy was told. So `src/` names neither the
//! policy type the frame is written from nor its writer, nor, outside the
//! router in `policy.rs`, the magic a frame starts with; `tunnel.rs` builds
//! `web::Client`, by a call and not only a name, outside any test module;
//! and `impl Transport for WsTransport` runs the session through the
//! tunnel, calling `tls_io::start_tls`, `tunnel.write` and
//! `tls_io::read_exact` (BT-W2, BT-D9, and BT-W2's review).
//!
//! And every socket it opens to the proxy carries this page's version marker
//! on its URL: the one `WebSocket::new` in `src/` is `transport.rs`'s, and it
//! opens `with_policy_marker`'s URL (BT-W3). Without the marker the proxy
//! refuses every session as a page from an older build, and nothing else in
//! the gate would notice the call gone. And every byte it sends that socket
//! goes through `send_raw`, which checks the socket is open and counts what
//! it sends: `Outbound::send_message` is called there and nowhere else, and
//! the browser's own `send_with_*` only in `WebSocket`'s `send_message`.
//! The page's notes to the proxy (docs/design/2026-10-21-end-reports.md)
//! are the one other way out, and text alone: `NoteOutbound::send_text` is
//! called in `send_note` and nowhere else, and `WebSocket`'s `send_text`
//! calls the browser's `send_with_str` and no send of bytes, so the binary
//! path keeps its one crossing.
//! And every socket is opened under core's deadline, through
//! `WsTransport::open`, a redirect's included (BR-50).
//!
//! It keys on code, not comments or the contents of literals, so a comment
//! or a message may still name what moved.
//! A text scan cannot see through an alias, so the manifest is read as
//! well, as cargo reads it: this crate names neither `rustls` nor `tokio-rustls` in any table,
//! dev-dependencies included, which keeps them out of `src/` and the tests
//! under any name. The TLS peer the tests drive the tunnel against is
//! `remo-tls`'s own `testing::FixtureServer`, for that reason.

use std::fs;
use std::path::{Path, PathBuf};

#[path = "../../remo-tls/tests/support/manifests.rs"]
mod manifests;

use manifests::{manifest_text, mirrored, mutated, package, workspace, Package};

/// Every `.rs` file under `src/`, with its text.
fn crate_sources() -> Vec<(PathBuf, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut pending = vec![root];
    let mut out = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).expect("readable source dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&path).expect("readable source file");
                out.push((path, text));
            }
        }
    }
    assert!(!out.is_empty(), "no sources found to scan");
    out
}

/// What a second check would have to name: rustls's verifier trait, the
/// module it lives in, the call that installs a verifier, and the client
/// configuration a verifier goes into. None has a use here but a check of
/// its own, since `remo-tls` builds the one client configuration the
/// browser handshakes with.
const FORBIDDEN: &[&str] = &[
    "ServerCertVerifier",
    "client::danger",
    "with_custom_certificate_verifier",
    "ClientConfig",
];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `text` as the compiler reads it, so that a comment or a string naming an
/// item is not taken for the item: comments gone, a trailing `//` one and a
/// block one included, char literals emptied, and with `strings` false the
/// contents of every string literal too. A `//` inside a string (a `ws://`
/// URL) starts no comment, and a `"` inside a char literal or a raw string
/// starts no string.
fn lexed(text: &str, strings: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let at = |i: usize| chars.get(i).copied();
    while let Some(c) = at(i) {
        // A raw string's `r` may follow the `b` of a raw byte string, and no
        // other word character.
        let mut before = out.chars().rev();
        let word_before = match before.next() {
            Some('b') => before.next().is_some_and(is_word),
            other => other.is_some_and(is_word),
        };
        if c == '/' && at(i + 1) == Some('/') {
            while at(i).is_some_and(|c| c != '\n') {
                i += 1;
            }
        } else if c == '/' && at(i + 1) == Some('*') {
            // Block comments nest in Rust.
            let mut depth = 0;
            while let Some(c) = at(i) {
                if c == '/' && at(i + 1) == Some('*') {
                    depth += 1;
                    i += 2;
                } else if c == '*' && at(i + 1) == Some('/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            out.push(' ');
        } else if c == '"' {
            out.push('"');
            i += 1;
            while let Some(c) = at(i) {
                i += 1;
                if c == '"' {
                    break;
                }
                if strings {
                    out.push(c);
                }
                if c == '\\' {
                    if let Some(escaped) = at(i) {
                        if strings {
                            out.push(escaped);
                        }
                        i += 1;
                    }
                }
            }
            out.push('"');
        } else if c == 'r' && !word_before && matches!(at(i + 1), Some('"' | '#')) {
            // A raw string, `r"…"` or `r#"…"#`, has no escapes and ends only
            // at a quote with as many hashes after it as it opened with.
            let hashes = chars[i + 1..].iter().take_while(|c| **c == '#').count();
            if at(i + 1 + hashes) != Some('"') {
                out.push(c);
                i += 1;
                continue;
            }
            out.push_str("r\"");
            i += hashes + 2;
            let close: String = std::iter::once('"')
                .chain("#".repeat(hashes).chars())
                .collect();
            while at(i).is_some() {
                if chars[i..]
                    .iter()
                    .take(close.len())
                    .copied()
                    .eq(close.chars())
                {
                    i += close.len();
                    break;
                }
                if strings {
                    out.push(chars[i]);
                }
                i += 1;
            }
            out.push('"');
        } else if c == '\'' && (at(i + 1) == Some('\\') || at(i + 2) == Some('\'')) {
            // A char literal; a `'` that is neither is a lifetime or a label.
            let end = (i + 2..chars.len())
                .find(|&j| chars[j] == '\'' && (at(i + 1) != Some('\\') || j > i + 2))
                .unwrap_or(chars.len() - 1);
            out.push_str("''");
            i = end + 1;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// `text`'s code: comments and the contents of literals gone.
fn code(text: &str) -> String {
    lexed(text, false)
}

/// Which of `words` `text` has in code, each starting a word, so that
/// `danger::ServerCertVerifier` is found and a type named
/// `MyServerCertVerifier` is not.
fn named(text: &str, words: &[&'static str]) -> Vec<&'static str> {
    let code = code(text);
    words
        .iter()
        .filter(|word| {
            code.match_indices(*word)
                .any(|(at, _)| !code[..at].chars().next_back().is_some_and(is_word))
        })
        .copied()
        .collect()
}

/// The words of a second check that `text` has in code.
fn second_checks(text: &str) -> Vec<&'static str> {
    named(text, FORBIDDEN)
}

/// What a wasm that wrote its own policy frame would have to name: the
/// policy type a frame is written from, and its writer. Both are in
/// `remo-tls`'s base, which this crate builds, so only this scan keeps
/// them out.
const FRAME_WRITERS: &[&str] = &["ServerTls", "policy_frame"];

/// `text` before its first test module: everything from a `#[cfg(test)]`
/// or `#[cfg(all(test, …))]` attribute on is code only `cargo test` builds,
/// which a session never runs.
fn non_test(text: &str) -> &str {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let attribute = line.trim_start();
        if attribute.starts_with("#[cfg(")
            && attribute
                .split(|c: char| !is_word(c))
                .any(|word| word == "test")
        {
            return &text[..at];
        }
        at += line.len();
    }
    text
}

/// Whether `code` calls `call`: an occurrence of it that does not end a
/// longer name, so that `tunnel.write(` is not found in `my_tunnel.write(`.
fn calls(code: &str, call: &str) -> bool {
    code.match_indices(call)
        .any(|(at, _)| !code[..at].chars().next_back().is_some_and(is_word))
}

/// Whether `text`'s code outside its test modules builds `web::Client`:
/// calls `Client::new(` as `remo_tls::web::Client`, or as the `Client`
/// or `web::Client` that a `use remo_tls::web::Client;` or a
/// `use remo_tls::web;` brings in. A name is not enough: an unused
/// import or alias of it compiles without a warning (BT-W2's review).
fn builds_web_client(text: &str) -> bool {
    let code = code(non_test(text));
    code.match_indices("Client::new(").any(|(at, _)| {
        let before = &code[..at];
        let path_ends = |prefix: &str| {
            before.strip_suffix(prefix).is_some_and(|rest| {
                !rest
                    .chars()
                    .next_back()
                    .is_some_and(|c| is_word(c) || c == ':')
            })
        };
        path_ends("remo_tls::web::")
            || (path_ends("web::") && code.contains("use remo_tls::web;"))
            || (path_ends("") && code.contains("use remo_tls::web::Client;"))
    })
}

/// The body of the first block that follows `header` in `code`, braces
/// balanced, or `None` without one. `code` has no comments or literals, so
/// every brace in it is one.
fn block_after(code: &str, header: &str) -> Option<String> {
    block_span(code, header).map(|(start, end)| code[start..end].to_string())
}

/// Where in `code` the body of the first block after `header` lies, braces
/// excluded, as [`block_after`] finds it.
fn block_span(code: &str, header: &str) -> Option<(usize, usize)> {
    let start = code.find(header)?;
    let open = start + code[start..].find('{')?;
    let mut depth = 0usize;
    for (at, c) in code[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((open + 1, open + at));
                }
            }
            _ => {}
        }
    }
    None
}

/// `code` with the body of the first block after `header` taken out.
fn without_block(code: &str, header: &str) -> String {
    match block_span(code, header) {
        Some((start, end)) => format!("{}{}", &code[..start], &code[end..]),
        None => code.to_string(),
    }
}

/// How many times `code` calls `name`: each occurrence that does not end a
/// longer name and is not the `fn` that defines it.
fn call_count(code: &str, name: &str) -> usize {
    code.match_indices(name)
        .filter(|(at, _)| {
            let before = &code[..*at];
            !before.chars().next_back().is_some_and(is_word)
                && !before
                    .trim_end()
                    .strip_suffix("fn")
                    .is_some_and(|rest| !rest.chars().next_back().is_some_and(is_word))
        })
        .count()
}

/// What hands anything to the socket, the block each may be called in, and
/// the file that block is in. `Outbound::send_message` has one caller,
/// `send_raw`, which puts the open check and the meter in front of it
/// (BT-W1); and the browser's own `send_with_*` has one, `WebSocket`'s
/// `send_message`. A call anywhere else sends past both: to a socket that
/// discards it and logs an error, counted or not as it happens. A note's
/// text has its own: `NoteOutbound::send_text` is called by `send_note`,
/// which puts the open check in front of it, and `WebSocket`'s `send_text`
/// calls `send_with_str` alone ([`NOTE_BLOCK`]).
const SOCKET_SENDS: &[(&str, &str, &str)] = &[
    ("send_message(", "fn send_raw", "socket.rs"),
    ("send_text(", "fn send_note", "socket.rs"),
    ("send_with_str(", NOTE_BLOCK, "transport.rs"),
    ("send_with_", "impl Outbound for WebSocket", "transport.rs"),
];

/// The block that hands a note's text to the browser. Its `send_with_str(`
/// is the one `send_with_` allowed outside `impl Outbound for WebSocket`,
/// so a send of bytes there is still a stray one.
const NOTE_BLOCK: &str = "impl NoteOutbound for WebSocket";

/// `code` with the `send_with_str(` calls in [`NOTE_BLOCK`] taken out, and
/// every other call there kept.
fn without_note_text_sends(code: &str) -> String {
    match block_span(code, NOTE_BLOCK) {
        Some((start, end)) => format!(
            "{}{}{}",
            &code[..start],
            code[start..end].replace("send_with_str(", ""),
            &code[end..]
        ),
        None => code.to_string(),
    }
}

/// Which of [`SOCKET_SENDS`]' calls `text` makes outside the block allowed
/// it, outside its test modules, comments and literals.
fn stray_sends(text: &str) -> Vec<&'static str> {
    let code = code(non_test(text));
    SOCKET_SENDS
        .iter()
        .filter(|(call, allowed, _)| {
            let mut rest = without_block(&code, allowed);
            if *call == "send_with_" {
                rest = without_note_text_sends(&rest);
            }
            call_count(&rest, call) > 0
        })
        .map(|(call, _, _)| *call)
        .collect()
}

/// What `impl Transport for WsTransport` calls to run core's session over
/// the tunnel the frame made: `start_tls` builds the tunnel from the
/// router's frame, `send` encrypts through it, and `recv_exact` reads
/// through it. A transport that read the socket directly, or wrote a PDU
/// to it in clear, would compile and pass every other native test.
const TRANSPORT_CALLS: &[&str] = &["tls_io::start_tls(", "tunnel.write(", "tls_io::read_exact("];

/// Which of [`TRANSPORT_CALLS`] `text`'s `impl Transport for WsTransport`
/// does not make, outside its test modules: all of them without the block.
fn transport_calls_missing(text: &str) -> Vec<&'static str> {
    let code = code(non_test(text));
    let block = block_after(&code, "impl Transport for WsTransport").unwrap_or_default();
    TRANSPORT_CALLS
        .iter()
        .filter(|call| !calls(&block, call))
        .copied()
        .collect()
}

/// What a frame put together by hand would need instead of the writer: the
/// magic it starts with, by name or by its bytes. Only the router in
/// `policy.rs` reads the magic, to tell the proxy's first message from a
/// TPKT; a text scan cannot see every spelling of four bytes, so this
/// takes the two a frame is likely written with.
const FRAME_BYTES: &[&str] = &["MAGIC", "rrpf"];

/// Which of [`FRAME_BYTES`] `text` has outside its comments, each starting
/// a word, string contents included, where `rrpf` would be.
fn frame_bytes(text: &str) -> Vec<&'static str> {
    let code = lexed(text, true);
    FRAME_BYTES
        .iter()
        .filter(|word| calls(&code, word))
        .copied()
        .collect()
}

#[test]
fn the_server_certificate_check_is_not_defined_here() {
    let mut found = Vec::new();
    for (path, text) in crate_sources() {
        for words in second_checks(&text) {
            found.push(format!("{} has `{words}`", path.display()));
        }
    }
    assert!(
        found.is_empty(),
        "the server certificate check lives in remo-tls: {}",
        found.join(", ")
    );
}

/// A frame written here would be a policy the proxy never sent, and the
/// client would check the server by it: by the writer, or by hand from the
/// magic, which only the router may read.
#[test]
fn the_policy_frame_is_never_written_here() {
    let mut found = Vec::new();
    for (path, text) in crate_sources() {
        let mut words = named(&text, FRAME_WRITERS);
        if !path.ends_with("policy.rs") {
            words.extend(frame_bytes(&text));
        }
        for word in words {
            found.push(format!("{} has `{word}`", path.display()));
        }
    }
    assert!(
        found.is_empty(),
        "the policy frame is the proxy's, read as it came: {}",
        found.join(", ")
    );
}

/// The other half of the guard: with no check here, the browser has to be
/// dialling through `remo-tls`'s `web::Client`, or it would dial through
/// nothing. Any `remo_tls::` path was enough until BT-D9, and the
/// frame's magic in `policy.rs` was one, so a transport that bypassed the
/// client passed; a name was enough until BT-W2's review, and the import in
/// `tunnel.rs` is one that stays whatever the code around it does. So the
/// tunnel has to build the client, and the transport has to go through the
/// tunnel for every byte of the session.
#[test]
fn the_browser_dials_through_remo_tls() {
    let sources = crate_sources();
    let source = |file: &str| {
        sources
            .iter()
            .find(|(path, _)| path.ends_with(file))
            .map(|(_, text)| text.as_str())
            .unwrap_or_else(|| panic!("no src/{file}"))
    };
    assert!(
        builds_web_client(source("tunnel.rs")),
        "tunnel.rs does not build remo_tls's web::Client outside a test module"
    );
    assert_eq!(
        transport_calls_missing(source("transport.rs")),
        Vec::<&str>::new(),
        "impl Transport for WsTransport does not run the session through the tunnel"
    );
}

/// How a socket to the proxy is opened, and the one spelling of it that
/// carries the page's version marker (BT-W3): `with_policy_marker`'s URL,
/// opened in `transport.rs`, which every socket of a session, a redirect's
/// included, goes through.
const SOCKET_OPEN: &str = "WebSocket::new(";
const MARKED_SOCKET_OPEN: &str = "WebSocket::new(&with_policy_marker(";

/// Every socket `text` opens outside its test modules, each as `marked` or
/// not, in the order the code has them.
fn socket_opens(text: &str) -> Vec<bool> {
    let code = code(non_test(text));
    code.match_indices(SOCKET_OPEN)
        .map(|(at, _)| code[at..].starts_with(MARKED_SOCKET_OPEN))
        .collect()
}

/// The proxy closes a socket whose URL lacks the version marker, as a page
/// from an older build; so a session whose socket was opened without it is
/// refused, every one of them, and no other gate would say why. The marker
/// is added in one place, so there is one socket open in `src/`, and it is
/// that one.
#[test]
fn every_socket_to_the_proxy_carries_the_version_marker() {
    let mut opens = Vec::new();
    for (path, text) in crate_sources() {
        for marked in socket_opens(&text) {
            let file = path.file_name().unwrap().to_string_lossy().into_owned();
            opens.push((file, marked));
        }
    }
    assert_eq!(
        opens,
        vec![("transport.rs".to_string(), true)],
        "the one socket open in src/ is transport.rs's, of \
         `{MARKED_SOCKET_OPEN}url))`"
    );
}

/// Every byte for the proxy goes through `send_raw`, the one place that
/// checks the socket is open and counts what it sends, and from there
/// through `WebSocket`'s `send_message`, the one place that calls the
/// browser's send. The two blocks exist and make their calls, so that the
/// scan for calls elsewhere is not a scan of nothing.
#[test]
fn every_send_to_the_proxy_goes_through_send_raw() {
    let mut stray = Vec::new();
    for (path, text) in crate_sources() {
        for call in stray_sends(&text) {
            stray.push(format!("{} calls `{call}`", path.display()));
        }
    }
    assert!(
        stray.is_empty(),
        "a send past send_raw's open check and meter: {}",
        stray.join(", ")
    );

    let sources = crate_sources();
    for (call, allowed, file) in SOCKET_SENDS {
        let text = sources
            .iter()
            .find(|(path, _)| path.ends_with(file))
            .map(|(_, text)| text.as_str())
            .unwrap_or_else(|| panic!("no src/{file}"));
        let block = block_after(&code(non_test(text)), allowed).unwrap_or_default();
        assert_eq!(
            call_count(&block, call),
            1,
            "{file}'s `{allowed}` calls `{call}` once"
        );
    }
}

/// The block every socket of a session is opened through, under core's
/// `CONNECT_TIMEOUT` (WASM-14): the first login's and every redirect's.
const TIMED_OPEN: &str = "pub async fn open(";

/// Every call outside its test modules that opens a socket with no
/// deadline: `WsTransport::connect` anywhere, or `Self::connect` outside
/// [`TIMED_OPEN`]. A proxy that accepts the TCP connection and says nothing
/// would leave such a session connecting for ever (BR-50).
fn untimed_opens(text: &str) -> Vec<&'static str> {
    let code = code(non_test(text));
    let mut found = Vec::new();
    if call_count(&code, "WsTransport::connect(") > 0 {
        found.push("WsTransport::connect(");
    }
    if call_count(&without_block(&code, TIMED_OPEN), "Self::connect(") > 0 {
        found.push("Self::connect(");
    }
    found
}

/// Every socket to the proxy is opened under a deadline, a redirect's
/// included (BR-50: nothing tested `BrowserHost::reconnect`'s timeout),
/// and the one open that has it does open one.
#[test]
fn every_socket_to_the_proxy_is_opened_under_a_deadline() {
    let mut stray = Vec::new();
    for (path, text) in crate_sources() {
        for call in untimed_opens(&text) {
            stray.push(format!("{} calls `{call}`", path.display()));
        }
    }
    assert!(
        stray.is_empty(),
        "a socket opened with no deadline: {}",
        stray.join(", ")
    );

    let sources = crate_sources();
    let transport = sources
        .iter()
        .find(|(path, _)| path.ends_with("transport.rs"))
        .map(|(_, text)| code(non_test(text)))
        .expect("src/transport.rs");
    let block = block_after(&transport, TIMED_OPEN).unwrap_or_default();
    assert_eq!(
        call_count(&block, "Self::connect("),
        1,
        "`{TIMED_OPEN}` opens the socket"
    );
    assert_eq!(call_count(&block, "opened_within("), 1, "under a deadline");
}

/// The scan finds a deadline-less open and leaves the timed one, test
/// modules and comments alone.
#[test]
fn the_open_scan_finds_an_open_with_no_deadline_and_nothing_else() {
    let timed =
        "impl WsTransport {\n    pub async fn open(url: &str) -> Result<Self, String> {\n        \
                 opened_within(T, Self::connect(url)).await\n    }\n}\n";
    assert_eq!(untimed_opens(timed), Vec::<&str>::new());
    let commented = format!("{timed}// WsTransport::connect(url) is the untimed one\n");
    assert_eq!(untimed_opens(&commented), Vec::<&str>::new());
    let in_tests =
        format!("{timed}#[cfg(test)]\nmod tests {{ fn t() {{ WsTransport::connect(u); }} }}\n");
    assert_eq!(untimed_opens(&in_tests), Vec::<&str>::new());
    let reconnect = "async fn reconnect() { with_timeout(T, WsTransport::connect(u)).await }";
    assert_eq!(untimed_opens(reconnect), ["WsTransport::connect("]);
    let inside = timed.replace("pub async fn open(", "pub async fn other(");
    assert_eq!(untimed_opens(&inside), ["Self::connect("]);
}

/// The send scan is shown to find a send past `send_raw`, by method or by
/// path, and the browser's send past `send_message`, and to leave the
/// allowed blocks, the definitions, comments, strings and test modules
/// alone.
#[test]
fn the_send_scan_finds_a_send_past_send_raw_and_nothing_else() {
    let socket = r#"
        pub trait Outbound {
            fn is_open(&self) -> bool;
            fn send_message(&self, bytes: &[u8]) -> Result<(), RdpError>;
        }
        pub fn send_raw<S: Outbound>(socket: &S, t: &Traffic, b: &[u8]) -> Result<(), RdpError> {
            if !socket.is_open() { return Ok(()); }
            socket.send_message(b)?;
            Ok(())
        }
    "#;
    let transport = r#"
        impl Outbound for WebSocket {
            fn is_open(&self) -> bool { self.ready_state() == WebSocket::OPEN }
            fn send_message(&self, bytes: &[u8]) -> Result<(), RdpError> {
                self.send_with_array_buffer(&Uint8Array::from(bytes).buffer())
                    .map_err(|e| RdpError::Io(format!("{e:?}")))
            }
        }
        // A send_message( in a comment, a "send_with_" in a string.
        let s = "self.send_with_str(x); send_message(";
        #[cfg(test)]
        mod tests { fn t(ws: &WebSocket) { ws.send_message(b"x").unwrap(); } }
    "#;
    assert_eq!(stray_sends(socket), Vec::<&str>::new());
    assert_eq!(stray_sends(transport), Vec::<&str>::new());

    let past_send_raw = "fn send(&mut self) -> R { self.ws().send_message(&records) }";
    assert_eq!(stray_sends(past_send_raw), vec!["send_message("]);
    let by_path = "fn send(ws: &WebSocket) -> R { Outbound::send_message(ws, b\"x\") }";
    assert_eq!(stray_sends(by_path), vec!["send_message("]);
    let past_send_message = "fn send(&mut self) { let _ = self.ws().send_with_u8_array(data); }";
    assert_eq!(stray_sends(past_send_message), vec!["send_with_"]);
    let both_in_one_file = format!("{socket}\n{past_send_message}");
    assert_eq!(stray_sends(&both_in_one_file), vec!["send_with_"]);
}

/// The scan holds a note to text through its one path: `send_with_str` in
/// the note block is allowed and a send of bytes there is not, and
/// `send_text` and `send_with_str` anywhere else are strays.
#[test]
fn the_send_scan_holds_a_note_to_text_through_send_note() {
    let socket = r#"
        pub fn send_note<S: NoteOutbound + ?Sized>(socket: &S, text: &str) -> R {
            if !socket.is_open() { return Ok(()); }
            socket.send_text(&note_message(text))
        }
    "#;
    let transport = r#"
        impl NoteOutbound for WebSocket {
            fn send_text(&self, text: &str) -> Result<(), RdpError> {
                self.send_with_str(text).map_err(|e| RdpError::Io(js_error_text(&e)))
            }
        }
    "#;
    assert_eq!(stray_sends(socket), Vec::<&str>::new());
    assert_eq!(stray_sends(transport), Vec::<&str>::new());

    let bytes_in_the_note_block = r#"
        impl NoteOutbound for WebSocket {
            fn send_text(&self, text: &str) -> Result<(), RdpError> {
                self.send_with_u8_array(text.as_bytes()).map_err(|e| RdpError::Io(e))
            }
        }
    "#;
    assert_eq!(stray_sends(bytes_in_the_note_block), vec!["send_with_"]);
    let past_send_note = r#"fn note(&self) { let _ = self.ws.send_text("NOTE: x"); }"#;
    assert_eq!(stray_sends(past_send_note), vec!["send_text("]);
    let text_past_the_block = r#"fn note(&self) { let _ = self.ws.send_with_str("x"); }"#;
    assert_eq!(
        stray_sends(text_past_the_block),
        vec!["send_with_str(", "send_with_"]
    );
}

/// The scan is shown to tell a marked open from an unmarked one, and to
/// leave a comment and a test module alone.
#[test]
fn the_scan_tells_a_marked_socket_from_an_unmarked_one() {
    let marked = "let ws = WebSocket::new(&with_policy_marker(url))?;";
    assert_eq!(socket_opens(marked), vec![true]);
    let unmarked = "let ws = web_sys::WebSocket::new(url)?;";
    assert_eq!(socket_opens(unmarked), vec![false]);
    // A trailing comment opens nothing, and a `//` in a URL ends no line.
    let trailing = "let ws = WebSocket::new(&with_policy_marker(url))?; // was WebSocket::new(url)";
    assert_eq!(socket_opens(trailing), vec![true]);
    let in_a_string = r#"let u = "ws://p/ws"; let ws = WebSocket::new(u)?;"#;
    assert_eq!(socket_opens(in_a_string), vec![false]);
    let elsewhere = r#"
        // WebSocket::new(url) once opened the socket here.
        fn open() { let _ = WebSocket::new(&with_policy_marker(url)); }
        #[cfg(test)]
        mod tests { fn t() { let _ = WebSocket::new("ws://x"); } }
    "#;
    assert_eq!(socket_opens(elsewhere), vec![true]);
}

/// The TLS crates a second check would be written with.
const TLS_CRATES: &[&str] = &["rustls", "tokio-rustls"];

/// Where this crate names one of [`TLS_CRATES`]: an entry in any dependency
/// table at all, dev and build tables and their target forms included,
/// under any name. Read by cargo (`manifests`): the line reader this
/// replaced was shown each form it knew of, and still missed a root-level
/// dotted `target.<cfg>.dependencies.rustls` and an inline
/// `dependencies = { ... }` under a target (BT-D10).
fn tls_crates_named(members: &[Package]) -> Vec<String> {
    package(members, "remo-wasm")
        .dependencies
        .iter()
        .filter(|d| TLS_CRATES.contains(&d.package.as_str()))
        .map(|d| d.at())
        .collect()
}

/// With neither crate named anywhere, `src/` and the tests cannot name them
/// under any alias, which the text scan above could not rule out
/// (`use rustls::ClientConfig as C`).
#[test]
fn the_tls_crates_are_named_nowhere_in_the_manifest() {
    assert_eq!(
        tls_crates_named(&workspace()),
        Vec::<String>::new(),
        "rustls and tokio-rustls belong to remo-tls; the browser's TLS is its \
         web::Client, and its tests' peer is its testing::FixtureServer"
    );
}

/// The reading is shown to find each way a dependency is given, in a
/// normal table and in a dev-dependency one alike, each a manifest cargo
/// takes, read from a mirror of the workspace. Every form missed is listed,
/// not only the first.
#[test]
fn the_manifest_reading_finds_each_way_of_naming_a_dependency() {
    let real = manifest_text("remo-wasm");
    let in_dependencies = |entry: &str| {
        mutated(
            &real,
            "[dependencies]\n",
            &format!("[dependencies]\n{entry}"),
        )
    };
    let forms: Vec<(&str, String, &str)> = vec![
        (
            "an inline table",
            in_dependencies("rustls = { version = \"0.23\" }\n"),
            "rustls in [dependencies]",
        ),
        (
            "a rename",
            in_dependencies("tls = { package = 'rustls', version = '0.23' }\n"),
            "tls (rustls) in [dependencies]",
        ),
        (
            "a dotted key",
            in_dependencies("rustls.version = \"0.23\"\n"),
            "rustls in [dependencies]",
        ),
        (
            "a dotted rename",
            in_dependencies("tls.package = \"rustls\"\ntls.version = \"0.23\"\n"),
            "tls (rustls) in [dependencies]",
        ),
        (
            "a rename across a multi-line inline table",
            in_dependencies("tls = {\n    package = \"rustls\",\n    version = \"0.23\",\n}\n"),
            "tls (rustls) in [dependencies]",
        ),
        (
            "a header with a comment",
            format!("{real}\n[dev-dependencies] # the tests' own\nrustls = \"0.23\"\n"),
            "rustls in [dev-dependencies]",
        ),
        (
            "a header with spaces around its dots",
            format!("{real}\n[ build-dependencies . \"tokio-rustls\" ]\nversion = \"0.26\"\n"),
            "tokio-rustls in [build-dependencies]",
        ),
        (
            "a root-level dotted key",
            format!("target.'cfg(unix)'.dependencies.rustls.version = \"0.23\"\n{real}"),
            "rustls in [target.cfg(unix).dependencies]",
        ),
        (
            "an inline dependency table under a target",
            format!("{real}\n[target.'cfg(unix)']\ndependencies = {{ tokio-rustls = \"0.26\" }}\n"),
            "tokio-rustls in [target.cfg(unix).dependencies]",
        ),
    ];
    let missed: Vec<String> = forms
        .iter()
        .filter_map(|(form, text, named)| {
            let found = tls_crates_named(&mirrored(&[("remo-wasm", text)]));
            (found != [*named]).then(|| format!("{form}: {found:?}"))
        })
        .collect();
    assert!(missed.is_empty(), "missed: {missed:#?}");
}

/// The frame scan is shown to name a frame written here, and to leave the
/// frame's reader, comments and look-alike names alone.
#[test]
fn the_frame_scan_names_a_frame_written_here_and_nothing_else() {
    let written = r#"
        let frame = remo_tls::ServerTls::insecure()
            .policy_frame(&host)
            .map(|frame| frame.bytes);
    "#;
    assert_eq!(named(written, FRAME_WRITERS), FRAME_WRITERS.to_vec());
    // BT-W2's review: a frame made of the magic by hand needs neither name,
    // and is seen by the magic, by its name or its bytes in a string.
    let by_hand = "let frame = [&remo_tls::MAGIC[..], &[1, 0, 9]].concat();";
    assert_eq!(frame_bytes(by_hand), vec!["MAGIC"]);
    let in_bytes = r#"let frame = [&b"rrpf"[..], &[1, 0, 9]].concat();"#;
    assert_eq!(frame_bytes(in_bytes), vec!["rrpf"]);
    let not_a_frame = r#"
        // The magic, MAGIC, is `rrpf`.
        const NO_MAGIC_HERE: u8 = 0;
        /* rrpf in a block comment */
    "#;
    assert_eq!(frame_bytes(not_a_frame), Vec::<&str>::new());

    let innocent = r#"
        // The ServerTls policy_frame writes is the proxy's.
        let tunnel = Tunnel::new(&frame)?;
        struct MyServerTls;
        fn route_policy_frame() {}
    "#;
    assert_eq!(named(innocent, FRAME_WRITERS), Vec::<&str>::new());
}

/// The dial check is shown to take a call of `web::Client::new` in each of
/// its spellings, in code a session runs, and nothing else: not the
/// frame's magic, which the check before BT-D9 took, not a name alone,
/// which the check before BT-W2's review took, not a comment, a string or a
/// test module.
#[test]
fn the_dial_check_takes_a_call_of_web_client_and_nothing_else() {
    let dials = [
        "use remo_tls::web::Client;\nfn new(f: &[u8]) { Client::new(f); }\n",
        "use remo_tls::web;\nfn new(f: &[u8]) { web::Client::new(f); }\n",
        "fn new(f: &[u8]) { remo_tls::web::Client::new(f); }\n",
        // A `//`, a `"` or a `/*` inside a literal hides nothing after it.
        "let u = \"ws://h\"; let c = remo_tls::web::Client::new(&f);\n",
        "let q = '\"'; let c = remo_tls::web::Client::new(&f);\n",
        "let r = r#\"a \"b\" // /* c\"#; let c = remo_tls::web::Client::new(&f);\n",
        "let e = '\\''; let c = remo_tls::web::Client::new(&f);\n",
        // A raw byte string has no escapes: its backslash ends nothing.
        "let b = br\"\\\"; let c = remo_tls::web::Client::new(&f);\n",
        // The test module is cut where it starts and not before.
        "use remo_tls::web::Client;\nfn n() { Client::new(f); }\n#[cfg(test)]\nmod tests {}\n",
    ];
    let missed: Vec<&str> = dials
        .into_iter()
        .filter(|source| !builds_web_client(source))
        .collect();
    assert!(missed.is_empty(), "not taken for a dial: {missed:#?}");

    let bypasses = [
        // Every source can name the crate and still dial through nothing.
        "if data[..4] == remo_tls::MAGIC { route(data) }\n",
        "// remo_tls::web::Client::new(f) is the browser's client\n",
        "pub fn x() {}\n#[cfg(test)]\nmod tests {\n    fn t() { remo_tls::web::Client::new(f); }\n}\n",
        "pub fn x() {}\n#[cfg(all(test, not(target_arch = \"wasm32\")))]\n\
         mod tests {\n    fn t() { remo_tls::web::Client::new(f); }\n}\n",
        "use remo_tls::web;\nfn new() -> web::Other { todo!() }\n",
        // BT-W2's review: a name is not a use.
        "fn x() {} // remo_tls::web::Client::new(&frame)\n",
        "fn x() {} /* remo_tls::web::Client::new(&frame) */\n",
        "let s = \"remo_tls::web::Client::new(\";\n",
        "let s = r#\"remo_tls::web::Client::new(\"#;\n",
        "pub use remo_tls::web::Client as Unused;\n",
        "pub type Unused = remo_tls::web::Client;\n",
        "use remo_tls::web::Client;\nstruct Tunnel { client: Client }\n",
        // Another `Client`, or one of another crate's `web`.
        "use remo_tls::web::Client;\nfn n() { MyClient::new(f); }\n",
        "use remo_tls::web;\nfn n() { other::web::Client::new(f); }\n",
        "fn n() { Client::new(f); }\n",
    ];
    let passed: Vec<&str> = bypasses
        .into_iter()
        .filter(|source| builds_web_client(source))
        .collect();
    assert!(passed.is_empty(), "taken for a dial: {passed:#?}");
}

/// The transport check is shown to find each call in the impl and nowhere
/// else: not in a comment, a string, another block or a test module.
#[test]
fn the_transport_check_finds_the_calls_in_the_impl_alone() {
    let whole = r#"
        impl Transport for WsTransport {
            async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
                if let Some(tunnel) = self.tunnel.as_mut() {
                    let records = tunnel.write(data)?;
                    return send_raw(self.ws(), &self.traffic, &records);
                }
                send_raw(self.ws(), &self.traffic, data)
            }
            async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
                let s = "}"; // a brace in a string or a comment: }
                tls_io::read_exact(&mut self.inbound, tunnel, n, &mut |b| send(b)).await
            }
            async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
                let (tunnel, key) = tls_io::start_tls(&mut self.inbound, &frame, &mut s).await?;
                Ok(key)
            }
        }
    "#;
    assert_eq!(transport_calls_missing(whole), Vec::<&str>::new());

    // The read goes to the socket, its call left in a trailing comment.
    let raw_read = whole.replace(
        "tls_io::read_exact(&mut self.inbound, tunnel, n, &mut |b| send(b)).await",
        "self.inbound.recv_exact(n).await // tls_io::read_exact(",
    );
    assert_eq!(
        transport_calls_missing(&raw_read),
        vec!["tls_io::read_exact("]
    );
    // The PDU goes out in clear, the write left in a string.
    let clear_send = whole.replace("tunnel.write(data)?", "\"tunnel.write(\"");
    assert_eq!(transport_calls_missing(&clear_send), vec!["tunnel.write("]);
    // The calls made outside the impl, or under another name.
    let elsewhere = format!(
        "fn helper() {{ tls_io::start_tls(a, b, c); }}\n{}",
        whole.replace("tls_io::start_tls(", "my_tls_io::start_tls(")
    );
    assert_eq!(
        transport_calls_missing(&elsewhere),
        vec!["tls_io::start_tls("]
    );
    let in_tests = format!("#[cfg(test)]\nmod tests {{\n{whole}\n}}\n");
    assert_eq!(transport_calls_missing(&in_tests), TRANSPORT_CALLS.to_vec());
}

/// A guard that passes on a copy it cannot see is worse than none, so the
/// scan is shown to name each thing it refuses, under an alias too, and to
/// leave comments and look-alike names alone.
#[test]
fn the_scan_names_a_second_check_and_nothing_else() {
    let copy = r#"
        #[derive(Debug)]
        struct AnyCert;
        impl rustls::client::danger::ServerCertVerifier for AnyCert {}
        fn config() -> rustls::ClientConfig {
            rustls::ClientConfig::builder()
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(AnyCert))
                .with_no_client_auth()
        }
    "#;
    assert_eq!(second_checks(copy), FORBIDDEN.to_vec());

    let aliased_config = r#"
        use rustls::ClientConfig as Cc;
        let config = Cc::builder();
    "#;
    assert!(
        second_checks(aliased_config).contains(&"ClientConfig"),
        "{:?}",
        second_checks(aliased_config)
    );

    let innocent = r#"
        // The ServerCertVerifier for --server-pin is remo-tls's, and so
        // are with_custom_certificate_verifier and ClientConfig::builder.
        trait MyServerCertVerifier {}
        impl MyServerCertVerifier for Thing {}
        let tunnel = Tunnel::new(&frame)?;
    "#;
    assert_eq!(second_checks(innocent), Vec::<&str>::new());
}
