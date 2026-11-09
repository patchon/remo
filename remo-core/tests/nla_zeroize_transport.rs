#![expect(
    unsafe_code,
    reason = "test code of its own: a scanning allocator or a raw read over bytes the test filled, each block with its SAFETY comment; the workspace denies unsafe so a new block is argued for"
)]
//! SEC-18-TRANSPORT, the behavioural half: the Client Info PDU
//! (MS-RDPBCGR 2.2.1.11) carries the account password in cleartext
//! UTF-16LE, and every copy the send path makes of it has to be wiped before
//! its buffer reaches the allocator's free list.
//!
//! `client_info_zeroize_heap.rs` watches that PDU while `client.rs` builds it
//! and closes its window the moment the frame reaches `Transport::send`.
//! Below that point the PDU is copied three more times -- `McsClient::send_data`
//! prepends the Send Data Request header, `X224::send` the Data TPDU header,
//! `Tpkt::send` the TPKT header, each into a fresh buffer. This file opens its
//! window at the top of that path and keeps it open until the path has
//! returned, so what it watches is exactly the three copies the other file
//! leaves out. It carries the `nla_zeroize_` prefix the rest of the SEC-18
//! heap tests are named with.
//!
//! A third phase sends a frame that is not the Client Info PDU and asserts
//! the opposite: its bytes do reach the free list. The wipe is conditional on
//! purpose -- an unconditional one would memset every input event, frame ack
//! and channel reply on the way out, and there is no benchmark to say
//! what that costs -- and a condition nothing pins is a condition that can be
//! dropped by accident.
//!
//! The method is the one `nla_zeroize_heap.rs` established: a global allocator
//! reads every block back just before it is handed to the system allocator,
//! which is the one place the question can be asked -- the bytes are still
//! mapped there, so what is left in them is exactly what the next allocation,
//! a core dump or the swap file would show. `realloc` is deliberately left to
//! the `GlobalAlloc` default of alloc-copy-dealloc, so a buffer that grew
//! while it was filled is scanned as well: the block it abandoned is freed
//! with the bytes it held still in it, and no wipe of the finished value
//! reaches that.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use async_trait::async_trait;
use remo_core::error::RdpError;
use remo_core::protocol::t125::mcs::McsClient;
use remo_core::protocol::tpkt::Tpkt;
use remo_core::protocol::x224::X224;
use remo_core::protocol::Transport;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::RefCell;
use std::future::Future;
use std::mem::MaybeUninit;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::task::{Context, Poll, Waker};

/// The account password the PDU under test carries. Long enough that its
/// UTF-16 copy does not fit the first allocation of a `Vec` that is filled by
/// growing, which is what puts partial copies on the free list.
const PASSWORD: &str = "correct horse battery staple";

/// The first eight characters of [`PASSWORD`] in UTF-16LE. A copy of any part
/// of the password is as much of a leak as a copy of all of it, and a prefix
/// is what the smaller blocks a growing `Vec` abandons hold.
const PASSWORD_UTF16: &[u8] = b"c\0o\0r\0r\0e\0c\0t\0 \0";

const DOMAIN: &str = "Domain";
const USER: &str = "User";

const IO_CHANNEL: u16 = 1003;
const USER_CHANNEL: u16 = 1004;

/// TS_SECURITY_HEADER flags (MS-RDPBCGR 2.2.8.1.1.2.1): the Client Info PDU.
const SEC_INFO_PKT: u16 = 0x0040;
/// TS_SECURITY_HEADER flags (MS-RDPBCGR 2.2.8.1.1.2.1): the Client
/// Auto-Detect Response PDU (2.2.14.2), which `client.rs` also sends through
/// `McsClient::send_data` and which carries no credential.
const SEC_AUTODETECT_RSP: u16 = 0x2000;

/// The body of the frame the third phase sends. Nothing else in the process
/// holds these bytes on the heap, so finding them on the free list means the
/// send path left that frame alone.
const MARKER: &[u8] = b"not-client-info!";

// ── the scanning allocator ──────────────────────────────────────────────

