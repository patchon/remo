//! Guard: each TLS provider is named in one place, and the base names none.
//!
//! The crate is a base that every target builds, a `native` feature on
//! aws-lc-rs, the provider of every native TLS here (the live checks' client,
//! and the proxy's HTTPS listener and test clients), and a `web` feature on
//! ring for the browser (`docs/design/2026-10-09-browser-tls.md`). Which
//! provider a build gets is decided by manifests, and a wrong one does not
//! show in a handshake: with ring turned on beside aws-lc-rs every other
//! test here passes, and `make check`'s one workspace build turns a feature
//! on for every member, so code that names the wrong provider compiles there
//! as soon as any member's manifest turns it on, as the proxy's
//! dev-dependencies did until they named aws-lc-rs alone. So this reads the
//! manifests, as cargo does (`support/manifests.rs`), and the sources.
//!
//! A feature is followed through the features it names, so an ask is what
//! it turns on in the end: `native = [..., "web"]` turns ring on, and a
//! member that asks for `native` asks for `web`.
//!
//! The rules, each a test below:
//!
//! 1. this crate has no `default` feature, which every entry naming it
//!    without `default-features = false` would turn on, the proxy's
//!    included; and every `rustls` entry of this manifest outside the
//!    dev-dependencies (target tables included) has `default-features =
//!    false` and names no provider feature and not `logging`, so the base
//!    builds no provider and writes no rustls log line;
//! 2. `native` turns on `rustls/aws_lc_rs` and `rustls/prefer-post-quantum`,
//!    and nothing of ring;
//! 3. `web` turns on `rustls/ring`, and nothing of aws-lc-rs;
//! 4. every `tokio-rustls` entry outside the dev-dependencies is optional,
//!    without its defaults, on aws-lc-rs;
//! 5. across the workspace, no other member names ring, no dependency entry
//!    of any member turns on a feature named `ring`, every `rustls` and
//!    `tokio-rustls` entry has `default-features = false` (the root's
//!    `[workspace.dependencies]` entry carries it to each member that
//!    inherits it, and a member may not turn the defaults back on: D-8,
//!    2026-10-31), remo-wasm names neither crate, and `web` is asked for
//!    by remo-wasm and this crate's tests alone;
//! 6. in the sources, ring is named only under `src/web.rs` and `src/web/`,
//!    and aws-lc-rs only in `src/native.rs` and `src/testing.rs`;
//! 7. in the sources, ml-kem is named only under `src/web/`, the hybrid
//!    group's directory, so a second copy of the group fails the build as a
//!    second verifier does (CLAUDE.md: the hybrid exists once);
//! 8. across the workspace, this crate's `testing` feature is asked for from
//!    a dev-dependency table alone (this crate's self dev-dependency, and
//!    remo-wasm's native-only one), never from `[dependencies]`,
//!    `[build-dependencies]`, a target's dependency table or a `[features]`
//!    value, and no other feature of this crate turns it on, so that the
//!    fixture server it builds reaches no binary;
//! 9. rustls's `logging` is `native`'s alone: a feature of this crate that
//!    turns it on, or turns on `tokio-rustls`, whose entry names it, turns
//!    `native` on, since the browser has no `LibraryCap` and rustls's
//!    `trace` lines would reach its console under `?log=trace`.
//!
//! A guard that passes on text it cannot read is worse than none, so each
//! rule is also shown to catch a mutation of the real text, read by cargo
//! from a mirror of the workspace.

use std::fs;
use std::path::{Path, PathBuf};

#[path = "support/manifests.rs"]
mod manifests;

use manifests::{
    manifest_text, mirrored, mutated, package, workspace, Dependency, Kind, Package, Turns,
};

const TLS: &str = "remo-tls";

/// The crates whose features choose the provider that is built.
const TLS_CRATES: &[&str] = &["rustls", "tokio-rustls"];

/// rustls's features that turn aws-lc-rs on, under each of its names:
/// `prefer-post-quantum` and `fips` imply `aws_lc_rs` (rustls 0.23.45).
const AWS_LC_RS_FEATURES: &[&str] = &["aws_lc_rs", "aws-lc-rs", "prefer-post-quantum", "fips"];

/// The crates that are aws-lc-rs, or carry it: `tokio-rustls`'s entry here
/// names `aws_lc_rs`.
const AWS_LC_RS_CRATES: &[&str] = &["aws-lc-rs", "aws-lc-sys", "tokio-rustls"];

/// Where ring may be named in `src/`: the browser's client and its hybrid
/// group, which run on it and nowhere else. A directory ends with `/`.
const RING_SOURCES: &[&str] = &["web.rs", "web/"];

/// Where aws-lc-rs may be named in `src/`: the tokio client's provider, and
/// the fixture server the `testing` feature gives other crates' tests, which
/// signs with it.
const AWS_LC_RS_SOURCES: &[&str] = &["native.rs", "testing.rs"];

/// Where ml-kem may be named in `src/`: the hybrid group's directory. The
/// group is the one piece of cryptographic code this tree owns and exists
/// once (CLAUDE.md), and a second copy would start by naming the crate, as a
/// second verifier starts by naming rustls. `web.rs` itself is outside it:
/// the client takes the group through `hybrid::X25519MLKEM768` and never
/// the KEM.
const HYBRID_SOURCES: &[&str] = &["web/"];

/// The crate a value of `p`'s feature lists turns on, or one of whose
/// features it turns on.
fn crate_of<'a>(p: &'a Package, value: &str) -> Option<&'a str> {
    match p.turns(value) {
        Turns::Dependency(key) | Turns::DependencyFeature(key, _) => p.package_of(key),
        Turns::Feature(_) => None,
    }
}

