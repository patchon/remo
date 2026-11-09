//! CH-57: core's `testing` feature (the scripted server peer of
//! `src/testing.rs`, with its `expect`s and `panic!`s) is asked for from
//! dev-dependency tables alone, as rule 8 of
//! `remo-tls/tests/one_provider.rs` holds tls's `testing` feature. An
//! entry in `[dependencies]` or `[build-dependencies]`, in a target table or
//! not, a `[features]` value of a member, or another feature of core that
//! turns it on, would build the fake server into a binary. The excluded
//! `fuzz` crate asks for it on purpose and is not a member.
//!
//! The manifests are read as cargo reads them, through the reader the other
//! guards share.

#[path = "../../remo-tls/tests/support/manifests.rs"]
mod manifests;

use manifests::{manifest_text, mirrored, mutated, package, workspace, Kind, Package, Turns};

const CORE: &str = "remo-core";

/// Whether asking `asked` of core turns `testing` on.
fn asks_testing(core: &Package, asked: &[String]) -> bool {
    asked.iter().any(|a| {
        core.features_from(std::slice::from_ref(a))
            .contains("testing")
    })
}

/// What the members give against `testing` being a dev-dependency's ask
/// alone, one line each.
fn refusals(members: &[Package]) -> Vec<String> {
    let core = package(members, CORE);
    let mut found = Vec::new();
    for m in members {
        for d in &m.dependencies {
            if d.package != CORE || d.kind == Kind::Dev {
                continue;
            }
            let mut asked = d.features.clone();
            if d.default_features && core.features.contains_key("default") {
                asked.push("default".to_string());
            }
            if asks_testing(core, &asked) {
                found.push(format!("{}: {} asks for testing", m.name, d.at()));
            }
        }
        for (name, list) in &m.features {
            for value in list {
                let asked = match m.turns(value) {
                    Turns::DependencyFeature(key, feature) if m.package_of(key) == Some(CORE) => {
                        feature
                    }
                    _ => continue,
                };
                if asks_testing(core, &[asked.to_string()]) {
                    found.push(format!("{}: feature {name} asks for {value}", m.name));
                }
            }
        }
    }
    for name in core.features.keys() {
        if name != "testing" && asks_testing(core, std::slice::from_ref(name)) {
            found.push(format!("{CORE}: feature {name} turns on testing"));
        }
    }
    found
}

#[test]
fn the_workspace_asks_for_cores_testing_from_dev_dependencies_alone() {
    assert_eq!(refusals(&workspace()), Vec::<String>::new());
}

#[test]
fn the_guard_catches_testing_asked_for_outside_a_dev_dependency() {
    let live = manifest_text("remo-live");
    let normal = "remo-core = { path = \"../remo-core\" }\n";
    assert_eq!(
        refusals(&mirrored(&[(
            "remo-live",
            &mutated(
                &live,
                normal,
                "remo-core = { path = \"../remo-core\", features = [\"testing\"] }\n"
            )
        )])),
        ["remo-live: remo-core in [dependencies] asks for testing"]
    );
    let wasm = manifest_text("remo-wasm");
    assert_eq!(
        refusals(&mirrored(&[(
            "remo-wasm",
            // Inject into the crate's own [features] table (it has one for
            // the `bench` microbenchmark), not a second table, which would be
            // a duplicate key.
            &mutated(
                &wasm,
                "[features]\n",
                "[features]\nfake = [\"remo-core/testing\"]\n"
            )
        )])),
        ["remo-wasm: feature fake asks for remo-core/testing"]
    );
    // A default that turns it on reaches every normal entry.
    let core = manifest_text("remo-core");
    let mut found = refusals(&mirrored(&[(
        "remo-core",
        &mutated(
            &core,
            "testing = []",
            "testing = []\ndefault = [\"testing\"]",
        ),
    )]));
    found.sort();
    assert_eq!(
        found,
        [
            "remo-core: feature default turns on testing",
            "remo-live: remo-core in [dependencies] asks for testing",
            "remo-wasm: remo-core in [dependencies] asks for testing",
        ]
    );
}
