//! The policy frame, held to the table in `docs/design/2026-10-09-browser-tls.md`
//! ("The policy frame"): the proxy's one writer and the browser's one reader,
//! through the public API.
//!
//! The fixtures are written by hand from that table, so the writer is checked
//! against the design and not against itself; the reader is checked against
//! the same bytes, and against every refusal the design lists.

mod common;

use common::{cert, fixture, CERT_PIN};
use proptest::prelude::*;
use remo_spki::Pin;
use remo_tls::{
    FrameError, PolicyFrame, PolicyKind, ServerTls, MAGIC, MAX_FRAME, MAX_RELAY_MESSAGE, VERSION,
};
use rustls::pki_types::TrustAnchor;
use rustls::RootCertStore;

/// [`CERT_PIN`]'s digest, decoded outside this crate:
/// `echo OCb11GIc+1SIVxVV04cFH91Q/8kaIfkukj+HOF00j0I= | base64 -d | xxd -i`.
const CERT_DIGEST: [u8; 32] = [
    0x38, 0x26, 0xf5, 0xd4, 0x62, 0x1c, 0xfb, 0x54, 0x88, 0x57, 0x15, 0x55, 0xd3, 0x87, 0x05, 0x1f,
    0xdd, 0x50, 0xff, 0xc9, 0x1a, 0x21, 0xf9, 0x2e, 0x92, 0x3f, 0x87, 0x38, 0x5d, 0x34, 0x8f, 0x42,
];

/// The frame testhost sends (S3): one pin for `127.0.0.1`, 51 bytes.
const PINS_FRAME: [u8; 51] = [
    b'r', b'r', b'p', b'f', // magic
    1,    // version
    0, 9, // name length
    b'1', b'2', b'7', b'.', b'0', b'.', b'0', b'.', b'1', // name
    1,    // kind: pins
    0, 1, // count
    0x38, 0x26, 0xf5, 0xd4, 0x62, 0x1c, 0xfb, 0x54, 0x88, 0x57, 0x15, 0x55, 0xd3, 0x87, 0x05, 0x1f,
    0xdd, 0x50, 0xff, 0xc9, 0x1a, 0x21, 0xf9, 0x2e, 0x92, 0x3f, 0x87, 0x38, 0x5d, 0x34, 0x8f,
    0x42, // the pin
];

/// An insecure frame for `localhost`: a header and no entry.
const INSECURE_FRAME: [u8; 19] = [
    b'r', b'r', b'p', b'f', // magic
    1,    // version
    0, 9, // name length
    b'l', b'o', b'c', b'a', b'l', b'h', b'o', b's', b't', // name
    2,    // kind: insecure
    0, 0, // count
];

/// The header of a roots frame for `localhost` with one anchor; the anchor's
/// three fields follow, each behind its length.
const ONE_ROOT_HEADER: [u8; 19] = [
    b'r', b'r', b'p', b'f', // magic
    1,    // version
    0, 9, // name length
    b'l', b'o', b'c', b'a', b'l', b'h', b'o', b's', b't', // name
    0,    // kind: roots
    0, 1, // count
];

fn be16(value: usize) -> [u8; 2] {
    u16::try_from(value).unwrap().to_be_bytes()
}

/// The anchor rustls makes of a fixture certificate, which is what the
/// proxy's roots frame carries for each root it trusts.
fn anchor_of(name: &str) -> TrustAnchor<'static> {
    let mut store = RootCertStore::empty();
    store
        .add(cert(name))
        .expect("a certificate rustls takes as an anchor");
    store.roots.remove(0)
}

/// An anchor's three fields as the table has them: a 2-byte length and the
/// bytes webpki holds, `nameConstraints` with length 0 when there is none.
fn put_anchor(frame: &mut Vec<u8>, anchor: &TrustAnchor<'static>) {
    for field in [
        anchor.subject.as_ref(),
        anchor.subject_public_key_info.as_ref(),
        anchor
            .name_constraints
            .as_ref()
            .map_or(&[][..], |d| d.as_ref()),
    ] {
        frame.extend_from_slice(&be16(field.len()));
        frame.extend_from_slice(field);
    }
}

