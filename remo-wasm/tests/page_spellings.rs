//! The card's Details explains how an attempt ended by the wasm's own words
//! (`explainFailure` in `static/input.mjs`,
//! docs/design/2026-10-19-connect-details.md): reworded here, the page would
//! say only the raw text, so the guard holds the two to each other. The
//! websocket's close text and the proxy-open timeout have their guard in
//! `socket.rs` (`the_page_reads_a_lost_connection_as_this_crate_writes_it`),
//! and a login past its deadline is core's to word (its `page_spellings`).

const PAGE: &str = include_str!("../../static/input.mjs");

#[test]
fn the_page_reads_a_proxy_with_no_policy_frame_by_its_words() {
    let words = remo_wasm::policy::NO_POLICY_FRAME;
    let prefix = words.split(" (").next().unwrap_or(words);
    assert!(PAGE.contains(prefix), "explainFailure reads {prefix:?}");
}

#[test]
fn the_page_reads_a_deactivated_session_by_its_words() {
    let words = "session deactivated by server";
    assert!(
        include_str!("../src/events.rs").contains(&format!("TaskEnd::Deactivated => \"{words}\""))
    );
    assert!(PAGE.contains(words), "explainFailure reads {words:?}");
}

/// A session the remote desktop closed in order, an MCS Disconnect Provider
/// Ultimatum or a TLS close_notify with no Set Error Info before it, ends
/// the session's loop with core's `RdpError::Closed`, which the wasm writes
/// after its `RDP event error: `, and the card reads that whole text as an
/// end nobody did wrong (R1-48 of docs/audit/2026-11-06-release-review/).
/// The words are taken from the two crates' own code, so a rewording on
/// either side fails here, where the card would show a red Couldn't connect
/// over the raw text again.
#[test]
fn the_page_reads_a_session_the_server_closed_by_its_words() {
    let words = remo_wasm::events::TaskEnd::EventError(remo_core::RdpError::Closed).reason();
    assert!(PAGE.contains(&words), "explainFailure reads {words:?}");
}

/// The page decodes at most as many surfaces as core holds at once
/// (`MAX_SURFACE_DECODERS` in `static/input.mjs`, core's private
/// `MAX_SURFACES` in `protocol/rdpgfx`): core tells the page of no deleted
/// surface, so a surface past core's bound is one core deleted (Q2-02 of
/// docs/audit/2026-11-06-release-review/). Read from both sources, since
/// core does not export its bound.
#[test]
fn the_page_holds_no_more_surfaces_than_core() {
    let core = include_str!("../../remo-core/src/protocol/rdpgfx/mod.rs");
    let value = |text: &str, prefix: &str| -> Option<String> {
        let rest = text.split(prefix).nth(1)?;
        Some(rest.split(';').next()?.trim().to_string())
    };
    let ours = value(core, "const MAX_SURFACES: usize = ");
    let page = value(PAGE, "export const MAX_SURFACE_DECODERS = ");
    assert!(ours.is_some(), "core's MAX_SURFACES is found");
    assert_eq!(
        page, ours,
        "the page's MAX_SURFACE_DECODERS is core's MAX_SURFACES"
    );
}

/// The sizes the page offers for a connection's Largest text
/// (`CLIPBOARD_LIMITS` in `static/store.mjs`, in mebibytes) begin at the
/// limit a login has when the page names none and end at the most core
/// lets one be (docs/design/2026-11-23-a-paste-in-slices.md, 14): a first
/// size other than core's default would be a setting that says one thing
/// while an entry without it does another, and a last one past core's
/// ceiling a choice `connect()` refuses.
#[test]
fn the_pages_text_limits_begin_at_cores_default_and_end_at_its_ceiling() {
    let store = include_str!("../../static/store.mjs");
    let list = store
        .split("export const CLIPBOARD_LIMITS = [")
        .nth(1)
        .and_then(|rest| rest.split("];").next())
        .expect("the page's CLIPBOARD_LIMITS is found");
    let mib: Vec<usize> = list
        .split(',')
        .map(|n| n.trim().parse().expect("a whole number of mebibytes"))
        .collect();
    assert!(mib.windows(2).all(|pair| pair[0] < pair[1]), "{mib:?}");
    assert_eq!(
        mib.first().map(|n| n << 20),
        Some(remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES)
    );
    assert_eq!(
        mib.last().map(|n| n << 20),
        Some(remo_core::MAX_CLIPBOARD_TEXT_BYTES)
    );
}

/// The page knows from a text's length whether the wasm will take it in
/// pieces (`OFFER_PIECES_UNITS` in `static/input.mjs`): it leaves such a
/// text uncounted and unmeasured in the paste event's task, and it is the
/// wasm's own rule (`paste::in_pieces`) that decides
/// (docs/design/2026-11-23-a-paste-in-slices.md, 12).
#[test]
fn the_page_knows_a_text_taken_in_pieces_by_the_wasms_rule() {
    let units: u32 = PAGE
        .split("export const OFFER_PIECES_UNITS = ")
        .nth(1)
        .and_then(|rest| rest.split(';').next())
        .and_then(|n| n.trim().parse().ok())
        .expect("the page's OFFER_PIECES_UNITS is found");
    assert!(remo_wasm::paste::in_pieces(units));
    assert!(!remo_wasm::paste::in_pieces(units - 1));
}

