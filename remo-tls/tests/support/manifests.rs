//! The workspace's manifests as cargo reads them, for the guards that hold
//! rules about dependencies and features: `remo-tls/tests/one_provider.rs`,
//! `remo-live/tests/live_one_verifier.rs` and
//! `remo-wasm/tests/wasm_one_verifier.rs`, which include this file by
//! path so that there is one reading for the three.
//!
//! Each guard used to read `Cargo.toml` line by line, and each reading
//! missed forms cargo accepts: dotted keys (`rustls.features = ["ring"]`),
//! single-quoted strings, a header with a trailing comment, a renamed
//! dependency, `[workspace.dependencies]` inherited with
//! `x.workspace = true` (BT-T1, BT-D3 and BT-D10 of
//! `docs/audit/2026-10-10-browser-tls.md`). A guard that passes on a form it
//! cannot read is worse than none. `cargo metadata --no-deps --offline` is
//! cargo's own parser: it names each dependency's crate, the name it is
//! given under, its kind, its target, whether it is optional and keeps its
//! default features, and the features it turns on, and each package's
//! `[features]` table, with nothing resolved and no network.
//!
//! A rule is shown to catch a mutation by reading a mirror of the workspace
//! (`mirrored`): a temporary directory with the real root manifest and, for
//! each member, its manifest or the text a test gives in its place, beside
//! links to everything else the member has, since cargo looks for the
//! targets a manifest names.

// Each guard that includes this uses part of it.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;

/// A dependency table: `[dependencies]`, `[dev-dependencies]` or
/// `[build-dependencies]`, under a target or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Normal,
    Dev,
    Build,
}

/// One dependency entry as cargo reads it.
#[derive(Debug, Clone)]
pub struct Dependency {
    /// The crate it is.
    pub package: String,
    /// The name it is given under, which a feature value refers to it by:
    /// its rename, or the crate's name.
    pub key: String,
    pub kind: Kind,
    /// The `cfg` or triple of a `[target.<cfg>.*]` table.
    pub target: Option<String>,
    pub optional: bool,
    pub default_features: bool,
    pub features: Vec<String>,
}

impl Dependency {
    /// Where it is, for a refusal: `tls (rustls) in [target.cfg(unix).dependencies]`.
    pub fn at(&self) -> String {
        let name = if self.key == self.package {
            self.key.clone()
        } else {
            format!("{} ({})", self.key, self.package)
        };
        let table = match self.kind {
            Kind::Normal => "dependencies",
            Kind::Dev => "dev-dependencies",
            Kind::Build => "build-dependencies",
        };
        match &self.target {
            Some(target) => format!("{name} in [target.{target}.{table}]"),
            None => format!("{name} in [{table}]"),
        }
    }
}

/// A workspace member as cargo reads it.
#[derive(Debug, Clone)]
pub struct Package {
    pub name: String,
    pub dependencies: Vec<Dependency>,
    pub features: BTreeMap<String, Vec<String>>,
}

/// What a value of a `[features]` list turns on.
#[derive(Debug, PartialEq, Eq)]
pub enum Turns<'a> {
    /// Another feature of the same package.
    Feature(&'a str),
    /// A dependency (`dep:x`, or the implicit feature of an optional `x`).
    Dependency(&'a str),
    /// A feature of a dependency (`x/f`, or `x?/f`, which turns it on only
    /// if something else turns `x` on and so is still an ask for `f`).
    DependencyFeature(&'a str, &'a str),
}

impl Package {
    /// What `value`, a value of one of this package's feature lists, turns on.
    pub fn turns<'a>(&self, value: &'a str) -> Turns<'a> {
        if let Some(key) = value.strip_prefix("dep:") {
            return Turns::Dependency(key);
        }
        if let Some((key, feature)) = value.split_once('/') {
            return Turns::DependencyFeature(key.trim_end_matches('?'), feature);
        }
        if self.features.contains_key(value) {
            Turns::Feature(value)
        } else {
            Turns::Dependency(value)
        }
    }

    /// The entries given under `key`, which a feature value names.
    pub fn under(&self, key: &str) -> impl Iterator<Item = &Dependency> {
        let key = key.to_string();
        self.dependencies.iter().filter(move |d| d.key == key)
    }

    /// The crate `key` names, if an entry is given under it.
    pub fn package_of(&self, key: &str) -> Option<&str> {
        self.under(key).next().map(|d| d.package.as_str())
    }

    /// Every feature `asked` turns on, `asked` included, following each
    /// feature that names another of this package's.
    pub fn features_from(&self, asked: &[String]) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut pending: Vec<String> = asked.to_vec();
        while let Some(feature) = pending.pop() {
            if !seen.insert(feature.clone()) {
                continue;
            }
            for value in self.features.get(&feature).into_iter().flatten() {
                if let Turns::Feature(next) = self.turns(value) {
                    pending.push(next.to_string());
                }
            }
        }
        seen
    }

    /// Every value of every list `asked` turns on, through the features it
    /// names, each with the feature whose list holds it.
    pub fn values_from(&self, asked: &[String]) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for feature in self.features_from(asked) {
            for value in self.features.get(&feature).into_iter().flatten() {
                out.push((feature.clone(), value.clone()));
            }
        }
        out
    }
}