/// The feature of another crate a value turns on, if it names one.
fn feature_of<'a>(p: &Package, value: &'a str) -> Option<&'a str> {
    match p.turns(value) {
        Turns::DependencyFeature(_, feature) => Some(feature),
        _ => None,
    }
}

/// Whether a value turns ring on: the crate itself, or any crate's `ring`.
fn turns_ring_on(p: &Package, value: &str) -> bool {
    crate_of(p, value) == Some("ring") || feature_of(p, value) == Some("ring")
}

/// Whether a value turns aws-lc-rs on: a crate that is or carries it, or
/// one of rustls's features for it.
fn turns_aws_lc_rs_on(p: &Package, value: &str) -> bool {
    crate_of(p, value).is_some_and(|c| AWS_LC_RS_CRATES.contains(&c))
        || feature_of(p, value).is_some_and(|f| AWS_LC_RS_FEATURES.contains(&f))
}

/// Whether a value turns rustls's `logging` on: the feature of either TLS
/// crate, or an entry of one that names it or keeps its defaults, which
/// include it.
fn turns_logging_on(p: &Package, value: &str) -> bool {
    let key = match p.turns(value) {
        Turns::Dependency(key) | Turns::DependencyFeature(key, _) => key,
        Turns::Feature(_) => return false,
    };
    let tls_entries: Vec<&Dependency> = p
        .under(key)
        .filter(|d| TLS_CRATES.contains(&d.package.as_str()))
        .collect();
    !tls_entries.is_empty()
        && (feature_of(p, value) == Some("logging")
            || tls_entries
                .iter()
                .any(|d| d.default_features || d.features.iter().any(|f| f == "logging")))
}

/// How a refusal names a value that `asked` turns on through `feature`.
fn through(asked: &str, feature: &str, value: &str) -> String {
    if asked == feature {
        format!("{asked} turns on {value}")
    } else {
        format!("{asked} turns on {value} through {feature}")
    }
}

/// What an entry naming this crate asks of it: its features, and `default`
/// when it keeps its defaults and there is one.
fn asked_of(tls: &Package, d: &Dependency) -> Vec<String> {
    let mut asked = d.features.clone();
    if d.default_features && tls.features.contains_key("default") {
        asked.push("default".to_string());
    }
    asked
}

/// Whether asking `asked` of this crate turns `feature` on: `None` if not,
/// and otherwise the words a refusal adds, empty when it is asked for itself.
fn asks(tls: &Package, asked: &[String], feature: &str) -> Option<String> {
    if asked.iter().any(|a| a == feature) {
        return Some(String::new());
    }
    asked
        .iter()
        .find(|a| {
            tls.features_from(std::slice::from_ref(*a))
                .contains(feature)
        })
        .map(|a| format!(" through {a}"))
}

/// The feature of this crate a value of `m`'s feature lists asks for, if
/// it asks for one (`remo-tls/f`, `remo-tls?/f`, under any rename).
fn remo_tls_ask<'a>(m: &Package, value: &'a str) -> Option<&'a str> {
    match m.turns(value) {
        Turns::DependencyFeature(key, feature) if m.package_of(key) == Some(TLS) => Some(feature),
        _ => None,
    }
}

/// Rule 1: what this crate's `default` feature and its `rustls` entries, in
/// every table but the dev-dependencies', give against a provider-free base.
fn base_rustls_refusals(members: &[Package]) -> Vec<String> {
    let p = package(members, TLS);
    let mut found = Vec::new();
    if let Some(list) = p.features.get("default") {
        found.push(format!("a default feature: {list:?}"));
    }
    let built: Vec<&Dependency> = p
        .dependencies
        .iter()
        .filter(|d| d.package == "rustls" && d.kind != Kind::Dev)
        .collect();
    if !built
        .iter()
        .any(|d| d.kind == Kind::Normal && d.target.is_none())
    {
        found.push("no rustls in [dependencies]".to_string());
    }
    for d in built {
        if d.default_features {
            found.push(format!("{} keeps its default features", d.at()));
        }
        for feature in &d.features {
            if AWS_LC_RS_FEATURES.contains(&feature.as_str())
                || feature == "ring"
                || feature == "logging"
            {
                found.push(format!("{} names {feature}", d.at()));
            }
        }
    }
    found
}

/// Rule 2: what `native` gives against aws-lc-rs alone.
fn native_refusals(members: &[Package]) -> Vec<String> {
    let p = package(members, TLS);
    if !p.features.contains_key("native") {
        return vec!["no native in [features]".to_string()];
    }
    let values = p.values_from(&["native".to_string()]);
    let mut found = Vec::new();
    for needed in ["rustls/aws_lc_rs", "rustls/prefer-post-quantum"] {
        if !values.iter().any(|(_, value)| value == needed) {
            found.push(format!("native does not turn on {needed}"));
        }
    }
    for (feature, value) in &values {
        if turns_ring_on(p, value) {
            found.push(through("native", feature, value));
        }
    }
    found
}

/// Rule 3: what `web` gives against ring alone.
fn web_refusals(members: &[Package]) -> Vec<String> {
    let p = package(members, TLS);
    if !p.features.contains_key("web") {
        return vec!["no web in [features]".to_string()];
    }
    let values = p.values_from(&["web".to_string()]);
    let mut found = Vec::new();
    if !values.iter().any(|(_, value)| value == "rustls/ring") {
        found.push("web does not turn on rustls/ring".to_string());
    }
    for (feature, value) in &values {
        if turns_aws_lc_rs_on(p, value) {
            found.push(through("web", feature, value));
        }
    }
    found
}

