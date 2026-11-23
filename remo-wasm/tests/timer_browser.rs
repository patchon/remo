//! Browser tests for `timer::next_task`: a turn of the page's event loop,
//! which `cargo test` has none of (docs/design/2026-11-23-a-paste-in-slices.md,
//! 6). What is held: it completes, again and again, and only in a later
//! task, so that what the page queued meanwhile, a timer here, has had its
//! turn by the time enough of them have gone by. The command is in the
//! crate's module docs, under "Browser tests".
#![cfg(target_arch = "wasm32")]

use remo_wasm::timer::{next_task, sleep, with_timeout};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
async fn a_breath_completes_every_time() {
    for turn in 0..200 {
        assert!(
            with_timeout(Duration::from_secs(5), next_task())
                .await
                .is_some(),
            "turn {turn} never came"
        );
    }
}

#[wasm_bindgen_test]
async fn other_tasks_run_between_breaths() {
    // A timer of 0 ms is a task of the event loop's: awaiting settled
    // promises alone would never let it run, and awaiting turns of the
    // loop does.
    let fired = Rc::new(Cell::new(false));
    wasm_bindgen_futures::spawn_local({
        let fired = Rc::clone(&fired);
        async move {
            sleep(Duration::ZERO).await;
            fired.set(true);
        }
    });
    let mut turns = 0;
    while !fired.get() {
        assert!(turns < 10_000, "the timer never ran between the turns");
        next_task().await;
        turns += 1;
    }
}
