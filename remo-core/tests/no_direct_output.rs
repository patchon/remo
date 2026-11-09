//! Guard: a library must never write to stdout/stderr on its own.
//!
//! Everything diagnostic goes through the `log` facade so the embedding binary
//! decides format, level and destination. This test scans the crate's own
//! sources so a stray `println!`/`eprintln!`/`dbg!` fails CI instead of
//! reaching a user's terminal.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use std::fs;
use std::path::Path;

const FORBIDDEN: &[&str] = &["println!", "eprintln!", "print!(", "eprint!(", "dbg!("];

fn collect_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).expect("readable source dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn core_sources_do_not_print_directly() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs_files(&src, &mut files);
    assert!(
        !files.is_empty(),
        "no sources found under {}",
        src.display()
    );

    let mut offenders = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).expect("readable source file");
        for (idx, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            if FORBIDDEN.iter().any(|m| code.contains(m)) {
                offenders.push(format!("{}:{}: {}", file.display(), idx + 1, line.trim()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "direct stdout/stderr writes found in remo-core (use log:: macros instead):\n{}",
        offenders.join("\n")
    );
}
