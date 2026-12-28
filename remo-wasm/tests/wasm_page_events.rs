// Native-only: these use proptest or read the crate's own sources. The
// browser tests are the `*_browser.rs` files, run by `wasm-pack test`.
#![cfg(not(target_arch = "wasm32"))]

//! Characterization of the session task's routing through the public API:
//! every `RdpEvent` maps to exactly one `Outgoing` and the callback scalars
//! and end reasons are stable for arbitrary values. The redirect budget
//! itself is core's since WASM-10; its properties are pinned in
//! remo-core/tests/client_redirect_budget.rs.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use proptest::prelude::*;
use remo_core::bitmap::Bitmap;
use remo_core::display::monitors::{DesktopPart, PictureClip};
use remo_core::protocol::rdpsnd::{AudioCodec, AudioFormat};
use remo_core::{
    ClipboardEvent, ClipboardText, H264NalEvent, Monitor, MonitorArea, NotCopied, PointerEvent,
    ProgramEvent, ProgramRefusal, RdpError, RdpEvent, RedirectBudget, ServerRedirection,
};
use remo_wasm::events::{
    audio_args, audio_status, bitmap_args, clip_fields, clipboard_fields, h264_fields, outgoing,
    program_status, redirect_route, resize_parts, ClipboardReport, JsScalar, Outgoing, TaskEnd,
};

/// A monitor a ResetGraphics can list: anywhere, at least a pixel each way
/// (the parser refuses a bound before its start).
fn served_monitors() -> impl Strategy<Value = Vec<MonitorArea>> {
    prop::collection::vec(
        (
            any::<i32>(),
            any::<i32>(),
            1..=u32::MAX,
            1..=u32::MAX,
            any::<bool>(),
        )
            .prop_map(|(left, top, width, height, primary)| MonitorArea {
                left,
                top,
                width,
                height,
                primary,
            }),
        0..6,
    )
}

/// A layout a page might have asked for; `resize_parts` does not check it,
/// `MonitorLayout::new` did before login.
fn requested_monitors() -> impl Strategy<Value = Option<Vec<Monitor>>> {
    prop::option::of(prop::collection::vec(
        (
            any::<i32>(),
            any::<i32>(),
            1..=8192u32,
            1..=8192u32,
            any::<bool>(),
        )
            .prop_map(|(left, top, width, height, primary)| Monitor {
                left,
                top,
                width,
                height,
                primary,
                scale: None,
            }),
        0..6,
    ))
}

/// (dest_left, dest_top, width, height, bits_per_pixel, data): core's
/// `Bitmap` has no `Debug`, so the strategy yields the fields and the test
/// builds the struct.
type BitmapFields = (i32, i32, i32, i32, i32, Vec<u8>);

fn bitmap_fields() -> impl Strategy<Value = Vec<BitmapFields>> {
    prop::collection::vec(
        (
            any::<i32>(),
            any::<i32>(),
            0..64i32,
            0..64i32,
            prop::sample::select(vec![8i32, 15, 16, 24, 32]),
            prop::collection::vec(any::<u8>(), 0..64),
        ),
        0..4,
    )
}

/// Every field of a `Bitmap`, for comparing routed bitmaps with the input.
type BitmapView = (i32, i32, i32, i32, i32, i32, i32, Vec<u8>);

fn view(b: &Bitmap) -> BitmapView {
    (
        b.dest_left,
        b.dest_top,
        b.dest_right,
        b.dest_bottom,
        b.width,
        b.height,
        b.bits_per_pixel,
        b.data.clone(),
    )
}

fn bitmap(fields: &BitmapFields) -> Bitmap {
    let (l, t, w, h, bpp, data) = fields;
    Bitmap {
        dest_left: *l,
        dest_top: *t,
        dest_right: l.saturating_add(*w),
        dest_bottom: t.saturating_add(*h),
        width: *w,
        height: *h,
        bits_per_pixel: *bpp,
        data: data.clone(),
    }
}

