#![expect(
    unsafe_code,
    reason = "test code of its own: a scanning allocator or a raw read over bytes the test filled, each block with its SAFETY comment; the workspace denies unsafe so a new block is argued for"
)]
//! SEC-18-CLIENTINFO, the behavioural half: the Client Info PDU
//! (MS-RDPBCGR 2.2.1.11) carries the account password in cleartext
//! UTF-16LE, and no buffer that held it may reach the allocator's free list
//! still readable.
//!
//! The method is the one `nla_zeroize_heap.rs` established: a global
//! allocator reads every block back just before it is handed to the system
//! allocator, which is the one place the question can be asked -- the bytes
//! are still mapped there, so what is left in them is exactly what the next
//! allocation, a core dump or the swap file would show.
//!
//! The window opens after CredSSP has finished and closes the moment the
//! Client Info frame reaches the transport, so what it watches is exactly
//! the assembly of that PDU: the UTF-16 copy of the password and the PDU
//! buffer itself, including every block that buffer would abandon if it grew
//! while being filled (a `Vec` that reallocates copies what it holds so far
//! into the new block and frees the old one untouched, so wrapping only the
//! finished value wipes the last copy alone).
//!
//! The window deliberately closes inside `Transport::send`, before the
//! buffers `McsClient::send_data`, `X224::send` and `Tpkt::send` built on the
//! way down are dropped, so the three copies they make of the same PDU are
//! freed outside it and this file never sees them. They are not freed unwiped
//! any more: SEC-18-TRANSPORT wipes each of them too, and
//! `nla_zeroize_transport.rs` is the file that watches that. Keeping this
//! window shut at the transport keeps this test about the assembly of the PDU
//! alone, so a failure here names the layer it came from.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod nla_support;

use async_trait::async_trait;
use nla_support::{
    challenge_4_2_4_3, client_nonce, hex, nego_token, ntlm_payload, server_pub_key_auth,
    server_ts_request,
};
use remo_core::protocol::nla::ntlm::{hmac_md5, ntowfv2, rc4_crypt};
use remo_core::protocol::Transport;
use remo_core::{Credentials, LoginOptions, RdpError, RdpSession};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::mem::MaybeUninit;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::task::{Context, Poll, Waker};

/// The account password this login uses. Long enough that its UTF-16 copy
/// does not fit the first allocation of a `Vec` that is filled by growing,
/// which is what puts partial copies on the free list.
const PASSWORD: &str = "correct horse battery staple";

/// The first eight characters of [`PASSWORD`] in UTF-16LE. A copy of any
/// part of the password is as much of a leak as a copy of all of it, and a
/// prefix is what the smaller blocks a growing `Vec` abandons hold.
const PASSWORD_UTF16: &[u8] = b"c\0o\0r\0r\0e\0c\0t\0 \0";

const DOMAIN: &str = "Domain";
const USER: &str = "User";

/// The TLS public key CredSSP binds to (MS-CSSP 3.1.5), any bytes.
const PUB_KEY: [u8; 24] = [0xC0; 24];

const IO_CHANNEL: u16 = 1003;
const USER_CHANNEL: u16 = 1004;
/// One id for each channel a default login asks for (rdpsnd, drdynvc): login
/// joins only ids that pair with a requested channel.
const CHANNELS: [u16; 2] = [1005, 1006];

// ── the scanning allocator ──────────────────────────────────────────────

static WATCHING: AtomicBool = AtomicBool::new(false);
static FREED_PASSWORD: AtomicBool = AtomicBool::new(false);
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
/// read can tell the filled part from the rest here: `dealloc` is told a
/// size, not a length. Reading those bytes is what a core dump does and what
/// every real allocator permits -- the whole block is mapped, and the value
/// read is whatever the hardware holds -- but it is not a read the abstract
/// machine justifies, so this test is not sound under Miri and must not be
/// run there.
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

type Inbox = Rc<RefCell<VecDeque<u8>>>;
type Sent = Rc<RefCell<Vec<Vec<u8>>>>;

