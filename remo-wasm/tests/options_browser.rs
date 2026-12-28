//! Browser tests for `options.rs`: reading the one object `connect({...})`
//! takes off a real JS value.
//!
//! These cannot run natively -- there is no JS object to read -- so they are a
//! `wasm-bindgen-test` suite run by `wasm-pack test`, not by `cargo test`.
//! The command is in the crate's module docs, under "Browser tests".
#![cfg(target_arch = "wasm32")]
// The one `unsafe` in the browser tests: a `Uint8Array::view` over a buffer
// the test holds for the view's life (its SAFETY comment); the workspace denies
// unsafe, so a new block is argued for.
#![expect(
    unsafe_code,
    reason = "a view over a buffer the test holds, with its SAFETY comment"
)]

use js_sys::{Array, Function, Object, Reflect, Uint8Array};
use remo_core::{ClipboardControls, ClipboardDirection, DisplayScale, Program};
use remo_wasm::input::{input_channel, InputEvent};
use remo_wasm::license::licenses_kept;
use remo_wasm::login::MonitorRequest;
use remo_wasm::options::ConnectOptions;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

// `ConnectOptions` holds the password, so it has no `Debug` -- which is why
// these read the error out with `.err()` rather than `expect_err`.

wasm_bindgen_test_configure!(run_in_browser);

/// Every key `connect` needs, so a test can take one away and see what breaks.
fn complete() -> Object {
    let o = Object::new();
    let set = |k: &str, v: JsValue| Reflect::set(&o, &JsValue::from_str(k), &v).unwrap();
    set("url", JsValue::from_str("ws://p:8081/ws?target=srv%3A3389"));
    set("domain", JsValue::from_str("CORP"));
    set("user", JsValue::from_str("alice"));
    set("password", JsValue::from_str("hunter2"));
    set("width", JsValue::from_f64(1280.0));
    set("height", JsValue::from_f64(800.0));
    set("audio", JsValue::from_bool(true));
    set("scale", JsValue::from_f64(200.0));
    set("clipboard", JsValue::from_str("both"));
    set("clipboardControls", JsValue::from_str("strip-bidi"));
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
        set(cb, Function::new_no_args("return 0").into());
    }
    o
}

#[wasm_bindgen_test]
fn a_complete_object_is_read_field_for_field() {
    let Ok(opts) = ConnectOptions::from_js(&complete().into()) else {
        panic!("a complete object reads");
    };
    assert_eq!(opts.proxy_url, "ws://p:8081/ws?target=srv%3A3389");
    let login = opts.login;
    assert_eq!(login.domain, "CORP");
    assert_eq!(login.user, "alice");
    assert_eq!(login.password, "hunter2");
    assert_eq!((login.width, login.height), (1280, 800));
    assert!(login.audio);
    assert_eq!(login.scale, 200);
    assert_eq!(login.clipboard, Some(ClipboardDirection::Both));
    assert_eq!(login.clipboard_controls, ClipboardControls::StripBidi);
}

/// The whole point of the object: a missing key is named, rather than being a
/// callback silently bound to the wrong argument.
#[wasm_bindgen_test]
fn a_missing_key_is_named() {
    for key in ["url", "user", "password", "width", "onBitmap", "onStatus"] {
        let o = complete();
        Reflect::delete_property(&o, &JsValue::from_str(key)).unwrap();
        let err = ConnectOptions::from_js(&o.into())
            .err()
            .expect("a key is missing");
        assert!(
            err.contains(key),
            "the error for a missing {key} must name it, got {err:?}"
        );
    }
}

/// A key `connect` does not take is named too (BR-37): an optional key
/// mistyped, `monitor` for `monitors`, would otherwise be read as absent.
#[wasm_bindgen_test]
fn a_key_connect_does_not_take_is_named() {
    let o = complete();
    Reflect::set(
        &o,
        &JsValue::from_str("monitor"),
        &js_sys::Array::new().into(),
    )
    .unwrap();
    let err = ConnectOptions::from_js(&o.into())
        .err()
        .expect("an unknown key");
    assert!(err.contains("`monitor`"), "got {err:?}");
}

/// A key of the wrong shape is a mistake too, and says which.
#[wasm_bindgen_test]
fn a_key_of_the_wrong_type_is_named() {
    let cases = [
        ("width", JsValue::from_str("wide")),
        ("audio", JsValue::from_str("yes")),
        ("onBitmap", JsValue::from_f64(1.0)),
        ("user", JsValue::from_f64(1.0)),
    ];
    for (key, wrong) in cases {
        let o = complete();
        Reflect::set(&o, &JsValue::from_str(key), &wrong).unwrap();
        let err = ConnectOptions::from_js(&o.into())
            .err()
            .expect("wrong type");
        assert!(err.contains(key), "{key} must be named, got {err:?}");
    }
}

/// `width` and `height` cross into `u16` and `scale` into `u32`: a number JS
/// is happy with but the wire is not must not wrap round.
#[wasm_bindgen_test]
fn a_size_outside_the_wire_range_is_refused() {
    for bad in [-1.0, 0.5, 65536.0, f64::NAN, f64::INFINITY] {
        let o = complete();
        Reflect::set(&o, &JsValue::from_str("width"), &JsValue::from_f64(bad)).unwrap();
        assert!(
            ConnectOptions::from_js(&o.into()).is_err(),
            "width {bad} is not a u16"
        );
    }
}