/// (surface_id, dest_left, dest_top, visible size, is_key, data, frame_id)
/// for the same reason.
type NalFields = (u16, i32, i32, (u32, u32), bool, Vec<u8>, u32);

fn nal_fields() -> impl Strategy<Value = Vec<NalFields>> {
    prop::collection::vec(
        (
            any::<u16>(),
            any::<i32>(),
            any::<i32>(),
            (any::<u32>(), any::<u32>()),
            any::<bool>(),
            prop::collection::vec(any::<u8>(), 0..64),
            any::<u32>(),
        ),
        0..4,
    )
}

/// `H264NalEvent` is `#[non_exhaustive]`: made with `new`, then placed.
fn nal(fields: &NalFields) -> H264NalEvent {
    let (surface_id, dest_left, dest_top, (visible_width, visible_height), is_key, data, frame_id) =
        fields;
    let mut nal = H264NalEvent::new(data.clone());
    nal.surface_id = *surface_id;
    (nal.dest_left, nal.dest_top) = (*dest_left, *dest_top);
    (nal.visible_width, nal.visible_height) = (*visible_width, *visible_height);
    nal.is_key = *is_key;
    nal.frame_id = *frame_id;
    nal
}

fn nal_view(n: &H264NalEvent) -> NalFields {
    (
        n.surface_id,
        n.dest_left,
        n.dest_top,
        (n.visible_width, n.visible_height),
        n.is_key,
        n.data.clone(),
        n.frame_id,
    )
}

fn errors() -> impl Strategy<Value = RdpError> {
    prop_oneof![
        ".{0,20}".prop_map(RdpError::Io),
        ".{0,20}".prop_map(RdpError::Protocol),
        ".{0,20}".prop_map(RdpError::Auth),
        ".{0,20}".prop_map(RdpError::Crypto),
        Just(()).prop_map(|()| RdpError::Closed),
        ".{0,20}".prop_map(RdpError::Unsupported),
    ]
}

#[test]
fn a_gnome_remote_desktop_style_handover_is_followed_through_the_proxy() {
    // gnome-remote-desktop's system-to-user handover: a routing token, a
    // one-time user name and password, no target host.
    let redirect = {
        let mut r = ServerRedirection::default();
        r.session_id = 1;
        r.load_balance_info = Some(b"Cookie: msts=3640205228.15629.0000\r\n".to_vec());
        r.username = Some("grd-user".into());
        r.password = Some("one-time".into());
        r
    };
    match outgoing(Ok(RdpEvent::Redirect(Box::new(redirect)))) {
        Outgoing::Redirect(r) => {
            assert_eq!(r.target_host(), None);
            let route = redirect_route("wss://testhost:9000/ws?target=testhost%3A3389", &r);
            assert_eq!(route.target, "testhost:3389");
            assert_eq!(
                route.url, "wss://testhost:9000/ws?target=testhost%3A3389",
                "a routing token reconnects where it already was"
            );
        }
        _ => panic!("redirect not routed"),
    }
}

#[test]
fn a_bitmap_with_a_negative_size_crosses_as_no_pixels() {
    // WASM-13's other half, as a case rather than as a property: core
    // carries a bitmap's size as `i32`, and the page is handed it as the
    // `u32` `ImageData` takes. A negative one is nothing to draw, so it
    // crosses as 0 and `deliver_bitmap` drops the update; the sign-losing
    // cast this replaced made -5 into 4294967291, which is the size the
    // browser would have been asked to allocate. The origin keeps its sign
    // in the same call: a surface mapped off the desktop is clipped by
    // `putImageData` itself.
    let bmp = Bitmap {
        dest_left: -5,
        dest_top: -7,
        dest_right: 0,
        dest_bottom: 0,
        width: -5,
        height: -7,
        bits_per_pixel: 32,
        data: vec![],
    };
    assert_eq!(bitmap_args(&bmp), (-5, -7, 0, 0));

    let smallest = Bitmap {
        dest_left: 0,
        dest_top: 0,
        dest_right: 0,
        dest_bottom: 0,
        width: i32::MIN,
        height: i32::MIN,
        bits_per_pixel: 32,
        data: vec![],
    };
    assert_eq!(bitmap_args(&smallest), (0, 0, 0, 0));
}

