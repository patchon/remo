//! Writes the seed corpora under `fuzz/seeds/<target>/`.
//!
//! A libFuzzer run that starts from nothing spends its first hours
//! rediscovering framing that this repository already has written down, so
//! every seed here comes from a fixture the tree already carries, included
//! through `#[path]` exactly the way `benches/zgfx.rs` and the rdpgfx
//! integration tests include it. Nothing is invented and nothing is copied:
//! if a builder changes, the seeds change with it on the next run.
//!
//! Sources, one per target:
//!
//! - `zgfx` — `remo-core/tests/core_codecs_support/zgfx_encode.rs`, the
//!   test-side ZGFX encoder `benches/zgfx.rs` measures against.
//! - `rle` — `remo-core/tests/core_codecs_support/rle_encode.rs`, the
//!   test-side Interleaved RLE and planar encoders, with the order mix
//!   `benches/rle.rs` uses.
//! - `rdpgfx_dispatch` — `remo-core/tests/core_rdpgfx_wire/mod.rs`, the
//!   hand-built RDPGFX PDUs the rdpgfx integration tests are written from.
//! - `ts_request` — `remo-core/tests/nla_support/mod.rs`, which carries
//!   the MS-NLMP 4.2.4.3 CHALLENGE_MESSAGE and a server-side TSRequest
//!   builder, plus `remo_core::testing::ts_request`.
//! - `spki` — the DER certificates in `remo-proxy/tests/fixtures/`, which
//!   is what inventory.md section 4 names as this target's corpus.
//! - `cliprdr` — MS-RDPECLIP section 4's annotated dumps and
//!   gnome-remote-desktop's measured capabilities, as
//!   `remo_core::testing` carries them, each in a session where this
//!   client reads it, once per control-character mode, and 4.4.2 again
//!   with control characters written over its text.
//! - `policy_frame` — `remo_tls::ServerTls::policy_frame`, the frame's one
//!   writer, for a pin policy, the insecure one and the system roots.
//! - `redirection` — `remo_core::testing::redirection` and
//!   `redirection_with_guid`, the body after their ShareControlHeader.
//! - `login` — `remo_core::testing::Script`'s login streams after the
//!   X.224 Connection Confirm the target prepends.
//! - `rdpsnd` — `remo_core::testing`'s Server Audio Formats and WAVE2
//!   PDUs, taken out of the static channel frames they come in, each framed
//!   with the target's u16 length prefix.
//! - `x224_confirm` — `remo_core::testing::connection_confirm`, each
//!   selection and none.
//! - `gcc_response` — `connect_response` and `connect_response_echoing`.
//! - `fastpath` — the fixtures' fast-path updates, their frame headers
//!   taken off, each behind the target's u16 length.
//! - `session` — the scripted server's own frames after a login: the two
//!   dynamic channels opening, a deactivation and reactivation, a
//!   redirection, the fast-path updates and the audio formats.
//! - `autodetect` — `autodetect_request` in the two measurements' orders,
//!   each PDU behind the target's u16 length.
//! - `rdpedisp` — the caps PDU out of `display_control_caps`, behind the
//!   target's u16 length.
//! - `rdstls` — `rdstls_capabilities` and `rdstls_response`, accepted and
//!   refused, and the whole login after an accepted sign-in.
//!
//! Run through `make fuzz_seed`, in the container, where every run of this
//! crate's binaries goes (the host's stable toolchain lints and tests the
//! crate, `make check_fuzz`, and runs nothing of it).

// The four included modules are shared by several test binaries and each
// user takes a different subset of them.
#[path = "../../../remo-core/tests/nla_support/mod.rs"]
mod nla_support;
#[path = "../../../remo-core/tests/core_rdpgfx_wire/mod.rs"]
mod rdpgfx_wire;
#[path = "../../../remo-core/tests/core_codecs_support/rle_encode.rs"]
mod rle_encode;
#[path = "../../../remo-core/tests/core_codecs_support/zgfx_encode.rs"]
mod zgfx_encode;

use rle_encode::Order;
use std::fs;
use std::path::{Path, PathBuf};

/// Where the seeds go. `make fuzz` hands this to libFuzzer as a read-only
/// corpus directory alongside the writable `fuzz/corpus/<target>`, so a run
/// never edits or deletes what is committed here.
const SEEDS: &str = "seeds";

/// Certificates to seed the SPKI walker with, relative to the repository
/// root, which is the parent of this crate.
const CERT_FIXTURES: [&str; 3] = [
    "remo-proxy/tests/fixtures/rsa-cert.der",
    "remo-proxy/tests/fixtures/ec-cert.der",
    "remo-proxy/tests/fixtures/rsa-pubkey.der",
];

fn dir(target: &str) -> PathBuf {
    let path = Path::new(SEEDS).join(target);
    fs::create_dir_all(&path).expect("create the seed directory");
    path
}

fn write(target: &Path, name: &str, bytes: &[u8]) {
    let path = target.join(name);
    fs::write(&path, bytes).expect("write a seed");
    println!("{:>7} bytes  {}", bytes.len(), path.display());
}

// ── zgfx ────────────────────────────────────────────────────────────────

