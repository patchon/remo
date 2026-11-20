//! Browser tests for `deliver.rs`: the one `js_sys::Function` call per event,
//! and the `web_sys::ImageData` the two pixel callbacks build on a view of the
//! wasm heap.
//!
//! These cannot run natively -- there is no JS to call into -- so they are a
//! `wasm-bindgen-test` suite run by `wasm-pack test`, not by `cargo test`.
//! The command is in the crate's module docs, under "Browser tests".
#![cfg(target_arch = "wasm32")]

use js_sys::{Array, Function, Reflect};
use remo_core::bitmap::Bitmap;
use remo_core::display::monitors::{DesktopPart, PictureClip};
use remo_core::protocol::rdpsnd::{AudioCodec, AudioFormat};
use remo_core::{
    ClipboardBytes, ClipboardImage, ClipboardText, H264NalEvent, NotCopied, PointerEvent,
};
use remo_wasm::deliver::{
    deliver_audio, deliver_bitmap, deliver_clipboard, deliver_h264, deliver_picture_read,
    deliver_picture_step, deliver_pointer, deliver_resize, notify_closed, notify_status,
};
use remo_wasm::events::{ClipboardReport, EndKind, EndStatus};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::ImageData;

wasm_bindgen_test_configure!(run_in_browser);

/// A JS function that appends its arguments to `globalThis.<slot>`. Each test
/// uses a slot of its own, so nothing has to be reset between them.
fn recorder(slot: &str) -> Function {
    Function::new_no_args(&format!(
        "globalThis.{slot} = globalThis.{slot} || [];
         globalThis.{slot}.push(Array.prototype.slice.call(arguments));"
    ))
}

/// The calls `recorder(slot)` has recorded, one `Array` of arguments each.
fn calls(slot: &str) -> Array {
    Reflect::get(&js_sys::global(), &JsValue::from_str(slot))
        .ok()
        .and_then(|value| value.dyn_into::<Array>().ok())
        .unwrap_or_default()
}

/// The arguments of call `n`.
fn args(slot: &str, n: u32) -> Array {
    calls(slot)
        .get(n)
        .dyn_into::<Array>()
        .expect("every recorded call is an argument array")
}

fn bgra_bitmap(left: i32, top: i32, width: i32, height: i32, data: Vec<u8>) -> Bitmap {
    Bitmap {
        dest_left: left,
        dest_top: top,
        dest_right: left + width,
        dest_bottom: top + height,
        width,
        height,
        bits_per_pixel: 32,
        data,
    }
}

#[wasm_bindgen_test]
fn a_status_change_reaches_the_page_as_state_and_detail() {
    let cb = recorder("d_status");
    notify_status(&cb, "connected", "");
    notify_status(&cb, "closed", "login failed");

    assert_eq!(calls("d_status").length(), 2);
    let first = args("d_status", 0);
    assert_eq!(first.get(0).as_string().as_deref(), Some("connected"));
    assert_eq!(first.get(1).as_string().as_deref(), Some(""));
    let second = args("d_status", 1);
    assert_eq!(second.get(0).as_string().as_deref(), Some("closed"));
    assert_eq!(second.get(1).as_string().as_deref(), Some("login failed"));
}

/// D-7: a session's end reaches the page as `("closed", text, status)`,
/// the status an object of the kind, the code (or null) and the reason.
#[wasm_bindgen_test]
fn a_closed_status_carries_the_ends_kind_code_and_reason() {
    let cb = recorder("d_closed");
    let text = "RDP event error: IO: websocket closed with code 1006 (abnormal closure)";
    notify_closed(
        &cb,
        text,
        &EndStatus {
            kind: EndKind::Lost,
            code: Some(1006),
            reason: String::new(),
        },
    );
    notify_closed(&cb, "", &EndStatus::user());

    assert_eq!(calls("d_closed").length(), 2);
    let first = args("d_closed", 0);
    assert_eq!(first.get(0).as_string().as_deref(), Some("closed"));
    assert_eq!(first.get(1).as_string().as_deref(), Some(text));
    let status = first.get(2);
    let field = |name: &str| Reflect::get(&status, &JsValue::from_str(name)).unwrap();
    assert_eq!(field("kind").as_string().as_deref(), Some("lost"));
    assert_eq!(field("code").as_f64(), Some(1006.0));
    assert_eq!(field("reason").as_string().as_deref(), Some(""));
    let user = args("d_closed", 1).get(2);
    let field = |name: &str| Reflect::get(&user, &JsValue::from_str(name)).unwrap();
    assert_eq!(field("kind").as_string().as_deref(), Some("user"));
    assert!(field("code").is_null());
}

