// Native-only: these use proptest or read the crate's own sources. The
// browser tests are the `*_browser.rs` files, run by `wasm-pack test`.
#![cfg(not(target_arch = "wasm32"))]

//! Property tests for the Annex B to AVCC rewrite (WASM-07). These are the
//! `static/input.test.mjs` fuzz rounds for `annexBToAvcc`, carried over with
//! the conversion: whatever the stream holds, the rewrite must not panic and
//! must reproduce the frame's NAL units, each behind its own length.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use proptest::prelude::*;
use remo_wasm::avc::annexb_to_avcc;

/// Random bytes with start codes (`00 00 01` / `00 00 00 01`) sprinkled in,
/// so the scan sees realistic frames as well as noise.
fn annexb_frame() -> impl Strategy<Value = Vec<u8>> {
    (
        prop::collection::vec(any::<u8>(), 0..96),
        prop::collection::vec((any::<usize>(), any::<bool>()), 0..4),
    )
        .prop_map(|(mut bytes, codes)| {
            for (at, four) in codes {
                if bytes.len() < 5 {
                    break;
                }
                let at = at % (bytes.len() - 4);
                bytes[at] = 0;
                bytes[at + 1] = 0;
                if four {
                    bytes[at + 2] = 0;
                    bytes[at + 3] = 1;
                } else {
                    bytes[at + 2] = 1;
                }
            }
            bytes
        })
}

/// Read back what the page's decoder reads: a 4-byte big-endian length, then
/// that many bytes, until the buffer ends. `None` when the buffer is not
/// exactly a sequence of those.
fn avcc_nals(avcc: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut nals = Vec::new();
    let mut p = 0;
    while p < avcc.len() {
        let len = u32::from_be_bytes(*avcc.get(p..p + 4)?.first_chunk::<4>()?) as usize;
        p += 4;
        nals.push(avcc.get(p..p + len)?.to_vec());
        p += len;
    }
    Some(nals)
}

proptest! {
    #[test]
    fn annexb_to_avcc_is_exactly_the_length_prefixed_nals(frame in annexb_frame()) {
        let avcc = annexb_to_avcc(frame.clone());
        let nals = avcc_nals(&avcc).expect("every output is length-delimited");
        // No NAL is empty, and every one of them is a run of bytes the
        // frame itself holds: the rewrite replaces start codes and invents
        // nothing.
        for nal in &nals {
            prop_assert!(!nal.is_empty());
            prop_assert!(frame.windows(nal.len()).any(|w| w == nal.as_slice()));
        }
        let payload: usize = nals.iter().map(Vec::len).sum();
        prop_assert_eq!(avcc.len(), payload + 4 * nals.len());
    }
}

/// The seed proptest once found (`wasm_page_avc.proptest-regressions`),
/// pinned as CLAUDE.md asks of a seed that found a defect: start codes
/// among zero bytes, the last at the frame's end.
#[test]
fn the_seed_proptest_found_is_exactly_its_length_prefixed_nals() {
    let frame = vec![
        0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 1, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    let avcc = annexb_to_avcc(frame.clone());
    let nals = avcc_nals(&avcc).expect("every output is length-delimited");
    for nal in &nals {
        assert!(!nal.is_empty());
        assert!(frame.windows(nal.len()).any(|w| w == nal.as_slice()));
    }
    let payload: usize = nals.iter().map(Vec::len).sum();
    assert_eq!(avcc.len(), payload + 4 * nals.len());
}