/// Whether a login that asked for the clipboard got its channel reaches
/// `onClipboard` as `{ kind: 'channel', open }`: the page shows what the
/// session has from it, never what it asked for.
#[test]
fn a_logins_clipboard_channel_crosses_as_its_kind_and_whether_it_is_open() {
    for open in [true, false] {
        assert_eq!(
            clipboard_fields(&ClipboardReport::Channel { open }),
            [
                ("kind", JsScalar::Text("channel")),
                ("open", JsScalar::Bool(open))
            ],
            "{open}"
        );
    }
}

proptest! {
    #[test]
    fn bitmaps_pass_through_untouched(fields in bitmap_fields()) {
        let bitmaps: Vec<Bitmap> = fields.iter().map(bitmap).collect();
        let expected: Vec<BitmapView> = bitmaps.iter().map(view).collect();
        match outgoing(Ok(RdpEvent::Bitmap(bitmaps))) {
            Outgoing::Bitmaps(out) => {
                let got: Vec<BitmapView> = out.iter().map(view).collect();
                prop_assert_eq!(got, expected);
            }
            _ => prop_assert!(false, "bitmaps routed elsewhere"),
        }
    }

    #[test]
    fn nals_pass_through_untouched(fields in nal_fields()) {
        let nals: Vec<H264NalEvent> = fields.iter().map(nal).collect();
        match outgoing(Ok(RdpEvent::H264Nal(nals))) {
            Outgoing::H264(out) => {
                let got: Vec<_> = out.iter().map(nal_view).collect();
                prop_assert_eq!(got, fields);
            }
            _ => prop_assert!(false, "nals routed elsewhere"),
        }
    }

    /// Whatever the server lists, the page gets one entry per monitor it
    /// asked for -- a part for as many as the server served, `null` for the
    /// rest -- or, having asked for none, one part per served monitor; and
    /// every part starts inside the union, whose corner is the origin.
    #[test]
    fn onresize_has_one_entry_per_monitor_asked_for_or_served(
        served in served_monitors(), requested in requested_monitors(),
    ) {
        let parts = resize_parts(requested.as_deref(), &served);
        match &requested {
            Some(requested) => {
                prop_assert_eq!(parts.len(), requested.len());
                prop_assert_eq!(
                    parts.iter().flatten().count(),
                    requested.len().min(served.len())
                );
            }
            None => {
                prop_assert_eq!(parts.len(), served.len());
                prop_assert!(parts.iter().all(Option::is_some));
            }
        }
        for part in parts.iter().flatten() {
            prop_assert!(part.origin.0 >= 0 && part.origin.1 >= 0, "{part:?}");
        }
    }

    /// Whatever the values, each key of `onH264`'s object carries its own
    /// source field and carries it exactly: every one is an integer of at
    /// most 32 bits, which a JS number holds without rounding.
    #[test]
    fn an_h264_chunk_carries_every_field_exactly_under_its_own_key(fields in nal_fields()) {
        for f in &fields {
            let (surface_id, left, top, (vw, vh), is_key, _, frame_id) = f.clone();
            let number = |v: f64| JsScalar::Number(v);
            prop_assert_eq!(
                h264_fields(&nal(f)),
                [
                    ("x", number(f64::from(left))),
                    ("y", number(f64::from(top))),
                    ("isKey", JsScalar::Bool(is_key)),
                    ("frameId", number(f64::from(frame_id))),
                    ("surfaceId", number(f64::from(surface_id))),
                    ("visibleWidth", number(f64::from(vw))),
                    ("visibleHeight", number(f64::from(vh))),
                ]
            );
        }
    }

    /// Whatever the clip, `part` carries its index exactly or is `null`, and
    /// `clip` carries its rectangle exactly under its own keys; no clip is
    /// two `null`s.
    #[test]
    fn an_h264_chunks_clip_carries_its_part_and_area_exactly(
        clip in prop::option::of((
            prop::option::of(0..16usize),
            any::<i32>(),
            any::<i32>(),
            any::<u16>(),
            any::<u16>(),
        )),
    ) {
        let clip = clip.map(|(part, x, y, width, height)| PictureClip {
            part,
            area: DesktopPart { origin: (x, y), size: (width, height) },
        });
        let (part, area) = clip_fields(clip.as_ref());
        let number = |v: f64| JsScalar::Number(v);
        match clip {
            Some(clip) => {
                prop_assert_eq!(
                    part,
                    clip.part.map_or(JsScalar::Null, |p| number(p as f64))
                );
                prop_assert_eq!(
                    area,
                    Some([
                        ("x", number(f64::from(clip.area.origin.0))),
                        ("y", number(f64::from(clip.area.origin.1))),
                        ("width", number(f64::from(clip.area.size.0))),
                        ("height", number(f64::from(clip.area.size.1))),
                    ])
                );
            }
            None => prop_assert_eq!((part, area), (JsScalar::Null, None)),
        }
    }

    #[test]
    fn audio_passes_through_with_widened_scalars(
        channels in any::<u16>(),
        sample_rate in any::<u32>(),
        bits in any::<u16>(),
        opus in any::<bool>(),
        pcm in prop::collection::vec(any::<u8>(), 0..64),
    ) {
        let codec = if opus { AudioCodec::Opus } else { AudioCodec::Pcm };
        let format = AudioFormat { channels, sample_rate, bits_per_sample: bits, codec };
        match outgoing(Ok(RdpEvent::Audio { format, data: pcm.clone() })) {
            Outgoing::Audio { format, data } => {
                prop_assert_eq!(audio_args(&format), (sample_rate, u32::from(channels), u32::from(bits)));
                prop_assert_eq!(format.codec, codec, "the codec survives routing");
                prop_assert_eq!(data, pcm);
            }
            _ => prop_assert!(false, "audio routed elsewhere"),
        }
    }

    #[test]
    fn pointer_updates_pass_through_untouched(
        idx in any::<u16>(),
        xor_bpp in prop::sample::select(vec![1u16, 24, 32]),
        hot in (any::<u16>(), any::<u16>()),
        size in (0..96u16, 0..96u16),
        and_mask in prop::collection::vec(any::<u8>(), 0..32),
        xor_data in prop::collection::vec(any::<u8>(), 0..32),
    ) {
        let event = PointerEvent::Update {
            idx, xor_bpp, hot_x: hot.0, hot_y: hot.1, width: size.0, height: size.1,
            and_mask: and_mask.clone(), xor_data: xor_data.clone(),
        };
        match outgoing(Ok(RdpEvent::Pointer(event))) {
            Outgoing::Pointer(PointerEvent::Update { idx: i, xor_bpp: b, hot_x, hot_y, width, height, and_mask: a, xor_data: x }) => {
                prop_assert_eq!((i, b, hot_x, hot_y, width, height), (idx, xor_bpp, hot.0, hot.1, size.0, size.1));
                prop_assert_eq!(a, and_mask);
                prop_assert_eq!(x, xor_data);
            }
            _ => prop_assert!(false, "pointer routed elsewhere"),
        }
    }

    /// Any remote text reaches `onClipboard` untouched: core has cleaned it
    /// already, and the page is the one to write it, so nothing here
    /// filters it, or undoes a filter (CLAUDE.md, "Remote text reaches a
    /// frontend only after core's clean-up"). Its fields are the kind alone.
    #[test]
    fn remote_texts_pass_through_untouched(text in any::<String>()) {
        let sent = ClipboardText::from(text);
        match outgoing(Ok(RdpEvent::Clipboard(ClipboardEvent::RemoteText(sent.clone())))) {
            Outgoing::Clipboard(report) => {
                prop_assert_eq!(clipboard_fields(&report), vec![("kind", JsScalar::Text("text"))]);
                prop_assert_eq!(report, ClipboardReport::Text(sent));
            }
            _ => prop_assert!(false, "a remote text routed elsewhere"),
        }
    }

    /// Whatever kinds a server list holds, they reach `onClipboard` as core
    /// reported them, with whether the list is the person's copy, `{ kind:
    /// 'remote-copy', text, image, files, other, intent }`, and the server's
    /// answer to an offer as `{ kind: 'offer-answered', ok }`
    /// (docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 3;
    /// Q1-21 of docs/audit/2026-11-06-release-review/).
    #[test]
    fn a_remote_list_and_an_offers_answer_pass_through_as_booleans(
        (text, image, files, other, intent) in any::<(bool, bool, bool, bool, bool)>(),
        ok in any::<bool>(),
    ) {
        let listed = ClipboardEvent::RemoteList { text, image, files, other, intent };
        match outgoing(Ok(RdpEvent::Clipboard(listed))) {
            Outgoing::Clipboard(report) => {
                prop_assert_eq!(
                    &report,
                    &ClipboardReport::RemoteList { text, image, files, other, intent }
                );
                prop_assert_eq!(
                    clipboard_fields(&report),
                    vec![
                        ("kind", JsScalar::Text("remote-copy")),
                        ("text", JsScalar::Bool(text)),
                        ("image", JsScalar::Bool(image)),
                        ("files", JsScalar::Bool(files)),
                        ("other", JsScalar::Bool(other)),
                        ("intent", JsScalar::Bool(intent)),
                    ]
                );
            }
            _ => prop_assert!(false, "a remote list routed elsewhere"),
        }
        match outgoing(Ok(RdpEvent::Clipboard(ClipboardEvent::OfferAnswered { ok }))) {
            Outgoing::Clipboard(report) => {
                prop_assert_eq!(&report, &ClipboardReport::OfferAnswered { ok });
                prop_assert_eq!(
                    clipboard_fields(&report),
                    vec![
                        ("kind", JsScalar::Text("offer-answered")),
                        ("ok", JsScalar::Bool(ok)),
                    ]
                );
            }
            _ => prop_assert!(false, "an offer's answer routed elsewhere"),
        }
    }
}