fn seed_zgfx() {
    let d = dir("zgfx");
    // The three shapes benches/zgfx.rs measures, at sizes around libFuzzer's
    // default -max_len rather than the benchmark's maximal segment: a seed
    // longer than -max_len is truncated on the way in, which would leave a
    // half-written token stream as the starting point.
    for len in [256usize, 1024, 4000] {
        let data = zgfx_encode::synthetic_stream(len, 1);
        write(
            &d,
            &format!("lz77_{len}.bin"),
            &zgfx_encode::compress(&data),
        );
        write(
            &d,
            &format!("literals_{len}.bin"),
            &zgfx_encode::compress_literals(&data),
        );
        write(
            &d,
            &format!("short_literals_{len}.bin"),
            &zgfx_encode::compress_short_literals(&data),
        );
        write(
            &d,
            &format!("raw_blocks_{len}.bin"),
            &zgfx_encode::compress_raw_blocks(&data),
        );
    }
    // The other two framings: an uncompressed single segment, and a
    // multipart payload, which is the branch that reads segmentCount and
    // uncompressedSize (MS-RDPEGFX 2.2.5.1).
    let data = zgfx_encode::synthetic_stream(512, 7);
    write(
        &d,
        "uncompressed_segment.bin",
        &zgfx_encode::single(&zgfx_encode::segment_uncompressed(&data)),
    );
    let segments = vec![
        zgfx_encode::segment_uncompressed(&data[..256]),
        zgfx_encode::segment_compressed(&zgfx_encode::lz77_body(&data[256..], 4096)),
    ];
    write(
        &d,
        "multipart_mixed.bin",
        &zgfx_encode::multipart(
            &segments,
            u32::try_from(data.len()).expect("a multipart payload's size fits its u32"),
        ),
    );
}

/// A clipboard PDU's `dataLen` (MS-RDPECLIP 2.2.1), for a body a seed
/// builds.
fn data_len(data: &[u8]) -> [u8; 4] {
    u32::try_from(data.len())
        .expect("a clipboard PDU's dataLen fits its u32")
        .to_le_bytes()
}

// ── rle ─────────────────────────────────────────────────────────────────

/// The three-byte geometry header the `rle` target reads: width and height
/// are `1 + byte % 64`, and the depth is an index into that target's table
/// `[8, 15, 16, 24, 32, 12]`.
fn rle_seed(width: usize, height: usize, depth_index: u8, stream: &[u8]) -> Vec<u8> {
    let side =
        |n: usize| u8::try_from(n - 1).expect("a side of 1 to 64, as the rle target reads it");
    let mut out = vec![side(width), side(height), depth_index];
    out.extend_from_slice(stream);
    out
}

/// The order mix `benches/rle.rs` builds its 16-bpp tile from: every
/// Interleaved RLE order the decoder handles, once per row.
fn mixed_orders(tile: usize) -> Vec<Order> {
    let mut orders = Vec::new();
    let px = |s: u8| vec![s, s.wrapping_mul(3)];
    for row in 0..u8::try_from(tile).expect("a tile under 256 px") {
        orders.push(Order::Copy(
            (0..8).map(|i| px(row.wrapping_add(i))).collect(),
        ));
        orders.push(Order::Fill(16));
        orders.push(Order::SetMix(px(row), 8));
        orders.push(Order::Fom((0..16).map(|i| i % 3 == 0).collect()));
        orders.push(Order::Colour(px(row ^ 0x55), 8));
        orders.push(Order::Bicolour(px(1), px(2), 4));
    }
    orders
}

fn seed_rle() {
    let d = dir("rle");
    const TILE: usize = 16;

    write(
        &d,
        "16bpp_mixed_orders.bin",
        &rle_seed(TILE, TILE, 2, &rle_encode::encode(&mixed_orders(TILE))),
    );
    // The orders the mix above leaves out, so every opcode appears in the
    // corpus at least once.
    let rest = [
        Order::Mix(8),
        Order::FomSet(vec![0x11, 0x22], (0..8).map(|i| i % 2 == 0).collect()),
        Order::Special1,
        Order::Special2,
        Order::White,
        Order::Black,
    ];
    write(
        &d,
        "16bpp_remaining_orders.bin",
        &rle_seed(TILE, TILE, 2, &rle_encode::encode(&rest)),
    );
    // A literal tile at each of the other interleaved depths.
    for (depth_index, bpp_bytes, name) in [(0u8, 1usize, "8bpp"), (3, 3, "24bpp")] {
        let pixels = rle_encode::synthetic_pixels(TILE * TILE * bpp_bytes, 9);
        write(
            &d,
            &format!("{name}_copy_rows.bin"),
            &rle_seed(
                TILE,
                TILE,
                depth_index,
                &rle_encode::encode_copy_rows(&pixels, TILE, TILE, bpp_bytes),
            ),
        );
    }
    // The 32-bpp planar path (MS-RDPBCGR 3.1.9.1.4), with and without the
    // alpha plane.
    let bgra = rle_encode::synthetic_pixels(TILE * TILE * 4, 11);
    for (no_alpha, name) in [(false, "with_alpha"), (true, "no_alpha")] {
        write(
            &d,
            &format!("32bpp_planar_{name}.bin"),
            &rle_seed(
                TILE,
                TILE,
                4,
                &rle_encode::encode_planar(&bgra, TILE, TILE, no_alpha),
            ),
        );
    }
}

// ── rdpgfx_dispatch ─────────────────────────────────────────────────────