static WATCHING: AtomicBool = AtomicBool::new(false);
static FREED_PASSWORD: AtomicBool = AtomicBool::new(false);
static FREED_MARKER: AtomicBool = AtomicBool::new(false);
static SCANNED: AtomicU64 = AtomicU64::new(0);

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
            SCANNED.fetch_add(1, Ordering::Relaxed);
            // SAFETY: `dealloc`'s contract is that `ptr` is a live allocation
            // of `layout.size()` bytes, which it still is until the
            // `System.dealloc` below, and `MaybeUninit<u8>` has the same
            // layout as `u8` and imposes no validity requirement, so this
            // slice is sound even where the block is uninitialized.
            let block =
                unsafe { std::slice::from_raw_parts(ptr.cast::<MaybeUninit<u8>>(), layout.size()) };
            if contains_uninit(block, PASSWORD_UTF16) {
                FREED_PASSWORD.store(true, Ordering::Relaxed);
            }
            if contains_uninit(block, MARKER) {
                FREED_MARKER.store(true, Ordering::Relaxed);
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
/// The spare capacity of a freed `Vec` is uninitialized, and no read can tell
/// the filled part from the rest here: `dealloc` is told a size, not a length.
/// Reading those bytes is what a core dump does and what every real allocator
/// permits -- the whole block is mapped, and the value read is whatever the
/// hardware holds -- but it is not a read the abstract machine justifies, so
/// this test is not sound under Miri and must not be run there.
fn contains_uninit(haystack: &[MaybeUninit<u8>], needle: &[u8]) -> bool {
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

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.len() >= needle.len() && haystack.windows(needle.len()).any(|w| w == needle)
}

// ── transport ───────────────────────────────────────────────────────────

type Sent = Rc<RefCell<Vec<Vec<u8>>>>;

/// Records every frame the client writes and reads nothing back. The
/// recording is allocated while the watch is open and kept alive past it on
/// purpose: it is the wire, the one copy of the PDU that is meant to exist,
/// and a block that is never freed is never scanned.
struct Sink {
    sent: Sent,
}

#[async_trait(?Send)]
impl Transport for Sink {
    async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
        self.sent.borrow_mut().push(data.to_vec());
        Ok(())
    }

    async fn recv_exact(&mut self, _n: usize) -> Result<Vec<u8>, RdpError> {
        Err(RdpError::Closed)
    }

    async fn close(&mut self) {}

    async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
        Ok(Vec::new())
    }
}

/// `Sink` never pends, so one poll runs a send to completion.
fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => unreachable!("Sink never pends"),
    }
}

// ── the PDU under test ──────────────────────────────────────────────────

/// TS_INFO_PACKET plus TS_EXTENDED_INFO_PACKET with every variable field
/// empty (MS-RDPBCGR 2.2.1.11.1.1, 2.2.1.11.1.1.1 -- the structures inside
/// the PDU, which is 2.2.1.11), as `client.rs` builds it:
/// 4 security header, 18 fixed TS_INFO_PACKET, 10 for the five null
/// terminators, 190 extended.
const CLIENT_INFO_FIXED_LEN: usize = 4 + 18 + 10 + 190;

