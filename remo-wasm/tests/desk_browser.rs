//! Browser tests for the page's `Desk` class: the JavaScript keys it reads
//! and the objects it hands back.
//!
//! These cannot run natively -- there is no JS object to read -- so they are a
//! `wasm-bindgen-test` suite run by `wasm-pack test`, not by `cargo test`.
//! The command is in the crate's module docs, under "Browser tests". What
//! the Desk computes is `desk.rs`'s, tested natively there.
#![cfg(target_arch = "wasm32")]

use js_sys::{Array, Function, Object, Reflect, Uint8ClampedArray};
use remo_core::display::monitors::DesktopPart;
use remo_wasm::deliver::deliver_resize;
use remo_wasm::desk::{self, DeskRequest, DisplayRequest, Rect};
use remo_wasm::input::{input_channel, InputEvent};
use remo_wasm::options::ConnectOptions;
use remo_wasm::Desk;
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

fn rect(left: f64, top: f64, width: f64, height: f64) -> Object {
    let r = Object::new();
    set(&r, "left", left);
    set(&r, "top", top);
    set(&r, "width", width);
    set(&r, "height", height);
    r
}

fn display(screen: Object, view: Object, ratio: f64) -> Object {
    let d = Object::new();
    set(&d, "screen", screen);
    set(&d, "view", view);
    set(&d, "ratio", ratio);
    d
}

/// What the page passes for the two-display setup: the tab's view below the session bar
/// on the laptop at 200%, and the companion's the whole EXT.
fn this_desk() -> Object {
    let displays = Array::new();
    displays.push(&display(
        rect(0.0, 0.0, 1800.0, 1169.0),
        rect(0.0, 83.0, 1800.0, 1086.0),
        2.0,
    ));
    displays.push(&display(
        rect(1800.0, 0.0, 3840.0, 1600.0),
        rect(1800.0, 0.0, 3840.0, 1600.0),
        1.0,
    ));
    let o = Object::new();
    set(&o, "displays", displays);
    set(&o, "primary", 0.0);
    set(&o, "matchDensity", true);
    o
}

/// The same desk as `desk.rs` sees it.
fn this_desk_request() -> DeskRequest {
    let r = |left, top, width, height| Rect {
        left,
        top,
        width,
        height,
    };
    DeskRequest {
        displays: vec![
            DisplayRequest {
                screen: r(0.0, 0.0, 1800.0, 1169.0),
                view: r(0.0, 83.0, 1800.0, 1086.0),
                ratio: 2.0,
            },
            DisplayRequest {
                screen: r(1800.0, 0.0, 3840.0, 1600.0),
                view: r(1800.0, 0.0, 3840.0, 1600.0),
                ratio: 1.0,
            },
        ],
        primary: 0.0,
        match_density: true,
    }
}

fn desk() -> Desk {
    Desk::new(&this_desk().into()).unwrap_or_else(|e| panic!("the two-display setup: {e:?}"))
}

/// A view's index as the page passes it, a JS number.
fn view_no(i: u32) -> JsValue {
    JsValue::from(i)
}

fn refusal(options: &Object) -> String {
    match Desk::new(&options.clone().into()) {
        Ok(_) => panic!("refused"),
        Err(e) => e.as_string().expect("a message"),
    }
}

/// `displays[i]` of an options object, to change a key of.
fn nth(options: &Object, i: u32) -> Object {
    get(&get(options, "displays"), &i.to_string())
        .dyn_into::<Object>()
        .unwrap()
}

#[wasm_bindgen_test]
fn the_desk_reads_its_keys_and_hands_back_the_layout() {
    let monitors = desk().monitors();
    assert_eq!(monitors.length(), 2);
    let lg = monitors.get(1);
    assert_eq!(number(&lg, "left"), 3600.0);
    assert_eq!(number(&lg, "top"), -166.0);
    assert_eq!(number(&lg, "width"), 3840.0);
    assert_eq!(number(&lg, "height"), 1600.0);
    assert_eq!(get(&lg, "primary").as_bool(), Some(false));
    assert_eq!(number(&lg, "scale"), 0.0);
    assert_eq!(number(&monitors.get(0), "scale"), 200.0);
    assert_eq!(get(&monitors.get(0), "primary").as_bool(), Some(true));
}

