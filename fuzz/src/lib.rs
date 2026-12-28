//! The fuzz targets, one module each with a `run(data)`, as a library:
//! `fuzz_targets/<name>.rs` is libFuzzer's entry to the module of its name
//! and nothing more.
//!
//! The split is what lets this host's stable toolchain, which cannot build
//! a libFuzzer target (fuzz/Containerfile), check every target and run the
//! tests below in `make check` (`check_fuzz`), where the crate's being
//! outside the workspace left a change to core's `testing` harness breaking
//! two targets for a week before a fuzz run said so (TEST-005, D-16 in
//! docs/audit/2026-10-30-full-review/). The tests replay every tracked
//! crash under `fuzz/artifacts/<target>/` through its target (TEST-002),
//! so a fix that came undone fails the gate rather than the next fuzz run.

pub mod autodetect;
pub mod avc_sps;
pub mod cliprdr;
pub mod drdynvc;
pub mod fastpath;
pub mod folder;
pub mod frame_name;
mod frontend;
pub mod gcc_response;
pub mod gfx_ops;
mod gfx_support;
mod logging;
pub mod login;
pub mod policy_frame;
pub mod program;
pub mod rdpdr;
pub mod rdpedisp;
pub mod rdpgfx_dispatch;
pub mod rdpsnd;
pub mod rdstls;
pub mod redirection;
pub mod rle;
pub mod session;
pub mod session_all;
mod session_support;
pub mod spki;
pub mod ts_request;
pub mod x224_confirm;
pub mod zgfx;

/// The fuzz target `name`'s `run`, for a name the manifest's `[[bin]]`
/// tables give a target; `None` for the seed generator and any other name.
pub fn driver(name: &str) -> Option<fn(&[u8])> {
    Some(match name {
        "autodetect" => autodetect::run,
        "avc_sps" => avc_sps::run,
        "cliprdr" => cliprdr::run,
        "drdynvc" => drdynvc::run,
        "fastpath" => fastpath::run,
        "folder" => folder::run,
        "frame_name" => frame_name::run,
        "gcc_response" => gcc_response::run,
        "gfx_clear" => gfx_ops::clear,
        "gfx_ops" => gfx_ops::run,
        "gfx_planar" => gfx_ops::planar,
        "gfx_progressive" => gfx_ops::progressive,
        "login" => login::run,
        "policy_frame" => policy_frame::run,
        "program" => program::run,
        "rdpdr" => rdpdr::run,
        "rdpedisp" => rdpedisp::run,
        "rdpgfx_dispatch" => rdpgfx_dispatch::run,
        "rdpsnd" => rdpsnd::run,
        "rdstls" => rdstls::run,
        "redirection" => redirection::run,
        "rle" => rle::run,
        "session" => session::run,
        "session_all" => session_all::run,
        "spki" => spki::run,
        "ts_request" => ts_request::run,
        "x224_confirm" => x224_confirm::run,
        "zgfx" => zgfx::run,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::driver;
    use std::fs;
    use std::path::Path;

    /// Every tracked crash, `fuzz/artifacts/<target>/<file>`, through its
    /// target: a crash is fixed with its artifact as the regression test
    /// (CLAUDE.md, Fuzzing), and this is where that test runs without a
    /// fuzzer, on the stable toolchain, in `make check`. The tree has one
    /// (BUG-049, the clipboard's list of too many files), so a run that
    /// replays none did not find the directory.
    #[test]
    fn every_tracked_crash_runs_through_its_target() {
        let artifacts = Path::new(env!("CARGO_MANIFEST_DIR")).join("artifacts");
        let mut replayed = Vec::new();
        for target in fs::read_dir(&artifacts).expect("fuzz/artifacts") {
            let target = target.expect("an entry of fuzz/artifacts").path();
            // `.gitkeep`, which keeps the directory while no target has
            // crashed.
            if !target.is_dir() {
                continue;
            }
            let name = target
                .file_name()
                .and_then(|n| n.to_str())
                .expect("a target's directory name");
            let run = driver(name).unwrap_or_else(|| {
                panic!(
                    "fuzz/artifacts/{name} holds a crash of a target with no driver in src/lib.rs"
                )
            });
            for crash in fs::read_dir(&target).expect("a target's artifacts") {
                let crash = crash.expect("an artifact").path();
                run(&fs::read(&crash).expect("the artifact's bytes"));
                replayed.push(crash.display().to_string());
            }
        }
        assert!(
            !replayed.is_empty(),
            "no tracked crash replayed from {}",
            artifacts.display()
        );
    }

    /// Every `[[bin]]` of the manifest but the seed generator is a target
    /// with a driver here, so a target added without one is found before
    /// it has a crash to replay, and `driver` names no bin the manifest
    /// lacks.
    #[test]
    fn every_target_in_the_manifest_has_a_driver_and_no_other() {
        let manifest = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
            .expect("fuzz/Cargo.toml");
        let mut bins = Vec::new();
        let mut in_bin = false;
        for line in manifest.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                in_bin = line == "[[bin]]";
            } else if in_bin {
                if let Some(name) = line.strip_prefix("name = ") {
                    bins.push(name.trim_matches('"').to_string());
                }
            }
        }
        assert!(bins.len() > 1, "the manifest's bins: {bins:?}");
        for bin in &bins {
            assert_eq!(
                driver(bin).is_some(),
                bin != "seed",
                "{bin}: a target has a driver and the seed generator none"
            );
        }
        for name in ["", "fuzz", "cliprdr ", "tsrequest"] {
            assert!(driver(name).is_none(), "{name:?} is not a target");
        }
    }

    /// The crate's `[lints]` are the workspace's `[workspace.lints]`, which a
    /// crate outside the workspace cannot inherit: the copy in Cargo.toml is
    /// held to the original here, table by table, so the gate lints this
    /// crate under the one policy.
    #[test]
    fn the_lints_are_the_workspaces() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let ours = fs::read_to_string(here.join("Cargo.toml")).expect("fuzz/Cargo.toml");
        let root = fs::read_to_string(here.join("../Cargo.toml")).expect("the root Cargo.toml");
        for table in ["rust", "clippy"] {
            let copy = entries(&ours, &format!("[lints.{table}]"));
            assert!(
                !copy.is_empty(),
                "no [lints.{table}] table in fuzz/Cargo.toml"
            );
            assert_eq!(
                copy,
                entries(&root, &format!("[workspace.lints.{table}]")),
                "[lints.{table}] differs from the root's [workspace.lints.{table}]"
            );
        }
    }

    /// The `key = value` lines of the table `header` opens, comments and
    /// blank lines left out.
    fn entries(manifest: &str, header: &str) -> Vec<String> {
        manifest
            .lines()
            .map(str::trim)
            .skip_while(|line| *line != header)
            .skip(1)
            .take_while(|line| !line.starts_with('['))
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(str::to_string)
            .collect()
    }
}
