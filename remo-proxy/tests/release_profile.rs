//! The release profile's overflow checks are a decision, held here (D-5 of
//! `docs/audit/2026-10-30-full-review/decisions.md`, 2026-10-31): on for the
//! crates whose arithmetic over bytes from the network runs once a
//! connection, the proxy's own code, the policy frame's writer and reader
//! and the certificate check (`remo-tls`), and the DER walk of the
//! server's key (`remo-spki`); off for core and the wasm crate, where the
//! checks measured 4 to 7 % on ZGFX and 28 % on RLE's planar path, and whose
//! parsers run with the checks on under `make check` and every fuzz target.
//!
//! Cargo reports no profile through `cargo metadata`, so this reads the root
//! manifest's text: a table header, then its `key = value` lines.

use std::collections::BTreeMap;

const ROOT_MANIFEST: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../Cargo.toml");

/// Every table of the manifest, by its header, as its `key = value` lines.
fn tables() -> BTreeMap<String, BTreeMap<String, String>> {
    let text = std::fs::read_to_string(ROOT_MANIFEST).expect("the root manifest is readable");
    let mut tables: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = header.to_string();
            tables.entry(current.clone()).or_default();
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            tables
                .entry(current.clone())
                .or_default()
                .insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    tables
}

fn overflow_checks(
    tables: &BTreeMap<String, BTreeMap<String, String>>,
    table: &str,
) -> Option<String> {
    tables.get(table)?.get("overflow-checks").cloned()
}

#[test]
fn the_release_profile_checks_overflow_in_the_crates_that_parse_the_network_once_a_connection() {
    let tables = tables();
    for package in ["remo-proxy", "remo-tls", "remo-spki"] {
        let table = format!("profile.release.package.{package}");
        assert_eq!(
            overflow_checks(&tables, &table).as_deref(),
            Some("true"),
            "{table} must set overflow-checks = true"
        );
    }
}

#[test]
fn the_release_profile_leaves_core_and_the_wasm_crate_at_cargos_default() {
    let tables = tables();
    assert_eq!(
        overflow_checks(&tables, "profile.release"),
        None,
        "the whole release profile was measured and declined (D-5); a crate is named on its own"
    );
    for package in ["remo-core", "remo-wasm"] {
        let table = format!("profile.release.package.{package}");
        assert_eq!(
            overflow_checks(&tables, &table),
            None,
            "{table} must not set overflow-checks: the cost on the codecs is measured in D-5 of docs/audit/2026-10-30-full-review/"
        );
    }
}