/// Rule 4: what the `tokio-rustls` entries, in every table but the
/// dev-dependencies', give against an optional client on aws-lc-rs.
fn tokio_rustls_refusals(members: &[Package]) -> Vec<String> {
    let p = package(members, TLS);
    let built: Vec<&Dependency> = p
        .dependencies
        .iter()
        .filter(|d| d.package == "tokio-rustls" && d.kind != Kind::Dev)
        .collect();
    let mut found = Vec::new();
    if !built
        .iter()
        .any(|d| d.kind == Kind::Normal && d.target.is_none())
    {
        found.push("no tokio-rustls in [dependencies]".to_string());
    }
    for d in built {
        if d.default_features {
            found.push(format!("{} keeps its default features", d.at()));
        }
        if !d.features.iter().any(|f| f == "aws_lc_rs") {
            found.push(format!("{} does not name aws_lc_rs", d.at()));
        }
        if d.features.iter().any(|f| f == "ring") {
            found.push(format!("{} names ring", d.at()));
        }
        if !d.optional {
            found.push(format!("{} is not optional", d.at()));
        }
    }
    found
}

/// Rule 5: what the workspace's members give against ring being this
/// crate's `web` feature's alone, every TLS crate being built without its
/// defaults, and `web` being asked for by remo-wasm alone.
fn workspace_refusals(members: &[Package]) -> Vec<String> {
    let tls = package(members, TLS);
    let mut found = Vec::new();
    for m in members {
        let member = &m.name;
        let here = *member == TLS;
        // The browser is the one client on ring, so `web` is its to ask for,
        // and this crate's own tests'.
        let may_ask_for_web = here || *member == "remo-wasm";
        for d in &m.dependencies {
            if !here && d.package == "ring" {
                found.push(format!("{member}: {} is ring itself", d.at()));
            }
            // An entry's own feature list turns ring on as `[features]`
            // does, on any crate (rustls-webpki has one too), and with its
            // defaults off the rule below does not see it. This crate's
            // entries included: its ring comes through `web` and never an
            // entry.
            if d.features.iter().any(|f| f == "ring") {
                found.push(format!("{member}: {} names ring", d.at()));
            }
            if d.package == TLS && !may_ask_for_web {
                if let Some(how) = asks(tls, &asked_of(tls, d), "web") {
                    found.push(format!("{member}: {} asks for web{how}", d.at()));
                }
            }
            if TLS_CRATES.contains(&d.package.as_str()) {
                if *member == "remo-wasm" {
                    found.push(format!("{member}: {} names a TLS crate", d.at()));
                }
                if d.default_features {
                    found.push(format!("{member}: {} keeps its default features", d.at()));
                }
            }
        }
        for (name, list) in &m.features {
            for value in list {
                if !here && turns_ring_on(m, value) {
                    found.push(format!("{member}: feature {name} turns on {value}"));
                }
                if may_ask_for_web {
                    continue;
                }
                if let Some(how) =
                    remo_tls_ask(m, value).and_then(|asked| asks(tls, &[asked.to_string()], "web"))
                {
                    found.push(format!("{member}: feature {name} asks for {value}{how}"));
                }
            }
        }
    }
    found
}

/// Rule 8: what the workspace's members give against `testing` being a
/// dev-dependency's ask alone. The feature is a fixture server for other
/// crates' tests and never for a binary (`src/testing.rs`), and an entry in
/// a table that is not a dev-dependency table, a `[features]` value, or
/// another feature of this crate builds it into the member's own targets.
fn testing_refusals(members: &[Package]) -> Vec<String> {
    let tls = package(members, TLS);
    let mut found = Vec::new();
    for m in members {
        let member = &m.name;
        for d in &m.dependencies {
            if d.package != TLS || d.kind == Kind::Dev {
                continue;
            }
            if let Some(how) = asks(tls, &asked_of(tls, d), "testing") {
                found.push(format!("{member}: {} asks for testing{how}", d.at()));
            }
        }
        for (name, list) in &m.features {
            for value in list {
                if let Some(how) = remo_tls_ask(m, value)
                    .and_then(|asked| asks(tls, &[asked.to_string()], "testing"))
                {
                    found.push(format!("{member}: feature {name} asks for {value}{how}"));
                }
            }
        }
    }
    for name in tls.features.keys() {
        if name != "testing"
            && tls
                .features_from(std::slice::from_ref(name))
                .contains("testing")
        {
            found.push(format!("{TLS}: feature {name} turns on testing"));
        }
    }
    found
}

