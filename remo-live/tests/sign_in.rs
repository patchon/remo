//! The recorder's scripted sign-in (`examples/support/sign_in.rs`): its
//! steps as a script names them, and the keys that type a text.

#[path = "../examples/support/sign_in.rs"]
mod sign_in;

use sign_in::{keys_for, steps, Step};

#[test]
fn a_script_is_its_steps_in_order() {
    assert_eq!(
        steps("wait:2500 type-env:RDP_PASSWORD key:enter   wait:8000"),
        Ok(vec![
            Step::Wait(2500),
            Step::TypeEnv("RDP_PASSWORD".to_owned()),
            Step::Key {
                scancode: 0x1C,
                extended: false
            },
            Step::Wait(8000),
        ])
    );
    // The arrows are behind an E0 prefix (MS-RDPBCGR 2.2.8.1.1.3.1.1.1,
    // KBDFLAGS_EXTENDED); the others are not.
    assert_eq!(
        steps("key:down key:up key:tab key:escape key:space redirect"),
        Ok(vec![
            Step::Key {
                scancode: 0x50,
                extended: true
            },
            Step::Key {
                scancode: 0x48,
                extended: true
            },
            Step::Key {
                scancode: 0x0F,
                extended: false
            },
            Step::Key {
                scancode: 0x01,
                extended: false
            },
            Step::Key {
                scancode: 0x39,
                extended: false
            },
            Step::Redirect,
        ])
    );
    assert_eq!(steps(""), Ok(vec![]));
    assert_eq!(steps("  \n "), Ok(vec![]));
}

#[test]
fn a_step_that_is_none_is_said_and_a_redirect_is_where_it_comes() {
    for bad in [
        "wait",
        "wait:soon",
        "key:f13",
        "key",
        "type-env",
        "type-env:",
        "type-env:A B",
        "type-env:$(id)",
        "redirect:now",
        "press:enter",
    ] {
        let script = format!("wait:10 {bad}");
        assert!(steps(&script).is_err(), "{bad}");
    }
    // A redirect is where it comes: gnome-remote-desktop's first is
    // before anything is typed.
    assert_eq!(
        steps("redirect wait:10 redirect"),
        Ok(vec![Step::Redirect, Step::Wait(10), Step::Redirect])
    );
}

#[test]
fn a_text_is_typed_as_a_us_keyboard_has_it() {
    assert_eq!(
        keys_for("a1 Z"),
        Ok(vec![
            (0x1E, false),
            (0x02, false),
            (0x39, false),
            (0x2C, true)
        ])
    );
    // Every key of the four rows, both ways, at its own place.
    assert_eq!(
        keys_for("0-=p[];'/"),
        Ok(vec![
            (0x0B, false),
            (0x0C, false),
            (0x0D, false),
            (0x19, false),
            (0x1A, false),
            (0x1B, false),
            (0x27, false),
            (0x28, false),
            (0x35, false),
        ])
    );
    assert_eq!(
        keys_for("!_+{}:\"<>?~|`\\"),
        Ok(vec![
            (0x02, true),
            (0x0C, true),
            (0x0D, true),
            (0x1A, true),
            (0x1B, true),
            (0x27, true),
            (0x28, true),
            (0x33, true),
            (0x34, true),
            (0x35, true),
            (0x29, true),
            (0x2B, true),
            (0x29, false),
            (0x2B, false),
        ])
    );
    assert_eq!(keys_for(""), Ok(vec![]));
}

/// A character the keyboard has no key for is named by its place alone:
/// what is typed is a password.
#[test]
fn a_character_with_no_key_is_named_by_its_place_never_itself() {
    assert_eq!(keys_for("ab\u{e5}c"), Err(2));
    assert_eq!(keys_for("\tx"), Err(0));
    let refusal = format!("{:?}", keys_for("pass\u{e5}word"));
    assert!(
        !refusal.contains('\u{e5}') && !refusal.contains("pass"),
        "{refusal}"
    );
}
