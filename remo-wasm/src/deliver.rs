//! The JS side of event delivery: one `js_sys::Function` call per event, with
//! payloads copied into fresh `Uint8Array`s. Runs only in the browser.

use crate::avc::annexb_to_avcc;
use crate::events::EndStatus;
use crate::events::{
    audio_args, audio_codec_str, bitmap_args, clip_fields, clipboard_fields, h264_fields,
    kept_field, part_fields, picture_read_fields, picture_rects, picture_step_fields,
    ClipboardReport, JsScalar,
};
use js_sys::{Array, Object, Reflect, Uint8Array, Uint8ClampedArray};
use remo_core::bitmap::Bitmap;
use remo_core::display::monitors::{DesktopPart, PictureClip};
use remo_core::protocol::rdpsnd::AudioFormat;
use remo_core::{ClipboardImage, H264NalEvent, PictureStep, PointerEvent, Readback};
use wasm_bindgen::prelude::*;
use wasm_bindgen::Clamped;
use web_sys::ImageData;

/// `onStatus(state, detail)`: `("connected", "")`, `("redirecting", host)`,
/// `("stage", name)`, `("audio", "agreed")` or `("audio", "none")`
/// ([`audio_status`](crate::events::audio_status)), or `("closed", reason)`.
/// A `reason` that is empty means the page's own `free()` ended the session,
/// so the page can tell a user disconnect from a failure without a second
/// channel.
///
/// `("closed", ..)` is the last thing the task does before it returns, so
/// the page may free the controller from inside that call; the others come
/// from a task that is still running.
pub fn notify_status(cb: &js_sys::Function, state: &str, detail: &str) {
    let _ = cb.call2(
        &JsValue::NULL,
        &JsValue::from_str(state),
        &JsValue::from_str(detail),
    );
}

/// `onStatus("closed", text, status)`: the end's text as `("closed",
/// reason)` carried it, and beside it `{ kind, code, reason }` (D-7,
/// docs/audit/2026-10-30-full-review/): `kind` one of `user`, `server`,
/// `lost`, `proxy` or `failed` ([`EndKind`](crate::events::EndKind)); `code`
/// the Close frame's code, the server's errorInfo, or `null`; `reason` the
/// Close frame's or the server's words, or `""`. The page reads its reconnect
/// rule from the kind where it read the text, and the text stays for the
/// card and for a page from before the object.
pub fn notify_closed(cb: &js_sys::Function, text: &str, status: &EndStatus) {
    let object = Object::new();
    set(&object, "kind", &JsValue::from_str(status.kind.name()));
    set(
        &object,
        "code",
        &status
            .code
            .map_or(JsValue::NULL, |code| JsValue::from_f64(f64::from(code))),
    );
    set(&object, "reason", &JsValue::from_str(&status.reason));
    let _ = cb.call3(
        &JsValue::NULL,
        &JsValue::from_str("closed"),
        &JsValue::from_str(text),
        &object,
    );
}

/// `onResize(width, height, parts)`: the new desktop size, before the frames
/// drawn at that size arrive, and each monitor's part of it: an array of
/// `{ x, y, width, height }` ([`part_fields`]), with `null` for a requested
/// monitor the server gave none ([`resize_parts`](crate::events::resize_parts)
/// says which entries there are).
pub fn deliver_resize(
    callback: &js_sys::Function,
    width: u16,
    height: u16,
    parts: &[Option<DesktopPart>],
) {
    let _ = callback.call3(
        &JsValue::NULL,
        &JsValue::from(u32::from(width)),
        &JsValue::from(u32::from(height)),
        &part_array(parts),
    );
}

/// `parts` as the page reads them: an array of `{ x, y, width, height }`
/// ([`part_fields`]), `null` for a monitor the server gave none. One shape
/// for `onResize`'s third argument and `layout_desktop`'s `parts`, since the
/// page holds the one against the other.
pub(crate) fn part_array(parts: &[Option<DesktopPart>]) -> Array {
    parts
        .iter()
        .map(|part| match part {
            Some(part) => JsValue::from(object(&part_fields(part))),
            None => JsValue::NULL,
        })
        .collect()
}

