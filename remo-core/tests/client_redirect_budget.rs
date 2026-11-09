//! WASM-10: one redirect budget, in core.
//!
//! A Server Redirection PDU (MS-RDPBCGR 2.2.13.1) ends the session and asks
//! the client to log in again. A server that does that in a loop would keep a
//! client reconnecting for ever, so a frontend follows only so many in a row.
//! The browser used to keep a counter of its own, which never reset, so the
//! fourth handover of a long-lived session was refused.
//!
//! What ends a run is [`RedirectBudget::observe`] seeing an event only a
//! server serving the desktop produces. `RdpEvent::Ready` is not one: every
//! redirection is preceded by a login that worked, so clearing the count
//! there leaves the cap unreachable (REDIRECT-CAP-REGRESSION); the end-to-end
//! guard for that is in `core_client_login.rs`.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use remo_core::bitmap::Bitmap;
use remo_core::{FollowRedirect, H264NalEvent, PointerEvent, RdpEvent, RedirectBudget};

/// A one-pixel bitmap update: the smallest thing a server serving a desktop
/// sends.
fn painted() -> RdpEvent {
    RdpEvent::Bitmap(vec![Bitmap {
        dest_left: 0,
        dest_top: 0,
        dest_right: 0,
        dest_bottom: 0,
        width: 1,
        height: 1,
        bits_per_pixel: 32,
        data: vec![1, 2, 3, 4],
    }])
}

#[test]
fn only_a_session_that_served_the_desktop_clears_the_count() {
    // The connection sequence finishing, the session ending and the
    // redirection itself say nothing about whether the session was used.
    for quiet in [
        RdpEvent::Ready,
        RdpEvent::Deactivated,
        RdpEvent::Redirect(Box::default()),
        // Empty updates carry no desktop; a server can send them without
        // running a session at all.
        RdpEvent::Bitmap(vec![]),
        RdpEvent::H264Nal(vec![]),
        RdpEvent::Audio {
            format: remo_core::protocol::rdpsnd::AudioFormat {
                channels: 2,
                sample_rate: 44_100,
                bits_per_sample: 16,
                codec: remo_core::protocol::rdpsnd::AudioCodec::Pcm,
            },
            data: vec![],
        },
    ] {
        assert!(
            !quiet.is_session_output(),
            "{:?}",
            std::mem::discriminant(&quiet)
        );
        let mut budget = RedirectBudget::new();
        assert!(matches!(budget.follow(), FollowRedirect::Follow(1)));
        budget.observe(&quiet);
        assert_eq!(budget.used(), 1, "the count survives");
    }

    for served in [
        painted(),
        RdpEvent::H264Nal(vec![H264NalEvent::new(vec![0, 0, 0, 1, 0x65, 0x88])]),
        RdpEvent::Resize {
            width: 800,
            height: 600,
            monitors: vec![],
        },
        RdpEvent::Pointer(PointerEvent::Hide),
    ] {
        assert!(served.is_session_output());
        let mut budget = RedirectBudget::new();
        assert!(matches!(budget.follow(), FollowRedirect::Follow(1)));
        budget.observe(&served);
        assert_eq!(budget.used(), 0, "the run ended here");
    }
}

#[test]
fn client_redirect_budget_gives_up_after_cap() {
    let mut budget = RedirectBudget::new();
    assert_eq!(budget.max(), 3, "the documented default");
    for followed in 1..=budget.max() {
        assert_eq!(budget.follow(), FollowRedirect::Follow(followed));
        assert_eq!(budget.used(), followed);
    }
    assert_eq!(budget.follow(), FollowRedirect::GiveUp);
    assert_eq!(
        budget.used(),
        budget.max(),
        "a refused redirection is not followed, so it does not count"
    );
    // Still spent: asking again does not let one more through.
    assert_eq!(budget.follow(), FollowRedirect::GiveUp);
}

