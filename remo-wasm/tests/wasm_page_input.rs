// Native-only: these use proptest or read the crate's own sources. The
// browser tests are the `*_browser.rs` files, run by `wasm-pack test`.
#![cfg(not(target_arch = "wasm32"))]

//! Characterization of the input path through the public API: the
//! `RdpController` methods the page calls, the queue they feed, and the
//! mouse-move coalescing the session task applies to each batch. The
//! proptests build arbitrary batches and check the coalescing invariants
//! against an independent oracle.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use futures_util::{FutureExt, StreamExt};
use proptest::prelude::*;
use remo_core::{
    ClipboardControls, ClipboardDirection, ClipboardImageOffer, ClipboardTextPieces,
    MAX_CLIPBOARD_TEXT_BYTES,
};
use remo_wasm::input::{after_login, coalesce_mouse_moves, input_channel, InputEvent};
use remo_wasm::login::MonitorRequest;
use remo_wasm::RdpController;

/// The images the strategy offers, as the page passes one: a PNG, its
/// sides and its pixels. A fixed few, since core's offer hands its bytes
/// back to no one, so [`send`] finds which of these an offer was built from;
/// the last builds no offer (its pixels are a byte short).
fn images() -> Vec<(Vec<u8>, u32, u32, Vec<u8>)> {
    vec![
        (vec![0x89, b'P'], 1, 1, vec![1, 2, 3, 4]),
        (vec![7; 9], 2, 1, vec![5; 8]),
        (Vec::new(), 1, 2, vec![0; 8]),
        (vec![1], 2, 2, vec![0; 15]),
    ]
}

/// The texts the strategy offers. A fixed few, as the images are: the
/// queue holds a text as core's pieces, which hand it back to no one.
fn texts() -> Vec<&'static str> {
    vec![
        "",
        "pasted",
        "a line\nand another\r\n",
        "räksmörgås \u{1F980}",
        "cut\0here",
    ]
}

/// `text` as the controller queues it.
fn queued_text(text: &str) -> ClipboardTextPieces {
    ClipboardTextPieces::whole(text, MAX_CLIPBOARD_TEXT_BYTES)
}

fn events() -> impl Strategy<Value = InputEvent> {
    prop_oneof![
        1 => (any::<u16>(), any::<u8>()).prop_map(|(flags, scancode)| InputEvent::KeyDown {
            flags,
            scancode
        }),
        1 => (any::<u16>(), any::<u8>()).prop_map(|(flags, scancode)| InputEvent::KeyUp {
            flags,
            scancode
        }),
        1 => (any::<u16>(), any::<u8>()).prop_map(|(flags, scancode)| InputEvent::KeyTap {
            flags,
            scancode
        }),
        1 => any::<u16>().prop_map(|code| InputEvent::UnicodeTap { code }),
        1 => any::<u32>().prop_map(|flags| InputEvent::Sync { flags }),
        // Weighted so runs of moves are common, as they are in a real burst.
        4 => (any::<u16>(), any::<u16>()).prop_map(|(x, y)| InputEvent::MouseMove { x, y }),
        1 => (any::<u8>(), any::<bool>(), any::<u16>(), any::<u16>()).prop_map(
            |(button, down, x, y)| InputEvent::MouseButton { button, down, x, y }
        ),
        1 => any::<i16>().prop_map(|delta| InputEvent::MouseWheel { delta }),
        1 => any::<i16>().prop_map(|delta| InputEvent::MouseHWheel { delta }),
        1 => Just(InputEvent::ForceRefresh),
        1 => (any::<u32>(), prop::option::of(prop::collection::vec(any::<u8>(), 0..16))).prop_map(
            |(ticket, pixels)| InputEvent::PicturePixels {
                ticket,
                pixels: pixels.map(remo_wasm::input::Pixels),
            }
        ),
        1 => (any::<u16>(), any::<u16>(), any::<u32>()).prop_map(
            |(width, height, scale)| InputEvent::DesktopSize { width, height, scale }
        ),
        1 => (any::<u16>(), any::<u16>(), any::<u32>()).prop_map(
            |(width, height, scale)| InputEvent::KeepDesktopSize { width, height, scale }
        ),
        1 => prop::collection::vec(monitor(), 0..4)
            .prop_map(|monitors| InputEvent::MonitorLayout { monitors }),
        1 => prop::sample::select(texts()).prop_map(|text| InputEvent::ClipboardText {
            text: queued_text(text)
        }),
        1 => prop::sample::select(images()).prop_map(|(png, width, height, rgba)| {
            InputEvent::ClipboardImage {
                offer: ClipboardImageOffer::new(png, width, height, rgba),
            }
        }),
        1 => prop::sample::select(vec![
            ClipboardDirection::Both,
            ClipboardDirection::ToRemote,
            ClipboardDirection::ToLocal,
        ])
        .prop_map(|direction| InputEvent::ClipboardDirection { direction }),
        1 => prop::sample::select(vec![
            ClipboardControls::Strip,
            ClipboardControls::StripBidi,
            ClipboardControls::Keep,
        ])
        .prop_map(|controls| InputEvent::ClipboardControls { controls }),
        // The sizes the page offers, each far past the texts above: a
        // text queued after a limit it is past is queued counted and not
        // kept, which is the controller's own test.
        1 => prop::sample::select(vec![2usize << 20, 8 << 20, 32 << 20])
            .prop_map(|bytes| InputEvent::ClipboardTextLimit { bytes }),
        1 => Just(InputEvent::ClipboardClear),
    ]
}