/// `onBitmap(left, top, image)`: one update, already in the canvas'
/// own format. The conversion is core's (`Bitmap::to_rgba`), and the
/// `ImageData` is built on a clamped view of the wasm heap, so the pixels
/// are copied once, by `putImageData`. The page must therefore use the
/// image before it returns, which it does: a view into linear memory is
/// only valid until the next allocation on this side (WASM-04).
pub fn deliver_bitmap(callback: &js_sys::Function, bmp: &Bitmap) {
    let (left, top, width, height) = bitmap_args(bmp);
    if width == 0 || height == 0 {
        return;
    }
    let rgba = bmp.to_rgba();
    // Empty when the update's data does not cover its size or its depth is
    // not one core converts: nothing to paint (BR-1).
    if rgba.is_empty() {
        return;
    }
    // Fails only if the browser refuses the size; the update is then lost,
    // which is a late repaint rather than a dead session.
    let image = match ImageData::new_with_u8_clamped_array_and_sh(Clamped(&rgba), width, height) {
        Ok(image) => image,
        Err(e) => {
            log::warn!("dropping a {width}x{height} bitmap update the browser refused: {e:?}");
            return;
        }
    };
    let _ = callback.call3(
        &JsValue::NULL,
        &JsValue::from(left),
        &JsValue::from(top),
        &image.into(),
    );
}

/// A fresh JS object with `fields` as its own properties. The crate's one
/// way to build an object for the page: the `Desk` class builds its answers
/// with it too.
pub(crate) fn object(fields: &[(&str, JsScalar)]) -> Object {
    let obj = Object::new();
    for &(key, value) in fields {
        set(&obj, key, &scalar(value));
    }
    obj
}

/// One [`JsScalar`] as the JS value it names.
fn scalar(value: JsScalar) -> JsValue {
    match value {
        JsScalar::Number(n) => JsValue::from_f64(n),
        JsScalar::Bool(b) => JsValue::from_bool(b),
        JsScalar::Text(s) => JsValue::from_str(s),
        JsScalar::Null => JsValue::NULL,
    }
}

/// `onClipboard(event)`: one object per report, its keys
/// [`clipboard_fields`]', and for a remote text its `text` as well, a JS
/// string the page owns. The one place clipboard content crosses to the
/// page, and it crosses as a value and never into a log line.
///
/// A remote image's bytes go as a fresh `Uint8Array` (`png`, `jpeg` or
/// `gif`) or `Uint8ClampedArray` (`rgba`) on the JS heap, copies and never views of
/// wasm memory, which a later call into the wasm can grow and detach
/// (CLAUDE.md, "An `ImageData` the wasm hands the page is a view of wasm
/// memory"; D6 of docs/design/2026-10-17-clipboard-images.md).
pub fn deliver_clipboard(callback: &js_sys::Function, report: &ClipboardReport) {
    let event = object(&clipboard_fields(report));
    match report {
        ClipboardReport::Text(text) => set(&event, "text", &JsValue::from_str(text.as_str())),
        ClipboardReport::Image(ClipboardImage::Png { png, .. }) => {
            set(&event, "png", &Uint8Array::from(png.as_slice()).into());
        }
        ClipboardReport::Image(ClipboardImage::Rgba { pixels, .. }) => {
            set(
                &event,
                "rgba",
                &Uint8ClampedArray::from(pixels.as_slice()).into(),
            );
        }
        // As the PNG: the bytes as they came, for the page to decode
        // (docs/design/2026-10-25-clipboard-image-formats.md, 2).
        ClipboardReport::Image(ClipboardImage::Jpeg { jpeg, .. }) => {
            set(&event, "jpeg", &Uint8Array::from(jpeg.as_slice()).into());
        }
        ClipboardReport::Image(ClipboardImage::Gif { gif, .. }) => {
            set(&event, "gif", &Uint8Array::from(gif.as_slice()).into());
        }
        // Each entry a fresh object: its path's parts as JS strings, its
        // size and time as numbers or null. Names cross here as values the
        // page shows the person, never into a log line
        // (docs/design/2026-10-22-files-through-the-clipboard.md, 7).
        ClipboardReport::Files(list) => {
            let files = Array::new();
            for file in list.files() {
                let entry = Object::new();
                let path = Array::new();
                for part in &file.path {
                    path.push(&JsValue::from_str(part));
                }
                set(&entry, "path", &path.into());
                set(
                    &entry,
                    "size",
                    &file
                        .size
                        .map_or(JsValue::NULL, |n| JsValue::from_f64(n as f64)),
                );
                set(&entry, "directory", &JsValue::from_bool(file.directory));
                set(
                    &entry,
                    "modified",
                    &file
                        .modified
                        .map_or(JsValue::NULL, |n| JsValue::from_f64(n as f64)),
                );
                files.push(&entry.into());
            }
            set(&event, "files", &files.into());
        }
        ClipboardReport::FileData { bytes, .. } => {
            set(&event, "data", &Uint8Array::from(bytes.as_slice()).into());
        }
        _ => {}
    }
    let _ = callback.call1(&JsValue::NULL, &event);
}