/// A `devicePixelRatio` over 10 is a real display -- Windows at 300% with
/// the page zoomed to 500% is 15 -- and the page passes it as it measured
/// it, `Math.round(dpr * 100)`. It is read, not refused, and the login asks
/// for 500%, the most MS-RDPBCGR 2.2.1.3.2 lets a server honour, which is
/// what a mid-session resize asks for too.
#[wasm_bindgen_test]
fn a_scale_past_500_is_read_and_asks_for_500() {
    let o = complete();
    Reflect::set(&o, &JsValue::from_str("scale"), &JsValue::from_f64(1500.0)).unwrap();
    let Ok(opts) = ConnectOptions::from_js(&o.into()) else {
        panic!("a scale of 1500 reads");
    };
    assert_eq!(opts.login.scale, 1500);
    let Ok(login) = opts.login.session_login() else {
        panic!("no layout to refuse");
    };
    assert_eq!(login.options().scale, DisplayScale::new(500, 100));

    let monitor = monitor_object(0.0, 0.0, 1280.0, 800.0, true);
    Reflect::set(
        &monitor,
        &JsValue::from_str("scale"),
        &JsValue::from_f64(f64::from(u32::MAX)),
    )
    .unwrap();
    let Ok(opts) = ConnectOptions::from_js(&with_monitors(&[monitor]).into()) else {
        panic!("a monitor's scale reads as far as a u32 goes");
    };
    let scales: Vec<u32> = opts
        .login
        .monitors
        .iter()
        .flatten()
        .map(|m| m.scale)
        .collect();
    assert_eq!(scales, [u32::MAX]);
}

/// Past a `u32`, or not a whole number, a scale is still refused, and named.
#[wasm_bindgen_test]
fn a_scale_that_is_not_a_whole_u32_is_refused() {
    for bad in [
        -1.0,
        0.5,
        f64::from(u32::MAX) + 1.0,
        f64::NAN,
        f64::INFINITY,
    ] {
        let o = complete();
        Reflect::set(&o, &JsValue::from_str("scale"), &JsValue::from_f64(bad)).unwrap();
        let err = ConnectOptions::from_js(&o.into())
            .err()
            .expect("not a percent");
        assert!(err.contains("`scale`"), "{bad}: {err:?}");

        let monitor = monitor_object(0.0, 0.0, 1280.0, 800.0, true);
        Reflect::set(
            &monitor,
            &JsValue::from_str("scale"),
            &JsValue::from_f64(bad),
        )
        .unwrap();
        let err = ConnectOptions::from_js(&with_monitors(&[monitor]).into())
            .err()
            .expect("not a percent");
        assert!(err.contains("`monitors[0].scale`"), "{bad}: {err:?}");
    }
}

// ---- the clipboard's three keys (docs/design/2026-09-28-clipboard.md) -------

/// All three are required, `clipboardControls` even with the clipboard off,
/// where it does nothing: the page's one call always says what it wants, so
/// a stored mode cannot be dropped on the way by a key left out.
#[wasm_bindgen_test]
fn the_clipboards_three_keys_are_required() {
    for key in ["clipboard", "clipboardControls", "onClipboard"] {
        let o = complete();
        Reflect::delete_property(&o, &JsValue::from_str(key)).unwrap();
        let err = ConnectOptions::from_js(&o.into())
            .err()
            .expect("a key is missing");
        assert_eq!(err, format!("connect: options object has no `{key}`"));
    }
    let o = complete();
    Reflect::set(
        &o,
        &JsValue::from_str("clipboard"),
        &JsValue::from_str("off"),
    )
    .unwrap();
    Reflect::delete_property(&o, &JsValue::from_str("clipboardControls")).unwrap();
    let err = ConnectOptions::from_js(&o.into())
        .err()
        .expect("required with the clipboard off too");
    assert!(err.contains("`clipboardControls`"), "{err:?}");
}

/// `clipboard` is `off` or one of core's three directions, each read as it
/// is spelled, and anything else names the key.
#[wasm_bindgen_test]
fn the_clipboard_is_off_or_a_direction_and_anything_else_names_it() {
    for (value, read) in [
        ("off", None),
        ("both", Some(ClipboardDirection::Both)),
        ("to-remote", Some(ClipboardDirection::ToRemote)),
        ("to-local", Some(ClipboardDirection::ToLocal)),
    ] {
        let o = complete();
        Reflect::set(
            &o,
            &JsValue::from_str("clipboard"),
            &JsValue::from_str(value),
        )
        .unwrap();
        let Ok(opts) = ConnectOptions::from_js(&o.into()) else {
            panic!("{value} reads");
        };
        assert_eq!(opts.login.clipboard, read, "{value}");
    }
    for bad in [
        JsValue::from_str("on"),
        JsValue::from_str("Both"),
        JsValue::from_bool(true),
        JsValue::from_f64(1.0),
    ] {
        let o = complete();
        Reflect::set(&o, &JsValue::from_str("clipboard"), &bad).unwrap();
        let err = ConnectOptions::from_js(&o.into())
            .err()
            .expect("not a setting");
        assert!(
            err.starts_with("connect: `clipboard` must be "),
            "{bad:?}: {err:?}"
        );
    }
}