/// Server bytes are queued in `inbox`, every client frame lands in `sent`; a
/// read the script does not cover pends (without a waker), so a single poll
/// runs the client as far as the script goes.
///
/// The frame that carries the cleartext password is the Client Info PDU and
/// nothing else on this wire: the CredSSP TSRequests carry the credentials
/// sealed. Recognising it by its content is what closes the watch window at
/// the exact instant the PDU has been built and handed on.
struct Watched {
    inbox: Inbox,
    sent: Sent,
}

#[async_trait(?Send)]
impl Transport for Watched {
    async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
        if contains(data, PASSWORD_UTF16) {
            WATCHING.store(false, Ordering::Relaxed);
        }
        self.sent.borrow_mut().push(data.to_vec());
        Ok(())
    }

    async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
        let inbox = self.inbox.clone();
        std::future::poll_fn(move |_| {
            let mut inbox = inbox.borrow_mut();
            if inbox.len() >= n {
                Poll::Ready(Ok(inbox.drain(..n).collect()))
            } else {
                Poll::Pending
            }
        })
        .await
    }

    async fn close(&mut self) {}

    async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
        Ok(PUB_KEY.to_vec())
    }
}

fn poll_once<F: Future>(fut: &mut Pin<Box<F>>) -> Poll<F::Output> {
    fut.as_mut().poll(&mut Context::from_waker(Waker::noop()))
}

// ── server side of the wire ─────────────────────────────────────────────

/// X.224 Connection Confirm selecting PROTOCOL_HYBRID, TPKT framed.
fn connection_confirm_hybrid() -> Vec<u8> {
    hex("03 00 00 13 0E D0 00 00 12 34 00 02 00 08 00 02 00 00 00")
}

/// What a server does with an AUTHENTICATE (MS-NLMP 3.3.2): recompute the
/// SessionBaseKey from the password and the NTProofStr the message carries,
/// then RC4-decrypt the ExportedSessionKey the client key-exchanged with it
/// (MS-NLMP 3.1.5.1.2).
fn server_exported_session_key(authenticate: &[u8]) -> Vec<u8> {
    let key = ntowfv2(PASSWORD, USER, DOMAIN);
    let nt = ntlm_payload(authenticate, 20);
    let session_base_key = hmac_md5(&key, &nt[..16]);
    rc4_crypt(&session_base_key, &ntlm_payload(authenticate, 52)).expect("RC4 key exchange")
}

fn tpkt(payload: &[u8]) -> Vec<u8> {
    let len = (payload.len() + 4) as u16;
    let mut frame = vec![0x03, 0x00, (len >> 8) as u8, len as u8];
    frame.extend_from_slice(payload);
    frame
}

fn x224_data(mcs: &[u8]) -> Vec<u8> {
    tpkt(&[&[0x02, 0xF0, 0x80], mcs].concat())
}

/// BER definite length, short or long form (X.690 8.1.3).
fn ber_len(len: usize) -> Vec<u8> {
    if len < 0x80 {
        vec![len as u8]
    } else {
        vec![0x82, (len >> 8) as u8, len as u8]
    }
}

/// MCS Connect Response with an SC_CORE and an SC_NET that assigns the I/O
/// channel and [`CHANNELS`] (MS-RDPBCGR 2.2.1.4).
fn connect_response() -> Vec<u8> {
    let mut gcc = vec![0x01, 0x0C, 0x08, 0x00, 0x04, 0x00, 0x08, 0x00]; // SC_CORE
    let mut net = vec![0x03, 0x0C];
    net.extend_from_slice(&((8 + 2 * CHANNELS.len()) as u16).to_le_bytes());
    net.extend_from_slice(&IO_CHANNEL.to_le_bytes());
    net.extend_from_slice(&(CHANNELS.len() as u16).to_le_bytes());
    for ch in CHANNELS {
        net.extend_from_slice(&ch.to_le_bytes());
    }
    gcc.extend_from_slice(&net);
    let mut inner = vec![0x0A, 0x01, 0x00]; // result: rt-successful
    inner.extend_from_slice(&[0x02, 0x01, 0x00]); // calledConnectId
    inner.extend_from_slice(&[0x30, 0x00]); // domain parameters
    inner.push(0x04);
    inner.extend_from_slice(&ber_len(gcc.len()));
    inner.extend_from_slice(&gcc);
    let mut mcs = vec![0x7F, 0x66];
    mcs.extend_from_slice(&ber_len(inner.len()));
    mcs.extend_from_slice(&inner);
    x224_data(&mcs)
}