/// Every connect option `connect` needs, `monitors` aside.
fn connect_options() -> Object {
    let o = Object::new();
    set(&o, "url", "ws://p:8081/ws?target=srv%3A3389");
    set(&o, "domain", "");
    set(&o, "user", "alice");
    set(&o, "password", "hunter2");
    set(&o, "width", 1280.0);
    set(&o, "height", 800.0);
    set(&o, "audio", true);
    set(&o, "scale", 200.0);
    set(&o, "clipboard", "off");
    set(&o, "clipboardControls", "strip");
    for cb in [
        "onBitmap",
        "onH264",
        "onPicture",
        "onAudio",
        "onPointerHide",
        "onPointerCached",
        "onPointerUpdate",
        "onResize",
        "onStatus",
        "onClipboard",
    ] {
        set(&o, cb, Function::new_no_args("return 0"));
    }
    o
}

/// `monitors()` is exactly `connect()`'s `monitors`: handed to `connect`, it
/// reads back as the Desk's own layout.
#[wasm_bindgen_test]
fn the_monitors_are_what_connect_reads() {
    let o = connect_options();
    set(&o, "monitors", desk().monitors());
    let Ok(options) = ConnectOptions::from_js(&o.into()) else {
        panic!("connect reads the Desk's monitors");
    };
    let expected = desk::Desk::new(&this_desk_request())
        .expect("the two-display setup")
        .monitors();
    assert_eq!(options.login.monitors, Some(expected));
}

#[wasm_bindgen_test]
fn a_missing_or_ill_typed_key_is_named() {
    let without = |key: &str| {
        let o = this_desk();
        Reflect::delete_property(&o, &JsValue::from_str(key)).unwrap();
        o
    };
    for key in ["displays", "primary", "matchDensity"] {
        let err = refusal(&without(key));
        assert!(err.contains(&format!("`{key}`")), "{key}: {err}");
    }

    let o = this_desk();
    Reflect::delete_property(&nth(&o, 0), &JsValue::from_str("screen")).unwrap();
    let err = refusal(&o);
    assert!(err.contains("`displays[0].screen`"), "{err}");

    let o = this_desk();
    set(&nth(&o, 1), "ratio", "2");
    let err = refusal(&o);
    assert!(err.contains("`displays[1].ratio`"), "{err}");

    let o = this_desk();
    set(&get(&nth(&o, 1), "view").unchecked_into(), "height", "1600");
    let err = refusal(&o);
    assert!(err.contains("`displays[1].view.height`"), "{err}");

    let o = this_desk();
    set(&o, "matchDensity", "yes");
    let err = refusal(&o);
    assert!(err.contains("`matchDensity`"), "{err}");

    let o = this_desk();
    set(&o, "displays", "two");
    let err = refusal(&o);
    assert!(err.contains("`displays`"), "{err}");
}

/// The key a JavaScript value is at is the key `desk.rs`'s own refusals
/// name, so a measurement that is not a whole number is named where the page
/// put it.
#[wasm_bindgen_test]
fn a_measurement_the_desk_refuses_is_named_by_its_javascript_key() {
    let o = this_desk();
    set(&get(&nth(&o, 0), "view").unchecked_into(), "height", 1086.5);
    let err = refusal(&o);
    assert!(err.contains("`displays[0].view.height`"), "{err}");
    assert!(err.starts_with("Desk: "), "{err}");
}

fn part(x: f64, y: f64, width: f64, height: f64) -> JsValue {
    let p = Object::new();
    set(&p, "x", x);
    set(&p, "y", y);
    set(&p, "width", width);
    set(&p, "height", height);
    p.into()
}

/// `onResize`'s parts, as `deliver_resize` hands them to the page, which
/// passes them on to `set_parts` as they came.
fn resized(width: u16, height: u16, parts: [(i32, i32, u16, u16); 2]) -> Array {
    let record = Function::new_no_args("globalThis.desk_parts = arguments[2];");
    let parts = parts.map(|(x, y, width, height)| {
        Some(DesktopPart {
            origin: (x, y),
            size: (width, height),
        })
    });
    deliver_resize(&record, width, height, &parts);
    get(&js_sys::global(), "desk_parts")
        .dyn_into::<Array>()
        .expect("onResize's parts are an array")
}

