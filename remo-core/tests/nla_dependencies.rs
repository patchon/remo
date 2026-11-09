//! SEC-17: every crate in `[dependencies]` is one the code actually uses.
//!
//! The manifest grew a speculative crypto shelf (`aes`, `des`, `rsa`, `sha1`,
//! `cipher`, `rand`) that no line of the crate ever referenced, which made the
//! dependency list read as a claim about which algorithms the NLA code
//! implements. Unused crates are audited, compiled and shipped for nothing, and
//! a reader cannot tell a placeholder from a primitive in use. This is the
//! `cargo machete` check as a test, so it runs in `cargo test` like everything
//! else.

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

/// Crates whose library name differs from their package name, so the source
/// cannot be searched for the name the manifest spells.
const LIB_NAMES: &[(&str, &str)] = &[("md-5", "md5")];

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

/// The names under `[dependencies]`, in manifest order. Stops at the next
/// table header, so `[dev-dependencies]` and the `[[bench]]` tables stay out.
fn declared_dependencies(manifest: &str) -> Vec<String> {
    manifest
        .lines()
        .skip_while(|line| line.trim() != "[dependencies]")
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with('['))
        .filter_map(|line| {
            let code = line.split('#').next().unwrap_or("");
            let (name, _) = code.split_once('=')?;
            let name = name.trim();
            (!name.is_empty()).then(|| name.to_string())
        })
        .collect()
}

#[test]
fn every_declared_dependency_is_referenced_in_the_sources() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = fs::read_to_string(root.join("Cargo.toml")).expect("readable manifest");
    let dependencies = declared_dependencies(&manifest);
    assert!(
        !dependencies.is_empty(),
        "no [dependencies] table found in the manifest"
    );

    // Tests and benches count as uses: a crate reached only from there is
    // still reached, and this guard is about crates nothing reaches at all.
    let mut files = Vec::new();
    for dir in ["src", "tests", "benches"] {
        let dir = root.join(dir);
        if dir.is_dir() {
            collect_rs_files(&dir, &mut files);
        }
    }
    let sources: Vec<String> = files
        .iter()
        .map(|file| {
            let text = fs::read_to_string(file).expect("readable source file");
            // Comments name crates we do not depend on any more, and doc links
            // mention plenty we never had; only code counts as a use.
            text.lines()
                .filter_map(|line| line.split("//").next())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect();

    let mut unused = Vec::new();
    for dependency in dependencies {
        let lib = LIB_NAMES
            .iter()
            .find(|(package, _)| *package == dependency)
            .map_or_else(|| dependency.replace('-', "_"), |(_, lib)| lib.to_string());
        let path_prefix = format!("{lib}::");
        if !sources.iter().any(|text| text.contains(&path_prefix)) {
            unused.push(dependency);
        }
    }

    assert!(
        unused.is_empty(),
        "dependencies declared but never used: {}",
        unused.join(", ")
    );
}