fn seed_rdpgfx() {
    use rdpgfx_wire::*;
    let d = dir("rdpgfx_dispatch");

    // One stream through every command the dispatcher handles, in the order
    // a session sends them: capabilities, desktop size, two surfaces, a
    // frame, pixels by both wire-to-surface forms, a fill, the cache pair
    // and the frame end.
    let mut full = pdu(CMDID_CAPS_CONFIRM, &le16(&[0x0004, 0x0008, 4, 0, 0x12, 0]));
    full.extend(reset_graphics(64, 32));
    full.extend(create_surface(1, 16, 8));
    full.extend(create_surface(2, 16, 8));
    full.extend(map_surface(1, 0, 0));
    full.extend(start_frame(1));
    full.extend(wts1_uncompressed(1, (0, 0, 4, 4), 0x11));
    full.extend(wts2(2, CODEC_UNCOMPRESSED, &[0x22; 16 * 8 * 4]));
    full.extend(solid_fill(1, (1, 2, 3), &[(2, 2, 6, 6)]));
    full.extend(surface_to_surface(1, 2, (0, 0, 4, 4), &[(8, 0)]));
    full.extend(surface_to_cache(1, 5, (0, 0, 4, 4)));
    full.extend(cache_to_surface(5, 2, &[(4, 4)]));
    full.extend(evict_cache_entry(5));
    full.extend(end_frame(1));
    full.extend(delete_surface(2));
    write(&d, "every_command.bin", &full);

    // The H.264 commands on their own. No decoder is installed in the target,
    // which is how the browser runs, so these exercise the AVC420 and AVC444
    // region parsing and come out as H264Nal events.
    let mut avc = create_surface(1, 64, 64);
    avc.extend(map_surface(1, 0, 0));
    avc.extend(start_frame(2));
    avc.extend(wts1(
        1,
        CODEC_AVC420,
        (0, 0, 64, 64),
        &encode_avc420(&[(0, 0, 64, 64)], &IDR),
    ));
    avc.extend(end_frame(2));
    write(&d, "avc420.bin", &avc);

    for (name, body) in [
        ("lc0", lc0_packet(&[(0, 0, 64, 64)], &IDR, &P_SLICE)),
        ("lc1", lc1_packet(&[(0, 0, 64, 64)], &IDR)),
        ("lc2", lc2_packet(&[(0, 0, 64, 64)], &P_SLICE)),
    ] {
        let mut s = create_surface(1, 64, 64);
        s.extend(map_surface(1, 0, 0));
        s.extend(wts1(1, CODEC_AVC444, (0, 0, 64, 64), &body));
        write(&d, &format!("avc444_{name}.bin"), &s);
    }

    // Each command alone, so the mutator has a short input per code path to
    // start from rather than only the long stream above.
    for (cmd, name) in [
        (CMDID_CAPS_ADVERTISE, "caps_advertise"),
        (CMDID_CACHE_IMPORT_OFFER, "cache_import_offer"),
        (CMDID_CACHE_IMPORT_REPLY, "cache_import_reply"),
        (CMDID_FRAME_ACKNOWLEDGE, "frame_acknowledge"),
    ] {
        write(&d, &format!("{name}.bin"), &pdu(cmd, &le16(&[1, 0, 0, 0])));
    }
    write(&d, "reset_graphics.bin", &reset_graphics(1024, 768));
    write(&d, "start_frame.bin", &start_frame(1));
}

// ── ts_request ──────────────────────────────────────────────────────────

fn seed_ts_request() {
    let d = dir("ts_request");

    // What the client reads in a successful CredSSP exchange: a TSRequest
    // carrying the MS-NLMP 4.2.4.3 CHALLENGE_MESSAGE, then a TSRequest
    // carrying a pubKeyAuth. The second one cannot verify against a
    // session key the fuzz target never negotiated, which is the point: the
    // parser has to walk it before anything checks it.
    let challenge = nla_support::challenge_4_2_4_3();
    let first = nla_support::server_ts_request(6, &challenge, &[]);
    let second = nla_support::server_ts_request(6, &[], &[0x33; 64]);

    write(&d, "challenge_only.bin", &first);
    let mut both = first;
    both.extend_from_slice(&second);
    write(&d, "challenge_then_pubkeyauth.bin", &both);

    // The same framing at each of the three TSRequest versions the client
    // branches on (MS-CSSP 3.1.5: version 5 is where the binding hash
    // replaces the sealed key).
    for version in [2u8, 4, 5, 6] {
        write(
            &d,
            &format!("version_{version}.bin"),
            &nla_support::server_ts_request(version, &challenge, &[]),
        );
    }

    // The crate's own builder, which encodes the fake server's version and
    // is the shape `nla_cssp_login.rs` drives the client with.
    write(
        &d,
        "testing_ts_request.bin",
        &remo_core::testing::ts_request(&challenge),
    );
    write(
        &d,
        "testing_ts_request_empty_token.bin",
        &remo_core::testing::ts_request(&[]),
    );

    // A long-form length header, which is the other branch of
    // `recv_ts_request` and the one an over-long length has to be rejected
    // in (SEC-07).
    write(
        &d,
        "long_form_length.bin",
        &nla_support::server_ts_request(6, &[0x41; 300], &[]),
    );
}

// ── spki ────────────────────────────────────────────────────────────────

fn seed_spki() {
    let d = dir("spki");
    for fixture in CERT_FIXTURES {
        let from = Path::new("..").join(fixture);
        match fs::read(&from) {
            Ok(bytes) => {
                let name = Path::new(fixture)
                    .file_name()
                    .expect("the fixture paths all name a file");
                write(&d, &name.to_string_lossy(), &bytes);
            }
            // Not fatal: the certificate fixtures are the proxy's, and this
            // crate must still seed the other four targets on a tree where
            // only remo-core and remo-spki are mounted.
            Err(e) => eprintln!("skipping {}: {e}", from.display()),
        }
    }
}

// ── cliprdr ─────────────────────────────────────────────────────────────

/// The steps the `cliprdr` target reads, each its tag byte and operands; the
/// table in that target's doc comment is the format.
mod clip_step {
    fn tagged(tag: u8, operands: &[&[u8]]) -> Vec<u8> {
        let mut out = vec![tag];
        for operand in operands {
            out.extend_from_slice(operand);
        }
        out
    }

    fn len(bytes: &[u8]) -> [u8; 2] {
        u16::try_from(bytes.len())
            .expect("a seed's message fits a u16")
            .to_le_bytes()
    }

    /// A message from the server, in one chunk as grd sends a short one.
    pub fn server(message: &[u8]) -> Vec<u8> {
        tagged(0, &[&len(message), message])
    }

    /// The same message in chunks of `size` bytes.
    pub fn chunks(size: u16, message: &[u8]) -> Vec<u8> {
        tagged(1, &[&size.to_le_bytes(), &len(message), message])
    }

    /// A key pressed and let go: the user's copy intent.
    pub fn key(scancode: u8) -> Vec<u8> {
        [tagged(3, &[&[scancode]]), tagged(4, &[&[scancode]])].concat()
    }

    /// The frontend offers `text`, once.
    pub fn offer(text: &str) -> Vec<u8> {
        tagged(7, &[&[1], &len(text.as_bytes()), text.as_bytes()])
    }