/// Only the exact spellings are read, and every other value, a missing key,
/// a non-string and `null` among them, names `clipboardControls`, with
/// core's list for a string it does not know.
#[wasm_bindgen_test]
fn the_control_character_mode_is_one_of_three_spellings_and_anything_else_names_it() {
    for (value, read) in [
        ("strip", ClipboardControls::Strip),
        ("strip-bidi", ClipboardControls::StripBidi),
        ("keep", ClipboardControls::Keep),
    ] {
        let o = complete();
        Reflect::set(
            &o,
            &JsValue::from_str("clipboardControls"),
            &JsValue::from_str(value),
        )
        .unwrap();
        let Ok(opts) = ConnectOptions::from_js(&o.into()) else {
            panic!("{value} reads");
        };
        assert_eq!(opts.login.clipboard_controls, read, "{value}");
    }
    let unknown = "connect: `clipboardControls` must be one of strip, strip-bidi or keep";
    for (bad, err) in [
        (JsValue::from_str("KEEP"), unknown),
        (JsValue::from_str("strip_bidi"), unknown),
        (
            JsValue::from_bool(true),
            "connect: `clipboardControls` must be a string",
        ),
        (
            JsValue::NULL,
            "connect: options object has no `clipboardControls`",
        ),
    ] {
        let o = complete();
        Reflect::set(&o, &JsValue::from_str("clipboardControls"), &bad).unwrap();
        assert_eq!(
            ConnectOptions::from_js(&o.into()).err().as_deref(),
            Some(err),
            "{bad:?}"
        );
    }
}

/// `clipboardTextLimit` is optional, core's 2 MiB when the page names none
/// (`null` included), and otherwise a whole number of bytes from 1 to
/// core's ceiling; anything else names the key and the range.
#[wasm_bindgen_test]
fn the_text_limit_is_a_number_of_bytes_within_the_ceiling_and_cores_default_when_absent() {
    let Ok(opts) = ConnectOptions::from_js(&complete().into()) else {
        panic!("a request with no limit reads");
    };
    assert_eq!(
        opts.login.clipboard_text_limit,
        remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES
    );
    let key = JsValue::from_str("clipboardTextLimit");
    for (value, read) in [
        (JsValue::NULL, 2 << 20),
        (JsValue::from_f64(1.0), 1),
        (JsValue::from_f64(8_388_608.0), 8 << 20),
        (JsValue::from_f64(33_554_432.0), 32 << 20),
    ] {
        let o = complete();
        Reflect::set(&o, &key, &value).unwrap();
        let Ok(opts) = ConnectOptions::from_js(&o.into()) else {
            panic!("{value:?} reads");
        };
        assert_eq!(opts.login.clipboard_text_limit, read, "{value:?}");
    }
    let range = "connect: `clipboardTextLimit` must be a whole number of bytes from 1 to 33554432";
    for (bad, err) in [
        (JsValue::from_f64(0.0), range),
        (JsValue::from_f64(2.5), range),
        (JsValue::from_f64(33_554_433.0), range),
        (JsValue::from_f64(f64::NAN), range),
        (
            JsValue::from_str("8"),
            "connect: `clipboardTextLimit` must be a number",
        ),
    ] {
        let o = complete();
        Reflect::set(&o, &key, &bad).unwrap();
        assert_eq!(
            ConnectOptions::from_js(&o.into()).err().as_deref(),
            Some(err),
            "{bad:?}"
        );
    }
}

/// A text limit is queued as its bytes; one out of range throws, naming the
/// argument and the range, and queues nothing.
#[wasm_bindgen_test]
fn set_clipboard_text_limit_takes_bytes_within_the_ceiling_and_throws_for_any_other() {
    let (controller, mut rx) = input_channel();
    controller
        .set_clipboard_text_limit(8_388_608.0)
        .expect("a limit");
    assert_eq!(
        rx.try_recv().ok(),
        Some(InputEvent::ClipboardTextLimit { bytes: 8 << 20 })
    );
    for bad in [0.0, 1.5, 33_554_433.0, f64::NAN] {
        let err = controller
            .set_clipboard_text_limit(bad)
            .err()
            .and_then(|e| e.as_string())
            .unwrap_or_else(|| panic!("{bad}: a message"));
        assert_eq!(
            err,
            "RdpController.set_clipboard_text_limit: `bytes` must be a whole number of bytes \
             from 1 to 33554432",
            "{bad}"
        );
        assert!(rx.try_recv().is_err(), "{bad}: nothing queued");
    }
}

/// `onPicture`, what core says of the pictures the page keeps for it
/// (docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md), is
/// required as every callback is, and a function.
#[wasm_bindgen_test]
fn on_picture_is_required_and_a_function() {
    let o = complete();
    Reflect::delete_property(&o, &JsValue::from_str("onPicture")).unwrap();
    let err = ConnectOptions::from_js(&o.into())
        .err()
        .expect("a key is missing");
    assert_eq!(err, "connect: options object has no `onPicture`");
    let o = complete();
    Reflect::set(&o, &JsValue::from_str("onPicture"), &JsValue::from_f64(1.0)).unwrap();
    let err = ConnectOptions::from_js(&o.into())
        .err()
        .expect("not a function");
    assert_eq!(err, "connect: `onPicture` must be a function");
}

