//! Browser tests for `input::string_of`: a JS string made a Rust `String`
//! through the browser's own `TextEncoder`, which `cargo test` has no JS to
//! call (docs/design/2026-11-23-a-paste-in-slices.md, 4). What is held: the
//! text is the text for every length of UTF-8 a character has, a megabyte
//! of it included, and a surrogate with no partner is U+FFFD, as the
//! Encoding standard has a string encoded (USVString, Web IDL 3.10.11) and
//! as wasm-bindgen's own way with a string argument made it before. The
//! command is in the crate's module docs, under "Browser tests".
#![cfg(target_arch = "wasm32")]

use js_sys::JsString;
use remo_wasm::input::string_of;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
fn a_js_string_is_its_text() {
    for text in [
        "",
        "plain ASCII, a line\nand another\r\n",
        "räksmörgås på en söndag kostar 95 €",
        "a crab \u{1F980} and 漢字",
        "a\0b",
    ] {
        assert_eq!(string_of(&JsString::from(text)), text);
    }
}

#[wasm_bindgen_test]
fn a_megabyte_is_its_text() {
    let line = "000000 let total = items.iter().map(|item| item.price).sum::<u64>(); räksmörgås \u{1F980}\n";
    let text = line.repeat(12_000);
    assert!(text.len() > 1_000_000);
    let back = string_of(&JsString::from(text.as_str()));
    assert_eq!(back.len(), text.len());
    assert!(back == text, "the megabyte came back changed");
}

#[wasm_bindgen_test]
fn a_surrogate_with_no_partner_is_the_replacement_character() {
    // "a", a high surrogate alone, "b"; then a low one alone.
    let lone = JsString::from_char_code(&[0x61, 0xD83E, 0x62]);
    assert_eq!(string_of(&lone), "a\u{FFFD}b");
    let low = JsString::from_char_code(&[0xDD80]);
    assert_eq!(string_of(&low), "\u{FFFD}");
    // A pair is its character.
    let pair = JsString::from_char_code(&[0xD83E, 0xDD80]);
    assert_eq!(string_of(&pair), "\u{1F980}");
}
