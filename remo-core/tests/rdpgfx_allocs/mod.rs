#![expect(
    unsafe_code,
    reason = "a counting allocator for the tests that share this module, each block with its SAFETY comment; the workspace denies unsafe so a new block is argued for"
)]
//! A counting global allocator, shared by the rdpgfx allocation tests
//! (CP-10 in `rdpgfx_copies.rs`) through
//! `#[path]`, the way `core_rdpgfx_wire` is shared.
//!
//! Those tests pin how many frame-sized buffers one command costs, which is
//! deterministic where a timing would not be. Counting in the allocator sees
//! every path `process` takes, including the ones inside private helpers.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

/// Counts allocations whose size is at least `THRESHOLD` bytes; a test sets
/// the threshold to the buffer size it cares about so small bookkeeping (the
/// PDU bytes, the ZGFX output, the `Bitmap` structs) is never counted.
struct CountLargeAllocs;

static THRESHOLD: AtomicUsize = AtomicUsize::new(usize::MAX);
static LARGE_ALLOCS: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every method forwards the same layout (and pointer) to `System`,
// which upholds the `GlobalAlloc` contract; the counters are atomics and
// never allocate, so the allocator does not re-enter itself.
unsafe impl GlobalAlloc for CountLargeAllocs {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: as above.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: as above.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // A grow that has to move counts as an allocation of the new size; one
        // that stays put does not allocate, but `System` does not say which
        // happened, so count the request. `crop_bgra` only ever shrinks or
        // pads a buffer it already owns, and the tests below assert the count
        // that produces either way.
        count(new_size);
        // SAFETY: as above.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

fn count(size: usize) {
    if size >= THRESHOLD.load(Ordering::Relaxed) {
        LARGE_ALLOCS.fetch_add(1, Ordering::Relaxed);
    }
}

#[global_allocator]
static ALLOC: CountLargeAllocs = CountLargeAllocs;

/// The threshold and the counter are process-wide, so a test holds this for
/// its whole body — its setup allocates frame-sized buffers too, and while
/// another test is counting those would land in that test's total.
static SERIAL: Mutex<()> = Mutex::new(());

/// Take the lock that serialises the tests in one of these files. A test
/// whose counter assertions matter holds it from its first allocation.
pub fn serial() -> MutexGuard<'static, ()> {
    // A panicking test poisons the lock but leaves no shared state behind:
    // `counting` resets both counters before it returns a count.
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// Run `f` and return its value together with the number of allocations of
/// at least `threshold` bytes it made. The caller holds [`serial`].
pub fn counting<T>(threshold: usize, f: impl FnOnce() -> T) -> (T, usize) {
    THRESHOLD.store(threshold, Ordering::SeqCst);
    LARGE_ALLOCS.store(0, Ordering::SeqCst);
    let value = f();
    let n = LARGE_ALLOCS.load(Ordering::SeqCst);
    THRESHOLD.store(usize::MAX, Ordering::SeqCst);
    (value, n)
}
