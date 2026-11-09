#![expect(
    unsafe_code,
    reason = "test code of its own: a scanning allocator or a raw read over bytes the test filled, each block with its SAFETY comment; the workspace denies unsafe so a new block is argued for"
)]
//! SEC-18, the behavioural half: no buffer that held the cleartext password,
//! the cleartext TSCredentials or the ExportedSessionKey reaches the
//! allocator's free list still readable.
//!
//! `nla_zeroize.rs` only checks what a type promises in `Drop`, and the leaks
//! this catches were plain `Vec`s local to a function, which no type-level
//! assertion can see. Reading a block back in a global allocator just before
//! it is handed to the system allocator is the one place that question can be
//! asked: the bytes are still mapped there, so what is left in them is
//! exactly what the next allocation, a core dump or the swap file would show.
//!
//! The password phases watch a buffer that *grew*, not one that was merely
//! dropped: a `Vec` that reallocates while it is filled copies what it holds
//! so far into the new block and frees the old one untouched, so wrapping the
//! finished value in `Zeroizing` wipes the last copy only.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod nla_support;

use nla_support::{
    challenge_4_2_4_3, feed, poll_once, server_pub_key_auth, server_ts_request, FixedRng, Scripted,
    CLIENT_CHALLENGE, CLIENT_NONCE, RANDOM_SESSION_KEY,
};
use remo_core::protocol::nla::cssp::Cssp;
use remo_core::protocol::nla::ntlm::{ntowfv2, Ntlm, NtlmSecurity};
use std::alloc::{GlobalAlloc, Layout, System};
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicBool, Ordering};

/// Stands in for the sealed TSCredentials blob, which is domain || user ||
/// the UTF-16 cleartext password (MS-CSSP 2.2.1.2.1).
const CREDENTIALS: &[u8] = b"tscredentials-cleartext-password";

/// Stands in for the ExportedSessionKey the sealing and signing keys are
/// derived from (MS-NLMP 3.4.5.2).
const SESSION_KEY: [u8; 16] = *b"exported-sesskey";

/// The account password the NLA phases log in with. Long enough that the
/// UTF-16 copy of it does not fit a `Vec`'s first allocation, which is what
/// puts partial copies on the free list.
const PASSWORD: &str = "correct horse battery staple";

/// The first eight characters of [`PASSWORD`] in UTF-16LE. A copy of any
/// part of the password is as much of a leak as a copy of all of it, and a
/// prefix is what the smaller blocks a growing `Vec` abandons hold.
const PASSWORD_UTF16: &[u8] = b"c\0o\0r\0r\0e\0c\0t\0 \0";

/// The TLS public key CredSSP binds to (MS-CSSP 3.1.5), any bytes.
const PUB_KEY: [u8; 24] = [0xC0; 24];

static WATCHING: AtomicBool = AtomicBool::new(false);
static FREED_CREDENTIALS: AtomicBool = AtomicBool::new(false);
static FREED_SESSION_KEY: AtomicBool = AtomicBool::new(false);
static FREED_PASSWORD: AtomicBool = AtomicBool::new(false);

struct ScanOnFree;

// SAFETY: both methods forward to `System` unchanged, so the allocator
// contract is `System`'s. The added read happens before the block is freed,
// over the pointer and length `dealloc`'s own caller guarantees, and it
// allocates nothing itself (relaxed atomics and a hand-rolled search), so it
// cannot re-enter the allocator. `realloc` is deliberately left to the
// default alloc-copy-dealloc so a buffer that grew is scanned as well.
unsafe impl GlobalAlloc for ScanOnFree {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: `layout` comes from our caller, who owes `alloc` its
        // validity, and is passed through untouched.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if WATCHING.load(Ordering::Relaxed) {
            // SAFETY: `dealloc`'s contract is that `ptr` is a live allocation
            // of `layout.size()` bytes, which it still is until the
            // `System.dealloc` below, and `MaybeUninit<u8>` has the same
            // layout as `u8` and imposes no validity requirement, so this
            // slice is sound even where the block is uninitialized.
            let block =
                unsafe { std::slice::from_raw_parts(ptr.cast::<MaybeUninit<u8>>(), layout.size()) };
            if contains(block, CREDENTIALS) {
                FREED_CREDENTIALS.store(true, Ordering::Relaxed);
            }
            if contains(block, &SESSION_KEY) {
                FREED_SESSION_KEY.store(true, Ordering::Relaxed);
            }
            if contains(block, PASSWORD_UTF16) {
                FREED_PASSWORD.store(true, Ordering::Relaxed);
            }
        }
        // SAFETY: `ptr` and `layout` are passed through untouched, and the
        // read above left the allocation as it found it.
        unsafe { System.dealloc(ptr, layout) }
    }
}