/// The two-display setup's parts.
fn served() -> Array {
    resized(7440, 2338, [(0, 166, 3600, 2172), (3600, 0, 3840, 1600)])
}

#[wasm_bindgen_test]
fn set_parts_reads_on_resizes_parts_and_the_pointer_lands_on_them() {
    let mut desk = desk();
    assert!(
        desk.pointer(&view_no(0), 1900.0, 100.0)
            .expect("a view")
            .is_none(),
        "no parts yet"
    );
    desk.set_parts(&served().into()).expect("onResize's parts");
    let point: JsValue = desk
        .pointer(&view_no(0), 1900.0, 100.0)
        .expect("a view")
        .expect("a point")
        .into();
    assert_eq!(number(&point, "view"), 1.0);
    assert_eq!(number(&point, "x"), 3700.0);
    assert_eq!(number(&point, "y"), 183.0);
    assert_eq!(desk.view_at(3600.0, 0.0), Some(1));
    assert_eq!(desk.view_at(3599.0, 2337.0), Some(0));

    desk.view_gone(&view_no(1)).expect("a view");
    let point: JsValue = desk
        .pointer(&view_no(0), 1900.0, 100.0)
        .expect("a view")
        .expect("a point")
        .into();
    assert_eq!((number(&point, "view"), number(&point, "x")), (0.0, 3599.0));
    desk.view_back(&view_no(1)).expect("a view");

    // A view the server gave no monitor is a `null` part.
    let parts = served();
    parts.set(1, JsValue::NULL);
    desk.set_parts(&parts.into()).expect("a null part");
    assert_eq!(desk.view_at(3600.0, 0.0), None);
}

#[wasm_bindgen_test]
fn a_part_that_is_not_one_is_named() {
    let mut desk = desk();
    let parts = served();
    parts.set(1, part(3600.0, 0.0, 70_000.0, 1600.0));
    let err = desk
        .set_parts(&parts.into())
        .expect_err("a width past u16")
        .as_string()
        .expect("a message");
    assert!(err.contains("`parts[1].width`"), "{err}");
    assert!(desk.set_parts(&JsValue::from_str("parts")).is_err());
}

/// grd's pointer images, sent for the 200% monitor.
fn pixels(side: u32) -> Vec<u8> {
    (0..side * side)
        .flat_map(|i| {
            let byte = |v: u32| u8::try_from(v % 251).expect("under 251");
            [byte(i), byte(i / 251), 7, 255]
        })
        .collect()
}