/// Rule 9: what this crate's features give against rustls's `logging`
/// being `native`'s alone.
fn logging_refusals(members: &[Package]) -> Vec<String> {
    let p = package(members, TLS);
    let mut found = Vec::new();
    for name in p.features.keys() {
        let asked = [name.clone()];
        if p.features_from(&asked).contains("native") {
            continue;
        }
        for (feature, value) in p.values_from(&asked) {
            if turns_logging_on(p, &value) {
                found.push(format!(
                    "{} without native",
                    through(name, &feature, &value)
                ));
            }
        }
    }
    found
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `line` holds `word` as a whole path segment: not part of a longer
/// identifier on either side, so that `String::` is not `ring` and a
/// `spring` is not either, while an alias (`{ring as p}`, `use ::ring as r`,
/// `use ml_kem as kem`) still is (PX-14).
fn names_segment(line: &str, word: &str) -> bool {
    line.match_indices(word).any(|(at, _)| {
        !line[..at].chars().next_back().is_some_and(is_word)
            && !line[at + word.len()..].chars().next().is_some_and(is_word)
    })
}

/// Whether `line`, if it is code, names ring.
fn names_ring(line: &str) -> bool {
    names_segment(line, "ring")
}

/// Whether `line`, if it is code, names ml-kem.
fn names_ml_kem(line: &str) -> bool {
    names_segment(line, "ml_kem")
}

/// Whether `path` is one of `places`, or under one that ends with `/`.
fn in_place(path: &str, places: &[&str]) -> bool {
    places
        .iter()
        .any(|place| path == *place || (place.ends_with('/') && path.starts_with(place)))
}

/// Rule 6: what the sources, each by its path under `src/`, give against
/// each provider's one place.
fn source_refusals(sources: &[(&str, &str)]) -> Vec<String> {
    let mut found = Vec::new();
    for (path, text) in sources {
        let code: Vec<&str> = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect();
        if !in_place(path, RING_SOURCES) && code.iter().any(|line| names_ring(line)) {
            found.push(format!("{path} names ring"));
        }
        if !in_place(path, AWS_LC_RS_SOURCES) && code.iter().any(|line| line.contains("aws_lc_rs"))
        {
            found.push(format!("{path} names aws_lc_rs"));
        }
        if !in_place(path, HYBRID_SOURCES) && code.iter().any(|line| names_ml_kem(line)) {
            found.push(format!("{path} names ml_kem"));
        }
    }
    found
}

fn none() -> Vec<String> {
    Vec::new()
}

/// The members cargo reads with this crate's manifest replaced by `text`.
fn tls_as(text: &str) -> Vec<Package> {
    mirrored(&[(TLS, text)])
}

/// `found`, sorted, for refusals from several members, whose order is
/// cargo's.
fn sorted(mut found: Vec<String>) -> Vec<String> {
    found.sort();
    found
}

// ------------------------------------------------------------------ rule 1

#[test]
fn the_base_rustls_names_no_provider() {
    assert_eq!(base_rustls_refusals(&workspace()), none());
}

#[test]
fn rule_1_catches_a_provider_in_the_base_entry() {
    let real = manifest_text(TLS);
    let base = "features = [\"std\", \"tls12\"]";
    for gained in ["aws_lc_rs", "ring", "prefer-post-quantum", "logging"] {
        let with = format!("features = [\"std\", \"tls12\", \"{gained}\"]");
        assert_eq!(
            base_rustls_refusals(&tls_as(&mutated(&real, base, &with))),
            [format!("rustls in [dependencies] names {gained}")]
        );
    }
    // The entry inherits the root's `default-features = false`
    // (`[workspace.dependencies]`, D-8): a member that stops inheriting
    // without saying so itself, or turns the defaults back on over the
    // root's, keeps them, and so does every member when the root's entry
    // loses it.
    for (from, to) in [
        (
            "rustls = { workspace = true, features = [\"std\"",
            "rustls = { version = \"0.23\", features = [\"std\"",
        ),
        (
            "rustls = { workspace = true, features = [\"std\"",
            "rustls = { workspace = true, default-features = true, features = [\"std\"",
        ),
    ] {
        assert_eq!(
            base_rustls_refusals(&tls_as(&mutated(&real, from, to))),
            ["rustls in [dependencies] keeps its default features"]
        );
    }
    assert_eq!(
        base_rustls_refusals(&mirrored(&[(
            ".",
            &mutated(
                &manifest_text("."),
                "rustls = { version = \"0.23\", default-features = false }",
                "rustls = \"0.23\""
            )
        )])),
        ["rustls in [dependencies] keeps its default features"]
    );
    // A second rustls entry in a target table is the base's as well, here
    // in the dotted keys and single quotes a line reader missed, under a
    // header with a trailing comment.
    let target = concat!(
        "\n[target.'cfg(unix)'.dependencies] # unix only\n",
        "rustls.version = '0.23'\n",
        "rustls.default-features = false\n",
        "rustls.features = ['ring', 'std']\n",
    );
    assert_eq!(
        base_rustls_refusals(&tls_as(&format!("{real}{target}"))),
        ["rustls in [target.cfg(unix).dependencies] names ring"]
    );
    // A dev-dependency's rustls is the tests' and not the base's, so rule 1
    // leaves it alone; what it may not do is name ring, which rule 5 holds
    // for this crate's entries as for every member's.
    let with_dev = tls_as(&mutated(
        &real,
        "[dev-dependencies]\n",
        "[dev-dependencies]\nrustls = { version = \"0.23\", default-features = false, features = [\"ring\", \"std\"] }\n",
    ));
    assert_eq!(base_rustls_refusals(&with_dev), none());
    assert_eq!(
        workspace_refusals(&with_dev),
        ["remo-tls: rustls in [dev-dependencies] names ring"]
    );
    let bare = Package {
        name: TLS.to_string(),
        dependencies: Vec::new(),
        features: Default::default(),
    };
    assert_eq!(
        base_rustls_refusals(&[bare]),
        ["no rustls in [dependencies]"]
    );
}

/// A `default` feature reaches every entry that keeps its defaults, and
/// the proxy's and the live checks' do, so `default = ["web"]` would build ring into them.
#[test]
fn rule_1_catches_a_default_feature() {
    let members = tls_as(&mutated(
        &manifest_text(TLS),
        "testing = [\"native\"]",
        "testing = [\"native\"]\ndefault = [\"web\"]",
    ));
    assert_eq!(
        base_rustls_refusals(&members),
        ["a default feature: [\"web\"]"]
    );
    assert_eq!(
        sorted(workspace_refusals(&members)),
        [
            "remo-live: remo-tls in [dependencies] asks for web through default",
            "remo-proxy: remo-tls in [dependencies] asks for web through default",
            "remo-proxy: remo-tls in [dev-dependencies] asks for web through default",
        ]
    );
}

// ------------------------------------------------------------------ rule 2

#[test]
fn native_names_aws_lc_rs_and_nothing_of_ring() {
    assert_eq!(native_refusals(&workspace()), none());
}

#[test]
fn rule_2_catches_native_losing_post_quantum_or_gaining_ring() {
    let real = manifest_text(TLS);
    let pair = "\"rustls/aws_lc_rs\", \"rustls/prefer-post-quantum\", ";
    assert_eq!(
        native_refusals(&tls_as(&mutated(&real, pair, "\"rustls/aws_lc_rs\", "))),
        ["native does not turn on rustls/prefer-post-quantum"]
    );
    assert_eq!(
        native_refusals(&tls_as(&mutated(
            &real,
            pair,
            "\"rustls/prefer-post-quantum\", "
        ))),
        ["native does not turn on rustls/aws_lc_rs"]
    );
    let end = "\"rustls/logging\"]";
    for gained in ["rustls/ring", "dep:ring"] {
        assert_eq!(
            native_refusals(&tls_as(&mutated(
                &real,
                end,
                &format!("\"rustls/logging\", \"{gained}\"]")
            ))),
            [format!("native turns on {gained}")]
        );
    }
    // A feature naming another turns on what that one does.
    assert_eq!(
        native_refusals(&tls_as(&mutated(
            &real,
            end,
            "\"rustls/logging\", \"web\"]"
        ))),
        [
            "native turns on dep:ring through web",
            "native turns on rustls/ring through web",
        ]
    );
    let bare = Package {
        name: TLS.to_string(),
        dependencies: Vec::new(),
        features: Default::default(),
    };
    assert_eq!(native_refusals(&[bare]), ["no native in [features]"]);
}

// ------------------------------------------------------------------ rule 3

#[test]
fn web_names_ring_and_nothing_of_aws_lc_rs() {
    assert_eq!(web_refusals(&workspace()), none());
}

#[test]
fn rule_3_catches_web_gaining_aws_lc_rs_or_losing_ring() {
    let real = manifest_text(TLS);
    let end = "\"rustls/ring\"]";
    assert_eq!(
        web_refusals(&tls_as(&mutated(
            &real,
            end,
            "\"rustls/ring\", \"rustls/aws_lc_rs\"]"
        ))),
        ["web turns on rustls/aws_lc_rs"]
    );
    // tokio-rustls's entry names aws_lc_rs, so it is aws-lc-rs by another name.
    assert_eq!(
        web_refusals(&tls_as(&mutated(
            &real,
            end,
            "\"rustls/ring\", \"dep:tokio-rustls\"]"
        ))),
        ["web turns on dep:tokio-rustls"]
    );
    assert_eq!(
        web_refusals(&tls_as(&mutated(&real, ", \"rustls/ring\"]", "]"))),
        ["web does not turn on rustls/ring"]
    );
    assert_eq!(
        web_refusals(&tls_as(&mutated(
            &real,
            end,
            "\"rustls/ring\", \"native\"]"
        ))),
        [
            "web turns on dep:tokio-rustls through native",
            "web turns on rustls/aws_lc_rs through native",
            "web turns on rustls/prefer-post-quantum through native",
        ]
    );
}

// ------------------------------------------------------------------ rule 4

#[test]
fn tokio_rustls_is_optional_on_aws_lc_rs() {
    assert_eq!(tokio_rustls_refusals(&workspace()), none());
}

#[test]
fn rule_4_catches_tokio_rustls_with_its_defaults_or_not_optional() {
    let real = manifest_text(TLS);
    let entry = "tokio-rustls = { workspace = true, features = [\"aws_lc_rs\", \"tls12\", \"logging\"], optional = true }";
    for (change, refusal) in [
        // Inheriting is what turns the defaults off (the root's entry says
        // `default-features = false`): an entry of its own without saying
        // so, or one turning them back on, keeps them.
        (
            entry.replace("workspace = true", "version = \"0.26\""),
            "keeps its default features",
        ),
        (
            entry.replace(
                "workspace = true",
                "workspace = true, default-features = true",
            ),
            "keeps its default features",
        ),
        (
            entry.replace("\"aws_lc_rs\", ", ""),
            "does not name aws_lc_rs",
        ),
        (entry.replace("\"tls12\"", "\"ring\""), "names ring"),
    ] {
        assert_eq!(
            tokio_rustls_refusals(&tls_as(&mutated(&real, entry, &change))),
            [format!("tokio-rustls in [dependencies] {refusal}")]
        );
    }
    // cargo refuses `dep:` on an entry that is not optional, so `native`
    // loses it with the entry's `optional`.
    assert_eq!(
        tokio_rustls_refusals(&tls_as(&mutated(
            &mutated(&real, entry, &entry.replace(", optional = true", "")),
            "\"dep:tokio-rustls\", ",
            ""
        ))),
        ["tokio-rustls in [dependencies] is not optional"]
    );
    // A second entry in a target table is held to the same four rules.
    let target = "\n[target.'cfg(unix)'.dependencies]\ntokio-rustls = { version = \"0.26\", default-features = false, features = [\"ring\"], optional = true }\n";
    assert_eq!(
        tokio_rustls_refusals(&tls_as(&format!("{real}{target}"))),
        [
            "tokio-rustls in [target.cfg(unix).dependencies] does not name aws_lc_rs",
            "tokio-rustls in [target.cfg(unix).dependencies] names ring",
        ]
    );
    // A dev-dependency's tokio-rustls is the tests' and not the client's, so
    // rule 4 leaves it alone; ring on it is rule 5's.
    let with_dev = tls_as(&mutated(
        &real,
        "[dev-dependencies]\n",
        "[dev-dependencies]\ntokio-rustls = { version = \"0.26\", default-features = false, features = [\"ring\"] }\n",
    ));
    assert_eq!(tokio_rustls_refusals(&with_dev), none());
    assert_eq!(
        workspace_refusals(&with_dev),
        ["remo-tls: tokio-rustls in [dev-dependencies] names ring"]
    );
}

// ------------------------------------------------------------------ rule 5

#[test]
fn the_workspace_builds_ring_here_alone_and_no_tls_crate_with_its_defaults() {
    assert_eq!(workspace_refusals(&workspace()), none());
}

#[test]
fn rule_5_catches_ring_elsewhere_a_default_tls_crate_and_rustls_in_the_wasm() {
    let core = manifest_text("remo-core");
    assert_eq!(
        workspace_refusals(&mirrored(&[(
            "remo-core",
            &mutated(
                &core,
                "[dependencies]\n",
                "[dependencies]\nring = \"0.17\"\n"
            )
        )])),
        ["remo-core: ring in [dependencies] is ring itself"]
    );
    let proxy = manifest_text("remo-proxy");
    assert_eq!(
        workspace_refusals(&mirrored(&[(
            "remo-proxy",
            &format!("{proxy}\n[features]\nweb = [\"rustls/ring\"]\n")
        )])),
        ["remo-proxy: feature web turns on rustls/ring"]
    );
    let live = manifest_text("remo-live");
    assert_eq!(
        workspace_refusals(&mirrored(&[(
            "remo-live",
            &mutated(
                &live,
                "rustls = { workspace = true, features = [\"aws_lc_rs\", \"std\", \"tls12\"] }",
                "rustls = { version = \"0.23\", features = [\"aws_lc_rs\"] }"
            )
        )])),
        ["remo-live: rustls in [dev-dependencies] keeps its default features"]
    );
    // Under another name, in the native-only dev table.
    let wasm = manifest_text("remo-wasm");
    assert_eq!(
        workspace_refusals(&mirrored(&[(
            "remo-wasm",
            &mutated(
                &wasm,
                "proptest = { workspace = true }\n",
                "proptest = { workspace = true }\ntls = { package = \"rustls\", version = \"0.23\", default-features = false }\n"
            )
        )])),
        ["remo-wasm: tls (rustls) in [target.cfg(not(target_arch = \"wasm32\")).dev-dependencies] names a TLS crate"]
    );
}

/// ring reaches a build through any entry's own feature list as well as
/// through `[features]`, rustls-webpki's included, and through an entry
/// inherited from `[workspace.dependencies]`, which carries the root's
/// features into the member's.
#[test]
fn rule_5_catches_ring_named_on_an_entry() {
    let core = manifest_text("remo-core");
    assert_eq!(
        workspace_refusals(&mirrored(&[(
            "remo-core",
            &mutated(
                &core,
                "[dependencies]\n",
                "[dependencies]\nwebpki = { package = \"rustls-webpki\", version = \"0.103\", default-features = false, features = [\"ring\"] }\n"
            )
        )])),
        ["remo-core: webpki (rustls-webpki) in [dependencies] names ring"]
    );
    // Every `rustls` entry inherits the root's (D-8), so ring named there
    // reaches each of them, and the rule names each.
    assert_eq!(
        sorted(workspace_refusals(&mirrored(&[(
            ".",
            &mutated(
                &manifest_text("."),
                "rustls = { version = \"0.23\", default-features = false }",
                "rustls = { version = \"0.23\", default-features = false, features = [\"ring\"] }"
            )
        )]))),
        [
            "remo-live: rustls in [dev-dependencies] names ring",
            "remo-proxy: rustls in [dependencies] names ring",
            "remo-tls: rustls in [dependencies] names ring",
        ]
    );
    // And on the member's own list over the root's.
    assert_eq!(
        workspace_refusals(&mirrored(&[(
            "remo-proxy",
            &mutated(
                &manifest_text("remo-proxy"),
                "rustls = { workspace = true, features = [\"aws_lc_rs\", \"std\", \"tls12\", \"logging\"] }",
                "rustls = { workspace = true, features = [\"aws_lc_rs\", \"std\", \"tls12\", \"logging\", \"ring\"] }"
            )
        )])),
        ["remo-proxy: rustls in [dependencies] names ring"]
    );
    // This crate's own entries too: ring is `web`'s to turn on, through
    // `[features]`, and never an entry's.
    assert_eq!(
        workspace_refusals(&tls_as(&mutated(
            &manifest_text(TLS),
            "\"aws_lc_rs\", \"tls12\", \"logging\"], optional",
            "\"aws_lc_rs\", \"tls12\", \"logging\", \"ring\"], optional"
        ))),
        ["remo-tls: tokio-rustls in [dependencies] names ring"]
    );
}

/// The browser is the one client built on ring, so `remo-tls`'s `web`
/// feature is remo-wasm's to ask for and this crate's own tests'; a
/// native binary asking for it, under any name or through any feature that
/// turns it on, would build ring into itself for nothing.
#[test]
fn rule_5_catches_web_asked_for_outside_the_wasm() {
    let proxy = manifest_text("remo-proxy");
    let entry = "remo-tls = { path = \"../remo-tls\" }";
    assert_eq!(
        workspace_refusals(&mirrored(&[(
            "remo-proxy",
            &mutated(
                &proxy,
                entry,
                "remo-tls = { path = \"../remo-tls\", features = [\"web\"] }"
            )
        )])),
        ["remo-proxy: remo-tls in [dependencies] asks for web"]
    );
    assert_eq!(
        workspace_refusals(&mirrored(&[(
            "remo-proxy",
            &mutated(
                &proxy,
                entry,
                "tls = { package = 'remo-tls', path = '../remo-tls', version = '0.1.0', features = ['web'] }"
            )
        )])),
        ["remo-proxy: tls (remo-tls) in [dependencies] asks for web"]
    );
    assert_eq!(
        workspace_refusals(&mirrored(&[(
            "remo-proxy",
            &format!("{proxy}\n[features]\nbrowser = [\"remo-tls/web\"]\n")
        )])),
        ["remo-proxy: feature browser asks for remo-tls/web"]
    );
    // `native` made to turn `web` on is rule 2's, and an ask for web from
    // every member that asks for native.
    let members = tls_as(&mutated(
        &manifest_text(TLS),
        "\"rustls/logging\"]",
        "\"rustls/logging\", \"web\"]",
    ));
    assert_eq!(
        sorted(workspace_refusals(&members)),
        [
            "remo-live: remo-tls in [dependencies] asks for web through native",
            "remo-proxy: remo-tls in [dev-dependencies] asks for web through native",
        ]
    );
}

/// A feature value's spellings, the optional `x?/f` among them, which
/// cargo accepts only on an optional entry, so no mirror shows it.
#[test]
fn a_feature_value_is_read_in_each_spelling() {
    let p = Package {
        name: "m".to_string(),
        dependencies: vec![Dependency {
            package: TLS.to_string(),
            key: "tls".to_string(),
            kind: Kind::Normal,
            target: None,
            optional: true,
            default_features: false,
            features: Vec::new(),
        }],
        features: [("browser".to_string(), vec!["tls?/web".to_string()])]
            .into_iter()
            .collect(),
    };
    assert_eq!(p.turns("browser"), Turns::Feature("browser"));
    assert_eq!(p.turns("tls"), Turns::Dependency("tls"));
    assert_eq!(p.turns("dep:tls"), Turns::Dependency("tls"));
    assert_eq!(p.turns("tls/web"), Turns::DependencyFeature("tls", "web"));
    assert_eq!(p.turns("tls?/web"), Turns::DependencyFeature("tls", "web"));
    assert_eq!(remo_tls_ask(&p, "tls?/web"), Some("web"));
    assert_eq!(remo_tls_ask(&p, "other/web"), None);
}

// ------------------------------------------------------------------ rule 6

/// Every `.rs` file under `src/`, by its path there, with its text.
fn crate_sources() -> Vec<(String, String)> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut pending = vec![src.clone()];
    let mut out = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).expect("readable source dir") {
            let path: PathBuf = entry.expect("dir entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&path).expect("readable source file");
                let under = path.strip_prefix(&src).expect("under src");
                out.push((under.to_string_lossy().replace('\\', "/"), text));
            }
        }
    }
    assert!(!out.is_empty(), "no sources found to scan");
    out
}

