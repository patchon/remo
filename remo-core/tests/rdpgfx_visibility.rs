//! Guard: RDPGFX PDU builders stay crate-private (finding CP-13).
//!
//! A frontend never builds an RDPGFX PDU itself: `RdpgfxHandler` returns the
//! bytes it wants sent (`on_channel_created` for MS-RDPEGFX 2.2.2.18
//! RDPGFX_CAPS_ADVERTISE_PDU, `process` for 2.2.2.13
//! RDPGFX_FRAME_ACKNOWLEDGE). Exporting a builder would freeze
//! an internal encoding choice into the crate's public API, so this test reads
//! the source and fails if one is declared `pub`. Visibility cannot be
//! asserted from a normal test: a private item simply does not compile, so the
//! source is the only witness.
//!
//! `rdpgfx` is a module directory, so the scan walks every `.rs` file under
//! it: a builder that moves into a submodule has to stay as unexported as it
//! was while the module was one file.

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

/// The `fn build_*` declarations in `rdpgfx.rs`, as `(name, exported)`.
///
/// `exported` is true only for a bare `pub fn`: a restricted `pub(crate) fn`
/// or `pub(super) fn` cannot be named from outside the crate.
fn builders(text: &str) -> Vec<(String, bool)> {
    let mut found = Vec::new();
    for line in text.lines() {
        let line = line.trim_start();
        let (is_pub, rest) = match line.strip_prefix("pub") {
            Some(after) => {
                let (exported, after) = match after.strip_prefix('(') {
                    Some(scope) => (false, scope.split_once(')').map_or(scope, |(_, r)| r)),
                    None => (true, after),
                };
                match after.trim_start().strip_prefix("fn ") {
                    Some(rest) => (exported, rest),
                    None => continue,
                }
            }
            None => match line.strip_prefix("fn ") {
                Some(rest) => (false, rest),
                None => continue,
            },
        };
        let name: String = rest
            .chars()
            .take_while(|c| *c == '_' || c.is_alphanumeric())
            .collect();
        if name.starts_with("build_") {
            found.push((name, is_pub));
        }
    }
    found
}

/// Every `.rs` file of the `rdpgfx` module, as `(path, text)`, sorted by path.
fn sources() -> Vec<(PathBuf, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/protocol/rdpgfx");
    let mut found = Vec::new();
    let mut todo = vec![dir.clone()];
    while let Some(here) = todo.pop() {
        let entries = fs::read_dir(&here)
            .unwrap_or_else(|e| panic!("readable rdpgfx module directory {}: {e}", here.display()));
        for entry in entries {
            let path = entry.expect("readable directory entry").path();
            if path.is_dir() {
                todo.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&path).expect("readable rdpgfx source");
                found.push((path, text));
            }
        }
    }
    assert!(
        !found.is_empty(),
        "no rdpgfx sources under {}",
        dir.display()
    );
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

#[test]
fn rdpgfx_pdu_builders_are_not_public() {
    let sources = sources();
    let found: Vec<(String, bool)> = sources
        .iter()
        .flat_map(|(_, text)| builders(text))
        .collect();
    assert!(
        found.len() >= 2,
        "expected the rdpgfx PDU builders in {:?}, found {found:?} — has the scan stopped matching?",
        sources.iter().map(|(p, _)| p.display().to_string()).collect::<Vec<_>>()
    );

    let offenders: Vec<&str> = found
        .iter()
        .filter(|(_, is_pub)| *is_pub)
        .map(|(name, _)| name.as_str())
        .collect();
    assert!(
        offenders.is_empty(),
        "RDPGFX PDU builders exported from remo-core (use pub(crate)): {}",
        offenders.join(", ")
    );
}

/// The `///` block directly above the line declaring `needle` in `text`, in
/// source order. `needle` is matched anywhere on the line so a visibility
/// modifier in front of `fn` does not hide the declaration.
fn doc_block_above(text: &str, needle: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let at = lines.iter().position(|l| l.contains(needle))?;
    let doc: Vec<&str> = lines[..at]
        .iter()
        .rev()
        .map(|l| l.trim_start())
        .take_while(|l| l.starts_with("///"))
        .collect();
    Some(doc.into_iter().rev().collect::<Vec<_>>().join("\n"))
}

/// The builder writes a PDU whose layout comes straight from the spec, so its
/// doc comment has to name the section that defines that PDU. An earlier
/// version cited 2.2.2.1, which is RDPGFX_WIRE_TO_SURFACE_PDU_1; CAPS_ADVERTISE is
/// MS-RDPEGFX 2.2.2.18.
#[test]
fn caps_advertise_builder_cites_the_section_that_defines_it() {
    let sources = sources();
    let (path, doc) = sources
        .iter()
        .find_map(|(path, text)| Some((path, doc_block_above(text, "fn build_caps_advertise")?)))
        .expect("no build_caps_advertise in the rdpgfx module");
    assert!(
        doc.contains("MS-RDPEGFX 2.2.2.18"),
        "build_caps_advertise in {} must cite MS-RDPEGFX 2.2.2.18 \
         (RDPGFX_CAPS_ADVERTISE_PDU); its doc comment reads:\n{doc}",
        path.display()
    );
}
