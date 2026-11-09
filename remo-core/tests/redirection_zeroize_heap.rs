#![expect(
    unsafe_code,
    reason = "test code of its own: a scanning allocator that reads a block before it is freed, each block with its SAFETY comment; the workspace denies unsafe so a new block is argued for"
)]
//! SEC-022, the behavioural half: a Server Redirection PDU's one-time
//! credential, its user name and its password as text and as the bytes RDSTLS
//! hands back, is wiped when the parsed value is dropped, so no freed block
//! holds it readable. `nla_zeroize.rs` checks what the type promises;
//! cargo-mutants (2026-10-30) showed that a `Drop` that wiped nothing passed
//! every test, since none read the heap. The one test here, on purpose:
//! `WATCHING` is process-wide.

use remo_core::testing::redirection;
use remo_core::ServerRedirection;
use std::alloc::{GlobalAlloc, Layout, System};
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const USER: &str = "grd-user-9C1D-marker";
const PASSWORD: &str = "one-time-7F3A-marker";

static WATCHING: AtomicBool = AtomicBool::new(false);
static FREED_SECRET: AtomicBool = AtomicBool::new(false);
static SCANNED: AtomicU64 = AtomicU64::new(0);

struct ScanOnFree;

// SAFETY: both methods forward to `System` unchanged, so the allocator
// contract is `System`'s. The added read happens before the block is freed,
// over the pointer and length `dealloc`'s own caller guarantees, and it
// allocates nothing itself (relaxed atomics and a hand-rolled search), so it
// cannot re-enter the allocator.
unsafe impl GlobalAlloc for ScanOnFree {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: `layout` comes from our caller, who owes `alloc` its
        // validity, and is passed through untouched.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if WATCHING.load(Ordering::Relaxed) {
            SCANNED.fetch_add(1, Ordering::Relaxed);
            // SAFETY: `dealloc`'s contract is that `ptr` is a live allocation
            // of `layout.size()` bytes, which it still is until the
            // `System.dealloc` below, and `MaybeUninit<u8>` has the same
            // layout as `u8` and imposes no validity requirement.
            let block =
                unsafe { std::slice::from_raw_parts(ptr.cast::<MaybeUninit<u8>>(), layout.size()) };
            for needle in [
                USER.as_bytes(),
                PASSWORD.as_bytes(),
                &utf16(PASSWORD),
                &utf16(USER),
            ] {
                if contains_uninit(block, needle) {
                    FREED_SECRET.store(true, Ordering::Relaxed);
                }
            }
        }
        // SAFETY: `ptr` and `layout` are passed through untouched, and the
        // read above left the allocation as it found it.
        unsafe { System.dealloc(ptr, layout) }
    }
}

/// The UTF-16LE spelling, as the PDU and `password_blob` carry it. Fixed
/// arrays, since nothing may allocate inside the allocator.
fn utf16(text: &str) -> [u8; 40] {
    let mut out = [0u8; 40];
    for (i, unit) in text.encode_utf16().take(20).enumerate() {
        out[2 * i..2 * i + 2].copy_from_slice(&unit.to_le_bytes());
    }
    out
}

/// Substring search that allocates nothing, because it runs inside the
/// allocator; the bytes may be uninitialized, which is exactly the case
/// this test has to look at (not sound under Miri, which this tree cannot
/// run).
fn contains_uninit(haystack: &[MaybeUninit<u8>], needle: &[u8]) -> bool {
    haystack.len() >= needle.len()
        && haystack.windows(needle.len()).any(|w| {
            w.iter().zip(needle).all(|(h, n)| {
                // SAFETY: see above -- `h` points into a mapped block that is
                // about to be freed.
                unsafe { h.assume_init() == *n }
            })
        })
}

#[global_allocator]
static ALLOCATOR: ScanOnFree = ScanOnFree;

#[test]
fn a_dropped_redirection_frees_no_readable_credential() {
    assert_eq!(USER.len(), 20);
    assert_eq!(PASSWORD.len(), 20);
    let frame = redirection(7, b"Cookie: msts=3640205228.15629.0000\r\n", USER, PASSWORD);
    let body = (0..frame.len())
        .find(|&p| ServerRedirection::parse(&frame[p..]).is_ok())
        .expect("the fixture parses at some offset");
    let parsed = ServerRedirection::parse(&frame[body..]).expect("the fixture");
    assert_eq!(parsed.username.as_deref(), Some(USER));
    assert_eq!(parsed.password.as_deref(), Some(PASSWORD));
    assert_eq!(
        parsed.password_blob.as_deref().map(|b| &b[..40]),
        Some(&utf16(PASSWORD)[..])
    );
    // The frame itself still holds the credential, as the wire did: it is
    // not freed inside the watch.
    WATCHING.store(true, Ordering::Relaxed);
    drop(parsed);
    WATCHING.store(false, Ordering::Relaxed);
    assert!(
        SCANNED.load(Ordering::Relaxed) >= 3,
        "the strings and the blob were freed"
    );
    assert!(
        !FREED_SECRET.load(Ordering::Relaxed),
        "a freed block still held the user name or the password"
    );
    drop(frame);
}