fn utf16_le(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// A Client Info PDU shaped exactly like the one `client.rs` sends
/// (MS-RDPBCGR 2.2.1.11): TS_SECURITY_HEADER with SEC_INFO_PKT, then
/// TS_INFO_PACKET with the password inline in UTF-16LE, then an all-zero
/// TS_EXTENDED_INFO_PACKET. What the scan cares about is the header the send
/// path recognises it by and the password bytes inside it.
fn client_info_pdu(domain: &str, user: &str, password: &str) -> Vec<u8> {
    let (domain, user, password) = (utf16_le(domain), utf16_le(user), utf16_le(password));
    let total = CLIENT_INFO_FIXED_LEN + domain.len() + user.len() + password.len();
    let mut pdu = Vec::with_capacity(total);
    pdu.extend_from_slice(&SEC_INFO_PKT.to_le_bytes());
    pdu.extend_from_slice(&0u16.to_le_bytes()); // flagsHi
    pdu.extend_from_slice(&0u32.to_le_bytes()); // CodePage
    pdu.extend_from_slice(&0x0002_013Bu32.to_le_bytes()); // flags, the builder's with a password
    pdu.extend_from_slice(&(domain.len() as u16).to_le_bytes()); // cbDomain
    pdu.extend_from_slice(&(user.len() as u16).to_le_bytes()); // cbUserName
    pdu.extend_from_slice(&(password.len() as u16).to_le_bytes()); // cbPassword
    pdu.extend_from_slice(&0u16.to_le_bytes()); // cbAlternateShell
    pdu.extend_from_slice(&0u16.to_le_bytes()); // cbWorkingDir
    for field in [&domain, &user, &password] {
        pdu.extend_from_slice(field);
        pdu.extend_from_slice(&[0, 0]); // null terminator
    }
    pdu.extend_from_slice(&[0, 0]); // alternateShell
    pdu.extend_from_slice(&[0, 0]); // workingDir
    pdu.resize(total, 0); // TS_EXTENDED_INFO_PACKET
    pdu
}

/// A frame short enough for the one-byte PER length of a Send Data Request
/// (T.125, and `McsClient::send_data`). No real Client Info PDU is this
/// short, but the length form decides where the security header sits, and a
/// send path that only wipes behind the two-byte form is still a leak.
fn short_secret_frame() -> Vec<u8> {
    let mut frame = Vec::new();
    frame.extend_from_slice(&SEC_INFO_PKT.to_le_bytes());
    frame.extend_from_slice(&0u16.to_le_bytes()); // flagsHi
    frame.extend_from_slice(PASSWORD_UTF16);
    assert!(frame.len() < 128, "the one-byte PER length form");
    frame
}

/// A frame with a TS_SECURITY_HEADER whose flags are SEC_AUTODETECT_RSP, so
/// the send path's three checks all answer "not Client Info" (bit 6 clear),
/// carrying [`MARKER`] where a credential would sit.
fn not_client_info_frame() -> Vec<u8> {
    let mut frame = Vec::new();
    frame.extend_from_slice(&SEC_AUTODETECT_RSP.to_le_bytes());
    frame.extend_from_slice(&0u16.to_le_bytes()); // flagsHi
    frame.extend_from_slice(MARKER);
    frame
}

// ── the test ────────────────────────────────────────────────────────────

/// The only test in this file on purpose: `WATCHING` is process-wide, so a
/// second test running in parallel would have its allocations scanned too.
/// The phases below run in sequence for the same reason.
#[test]
fn the_send_path_frees_no_readable_password() {
    let sent: Sent = Rc::default();
    let mut mcs = McsClient::new(X224::new(Tpkt::new(Sink { sent: sent.clone() })));
    mcs.user_channel = USER_CHANNEL;
    mcs.set_io_channel(IO_CHANNEL);

    // built before the watch opens: this is the caller's own copy, which
    // `client.rs` already wipes and `client_info_zeroize_heap.rs` guards
    let pdu = client_info_pdu(DOMAIN, USER, PASSWORD);
    assert!(
        contains(&pdu, PASSWORD_UTF16),
        "the PDU must carry the password for this test to mean anything"
    );
    assert!(pdu.len() >= 128, "the two-byte PER length form");

    WATCHING.store(true, Ordering::Relaxed);
    block_on(mcs.send_data(IO_CHANNEL, &pdu)).expect("Sink accepts the frame");
    WATCHING.store(false, Ordering::Relaxed);

    assert!(
        SCANNED.load(Ordering::Relaxed) > 0,
        "the watch saw no deallocation at all"
    );
    assert!(
        !FREED_PASSWORD.load(Ordering::Relaxed),
        "a freed buffer still held the UTF-16 password after the Client Info PDU was sent"
    );

    let short = short_secret_frame();
    WATCHING.store(true, Ordering::Relaxed);
    block_on(mcs.send_data(IO_CHANNEL, &short)).expect("Sink accepts the frame");
    WATCHING.store(false, Ordering::Relaxed);

    assert!(
        !FREED_PASSWORD.load(Ordering::Relaxed),
        "a freed buffer still held the UTF-16 password after the one-byte PER length frame"
    );

    // the conditionality the two phases above rest on: a frame that is not
    // the Client Info PDU is not wiped, so its bytes do reach the free list.
    // If this ever fails, the wipe has become unconditional -- which may be
    // the right call, but it is a decision with a cost, not a detail.
    let plain = not_client_info_frame();
    WATCHING.store(true, Ordering::Relaxed);
    block_on(mcs.send_data(IO_CHANNEL, &plain)).expect("Sink accepts the frame");
    WATCHING.store(false, Ordering::Relaxed);

    assert!(
        FREED_MARKER.load(Ordering::Relaxed),
        "a frame that is not the Client Info PDU was wiped on the way out"
    );
    assert!(
        !FREED_PASSWORD.load(Ordering::Relaxed),
        "a freed buffer still held the UTF-16 password after the frame that carries no credential"
    );

    // the wire itself: TPKT header, X.224 Data TPDU, Send Data Request, and
    // the password still in the bytes that went out
    let sent = sent.borrow();
    assert_eq!(sent.len(), 3, "frames sent: {}", sent.len());
    let frame = &sent[0];
    assert_eq!(&frame[..2], &[0x03, 0x00], "TPKT version and reserved");
    assert_eq!(
        usize::from(u16::from_be_bytes([frame[2], frame[3]])),
        frame.len(),
        "TPKT length"
    );
    assert_eq!(&frame[4..7], &[0x02, 0xF0, 0x80], "X.224 Data TPDU");
    assert_eq!(frame[7], 25 << 2, "MCS Send Data Request");
    // 4 TPKT + 3 X.224 + 8 Send Data Request with the two-byte PER length
    assert_eq!(frame[15..], pdu, "the PDU reached the wire whole");
    assert!(contains(&sent[1], PASSWORD_UTF16));
    assert!(
        contains(&sent[2], MARKER),
        "the third frame reached the wire"
    );
}
