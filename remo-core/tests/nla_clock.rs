//! Guard: the NTLMv2 timestamp must come from a real clock on every target.
//!
//! MS-NLMP 3.3.2 has the client stamp the NTLMv2 blob with the current time
//! when the CHALLENGE carries no MsvAvTimestamp; a server that enforces a
//! freshness window rejects a response whose timestamp never moves. A
//! `#[cfg(target_arch = ...)]` split hides such a stub from the native test
//! suite, which is the only one that runs here, so forbid the split outright
//! instead of trusting a code path nothing executes (SEC-13).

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

const CLOCK: &str = "fn current_windows_timestamp";

/// Start of the line containing `index`.
fn line_start(source: &str, index: usize) -> usize {
    source[..index].rfind('\n').map_or(0, |newline| newline + 1)
}

/// Every definition of the clock, each spanning the attribute and doc lines
/// directly above the `fn` keyword as well as the body. The attributes are
/// part of the definition here because `#[cfg(...)]` on the function is the
/// idiomatic way to split a clock per target, and a scan that began at `fn`
/// would read the two arms as two clean bodies.
fn clock_definitions(source: &str) -> Vec<&str> {
    definitions(source, CLOCK)
}

/// `clock_definitions` for any function, so the helpers the clock is built
/// from can be held to the same rule.
fn definitions<'a>(source: &'a str, keyword: &str) -> Vec<&'a str> {
    source
        .match_indices(keyword)
        .map(|(keyword, _)| {
            let mut start = line_start(source, keyword);
            while start > 0 {
                let previous = line_start(source, start - 1);
                let line = source[previous..start].trim_start();
                if line.starts_with("#[") || line.starts_with("//") {
                    start = previous;
                } else {
                    break;
                }
            }
            let end = source[keyword..]
                .find("\n}")
                .map_or(source.len(), |offset| keyword + offset);
            &source[start..end]
        })
        .collect()
}

/// The lines of the clock that branch on the compilation target.
fn offenders(source: &str) -> Vec<&str> {
    target_branches(clock_definitions(source))
}

/// The lines of the given definitions that branch on the compilation target.
fn target_branches(definitions: Vec<&str>) -> Vec<&str> {
    definitions
        .into_iter()
        .flat_map(str::lines)
        .filter(|line| {
            let code = line.split("//").next().unwrap_or("");
            code.contains("target_arch")
                || code.contains("target_os")
                || code.contains("target_family")
        })
        .collect()
}

fn ntlm_source() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/protocol/nla/ntlm.rs");
    fs::read_to_string(&path).expect("readable ntlm.rs")
}

#[test]
fn ntlm_clock_has_no_target_specific_branch() {
    let source = ntlm_source();
    let offenders = offenders(&source);
    assert!(
        offenders.is_empty(),
        "current_windows_timestamp branches on the target, so the wasm32 timestamp is never \
         exercised by a test:\n{}",
        offenders.join("\n")
    );
}

/// Belt to the offender scan's braces: one definition cannot be two arms,
/// whatever the cfg predicate is spelled like.
#[test]
fn ntlm_defines_the_clock_once() {
    let source = ntlm_source();
    assert_eq!(
        clock_definitions(&source).len(),
        1,
        "ntlm.rs must define {CLOCK} exactly once; several definitions mean a per-target split \
         whose wasm32 arm no test runs"
    );
}

// ── the guard's own coverage: synthetic sources in the shapes SEC-13 can
// come back in. Without these the guard silently stops guarding.

/// The cfg on the function rather than inside it: two definitions, the wasm32
/// one a constant. This is how the defect looked when it was audited.
const CFG_ON_FN: &str = r#"
#[cfg(not(target_arch = "wasm32"))]
fn current_windows_timestamp() -> [u8; 8] {
    real_clock()
}

/// The browser has no std clock.
#[cfg(target_arch = "wasm32")]
fn current_windows_timestamp() -> [u8; 8] {
    FILETIME_UNIX_EPOCH.to_le_bytes()
}
"#;

/// The same split with the attribute pushed away from the `fn` by a doc
/// comment, and with a predicate the substring scan does not know.
const CFG_ON_FN_BEHIND_DOC: &str = r#"
#[cfg(feature = "browser-clock")]
/// The browser has no std clock.
fn current_windows_timestamp() -> [u8; 8] {
    FILETIME_UNIX_EPOCH.to_le_bytes()
}

#[cfg(not(feature = "browser-clock"))]
fn current_windows_timestamp() -> [u8; 8] {
    real_clock()
}
"#;