    /// The frontend's clock moves on by `ms`.
    pub fn clock(ms: i16) -> Vec<u8> {
        tagged(8, &[&ms.to_le_bytes()])
    }

    /// Both ways, to the remote only, to this computer only.
    pub fn direction(d: u8) -> Vec<u8> {
        tagged(9, &[&[d]])
    }

    /// Strip, strip-bidi, keep.
    pub fn controls(c: u8) -> Vec<u8> {
        tagged(10, &[&[c]])
    }

    pub fn files(count: u8, size: u16) -> Vec<u8> {
        tagged(11, &[&[count], &size.to_le_bytes()])
    }

    pub fn fetch(index: u8, offset: u16, len: u16) -> Vec<u8> {
        tagged(12, &[&[index], &offset.to_le_bytes(), &len.to_le_bytes()])
    }

    pub fn range_answer(stream: u8, bytes: &[u8]) -> Vec<u8> {
        tagged(13, &[&[stream], &len(bytes), bytes])
    }
}

/// One of each class of character the three modes treat differently
/// (docs/design/2026-09-28-clipboard.md, "The control-character setting"):
/// ESC and CSI (U+009B), which start a terminal's escape sequences, DEL, RLO
/// (U+202E) and RLI (U+2067), a CR with no LF after it, which the decoder
/// makes LF, and TAB, which every mode keeps.
const CLASSES: [u16; 7] = [0x001B, 0x009B, 0x007F, 0x202E, 0x2067, 0x000D, 0x0009];

/// The ends of the ranges the modes remove, U+0000 excepted since it ends
/// the text: C0 either side of TAB and LF, C1's two ends, and the first and
/// last bidi characters `strip-bidi` names in each of UAX #9's two ranges.
const EDGES: [u16; 10] = [
    0x0001, 0x0008, 0x000B, 0x001F, 0x0080, 0x009F, 0x202A, 0x202E, 0x2066, 0x2069,
];

/// MS-RDPECLIP 4.4.2 with the first units of its text overwritten, in place,
/// by `units`. Section 4 holds no text with a control character in it, so
/// its "hello world" leaves every mode the same text and the mode byte
/// nothing to tell apart; a copy of the dump, rather than a text built
/// here, keeps its header, dataLen and closing NUL the dump's own, and it
/// changes when the dump does.
fn marked_4_4_2(units: &[u16]) -> Vec<u8> {
    use remo_core::testing::RDPECLIP_4_4_2;
    const HEADER: usize = 8;
    let mut out = RDPECLIP_4_4_2.to_vec();
    // The text's units before its NUL: nothing may overwrite that.
    let room = (out.len() - HEADER) / 2 - 1;
    assert!(units.len() <= room, "4.4.2's text holds {room} units");
    for (i, unit) in units.iter().enumerate() {
        let at = HEADER + 2 * i;
        out[at..at + 2].copy_from_slice(&unit.to_le_bytes());
    }
    out
}

