//! Guard: the doc block above a function must document that function.
//!
//! `login_with_deadline` was added between `login`'s doc comment and `login`
//! itself, so rustdoc attached the login sequence's documentation to the
//! deadline wrapper and left `login` undocumented. Nothing in a build
//! notices that -- both functions still compile and the text still reads
//! well -- so the generated docs told a reader the wrong thing about both.
//! This scans the source the way `no_direct_output.rs` does.
//!
//! `client` is a module directory, so the scan walks every `.rs` file under
//! it and takes the one that declares each function.
//!
//! What it checks is the prose. A doc block names other items in code font,
//! `[`RdpSession::login_with_deadline`]` and the like, and a block that
//! links to its sibling is doing the opposite of wearing its doc comment --
//! it is telling a reader the two are different. So code spans and explicit
//! link targets come out before the text is read, and the guard is left
//! judging the sentences the author wrote.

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

/// The `///` lines directly above `line_idx`, in source order, with any
/// attributes between them and the item skipped.
fn doc_block_above(lines: &[&str], line_idx: usize) -> Vec<String> {
    let mut block = Vec::new();
    let mut idx = line_idx;
    while idx > 0 {
        idx -= 1;
        let text = lines[idx].trim_start();
        if text.starts_with("#[") {
            continue;
        }
        if let Some(doc) = text.strip_prefix("///") {
            block.push(doc.trim().to_string());
            continue;
        }
        break;
    }
    block.reverse();
    block
}

/// Every `.rs` file of the `client` module, as `(path, text)`, sorted by path.
fn sources() -> Vec<(PathBuf, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/client");
    let mut found = Vec::new();
    let mut todo = vec![dir.clone()];
    while let Some(here) = todo.pop() {
        let entries = fs::read_dir(&here)
            .unwrap_or_else(|e| panic!("readable client module directory {}: {e}", here.display()));
        for entry in entries {
            let path = entry.expect("readable directory entry").path();
            if path.is_dir() {
                todo.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&path).expect("readable client source");
                found.push((path, text));
            }
        }
    }
    assert!(
        !found.is_empty(),
        "no client sources under {}",
        dir.display()
    );
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// `block` with the item references taken out: explicit link targets
/// (`](path)`) and everything in code font, which is how a doc block names
/// another item.
///
/// # Panics
///
/// If a backtick in `block` is unpaired, since the rest of the block would
/// silently drop out of the check.
fn prose(block: &str) -> String {
    let mut out = String::new();
    let mut rest = block;
    while let Some(open) = rest.find("](") {
        out.push_str(&rest[..=open]);
        let after = &rest[open + 2..];
        let Some(close) = after.find(')') else {
            rest = after;
            break;
        };
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    assert!(
        out.matches('`').count().is_multiple_of(2),
        "unpaired backtick in doc block {out:?}"
    );
    out.split('`').step_by(2).collect::<Vec<_>>().join(" ")
}

/// The doc block above the one line in the client module that starts with
/// `prefix`, joined into a single string.
fn doc_block_for(sources: &[(PathBuf, String)], prefix: &str) -> String {
    let mut found = Vec::new();
    for (path, text) in sources {
        let lines: Vec<&str> = text.lines().collect();
        for (idx, line) in lines.iter().enumerate() {
            if line.trim_start().starts_with(prefix) {
                found.push((path.clone(), doc_block_above(&lines, idx).join(" ")));
            }
        }
    }
    assert_eq!(
        found.len(),
        1,
        "expected exactly one line in the client module starting with {prefix:?}, found {:?}",
        found
            .iter()
            .map(|(p, _)| p.display().to_string())
            .collect::<Vec<_>>()
    );
    found.remove(0).1
}

#[test]
fn each_login_function_carries_its_own_doc_comment() {
    let sources = sources();

    let login = doc_block_for(&sources, "pub async fn login(");
    let deadline = doc_block_for(&sources, "pub async fn login_with_deadline");

    assert!(
        login.contains("Perform full RDP login"),
        "`login` must keep the doc block that describes the connection \
         sequence, got {login:?}"
    );
    // Prose, not raw text: `login` may link to its sibling by name, and
    // before this read the prose it could not, which is why its doc block
    // used to point at "the sibling wrapper below" -- a wrapper that is
    // above it in the file.
    let login_prose = prose(&login);
    assert!(
        !login_prose.contains("deadline"),
        "`login` has no deadline of its own, so its doc block must not \
         describe one, got {login_prose:?}"
    );
    assert!(
        prose(&deadline).contains("deadline"),
        "`login_with_deadline` must be documented as the deadline wrapper, \
         got {deadline:?}"
    );
    assert!(
        !deadline.contains("Perform full RDP login"),
        "`login_with_deadline` must not wear `login`'s doc block, got \
         {deadline:?}"
    );
}