/// Any monitor, a layout or not: the queue carries what the page asked for,
/// and whether it is a layout is the session task's question.
fn monitor() -> impl Strategy<Value = MonitorRequest> {
    (
        any::<i32>(),
        any::<i32>(),
        any::<u32>(),
        any::<u32>(),
        any::<bool>(),
        any::<u32>(),
    )
        .prop_map(
            |(left, top, width, height, primary, scale)| MonitorRequest {
                left,
                top,
                width,
                height,
                primary,
                scale,
            },
        )
}

fn is_move(event: &InputEvent) -> bool {
    matches!(event, InputEvent::MouseMove { .. })
}

/// Independent oracle: keep an event unless it is a move directly followed
/// by another move.
fn oracle(batch: &[InputEvent]) -> Vec<InputEvent> {
    batch
        .iter()
        .enumerate()
        .filter(|(i, event)| !(is_move(event) && batch.get(i + 1).is_some_and(is_move)))
        .map(|(_, event)| event.clone())
        .collect()
}

/// Replay `batch` through a controller as the page would call it.
fn send(controller: &RdpController, event: &InputEvent) {
    match *event {
        InputEvent::KeyDown { flags, scancode } => controller.key_down(flags, scancode),
        InputEvent::KeyUp { flags, scancode } => controller.key_up(flags, scancode),
        InputEvent::KeyTap { flags, scancode } => controller.key_tap(flags, scancode),
        InputEvent::UnicodeTap { code } => controller.unicode_tap(code),
        InputEvent::Sync { flags } => controller.sync(flags),
        InputEvent::MouseMove { x, y } => controller.mouse_move(x, y),
        InputEvent::MouseButton { button, down, x, y } => {
            controller.mouse_button(button, down, x, y)
        }
        InputEvent::MouseWheel { delta } => controller.mouse_wheel(delta),
        InputEvent::MouseHWheel { delta } => controller.mouse_hwheel(delta),
        InputEvent::ForceRefresh => controller.request_keyframe(),
        InputEvent::FrameDecoded { frame_id } => controller.frame_decoded(frame_id),
        InputEvent::PicturePixels { ticket, ref pixels } => {
            controller.picture_pixels(ticket, pixels.as_ref().map(|p| p.0.clone()))
        }
        InputEvent::DesktopSize {
            width,
            height,
            scale,
        } => controller.request_desktop_size(width, height, scale),
        InputEvent::KeepDesktopSize {
            width,
            height,
            scale,
        } => controller.keep_desktop_size(width, height, scale),
        // What `request_monitor_layout` queues once it has read the page's
        // array, which a native test cannot hand it.
        InputEvent::MonitorLayout { ref monitors } => {
            controller.queue_monitor_layout(monitors.clone())
        }
        InputEvent::ClipboardText { ref text } => {
            // By the text's size, which is what a text past the limit in
            // force when it was queued still has; no two of them share one.
            let offered = texts()
                .into_iter()
                .find(|offered| queued_text(offered).wire_len() == text.wire_len())
                .expect("a text the strategy offered");
            controller.share_clipboard_text(offered)
        }
        InputEvent::ClipboardImage { ref offer } => {
            let (png, width, height, rgba) = images()
                .into_iter()
                .find(|(png, width, height, rgba)| {
                    ClipboardImageOffer::new(png.clone(), *width, *height, rgba.clone()) == *offer
                })
                .expect("an offer the strategy built");
            controller.share_clipboard_image(png, width, height, rgba, None, None, None)
        }
        // What `set_clipboard_direction` queues once it has read the
        // page's string, which a native test cannot hand it.
        InputEvent::ClipboardDirection { direction } => {
            controller.queue_clipboard_direction(direction)
        }
        // And `set_clipboard_controls`'s, for the same reason.
        InputEvent::ClipboardControls { controls } => controller.queue_clipboard_controls(controls),
        InputEvent::ClipboardTextLimit { bytes } => controller.queue_clipboard_text_limit(bytes),
        // What a newer offer queues for a text still in pieces, which the
        // controller's own test holds: the strategy makes none.
        InputEvent::ClipboardTextGivenUp => unreachable!("the strategy makes none"),
        InputEvent::ClipboardClear => controller.clear_remote_clipboard(),
        // The file methods' too, once they have read the page's array or
        // bytes.
        InputEvent::ClipboardFiles { ref offer } => controller.queue_clipboard_files(offer.clone()),
        InputEvent::FetchFile { index, offset, len } => {
            controller.queue_fetch_file(index, offset, len)
        }
        InputEvent::FileRange {
            stream_id,
            ref bytes,
        } => controller.queue_file_range(stream_id, bytes.clone()),
        // What the device methods queue once they have read the page's
        // arguments, which a native test cannot hand them.
        InputEvent::AddCamera { .. }
        | InputEvent::RemoveCamera { .. }
        | InputEvent::CameraSample { .. }
        | InputEvent::MicrophoneData { .. }
        | InputEvent::UsbAdd { .. }
        | InputEvent::UsbRemove { .. }
        | InputEvent::SharePrinter { .. }
        | InputEvent::UnsharePrinter
        | InputEvent::StartProgram
        | InputEvent::ShareDrive { .. }
        | InputEvent::UnshareDrive { .. }
        | InputEvent::DriveAnswer { .. }
        | InputEvent::UsbComplete { .. } => {
            controller.queue_device(event.clone());
        }
    }
}