fn kind(value: &Value) -> Kind {
    match value.as_str() {
        Some("dev") => Kind::Dev,
        Some("build") => Kind::Build,
        _ => Kind::Normal,
    }
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s.as_str().map(str::to_string))
        .collect()
}

/// The members of the workspace whose root manifest is `manifest`.
fn read(manifest: &Path) -> Vec<Package> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let out = Command::new(cargo)
        .args([
            "metadata",
            "--no-deps",
            "--offline",
            "--format-version",
            "1",
        ])
        .arg("--manifest-path")
        .arg(manifest)
        .output()
        .expect("cargo metadata runs");
    assert!(
        out.status.success(),
        "cargo metadata on {}: {}",
        manifest.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    let metadata: Value = serde_json::from_slice(&out.stdout).expect("cargo metadata's JSON");
    let packages = metadata["packages"].as_array().expect("packages");
    assert!(
        !packages.is_empty(),
        "no packages in {}",
        manifest.display()
    );
    packages
        .iter()
        .map(|p| Package {
            name: p["name"].as_str().expect("a name").to_string(),
            dependencies: p["dependencies"]
                .as_array()
                .expect("dependencies")
                .iter()
                .map(|d| {
                    let package = d["name"].as_str().expect("a name").to_string();
                    Dependency {
                        key: d["rename"].as_str().unwrap_or(&package).to_string(),
                        package,
                        kind: kind(&d["kind"]),
                        target: d["target"].as_str().map(str::to_string),
                        optional: d["optional"].as_bool() == Some(true),
                        default_features: d["uses_default_features"].as_bool() != Some(false),
                        features: strings(&d["features"]),
                    }
                })
                .collect(),
            features: p["features"]
                .as_object()
                .expect("features")
                .iter()
                .map(|(name, list)| (name.clone(), strings(list)))
                .collect(),
        })
        .collect()
}

/// The workspace's root, the directory above the including crate's.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("a workspace above the crate")
        .to_path_buf()
}

/// The workspace's members as they are.
pub fn workspace() -> Vec<Package> {
    let members = read(&root().join("Cargo.toml"));
    for expected in ["remo-tls", "remo-wasm", "remo-live", "remo-proxy"] {
        assert!(
            members.iter().any(|p| p.name == expected),
            "{expected} is not among the members cargo reads"
        );
    }
    members
}

/// The manifest of `member`, a directory under the root, or `.` for the
/// root's own.
pub fn manifest_text(member: &str) -> String {
    fs::read_to_string(root().join(member).join("Cargo.toml"))
        .unwrap_or_else(|e| panic!("{member}/Cargo.toml: {e}"))
}

/// `text` with `from` replaced by `to`, which must change it: a mutation
/// that did not land would show a rule catching nothing.
pub fn mutated(text: &str, from: &str, to: &str) -> String {
    assert!(
        text.contains(from),
        "nothing to mutate: {from:?} is not in the text"
    );
    text.replace(from, to)
}

/// The workspace's members as cargo reads them with each `(member, text)`'s
/// manifest replaced by the text, `.` being the root's.
pub fn mirrored(replacing: &[(&str, &str)]) -> Vec<Package> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let real = root();
    let mirror = std::env::temp_dir().join(format!(
        "remo-manifests-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let text_for = |member: &str| {
        replacing
            .iter()
            .find(|(m, _)| *m == member)
            .map_or_else(|| manifest_text(member), |(_, text)| text.to_string())
    };
    fs::create_dir_all(&mirror).expect("a mirror directory");
    fs::write(mirror.join("Cargo.toml"), text_for(".")).expect("the root manifest");
    for entry in fs::read_dir(&real).expect("the workspace root") {
        let member = entry.expect("an entry").path();
        if !member.join("Cargo.toml").is_file() || member.ends_with("fuzz") {
            continue;
        }
        let name = member
            .file_name()
            .and_then(|n| n.to_str())
            .expect("a member name")
            .to_string();
        let here = mirror.join(&name);
        fs::create_dir_all(&here).expect("a member directory");
        for item in fs::read_dir(&member).expect("the member") {
            let item = item.expect("an entry").path();
            let file = item.file_name().expect("a name");
            if file == "Cargo.toml" || file == "target" {
                continue;
            }
            link(&item, &here.join(file));
        }
        fs::write(here.join("Cargo.toml"), text_for(&name)).expect("a member manifest");
    }
    let packages = read(&mirror.join("Cargo.toml"));
    // A link is removed as itself, never followed (std::fs::remove_dir_all).
    fs::remove_dir_all(&mirror).expect("the mirror removed");
    packages
}

/// The workspace is built on Linux and macOS alone.
#[cfg(unix)]
fn link(from: &Path, to: &Path) {
    std::os::unix::fs::symlink(from, to).expect("a link into the workspace");
}

/// The package `name` among `packages`.
pub fn package<'a>(packages: &'a [Package], name: &str) -> &'a Package {
    packages
        .iter()
        .find(|p| p.name == name)
        .unwrap_or_else(|| panic!("no {name} among the members"))
}
