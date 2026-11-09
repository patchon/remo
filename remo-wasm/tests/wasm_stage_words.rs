//! The page's words for the login's stages are held to the names core
//! sends (docs/design/2026-10-30-connect-progress.md): `STAGE_WORDS` in
//! `static/store.mjs` has every name of `Stage::NAMES`, and no other, so a
//! stage core adds is never silent on the page and a word the page keeps for
//! a stage core dropped is noticed.

use remo_core::Stage;

#[test]
fn the_pages_stage_words_are_cores_stage_names() {
    let store = include_str!("../../static/store.mjs");
    let start = store
        .find("export const STAGE_WORDS = {")
        .expect("STAGE_WORDS in store.mjs");
    let body = &store[start..];
    let end = body.find("\n};").expect("the end of STAGE_WORDS");
    let keys: Vec<String> = body[..end]
        .lines()
        .skip(1)
        .filter_map(|line| {
            let line = line.trim();
            let key = line.split(':').next()?.trim().trim_matches('\'');
            (!key.is_empty()).then(|| key.to_string())
        })
        .collect();
    assert_eq!(
        keys,
        Stage::NAMES,
        "the page's STAGE_WORDS keys, in core's order"
    );
}