/// `obj[key] = value`. `Reflect.set` fails only on a frozen object or on a
/// proxy whose trap refuses, and every object this side sets a key on is one
/// it has just made, so there is nothing to report.
pub(crate) fn set(obj: &Object, key: &str, value: &JsValue) {
    let _ = Reflect::set(obj, &JsValue::from_str(key), value);
}

/// `onH264({ x, y, isKey, data, frameId, surfaceId, visibleWidth,
/// visibleHeight, part, clip })`: one access unit as one object, whose `data`
/// is a fresh `Uint8Array` of length-delimited bytes and whose other keys are
/// [`h264_fields`]' and [`clip_fields`]'. `frameId` is the RDPGFX frame the
/// unit belongs to, which the page hands back through
/// `RdpController.frame_decoded` once it is done with it; `surfaceId` is the
/// surface whose stream it continues; `part` and `clip` are where its picture
/// is painted, `clip` a fresh object or `null`, as the session task found
/// them with core's `picture_clip` and handed them over in `clip`.
/// The page's decoder runs in AVCC mode, which is the only mode macOS
/// VideoToolbox decodes, so the Annex B start codes are rewritten here
/// rather than scanned and copied again in JS (WASM-07). The frame is taken
/// by value because that rewrite usually needs no buffer of its own.
pub fn deliver_h264(callback: &js_sys::Function, nal: H264NalEvent, clip: Option<PictureClip>) {
    let chunk = object(&h264_fields(&nal));
    let (part, area) = clip_fields(clip.as_ref());
    set(&chunk, "part", &scalar(part));
    let area = area.map_or(JsValue::NULL, |area| object(&area).into());
    set(&chunk, "clip", &area);
    // The rectangles the stream names as the picture's (`rects`, desktop
    // pixels, `{ x, y, width, height }` each): core's
    // `PictureClip::painted` of the event's regions. The page paints those
    // alone; with no list the key is left out, and the whole clip is the
    // picture.
    if let Some(rects) = picture_rects(&nal, clip.as_ref()) {
        let list = Array::new();
        for rect in &rects {
            list.push(&object(&part_fields(rect)));
        }
        set(&chunk, "rects", &list);
    }
    // A picture the page keeps for core (`kept`, its ticket): the page
    // decodes it and draws it at its `onPicture` step, not as it decodes.
    // The key is left out of every other chunk.
    if let Some((key, ticket)) = kept_field(&nal) {
        set(&chunk, key, &scalar(ticket));
    }
    let avcc = annexb_to_avcc(nal.data);
    set(&chunk, "data", &Uint8Array::from(avcc.as_slice()).into());
    let _ = callback.call1(&JsValue::NULL, &chunk);
}