fn seed_cliprdr() {
    use clip_step::*;
    use remo_core::testing::{
        GRD_CLIPRDR_CAPS, RDPECLIP_4_1_1, RDPECLIP_4_1_2, RDPECLIP_4_1_3, RDPECLIP_4_1_5,
        RDPECLIP_4_1_6, RDPECLIP_4_2_1, RDPECLIP_4_2_2, RDPECLIP_4_4_1, RDPECLIP_4_4_2,
        RDPECLIP_4_4_3_1, RDPECLIP_4_4_3_2, RDPECLIP_4_4_4_1, RDPECLIP_4_4_4_2, RDPECLIP_4_5_1,
    };
    let d = dir("cliprdr");

    // 4.4.2's text: the offers below are the spec's own example going the
    // other way.
    const TEXT: &str = "hello world";
    // C, whose press and release are the user's copy intent (decision 8).
    const KEY: u8 = 0x2E;

    // The server's init: its capabilities, Monitor Ready (4.1.2) and the OK
    // (4.1.6) that answers this client's empty list.
    let init = |caps: &[u8]| {
        [
            server(caps),
            server(&RDPECLIP_4_1_2),
            server(&RDPECLIP_4_1_6),
        ]
    };
    let grd = init(&GRD_CLIPRDR_CAPS).concat();
    // A remote copy under way: the user's key, then the list after it
    // (4.2.1, which offers 13), which this client fetches; 4.4.2 answers.
    let copied = [grd.clone(), key(KEY), server(&RDPECLIP_4_2_1)].concat();

    // 4.5.4's file list as a Format Data Response: two descriptors,
    // File1.txt of 44 bytes and File2.txt of 10, flags 0x4064, archive,
    // write time 0x01CA55F32C305D08 (docs/design/2026-10-22-files-through-the-clipboard.md).
    let file_list_4_5_4 = {
        let mut data = 2u32.to_le_bytes().to_vec();
        for (name, size) in [("File1.txt", 44u32), ("File2.txt", 10)] {
            let mut d = [0u8; 592];
            d[0..4].copy_from_slice(&0x4064u32.to_le_bytes());
            d[36..40].copy_from_slice(&0x20u32.to_le_bytes());
            d[56..64].copy_from_slice(&0x01CA_55F3_2C30_5D08u64.to_le_bytes());
            d[68..72].copy_from_slice(&size.to_le_bytes());
            for (slot, unit) in d[72..]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(name.encode_utf16())
            {
                *slot = unit.to_le_bytes();
            }
            data.extend_from_slice(&d);
        }
        let mut pdu = vec![0x05, 0x00, 0x01, 0x00];
        pdu.extend_from_slice(&data_len(&data));
        pdu.extend_from_slice(&data);
        pdu
    };

    // A remote copy of an image (docs/design/2026-10-17-clipboard-images.md),
    // fetched only with images on: a list naming CF_DIB (8) alone, answered
    // by a 2x2 32-bit DIB, and one naming `image/png` beside 13, where the
    // image wins, answered by a 1x1 PNG's signature, IHDR and IEND (core
    // reads the IHDR's size and passes the rest through).
    let long_list = |formats: &[(u32, &str)]| {
        let mut data = Vec::new();
        for (id, name) in formats {
            data.extend_from_slice(&id.to_le_bytes());
            for unit in name.encode_utf16().chain([0]) {
                data.extend_from_slice(&unit.to_le_bytes());
            }
        }
        let mut pdu = vec![0x02, 0x00, 0x00, 0x00];
        pdu.extend_from_slice(&data_len(&data));
        pdu.extend_from_slice(&data);
        pdu
    };
    let response = |data: &[u8]| {
        let mut pdu = vec![0x05, 0x00, 0x01, 0x00];
        pdu.extend_from_slice(&data_len(data));
        pdu.extend_from_slice(data);
        pdu
    };
    let dib_2x2 = {
        let mut dib = Vec::new();
        for field in [40u32, 2, 2] {
            dib.extend_from_slice(&field.to_le_bytes());
        }
        dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
        dib.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
        for field in [0u32, 16, 0, 0, 0, 0] {
            dib.extend_from_slice(&field.to_le_bytes()); // BI_RGB, biSizeImage, ...
        }
        dib.extend_from_slice(&[0x10, 0x20, 0x30, 0xFF].repeat(4));
        dib
    };
    let png_1x1 = {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&1u32.to_be_bytes());
        png.extend_from_slice(&1u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        png.extend_from_slice(&0x1F15_C489u32.to_be_bytes());
        png.extend_from_slice(&0u32.to_be_bytes());
        png.extend_from_slice(b"IEND");
        png.extend_from_slice(&0xAE42_6082u32.to_be_bytes());
        png
    };

    let scenarios: [(&str, Vec<u8>); 17] = [
        // 4.1.1's capabilities, long names and the file bits.
        ("init_4_1_1", init(&RDPECLIP_4_1_1).concat()),
        ("init_grd", grd.clone()),
        // No capabilities before Monitor Ready: short names.
        (
            "init_4_1_2",
            [server(&RDPECLIP_4_1_2), server(&RDPECLIP_4_1_6)].concat(),
        ),
        // A second Monitor Ready, its capabilities 4.1.3's (the client's
        // own, which are 4.1.1's bytes).
        (
            "reinit_4_1_3",
            [grd.clone(), init(&RDPECLIP_4_1_3).concat()].concat(),
        ),
        (
            "copy_4_2_1_4_4_2",
            [copied.clone(), server(&RDPECLIP_4_4_2)].concat(),
        ),
        // The answer in 8-byte chunks, through the reassembly.
        (
            "copy_4_4_2_chunked",
            [copied.clone(), chunks(8, &RDPECLIP_4_4_2)].concat(),
        ),
        // The request abandoned 6 s on, past the 5 s timeout, then its
        // answer late.
        (
            "copy_timeout",
            [copied.clone(), clock(6_000), server(&RDPECLIP_4_4_2)].concat(),
        ),
        // The echo rule: the delivered text offered back, then again after
        // the echo window and a newer list (4.1.5).
        (
            "echo_4_4_2",
            [
                copied.clone(),
                server(&RDPECLIP_4_4_2),
                offer(TEXT),
                clock(1_500),
                server(&RDPECLIP_4_1_5),
                offer(TEXT),
            ]
            .concat(),
        ),
        // Lists without 13: formats 3, 8, 17 and a named one, and files.
        (
            "list_4_1_5",
            [grd.clone(), key(KEY), server(&RDPECLIP_4_1_5)].concat(),
        ),
        (
            "files_4_5_1",
            [grd.clone(), key(KEY), server(&RDPECLIP_4_5_1)].concat(),
        ),
        // A remote copy of files (4.5.1, 4.5.4), the size of entry 1 fetched
        // (4.4.3.1 answered by 4.4.4.1) and a range of entry 0 (4.4.3.2
        // answered by 4.4.4.2), then the remote moving on (4.1.5).
        (
            "download_4_5_4",
            [
                grd.clone(),
                key(KEY),
                server(&RDPECLIP_4_5_1),
                server(&file_list_4_5_4),
                fetch(1, 0, 0),
                server(&RDPECLIP_4_4_4_1),
                fetch(0, 0, 44),
                server(&RDPECLIP_4_4_4_2),
                server(&RDPECLIP_4_1_5),
                fetch(0, 0, 44),
            ]
            .concat(),
        ),
        // Files offered: the server's OK, its request for the list, a size
        // request (4.4.3.1) and a range request (4.4.3.2) answered by the
        // frontend, then one it cannot answer.
        (
            "upload_4_4_3",
            [
                grd.clone(),
                files(2, 44),
                server(&RDPECLIP_4_2_2),
                server(&[
                    0x04, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x14, 0xd0, 0x00, 0x00,
                ]),
                server(&RDPECLIP_4_4_3_1),
                server(&RDPECLIP_4_4_3_2),
                range_answer(2, &RDPECLIP_4_4_4_2[12..]),
                server(&RDPECLIP_4_4_3_2),
                range_answer(2, &[]),
            ]
            .concat(),
        ),
        // A local text offered, the server's OK to its list (4.2.2), and its
        // request for 13 (4.4.1), which this client answers.
        (
            "paste_4_2_2_4_4_1",
            [
                grd.clone(),
                offer(TEXT),
                server(&RDPECLIP_4_2_2),
                server(&RDPECLIP_4_4_1),
            ]
            .concat(),
        ),
        // The same with short format names.
        (
            "paste_short_names",
            [
                server(&RDPECLIP_4_1_2),
                server(&RDPECLIP_4_1_6),
                offer(TEXT),
                server(&RDPECLIP_4_2_2),
                server(&RDPECLIP_4_4_1),
            ]
            .concat(),
        ),
        (
            "image_dib",
            [
                grd.clone(),
                key(KEY),
                server(&long_list(&[(8, "")])),
                server(&response(&dib_2x2)),
            ]
            .concat(),
        ),
        (
            "image_png",
            [
                grd.clone(),
                key(KEY),
                server(&long_list(&[(13, ""), (0xD011, "image/png")])),
                server(&response(&png_1x1)),
            ]
            .concat(),
        ),
        // To the remote only: the list is not fetched, so the answer that
        // follows it answers nothing and is not delivered; to this computer
        // only: the offer is not shared.
        (
            "directions",
            [
                grd,
                direction(1),
                key(KEY),
                server(&RDPECLIP_4_2_1),
                server(&RDPECLIP_4_4_2),
                direction(2),
                offer(TEXT),
                direction(0),
            ]
            .concat(),
        ),
    ];

    // The fetches answered by texts the modes clean differently, so that a
    // mode that removes too little fails on the seeds themselves rather
    // than when a mutation happens to put that one character in a text.
    let marked = [
        ("classes", marked_4_4_2(&CLASSES)),
        ("edges", marked_4_4_2(&EDGES)),
    ];

    // The target's first byte, modulo 3, in `ClipboardControls`' order; 0 to
    // 2 all run with the frontend's clock, as the wasm and the live harness do.
    for (mode, name) in ["strip", "strip-bidi", "keep"].into_iter().enumerate() {
        let mode = u8::try_from(mode).expect("three modes");
        // The next mode set while the request is in flight, which the
        // answer is cleaned under.
        let changed = |answer: &[u8]| [copied.clone(), controls(mode + 1), server(answer)].concat();
        let mut seeds: Vec<(String, Vec<u8>)> = scenarios
            .iter()
            .map(|(scenario, steps)| (scenario.to_string(), steps.clone()))
            .collect();
        seeds.push(("copy_mode_change".into(), changed(&RDPECLIP_4_4_2)));
        for (label, answer) in &marked {
            seeds.extend([
                (
                    format!("copy_{label}"),
                    [copied.clone(), server(answer)].concat(),
                ),
                (
                    format!("copy_{label}_chunked"),
                    [copied.clone(), chunks(8, answer)].concat(),
                ),
                (format!("copy_mode_change_{label}"), changed(answer)),
            ]);
        }
        for (scenario, steps) in seeds {
            // The file scenarios run with files on: 12 keeps the mode (mod 3)
            // and the clock (12 / 3 is even) and sets the files bit. The
            // image ones with images on: 6 likewise, and sets the images bit.
            let first = if scenario.starts_with("download_") || scenario.starts_with("upload_") {
                mode + 12
            } else if scenario.starts_with("image_") {
                mode + 6
            } else {
                mode
            };
            let mut seed = vec![first];
            seed.extend_from_slice(&steps);
            write(&d, &format!("{name}_{scenario}.bin"), &seed);
        }
    }
}