/// The server's clipboard starting, its first Monitor Ready (MS-RDPECLIP
/// 2.2.2.2), reaches `onClipboard` as `{ kind: 'started' }`, its kind alone:
/// until it comes the page shows a clipboard that is not there yet, as at
/// xrdp's sign-in window (SC-10 of
/// docs/audit/2026-11-16-server-compatibility.md).
#[test]
fn the_clipboards_start_crosses_as_its_kind_alone() {
    match outgoing(Ok(RdpEvent::Clipboard(ClipboardEvent::Started))) {
        Outgoing::Clipboard(report) => {
            assert_eq!(report, ClipboardReport::Started);
            assert_eq!(
                clipboard_fields(&report),
                [("kind", JsScalar::Text("started"))]
            );
        }
        _ => panic!("the clipboard's start routed elsewhere"),
    }
}

/// A second Monitor Ready (MS-RDPECLIP 2.2.2.2), as a restarted rdpclip.exe
/// sends it, after which core forgot the page's offer or the server's
/// requests for its files, reaches `onClipboard` as
/// `{ kind: 'offer-dropped' }`, its kind alone: the task's wildcard arm
/// dropped it, and the page's box stood at "Sending … 40%" until the next
/// copy (Q2-10 of docs/audit/2026-11-06-release-review/).
#[test]
fn a_dropped_offer_crosses_as_its_kind_alone() {
    match outgoing(Ok(RdpEvent::Clipboard(ClipboardEvent::OfferDropped))) {
        Outgoing::Clipboard(report) => {
            assert_eq!(report, ClipboardReport::OfferDropped);
            assert_eq!(
                clipboard_fields(&report),
                [("kind", JsScalar::Text("offer-dropped"))]
            );
        }
        _ => panic!("a dropped offer routed elsewhere"),
    }
}