/// The page knows an image whose answer leaves in slices by core's own
/// slice (`PASTE_SLICE_BYTES` in `static/input.mjs`): the keys of its
/// paste are held until it has left
/// (docs/design/2026-11-24-a-text-that-arrives-late.md, 10).
#[test]
fn the_page_knows_an_image_past_one_slice_by_cores_slice() {
    let bytes: usize = PAGE
        .split("export const PASTE_SLICE_BYTES = ")
        .nth(1)
        .and_then(|rest| rest.split(';').next())
        .and_then(|n| n.trim().parse().ok())
        .expect("the page's PASTE_SLICE_BYTES is found");
    assert_eq!(bytes, remo_core::CLIPBOARD_SLICE_BYTES);
}

/// A paste of the text the remote clipboard holds offered already sends
/// nothing, and the page lets its keys go by where that offer's answer
/// stands, `{ kind: 'offer', outcome: 'still-offered', leaving, answered,
/// asked }`
/// (docs/design/2026-12-11-an-offer-sent-once.md): the spelling and the keys
/// are taken from the wasm's one place, so that a rewording on either side
/// fails here, where a paste's keys would go while its text still crosses,
/// and Statistics would count the paste as refused.
#[test]
fn the_page_reads_an_offer_still_offered_by_its_words() {
    use remo_core::ClipboardOffer;
    use remo_wasm::events::{clipboard_fields, offer_outcome, ClipboardReport, HeldOffer};
    let spelled = offer_outcome(&ClipboardOffer::StillOffered);
    let read = format!("event.outcome === '{spelled}'");
    assert!(PAGE.contains(&read), "pasteHold reads {spelled:?}");
    let store = include_str!("../../static/store.mjs");
    assert!(
        store.contains(&format!("ev.outcome === '{spelled}'")),
        "clipboardTally counts {spelled:?}"
    );
    let fields = clipboard_fields(&ClipboardReport::Offer {
        outcome: ClipboardOffer::StillOffered,
        bytes: 0,
        image: false,
        files: false,
        clear: false,
        held: Some(HeldOffer {
            leaving: true,
            answered: true,
            asked: true,
        }),
    });
    for key in ["leaving", "answered", "asked"] {
        assert!(
            fields.iter().any(|(said, _)| *said == key),
            "the wasm says {key:?}"
        );
        assert!(
            PAGE.contains(&format!("event.{key} === true")),
            "pasteHold reads {key:?}"
        );
    }
}

/// The page knows a panic by the line the panic hook writes, at `error`
/// under the wasm's own source in its step sink (`wasmPanicked` in
/// `static/input.mjs`): all it hears of one, after which it ends the
/// session and says to reload (Q1-07 of
/// docs/audit/2026-11-06-release-review/).
#[test]
fn the_page_reads_a_panic_by_its_words() {
    let line = remo_wasm::panic_hook::panic_line(None, 0);
    let page = "const WASM_PANICKED = '";
    let words = PAGE
        .split(page)
        .nth(1)
        .and_then(|rest| rest.split('\'').next())
        .expect("the page's WASM_PANICKED");
    assert!(line.starts_with(words), "{line:?} starts with {words:?}");
    assert_eq!(
        remo_wasm::logger::sink_record("remo_wasm::panic_hook", log::Level::Error),
        Some(("error", "wasm")),
        "the hook's line reaches the sink as the page reads it"
    );
    assert!(
        include_str!("../src/panic_hook.rs").contains("log::error!(\"{line}\");"),
        "the hook writes its line at error from its own module"
    );
}

/// The page draws the speaker on once the server agreed an audio format,
/// which the wasm says as `onStatus('audio', 'agreed')` (RD-14 of
/// docs/audit/2026-11-06-release-review/): both words taken from the one
/// place the wasm makes them, so a rewording on either side fails here,
/// where the speaker would stay "not set up" for ever.
#[test]
fn the_page_reads_an_agreed_audio_format_by_its_words() {
    let page = include_str!("../../static/index.html");
    let (state, detail) = remo_wasm::events::audio_status(true);
    assert!(
        page.contains(&format!("state === '{state}'")),
        "onStatus reads {state:?}"
    );
    assert!(
        page.contains(&format!("detail === '{detail}'")),
        "onStatus reads {detail:?}"
    );
}

/// What the wasm says of the one program a session opened
/// (`program_status`), each word of which the page acts on, and core's
/// names for a refusal, each of which the card has words for but the two
/// that say no more than that it failed
/// (docs/design/2026-12-28-one-program-in-the-tab.md, 5).
#[test]
fn the_page_reads_what_becomes_of_a_program_by_its_words() {
    use remo_core::{ProgramEvent, ProgramRefusal};
    let said = |event| remo_wasm::events::program_status(event).expect("a word").1;
    for event in [
        ProgramEvent::Started { already: true },
        ProgramEvent::Shown,
        ProgramEvent::Closed,
    ] {
        let word = said(event);
        assert!(PAGE.contains(&format!("word === '{word}'")), "{word}");
    }
    for why in [
        ProgramRefusal::NotReady,
        ProgramRefusal::NotAllowed,
        ProgramRefusal::NotFound,
        ProgramRefusal::SessionLocked,
    ] {
        let word = said(ProgramEvent::Refused(why));
        let name = word.strip_prefix("refused:").expect("a refusal");
        assert!(
            PAGE.contains(&format!("'{name}': `")) || PAGE.contains(&format!("'{name}': '")),
            "{name}"
        );
    }
}