// ── rdpsnd ──────────────────────────────────────────────────────────────

/// The rdpsnd PDU a `remo_core::testing` frame carries: the bytes after
/// the one CHANNEL_PDU_HEADER (MS-RDPBCGR 2.2.6.1.1, FIRST | LAST) whose
/// length is what follows it, which ends the frame.
fn channel_payload(frame: &[u8]) -> &[u8] {
    (0..frame.len().saturating_sub(8))
        .find(|&at| {
            let le = |i: usize| u32::from_le_bytes(frame[i..i + 4].try_into().unwrap());
            le(at) as usize == frame.len() - at - 8 && le(at + 4) == 3
        })
        .map(|at| &frame[at + 8..])
        .expect("a static channel frame")
}

/// `pdus`, each behind the target's little-endian u16 length.
fn framed(pdus: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for pdu in pdus {
        out.extend_from_slice(&u16::try_from(pdu.len()).unwrap().to_le_bytes());
        out.extend_from_slice(pdu);
    }
    out
}

fn seed_rdpsnd() {
    use remo_core::testing::{rdpsnd_formats, rdpsnd_wave};
    let d = dir("rdpsnd");
    let formats = rdpsnd_formats();
    let formats = channel_payload(&formats);
    let wave = rdpsnd_wave(&[0x11; 64]);
    let wave = channel_payload(&wave);
    write(&d, "formats.bin", &framed(&[formats]));
    write(&d, "formats_then_wave2.bin", &framed(&[formats, wave]));
    write(&d, "wave2_unnegotiated.bin", &framed(&[wave]));
}

// ── drdynvc ──────────────────────────────────────────────────────────────

/// DVC PDUs (MS-RDPEDYC 2.2): the session's own fixtures' graphics and
/// display control channels, then the shapes the multiplexer reassembles
/// and closes, each sequence framed as the target reads it, behind a first
/// byte saying whether audio is on.
fn seed_drdynvc() {
    use remo_core::testing::{
        display_control_caps, display_control_open, gfx_channel_open, gfx_h264_key_frame,
        gfx_reset_graphics,
    };
    let d = dir("drdynvc");
    let caps = [0x50u8, 0x00, 0x02, 0x00]; // CAPS version 2
    let gfx = [
        channel_payload(&gfx_channel_open()).to_vec(),
        channel_payload(&gfx_reset_graphics(1024, 768)).to_vec(),
        channel_payload(&gfx_h264_key_frame()).to_vec(),
    ];
    let display = [
        channel_payload(&display_control_open()).to_vec(),
        channel_payload(&display_control_caps(16, 8192, 8192)).to_vec(),
    ];
    let with = |audio: u8, pdus: &[&[u8]]| [vec![audio], framed(pdus)].concat();
    let gfx: Vec<&[u8]> = std::iter::once(&caps[..])
        .chain(gfx.iter().map(Vec::as_slice))
        .collect();
    write(&d, "caps_gfx_reset_h264.bin", &with(0, &gfx));
    let display: Vec<&[u8]> = display.iter().map(Vec::as_slice).collect();
    write(&d, "display_control.bin", &with(0, &display));
    // An audio channel (id 7), its Training PDU fragmented over a
    // DATA_FIRST of 8 bytes and a DATA, then a CLOSE and the soft-sync.
    let mut create = vec![0x10, 7];
    create.extend_from_slice(b"AUDIO_PLAYBACK_DVC\0");
    let training = [0x06, 0x00, 0x04, 0x00, 0x34, 0x12, 0x00, 0x04];
    let mut first = vec![0x20, 7, 8]; // DATA_FIRST, Sp 0 (u8 length)
    first.extend_from_slice(&training[..5]);
    let mut data = vec![0x30, 7];
    data.extend_from_slice(&training[5..]);
    let close = [0x40u8, 7];
    let soft_sync = [0x80u8, 0, 12, 0, 0, 0, 0, 0, 0, 0];
    write(
        &d,
        "audio_fragments_close_softsync.bin",
        &with(1, &[&caps, &create, &first, &data, &close, &soft_sync]),
    );
}

