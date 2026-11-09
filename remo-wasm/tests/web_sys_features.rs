// Native-only: these use proptest or read the crate's own sources. The
// browser tests are the `*_browser.rs` files, run by `wasm-pack test`.
#![cfg(not(target_arch = "wasm32"))]

//! Guard: every `web-sys` feature this crate enables is one its sources use
//! (WASM-16).
//!
//! `web-sys` gates one interface per feature and compiles only the ones that
//! are turned on, so a feature nobody uses builds bindings the client never
//! calls and misstates which parts of the DOM it touches. Nothing warns about
//! it, because an unused feature is not an unused import.
//!
//! The scan is a heuristic and deliberately a narrow one: a feature counts as
//! used when its interface name appears as an identifier (`CloseEvent`) or
//! when its snake_case spelling is called (`window()`, `location()`), both
//! outside comments. It cannot see an interface that is only a method's return
//! type on another interface, so trimming what it reports stays a judgement
//! call verified with `cargo check -p remo-wasm --target
//! wasm32-unknown-unknown`, which is the authoritative gate. What the test does
//! reliably is fail when a feature is added and then never used, which is how
//! `ErrorEvent`, `Event` and `console` sat in the list unused.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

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

/// The line with its string literals emptied and any trailing comment cut, so
/// that neither a log message ("console log level") nor a doc line counts as
/// use of an interface. Strings go first because cutting at `//` straight away
/// would also cut a line at the `//` inside a `ws://` literal, and the crate
/// has those.
fn code_only(line: &str) -> String {
    let mut out = String::new();
    let mut in_string = false;
    let mut escaped = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_string {
            match ch {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => continue,
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '/' if chars.peek() == Some(&'/') => break,
            _ => out.push(ch),
        }
    }
    out
}

/// The feature names in the `features = [...]` list of the `web-sys`
/// dependency, in the order the manifest lists them.
fn enabled_features(manifest: &str) -> Vec<String> {
    let dep = manifest
        .split_once("\nweb-sys")
        .expect("manifest declares a web-sys dependency")
        .1;
    let list = dep
        .split_once("features = [")
        .expect("web-sys is declared with a features list")
        .1;
    let list = &list[..list.find(']').expect("the features list is closed")];
    list.split('"')
        .skip(1)
        .step_by(2)
        .map(String::from)
        .collect()
}

/// `WebSocket` -> `web_socket`, `console` -> `console`.
fn snake_case(name: &str) -> String {
    let mut out = String::new();
    for (idx, ch) in name.char_indices() {
        if ch.is_ascii_uppercase() {
            if idx != 0 {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

/// Whether `needle` occurs in `haystack` as a whole identifier, i.e. not with
/// another identifier character on either side (so `Event` does not match
/// inside `MessageEvent`, and `console` does not match inside `console_log`).
fn contains_identifier(haystack: &str, needle: &str) -> bool {
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    haystack.match_indices(needle).any(|(idx, _)| {
        let before = haystack[..idx].chars().next_back();
        let after = haystack[idx + needle.len()..].chars().next();
        !before.is_some_and(is_ident) && !after.is_some_and(is_ident)
    })
}

#[test]
fn every_enabled_web_sys_feature_is_used() {
    let crate_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = fs::read_to_string(crate_root.join("Cargo.toml")).expect("readable Cargo.toml");
    let features = enabled_features(&manifest);
    assert!(!features.is_empty(), "no web-sys features found to check");

    let mut files = Vec::new();
    for root in ["src", "benches"] {
        let dir = crate_root.join(root);
        assert!(dir.is_dir(), "missing scan root {}", dir.display());
        collect_rs_files(&dir, &mut files);
    }
    assert!(!files.is_empty(), "no sources found to scan");

    let mut used = BTreeSet::new();
    for file in &files {
        let text = fs::read_to_string(file).expect("readable source file");
        for line in text.lines().map(code_only) {
            for feature in &features {
                // The interface as a type (`CloseEvent`), or its function
                // spelling called (`window()`); a bare `event` binding is a
                // local variable, not `web_sys::Event`.
                let called = format!("{}(", snake_case(feature));
                if contains_identifier(&line, feature) || contains_identifier(&line, &called) {
                    used.insert(feature.clone());
                }
            }
        }
    }

    let unused: Vec<&String> = features.iter().filter(|f| !used.contains(*f)).collect();
    assert!(
        unused.is_empty(),
        "web-sys features enabled in remo-wasm/Cargo.toml that no source uses \
         (drop them from the list): {unused:?}"
    );
}