#[wasm_bindgen_test]
fn a_resize_reaches_the_page_as_its_size_and_each_monitors_part() {
    let cb = recorder("d_resize");
    let parts = [
        Some(DesktopPart {
            origin: (1280, 0),
            size: (1920, 1080),
        }),
        None,
    ];
    deliver_resize(&cb, 3200, 1080, &parts);

    let a = args("d_resize", 0);
    assert_eq!(a.get(0).as_f64(), Some(3200.0));
    assert_eq!(a.get(1).as_f64(), Some(1080.0));
    let parts: Array = a.get(2).dyn_into().expect("the third argument is an array");
    assert_eq!(parts.length(), 2, "one entry per monitor asked for");
    let first = parts.get(0);
    assert_eq!(key(&first, "x").as_f64(), Some(1280.0));
    assert_eq!(key(&first, "y").as_f64(), Some(0.0));
    assert_eq!(key(&first, "width").as_f64(), Some(1920.0));
    assert_eq!(key(&first, "height").as_f64(), Some(1080.0));
    assert!(parts.get(1).is_null(), "a monitor the server did not serve");

    // No layout asked for and none served: an empty array, not undefined.
    deliver_resize(&cb, 1280, 800, &[]);
    let parts: Array = args("d_resize", 1).get(2).dyn_into().expect("an array");
    assert_eq!(parts.length(), 0);
}

#[wasm_bindgen_test]
fn a_bitmap_reaches_the_page_as_an_image_at_its_destination() {
    let cb = recorder("d_bitmap");
    // One row of two BGRA pixels, so the RGBA the page receives is the
    // channel-swapped pair.
    let bmp = bgra_bitmap(
        12,
        34,
        2,
        1,
        vec![0x01, 0x02, 0x03, 0xff, 0x04, 0x05, 0x06, 0xff],
    );
    deliver_bitmap(&cb, &bmp);

    let a = args("d_bitmap", 0);
    assert_eq!(a.get(0).as_f64(), Some(12.0));
    assert_eq!(a.get(1).as_f64(), Some(34.0));
    let image: ImageData = a
        .get(2)
        .dyn_into()
        .expect("the third argument is ImageData");
    assert_eq!((image.width(), image.height()), (2, 1));
    // The pixels were copied into JS before the call returned (WASM-04): a
    // view that had gone stale would not still read back as the source.
    assert_eq!(
        image.data().0,
        vec![0x03, 0x02, 0x01, 0xff, 0x06, 0x05, 0x04, 0xff]
    );
}

#[wasm_bindgen_test]
fn an_empty_bitmap_is_dropped_rather_than_handed_to_the_page() {
    let cb = recorder("d_bitmap_empty");
    deliver_bitmap(&cb, &bgra_bitmap(0, 0, 0, 4, Vec::new()));
    deliver_bitmap(&cb, &bgra_bitmap(0, 0, 4, 0, Vec::new()));
    // A negative width is what `bitmap_args` reports as zero.
    deliver_bitmap(&cb, &bgra_bitmap(0, 0, -4, 4, Vec::new()));

    assert_eq!(calls("d_bitmap_empty").length(), 0);
}

/// `key` of the object `value`.
fn key(value: &JsValue, key: &str) -> JsValue {
    Reflect::get(value, &JsValue::from_str(key)).expect("a readable property")
}