/// Substring search that allocates nothing, because it runs inside the
/// allocator.
///
/// The spare capacity of a freed `Vec` or `String` is uninitialized, and no
/// read can tell the filled part from the rest here: `dealloc` is told a size,
/// not a length. Reading those bytes is what a core dump does and what every
/// real allocator permits -- the whole block is mapped, and the value read is
/// whatever the hardware holds -- but it is not a read the abstract machine
/// justifies, so this test is not sound under Miri and must not be run there.
fn contains(haystack: &[MaybeUninit<u8>], needle: &[u8]) -> bool {
    haystack.len() >= needle.len()
        && haystack.windows(needle.len()).any(|w| {
            w.iter().zip(needle).all(|(h, n)| {
                // SAFETY: see above -- `h` points into a mapped block that is
                // about to be freed; the byte may be uninitialized, which is
                // exactly the case this test has to look at.
                unsafe { h.assume_init() == *n }
            })
        })
}

#[global_allocator]
static ALLOCATOR: ScanOnFree = ScanOnFree;

/// The only test in this file on purpose: `WATCHING` is process-wide, so a
/// second test running in parallel would have its allocations scanned too.
/// The phases below run in sequence for the same reason.
#[test]
fn nla_frees_no_readable_password_or_session_key() {
    // allocated before the watch starts and dropped after it ends: this copy
    // is the caller's plaintext, not one of the copies under test
    let message = CREDENTIALS.to_vec();

    // sealing a message under the ExportedSessionKey (MS-NLMP 3.4.5.2)
    WATCHING.store(true, Ordering::Relaxed);
    let mut security = NtlmSecurity::new(&SESSION_KEY);
    let sealed = security.gss_encrypt(&message);
    drop(security);
    WATCHING.store(false, Ordering::Relaxed);
    assert_eq!(sealed.len(), 16 + message.len());
    assert!(
        !FREED_SESSION_KEY.load(Ordering::Relaxed),
        "a freed buffer still held the ExportedSessionKey"
    );
    assert!(
        !FREED_CREDENTIALS.load(Ordering::Relaxed),
        "a freed buffer still held the cleartext TSCredentials"
    );

    // NTOWFv2 (MS-NLMP 3.3.2), the one place the password itself is hashed
    WATCHING.store(true, Ordering::Relaxed);
    let key = ntowfv2(PASSWORD, "User", "Domain");
    WATCHING.store(false, Ordering::Relaxed);
    assert_eq!(key.len(), 16);
    assert!(
        !FREED_PASSWORD.load(Ordering::Relaxed),
        "a freed buffer still held the UTF-16 password after NTOWFv2"
    );

    // the whole CredSSP exchange, which ends in the TSCredentials this file
    // is named for (MS-CSSP 2.2.1.2.1)
    let (transport, inbox, sent) = Scripted::new();
    WATCHING.store(true, Ordering::Relaxed);
    let ntlm = Ntlm::with_rng_and_clock(
        "Domain",
        "User",
        PASSWORD,
        Box::new(FixedRng(
            [
                &CLIENT_CHALLENGE[..],
                &RANDOM_SESSION_KEY[..],
                &CLIENT_NONCE[..],
            ]
            .concat(),
        )),
        Box::new(|| [0; 8]),
    );
    let mut cssp = Cssp::with_ntlm(transport, ntlm);
    feed(&inbox, &server_ts_request(6, &challenge_4_2_4_3(), &[]));
    feed(
        &inbox,
        &server_ts_request(
            6,
            &[],
            &server_pub_key_auth(&RANDOM_SESSION_KEY, &PUB_KEY, &CLIENT_NONCE),
        ),
    );
    let mut fut = Box::pin(cssp.authenticate(&PUB_KEY));
    let done = poll_once(&mut fut);
    drop(fut);
    drop(cssp);
    WATCHING.store(false, Ordering::Relaxed);

    match done {
        std::task::Poll::Ready(result) => result.expect("CredSSP exchange completes"),
        std::task::Poll::Pending => panic!("CredSSP exchange did not finish"),
    }
    assert_eq!(
        sent.borrow().len(),
        3,
        "negotiate, authenticate, credentials"
    );
    assert!(
        !FREED_PASSWORD.load(Ordering::Relaxed),
        "a freed buffer still held the UTF-16 password after the CredSSP exchange"
    );
}