/// The page's own step (item 5): `onPointerUpdate` hands it an `ImageData`
/// that is a view of wasm memory, which it copies with `image.data.slice()`
/// before any call into the wasm, because a call can grow the memory and
/// detach the view. Here the memory is grown after the copy, as the next
/// allocation might, and the copy still holds the pixels.
#[wasm_bindgen_test]
fn pointer_update_keeps_a_copy_made_before_the_memory_grew() {
    let sent = pixels(64);
    // A view of the wasm heap, as `deliver_pointer` builds it.
    let image =
        ImageData::new_with_u8_clamped_array_and_sh(Clamped(&sent), 64, 64).expect("an image");
    let view: Uint8ClampedArray = get(&image, "data").unchecked_into();
    let copy = view.slice(0, view.length());

    let memory: js_sys::WebAssembly::Memory = wasm_bindgen::memory().unchecked_into();
    let before = memory
        .buffer()
        .unchecked_into::<js_sys::ArrayBuffer>()
        .byte_length();
    assert_ne!(
        std::arch::wasm32::memory_grow::<0>(16),
        usize::MAX,
        "the memory grew"
    );
    let after = memory
        .buffer()
        .unchecked_into::<js_sys::ArrayBuffer>()
        .byte_length();
    assert!(after > before, "{before} -> {after}");
    assert_eq!(view.length(), 0, "the heap view is detached");

    let mut desk = desk();
    desk.pointer_update(9, 10, 21, 64, 64, &copy.into())
        .expect("a copy the page owns");
    let cursor: JsValue = desk
        .cursor(&view_no(0), 9)
        .expect("a view")
        .expect("a cursor")
        .into();
    assert_eq!(number(&cursor, "width"), 32.0);
    assert_eq!(number(&cursor, "height"), 32.0);
    assert_eq!(number(&cursor, "hotX"), 5.0);
    assert_eq!(number(&cursor, "hotY"), 10.0);
    let key = number(&cursor, "key");
    let rgba: Uint8ClampedArray = get(&cursor, "rgba").dyn_into().expect("a byte array");

    // The pixels are the ones sent, shrunk as core shrinks them.
    let mut expected = desk::Desk::new(&this_desk_request()).expect("the two-display setup");
    expected
        .pointer_update(9, (10, 21), 64, 64, sent)
        .expect("the pixels sent");
    let expected = expected.cursor(0, 9).expect("a cursor");
    assert_eq!(rgba.to_vec(), expected.rgba);

    // Beside it the server's own pixels, as the canvas's cursor carries
    // them, since the page turns either into a CSS cursor the same way.
    let sharp = get(&cursor, "sharp");
    assert_eq!(number(&sharp, "width"), 64.0);
    assert_eq!(number(&sharp, "height"), 64.0);
    assert_eq!(number(&sharp, "resolution"), 2.0);
    let pixels: Uint8ClampedArray = get(&sharp, "rgba").dyn_into().expect("a byte array");
    let expected = expected.sharp.as_ref().expect("a sharp image");
    assert_eq!(pixels.to_vec(), expected.rgba);

    // Made once: asked again, the same key.
    let again: JsValue = desk
        .cursor(&view_no(0), 9)
        .expect("a view")
        .expect("a cursor")
        .into();
    assert_eq!(number(&again, "key"), key);
    desk.clear_pointers();
    assert!(desk.cursor(&view_no(0), 9).expect("a view").is_none());
}

/// grd's first pointer of a session, 32x32, is taken as drawn for the external display's
/// 1 on both views, so it is not shrunk and has nothing sharper to carry:
/// its `sharp` is `null`, on the laptop's view too.
#[wasm_bindgen_test]
fn a_cursor_not_shrunk_has_a_null_sharp() {
    let mut desk = desk();
    desk.pointer_update(
        9,
        10,
        21,
        32,
        32,
        &Uint8ClampedArray::from(&pixels(32)[..]).into(),
    )
    .expect("a copy the page owns");
    for view in [0, 1] {
        let cursor: JsValue = desk
            .cursor(&view_no(view), 9)
            .expect("a view")
            .expect("a cursor")
            .into();
        assert_eq!(number(&cursor, "width"), 32.0, "view {view}");
        assert!(get(&cursor, "sharp").is_null(), "view {view}");
    }
}

/// The mistake the copy is there to prevent: handed `image.data` itself, a
/// view of the wasm's memory, the Desk refuses it rather than copy what an
/// allocation may have detached.
#[wasm_bindgen_test]
fn pointer_update_refuses_what_is_not_the_image_it_claims() {
    let sent = pixels(64);
    let image =
        ImageData::new_with_u8_clamped_array_and_sh(Clamped(&sent), 64, 64).expect("an image");
    let mut desk = desk();
    for rgba in [
        JsValue::from_str("pixels"),
        Array::new().into(),
        Uint8ClampedArray::new_with_length(10).into(),
        get(&image, "data"),
    ] {
        let err = desk
            .pointer_update(9, 0, 0, 64, 64, &rgba)
            .expect_err("refused")
            .as_string()
            .expect("a message");
        assert!(err.contains("`rgba`"), "{err}");
    }
    assert!(desk.cursor(&view_no(0), 9).expect("a view").is_none());
}