#[test]
fn the_sources_name_each_provider_in_its_one_place() {
    let sources = crate_sources();
    let borrowed: Vec<(&str, &str)> = sources
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    assert_eq!(source_refusals(&borrowed), none());
}

#[test]
fn rule_6_catches_a_provider_named_outside_its_place() {
    assert_eq!(
        source_refusals(&[("lib.rs", "use rustls::crypto::ring as provider;")]),
        ["lib.rs names ring"]
    );
    assert_eq!(
        source_refusals(&[(
            "verify.rs",
            "    let rng = ring::rand::SystemRandom::new();"
        )]),
        ["verify.rs names ring"]
    );
    assert_eq!(
        source_refusals(&[("verify.rs", "rustls::crypto::aws_lc_rs::default_provider()")]),
        ["verify.rs names aws_lc_rs"]
    );
    // A line may name both, and each is said once.
    assert_eq!(
        source_refusals(&[("lib.rs", "aws_lc_rs::x();\ncrypto::ring::y();\nring::z();")]),
        ["lib.rs names ring", "lib.rs names aws_lc_rs"]
    );
    // An alias is still the crate (PX-14, inventory 2026-10-17).
    for aliased in [
        "use rustls::crypto::{ring as p};",
        "use ::ring as r;",
        "use rustls::crypto::{self, ring};",
        "extern crate ring;",
    ] {
        assert_eq!(
            source_refusals(&[("verify.rs", aliased)]),
            ["verify.rs names ring"],
            "{aliased}"
        );
    }
    // In their places, and in comments, and `String::` is not ring.
    assert_eq!(
        source_refusals(&[
            ("web.rs", "use rustls::crypto::ring;\nring::rand::SystemRandom::new();"),
            ("web/hybrid.rs", "use ring::agreement;"),
            ("native.rs", "rustls::crypto::aws_lc_rs::default_provider()"),
            ("testing.rs", "rustls::crypto::aws_lc_rs::default_provider()"),
            ("lib.rs", "// ring has no post-quantum group; crypto::ring and aws_lc_rs differ\nlet s = String::new();\nlet spring = 1;\n/// aws_lc_rs is native's"),
        ]),
        none()
    );
}

