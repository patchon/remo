// Native-only: it reads the crate's own sources. The browser tests are the
// `*_browser.rs` files, run by `wasm-pack test`.
#![cfg(not(target_arch = "wasm32"))]

//! Guard: the wasm takes the NAL units of an H.264 Annex B stream from
//! `remo_core::avc::annexb`, and keeps no walker of its own.
//!
//! Its AVCC rewrite scanned the frame itself in `annexb_nals`, while core's
//! keyframe test had another, and copies of the walk put the end of
//! a NAL unit in different places when a start code had nothing after it.
//! The rewrite keeps what is AVCC's alone: which frames it can rewrite in
//! place, and the length a 4-byte prefix can carry. This keeps the walk
//! itself out of the wasm.
//!
//! It keys on each function's declaration in code, not in comments, the way
//! `wasm_one_geometry.rs` does. A copy under another name passes; what this
//! stops is the walker coming back under a name it has had.

use std::fs;
use std::path::{Path, PathBuf};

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

/// The names the walker has had in this workspace, core's own included, as
/// a copy would declare them.
const WALKER: &[&str] = &[
    "fn next_start_code(",
    "fn nal_units(",
    "fn nal_unit_ranges(",
    "fn nal_unit_type(",
    "fn annexb_nals(",
    "fn is_h264_keyframe(",
];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `text` without its comment lines, so that a comment naming the walker
/// is not taken for it.
fn code(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The walker's declarations in `text`.
fn copies(text: &str) -> Vec<&'static str> {
    let code = code(text);
    WALKER
        .iter()
        .filter(|opens| {
            code.match_indices(*opens)
                .any(|(at, _)| !code[..at].chars().next_back().is_some_and(is_word))
        })
        .copied()
        .collect()
}

#[test]
fn the_annexb_walker_is_not_defined_here() {
    let mut found = Vec::new();
    for (path, text) in crate_sources() {
        for opens in copies(&text) {
            found.push(format!("{} declares {opens}", path.display()));
        }
    }
    assert!(
        found.is_empty(),
        "the Annex B walker lives in remo_core::avc::annexb: {}",
        found.join(", ")
    );
}

/// `text` up to its unit tests: the lines before the first `#[cfg(...)]`
/// that names `test`.
fn library(text: &str) -> String {
    text.lines()
        .take_while(|line| {
            let line = line.trim_start();
            !(line.starts_with("#[cfg(") && line.split(|c: char| !is_word(c)).any(|w| w == "test"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The rewrite itself, not merely some file, calls core's walker outside
/// its tests: a file naming the module would pass while `avc.rs` walked
/// the frame some other way under a name not on the list (BR-31).
#[test]
fn the_avcc_rewrite_takes_its_nal_units_from_core() {
    let avc = crate_sources()
        .into_iter()
        .find(|(path, _)| path.file_name().is_some_and(|n| n == "avc.rs"))
        .map(|(_, text)| text)
        .expect("src/avc.rs exists");
    let library = code(&library(&avc));
    assert!(
        library.contains("use remo_core::avc::annexb;")
            && library.contains("annexb::nal_unit_ranges("),
        "src/avc.rs does not call remo_core::avc::annexb::nal_unit_ranges outside its tests"
    );
}

#[test]
fn a_comment_is_not_a_copy() {
    let text = "// fn annexb_nals( was here\n/// fn nal_units(frame) found them\n";
    assert_eq!(copies(text), Vec::<&str>::new());
}

#[test]
fn a_copy_is_found_by_its_name() {
    for (text, opens) in [
        (
            "fn annexb_nals(frame: &[u8]) -> Vec<(usize, u32)> {",
            "fn annexb_nals(",
        ),
        (
            "pub fn nal_unit_ranges(stream: &[u8]) -> impl Iterator<Item = Range<usize>> + '_ {",
            "fn nal_unit_ranges(",
        ),
    ] {
        assert_eq!(copies(text), vec![opens], "{text}");
    }
}