/// `onPicture({ kind, ticket })`: one step of the pictures the page keeps
/// for core ([`picture_step_fields`]), in its place among the `onBitmap`
/// calls around it. A step this build does not know is not called.
pub fn deliver_picture_step(callback: &js_sys::Function, step: PictureStep) {
    if let Some(fields) = picture_step_fields(step) {
        let _ = callback.call1(&JsValue::NULL, &object(&fields).into());
    }
}

/// `onPicture({ kind: 'read', ticket, x, y, width, height })`: core asks
/// for the pixels of a kept picture ([`picture_read_fields`]), and the
/// graphics channel waits for the page's `picture_pixels`.
pub fn deliver_picture_read(callback: &js_sys::Function, read: &Readback) {
    let _ = callback.call1(&JsValue::NULL, &object(&picture_read_fields(read)).into());
}

/// `onAudio(rate, channels, bits, data, codec)`: one block from `rdpsnd`.
///
/// `data` is a fresh `Uint8Array` that owns its bytes, not the view of the
/// wasm heap the bitmap and pointer paths hand over, so the page may hold it
/// past the call. `codec` is `"pcm"` (interleaved samples, the page's
/// existing path) or `"opus"` (one Opus packet the page decodes with
/// WebCodecs). It is last so a page from before Opus, whose `onAudio` takes
/// four arguments, still binds `data` and ignores the codec, playing PCM as
/// before. The format travels with every block because it can change between
/// them: the page reads the scalars it is given and never caches them.
pub fn deliver_audio(callback: &js_sys::Function, format: &AudioFormat, data: &[u8]) {
    let bytes = Uint8Array::from(data);
    let (rate, channels, bits) = audio_args(format);
    let codec = audio_codec_str(format.codec);
    let _ = callback.call5(
        &JsValue::NULL,
        &JsValue::from(rate),
        &JsValue::from(channels),
        &JsValue::from(bits),
        &bytes.into(),
        &JsValue::from(codec),
    );
}

/// `onPointerHide()`, `onPointerCached(idx)` and
/// `onPointerUpdate(idx, hotX, hotY, image)`.
///
/// The update's pixels are converted here, by core's `PointerEvent::to_rgba`
/// (MS-RDPBCGR 2.2.9.1.1.4.4), so the page no longer carries its own copy of
/// the AND/XOR rules (WASM-15). As with `deliver_bitmap`, the `ImageData` is
/// a clamped view of the wasm heap, so the page must use it before the call
/// returns; it does, with one `putImageData`.
pub fn deliver_pointer(
    on_hide: &js_sys::Function,
    on_cached: &js_sys::Function,
    on_update: &js_sys::Function,
    ptr: &PointerEvent,
) {
    match ptr {
        PointerEvent::Hide => {
            let _ = on_hide.call0(&JsValue::NULL);
        }
        PointerEvent::Cached(idx) => {
            let _ = on_cached.call1(&JsValue::NULL, &JsValue::from(u32::from(*idx)));
        }
        PointerEvent::Update {
            idx,
            hot_x,
            hot_y,
            width,
            height,
            ..
        } => {
            // Core dropped every pointer `to_rgba` refuses (an empty one, a
            // depth it does not decode, one too large to hold) when it read
            // the PDU, its warning held to that PDU's bound, so no line
            // here: `to_rgba` writes none either. Should one come anyway,
            // the page keeps the cursor it has rather than a blank one.
            let Some(rgba) = ptr.to_rgba() else {
                return;
            };
            let (width, height) = (u32::from(*width), u32::from(*height));
            let image =
                match ImageData::new_with_u8_clamped_array_and_sh(Clamped(&rgba), width, height) {
                    Ok(image) => image,
                    Err(e) => {
                        log::warn!(
                            "dropping a {width}x{height} pointer update the browser refused: {e:?}"
                        );
                        return;
                    }
                };
            let _ = on_update.call4(
                &JsValue::NULL,
                &JsValue::from(u32::from(*idx)),
                &JsValue::from(u32::from(*hot_x)),
                &JsValue::from(u32::from(*hot_y)),
                &image.into(),
            );
        }
    }
}