/// The roots frame for `localhost` and the CA fixture's one anchor.
fn one_root_frame() -> Vec<u8> {
    let mut frame = ONE_ROOT_HEADER.to_vec();
    put_anchor(&mut frame, &anchor_of("ca_cert.pem"));
    frame
}

/// Every fixture certificate the round trip may carry as an anchor.
const ANCHOR_FIXTURES: &[&str] = &[
    "ca_cert.pem",
    "server_cert.der",
    "server_leaf_cert.der",
    "grd_shaped_cert.pem",
    "cn_only_cert.pem",
    "expired_cert.pem",
];

/// What a test puts in a frame, written by the table's rules alone.
#[derive(Debug, Clone)]
enum Entries {
    Roots(Vec<TrustAnchor<'static>>),
    Pins(Vec<[u8; 32]>),
    Insecure,
}

impl Entries {
    fn kind(&self) -> PolicyKind {
        match self {
            Entries::Roots(_) => PolicyKind::Roots,
            Entries::Pins(_) => PolicyKind::Pins,
            Entries::Insecure => PolicyKind::Insecure,
        }
    }

    fn count(&self) -> usize {
        match self {
            Entries::Roots(anchors) => anchors.len(),
            Entries::Pins(pins) => pins.len(),
            Entries::Insecure => 0,
        }
    }
}

/// A frame by the table, independent of the crate's writer.
fn build(name: &str, entries: &Entries) -> Vec<u8> {
    let mut frame = Vec::new();
    frame.extend_from_slice(b"rrpf");
    frame.push(1);
    frame.extend_from_slice(&be16(name.len()));
    frame.extend_from_slice(name.as_bytes());
    frame.push(match entries {
        Entries::Roots(_) => 0,
        Entries::Pins(_) => 1,
        Entries::Insecure => 2,
    });
    frame.extend_from_slice(&be16(entries.count()));
    match entries {
        Entries::Roots(anchors) => anchors.iter().for_each(|a| put_anchor(&mut frame, a)),
        Entries::Pins(pins) => pins.iter().for_each(|p| frame.extend_from_slice(p)),
        Entries::Insecure => {}
    }
    frame
}

fn refusal(bytes: &[u8]) -> String {
    match PolicyFrame::parse(bytes) {
        Ok(frame) => panic!("accepted: {frame:?}"),
        Err(e) => e,
    }
}

// ------------------------------------------------------------- the constants

#[test]
fn the_magic_is_rrpf_and_never_a_tpkt_version_byte() {
    assert_eq!(MAGIC, *b"rrpf");
    assert_ne!(
        MAGIC[0], 0x03,
        "a TPKT starts with 0x03 (RFC 1006 section 6)"
    );
    assert_eq!(VERSION, 1);
    assert_eq!(MAX_FRAME, 1 << 20);
}

/// One PDU's TLS records: a 65,535-byte TPKT frame is at most four 16,384-byte
/// records, each with at most 29 bytes of TLS 1.2 GCM framing, plus the 64
/// bytes of slack the relay always had.
#[test]
fn the_relay_message_bound_is_one_pdus_records() {
    assert_eq!(MAX_RELAY_MESSAGE, 65_715);
    assert_eq!(MAX_RELAY_MESSAGE, 65_535 + 4 * 29 + 64);
}

// -------------------------------------------------------------- the fixtures

#[test]
fn the_pins_fixture_parses() {
    let frame = PolicyFrame::parse(&PINS_FRAME).unwrap();
    assert_eq!(frame.name(), "127.0.0.1");
    assert_eq!(frame.kind(), PolicyKind::Pins);
    assert_eq!(frame.entries(), 1);
    assert_eq!(frame.pins(), &[CERT_PIN.parse::<Pin>().unwrap()]);
    assert_eq!(frame.pins()[0].sha256(), CERT_DIGEST);
}

#[test]
fn the_pins_fixture_is_what_the_writer_produces() {
    let written = ServerTls::pinning(&[CERT_PIN.into()])
        .unwrap()
        .policy_frame("127.0.0.1")
        .unwrap();
    assert_eq!(written.bytes, PINS_FRAME);
    assert_eq!(written.bytes.len(), 51);
    assert_eq!(written.kind, PolicyKind::Pins);
    assert_eq!(written.entries, 1);
    // Its Debug is for the proxy's log line: a length, named as one, and
    // never the bytes.
    let text = format!("{written:?}");
    assert!(text.contains("len: 51"), "{text}");
    assert!(!text.contains("bytes"), "{text}");
}

#[test]
fn the_insecure_fixture_parses() {
    let frame = PolicyFrame::parse(&INSECURE_FRAME).unwrap();
    assert_eq!(frame.name(), "localhost");
    assert_eq!(frame.kind(), PolicyKind::Insecure);
    assert_eq!(frame.entries(), 0);
    assert!(frame.pins().is_empty());
}

#[test]
fn the_insecure_fixture_is_what_the_writer_produces() {
    let written = ServerTls::insecure().policy_frame("localhost").unwrap();
    assert_eq!(written.bytes, INSECURE_FRAME);
    assert_eq!(written.kind, PolicyKind::Insecure);
    assert_eq!(written.entries, 0);
}

/// The writer's roots are this machine's, so the one-anchor frame is checked
/// against the writer where the writer can be given one anchor, in the
/// crate's unit tests; here the reader takes the hand-written bytes.
#[test]
fn the_one_root_fixture_parses() {
    let bytes = one_root_frame();
    let anchor = anchor_of("ca_cert.pem");
    assert_eq!(
        anchor.subject.as_ref()[0],
        0x31,
        "a Name is a SET, tag stripped"
    );
    assert_eq!(
        anchor.subject_public_key_info.as_ref()[0],
        0x30,
        "a SubjectPublicKeyInfo is a SEQUENCE, tag stripped"
    );
    assert!(anchor.name_constraints.is_none());
    let frame = PolicyFrame::parse(&bytes).unwrap();
    assert_eq!(frame.name(), "localhost");
    assert_eq!(frame.kind(), PolicyKind::Roots);
    assert_eq!(frame.entries(), 1);
    assert!(frame.pins().is_empty());
}

/// A frame's `Debug` is for a log line: the name, the kind and a count, never
/// an anchor's bytes.
#[test]
fn a_frames_debug_prints_no_entry() {
    let frame = PolicyFrame::parse(&one_root_frame()).unwrap();
    let text = format!("{frame:?}");
    assert!(text.contains("localhost"), "{text}");
    assert!(text.contains("Roots"), "{text}");
    assert!(text.contains('1'), "{text}");
    assert!(!text.contains("0x31") && !text.contains("49,"), "{text}");
    assert!(text.len() < 120, "{text}");
}

// -------------------------------------------------------------- the refusals

#[test]
fn a_wrong_magic_is_refused() {
    let mut bytes = PINS_FRAME;
    bytes[0] = 0x03;
    let message = refusal(&bytes);
    assert!(message.contains("magic"), "{message}");
    assert!(
        !message.contains("0x03") && !message.contains("[3"),
        "{message}"
    );
}

#[test]
fn a_wrong_version_is_refused() {
    let mut bytes = PINS_FRAME;
    bytes[4] = 2;
    let message = refusal(&bytes);
    assert!(message.contains("version 2"), "{message}");
}

/// Checked against the length alone, before a byte is read: an all-zero
/// frame of that size fails on the cap and not on its magic, and a frame
/// that would otherwise parse fails on it and not on its tail.
#[test]
fn a_frame_over_the_cap_is_refused_before_parsing() {
    let cap = MAX_FRAME.to_string();
    let zeros = vec![0u8; MAX_FRAME + 1];
    let message = refusal(&zeros);
    assert!(message.contains(&cap), "{message}");
    assert!(!message.contains("magic"), "{message}");

    let mut padded = PINS_FRAME.to_vec();
    padded.resize(MAX_FRAME + 1, 0);
    let message = refusal(&padded);
    assert!(message.contains(&cap), "{message}");
    assert!(!message.contains("past the last entry"), "{message}");

    let exactly = vec![0u8; MAX_FRAME];
    assert!(
        refusal(&exactly).contains("magic"),
        "at the cap the frame is read"
    );
}

#[test]
fn a_name_length_out_of_range_is_refused() {
    let mut empty = INSECURE_FRAME.to_vec();
    empty[5..7].copy_from_slice(&[0, 0]);
    let message = refusal(&empty);
    assert!(message.contains("name length 0"), "{message}");

    let mut long = INSECURE_FRAME[..5].to_vec();
    long.extend_from_slice(&be16(256));
    long.extend(std::iter::repeat_n(b'a', 256));
    long.extend_from_slice(&[2, 0, 0]);
    let message = refusal(&long);
    assert!(message.contains("name length 256"), "{message}");
}

#[test]
fn a_name_that_is_not_utf8_is_refused() {
    let mut bytes = INSECURE_FRAME[..5].to_vec();
    bytes.extend_from_slice(&[0, 2, 0xff, 0xfe, 2, 0, 0]);
    let message = refusal(&bytes);
    assert!(message.contains("UTF-8"), "{message}");
    assert!(!message.contains("ff"), "{message}");
}

/// The length field allows 255, but rustls takes no DNS name over 253 bytes
/// (`server_name.rs` in rustls-pki-types), so 254 and 255 pass the length
/// check and fail the `ServerName` check behind it, named as that.
#[test]
fn a_name_over_dns_253_bytes_is_refused_as_no_server_name() {
    for (last, len) in [(62, 254), (63, 255)] {
        let name = format!(
            "{}.{}.{}.{}",
            "a".repeat(63),
            "b".repeat(63),
            "c".repeat(63),
            "d".repeat(last)
        );
        assert_eq!(name.len(), len);
        let message = refusal(&build(&name, &Entries::Insecure));
        assert!(
            message.contains(&format!("name of {len} bytes")),
            "{message}"
        );
        assert!(message.contains("DNS name"), "{message}");
        assert!(!message.contains("name length"), "{message}");
    }
    assert!(PolicyFrame::parse(&build(&longest_name(), &Entries::Insecure)).is_ok());
}

/// The longest name a frame can carry: 253 bytes, DNS's limit, as three
/// labels of 63 and one of 61 with three dots.
fn longest_name() -> String {
    let name = format!(
        "{}.{}.{}.{}",
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(61)
    );
    assert_eq!(name.len(), 253);
    name
}

#[test]
fn a_name_rustls_takes_as_no_server_name_is_refused() {
    for name in ["a..b", "-x", "a b", "1.2.3.4.5", "x-", "ab\u{e9}"] {
        let bytes = build(name, &Entries::Insecure);
        let message = refusal(&bytes);
        assert!(message.contains("name"), "{name}: {message}");
        assert!(message.contains("DNS name"), "{name}: {message}");
        assert!(!message.contains(name), "{name}: {message}");
    }
}

#[test]
fn an_unknown_kind_is_refused() {
    for kind in [3, 0x72, 255] {
        let mut bytes = INSECURE_FRAME;
        bytes[16] = kind;
        let message = refusal(&bytes);
        assert!(message.contains(&format!("kind {kind}")), "{message}");
    }
}

#[test]
fn a_count_out_of_range_is_refused() {
    // Roots: 0 and 1,025, with no entry behind, so it is the count that fails.
    for (count, expected) in [(0, "root count 0"), (1025, "root count 1025")] {
        let mut bytes = ONE_ROOT_HEADER.to_vec();
        bytes[17..19].copy_from_slice(&be16(count));
        let message = refusal(&bytes);
        assert!(message.contains(expected), "{message}");
    }
    for (count, expected) in [(0, "pin count 0"), (65, "pin count 65")] {
        let mut bytes = PINS_FRAME[..19].to_vec();
        bytes[17..19].copy_from_slice(&be16(count));
        let message = refusal(&bytes);
        assert!(message.contains(expected), "{message}");
    }
    let mut bytes = INSECURE_FRAME;
    bytes[18] = 1;
    let message = refusal(&bytes);
    assert!(message.contains("insecure count 1"), "{message}");
}

#[test]
fn an_anchor_field_length_out_of_range_is_refused() {
    // Each case stops at the length, so nothing need follow it.
    let cases: [(&[u8], &str); 5] = [
        (&[0, 0], "subject length 0"),
        (&[0x40, 0x01], "subject length 16385"),
        (&[0, 1, 0x31, 0, 0], "subjectPublicKeyInfo length 0"),
        (
            &[0, 1, 0x31, 0x40, 0x01],
            "subjectPublicKeyInfo length 16385",
        ),
        (
            &[0, 1, 0x31, 0, 1, 0x30, 0x40, 0x01],
            "nameConstraints length 16385",
        ),
    ];
    for (tail, expected) in cases {
        let mut bytes = ONE_ROOT_HEADER.to_vec();
        bytes.extend_from_slice(tail);
        let message = refusal(&bytes);
        assert!(message.contains(expected), "{message}");
        assert!(message.contains("16384"), "{message}");
    }
}

/// Every proper prefix of every fixture is a frame cut short somewhere, and
/// the refusal names the field it was cut in.
#[test]
fn a_short_field_is_refused() {
    for frame in [
        PINS_FRAME.to_vec(),
        INSECURE_FRAME.to_vec(),
        one_root_frame(),
    ] {
        for cut in 0..frame.len() {
            let message = refusal(&frame[..cut]);
            assert!(message.contains("cut short"), "at {cut}: {message}");
        }
    }
    // The first field: a message that is not a frame at all.
    assert!(refusal(b"").contains("magic"));
    assert!(refusal(&PINS_FRAME[..17]).contains("count"));
    assert!(refusal(&PINS_FRAME[..50]).contains("pin"));
}

#[test]
fn bytes_past_the_last_entry_are_refused() {
    for frame in [
        PINS_FRAME.to_vec(),
        INSECURE_FRAME.to_vec(),
        one_root_frame(),
    ] {
        let mut bytes = frame;
        bytes.extend_from_slice(&[0, 0, 0]);
        let message = refusal(&bytes);
        assert!(message.contains("3 bytes past the last entry"), "{message}");
    }
}

/// The reader allocates nothing for what it has not read: a count of 1,024
/// anchors with two bytes behind it stops at the first anchor's subject,
/// which is where the declared length outruns the input.
#[test]
fn a_claimed_thousand_anchors_with_nothing_behind_stop_at_the_first() {
    let mut bytes = ONE_ROOT_HEADER.to_vec();
    bytes[17..19].copy_from_slice(&be16(1024));
    bytes.extend_from_slice(&[0x00, 0x10]);
    let message = refusal(&bytes);
    assert!(message.contains("anchor 0 subject"), "{message}");
    assert!(message.contains("cut short"), "{message}");
    assert!(!message.contains("count"), "{message}");
}

// -------------------------------------------------------------- the writer

/// A name the reader would refuse is the name's fault, told apart from the
/// policy's (BT-P5): the proxy closes it as a malformed target. `127.1` is
/// the case the proxy meets, a name a resolver dials (inet_aton's shorthand
/// for 127.0.0.1) and no TLS server name.
#[test]
fn the_writer_refuses_a_name_the_reader_would() {
    let long = "a".repeat(256);
    for (name, says) in [
        ("", "name length 0"),
        (long.as_str(), "name length 256"),
        ("a..b", "DNS name"),
        ("127.1", "DNS name"),
    ] {
        let error = ServerTls::insecure().policy_frame(name).unwrap_err();
        assert!(matches!(error, FrameError::Name(_)), "{name:?}: {error:?}");
        assert!(error.to_string().contains(says), "{name:?}: {error}");
    }
}

/// The longest name the frame carries is one the writer takes and the
/// reader gives back, and a byte more is the name's fault: the proxy's
/// start-up check writes a frame with it, so that a policy which fits it
/// fits every name.
#[test]
fn the_longest_frame_name_is_the_longest_a_frame_carries() {
    let name = remo_tls::longest_frame_name();
    assert_eq!(name.len(), 253);
    let written = ServerTls::insecure().policy_frame(&name).unwrap();
    assert_eq!(PolicyFrame::parse(&written.bytes).unwrap().name(), name);
    let longer = format!("a{name}");
    let error = ServerTls::insecure().policy_frame(&longer).unwrap_err();
    assert!(matches!(error, FrameError::Name(_)), "{error:?}");
}

/// The name is checked before the roots are read, so a name no frame can
/// carry is the name's fault even where there is no root to send.
#[test]
fn a_bad_name_is_the_names_fault_whatever_the_roots() {
    let error = ServerTls::default().policy_frame("127.1").unwrap_err();
    assert!(matches!(error, FrameError::Name(_)), "{error:?}");
}

#[test]
fn the_writer_refuses_more_pins_than_the_frame_carries() {
    let pins: Vec<String> = (0..65u8)
        .map(|i| Pin::from_sha256([i; 32]).to_string())
        .collect();
    let error = ServerTls::pinning(&pins)
        .unwrap()
        .policy_frame("127.0.0.1")
        .unwrap_err();
    assert!(matches!(error, FrameError::Unwritable(_)), "{error:?}");
    assert!(error.to_string().contains("pin count 65"), "{error}");
    let sixty_four = ServerTls::pinning(&pins[..64])
        .unwrap()
        .policy_frame("127.0.0.1")
        .unwrap();
    assert_eq!(sixty_four.entries, 64);
    assert_eq!(PolicyFrame::parse(&sixty_four.bytes).unwrap().entries(), 64);
}

// ---------------------------------------------------- the system roots frame

/// The variable that tells a test it is the child [`under_roots`] started.
const CHILD: &str = "REMO_TLS_FRAME_TEST_CHILD";

/// Run the test `name` again in a child process whose system roots are
/// exactly the fixtures `roots`, written as one bundle that `SSL_CERT_FILE`
/// names (with `SSL_CERT_DIR` unset), and assert that it passed. True in the
/// child, where the test goes on; false in the parent, which stops there.
///
/// The count a roots frame should carry is then the fixtures', known here,
/// rather than an oracle that re-implements the loader's choice of sources
/// and drifts with it (PX-34, inventory 2026-10-17). That choice has its own
/// unit tests (`system_root_sources` in `src/lib.rs`). A child, because
/// the variables are process-wide and the tests run on threads.
fn under_roots(name: &str, roots: &[&str]) -> bool {
    if std::env::var_os(CHILD).is_some() {
        return true;
    }
    let bundle =
        std::env::temp_dir().join(format!("remo-tls-frame-{}-{name}.pem", std::process::id()));
    let pem: Vec<u8> = roots
        .iter()
        .flat_map(|r| std::fs::read(fixture(r)).expect("a fixture"))
        .collect();
    std::fs::write(&bundle, pem).expect("the bundle written");
    let out = std::process::Command::new(std::env::current_exe().expect("this test binary"))
        .args([name, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .env("SSL_CERT_FILE", &bundle)
        .env_remove("SSL_CERT_DIR")
        .output()
        .expect("the child runs");
    std::fs::remove_file(&bundle).expect("the bundle removed");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("1 passed"),
        "{name} under {roots:?}:\n{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    false
}

/// Three roots of distinct subjects, so three distinct anchors.
const THREE_ROOTS: &[&str] = &["ca_cert.pem", "expired_cert.pem", "grd_shaped_cert.pem"];

/// The two of [`THREE_ROOTS`] that are not `ca_cert.pem`, which a test then
/// names by `--server-ca`.
const TWO_ROOTS: &[&str] = &["expired_cert.pem", "grd_shaped_cert.pem"];

/// The default policy's frame carries this machine's roots, and the reader
/// takes every one of them back (S3 counted 128 on a Mac and 121 on testhost).
#[test]
fn the_default_policy_writes_the_system_roots() {
    let written = ServerTls::default()
        .policy_frame("testhost.example.com")
        .unwrap();
    assert_eq!(written.kind, PolicyKind::Roots);
    assert!(written.entries >= 1);
    assert!(written.bytes.len() <= MAX_FRAME);
    let frame = PolicyFrame::parse(&written.bytes).unwrap();
    assert_eq!(frame.name(), "testhost.example.com");
    assert_eq!(frame.kind(), PolicyKind::Roots);
    assert_eq!(frame.entries(), written.entries);
    assert!(frame.pins().is_empty());
    println!(
        "roots frame on this host: {} bytes, {} anchors",
        written.bytes.len(),
        written.entries
    );
}

/// As many anchors as the system roots hold distinct roots.
#[test]
fn the_default_policy_writes_one_anchor_a_root() {
    if !under_roots("the_default_policy_writes_one_anchor_a_root", THREE_ROOTS) {
        return;
    }
    let written = ServerTls::default().policy_frame("localhost").unwrap();
    assert_eq!(written.kind, PolicyKind::Roots);
    assert_eq!(written.entries, 3);
    assert_eq!(
        PolicyFrame::parse(&written.bytes).unwrap().entries(),
        written.entries
    );
}

/// `--server-ca` adds to the system roots, never replaces them, and the
/// frame says so: one anchor more than the bundle alone.
#[test]
fn a_server_ca_adds_one_anchor_to_the_system_roots() {
    if !under_roots("a_server_ca_adds_one_anchor_to_the_system_roots", TWO_ROOTS) {
        return;
    }
    let written = ServerTls::verifying(&[fixture("ca_cert.pem")])
        .unwrap()
        .policy_frame("localhost")
        .unwrap();
    assert_eq!(written.kind, PolicyKind::Roots);
    assert_eq!(written.entries, 3);
    assert_eq!(
        PolicyFrame::parse(&written.bytes).unwrap().entries(),
        written.entries
    );
}

/// A root named twice, by two `--server-ca` paths or by a bundle and a
/// hashed directory that hold the same certificate, is one anchor in the
/// frame: the browser verifies against an anchor, not against a listing.
#[test]
fn a_server_ca_given_twice_is_one_anchor() {
    if !under_roots("a_server_ca_given_twice_is_one_anchor", TWO_ROOTS) {
        return;
    }
    let twice = [fixture("ca_cert.pem"), fixture("ca_cert.pem")];
    let written = ServerTls::verifying(&twice)
        .unwrap()
        .policy_frame("localhost")
        .unwrap();
    assert_eq!(written.entries, 3);
    assert_eq!(
        PolicyFrame::parse(&written.bytes).unwrap().entries(),
        written.entries
    );
}

#[test]
fn an_insecure_policy_writes_a_header_alone() {
    let written = ServerTls::insecure().policy_frame("x").unwrap();
    assert_eq!(written.kind, PolicyKind::Insecure);
    assert_eq!(written.entries, 0);
    assert_eq!(written.bytes.len(), 11);
    assert_eq!(&written.bytes[..5], b"rrpf\x01");
    assert_eq!(&written.bytes[5..], &[0, 1, b'x', 2, 0, 0]);
}

/// `policy_frame` follows `check()`'s order: insecure first, then pins, then
/// roots, which is the order the three flags are honoured in.
#[test]
fn the_kind_follows_the_policy() {
    assert_eq!(
        ServerTls::insecure().policy_frame("h").unwrap().kind,
        PolicyKind::Insecure
    );
    assert_eq!(
        ServerTls::pinning(&[CERT_PIN.into()])
            .unwrap()
            .policy_frame("h")
            .unwrap()
            .kind,
        PolicyKind::Pins
    );
    assert_eq!(
        ServerTls::default().policy_frame("h").unwrap().kind,
        PolicyKind::Roots
    );
}

// -------------------------------------------------------------- properties

/// A name rustls takes: labels of a letter and up to 30 letters or digits,
/// up to seven of them (at most 223 bytes, within DNS's 253), the longest
/// name there is, or one of the two address literals the design names.
fn name_strategy() -> impl Strategy<Value = String> {
    prop_oneof![
        8 => prop::collection::vec("[a-z][a-z0-9]{0,30}", 1..=7).prop_map(|labels| labels.join(".")),
        1 => Just(longest_name()),
        1 => Just("127.0.0.1".to_string()),
        1 => Just("::1".to_string()),
    ]
}

/// Entries of every kind: a non-empty subset of the fixture anchors in a
/// random order, 1 to 64 random digests, or none.
fn entries_strategy() -> impl Strategy<Value = Entries> {
    let indices: Vec<usize> = (0..ANCHOR_FIXTURES.len()).collect();
    prop_oneof![
        prop::sample::subsequence(indices, 1..=ANCHOR_FIXTURES.len())
            .prop_shuffle()
            .prop_map(|picked| {
                Entries::Roots(
                    picked
                        .iter()
                        .map(|&i| anchor_of(ANCHOR_FIXTURES[i]))
                        .collect(),
                )
            }),
        prop::collection::vec(prop::array::uniform32(any::<u8>()), 1..=64).prop_map(Entries::Pins),
        Just(Entries::Insecure),
    ]
}

fn frame_strategy() -> impl Strategy<Value = (String, Entries)> {
    (name_strategy(), entries_strategy())
}

proptest! {
    /// What the table says goes in comes back out: the name, the kind, the
    /// count, and the pins themselves. For pins and insecure the crate's
    /// writer produces the same bytes the table does.
    #[test]
    fn a_frame_round_trips((name, entries) in frame_strategy()) {
        let bytes = build(&name, &entries);
        let frame = PolicyFrame::parse(&bytes).unwrap();
        prop_assert_eq!(frame.name(), name.as_str());
        prop_assert_eq!(frame.kind(), entries.kind());
        prop_assert_eq!(frame.entries(), entries.count());
        match &entries {
            Entries::Pins(pins) => {
                let expected: Vec<Pin> = pins.iter().map(|d| Pin::from_sha256(*d)).collect();
                prop_assert_eq!(frame.pins(), expected.as_slice());
                let texts: Vec<String> = expected.iter().map(ToString::to_string).collect();
                let written = ServerTls::pinning(&texts).unwrap().policy_frame(&name).unwrap();
                prop_assert_eq!(written.bytes, bytes);
                prop_assert_eq!(written.kind, PolicyKind::Pins);
                prop_assert_eq!(written.entries, pins.len());
            }
            Entries::Insecure => {
                prop_assert!(frame.pins().is_empty());
                let written = ServerTls::insecure().policy_frame(&name).unwrap();
                prop_assert_eq!(written.bytes, bytes);
                prop_assert_eq!(written.entries, 0);
            }
            Entries::Roots(_) => prop_assert!(frame.pins().is_empty()),
        }
    }

    /// Whatever the bytes, the reader answers and never panics.
    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..2048)) {
        let _ = PolicyFrame::parse(&bytes);
    }

    /// Nor does one byte wrong in a frame that was right.
    #[test]
    fn a_frame_with_one_byte_flipped_never_panics(
        (name, entries) in frame_strategy(),
        at in any::<prop::sample::Index>(),
        flip in 1u8..=255,
    ) {
        let mut bytes = build(&name, &entries);
        let at = at.index(bytes.len());
        bytes[at] ^= flip;
        let _ = PolicyFrame::parse(&bytes);
    }
}