#[wasm_bindgen_test]
fn an_h264_frame_reaches_the_page_as_one_object_length_delimited() {
    let cb = recorder("d_h264");
    // Two Annex B NAL units, which the rewrite turns into two length-prefixed
    // ones (WASM-07).
    let mut nal = H264NalEvent::new(vec![0, 0, 0, 1, 0x67, 0xaa, 0, 0, 1, 0x68, 0xbb]);
    (nal.frame_id, nal.dest_left, nal.dest_top, nal.is_key) = (41, 8, 16, true);
    (nal.surface_id, nal.visible_width, nal.visible_height) = (3, 1800, 2098);
    let clip = PictureClip {
        part: Some(1),
        area: DesktopPart {
            origin: (8, 16),
            size: (1792, 1080),
        },
    };
    deliver_h264(&cb, nal, Some(clip));

    let a = args("d_h264", 0);
    assert_eq!(a.length(), 1, "one object, not positional arguments");
    let chunk = a.get(0);
    assert_eq!(key(&chunk, "x").as_f64(), Some(8.0));
    assert_eq!(key(&chunk, "y").as_f64(), Some(16.0));
    assert_eq!(key(&chunk, "isKey").as_bool(), Some(true));
    let avcc = js_sys::Uint8Array::new(&key(&chunk, "data")).to_vec();
    assert_eq!(
        avcc,
        vec![0, 0, 0, 2, 0x67, 0xaa, 0, 0, 0, 2, 0x68, 0xbb],
        "each NAL unit is preceded by its own big-endian length"
    );
    // What the page hands back through RdpController.frame_decoded.
    assert_eq!(key(&chunk, "frameId").as_f64(), Some(41.0));
    assert_eq!(key(&chunk, "surfaceId").as_f64(), Some(3.0));
    assert_eq!(key(&chunk, "visibleWidth").as_f64(), Some(1800.0));
    assert_eq!(key(&chunk, "visibleHeight").as_f64(), Some(2098.0));
    // Where the picture is painted: its part, and what of it, under the
    // keys `onResize` gives a part.
    assert_eq!(key(&chunk, "part").as_f64(), Some(1.0));
    let painted = key(&chunk, "clip");
    assert_eq!(key(&painted, "x").as_f64(), Some(8.0));
    assert_eq!(key(&painted, "y").as_f64(), Some(16.0));
    assert_eq!(key(&painted, "width").as_f64(), Some(1792.0));
    assert_eq!(key(&painted, "height").as_f64(), Some(1080.0));
    assert_eq!(
        js_sys::Object::keys(chunk.unchecked_ref::<js_sys::Object>()).length(),
        10,
        "nothing but the ten keys the page reads"
    );
}

/// A picture the page keeps for core carries `kept`, its ticket, and its
/// `rects` as any picture does; a step and a read reach `onPicture` as one
/// object each, saying what they are.
#[wasm_bindgen_test]
fn a_kept_h264_frame_names_its_ticket_and_its_steps_and_reads_reach_on_picture() {
    let cb = recorder("d_h264_kept");
    let mut nal = H264NalEvent::new(vec![0, 0, 0, 1, 0x65, 0x88]);
    (nal.visible_width, nal.visible_height) = (1280, 800);
    nal.regions = Some(vec![remo_core::PictureRegion {
        left: 216,
        top: 130,
        right: 1064,
        bottom: 610,
    }]);
    nal.kept = Some(9);
    let clip = PictureClip {
        part: Some(0),
        area: DesktopPart {
            origin: (0, 0),
            size: (1280, 800),
        },
    };
    deliver_h264(&cb, nal, Some(clip));
    let chunk = args("d_h264_kept", 0).get(0);
    assert_eq!(key(&chunk, "kept").as_f64(), Some(9.0));
    let rects = js_sys::Array::from(&key(&chunk, "rects"));
    assert_eq!(rects.length(), 1, "painted at its show");
    assert_eq!(
        js_sys::Object::keys(chunk.unchecked_ref::<js_sys::Object>()).length(),
        12,
        "the ten keys of every chunk, its rects and its ticket"
    );

    let cb = recorder("d_picture");
    deliver_picture_step(&cb, remo_core::PictureStep::Show(9));
    deliver_picture_step(&cb, remo_core::PictureStep::Release(8));
    deliver_picture_read(
        &cb,
        &remo_core::Readback {
            ticket: 9,
            left: 216,
            top: 130,
            width: 848,
            height: 480,
        },
    );
    let show = args("d_picture", 0).get(0);
    assert_eq!(key(&show, "kind").as_string().as_deref(), Some("show"));
    assert_eq!(key(&show, "ticket").as_f64(), Some(9.0));
    let release = args("d_picture", 1).get(0);
    assert_eq!(
        key(&release, "kind").as_string().as_deref(),
        Some("release")
    );
    assert_eq!(key(&release, "ticket").as_f64(), Some(8.0));
    let read = args("d_picture", 2).get(0);
    assert_eq!(key(&read, "kind").as_string().as_deref(), Some("read"));
    assert_eq!(key(&read, "ticket").as_f64(), Some(9.0));
    assert_eq!(key(&read, "x").as_f64(), Some(216.0));
    assert_eq!(key(&read, "y").as_f64(), Some(130.0));
    assert_eq!(key(&read, "width").as_f64(), Some(848.0));
    assert_eq!(key(&read, "height").as_f64(), Some(480.0));
}