/// A `view` that is not one of the views' indices throws, naming `view`,
/// rather than reaching the wasm as a `u32`, where `undefined`, `null` and
/// NaN are 0, the tab: `desk.view_gone(v.index)` with no `index` would
/// otherwise mark the tab gone, and every later event from it would map to
/// nothing with no error to say why.
#[wasm_bindgen_test]
fn a_view_that_is_no_view_is_refused_naming_view() {
    let mut desk = desk();
    desk.set_parts(&served().into()).expect("onResize's parts");
    for bad in [
        JsValue::UNDEFINED,
        JsValue::NULL,
        JsValue::from(f64::NAN),
        JsValue::from_str("0"),
        JsValue::from(0.5),
        JsValue::from(2),
    ] {
        let refusals = [
            desk.pointer(&bad, 100.0, 100.0).err(),
            desk.view_gone(&bad).err(),
            desk.view_back(&bad).err(),
            desk.cursor(&bad, 0).err(),
        ];
        for err in refusals {
            let err = err
                .unwrap_or_else(|| panic!("{bad:?} refused"))
                .as_string()
                .expect("a message");
            assert!(err.contains("`view`"), "{bad:?}: {err}");
        }
    }
    // Nothing was marked gone: the tab still points.
    let point: JsValue = desk
        .pointer(&view_no(0), 100.0, 100.0)
        .expect("a view")
        .expect("a point")
        .into();
    assert_eq!(number(&point, "view"), 0.0);
}

/// Item 6's window mode on the two-display setup: the tab maximised on the laptop, its
/// view under Chrome's toolbar and the bar, with the external display fullscreen beside
/// it, served as asked.
fn windowed() -> Desk {
    let o = this_desk();
    set(&nth(&o, 0), "view", rect(0.0, 170.0, 1800.0, 999.0));
    let mut desk = Desk::new(&o.into()).unwrap_or_else(|e| panic!("the two-display setup: {e:?}"));
    let parts = resized(7440, 2338, [(0, 340, 3600, 1998), (3600, 0, 3840, 1600)]);
    desk.set_parts(&parts.into()).expect("onResize's parts");
    desk
}

fn view_measured(desk: &mut Desk, view: &JsValue, room: &JsValue) -> Result<JsValue, String> {
    desk.view_measured(view, room)
        .map(|answer| answer.map_or(JsValue::UNDEFINED, JsValue::from))
        .map_err(|e| e.as_string().expect("a message"))
}

fn pointed(desk: &Desk, view: u32, x: f64, y: f64) -> Option<(f64, f64, f64)> {
    let point: JsValue = desk.pointer(&view_no(view), x, y).expect("a view")?.into();
    Some((
        number(&point, "view"),
        number(&point, "x"),
        number(&point, "y"),
    ))
}

/// The page reads `{ left, top, width, height }` off the answer to size the
/// view's box and make its margins: the view fitted into spike 2's window,
/// through which the pointer is then mapped.
#[wasm_bindgen_test]
fn view_measured_answers_the_view_placed_in_the_room() {
    let mut desk = windowed();
    let answer = view_measured(
        &mut desk,
        &view_no(0),
        &rect(22.0, 192.0, 1200.0, 955.0).into(),
    )
    .expect("a room the view fits");
    assert!(answer.is_object(), "an answer, not {answer:?}");
    let keys: Vec<String> = Object::keys(answer.unchecked_ref::<Object>())
        .iter()
        .map(|k| k.as_string().expect("a key"))
        .collect();
    assert_eq!(keys, ["left", "top", "width", "height"]);
    assert_eq!(
        ["left", "top", "width", "height"].map(|k| number(&answer, k)),
        [22.0, 336.0, 1200.0, 666.0]
    );
    assert_eq!(pointed(&desk, 0, 600.0, 333.0), Some((0.0, 1800.0, 1339.0)));
}

/// A window made too small, a room under 200 CSS px either way, is an
/// answer, `undefined`, after which the view is gone until a room it fits
/// is measured.
#[wasm_bindgen_test]
fn view_measured_answers_undefined_for_a_room_too_small() {
    let mut desk = windowed();
    let answer = view_measured(
        &mut desk,
        &view_no(0),
        &rect(0.0, 192.0, 199.0, 955.0).into(),
    )
    .expect("an answer, not a refusal");
    assert!(answer.is_undefined(), "{answer:?}");
    assert_eq!(pointed(&desk, 0, 100.0, 100.0), None, "gone");
    view_measured(
        &mut desk,
        &view_no(0),
        &rect(0.0, 170.0, 1800.0, 999.0).into(),
    )
    .expect("the login's room");
    assert_eq!(pointed(&desk, 0, 10.5, 20.5), Some((0.0, 21.0, 381.0)));
}

