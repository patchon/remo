//! Guard: every direct dependency must be referenced by the crate's own code.
//!
//! An unused entry in `[dependencies]` still costs a resolved version, a build
//! and, when the same crate arrives at a different version through another
//! dependency, a duplicate in the tree. cargo-machete is not installed here, so
//! this test does the same job: read the manifest's direct dependencies and
//! fail when one of them is never named in `src/` or `build.rs`.
//!
//! The manifest is read as cargo reads it, through `cargo metadata`
//! (`remo-tls/tests/support/manifests.rs`, which the TLS guards share), so
//! every form a direct dependency can be declared in counts: `[dependencies]`,
//! a `[dependencies.name]` sub-table, a header with a trailing comment, a
//! rename, the `[target.'cfg(...)'.dependencies]` variants. A hand-rolled
//! reader missed the comment (PX-33, inventory 2026-10-17; BT-D3's class).
//!
//! A guard that passes on entries it never really checked is worse than none,
//! so each half is tested in its own right below: a reference only counts at
//! the root of a path -- not a segment of someone else's, not an item of their
//! `use` group -- in code that is not a comment, and the guard is run over a
//! manifest with an unused entry to watch it name that entry rather than only
//! ever watching it pass.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use std::fs;
use std::path::{Path, PathBuf};

#[path = "../../remo-tls/tests/support/manifests.rs"]
mod manifests;

use manifests::{manifest_text, mirrored, package, workspace, Kind, Package};

/// The names the code reaches `package`'s shipping dependencies by: every
/// `[dependencies]` entry, under a target or not, by its rename if it has
/// one. `[dev-dependencies]` and `[build-dependencies]` do not count; this
/// guard is about what ships.
fn direct_dependencies(package: &Package) -> Vec<String> {
    package
        .dependencies
        .iter()
        .filter(|d| d.kind == Kind::Normal)
        .map(|d| d.key.clone())
        .collect()
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("readable source dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Source text with comments removed -- `//` to the end of the line and
/// `/* ... */`, which nest the way Rust's do -- so a crate named only in prose
/// does not count as a use. Newlines are kept so nothing joins across a
/// stripped comment.
///
/// String literals are not tracked: a `/*` inside one would swallow the code
/// after it as prose. There is none in this crate, and the failure direction
/// is a use that stops counting, which fails the guard loudly, not an unused
/// entry that slips through it.
fn code_only(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut line_comment = false;
    let mut depth: usize = 0;
    while let Some(ch) = chars.next() {
        if line_comment {
            if ch == '\n' {
                line_comment = false;
                out.push(ch);
            }
            continue;
        }
        if ch == '/' && depth == 0 && chars.peek() == Some(&'/') {
            chars.next();
            line_comment = true;
            continue;
        }
        if ch == '/' && chars.peek() == Some(&'*') {
            chars.next();
            depth += 1;
            continue;
        }
        if depth > 0 {
            if ch == '*' && chars.peek() == Some(&'/') {
                chars.next();
                depth -= 1;
            } else if ch == '\n' {
                out.push(ch);
            }
            continue;
        }
        out.push(ch);
    }
    out
}

/// `code` with every path-continuation group -- the `{ ... }` that follows a
/// `::` -- removed. Newlines inside it are kept so nothing joins across the
/// hole.
///
/// Inside such a group each item continues the path in front of the brace, so
/// none of its names is a crate root: `use axum::{http::HeaderMap, Router}`
/// reaches `axum::http`, not a `http` crate, and `use tokio::{sync::{mpsc,
/// Semaphore}, net::TcpListener}` reaches neither `sync` nor `net`. The prefix
/// is out of reach of a look at the byte in front of the match, which is why
/// the group goes rather than the match being weighed. The name in front of
/// the `::` stays, so the crate itself still counts.
///
/// `{` only follows `::` directly in a use tree; a block, a struct literal and
/// a closure body all have something else in front of theirs, so this leaves
/// ordinary code alone. An unterminated group would swallow the rest of the
/// text, but the direction of that is a real use that stops counting, which
/// fails the guard loudly rather than an unused entry slipping through.
fn path_groups_removed(code: &str) -> String {
    let bytes = code.as_bytes();
    let mut out = String::with_capacity(code.len());
    let mut kept_from = 0;
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] != b':' || bytes.get(at + 1) != Some(&b':') {
            at += 1;
            continue;
        }
        let mut open = at + 2;
        while bytes.get(open).is_some_and(u8::is_ascii_whitespace) {
            open += 1;
        }
        if bytes.get(open) != Some(&b'{') {
            at = open;
            continue;
        }
        let end = group_end(bytes, open);
        out.push_str(&code[kept_from..open]);
        for byte in &bytes[open..end] {
            if *byte == b'\n' {
                out.push('\n');
            }
        }
        kept_from = end;
        at = end;
    }
    out.push_str(&code[kept_from..]);
    out
}