/// A picture no part holds has `part: null` and is still painted; one with
/// nothing to paint has `clip: null` as well, which the page draws nowhere.
#[wasm_bindgen_test]
fn an_h264_frame_with_no_part_or_nothing_to_paint_carries_nulls() {
    let cb = recorder("d_h264_nulls");
    let nal = |x| {
        let mut nal = H264NalEvent::new(vec![0, 0, 0, 1, 0x65, 0x88]);
        (nal.dest_left, nal.visible_width, nal.visible_height) = (x, 64, 64);
        nal
    };
    let no_part = PictureClip {
        part: None,
        area: DesktopPart {
            origin: (30, 0),
            size: (64, 64),
        },
    };
    deliver_h264(&cb, nal(30), Some(no_part));
    deliver_h264(&cb, nal(5000), None);

    let first = args("d_h264_nulls", 0).get(0);
    assert!(key(&first, "part").is_null(), "no part");
    assert_eq!(key(&key(&first, "clip"), "width").as_f64(), Some(64.0));
    let second = args("d_h264_nulls", 1).get(0);
    assert!(key(&second, "part").is_null());
    assert!(key(&second, "clip").is_null(), "nothing to paint");
}

/// A remote copy's text reaches `onClipboard` as one object, `{ kind:
/// 'text', text }`, the text a JS string exactly as core delivered it.
#[wasm_bindgen_test]
fn a_remote_text_reaches_the_page_as_its_kind_and_its_text() {
    let cb = recorder("d_clip_text");
    let text = "line 1\nåäö 😀\tend";
    deliver_clipboard(
        &cb,
        &ClipboardReport::Text(ClipboardText::from(text.to_string())),
    );

    let a = args("d_clip_text", 0);
    assert_eq!(a.length(), 1, "one object");
    let event = a.get(0);
    assert_eq!(key(&event, "kind").as_string().as_deref(), Some("text"));
    assert_eq!(key(&event, "text").as_string().as_deref(), Some(text));
    assert_eq!(
        js_sys::Object::keys(event.unchecked_ref::<js_sys::Object>()).length(),
        2,
        "nothing but the kind and the text"
    );
}

/// The wasm's memory buffer, which a view of wasm memory would share and a
/// copy does not.
fn wasm_buffer() -> JsValue {
    Reflect::get(&wasm_bindgen::memory(), &JsValue::from_str("buffer"))
        .expect("WebAssembly.Memory has a buffer")
}

/// A remote copy's PNG reaches `onClipboard` as `{ kind: 'image', format:
/// 'png', bytes, width, height, png }`, `png` a `Uint8Array` of its bytes on
/// the JS heap, never a view of wasm memory that a later call into the wasm
/// could detach (D6 of docs/design/2026-10-17-clipboard-images.md).
#[wasm_bindgen_test]
fn a_remote_png_reaches_the_page_as_a_fresh_uint8array() {
    let cb = recorder("d_clip_png");
    let bytes = vec![0x89, b'P', b'N', b'G', 1, 2, 3];
    deliver_clipboard(
        &cb,
        &ClipboardReport::Image(ClipboardImage::Png {
            width: 48,
            height: 32,
            png: ClipboardBytes::from(bytes.clone()),
        }),
    );
    let event = args("d_clip_png", 0).get(0);
    assert_eq!(key(&event, "kind").as_string().as_deref(), Some("image"));
    assert_eq!(key(&event, "format").as_string().as_deref(), Some("png"));
    assert_eq!(key(&event, "bytes").as_f64(), Some(7.0));
    assert_eq!(key(&event, "width").as_f64(), Some(48.0));
    assert_eq!(key(&event, "height").as_f64(), Some(32.0));
    let png = key(&event, "png")
        .dyn_into::<js_sys::Uint8Array>()
        .expect("png is a Uint8Array");
    assert_eq!(png.to_vec(), bytes);
    assert!(
        !js_sys::Object::is(&png.buffer(), &wasm_buffer()),
        "a copy, not a view of wasm memory"
    );
    assert!(key(&event, "rgba").is_undefined());
}

