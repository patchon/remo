// Native-only: these use proptest or read the crate's own sources. The
// browser tests are the `*_browser.rs` files, run by `wasm-pack test`.
#![cfg(not(target_arch = "wasm32"))]

//! Guard: every handler `WsTransport::connect` installs on its socket stays
//! owned by the `Attached` guard (WASM-12).
//!
//! Two halves, because the leak and the bug it is one edit away from both
//! compile without a warning:
//!
//! * Nothing hands a `Closure` to the JS side and then drops the Rust half.
//!   `Closure::forget`, `Closure::into_js_value`, `Closure::once_into_js` and
//!   `mem::forget` all do that, and all leak the closure with everything it
//!   captured for the lifetime of the page. `connect` runs once per connection
//!   attempt, so that is one leak per attempt, redirects and retries included,
//!   and an `onerror` that captures a `WebSocket` clone keeps the dead socket
//!   alive with it.
//! * Every slot `connect` fills has a field holding the closure, and the
//!   detach clears that slot again. Dropping a field is the opposite bug and
//!   the worse one: the closure is freed at the end of `connect` while the
//!   socket still points at it, so the browser's queued close event calls a
//!   freed closure ("closure invoked recursively or after being dropped",
//!   WASM-02). The fields are underscore-prefixed and their bindings are still
//!   read by `as_ref()`, so rustc reports nothing.
//!
//! Both halves are source scans because the closures exist only on wasm32 and
//! this toolchain has no browser runner.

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

/// Calls that hand a closure to JS and give up the Rust side of it. Spelled as
/// substrings of the call, so `Closure::forget(c)` and `c.forget()` both match
/// and `std::mem::forget` matches whichever way `mem` is in scope.
const LEAKING_CALLS: &[&str] = &[".forget()", "::forget(", "into_js_value", "once_into_js"];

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

/// A commented-out or documented call is not a call. Only a whole-line comment
/// is skipped: cutting each line at `//` would also cut it at the `//` inside a
/// `ws://` literal, and the crate has those.
fn is_comment(line: &str) -> bool {
    line.trim_start().starts_with("//")
}

#[test]
fn no_closure_is_handed_to_js_and_dropped() {
    let crate_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for root in ["src", "benches"] {
        let dir = crate_root.join(root);
        assert!(dir.is_dir(), "missing scan root {}", dir.display());
        collect_rs_files(&dir, &mut files);
    }
    assert!(!files.is_empty(), "no sources found to scan");

    let mut offenders = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).expect("readable source file");
        for (idx, line) in text.lines().enumerate() {
            if is_comment(line) {
                continue;
            }
            if LEAKING_CALLS.iter().any(|call| line.contains(call)) {
                offenders.push(format!("{}:{}: {}", file.display(), idx + 1, line.trim()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "closures handed to JS and dropped in remo-wasm (keep them in an Attached guard instead):\n{}",
        offenders.join("\n")
    );
}

/// The body of the first block that follows `header`, braces balanced. String
/// literals and line comments are skipped so a brace inside either does not
/// move the end of the block.
fn block_after(text: &str, header: &str) -> String {
    let start = text
        .find(header)
        .unwrap_or_else(|| panic!("{header} not found in transport.rs"));
    let rest = &text[start..];
    let open = rest.find('{').expect("block opens with a brace");

    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut in_comment = false;
    for (idx, ch) in rest.char_indices().skip(open) {
        if in_comment {
            if ch == '\n' {
                in_comment = false;
            }
            continue;
        }
        if in_string {
            match ch {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '/' if rest[idx..].starts_with("//") => in_comment = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return rest[open + 1..idx].to_string();
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced braces after {header}");
}

/// The `<name>`s in every `<prefix><name>(` occurrence in `body`.
fn names_after(body: &str, prefix: &str) -> BTreeSet<String> {
    body.match_indices(prefix)
        .filter_map(|(idx, _)| {
            let tail = &body[idx + prefix.len()..];
            let end = tail.find('(')?;
            let name = &tail[..end];
            (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
                .then(|| name.to_string())
        })
        .collect()
}

#[test]
fn every_handler_connect_installs_is_owned_and_detached() {
    let transport = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/transport.rs");
    let text = fs::read_to_string(&transport).expect("readable transport.rs");

    let installed = names_after(&block_after(&text, "pub async fn connect"), "set_on");
    assert!(
        !installed.is_empty(),
        "no set_on<name> calls found in connect; the scan no longer reads {}",
        transport.display()
    );

    let fields: BTreeSet<String> = block_after(&text, "struct WsHandlers")
        .lines()
        .filter_map(|line| line.trim().strip_prefix("_on"))
        .filter_map(|rest| rest.split(':').next())
        .map(str::to_string)
        .collect();
    let unowned: Vec<&String> = installed.difference(&fields).collect();
    assert!(
        unowned.is_empty(),
        "connect installs handlers WsHandlers does not own, so they are freed while \
         the socket still calls them: {unowned:?}"
    );

    let detached = names_after(&block_after(&text, "fn detach_handlers"), "set_on");
    let kept: Vec<&String> = installed.difference(&detached).collect();
    assert!(
        kept.is_empty(),
        "detach_handlers leaves handlers on the socket, so they are freed while \
         still attached: {kept:?}"
    );
}