/// The page reads whether a server list is the person's copy under the key
/// the wasm writes it with: `remoteCopySeen` in `static/index.html` takes it
/// off onClipboard's object and `remoteAhead` in `static/input.mjs` counts
/// such a list as newer than this computer's clipboard (Q1-21 of
/// docs/audit/2026-11-06-release-review/). Renamed on one side alone, the
/// page would read `undefined` and paste this computer's older clipboard
/// over a copy made on the remote desktop without the copy chord.
#[test]
fn the_page_reads_a_lists_copy_intent_under_the_wasms_key() {
    let fields = |intent| {
        clipboard_fields(&ClipboardReport::RemoteList {
            text: true,
            image: false,
            files: false,
            other: false,
            intent,
        })
    };
    let (with, without) = (fields(true), fields(false));
    let changed: Vec<&str> = with
        .iter()
        .zip(&without)
        .filter(|(a, b)| a != b)
        .map(|((key, _), _)| *key)
        .collect();
    let [key] = changed[..] else {
        panic!("one field says the intent, found {changed:?}");
    };
    let page = include_str!("../../static/index.html");
    let ahead = include_str!("../../static/input.mjs")
        .split("export function remoteAhead(")
        .nth(1)
        .and_then(|rest| rest.split("\n}\n").next())
        .expect("remoteAhead in input.mjs");
    let read = format!("e.{key} === true");
    assert!(
        page.contains(&format!("{key}: {read}")),
        "remoteCopySeen reads {read:?}"
    );
    assert!(ahead.contains(&read), "remoteAhead reads {read:?}");
}

