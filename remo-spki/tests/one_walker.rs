//! SEC-11: the X.509 subjectPublicKey walk, its DER helpers, the pin's
//! time rule and the reading of an RSA key's size and exponent are defined
//! in this crate and nowhere else in the workspace.
//!
//! A copy is a second parser of bytes a TCP peer chose, which has to agree
//! with this one and cannot be made to: the two that existed before SEC-11
//! answered one certificate differently. The guard used to sit in the
//! proxy, which reads no key at all; it reads every other crate's sources,
//! those that do read keys (core, remo-tls, remo-live, the wasm)
//! included (PX-26, inventory 2026-10-17).

use std::fs;
use std::path::{Path, PathBuf};

/// What a copy of the walk would define.
const WALKER: &[&str] = &[
    "subject_public_key",
    "subject_public_key_info",
    "not_after",
    "parse_time",
    "der_advance",
    "der_expect_tag",
    "der_read_length",
    "der_unsigned_integer",
    "rsa_modulus_bits",
    "rsa_public_exponent",
    "rsa_public_key",
    "rsa_key",
];

/// The workspace's other crates, whose `src/` is scanned.
const OTHER_CRATES: &[&str] = &[
    "remo-core",
    "remo-tls",
    "remo-wasm",
    "remo-proxy",
    "remo-log",
    "remo-live",
];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The names of `WALKER` that `text` defines as functions: `fn`, then the
/// name as a whole word, so that `fn subject_public_key_info` is not also
/// `subject_public_key` and `fn not_after_warning` is neither.
fn defined(text: &str) -> Vec<&'static str> {
    WALKER
        .iter()
        .copied()
        .filter(|name| {
            text.match_indices(name).any(|(at, _)| {
                let before = text[..at].trim_end();
                let after = text[at + name.len()..].chars().next();
                before.ends_with("fn")
                    && !before[..before.len() - 2]
                        .chars()
                        .next_back()
                        .is_some_and(is_word)
                    && before.len() < text[..at].len()
                    && !after.is_some_and(is_word)
            })
        })
        .collect()
}

/// Every `.rs` file under `dir`, with its text.
fn sources(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut pending = vec![dir.to_path_buf()];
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
    out
}

#[test]
fn the_walk_is_defined_in_no_other_crate() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for krate in OTHER_CRATES {
        let files = sources(&workspace.join(krate).join("src"));
        assert!(!files.is_empty(), "no sources found in {krate}");
        for (path, text) in files {
            for name in defined(&text) {
                found.push(format!("{} defines {name}", path.display()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "the walk lives in remo-spki (SEC-11): {}",
        found.join(", ")
    );
}

#[test]
fn the_guard_sees_a_definition_and_nothing_else() {
    assert_eq!(
        defined("pub fn subject_public_key(cert: &[u8]) -> Option<Vec<u8>> {"),
        ["subject_public_key"]
    );
    assert_eq!(
        defined("fn  der_read_length<'a>(data: &'a [u8])"),
        ["der_read_length"]
    );
    assert_eq!(defined("pub(crate) fn not_after(x: &[u8])"), ["not_after"]);
    // A longer name, a call, a use and a comment are not definitions.
    for text in [
        "fn subject_public_key_info_len() {}",
        "fn warn_not_after_passed() {}",
        "let key = remo_spki::subject_public_key(&der);",
        "use remo_spki::{not_after, subject_public_key_info};",
        "fn_subject_public_key()",
    ] {
        assert_eq!(defined(text), Vec::<&str>::new(), "{text}");
    }
}

#[test]
fn the_crates_scanned_are_every_other_member() {
    let manifest = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../Cargo.toml"))
        .expect("the root manifest");
    let members = manifest
        .split_once("members = [")
        .and_then(|(_, rest)| rest.split_once(']'))
        .map(|(list, _)| list)
        .expect("the root manifest lists its members");
    let mut members: Vec<&str> = members
        .split(',')
        .map(|m| m.trim().trim_matches('"'))
        .filter(|m| !m.is_empty() && *m != "remo-spki")
        .collect();
    let mut scanned = OTHER_CRATES.to_vec();
    members.sort_unstable();
    scanned.sort_unstable();
    assert_eq!(members, scanned);
}