#[test]
fn the_pages_click_sequence_arrives_as_move_press_release() {
    let (controller, mut rx) = input_channel();
    controller.mouse_move(100, 200);
    controller.mouse_button(1, true, 100, 200);
    controller.mouse_button(1, false, 100, 200);
    drop(controller);
    let mut got = Vec::new();
    while let Some(Some(event)) = rx.next().now_or_never() {
        got.push(event);
    }
    assert_eq!(
        got,
        vec![
            InputEvent::MouseMove { x: 100, y: 200 },
            InputEvent::MouseButton {
                button: 1,
                down: true,
                x: 100,
                y: 200
            },
            InputEvent::MouseButton {
                button: 1,
                down: false,
                x: 100,
                y: 200
            },
        ]
    );
}

proptest! {
    #[test]
    fn the_queue_delivers_every_event_unchanged_and_in_order(
        batch in prop::collection::vec(events(), 0..64)
    ) {
        let (controller, mut rx) = input_channel();
        for event in &batch {
            send(&controller, event);
        }
        drop(controller);
        let mut got = Vec::new();
        while let Ok(event) = rx.try_recv() {
            got.push(event);
        }
        prop_assert_eq!(got, batch);
    }

    #[test]
    fn coalescing_matches_the_oracle(batch in prop::collection::vec(events(), 0..64)) {
        prop_assert_eq!(coalesce_mouse_moves(batch.clone()), oracle(&batch));
    }

    #[test]
    fn coalescing_never_leaves_two_adjacent_moves(
        batch in prop::collection::vec(events(), 0..64)
    ) {
        let out = coalesce_mouse_moves(batch);
        for pair in out.windows(2) {
            prop_assert!(!(is_move(&pair[0]) && is_move(&pair[1])));
        }
    }

    #[test]
    fn coalescing_keeps_every_non_move_event_in_order_and_never_grows(
        batch in prop::collection::vec(events(), 0..64)
    ) {
        let out = coalesce_mouse_moves(batch.clone());
        prop_assert!(out.len() <= batch.len());
        let others = |v: &[InputEvent]| v.iter().filter(|e| !is_move(e)).cloned().collect::<Vec<_>>();
        prop_assert_eq!(others(&out), others(&batch));
    }

    #[test]
    fn coalescing_keeps_the_last_move_of_every_run(
        batch in prop::collection::vec(events(), 1..64)
    ) {
        let out = coalesce_mouse_moves(batch.clone());
        // Every move that survives is the last of its run in the input, and
        // the last event of the input always survives.
        prop_assert_eq!(out.last(), batch.last());
        let mut moves_out = out.iter().filter(|e| is_move(e));
        for (i, event) in batch.iter().enumerate() {
            if is_move(event) && !batch.get(i + 1).is_some_and(is_move) {
                prop_assert_eq!(moves_out.next(), Some(event));
            }
        }
        prop_assert_eq!(moves_out.next(), None);
    }

    #[test]
    fn coalescing_is_idempotent(batch in prop::collection::vec(events(), 0..64)) {
        let once = coalesce_mouse_moves(batch);
        prop_assert_eq!(coalesce_mouse_moves(once.clone()), once);
    }

    /// Decision 7 against an independent oracle: what a login leaves of the
    /// input queued during it is every event but a key or a button, pressed
    /// or released, and a picture's pixels, which answer the session that
    /// ended, in order, and the count is of the rest.
    #[test]
    fn after_a_login_only_its_keys_buttons_and_pictures_pixels_are_dropped(
        batch in prop::collection::vec(events(), 0..64)
    ) {
        let (kept, dropped) = after_login(batch.clone());
        let oracle: Vec<InputEvent> = batch
            .iter()
            .filter(|e| !is_key_or_button(e) && !matches!(e, InputEvent::PicturePixels { .. }))
            .cloned()
            .collect();
        prop_assert_eq!(dropped, batch.len() - oracle.len());
        prop_assert_eq!(kept, oracle);
    }
}

fn is_key_or_button(event: &InputEvent) -> bool {
    matches!(
        event,
        InputEvent::KeyDown { .. }
            | InputEvent::KeyUp { .. }
            | InputEvent::KeyTap { .. }
            | InputEvent::UnicodeTap { .. }
            | InputEvent::MouseButton { .. }
    )
}