/// Core's word on whether an audio format is agreed with the server
/// (`RdpEvent::AudioAgreed`) reaches `onStatus('audio', detail)` in one
/// spelling, `'agreed'` or `'none'`: the task's wildcard arm dropped it, and
/// the page drew the speaker on from what Connect asked for (R3-11, RD-14
/// of docs/audit/2026-11-06-release-review/).
#[test]
fn an_audio_agreement_crosses_to_on_status_in_one_spelling() {
    for (agreed, detail) in [(true, "agreed"), (false, "none")] {
        match outgoing(Ok(RdpEvent::AudioAgreed(agreed))) {
            Outgoing::AudioAgreed(routed) => {
                assert_eq!(routed, agreed);
                assert_eq!(audio_status(routed), ("audio", detail));
            }
            _ => panic!("an audio agreement routed elsewhere"),
        }
    }
}

/// What became of the one program reaches `onStatus('program', word)`.
#[test]
fn the_programs_events_cross_to_on_status_in_one_spelling() {
    for (event, word) in [
        (ProgramEvent::Started { already: false }, "started"),
        (ProgramEvent::Started { already: true }, "running"),
        (ProgramEvent::Shown, "shown"),
        (ProgramEvent::Closed, "closed"),
        (
            ProgramEvent::Refused(ProgramRefusal::NotAllowed),
            "refused:not-allowed",
        ),
    ] {
        match outgoing(Ok(RdpEvent::Program(event))) {
            Outgoing::Program(routed) => {
                assert_eq!(program_status(routed), Some(("program", word.to_owned())));
            }
            _ => panic!("the program's event routed elsewhere"),
        }
    }
}