// ── policy_frame ─────────────────────────────────────────────────────────

/// The three kinds of frame the proxy writes, from the writer itself: a pin
/// policy, the insecure one, and the system roots where the host has a
/// bundle (skipped where it has none, since the writer refuses an empty
/// root store).
fn seed_policy_frame() {
    use remo_tls::ServerTls;
    let d = dir("policy_frame");
    let pins =
        ServerTls::pinning(&["sha256//AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".to_string()])
            .expect("a pin of 32 zero bytes parses");
    write(
        &d,
        "pins.bin",
        &pins.policy_frame("rdp.example").expect("a pin frame").bytes,
    );
    write(
        &d,
        "insecure.bin",
        &ServerTls::insecure()
            .policy_frame("127.0.0.1")
            .expect("an insecure frame")
            .bytes,
    );
    match ServerTls::default().policy_frame(&remo_tls::longest_frame_name()) {
        Ok(frame) => write(&d, "roots_longest_name.bin", &frame.bytes),
        Err(e) => println!("no roots seed: {e:?}"),
    }
}

// ── redirection ──────────────────────────────────────────────────────────

/// The redirection PDUs `remo_core::testing` carries, with and without a
/// RedirectionGuid, as the body `ServerRedirection::parse` reads: the first
/// offset of the framed PDU the parser accepts, so the framing's length
/// needs no second spelling here.
fn seed_redirection() {
    use remo_core::testing::{redirection, redirection_with_guid};
    use remo_core::ServerRedirection;
    let d = dir("redirection");
    let body = |frame: &[u8]| -> Vec<u8> {
        (0..frame.len())
            .find(|&p| ServerRedirection::parse(&frame[p..]).is_ok())
            .map(|p| frame[p..].to_vec())
            .expect("the fixture parses at some offset")
    };
    write(
        &d,
        "token_and_credentials.bin",
        &body(&redirection(
            1,
            b"Cookie: msts=3640205228.15629.0000\r\n",
            "grd-user",
            "one-time",
        )),
    );
    write(
        &d,
        "with_guid.bin",
        &body(&redirection_with_guid(
            7,
            b"Cookie: msts=1\r\n",
            "u",
            "p",
            b"G\0U\0I\0D\0",
        )),
    );
}

// ── login ────────────────────────────────────────────────────────────────

/// The scripted server's login streams after the X.224 Connection Confirm,
/// which the target prepends itself: the default script, one cut short
/// after the joins, and one with every static channel this client names.
fn seed_login() {
    use remo_core::protocol::x224::PROTOCOL_SSL;
    use remo_core::testing::{
        connection_confirm, Script, CLIPRDR_CHANNEL, DRDYNVC_CHANNEL, RDPSND_CHANNEL,
    };
    let d = dir("login");
    let skip = connection_confirm(Some(PROTOCOL_SSL)).len();
    let after_confirm = |bytes: Vec<u8>| bytes[skip..].to_vec();
    write(
        &d,
        "complete.bin",
        &after_confirm(Script::default().complete()),
    );
    write(
        &d,
        "until_joined.bin",
        &after_confirm(Script::default().until_joined()),
    );
    let channels = Script {
        channels: vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, CLIPRDR_CHANNEL],
        fastpath_input: true,
        ..Script::default()
    };
    write(
        &d,
        "channels_fastpath.bin",
        &after_confirm(channels.complete()),
    );
}

// ── the targets of 2026-10-31 (D-9) ──────────────────────────────────────

/// Connection Confirms (MS-RDPBCGR 2.2.1.2): each selection the scripted
/// server can make, and one with no RDP_NEG_RSP.
fn seed_x224_confirm() {
    use remo_core::protocol::x224::{PROTOCOL_HYBRID, PROTOCOL_RDSTLS, PROTOCOL_SSL};
    use remo_core::testing::connection_confirm;
    let d = dir("x224_confirm");
    write(&d, "ssl.bin", &connection_confirm(Some(PROTOCOL_SSL)));
    write(&d, "hybrid.bin", &connection_confirm(Some(PROTOCOL_HYBRID)));
    write(&d, "rdstls.bin", &connection_confirm(Some(PROTOCOL_RDSTLS)));
    write(&d, "no_neg_rsp.bin", &connection_confirm(None));
}

/// MCS Connect Responses (T.125 11.2) with the GCC server data: the default
/// channels, every channel this client names with a message channel and the
/// echoed protocols, and a refusal.
fn seed_gcc_response() {
    use remo_core::protocol::x224::PROTOCOL_SSL;
    use remo_core::testing::{
        connect_response, connect_response_echoing, CHANNELS, CLIPRDR_CHANNEL, DRDYNVC_CHANNEL,
        MSG_CHANNEL, RDPSND_CHANNEL,
    };
    let d = dir("gcc_response");
    write(&d, "default.bin", &connect_response(0, &CHANNELS, None));
    write(
        &d,
        "every_channel_echoed.bin",
        &connect_response_echoing(
            0,
            &[RDPSND_CHANNEL, DRDYNVC_CHANNEL, CLIPRDR_CHANNEL],
            Some(MSG_CHANNEL),
            Some(PROTOCOL_SSL),
        ),
    );
    write(&d, "refused.bin", &connect_response(1, &[], None));
}