/// `onClipboard` is a callback like the other nine.
#[wasm_bindgen_test]
fn on_clipboard_must_be_a_function() {
    let o = complete();
    Reflect::set(
        &o,
        &JsValue::from_str("onClipboard"),
        &JsValue::from_str("log"),
    )
    .unwrap();
    let err = ConnectOptions::from_js(&o.into())
        .err()
        .expect("not a function");
    assert_eq!(err, "connect: `onClipboard` must be a function");
}

/// `program` is `{ name, arguments }`, or absent for the whole desktop, and
/// a name core cannot send is refused by it.
#[wasm_bindgen_test]
fn one_program_is_read_by_its_name_and_arguments() {
    let with = |name: &str| {
        let program = Object::new();
        for (key, value) in [("name", name), ("arguments", "notes.txt")] {
            Reflect::set(&program, &key.into(), &value.into()).unwrap();
        }
        let o = complete();
        Reflect::set(&o, &"program".into(), &program).unwrap();
        ConnectOptions::from_js(&o.into())
    };
    let desktop = ConnectOptions::from_js(&complete().into());
    assert!(desktop.ok().expect("a desktop").login.program.is_none());
    let one = with("notepad").ok().expect("one program");
    assert_eq!(one.login.program, Program::new("notepad", "notes.txt").ok());
    assert_eq!(
        with(" ").err().as_deref(),
        Some("connect: `program`: a program needs a name")
    );
}

/// What is printed would otherwise go nowhere, core having answered the
/// server for it.
#[wasm_bindgen_test]
fn a_printer_asked_for_needs_its_callback() {
    let set = |o: &Object, k: &str, v: JsValue| {
        Reflect::set(o, &JsValue::from_str(k), &v).unwrap();
    };
    let read = ConnectOptions::from_js(&complete().into());
    assert!(!read.ok().expect("a page with no printer").login.printer);
    let o = complete();
    set(&o, "printer", JsValue::from_bool(true));
    let err = ConnectOptions::from_js(&o.into()).err();
    assert_eq!(
        err.as_deref(),
        Some("connect: `onPrinter` must be a function when `printer` is true")
    );
    let o = complete();
    set(&o, "printer", JsValue::from_bool(true));
    set(&o, "onPrinter", Function::new_no_args("").into());
    let read = ConnectOptions::from_js(&o.into());
    assert!(read.ok().expect("a page that takes prints").login.printer);
}

/// The server's questions about the folder would otherwise wait for ever.
#[wasm_bindgen_test]
fn a_folder_asked_for_needs_its_callback() {
    let set = |o: &Object, k: &str, v: JsValue| {
        Reflect::set(o, &JsValue::from_str(k), &v).unwrap();
    };
    let read = ConnectOptions::from_js(&complete().into());
    assert!(!read.ok().expect("a page with no folder").login.drive);
    let o = complete();
    set(&o, "drive", JsValue::from_bool(true));
    let err = ConnectOptions::from_js(&o.into()).err();
    assert_eq!(
        err.as_deref(),
        Some("connect: `onDrive` must be a function when `drive` is true")
    );
    let o = complete();
    set(&o, "drive", JsValue::from_bool(true));
    set(&o, "onDrive", Function::new_no_args("").into());
    let read = ConnectOptions::from_js(&o.into());
    assert!(read.ok().expect("a page that shares one").login.drive);
}

/// A licence as a server issues one, a New License Information (MS-RDPELE
/// 2.2.2.6.1): the product's version, then the issuer, the company, the
/// product and the licence, each behind its length. Core's `testing` has the
/// same, and is for native tests alone.
fn license_information(version: u32, issuer: &[u8], license: &[u8]) -> Vec<u8> {
    let mut out = version.to_le_bytes().to_vec();
    for field in [issuer, b"C\0\0\0", b"A\x000\x002\0\0\0", license] {
        out.extend_from_slice(&u32::try_from(field.len()).unwrap().to_le_bytes());
        out.extend_from_slice(field);
    }
    out
}

