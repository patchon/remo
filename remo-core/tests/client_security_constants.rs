//! Guard: the TS_SECURITY_HEADER flags live in exactly one place.
//!
//! `protocol::sec` used to be a stub for standard RDP security that nothing
//! called, while `client.rs` wrote and matched the very flags it defines as
//! bare numbers (SEC-15). Naming the constants is what makes the module
//! worth keeping: it is the one file to read, and to extend, the day
//! standard RDP security is implemented.
//!
//! Only the production half of the client is scanned. A test that spells
//! the expected wire bytes out literally is doing its job, so each file's
//! scan stops at its `#[cfg(test)]` module.
//!
//! `client` is a module directory, so the scan walks every `.rs` file under
//! it: a flag that moves into a submodule has to stay as named as it was
//! while the module was one file.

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

/// The flag values of MS-RDPBCGR 2.2.8.1.1.2.1 as `client.rs` used to spell
/// them: `SEC_INFO_PKT` as a `write_u16_le` argument and `SEC_LICENSE_PKT`
/// as the little-endian prefix of a licensing PDU.
const FORBIDDEN: &[&str] = &["0x0040", "[0x80, 0x00]"];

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

#[test]
fn client_names_the_security_header_flags() {
    let mut offenders = Vec::new();
    for (path, text) in sources() {
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into(),
        );
        for (idx, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("#[cfg(test)]") {
                break;
            }
            let code = line.split("//").next().unwrap_or("");
            if FORBIDDEN.iter().any(|flag| code.contains(flag)) {
                offenders.push(format!("{name}:{}: {}", idx + 1, line.trim()));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "security header flags spelled as numbers in remo-core (name the SEC_* constants of protocol::sec instead):\n{}",
        offenders.join("\n")
    );
}