/// A fast-path update PDU's body, past the header the target writes itself
/// (the length takes two bytes from 128).
fn fastpath_body(frame: &[u8]) -> &[u8] {
    if frame[1] & 0x80 != 0 {
        &frame[3..]
    } else {
        &frame[2..]
    }
}

/// The fixtures' fast-path updates, each behind the target's u16 length.
fn seed_fastpath() {
    use remo_core::testing::{fastpath_bitmap, fastpath_pointer_hide};
    let d = dir("fastpath");
    let bitmap = fastpath_bitmap();
    let hide = fastpath_pointer_hide();
    write(&d, "bitmap.bin", &framed(&[fastpath_body(&bitmap)]));
    write(
        &d,
        "bitmap_then_pointer_hidden.bin",
        &framed(&[fastpath_body(&bitmap), fastpath_body(&hide)]),
    );
}

/// The scripted server's own frames after a login, as the session reads
/// them: the graphics and display control channels, a deactivation and
/// reactivation, a redirection, fast-path updates, the audio formats.
fn seed_session() {
    use remo_core::testing::{
        deactivate_all, demand_active, display_control_caps, display_control_open, fastpath_bitmap,
        fastpath_pointer_hide, fontmap, gfx_channel_open, gfx_h264_key_frame, gfx_reset_graphics,
        mcs_indication, rdpsnd_formats, redirection, IO_CHANNEL,
    };
    let d = dir("session");
    // `Script::default()`'s share id, which the login left the session with.
    let share_id = 0x0003_0003;
    write(
        &d,
        "graphics_reset_h264.bin",
        &[
            gfx_channel_open(),
            gfx_reset_graphics(1024, 768),
            gfx_h264_key_frame(),
        ]
        .concat(),
    );
    write(
        &d,
        "display_control.bin",
        &[display_control_open(), display_control_caps(16, 8192, 8192)].concat(),
    );
    write(
        &d,
        "deactivate_reactivate.bin",
        &[
            mcs_indication(IO_CHANNEL, &deactivate_all(share_id)),
            mcs_indication(IO_CHANNEL, &demand_active(share_id)),
            fontmap(share_id),
        ]
        .concat(),
    );
    write(
        &d,
        "redirection.bin",
        &redirection(
            1,
            b"Cookie: msts=3640205228.15629.0000\r\n",
            "grd-user",
            "one-time",
        ),
    );
    write(
        &d,
        "fastpath.bin",
        &[fastpath_bitmap(), fastpath_pointer_hide()].concat(),
    );
    write(&d, "audio_formats.bin", &rdpsnd_formats());
}

/// The two measurements (MS-RDPBCGR 2.2.14.1): connect-time, an RTT request,
/// a bandwidth start, a payload and the stop with its payload length; and
/// continuous, an RTT request, a start and a stop; each PDU behind the
/// target's u16 length.
fn seed_autodetect() {
    use remo_core::testing::autodetect_request;
    let d = dir("autodetect");
    let connect_time = [
        autodetect_request(1, 0x1001, None),
        autodetect_request(2, 0x1014, None),
        autodetect_request(3, 0x0002, Some(64)),
        autodetect_request(4, 0x002B, Some(0)),
    ];
    let pdus: Vec<&[u8]> = connect_time.iter().map(Vec::as_slice).collect();
    write(&d, "connect_time.bin", &framed(&pdus));
    let continuous = [
        autodetect_request(5, 0x0001, None),
        autodetect_request(6, 0x0014, None),
        autodetect_request(7, 0x0429, None),
    ];
    let pdus: Vec<&[u8]> = continuous.iter().map(Vec::as_slice).collect();
    write(&d, "continuous.bin", &framed(&pdus));
}

/// DISPLAYCONTROL_CAPS_PDUs (MS-RDPEDISP 2.2.2.1), out of the fixture's
/// DYNVC_DATA, behind the target's u16 length: the test server's caps and a
/// small display.
fn seed_rdpedisp() {
    use remo_core::testing::display_control_caps;
    let d = dir("rdpedisp");
    // Past the DYNVC_DATA header's two bytes (cmd and the channel id).
    let caps = |m, a, b| channel_payload(&display_control_caps(m, a, b))[2..].to_vec();
    write(&d, "caps_grd.bin", &framed(&[&caps(16, 8192, 8192)]));
    write(&d, "caps_one_small.bin", &framed(&[&caps(1, 1920, 1080)]));
}

/// The RDSTLS exchange (MS-RDPBCGR 5.4.5.3): the capabilities and an
/// accepting response, a refusing one, and the whole login after an accepted
/// sign-in, the Connection Confirm the target prepends taken off.
fn seed_rdstls() {
    use remo_core::protocol::x224::PROTOCOL_RDSTLS;
    use remo_core::testing::{connection_confirm, rdstls_capabilities, rdstls_response, Script};
    let d = dir("rdstls");
    write(
        &d,
        "accepted.bin",
        &[rdstls_capabilities(), rdstls_response(0)].concat(),
    );
    write(
        &d,
        "refused.bin",
        &[rdstls_capabilities(), rdstls_response(1)].concat(),
    );
    let script = Script {
        protocol: Some(PROTOCOL_RDSTLS),
        ..Script::default()
    };
    let skip = connection_confirm(Some(PROTOCOL_RDSTLS)).len();
    write(&d, "accepted_then_login.bin", &script.complete()[skip..]);
}

fn main() {
    seed_policy_frame();
    seed_redirection();
    seed_login();
    seed_x224_confirm();
    seed_gcc_response();
    seed_fastpath();
    seed_session();
    seed_autodetect();
    seed_rdpedisp();
    seed_rdstls();
    seed_drdynvc();
    seed_zgfx();
    seed_rle();
    seed_rdpgfx();
    seed_ts_request();
    seed_spki();
    seed_cliprdr();
    seed_rdpsnd();
}