/// What this browser is to a licence server, with a licence it keeps and one
/// its store lost to something else; and each mistake named.
#[wasm_bindgen_test]
fn a_licence_is_read_with_the_ones_held_and_needs_its_callback() {
    let set = |o: &Object, k: &str, v: JsValue| {
        Reflect::set(o, &JsValue::from_str(k), &v).unwrap();
    };
    let license = |hardware: usize, held: JsValue| {
        let o = Object::new();
        set(
            &o,
            "hardware",
            Uint8Array::from(&vec![7; hardware][..]).into(),
        );
        set(&o, "name", JsValue::from_str("remo-070707"));
        set(&o, "held", held);
        JsValue::from(o)
    };
    let info = license_information(1, b"example.net\0", b"the licence");
    let held = Array::of3(
        &Uint8Array::from(&info[..]).into(),
        &Uint8Array::from(&b"not a licence"[..]).into(),
        &JsValue::from_str("nor this"),
    );
    let page = |license: JsValue, callback: bool| {
        let o = complete();
        set(&o, "license", license);
        if callback {
            set(&o, "onLicense", Function::new_no_args("").into());
        }
        ConnectOptions::from_js(&o.into())
    };

    let without = ConnectOptions::from_js(&complete().into());
    assert_eq!(
        without.ok().expect("a page with none").login.license_device,
        None
    );
    let login = page(license(16, held.into()), true)
        .ok()
        .expect("read")
        .login;
    let device = login.license_device.clone().expect("a device");
    assert_eq!(
        (device.hardware, device.name.as_str()),
        ([7; 16], "remo-070707")
    );
    assert_eq!(login.licenses.len(), 1);
    assert_eq!(login.licenses[0].as_bytes(), info);

    for (license, callback, said) in [
        (
            license(16, Array::new().into()),
            false,
            "connect: `onLicense` must be a function when `license` is given",
        ),
        (
            license(15, Array::new().into()),
            true,
            "connect: `license.hardware` must be a Uint8Array of 16 bytes",
        ),
        (
            license(16, JsValue::from_str("none")),
            true,
            "connect: `license.held` must be an array",
        ),
        (
            JsValue::from_str("remo"),
            true,
            "connect: `license` must be an object",
        ),
    ] {
        assert_eq!(page(license, callback).err().as_deref(), Some(said));
    }
}

/// The page stores what comes back and reads nothing of it: the new licence
/// in the old one's place, what is no licence dropped.
#[wasm_bindgen_test]
fn the_licences_to_keep_are_cores_to_say() {
    let bytes = |version, license: &[u8]| {
        Uint8Array::from(&license_information(version, b"example.net\0", license)[..])
    };
    let held = Array::of3(
        &bytes(1, b"old").into(),
        &JsValue::from_str("what"),
        &bytes(2, b"other").into(),
    );
    let vecs = |list: &Array| -> Vec<Vec<u8>> {
        list.iter()
            .map(|v| v.unchecked_into::<Uint8Array>().to_vec())
            .collect()
    };
    let (other, new) = (bytes(2, b"other").to_vec(), bytes(1, b"new").to_vec());
    let kept = licenses_kept(&held, &bytes(1, b"new"));
    assert_eq!(vecs(&kept), [other.clone(), new.clone()]);
    let kept = licenses_kept(&kept, &Uint8Array::from(&b"no licence"[..]));
    assert_eq!(vecs(&kept), [other, new]);
}

/// Not an object at all -- `connect()` with nothing, or with a string.
#[wasm_bindgen_test]
fn something_that_is_not_an_object_says_so() {
    for v in [JsValue::UNDEFINED, JsValue::NULL, JsValue::from_str("hi")] {
        assert!(ConnectOptions::from_js(&v).is_err());
    }
}

/// `{ left, top, width, height, primary }` as a JS object, with no `scale`.
fn monitor_object(left: f64, top: f64, width: f64, height: f64, primary: bool) -> Object {
    let o = Object::new();
    let set = |k: &str, v: JsValue| Reflect::set(&o, &JsValue::from_str(k), &v).unwrap();
    set("left", JsValue::from_f64(left));
    set("top", JsValue::from_f64(top));
    set("width", JsValue::from_f64(width));
    set("height", JsValue::from_f64(height));
    set("primary", JsValue::from_bool(primary));
    o
}

fn with_monitors(monitors: &[Object]) -> Object {
    let o = complete();
    let list: js_sys::Array = monitors.iter().collect();
    Reflect::set(&o, &JsValue::from_str("monitors"), &list).unwrap();
    o
}

/// The one optional key: a page with one display gives no layout.
#[wasm_bindgen_test]
fn no_monitors_is_no_layout() {
    let Ok(opts) = ConnectOptions::from_js(&complete().into()) else {
        panic!("a complete object reads");
    };
    assert!(opts.login.monitors.is_none());
}

/// `rejoin` is optional: absent, `null` and `undefined` are a fresh connect,
/// a `Uint8Array` is the token the first login carries, and anything else,
/// or a token no Connection Request can carry, names the key
/// (docs/design/2026-10-21-rejoin-after-a-drop.md).
#[wasm_bindgen_test]
fn rejoin_is_absent_or_a_uint8array_a_connection_request_can_carry() {
    let read = |value: Option<JsValue>| {
        let o = complete();
        if let Some(value) = value {
            Reflect::set(&o, &JsValue::from_str("rejoin"), &value).unwrap();
        }
        ConnectOptions::from_js(&o.into()).map(|opts| opts.login.rejoin.clone())
    };
    assert_eq!(read(None).ok(), Some(None));
    assert_eq!(read(Some(JsValue::NULL)).ok(), Some(None));
    assert_eq!(read(Some(JsValue::UNDEFINED)).ok(), Some(None));
    let token = b"Cookie: msts=4242\r\n";
    let array = js_sys::Uint8Array::from(&token[..]);
    assert_eq!(read(Some(array.into())).ok(), Some(Some(token.to_vec())));

    assert_eq!(
        read(Some(JsValue::from_str("Cookie: msts=1"))).err(),
        Some("connect: `rejoin` must be a Uint8Array".to_string())
    );
    for len in [0u32, 239] {
        let err = read(Some(js_sys::Uint8Array::new_with_length(len).into())).expect_err("refused");
        assert!(
            err.starts_with("connect: `rejoin` must be a Uint8Array of at least one byte"),
            "{err}"
        );
    }
}