/// The choice octet carries the initiator's presence bit, as servers send
/// it (0x2E, not 0x2C): core reads the initiator only with it set.
fn attach_user_confirm() -> Vec<u8> {
    x224_data(&[(11 << 2) | 0x02, 0x00, 0x00, (USER_CHANNEL - 1001) as u8])
}

/// The confirm of the join of `channel`, which core holds each confirm to.
fn channel_join_confirm(channel: u16) -> Vec<u8> {
    let [hi, lo] = channel.to_be_bytes();
    x224_data(&[15 << 2, 0x00, 0x00, 0x03, hi, lo, hi, lo])
}

/// The channels login joins, in its order: the user channel, the I/O
/// channel, then the static channels.
fn joins() -> Vec<u16> {
    [USER_CHANNEL, IO_CHANNEL]
        .into_iter()
        .chain(CHANNELS.iter().copied())
        .collect()
}

// ── the test ────────────────────────────────────────────────────────────

/// The only test in this file on purpose: `WATCHING` is process-wide, so a
/// second test running in parallel would have its allocations scanned too.
#[test]
fn the_client_info_pdu_frees_no_readable_password() {
    let inbox: Inbox = Rc::default();
    let sent: Sent = Rc::default();
    let transport = Watched {
        inbox: inbox.clone(),
        sent: sent.clone(),
    };
    let feed = |bytes: &[u8]| inbox.borrow_mut().extend(bytes.iter().copied());

    // Phase 1, unwatched: X.224, TLS and CredSSP, which `nla_zeroize_heap`
    // already guards, and whose server side is computed here in the test.
    feed(&connection_confirm_hybrid());
    feed(&server_ts_request(6, &challenge_4_2_4_3(), &[]));
    let options = LoginOptions::new(
        Credentials {
            domain: DOMAIN.into(),
            user: USER.into(),
            password: PASSWORD.into(),
        },
        1280,
        800,
    );
    let mut fut = Box::pin(RdpSession::login(transport, &options));
    assert!(
        poll_once(&mut fut).is_pending(),
        "login waits for the server pubKeyAuth"
    );

    // login draws its own ExportedSessionKey from the OS CSPRNG, so the
    // reply can only be sealed once the AUTHENTICATE carrying it is out.
    let authenticate = nego_token(&sent.borrow()[2]).expect("AUTHENTICATE in the second TSRequest");
    let nonce = client_nonce(&sent.borrow()[2]).expect("[5] clientNonce with the AUTHENTICATE");
    let esk = server_exported_session_key(&authenticate);
    feed(&server_ts_request(
        6,
        &[],
        &server_pub_key_auth(&esk, &PUB_KEY, &nonce),
    ));
    feed(&connect_response());
    feed(&attach_user_confirm());
    for channel in joins() {
        feed(&channel_join_confirm(channel));
    }

    // Phase 2, watched: the MCS phase, ending in the Client Info PDU. The
    // transport closes the window when that frame reaches it.
    WATCHING.store(true, Ordering::Relaxed);
    let done = poll_once(&mut fut);
    WATCHING.store(false, Ordering::Relaxed);
    drop(fut);

    assert!(
        done.is_pending(),
        "login waits for the licensing PDU after the Client Info"
    );
    let sent = sent.borrow();
    // CR, three TSRequests, Connect Initial, Erect Domain, Attach User,
    // 4 joins, Client Info
    assert_eq!(sent.len(), 12, "frames sent: {}", sent.len());
    assert!(
        contains(&sent[11], PASSWORD_UTF16),
        "the Client Info PDU must carry the password for this test to mean anything"
    );
    assert!(
        SCANNED.load(Ordering::Relaxed) > 0,
        "the watch saw no deallocation at all"
    );
    assert!(
        !FREED_PASSWORD.load(Ordering::Relaxed),
        "a freed buffer still held the UTF-16 password after the Client Info PDU was built"
    );
}