/// One past the `}` that closes the group opening at `open`, or the end of the
/// text when the braces do not balance. `bytes[open]` is the `{`, which the
/// only caller has just matched; the count starts at that brace and the scan
/// after it, so it never drops below one before the return.
fn group_end(bytes: &[u8], open: usize) -> usize {
    let mut depth = 1usize;
    for (offset, byte) in bytes[open + 1..].iter().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return open + offset + 2;
                }
            }
            _ => {}
        }
    }
    bytes.len()
}

/// Whether `code` uses the crate `dep` at the root of a path. The manifest
/// spells dependency names with `-`, the code with `_`.
///
/// Three things have to hold, because each of them is a way an entry could go
/// unused with the guard none the wiser:
///
/// * identifier boundaries, or `hyper_util::` would vouch for `hyper`,
///   `tokio_rustls::` for `rustls` and `remo_log::` for `log` -- three of
///   this crate's own entries;
/// * a following `::`, since a crate is reached through a path: without it
///   the word `log` in the string `"?log=debug"`, or a local of that name,
///   would count;
/// * nothing pathlike in front, or a module segment of someone else's crate
///   would count: `axum::http::HeaderMap` (src/forwarded.rs) is not a use of
///   a `http` crate, `tokio::time::sleep` not one of `time`, and
///   `items.collect::<Vec<_>>()` not one of a crate named after the method.
///
/// The other half of that last point is the `use` group, where the prefix is
/// not in front of the match at all; `path_groups_removed` takes those out
/// before the search, so `use axum::{http::HeaderMap, Router}` does not vouch
/// for `http` either.
///
/// What is left over is a name written with `::` inside a string literal,
/// which `code_only` does not strip: a log message spelling out `foo::bar`
/// would count as a use of `foo`. Separating literals from code needs a lexer
/// rather than a search, and the residue is that one construct: the only
/// `::` this crate has inside a string are the IPv6 addresses of the policy
/// tests (`fd00::`, `fe80::`, `ff02::`, `ff9b::`, `db8::`, `1::`), none of
/// them a name anyone would put in `[dependencies]`.
fn is_referenced(code: &str, dep: &str) -> bool {
    let needle = dep.replace('-', "_");
    let bytes = code.as_bytes();
    code.match_indices(&needle).any(|(at, _)| {
        let before = at.checked_sub(1).map(|i| bytes[i]);
        let after = &code[at + needle.len()..];
        !before.is_some_and(starts_no_path) && after.starts_with("::")
    })
}

/// Whether a byte in front of a match rules it out as the root of a path: part
/// of a longer identifier, or the `::`/`.` that makes it a segment of a path
/// or a method call.
fn starts_no_path(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b':' || byte == b'.'
}

/// The guard itself, over text rather than files: the `names` that `code`
/// never names. Keeping it pure is what lets the rejecting half be tested,
/// instead of only ever being watched to pass.
fn unused_dependencies(names: &[String], code: &str) -> Vec<String> {
    let code = path_groups_removed(&code_only(code));
    names
        .iter()
        .filter(|name| !is_referenced(&code, name))
        .cloned()
        .collect()
}

#[test]
fn every_direct_dependency_is_used() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let names = direct_dependencies(package(&workspace(), "remo-proxy"));
    assert!(!names.is_empty(), "no [dependencies] found in the manifest");

    let mut files = Vec::new();
    collect_rs_files(&root.join("src"), &mut files);
    files.push(root.join("build.rs"));
    let code: String = files
        .iter()
        .map(|f| fs::read_to_string(f).expect("readable source file"))
        .collect::<Vec<_>>()
        .join("\n");

    let unused = unused_dependencies(&names, &code);
    assert!(
        unused.is_empty(),
        "direct dependencies never referenced in src/ or build.rs: {unused:?}"
    );
}

#[test]
fn an_unused_dependency_is_reported_however_its_name_appears() {
    // The failing half of the guard, on a manifest built to have one: `axum`
    // is used, `http` appears only as an item of an axum use group, `time`
    // only as a segment of a tokio path and as prose in a block comment.
    let names = ["axum", "http", "time"].map(String::from);
    let code = "\
use axum::{http::{header, HeaderMap}, Router};

/* a time crate would be another way to write the pause below */
async fn pause(h: &HeaderMap) {
    let _ = h;
    tokio::time::sleep(PAUSE).await;
}
";
    assert_eq!(unused_dependencies(&names, code), ["http", "time"]);
}