/// `signal` is optional: absent, `null` and `undefined` are an attempt the
/// page cannot end before its login settles, an `AbortSignal` is the one it
/// ends it by, and anything else names the key (COR-002,
/// docs/audit/2026-10-30-full-review/).
#[wasm_bindgen_test]
fn signal_is_absent_or_an_abort_signal() {
    let read = |value: Option<JsValue>| {
        let o = complete();
        if let Some(value) = value {
            Reflect::set(&o, &JsValue::from_str("signal"), &value).unwrap();
        }
        ConnectOptions::from_js(&o.into()).map(|opts| opts.cancel.is_some())
    };
    assert_eq!(read(None).ok(), Some(false));
    assert_eq!(read(Some(JsValue::NULL)).ok(), Some(false));
    assert_eq!(read(Some(JsValue::UNDEFINED)).ok(), Some(false));
    // Made in JS: the controller is the page's to make, so the crate has no
    // web-sys feature for it.
    let aborter = js_sys::eval("new AbortController()").unwrap();
    let signal = Reflect::get(&aborter, &JsValue::from_str("signal")).unwrap();
    assert_eq!(read(Some(signal)).ok(), Some(true));
    assert_eq!(
        read(Some(JsValue::from_str("abort"))).err(),
        Some("connect: `signal` must be an AbortSignal".to_string())
    );
}

/// `monitors: null` is no layout too, and it is the page's own call shape:
/// `static/index.html` passes `monitors: sessionLayout`, which it sets to
/// `null` before every `connect`. Were `null` read as a value, every page's
/// connect would fail with "`monitors` must be an array".
#[wasm_bindgen_test]
fn null_monitors_is_no_layout() {
    let o = complete();
    Reflect::set(&o, &JsValue::from_str("monitors"), &JsValue::NULL).unwrap();
    let Ok(opts) = ConnectOptions::from_js(&o.into()) else {
        panic!("`monitors: null` reads");
    };
    assert!(opts.login.monitors.is_none());
    assert!(opts.login.requested_monitors().is_none());
}

#[wasm_bindgen_test]
fn monitors_are_read_entry_for_entry_with_scale_optional() {
    let left = monitor_object(0.0, 0.0, 3200.0, 2000.0, true);
    Reflect::set(
        &left,
        &JsValue::from_str("scale"),
        &JsValue::from_f64(200.0),
    )
    .unwrap();
    // Above and to the left of the primary, so both positions are negative.
    let other = monitor_object(-1280.0, -720.0, 1280.0, 720.0, false);
    let Ok(opts) = ConnectOptions::from_js(&with_monitors(&[left, other]).into()) else {
        panic!("two monitors read");
    };
    assert_eq!(
        opts.login.monitors,
        Some(vec![
            MonitorRequest {
                left: 0,
                top: 0,
                width: 3200,
                height: 2000,
                primary: true,
                scale: 200,
            },
            MonitorRequest {
                left: -1280,
                top: -720,
                width: 1280,
                height: 720,
                primary: false,
                scale: 0,
            },
        ])
    );
}

/// An error in one monitor names the monitor and the key.
#[wasm_bindgen_test]
fn a_bad_monitor_is_named_by_its_place_in_the_array() {
    let good = || monitor_object(0.0, 0.0, 1280.0, 800.0, true);
    assert!(
        ConnectOptions::from_js(&with_monitors(&[good()]).into()).is_ok(),
        "one good monitor reads"
    );

    let missing = monitor_object(1280.0, 0.0, 1280.0, 800.0, false);
    Reflect::delete_property(&missing, &JsValue::from_str("height")).unwrap();
    let err = ConnectOptions::from_js(&with_monitors(&[good(), missing]).into())
        .err()
        .expect("a monitor without a height");
    assert!(err.contains("`monitors[1].height`"), "{err:?}");

    let fractional = monitor_object(0.5, 0.0, 1280.0, 800.0, false);
    let err = ConnectOptions::from_js(&with_monitors(&[good(), fractional]).into())
        .err()
        .expect("half a pixel");
    assert!(err.contains("`monitors[1].left`"), "{err:?}");

    let o = complete();
    Reflect::set(
        &o,
        &JsValue::from_str("monitors"),
        &JsValue::from_str("two"),
    )
    .unwrap();
    let err = ConnectOptions::from_js(&o.into())
        .err()
        .expect("not an array");
    assert!(err.contains("`monitors`"), "{err:?}");

    let o = complete();
    let list = js_sys::Array::of1(&JsValue::from_f64(3.0));
    Reflect::set(&o, &JsValue::from_str("monitors"), &list).unwrap();
    let err = ConnectOptions::from_js(&o.into())
        .err()
        .expect("not an object");
    assert!(err.contains("`monitors[0]`"), "{err:?}");
}

// ---- the controller's request_monitor_layout (item 7) ----------------------