// ------------------------------------------------------------------ rule 7

/// The hybrid group exists once, under `src/web/`, so ml-kem named anywhere
/// else is a second copy starting.
#[test]
fn rule_7_catches_ml_kem_named_outside_the_hybrids_directory() {
    assert_eq!(
        source_refusals(&[("lib.rs", "use ml_kem::MlKem768;")]),
        ["lib.rs names ml_kem"]
    );
    // The client's own file is outside it: it takes the group through
    // `hybrid::X25519MLKEM768`, never the KEM.
    assert_eq!(
        source_refusals(&[(
            "web.rs",
            "let dk = ml_kem::DecapsulationKey::<ml_kem::MlKem768>::from_seed(seed);"
        )]),
        ["web.rs names ml_kem"]
    );
    for aliased in ["use ml_kem as kem;", "use ::ml_kem;", "use {ml_kem};"] {
        assert_eq!(
            source_refusals(&[("lib.rs", aliased)]),
            ["lib.rs names ml_kem"],
            "{aliased}"
        );
    }
    // In its place, in a comment, and an identifier ending in the letters.
    assert_eq!(
        source_refusals(&[
            ("web/hybrid.rs", "use ml_kem::{Decapsulate, MlKem768};"),
            (
                "lib.rs",
                "// ml_kem::MlKem768 is the hybrid's\nlet x = my_ml_kem::x();"
            ),
        ]),
        none()
    );
}