/// A remote copy's JPEG or GIF reaches `onClipboard` as the PNG does, under
/// `jpeg` or `gif`, a fresh `Uint8Array` of the bytes as they came, for the
/// page to decode (docs/design/2026-10-25-clipboard-image-formats.md, 2).
#[wasm_bindgen_test]
fn a_remote_jpeg_or_gif_reaches_the_page_as_a_fresh_uint8array() {
    for (name, image, key_name) in [
        (
            "d_clip_jpeg",
            ClipboardImage::Jpeg {
                width: 640,
                height: 480,
                jpeg: ClipboardBytes::from(vec![0xFF, 0xD8, 9, 8, 7]),
            },
            "jpeg",
        ),
        (
            "d_clip_gif",
            ClipboardImage::Gif {
                width: 320,
                height: 200,
                gif: ClipboardBytes::from(b"GIF89a".to_vec()),
            },
            "gif",
        ),
    ] {
        let cb = recorder(name);
        let bytes = image.bytes().as_slice().to_vec();
        deliver_clipboard(&cb, &ClipboardReport::Image(image));
        let event = args(name, 0).get(0);
        assert_eq!(key(&event, "format").as_string().as_deref(), Some(key_name));
        let data = key(&event, key_name)
            .dyn_into::<js_sys::Uint8Array>()
            .expect("the bytes are a Uint8Array");
        assert_eq!(data.to_vec(), bytes);
        assert!(
            !js_sys::Object::is(&data.buffer(), &wasm_buffer()),
            "a copy, not a view of wasm memory"
        );
        assert!(key(&event, "png").is_undefined());
        assert!(key(&event, "rgba").is_undefined());
    }
}

/// A remote copy's DIB, decoded by core, reaches `onClipboard` as `{ kind:
/// 'image', format: 'rgba', bytes, width, height, rgba }`, `rgba` a
/// `Uint8ClampedArray` on the JS heap, ready for `new ImageData`.
#[wasm_bindgen_test]
fn remote_pixels_reach_the_page_as_a_fresh_uint8clampedarray() {
    let cb = recorder("d_clip_rgba");
    let pixels = vec![1, 2, 3, 255, 4, 5, 6, 255];
    deliver_clipboard(
        &cb,
        &ClipboardReport::Image(ClipboardImage::Rgba {
            width: 2,
            height: 1,
            pixels: ClipboardBytes::from(pixels.clone()),
        }),
    );
    let event = args("d_clip_rgba", 0).get(0);
    assert_eq!(key(&event, "format").as_string().as_deref(), Some("rgba"));
    assert_eq!(key(&event, "width").as_f64(), Some(2.0));
    assert_eq!(key(&event, "height").as_f64(), Some(1.0));
    let rgba = key(&event, "rgba")
        .dyn_into::<js_sys::Uint8ClampedArray>()
        .expect("rgba is a Uint8ClampedArray");
    assert_eq!(rgba.to_vec(), pixels);
    assert!(
        !js_sys::Object::is(&rgba.buffer(), &wasm_buffer()),
        "a copy, not a view of wasm memory"
    );
    assert!(key(&event, "png").is_undefined());
}

/// Whether a login that asked for the clipboard got its channel reaches
/// `onClipboard` as one object, `{ kind: 'channel', open }`, `open` a JS
/// boolean.
#[wasm_bindgen_test]
fn a_logins_clipboard_channel_reaches_the_page_as_its_kind_and_a_boolean() {
    let cb = recorder("d_clip_channel");
    deliver_clipboard(&cb, &ClipboardReport::Channel { open: true });
    deliver_clipboard(&cb, &ClipboardReport::Channel { open: false });
    for (i, open) in [(0, true), (1, false)] {
        let a = args("d_clip_channel", i);
        assert_eq!(a.length(), 1, "one object");
        let event = a.get(0);
        assert_eq!(key(&event, "kind").as_string().as_deref(), Some("channel"));
        assert_eq!(key(&event, "open").as_bool(), Some(open));
        assert_eq!(
            js_sys::Object::keys(event.unchecked_ref::<js_sys::Object>()).length(),
            2,
            "nothing but the kind and whether it is open"
        );
    }
}

