//! Browser tests for `input::string_of`: a JS string made a Rust `String`
//! through the browser's own `TextEncoder`, which `cargo test` has no JS to
//! call (docs/design/2026-11-23-a-paste-in-slices.md, 4). What is held: the
//! text is the text for every length of UTF-8 a character has, a megabyte
//! of it included, and a surrogate with no partner is U+FFFD, as the
//! Encoding standard has a string encoded (USVString, Web IDL 3.10.11) and
//! as wasm-bindgen's own way with a string argument made it before. The
//! command is in the crate's module docs, under "Browser tests".
//!
//! And for a large text taken a piece a task (`paste`, `input::JsText`,
//! section 12 of the same design): the page's string read a range at a
//! time is the text, and the controller queues, some tasks after its call
//! returned, the offer the text whole would have made.
#![cfg(target_arch = "wasm32")]

use futures_util::StreamExt;
use js_sys::JsString;
use remo_core::{unicode_text_len, ClipboardTextPieces, MAX_CLIPBOARD_TEXT_BYTES};
use remo_wasm::input::{input_channel, string_of, InputEvent, JsText};
use remo_wasm::paste::{in_pieces, PastedText, PIECE_UNITS};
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

#[wasm_bindgen_test]
fn a_js_string_is_read_a_range_at_a_time() {
    let text = "a\u{1F980}b räksmörgås\n";
    let js = JsText::new(&JsString::from(text));
    let units: Vec<u16> = text.encode_utf16().collect();
    assert_eq!(js.units() as usize, units.len());
    for (at, unit) in units.iter().enumerate() {
        assert_eq!(js.unit(at as u32), *unit, "unit {at}");
    }
    assert_eq!(js.unit(units.len() as u32), 0, "past the end");
    assert_eq!(js.text(0, js.units()), text);
    assert_eq!(js.text(3, 4), "b");
    // Half a pair alone is U+FFFD, which is why a piece never ends there.
    assert_eq!(js.text(0, 2), "a\u{FFFD}");
}

#[wasm_bindgen_test]
async fn a_small_text_is_queued_in_the_call() {
    let (controller, mut rx) = input_channel();
    let text = "pasted\n";
    assert!(!in_pieces(text.len() as u32));
    // A copy made here, and a paste that may find it offered already
    // (docs/design/2026-12-11-an-offer-sent-once.md): the same text queued.
    for again in [None, Some(false), Some(true)] {
        assert!(!controller.share_clipboard_js_text(&JsString::from(text), again));
        let queued = rx.try_recv().expect("queued before the call returned");
        let whole = ClipboardTextPieces::whole(text, MAX_CLIPBOARD_TEXT_BYTES);
        assert!(
            queued == InputEvent::ClipboardText { text: whole },
            "{again:?}"
        );
    }
}

#[wasm_bindgen_test]
async fn a_large_text_is_queued_once_its_pieces_are_in() {
    let (controller, mut rx) = input_channel();
    let line = "000000 a line of the pasted text, räksmörgås \u{1F980}\r\n and one\n";
    let text = line.repeat(3 * PIECE_UNITS as usize / line.len());
    assert!(text.encode_utf16().count() > 2 * PIECE_UNITS as usize);
    assert!(controller.share_clipboard_js_text(&JsString::from(text.as_str()), Some(true)));
    assert!(rx.try_recv().is_err(), "nothing of it is read in the call");
    let queued = rx.next().await.expect("the offer");
    let InputEvent::ClipboardText { text: pieces } = &queued else {
        panic!("{queued:?}");
    };
    assert_eq!(pieces.wire_len(), unicode_text_len(&text));
    assert!(*pieces == ClipboardTextPieces::whole(&text, MAX_CLIPBOARD_TEXT_BYTES));
}

#[wasm_bindgen_test]
async fn a_newer_offer_gives_a_large_text_up() {
    let (controller, mut rx) = input_channel();
    let text = "x".repeat(4 * PIECE_UNITS as usize);
    assert!(controller.share_clipboard_js_text(&JsString::from(text.as_str()), None));
    controller.share_clipboard_text("newer");
    let newer = ClipboardTextPieces::whole("newer", MAX_CLIPBOARD_TEXT_BYTES);
    let given_up = rx.next().await.expect("the large text given up");
    assert!(given_up == InputEvent::ClipboardTextGivenUp, "{given_up:?}");
    let queued = rx.next().await.expect("the newer offer");
    assert!(queued == InputEvent::ClipboardText { text: newer });
    // The large one's tasks run on and queue nothing.
    for _ in 0..8 {
        remo_wasm::timer::next_task().await;
    }
    assert!(rx.try_recv().is_err(), "the text given up was offered");
}
