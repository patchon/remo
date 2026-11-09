//! Browser tests for the page's one-canvas functions, `desktop_pixels` and
//! `layout_desktop`, and its `OneCanvas` class: the JavaScript values they
//! read and the objects they hand back.
//!
//! These cannot run natively -- there is no JS object to read -- so they are a
//! `wasm-bindgen-test` suite run by `wasm-pack test`, not by `cargo test`.
//! The command is in the crate's module docs, under "Browser tests". What
//! they compute is `canvas.rs`'s, tested natively there.
#![cfg(target_arch = "wasm32")]

use js_sys::{Array, Function, Object, Reflect, Uint8ClampedArray};
use remo_core::display::dpi::PixelRatio;
use remo_wasm::{desktop_pixels, layout_desktop, OneCanvas};
use wasm_bindgen::{Clamped, JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::ImageData;

wasm_bindgen_test_configure!(run_in_browser);

fn set(obj: &Object, key: &str, value: impl Into<JsValue>) {
    Reflect::set(obj, &JsValue::from_str(key), &value.into()).unwrap();
}

fn get(obj: &JsValue, key: &str) -> JsValue {
    Reflect::get(obj, &JsValue::from_str(key)).unwrap()
}

fn number(obj: &JsValue, key: &str) -> f64 {
    get(obj, key)
        .as_f64()
        .unwrap_or_else(|| panic!("`{key}` is a number"))
}

/// The object's own keys, sorted, so a test names every key it hands over.
fn keys(obj: &JsValue) -> Vec<String> {
    let mut keys: Vec<String> = Object::keys(obj.unchecked_ref::<Object>())
        .iter()
        .map(|k| k.as_string().expect("a string key"))
        .collect();
    keys.sort();
    keys
}

fn message(e: JsValue) -> String {
    e.as_string().expect("a message")
}

/// One monitor as the page passes `connect()` one.
fn monitor(left: f64, top: f64, width: f64, height: f64, primary: bool) -> Object {
    let m = Object::new();
    set(&m, "left", left);
    set(&m, "top", top);
    set(&m, "width", width);
    set(&m, "height", height);
    set(&m, "primary", primary);
    set(&m, "scale", 0.0);
    m
}

#[wasm_bindgen_test]
fn desktop_pixels_answers_width_height_and_scale() {
    let answer: JsValue = desktop_pixels(585.0, 400.0, 1.1)
        .expect("whole CSS px")
        .into();
    assert_eq!(keys(&answer), ["height", "scale", "width"]);
    assert_eq!(number(&answer, "width"), 644.0);
    assert_eq!(number(&answer, "height"), 440.0);
    assert_eq!(number(&answer, "scale"), 110.0);
}

#[wasm_bindgen_test]
fn desktop_pixels_names_a_side_that_is_not_whole_css_px() {
    let width = message(desktop_pixels(585.5, 400.0, 1.1).expect_err("refused"));
    assert!(width.starts_with("desktop_pixels: `width`"), "{width}");
    let height = message(desktop_pixels(585.0, f64::NAN, 1.1).expect_err("refused"));
    assert!(height.starts_with("desktop_pixels: `height`"), "{height}");
}

/// A's two halves, read as `connect()` reads its `monitors`, answer the
/// union and both parts in `onResize`'s shape.
#[wasm_bindgen_test]
fn layout_desktop_answers_the_union_and_the_parts_as_served() {
    let a = Array::new();
    a.push(&monitor(0.0, 0.0, 1280.0, 800.0, true));
    a.push(&monitor(1280.0, 0.0, 1280.0, 800.0, false));
    let answer: JsValue = layout_desktop(&a.into()).expect("a layout").into();
    assert_eq!(keys(&answer), ["height", "parts", "width"]);
    assert_eq!(number(&answer, "width"), 2560.0);
    assert_eq!(number(&answer, "height"), 800.0);
    let parts: Array = get(&answer, "parts").dyn_into().expect("an array");
    assert_eq!(parts.length(), 2);
    let right = parts.get(1);
    assert_eq!(keys(&right), ["height", "width", "x", "y"]);
    assert_eq!(number(&right, "x"), 1280.0);
    assert_eq!(number(&right, "y"), 0.0);
    assert_eq!(number(&right, "width"), 1280.0);
    assert_eq!(number(&right, "height"), 800.0);
}

#[wasm_bindgen_test]
fn layout_desktop_names_monitors_for_what_is_not_a_layout() {
    let not_an_array = message(layout_desktop(&JsValue::from_f64(2.0)).expect_err("refused"));
    assert_eq!(not_an_array, "layout_desktop: `monitors` must be an array");

    let no_width = Array::new();
    let m = monitor(0.0, 0.0, 1280.0, 800.0, true);
    Reflect::delete_property(&m, &JsValue::from_str("width")).unwrap();
    no_width.push(&m);
    let missing = message(layout_desktop(&no_width.into()).expect_err("refused"));
    assert!(missing.contains("`monitors[0].width`"), "{missing}");

    let no_primary = Array::new();
    no_primary.push(&monitor(0.0, 0.0, 1280.0, 800.0, false));
    let forbidden = message(layout_desktop(&no_primary.into()).expect_err("refused"));
    assert!(
        forbidden.starts_with("layout_desktop: `monitors`: monitor layout "),
        "{forbidden}"
    );
}

// ---- the OneCanvas class -----------------------------------------------------

/// A canvas holding a `width` x `height` desktop asked at `ratio`.
fn shown(width: f64, height: f64, ratio: f64) -> OneCanvas {
    let mut canvas = OneCanvas::new();
    canvas
        .desktop_shown(width, height, ratio)
        .expect("a desktop's size");
    canvas
}

/// A box as the page's `getBoundingClientRect()` gives one: a real
/// `DOMRect`, whose `width` and `height` are accessors on its prototype.
fn dom_rect(width: f64, height: f64) -> JsValue {
    Function::new_with_args("w, h", "return new DOMRect(3, 4, w, h);")
        .call2(&JsValue::NULL, &width.into(), &height.into())
        .expect("a DOMRect")
}

#[wasm_bindgen_test]
fn desktop_shown_answers_the_css_size_with_its_fraction() {
    let mut canvas = OneCanvas::new();
    let answer: JsValue = canvas
        .desktop_shown(1126.0, 844.0, 1.1)
        .expect("a desktop's size")
        .into();
    assert_eq!(keys(&answer), ["height", "width"]);
    assert_eq!(number(&answer, "width"), 1126.0 * 10.0 / 11.0);
    assert_eq!(number(&answer, "height"), 844.0 * 10.0 / 11.0);
}

#[wasm_bindgen_test]
fn desktop_shown_names_a_side_that_is_no_desktops() {
    let mut canvas = OneCanvas::new();
    for (width, height, key) in [
        (1126.5, 844.0, "`width`"),
        (1126.0, 70_000.0, "`height`"),
        (f64::NAN, 844.0, "`width`"),
    ] {
        let err = message(
            canvas
                .desktop_shown(width, height, 1.0)
                .expect_err("refused"),
        );
        assert!(err.starts_with("OneCanvas.desktop_shown: "), "{err}");
        assert!(err.contains(key), "{key} in {err}");
    }
    let box_ = dom_rect(100.0, 100.0);
    assert!(
        canvas
            .pointer(1.0, 1.0, &box_, 1.0)
            .expect("a box")
            .is_none(),
        "nothing was shown"
    );
}

/// The pointer answers `{ x, y }` for a plain object and for a `DOMRect`
/// alike, and nothing before a desktop is shown.
#[wasm_bindgen_test]
fn pointer_answers_a_desktop_pixel_from_the_boxs_size() {
    let none = OneCanvas::new()
        .pointer(10.0, 10.0, &dom_rect(1000.0, 600.0), 2.0)
        .expect("a box");
    assert!(none.is_none());

    let canvas = shown(2000.0, 1200.0, 2.0);
    let plain = Object::new();
    set(&plain, "width", 1000.0);
    set(&plain, "height", 600.0);
    for rect in [plain.into(), dom_rect(1000.0, 600.0)] {
        let answer: JsValue = canvas
            .pointer(120.5, 3.0, &rect, 2.0)
            .expect("a box")
            .expect("a desktop")
            .into();
        assert_eq!(keys(&answer), ["x", "y"]);
        assert_eq!(number(&answer, "x"), 241.0);
        assert_eq!(number(&answer, "y"), 6.0);
    }
}

#[wasm_bindgen_test]
fn pointer_names_a_box_that_is_not_one() {
    let canvas = shown(1000.0, 800.0, 1.0);
    let not_an_object = message(
        canvas
            .pointer(1.0, 1.0, &JsValue::from_f64(4.0), 1.0)
            .expect_err("refused"),
    );
    assert_eq!(not_an_object, "OneCanvas.pointer: `box` must be an object");

    let no_height = Object::new();
    set(&no_height, "width", 1000.0);
    let missing = message(
        canvas
            .pointer(1.0, 1.0, &no_height.into(), 1.0)
            .expect_err("refused"),
    );
    assert!(missing.contains("`box.height`"), "{missing}");

    let text_width = Object::new();
    set(&text_width, "width", "1000px");
    set(&text_width, "height", 800.0);
    let not_a_number = message(
        canvas
            .pointer(1.0, 1.0, &text_width.into(), 1.0)
            .expect_err("refused"),
    );
    assert_eq!(
        not_a_number,
        "OneCanvas.pointer: `box.width` must be a number"
    );
}

/// `side` x `side` pixels that say where they are.
fn pixels(side: u32) -> Vec<u8> {
    (0..side * side)
        .flat_map(|i| {
            let byte = |v: u32| u8::try_from(v % 251).expect("under 251");
            [byte(i), byte(i / 251), 7, 255]
        })
        .collect()
}

/// The page's own step, as for the `Desk`: `onPointerUpdate`'s `ImageData`
/// is a view of wasm memory, copied with `image.data.slice()` before any
/// call into the wasm (WASM-04); the cursor is core's shrink of the copy.
#[wasm_bindgen_test]
fn a_copied_pointer_image_comes_back_as_cores_cursor() {
    let sent = pixels(64);
    let image =
        ImageData::new_with_u8_clamped_array_and_sh(Clamped(&sent), 64, 64).expect("an image");
    let view: Uint8ClampedArray = get(&image, "data").unchecked_into();
    let copy = view.slice(0, view.length());

    let mut canvas = shown(3600.0, 1998.0, 2.0);
    canvas
        .pointer_update(9, 10, 21, 64, 64, &copy.into())
        .expect("a copy the page owns");
    let cursor: JsValue = canvas.cursor(9).expect("a cursor").into();
    assert_eq!(
        keys(&cursor),
        ["height", "hotX", "hotY", "key", "rgba", "sharp", "width"]
    );
    assert_eq!(number(&cursor, "width"), 32.0);
    assert_eq!(number(&cursor, "height"), 32.0);
    assert_eq!(number(&cursor, "hotX"), 5.0);
    assert_eq!(number(&cursor, "hotY"), 10.0);
    let rgba: Uint8ClampedArray = get(&cursor, "rgba").dyn_into().expect("a byte array");
    let retina = PixelRatio::from_f64(2.0).expect("a ratio");
    let (expected, ..) = retina.window_cursor(&sent, 64, 64, (10, 21));
    assert_eq!(rgba.to_vec(), expected);

    // Beside it the server's own pixels, a byte array of their own, which
    // a 2x display shows at its resolution.
    let sharp = get(&cursor, "sharp");
    assert_eq!(keys(&sharp), ["height", "resolution", "rgba", "width"]);
    assert_eq!(number(&sharp, "width"), 64.0);
    assert_eq!(number(&sharp, "height"), 64.0);
    assert_eq!(number(&sharp, "resolution"), 2.0);
    let pixels: Uint8ClampedArray = get(&sharp, "rgba").dyn_into().expect("a byte array");
    assert_eq!(pixels.to_vec(), sent);

    let key = number(&cursor, "key");
    let again: JsValue = canvas.cursor(9).expect("a cursor").into();
    assert_eq!(number(&again, "key"), key, "made once");
    canvas.clear_pointers();
    assert!(canvas.cursor(9).is_none());
}

/// A cursor that was not shrunk is the server's image already: its `sharp`
/// is `null`, so the page sets the plain value alone.
#[wasm_bindgen_test]
fn a_cursor_not_shrunk_has_a_null_sharp() {
    let mut canvas = shown(1280.0, 800.0, 1.0);
    canvas
        .pointer_update(
            9,
            10,
            21,
            32,
            32,
            &Uint8ClampedArray::from(&pixels(32)[..]).into(),
        )
        .expect("a copy the page owns");
    let cursor: JsValue = canvas.cursor(9).expect("a cursor").into();
    assert_eq!(number(&cursor, "width"), 32.0);
    assert!(get(&cursor, "sharp").is_null());
}

/// Handed `image.data` itself, a view of the wasm's memory, or anything that
/// is not a copy of the image it claims, the canvas refuses it, naming
/// `rgba` and itself.
#[wasm_bindgen_test]
fn pointer_update_refuses_what_is_not_the_image_it_claims() {
    let sent = pixels(64);
    let image =
        ImageData::new_with_u8_clamped_array_and_sh(Clamped(&sent), 64, 64).expect("an image");
    let mut canvas = shown(1280.0, 800.0, 1.0);
    for rgba in [
        JsValue::from_str("pixels"),
        Array::new().into(),
        Uint8ClampedArray::new_with_length(10).into(),
        get(&image, "data"),
    ] {
        let err = message(
            canvas
                .pointer_update(9, 0, 0, 64, 64, &rgba)
                .expect_err("refused"),
        );
        assert!(err.starts_with("OneCanvas.pointer_update: `rgba`"), "{err}");
    }
    assert!(canvas.cursor(9).is_none());
}