/// What a server list holds reaches `onClipboard` as `{ kind:
/// 'remote-copy', text, image, files, other, intent }` and the server's answer to
/// an offer as `{ kind: 'offer-answered', ok }`, each value a JS boolean
/// and no other key, `text` no string
/// (docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 3).
#[wasm_bindgen_test]
fn a_remote_list_and_an_offers_answer_reach_the_page_as_kinds_and_booleans() {
    let cb = recorder("d_clip_list");
    deliver_clipboard(
        &cb,
        &ClipboardReport::RemoteList {
            text: true,
            image: false,
            files: true,
            other: false,
            intent: true,
        },
    );
    deliver_clipboard(&cb, &ClipboardReport::OfferAnswered { ok: false });
    let count =
        |event: &JsValue| js_sys::Object::keys(event.unchecked_ref::<js_sys::Object>()).length();

    let listed = args("d_clip_list", 0).get(0);
    assert_eq!(
        key(&listed, "kind").as_string().as_deref(),
        Some("remote-copy")
    );
    for (name, value) in [
        ("text", true),
        ("image", false),
        ("files", true),
        ("other", false),
        ("intent", true),
    ] {
        assert_eq!(key(&listed, name).as_bool(), Some(value), "{name}");
    }
    assert_eq!(
        count(&listed),
        6,
        "the kind, the four kinds of format and the intent"
    );

    let answered = args("d_clip_list", 1).get(0);
    assert_eq!(
        key(&answered, "kind").as_string().as_deref(),
        Some("offer-answered")
    );
    assert_eq!(key(&answered, "ok").as_bool(), Some(false));
    assert_eq!(count(&answered), 2, "the kind and the answer");
}

/// A copy that did not arrive as text reaches `onClipboard` with its reason
/// and a size, `{ kind: 'not-copied', reason, bytes }`.
#[wasm_bindgen_test]
fn a_copy_not_made_reaches_the_page_as_its_reason_and_size() {
    let cb = recorder("d_clip_not");
    deliver_clipboard(
        &cb,
        &ClipboardReport::NotCopied(NotCopied::TooLarge { bytes: 1_600_002 }),
    );
    deliver_clipboard(&cb, &ClipboardReport::NotCopied(NotCopied::Failed));

    let too_large = args("d_clip_not", 0).get(0);
    assert_eq!(
        key(&too_large, "kind").as_string().as_deref(),
        Some("not-copied")
    );
    assert_eq!(
        key(&too_large, "reason").as_string().as_deref(),
        Some("too-large")
    );
    assert_eq!(key(&too_large, "bytes").as_f64(), Some(1_600_002.0));
    assert!(key(&too_large, "text").is_undefined());
    let failed = args("d_clip_not", 1).get(0);
    assert_eq!(
        key(&failed, "reason").as_string().as_deref(),
        Some("failed")
    );
    assert_eq!(key(&failed, "bytes").as_f64(), Some(0.0));
}

#[wasm_bindgen_test]
fn audio_reaches_the_page_with_its_format_and_pcm() {
    let cb = recorder("d_audio");
    let format = AudioFormat {
        channels: 2,
        sample_rate: 44100,
        bits_per_sample: 16,
        codec: AudioCodec::Pcm,
    };
    deliver_audio(&cb, &format, &[1, 2, 3, 4]);

    let a = args("d_audio", 0);
    assert_eq!(a.get(0).as_f64(), Some(44100.0));
    assert_eq!(a.get(1).as_f64(), Some(2.0));
    assert_eq!(a.get(2).as_f64(), Some(16.0));
    assert_eq!(
        js_sys::Uint8Array::new(&a.get(3)).to_vec(),
        vec![1, 2, 3, 4]
    );
    // The codec is the fifth argument, after the data, so a page whose
    // onAudio takes four still binds the data and plays PCM.
    assert_eq!(a.get(4).as_string().as_deref(), Some("pcm"));
}