/// Spike 2's window as the page hands it over, what `desk.follow(0)`
/// answered: the laptop's monitor at 200% and the external display above its top.
fn followed() -> js_sys::Array {
    let tab = monitor_object(0.0, 0.0, 2400.0, 1910.0, true);
    Reflect::set(&tab, &JsValue::from_str("scale"), &JsValue::from_f64(200.0)).unwrap();
    let lg = monitor_object(2400.0, -384.0, 3840.0, 1600.0, false);
    Reflect::set(&lg, &JsValue::from_str("scale"), &JsValue::from_f64(0.0)).unwrap();
    [tab, lg].iter().collect()
}

/// The layout is read as `connect()` reads its `monitors`, and queued for
/// the session task as it came.
#[wasm_bindgen_test]
fn request_monitor_layout_reads_the_array_as_connect_reads_monitors() {
    let (controller, mut rx) = input_channel();
    controller
        .request_monitor_layout(&followed().into())
        .expect("a layout");
    assert_eq!(
        rx.try_recv().ok(),
        Some(InputEvent::MonitorLayout {
            monitors: vec![
                MonitorRequest {
                    left: 0,
                    top: 0,
                    width: 2400,
                    height: 1910,
                    primary: true,
                    scale: 200,
                },
                MonitorRequest {
                    left: 2400,
                    top: -384,
                    width: 3840,
                    height: 1600,
                    primary: false,
                    scale: 0,
                },
            ]
        })
    );
}

/// A value that is not a layout's array is a mistake in the page, never a
/// race, so the controller's one method that can throw does, naming the key
/// as `connect()` does, and queues nothing.
#[wasm_bindgen_test]
fn request_monitor_layout_throws_naming_the_key_and_queues_nothing() {
    let without_width = followed();
    Reflect::delete_property(
        without_width.get(0).unchecked_ref::<Object>(),
        &JsValue::from_str("width"),
    )
    .unwrap();
    let text_width = followed();
    Reflect::set(
        &text_width.get(0),
        &JsValue::from_str("width"),
        &JsValue::from_str("2400"),
    )
    .unwrap();
    let half_top = followed();
    Reflect::set(
        &half_top.get(1),
        &JsValue::from_str("top"),
        &JsValue::from_f64(-383.5),
    )
    .unwrap();
    for (value, key) in [
        (without_width.into(), "`monitors[0].width`"),
        (text_width.into(), "`monitors[0].width`"),
        (half_top.into(), "`monitors[1].top`"),
        (
            js_sys::Array::of1(&JsValue::from_f64(3.0)).into(),
            "`monitors[0]`",
        ),
        (JsValue::from_str("two"), "`monitors`"),
        (JsValue::UNDEFINED, "`monitors`"),
        (JsValue::NULL, "`monitors`"),
    ] {
        let (controller, mut rx) = input_channel();
        let err = controller
            .request_monitor_layout(&value)
            .err()
            .and_then(|e| e.as_string())
            .unwrap_or_else(|| panic!("{key}: a message"));
        assert!(
            err.starts_with("RdpController.request_monitor_layout: "),
            "{key}: {err}"
        );
        assert!(err.contains(key), "{key}: {err}");
        assert!(rx.try_recv().is_err(), "{key}: nothing queued");
    }
}

// ---- the controller's clipboard settings -----------------------------------

/// A control-character mode is read as core spells it and queued; anything
/// else throws, naming the argument with core's list, and queues nothing, so
/// only the exact `keep` hands control characters on.
#[wasm_bindgen_test]
fn set_clipboard_controls_reads_cores_spellings_and_throws_for_any_other() {
    for (value, controls) in [
        ("strip", ClipboardControls::Strip),
        ("strip-bidi", ClipboardControls::StripBidi),
        ("keep", ClipboardControls::Keep),
    ] {
        let (controller, mut rx) = input_channel();
        controller.set_clipboard_controls(value).expect("a mode");
        assert_eq!(
            rx.try_recv().ok(),
            Some(InputEvent::ClipboardControls { controls }),
            "{value}"
        );
    }
    for bad in ["KEEP", "strip_bidi", "off", ""] {
        let (controller, mut rx) = input_channel();
        let err = controller
            .set_clipboard_controls(bad)
            .err()
            .and_then(|e| e.as_string())
            .unwrap_or_else(|| panic!("{bad:?}: a message"));
        assert_eq!(
            err,
            "RdpController.set_clipboard_controls: `controls` must be one of strip, \
             strip-bidi or keep",
            "{bad:?}"
        );
        assert!(rx.try_recv().is_err(), "{bad:?}: nothing queued");
    }
}