// ------------------------------------------------------------------ rule 8

#[test]
fn the_workspace_asks_for_testing_from_dev_dependencies_alone() {
    assert_eq!(testing_refusals(&workspace()), none());
}

/// `testing` is a fixture server for other crates' tests and never for a
/// binary, so a member may ask for it from a dev-dependency table alone:
/// this crate's self dev-dependency, and remo-wasm's native-only one. An
/// entry in `[dependencies]` or `[build-dependencies]`, in a target table
/// or not, a `[features]` value, or another feature of this crate that
/// turns it on, would build the server into a binary.
#[test]
fn rule_8_catches_testing_asked_for_outside_a_dev_dependency() {
    let proxy = manifest_text("remo-proxy");
    assert_eq!(
        testing_refusals(&mirrored(&[(
            "remo-proxy",
            &mutated(
                &proxy,
                "remo-tls = { path = \"../remo-tls\" }",
                "remo-tls = { path = \"../remo-tls\", features = [\"testing\"] }"
            )
        )])),
        ["remo-proxy: remo-tls in [dependencies] asks for testing"]
    );
    assert_eq!(
        testing_refusals(&mirrored(&[(
            "remo-proxy",
            &mutated(
                &proxy,
                "features = [\"native\"] }",
                "features = [\"native\", \"testing\"] }"
            )
        )])),
        none()
    );
    let live = manifest_text("remo-live");
    for (table, shown) in [
        (
            "[target.'cfg(unix)'.dependencies]",
            "[target.cfg(unix).dependencies]",
        ),
        ("[build-dependencies]", "[build-dependencies]"),
    ] {
        assert_eq!(
            testing_refusals(&mirrored(&[(
                "remo-live",
                &format!("{live}\n{table}\nremo-tls = {{ path = \"../remo-tls\", features = [\"testing\"] }}\n")
            )])),
            [format!("remo-live: remo-tls in {shown} asks for testing")]
        );
    }
    assert_eq!(
        testing_refusals(&mirrored(&[(
            "remo-proxy",
            &format!("{proxy}\n[features]\nx = [\"remo-tls/testing\"]\n")
        )])),
        ["remo-proxy: feature x asks for remo-tls/testing"]
    );
    // Another feature of this crate that turns testing on carries it to
    // every entry that asks for that one.
    assert_eq!(
        testing_refusals(&tls_as(&mutated(
            &manifest_text(TLS),
            "\"rustls/ring\"]",
            "\"rustls/ring\", \"testing\"]"
        ))),
        [
            "remo-wasm: remo-tls in [dependencies] asks for testing through web",
            "remo-tls: feature web turns on testing",
        ]
    );
    // Another crate's `testing` is not it.
    assert_eq!(
        testing_refusals(&mirrored(&[(
            "remo-proxy",
            &format!("{proxy}\n[features]\nx = [\"remo-tls/native\"]\n")
        )])),
        none()
    );
}