/// The cfg inside a single body.
const CFG_IN_BODY: &str = r#"
fn current_windows_timestamp() -> [u8; 8] {
    #[cfg(target_arch = "wasm32")]
    return FILETIME_UNIX_EPOCH.to_le_bytes();
    real_clock()
}
"#;

/// One clock, no cfg: what the module must look like.
const SINGLE_CLOCK: &str = r#"
/// FILETIME ticks (MS-DTYP 2.3.3).
fn current_windows_timestamp() -> [u8; 8] {
    windows_ticks(now()).to_le_bytes()
}
"#;

#[test]
fn guard_catches_a_cfg_on_the_function() {
    assert!(!offenders(CFG_ON_FN).is_empty());
    assert_eq!(clock_definitions(CFG_ON_FN).len(), 2);
}

#[test]
fn guard_catches_a_split_the_offender_scan_cannot_read() {
    assert_eq!(clock_definitions(CFG_ON_FN_BEHIND_DOC).len(), 2);
}

#[test]
fn guard_catches_a_cfg_inside_the_body() {
    assert!(!offenders(CFG_IN_BODY).is_empty());
}

#[test]
fn guard_accepts_a_single_unconditional_clock() {
    assert!(offenders(SINGLE_CLOCK).is_empty());
    assert_eq!(clock_definitions(SINGLE_CLOCK).len(), 1);
}

// ── SEC-13, second half: the clock the browser runs must not be able to trap.
//
// `web_time::SystemTime::now()` is std's clock on native, but on wasm32 it is
// `let ms = js_sys::Date::now() as i64; let ms =
// ms.try_into().expect("found negative timestamp")` (web-time 1.1.0,
// src/time/system_time.rs:19-25). A page whose `Date.now()` is negative -- a
// machine clock set before 1970, or a page that has replaced `Date.now` --
// panics inside the dependency, which on wasm32 traps the module and takes the
// RDP session with it, before any clamp of ours can run. So ntlm.rs has to read
// the JS clock itself and clamp it, and must not reach for `web_time` at all;
// the only `SystemTime::now` it may call is std's, which on every target it is
// compiled for returns a Result rather than panicking.

/// Lines of `source` that are not wholly a comment.
fn code_lines(source: &str) -> impl Iterator<Item = (usize, &str)> {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
}

#[test]
fn ntlm_clock_does_not_reach_for_the_panicking_web_time_clock() {
    let source = ntlm_source();
    let offenders: Vec<String> = code_lines(&source)
        .filter(|(_, line)| line.contains("web_time") || line.contains("web-time"))
        .map(|(number, line)| format!("{}: {}", number + 1, line.trim()))
        .collect();
    assert!(
        offenders.is_empty(),
        "ntlm.rs calls web-time's clock, whose wasm32 arm panics on a negative Date.now():\n{}",
        offenders.join("\n")
    );
}

#[test]
fn ntlm_calls_only_the_std_system_time_clock() {
    let source = ntlm_source();
    let offenders: Vec<String> = code_lines(&source)
        .filter(|(_, line)| line.contains("SystemTime::now"))
        .filter(|(_, line)| !line.contains("std::time::SystemTime::now"))
        .map(|(number, line)| format!("{}: {}", number + 1, line.trim()))
        .collect();
    assert!(
        offenders.is_empty(),
        "an unqualified SystemTime::now() can be any crate's clock; name std's:\n{}",
        offenders.join("\n")
    );
}

/// The clamp every reading passes through carries all the logic, so it must
/// be one unconditional function; the per-target arms below it may only read
/// a number, and the browser arm must read the real clock rather than the
/// constant SEC-13 started as.
#[test]
fn ntlm_clock_clamp_is_unconditional_and_the_browser_arm_reads_a_clock() {
    let source = ntlm_source();
    let clamp_path = definitions(&source, "fn unix_time_now");
    assert_eq!(clamp_path.len(), 1, "unix_time_now must be defined once");
    assert!(
        target_branches(clamp_path).is_empty(),
        "the clamped clock path must not branch on the target"
    );
    let browser_arm = definitions(&source, "fn unix_millis_now")
        .into_iter()
        .find(|arm| arm.contains("target_arch = \"wasm32\"") && !arm.contains("not(target_arch"))
        .unwrap_or_default();
    assert!(
        browser_arm.contains("js_sys::Date::now()"),
        "the wasm32 reading must come from the JS clock, not a constant:\n{browser_arm}"
    );
}