/// A direction is read as core spells it and queued; anything else throws,
/// naming the argument with core's list, and queues nothing. `off` is not a
/// direction: the channel was settled at login.
#[wasm_bindgen_test]
fn set_clipboard_direction_reads_cores_spellings_and_throws_for_any_other() {
    for (spelling, direction) in [
        ("to-local", ClipboardDirection::ToLocal),
        ("paused", ClipboardDirection::Paused),
    ] {
        let (controller, mut rx) = input_channel();
        controller
            .set_clipboard_direction(spelling)
            .expect("a direction");
        assert_eq!(
            rx.try_recv().ok(),
            Some(InputEvent::ClipboardDirection { direction }),
            "{spelling}"
        );
    }
    for bad in ["off", "Both", "to_remote", "Paused", ""] {
        let (controller, mut rx) = input_channel();
        let err = controller
            .set_clipboard_direction(bad)
            .err()
            .and_then(|e| e.as_string())
            .unwrap_or_else(|| panic!("{bad:?}: a message"));
        assert_eq!(
            err,
            "RdpController.set_clipboard_direction: `direction` must be one of both, \
             to-remote, to-local or paused",
            "{bad:?}"
        );
        assert!(rx.try_recv().is_err(), "{bad:?}: nothing queued");
    }
}

// ---- the controller's offer of files ---------------------------------------

/// A file of `size` bytes as the page's `offerFiles` lists it.
fn file_entry(name: &str, size: f64) -> Object {
    let entry = Object::new();
    let set = |k: &str, v: JsValue| Reflect::set(&entry, &JsValue::from_str(k), &v).unwrap();
    set("path", js_sys::Array::of1(&JsValue::from_str(name)).into());
    set("size", JsValue::from_f64(size));
    set("directory", JsValue::FALSE);
    // 1970-01-01 in 100 ns units since 1601, as the page's `fileTimeOf`
    // writes a file's time.
    set("modified", JsValue::from_f64(116_444_736_000_000_000.0));
    entry
}

/// `share_clipboard_files` answers at once whether its list built an offer,
/// so the page keeps a paste's V back when it built none, rather than let
/// the remote desktop paste its own clipboard (R2-09 in
/// docs/audit/2026-11-06-release-review/). Core's rule decides, not a copy
/// of it: without CB_HUGE_FILE_SUPPORT_ENABLED (MS-RDPECLIP 2.2.2.1.1.1),
/// which this client does not set, 4,294,967,295 bytes is the largest file
/// that crosses, and a list holding one of 2^32 builds no offer. That list
/// is still queued, as none, which the session reports as an empty offer,
/// and nothing the page passes makes the method throw.
#[wasm_bindgen_test]
fn share_clipboard_files_answers_whether_its_list_built_an_offer() {
    let (controller, mut rx) = input_channel();
    let largest: js_sys::Array = [
        file_entry("a.txt", 3.0),
        file_entry("disk.iso", 4_294_967_295.0),
    ]
    .iter()
    .collect();
    assert!(
        controller.share_clipboard_files(&largest.into()),
        "the largest file that crosses"
    );
    match rx.try_recv() {
        Ok(InputEvent::ClipboardFiles { offer: Some(offer) }) => {
            assert_eq!((offer.len(), offer.total_bytes()), (2, 4_294_967_298));
        }
        other => panic!("an offer queued: {other:?}"),
    }
    let too_large: js_sys::Array = [
        file_entry("a.txt", 3.0),
        file_entry("disk.iso", 4_294_967_296.0),
    ]
    .iter()
    .collect();
    for (files, what) in [
        (JsValue::from(too_large), "a file of 2^32 bytes"),
        (JsValue::from_str("a.txt"), "not a list"),
    ] {
        let (controller, mut rx) = input_channel();
        assert!(
            !controller.share_clipboard_files(&files),
            "{what}: no offer"
        );
        assert_eq!(
            rx.try_recv().ok(),
            Some(InputEvent::ClipboardFiles { offer: None }),
            "{what}: queued as none, for the empty offer's report"
        );
    }
}

/// A view of the wasm's memory made before the memory grew holds the old,
/// detached buffer: its length reads 0 and its buffer is no longer the
/// memory's, so the identity check passes it. It is refused as a view of
/// the wasm's memory is, not read as an empty array (audit 2026-10-22,
/// WASM-003): `file_range` would otherwise answer a range request with no
/// bytes as if the file had none. A JavaScript-owned empty array is still
/// an empty array.
#[wasm_bindgen_test]
fn a_view_the_grown_memory_left_detached_is_refused() {
    let held = vec![7u8; 64];
    // A view of the wasm heap, as the page's `ImageData` from the wasm is.
    // SAFETY: `held` outlives every read of the view, which is never
    // written through; the memory growth below detaches the view rather
    // than leaving it over freed bytes, and `held` is dropped only at the
    // end.
    let view = unsafe { js_sys::Uint8Array::view(&held) };
    let copy = view.slice(0, view.length());
    assert_ne!(
        std::arch::wasm32::memory_grow::<0>(16),
        usize::MAX,
        "the memory grew"
    );
    assert_eq!(view.length(), 0, "the heap view is detached");
    let err = remo_wasm::options::js_bytes("test", "bytes", &view.into())
        .expect_err("a detached view is refused");
    assert!(err.contains("detached"), "{err}");
    assert_eq!(
        remo_wasm::options::js_bytes("test", "bytes", &copy.into()),
        Ok(vec![7; 64]),
        "the copy made before is what the page passes"
    );
    assert_eq!(
        remo_wasm::options::js_bytes(
            "test",
            "bytes",
            &js_sys::Uint8Array::new_with_length(0).into()
        ),
        Ok(Vec::new()),
        "an empty array of the page's own"
    );
    drop(held);
}