#[test]
fn a_reference_needs_identifier_boundaries() {
    // `hyper_util::` must not stand in for a use of `hyper` itself, or an entry
    // that became unused would still satisfy the guard.
    assert!(!is_referenced("use hyper_util::rt::TokioIo;", "hyper"));
    assert!(is_referenced("use hyper_util::rt::TokioIo;", "hyper-util"));
    assert!(!is_referenced(
        "use tokio_native_tls::TlsStream;",
        "native-tls"
    ));
    assert!(is_referenced("use native_tls::Identity;", "native-tls"));
    assert!(!is_referenced("remo_log::init();", "log"));
    assert!(is_referenced("log::info!(\"listening\");", "log"));
}

#[test]
fn a_reference_has_to_start_a_path() {
    // A match inside someone else's path is a module of that crate, not a use
    // of a crate by that name: `axum::http::HeaderMap` is a line of
    // src/forwarded.rs, and it must not vouch for a `http` entry.
    assert!(!is_referenced("use axum::http::HeaderMap;", "http"));
    assert!(!is_referenced("tokio::time::sleep(d).await;", "time"));
    assert!(is_referenced("use http::HeaderMap;", "http"));
    // Nor does a method call with a turbofish, were a dependency named after
    // the method.
    assert!(!is_referenced(
        "let v = items.collect::<Vec<_>>();",
        "collect"
    ));
    // A crate root is followed by `::`; a bare word in a string or an
    // identifier of our own is not a use of it.
    assert!(!is_referenced("let q = \"?log=debug\";", "log"));
    assert!(!is_referenced("let clap = 1;", "clap"));
}

#[test]
fn a_crate_named_only_in_a_block_comment_is_not_a_use() {
    assert!(!is_referenced(
        &code_only("/* native_tls::Identity would also do */"),
        "native-tls"
    ));
    assert!(!is_referenced(
        &code_only("/* outer /* inner hyper_util::rt */ still prose */"),
        "hyper-util"
    ));
    assert!(is_referenced(
        &code_only("/* prose */ use native_tls::Identity;"),
        "native-tls"
    ));
}

#[test]
fn dependencies_in_every_form_cargo_takes_are_found() {
    // The proxy's manifest with an entry of each form appended, read by
    // cargo itself. The header comment is the form the hand-rolled reader
    // skipped.
    let manifest = manifest_text("remo-proxy")
        + "
[dependencies.sub] # a comment after the header
version = \"2\"

[target.'cfg(unix)'.dependencies]
unixy = \"3\"
renamed = { package = \"some-crate\", version = \"1\" }

[target.'cfg(windows)'.dependencies.winny]
version = \"4\"

[dev-dependencies.also-only-for-tests]
version = \"6\"

[build-dependencies]
only-for-build = \"7\"
";
    let packages = mirrored(&[("remo-proxy", &manifest)]);
    let names = direct_dependencies(package(&packages, "remo-proxy"));
    for expected in ["sub", "unixy", "renamed", "winny"] {
        assert!(names.iter().any(|n| n == expected), "{expected}: {names:?}");
    }
    for unexpected in ["also-only-for-tests", "only-for-build", "some-crate"] {
        assert!(
            !names.iter().any(|n| n == unexpected),
            "{unexpected}: {names:?}"
        );
    }
}

#[test]
fn a_name_inside_a_use_group_is_not_a_crate_root() {
    // `use axum::{ ... http::{...} ... }` is how src/lib.rs reaches
    // `axum::http`. The group puts the `axum::` prefix out of reach of a look
    // at the byte in front of the match, so it must be removed before the
    // search or it vouches for a `http` entry.
    let group = "use axum::{body::Body, http::{header, StatusCode}, Router};";
    assert!(!is_referenced(&path_groups_removed(group), "http"));
    assert!(!is_referenced(&path_groups_removed(group), "body"));
    assert!(is_referenced(&path_groups_removed(group), "axum"));
    // The group spans lines in real code, and its items nest.
    let nested = "use tokio::{\n    net::TcpListener,\n    sync::{Semaphore, mpsc},\n};";
    assert!(!is_referenced(&path_groups_removed(nested), "net"));
    assert!(!is_referenced(&path_groups_removed(nested), "sync"));
    assert!(is_referenced(&path_groups_removed(nested), "tokio"));
    // A brace that does not continue a path still holds ordinary code.
    let block = "fn f() {\n    log::info!(\"listening\");\n}";
    assert!(is_referenced(&path_groups_removed(block), "log"));
    let literal = "let cfg = Config { level: log::Level::Info };";
    assert!(is_referenced(&path_groups_removed(literal), "log"));
    // Removing a group must not join the lines around it, or `log` would end
    // up welded to the `::` of the next line.
    let joined = "use axum::{Router};\nlog\n::info!();";
    assert!(!is_referenced(&path_groups_removed(joined), "log"));
}