/// A room the page read wrong throws naming its key, and the view is gone,
/// since the window it was measured for has changed; a `view` that names no
/// view throws naming `view` and changes nothing.
#[wasm_bindgen_test]
fn view_measured_throws_naming_the_room_key_or_view() {
    let without_width = rect(22.0, 192.0, 1200.0, 955.0);
    Reflect::delete_property(&without_width, &JsValue::from_str("width")).unwrap();
    let text_width = rect(22.0, 192.0, 1200.0, 955.0);
    set(&text_width, "width", "1200");
    for (room, key) in [
        (rect(22.0, 192.0, 1200.5, 955.0).into(), "`room.width`"),
        (rect(22.0, 192.0, 1200.0, -955.0).into(), "`room.height`"),
        (without_width.into(), "`room.width`"),
        (text_width.into(), "`room.width`"),
        (JsValue::from_str("room"), "`room`"),
        (JsValue::UNDEFINED, "`room`"),
    ] {
        let mut desk = windowed();
        let err = view_measured(&mut desk, &view_no(0), &room).expect_err("refused");
        assert!(err.starts_with("Desk.view_measured: "), "{key}: {err}");
        assert!(err.contains(key), "{key}: {err}");
        assert_eq!(pointed(&desk, 0, 100.0, 100.0), None, "{key}: gone");
    }

    let mut desk = windowed();
    for bad in [
        JsValue::UNDEFINED,
        JsValue::NULL,
        JsValue::from(f64::NAN),
        JsValue::from(0.5),
        JsValue::from(2),
    ] {
        let err = view_measured(&mut desk, &bad, &rect(22.0, 192.0, 1200.0, 955.0).into())
            .expect_err("no view");
        assert!(
            err.starts_with("Desk.view_measured: `view`"),
            "{bad:?}: {err}"
        );
    }
    assert_eq!(
        pointed(&desk, 0, 10.5, 20.5),
        Some((0.0, 21.0, 381.0)),
        "the tab as at login"
    );
}

// ---- the tab's monitor follows its window (item 7) -------------------------

/// The keys of a JavaScript object, in the order it has them.
fn keys(obj: &JsValue) -> Vec<String> {
    Object::keys(obj.unchecked_ref::<Object>())
        .iter()
        .map(|k| k.as_string().expect("a key"))
        .collect()
}

/// Spike 2's window, (22, 61) 1200x1086, as the page measures its room.
fn spike_2_room() -> JsValue {
    rect(22.0, 192.0, 1200.0, 955.0).into()
}

/// `windowed()`'s desk as `desk.rs` sees it.
fn windowed_request() -> DeskRequest {
    let mut request = this_desk_request();
    request.displays[0].view = Rect {
        left: 0.0,
        top: 170.0,
        width: 1800.0,
        height: 999.0,
    };
    request
}

/// `desk.follow(0)` answers the layout the tab's room asks for as
/// `desk.monitors()` does, under the keys `connect()` and the controller's
/// `request_monitor_layout` read, or `undefined` for nothing to ask; and the
/// layout it answers is `desk.monitors()`'s from then on.
#[wasm_bindgen_test]
fn follow_answers_a_layout_under_the_monitors_keys_or_undefined() {
    let mut desk = windowed();
    assert!(
        desk.follow(&view_no(0)).expect("a view").is_none(),
        "the login's rooms ask for the login's layout"
    );
    view_measured(&mut desk, &view_no(0), &spike_2_room()).expect("a room");
    let layout = desk
        .follow(&view_no(0))
        .expect("a view")
        .expect("spike 2's layout");
    assert_eq!(layout.length(), 2);
    let (tab, lg) = (layout.get(0), layout.get(1));
    assert_eq!(
        keys(&tab),
        ["left", "top", "width", "height", "primary", "scale"]
    );
    assert_eq!(
        ["left", "top", "width", "height", "scale"].map(|k| number(&tab, k)),
        [0.0, 0.0, 2400.0, 1910.0, 200.0]
    );
    assert_eq!(get(&tab, "primary").as_bool(), Some(true));
    assert_eq!(
        ["left", "top", "width", "height", "scale"].map(|k| number(&lg, k)),
        [2400.0, -384.0, 3840.0, 1600.0, 0.0]
    );
    assert_eq!(get(&lg, "primary").as_bool(), Some(false));
    assert_eq!(number(&desk.monitors().get(1), "top"), -384.0);
    assert!(
        desk.follow(&view_no(0)).expect("a view").is_none(),
        "asked for already"
    );
}