// ------------------------------------------------------------------ rule 9

#[test]
fn rustls_logging_is_natives_alone() {
    assert_eq!(logging_refusals(&workspace()), none());
}

#[test]
fn rule_9_catches_logging_turned_on_without_native() {
    let real = manifest_text(TLS);
    let end = "\"rustls/ring\"]";
    assert_eq!(
        logging_refusals(&tls_as(&mutated(
            &real,
            end,
            "\"rustls/ring\", \"rustls/logging\"]"
        ))),
        ["web turns on rustls/logging without native"]
    );
    // tokio-rustls's entry names logging, so it is logging by another name.
    assert_eq!(
        logging_refusals(&tls_as(&mutated(
            &real,
            end,
            "\"rustls/ring\", \"dep:tokio-rustls\"]"
        ))),
        ["web turns on dep:tokio-rustls without native"]
    );
    // `testing` turns native on, so its logging is native's.
    assert_eq!(
        logging_refusals(&tls_as(&mutated(
            &real,
            "testing = [\"native\"]",
            "testing = [\"native\", \"rustls/logging\"]"
        ))),
        none()
    );
}

// ------------------------------------------------------------- the reading

/// The mirror the mutations are read from reads as the workspace does, so
/// that a rule shown to catch a mutation there holds the real manifests.
#[test]
fn the_mirror_reads_as_the_workspace_does() {
    let summary = |members: &[Package]| {
        members
            .iter()
            .map(|p| {
                (
                    p.name.clone(),
                    format!("{:?}", p.dependencies),
                    p.features.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(summary(&mirrored(&[])), summary(&workspace()));
}