proptest! {
    /// A copy not made reaches `onClipboard` with its reason, and a size
    /// only for one too large, whatever size that is.
    #[test]
    fn a_copy_not_made_passes_through_with_its_size(bytes in any::<u32>()) {
        let bytes = bytes as usize;
        for (n, reason, size) in [
            (NotCopied::NoText, "no-text", 0),
            (NotCopied::TooLarge { bytes }, "too-large", bytes),
            (NotCopied::Failed, "failed", 0),
        ] {
            match outgoing(Ok(RdpEvent::Clipboard(ClipboardEvent::NotCopied(n)))) {
                Outgoing::Clipboard(report) => {
                    prop_assert_eq!(&report, &ClipboardReport::NotCopied(n));
                    prop_assert_eq!(
                        clipboard_fields(&report),
                        vec![
                            ("kind", JsScalar::Text("not-copied")),
                            ("reason", JsScalar::Text(reason)),
                            ("bytes", JsScalar::Number(size as f64)),
                        ]
                    );
                }
                _ => prop_assert!(false, "a copy not made routed elsewhere"),
            }
        }
    }

    #[test]
    fn every_error_ends_the_task_and_is_named_in_the_reason(error in errors()) {
        // The reason is shown to the user, so it carries the error's Display
        // text, never the Debug form with its quotes and escapes.
        let text = error.to_string();
        match outgoing(Err(error)) {
            Outgoing::End(end) => {
                prop_assert_eq!(end.reason(), format!("RDP event error: {text}"));
                prop_assert!(matches!(end, TaskEnd::EventError(_)));
            }
            _ => prop_assert!(false, "an error did not end the task"),
        }
    }

    #[test]
    fn end_reasons_carry_their_cause_verbatim_and_only_a_disconnect_is_empty(
        text in ".{0,40}",
        error in errors(),
    ) {
        prop_assert_eq!(TaskEnd::Disconnected.reason(), "");
        prop_assert!(!TaskEnd::Deactivated.reason().is_empty());
        prop_assert!(!TaskEnd::TooManyRedirects(RedirectBudget::DEFAULT_MAX).reason().is_empty());
        prop_assert!(TaskEnd::ReconnectFailed(text.clone()).reason().ends_with(&text));
        prop_assert!(!TaskEnd::ReconnectFailed(text).reason().is_empty());
        let text = error.to_string();
        prop_assert!(TaskEnd::RedirectedLoginFailed(error).reason().ends_with(&text));
    }

    #[test]
    fn the_give_up_reason_names_the_cap_that_was_reached(max in 0u32..1000) {
        // Whatever budget the task was given, the page is told which cap
        // stopped it rather than a constant this crate keeps of its own.
        prop_assert_eq!(
            TaskEnd::TooManyRedirects(max).reason(),
            format!("giving up after {max} consecutive server redirections")
        );
    }

    #[test]
    fn bitmap_args_widen_the_size_fields_and_keep_the_origin_signed(
        left in any::<i32>(), top in any::<i32>(), w in any::<i32>(), h in any::<i32>(), bpp in 0..i32::MAX,
    ) {
        let bmp = Bitmap {
            dest_left: left, dest_top: top, dest_right: left, dest_bottom: top,
            width: w, height: h, bits_per_pixel: bpp, data: vec![],
        };
        let args = bitmap_args(&bmp);
        // A size is a count: a negative one is not widened into a huge
        // positive, it is nothing to draw.
        prop_assert_eq!(args, (left, top, w.max(0) as u32, h.max(0) as u32));
    }

    /// A redirect goes to the host the PDU names, or stays where it was when
    /// it names none -- and the websocket's far end is the proxy either way,
    /// so only the `?target=` ever moves.
    #[test]
    fn a_redirect_route_follows_a_named_host_and_otherwise_stays(
        host in "[a-z0-9.-]{1,16}", port in any::<u16>(),
        fqdn in prop::option::of("[a-z.]{1,16}"),
        token in prop::option::of(prop::collection::vec(any::<u8>(), 0..16)),
    ) {
        let redirect = {
            let mut r = ServerRedirection::default();
            r.target_fqdn = fqdn;
            r.load_balance_info = token;
            r
        };
        let url = format!("wss://p/ws?target={host}%3A{port}");
        let route = redirect_route(&url, &redirect);
        match redirect.target_host() {
            Some(named) => {
                prop_assert_eq!(&route.target, &format!("{named}:{port}"));
                prop_assert!(route.url.starts_with("wss://p/ws?target="));
            }
            // No host named: a routing token routes it, or there is nothing
            // to go on.
            None => {
                prop_assert_eq!(&route.url, &url);
                prop_assert_eq!(&route.target, &format!("{host}:{port}"));
            }
        }
        // A URL with no target has nothing to rewrite and nothing to report.
        prop_assert_eq!(redirect_route("wss://p/ws", &redirect).target, "");
    }
}