/// The page hands what `desk.follow(0)` answered to
/// `controller.request_monitor_layout` as it came, as it hands
/// `desk.monitors()` to `connect()`: the controller reads it back as the
/// Desk's own layout.
#[wasm_bindgen_test]
fn follows_layout_is_what_the_controller_reads() {
    let mut desk = windowed();
    view_measured(&mut desk, &view_no(0), &spike_2_room()).expect("a room");
    let layout = desk
        .follow(&view_no(0))
        .expect("a view")
        .expect("spike 2's layout");
    let (controller, mut rx) = input_channel();
    controller
        .request_monitor_layout(&layout.into())
        .expect("a layout");
    let Ok(InputEvent::MonitorLayout { monitors }) = rx.try_recv() else {
        panic!("a layout queued");
    };

    let mut expected = desk::Desk::new(&windowed_request()).expect("the two-display setup");
    expected
        .view_measured(
            0,
            &Rect {
                left: 22.0,
                top: 192.0,
                width: 1200.0,
                height: 955.0,
            },
        )
        .expect("a room");
    assert_eq!(Some(monitors), expected.follow(0));
}

/// `desk.view_scaled(0)` is a boolean: not at login, and yes in item 6's
/// stretch into spike 2's room.
#[wasm_bindgen_test]
fn view_scaled_answers_whether_the_view_shows_its_part_scaled() {
    let mut desk = windowed();
    assert_eq!(desk.view_scaled(&view_no(0)).ok(), Some(false));
    view_measured(&mut desk, &view_no(0), &spike_2_room()).expect("a room");
    assert_eq!(desk.view_scaled(&view_no(0)).ok(), Some(true));
    assert_eq!(desk.view_scaled(&view_no(1)).ok(), Some(false));
}

/// `desk.carry(0, width, height)` answers where the old picture goes in the
/// resized store, `{ left, top, width, height }`, or `undefined` for a
/// store of 0 x 0.
#[wasm_bindgen_test]
fn carry_answers_a_rectangle_under_the_rect_keys_or_undefined() {
    let mut desk = windowed();
    view_measured(&mut desk, &view_no(0), &spike_2_room()).expect("a room");
    desk.follow(&view_no(0))
        .expect("a view")
        .expect("spike 2's layout");
    let parts = resized(6240, 2294, [(0, 384, 2400, 1910), (2400, 0, 3840, 1600)]);
    desk.set_parts(&parts.into()).expect("onResize's parts");
    let at: JsValue = desk
        .carry(&view_no(0), 3600, 1998)
        .expect("a view")
        .expect("a rectangle")
        .into();
    assert_eq!(keys(&at), ["left", "top", "width", "height"]);
    assert_eq!(
        ["left", "top", "width", "height"].map(|k| number(&at, k)),
        [0.0, 289.0, 2400.0, 1332.0]
    );
    assert!(desk.carry(&view_no(0), 0, 0).expect("a view").is_none());
}

/// As every method that takes a view: one that is not the index of one
/// throws, naming `view` and the method.
#[wasm_bindgen_test]
fn follow_view_scaled_and_carry_throw_naming_view() {
    let mut desk = windowed();
    for bad in [
        JsValue::UNDEFINED,
        JsValue::NULL,
        JsValue::from(f64::NAN),
        JsValue::from_str("0"),
        JsValue::from(0.5),
        JsValue::from(2),
    ] {
        let refusals = [
            ("follow", desk.follow(&bad).err()),
            ("view_scaled", desk.view_scaled(&bad).err()),
            ("carry", desk.carry(&bad, 3600, 1998).err()),
        ];
        for (method, err) in refusals {
            let err = err
                .unwrap_or_else(|| panic!("{method}: {bad:?} refused"))
                .as_string()
                .expect("a message");
            assert!(
                err.starts_with(&format!("Desk.{method}: `view`")),
                "{bad:?}: {err}"
            );
        }
    }
}