#[test]
fn redirect_budget_resets_after_a_session_served_the_desktop() {
    // Consecutive, not for the lifetime of the run: a handover into a session
    // that was actually used clears the count, so a server that redirects
    // once an hour is never cut off (WASM-10).
    let mut budget = RedirectBudget::new();
    for _ in 0..20 {
        for _ in 0..budget.max() {
            assert!(matches!(budget.follow(), FollowRedirect::Follow(_)));
        }
        budget.observe(&painted());
        assert_eq!(budget.used(), 0);
    }
    assert!(matches!(budget.follow(), FollowRedirect::Follow(1)));
}

#[test]
fn a_budget_of_zero_follows_nothing() {
    let mut budget = RedirectBudget::with_max(0);
    assert_eq!(budget.follow(), FollowRedirect::GiveUp);
    assert_eq!(budget.used(), 0);
}

#[test]
fn the_count_cannot_wrap_past_the_cap() {
    // The browser's counter was a bare `redirects + 1`; a huge count must
    // stay refused rather than overflow back into the allowed range.
    let mut budget = RedirectBudget::with_max(u32::MAX);
    for _ in 0..3 {
        assert!(matches!(budget.follow(), FollowRedirect::Follow(_)));
    }
    assert_eq!(budget.used(), 3);
}

proptest::proptest! {
    /// Whatever the cap, exactly `max` redirections are followed in a row and
    /// everything past it is refused; a reset starts the same run again.
    #[test]
    fn exactly_max_redirects_are_followed_between_resets(max in 0u32..8, extra in 0u32..4) {
        let mut budget = RedirectBudget::with_max(max);
        for round in 0..3 {
            for followed in 1..=max {
                proptest::prop_assert_eq!(budget.follow(), FollowRedirect::Follow(followed), "round {}", round);
            }
            for _ in 0..=extra {
                proptest::prop_assert_eq!(budget.follow(), FollowRedirect::GiveUp, "round {}", round);
            }
            proptest::prop_assert_eq!(budget.used(), max);
            budget.observe(&painted());
        }
    }
}

/// Guard: every `[`RedirectBudget::…`]` link in the client module names an
/// item that exists.
///
/// `used`'s doc comment said the count was "followed since the last
/// [`RedirectBudget::reset`]" long after `reset` was deleted, so the text
/// described an API that is gone and the link went nowhere. `cargo doc
/// -p remo-core --no-deps` reports that as `unresolved link to
/// `RedirectBudget::reset``, but neither `cargo clippy` nor `make lint`
/// builds the docs, so nothing in the gate caught it.
mod doc_links {
    use std::fs;
    use std::path::{Path, PathBuf};

    /// Every `.rs` file of the `client` module, as `(path, text)`.
    fn sources() -> Vec<(PathBuf, String)> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/client");
        let mut found = Vec::new();
        let mut todo = vec![dir.clone()];
        while let Some(here) = todo.pop() {
            let entries = fs::read_dir(&here).unwrap_or_else(|e| {
                panic!("readable client module directory {}: {e}", here.display())
            });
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
        found
    }

    /// The identifier after each occurrence of `needle` in `text`.
    fn names_after(text: &str, needle: &str) -> Vec<String> {
        let mut found = Vec::new();
        let mut rest = text;
        while let Some(at) = rest.find(needle) {
            rest = &rest[at + needle.len()..];
            let name: String = rest
                .chars()
                .take_while(|c| *c == '_' || c.is_alphanumeric())
                .collect();
            if !name.is_empty() {
                found.push(name);
            }
        }
        found
    }

    #[test]
    fn redirect_budget_doc_links_name_items_that_exist() {
        let sources = sources();
        let mut declared: Vec<String> = Vec::new();
        for (_, text) in &sources {
            declared.extend(names_after(text, "fn "));
            declared.extend(names_after(text, "const "));
        }
        assert!(
            declared.iter().any(|name| name == "observe"),
            "the scan no longer sees RedirectBudget's own methods"
        );

        let mut offenders = Vec::new();
        for (path, text) in &sources {
            for linked in names_after(text, "[`RedirectBudget::") {
                if !declared.contains(&linked) {
                    offenders.push(format!("{}: RedirectBudget::{linked}", path.display()));
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "doc links to items that do not exist (cargo doc reports these as \
             unresolved links; the gate does not build the docs):\n{}",
            offenders.join("\n")
        );
    }
}