#[wasm_bindgen_test]
fn an_opus_block_reaches_the_page_as_opus() {
    let cb = recorder("d_audio_opus");
    let format = AudioFormat {
        channels: 2,
        sample_rate: 48000,
        bits_per_sample: 16,
        codec: AudioCodec::Opus,
    };
    deliver_audio(&cb, &format, &[0x4f, 1, 2, 3]);

    let a = args("d_audio_opus", 0);
    assert_eq!(a.get(0).as_f64(), Some(48000.0));
    assert_eq!(
        js_sys::Uint8Array::new(&a.get(3)).to_vec(),
        vec![0x4f, 1, 2, 3],
        "the Opus packet passes through untouched"
    );
    assert_eq!(a.get(4).as_string().as_deref(), Some("opus"));
}

#[wasm_bindgen_test]
fn a_hidden_pointer_calls_only_the_hide_callback() {
    let (hide, cached, update) = (
        recorder("d_ptr_hide_h"),
        recorder("d_ptr_hide_c"),
        recorder("d_ptr_hide_u"),
    );
    deliver_pointer(&hide, &cached, &update, &PointerEvent::Hide);

    assert_eq!(calls("d_ptr_hide_h").length(), 1);
    assert_eq!(args("d_ptr_hide_h", 0).length(), 0);
    assert_eq!(calls("d_ptr_hide_c").length(), 0);
    assert_eq!(calls("d_ptr_hide_u").length(), 0);
}

#[wasm_bindgen_test]
fn a_cached_pointer_calls_only_the_cached_callback_with_its_index() {
    let (hide, cached, update) = (
        recorder("d_ptr_cache_h"),
        recorder("d_ptr_cache_c"),
        recorder("d_ptr_cache_u"),
    );
    deliver_pointer(&hide, &cached, &update, &PointerEvent::Cached(7));

    assert_eq!(calls("d_ptr_cache_h").length(), 0);
    assert_eq!(args("d_ptr_cache_c", 0).get(0).as_f64(), Some(7.0));
    assert_eq!(calls("d_ptr_cache_u").length(), 0);
}

#[wasm_bindgen_test]
fn a_pointer_update_reaches_the_page_as_an_image_with_its_hotspot() {
    let (hide, cached, update) = (
        recorder("d_ptr_up_h"),
        recorder("d_ptr_up_c"),
        recorder("d_ptr_up_u"),
    );
    deliver_pointer(
        &hide,
        &cached,
        &update,
        &PointerEvent::Update {
            idx: 3,
            xor_bpp: 32,
            hot_x: 1,
            hot_y: 2,
            width: 1,
            height: 1,
            // One AND-mask row, padded to a 16-bit boundary.
            and_mask: vec![0x00, 0x00],
            xor_data: vec![0x10, 0x20, 0x30, 0xff],
        },
    );

    assert_eq!(calls("d_ptr_up_h").length(), 0);
    assert_eq!(calls("d_ptr_up_c").length(), 0);
    let a = args("d_ptr_up_u", 0);
    assert_eq!(a.get(0).as_f64(), Some(3.0));
    assert_eq!(a.get(1).as_f64(), Some(1.0));
    assert_eq!(a.get(2).as_f64(), Some(2.0));
    let image: ImageData = a
        .get(3)
        .dyn_into()
        .expect("the fourth argument is ImageData");
    assert_eq!((image.width(), image.height()), (1, 1));
    assert_eq!(image.data().0, vec![0x30, 0x20, 0x10, 0xff]);
}

#[wasm_bindgen_test]
fn a_pointer_update_core_will_not_convert_leaves_the_cursor_alone() {
    let (hide, cached, update) = (
        recorder("d_ptr_bad_h"),
        recorder("d_ptr_bad_c"),
        recorder("d_ptr_bad_u"),
    );
    // 16 is not one of the depths `PointerEvent::to_rgba` decodes, so it
    // returns None and the page keeps the cursor it has (WASM-15).
    deliver_pointer(
        &hide,
        &cached,
        &update,
        &PointerEvent::Update {
            idx: 0,
            xor_bpp: 16,
            hot_x: 0,
            hot_y: 0,
            width: 1,
            height: 1,
            and_mask: vec![0x00, 0x00],
            xor_data: vec![0x00, 0x00],
        },
    );

    assert_eq!(calls("d_ptr_bad_h").length(), 0);
    assert_eq!(calls("d_ptr_bad_c").length(), 0);
    assert_eq!(calls("d_ptr_bad_u").length(), 0);
}
