# Changes — overnight engineering audit, 2026-10-22

Chronological. Each row is one change of the audit's work, in the batch or line of work named; the reason is given in brief.

| # | Line of work | Paths | What and why | Backlog id |
|---|---|---|---|---|
| 1 | batch-a | `remo-core/src/client/{mod,pdu}.rs`, `todo.md` | Walk every Share Control PDU of an MCS indication by `totalLength`; bitmaps queued, bad lengths end the indication (DEC-006). | PROTO-004 |
| 2 | batch-a | `remo-core/src/protocol/drdynvc.rs`, `tests/core_channels_drdynvc.rs`, `todo.md` | Answer a server's DYNVC_CLOSE of an open channel (MS-RDPEDYC 3.2.5.2), ignore one of a closed channel (DEC-005). | PROTO-001 |
| 3 | batch-a | same files | Soft-sync response as 2.2.5.2: header, Pad, u32 NumberOfTunnels (6 bytes). | PROTO-002 |
| 4 | batch-a | `remo-core/src/client/surface.rs`, `todo.md` | Surface bits destRight/destBottom exclusive on the wire (2.2.9.2.1) made inclusive in `Bitmap`. | PROTO-005 |
| 5 | batch-a | `todo.md` | CL-21 settled by the spec read: channel id 0 has no meaning in 2.2.1.4.4. | PROTO-009 |
| 6 | batch-a | `remo-core/src/protocol/cliprdr/pdu.rs` | Remove `ClipboardBytes::into_vec` (no caller). | DEAD-001 |
| 7 | batch-b | `remo-core/src/protocol/drdynvc.rs` | A whole DATA_FIRST or a new CREATE_REQ drops a stale DVC fragment. | BUG-001 |
| 8 | batch-b | `remo-core/src/protocol/tpkt.rs`, `CLAUDE.md` | Trace dumps redact a Server Redirection PDU's body (token, one-time credential). | SEC-001 |
| 9 | batch-b | `fuzz/fuzz_targets/rdpgfx_dispatch.rs` | Fuzz target wraps its input as an uncompressed ZGFX segment; cov 110 → 1151. | TST-003 |
| 10 | batch-c | `remo-core/src/protocol/cliprdr/{handler,mod,pdu}.rs`, `remo-wasm/src/lib.rs`, design, `CLAUDE.md` | A server's file range request held to `MAX_FILE_RANGE_BYTES`; longer answers FAILed. | BUG-002 |
| 11 | batch-c | `remo-core/src/protocol/rdpgfx/mod.rs` | `PaintBudget`: the surface writes of one RDPGFX message bounded. | BUG-003 |
| 12 | batch-d | `remo-core/src/client/{bitmap_update,surface,fastpath,mod}.rs` | `UpdateBudget`: decoded bitmap bytes of one PDU bounded. | BUG-010 |
| 13 | batch-d | `remo-core/src/client/{fastpath,mod}.rs`, geometry design | A fast-path update's line is `trace`, so Details keeps the login's lines. | REF (fastpath debug) |
| 14 | batch-d | `remo-core/src/protocol/rdpgfx/mod.rs` | Held/unplaced H.264 pictures placed by a later mapping (`placed_at`). | BUG-004 |
| 15 | batch-d | `remo-core/src/protocol/rdpsnd.rs` | rdpsnd refuses a PCM format at 0 samples/s. | BUG-008 (core) |
| 16 | batch-d | `remo-core/src/protocol/cliprdr/{handler,files}.rs`, design | An empty remote file list copies nothing (NoText). | BUG-013 |
| 17 | batch-d | `remo-core/src/protocol/cliprdr/dib.rs`, images design | A DIB's fourth mask must be a disjoint whole-byte mask. | BUG-005 |
| 18 | batch-d | `remo-core/src/client/event.rs`, `tests/client_pointer_rgba.rs` | Pointer converted only up to 384 × 384. | BUG-009 |
| 19 | batch-d | `remo-wasm/src/{login,options}.rs`, `tests/options_browser.rs` | A dropped login request wipes the password; read last. | SEC (password wipe, P3) |
| 20 | batch-d | `remo-wasm/src/options.rs` | A pasted file's FILETIME accepted (was refused for every date since 1629). | WASM-001 |
| 21 | batch-e | `static/index.html`, `static/input.test.mjs` | A reconnect attempt whose login fails keeps the session view; tests fail attempts in the wasm's order. | BUG-011 |
| 22 | batch-e | `static/input.mjs`, `static/input.test.mjs`, `CLAUDE.md` | A rejoin cut again on the browser's leg (1006/1001) keeps its token (D5). | BUG (rejoin-dropped) |
| 23 | batch-e | `static/index.html`, `static/input.test.mjs` | Cancel during the clipboard prompt stops that Connect. | BUG-012 |
| 24 | batch-e | `static/index.html`, `static/input.test.mjs` | Sound the browser cannot play is said once on the bar. | BUG-008 (page) |
| 25 | batch-e | `remo-wasm/src/session.rs`, `tests/session_loop.rs` | A Disconnect during a redirect's reconnect or login ends the task there. | BUG-021 |
| 26 | batch-e | `static/index.html`, tests | Frame reports made before `live()` are held and flushed to the attempt's controller. | WASM-002 |
| 27 | batch-f | `remo-core/src/bitmap.rs` | 15-bpp bitmaps convert as RGB555. | BUG-014 |
| 28 | batch-f | `static/index.html`, tests | A redirect ends both file offers; a range read for the old login goes nowhere. | BUG-019 |
| 29 | batch-f | `static/index.html`, tests | A touch screen's zoom ends with its session. | BUG-018 |
| 30 | batch-f | `remo-live/tests/connect.rs` | The malformed-confirm test reaches the check it names. | TST-005 |
| 31 | batch-g | `remo-core/src/client/fastpath.rs` | A compressed fast-path fragment ends its chain. | P3 |
| 32 | batch-g | `remo-core/src/protocol/rdpgfx/mod.rs` | A replaced surface hands on its held pictures. | P3 |
| 33 | batch-g | same | A never-reported frame is said once a channel. | P3 |
| 34 | batch-g | `remo-proxy/src/steps.rs`, tests, design | The dial's steps leave the outcome its line. | P3 |
| 35 | batch-g | `remo-wasm/src/socket.rs`, tests | An older proxy's ERROR text is capped and escaped. | P3 |
| 36 | batch-h | `remo-core/src/protocol/t125/mcs.rs`, `client/login.rs` | A Connect Response naming I/O channel 65535 is refused; one named constant. | P3 |
| 37 | batch-h | `static/index.html` | Disconnect forgets the rejoin token. | P3 |
| 38 | batch-h | `static/input.mjs`, `index.html`, tests | Empty remote files saved; a late size refusal stands; directory sizes count for nothing. | P3 ×3 |
| 39 | batch-h | `remo-core/src/protocol/cliprdr/files.rs` | A remote directory's listed size is delivered as 0. | P3 |
| 40 | batch-h | `static/index.html`, tests | Fit whose login size is a fixed choice's stays Fit. | BUG-042 |
| 41 | batch-h | `static/index.html`, tests | Use all screens keeps the Disconnect icon and shows no Full screen button. | BUG-043, BUG-044 |
| 42 | batch-h | `static/index.html`, tests | A session's end closes its popovers and forgets its resize wait. | BUG-047, BUG-048 |
| 43 | batch-h | `static/index.html`, tests | Use all screens' bar lines are said through sayOnBar. | BUG-045 |
| 44 | batch-h | `static/index.html`, tests | A finger on the letterbox at a drop is forgotten. | BUG-046 |
| 45 | batch-i | `remo-core/src/protocol/cliprdr/files.rs`, design | File names with bidi formatting characters refused. | SEC-002 |
| 46 | batch-i | `remo-tls/src/lib.rs` | A `--server-ca` directory with no usable anchor is a start-up error. | TLS-001 |
| 47 | batch-i | `remo-tls/src/lib.rs` | Pinning nothing is an error. | TLS-002 |
| 48 | batch-i | `remo-core/src/client/options.rs`, `static/input.mjs`, `todo.md` | Three stale doc lines. | P3 ×3 |
| 49 | batch-i | `fuzz/`, `Makefile`, `CLAUDE.md` | A fuzz target for the DVC multiplexer. | P3 |
| 50 | batch-i | `remo-core/src/client/channel.rs` | A bulk-compressed static channel chunk is dropped with its chain, one warning. | BUG-034 |
| 51 | batch-i | `remo-core/src/protocol/rdpgfx/mod.rs` | A ResetGraphics leaves totalFramesDecoded counting (MS-RDPEGFX 2.2.2.13). | BUG-032 |
| 52 | batch-i | `rdpsnd.rs`, `drdynvc.rs`, `client/mod.rs`, `client/channel.rs` | A Wave PDU lost in reassembly ends rdpsnd's wait, on the static channel and the DVC. | BUG-023 |
| 53 | batch-i | `remo-core/src/client/channel.rs` | A compressed FIRST reports its message lost, so cliprdr and rdpsnd hear of it. | BUG-034 |
| 54 | batch-j | `remo-core/src/protocol/t125/mcs.rs`, two fixtures | Attach User Confirm's initiator read only with its PER presence bit set. | BUG-031 |
| 55 | batch-j | `x224.rs`, `login.rs` | The X.224 layer rebuilt after CredSSP carries the whole negotiation; dead `requested()` removed. | DEAD-004 |
| 56 | batch-j | `rdpgfx/codec.rs` | The AVC444 LC=3 test reaches the arm that refuses it. | TST-009 |
| 57 | batch-j | `rdpgfx/mod.rs`, `CLAUDE.md` | A picture with no H.264 bytes is not handed on. | BUG-028 |
| 58 | batch-j | `static/input.mjs`, tests | A reconnect's go-live keeps the bar out while it is in use. | BUG-037 |
| 59 | batch-j | `static/index.html`, tests | A reconnect does not count toward, or reshow, the bar hint. | BUG-041 |
| 60 | batch-j | `cssp.rs`, `static/input.mjs`, guards | A refusal of the NEGOTIATE does not blame the password. | DOC-004 |
| 61 | batch-j | `cliprdr/handler.rs`, `fuzz/fuzz_targets/cliprdr.rs` | The paused direction through the handler, its properties and the fuzzer. | TST-008 |
| 62 | batch-j | `cliprdr/files.rs` | Why the offer-to-list fallback hides nothing (doc only). | REF-002 |
| 63 | batch-j | `rdpgfx/mod.rs`, `blit.rs` | SurfaceToSurface clips by `clip_rect_to_surface`. | REF-003 |
| 64 | batch-j | `display/monitors.rs`, `rdpedisp.rs`, wasm guard | One copy of the monitor side range. | REF-001, REF-004 |
| 65 | batch-j | `dpi.rs`, `pointer.rs`, `remo-wasm/src/cursors.rs` | One copy of the hotspot-on-the-image rule. | REF-005, DEAD-005 |
| 66 | batch-j | `remo-wasm/src/desk.rs` | The Desk leaves the unserved-view rule to core. | DEAD-006 |
| 67 | batch-j | `remo-wasm/src/login.rs` | `without_layout` documented as public for the session loop's tests. | DEAD-007 |
| 68 | batch-j | `remo-wasm/src/session.rs`, `input.rs`, tests | A session of several monitors is sent no one-desktop size. | TST-011 |
| 69 | batch-j | `nla/ntlm.rs`, tests | An NTLM AUTHENTICATE with a MIC needs the NEGOTIATE. | TST-010 |
| 70 | batch-j | `remo-wasm/tests/options_browser.rs` | The browser test of directions knows paused (it failed before). | TST-013 |
| 71 | batch-j | two browser tests | `expect_err`, as clippy for wasm32 asks. | TST-013 |
| 72 | batch-j | `remo-wasm/src/options.rs`, browser test | A view detached by a memory growth is refused (it threw through the wasm). | WASM-003 |
| 73 | batch-k | `client/login.rs`, `client/pdu.rs` | Login walks every Share Control PDU of an indication, as `recv_event` does. | REF-008 |
| 74 | batch-k | `remo-wasm/src/events.rs`, `remo-live/tests/live_clipboard.rs` | Comments say `Deactivated` is reserved (CH-53). | DEAD-002 |
| 75 | batch-k | `protocol/drdynvc.rs` | An outgoing DVC message past 1,590 bytes is fragmented (DATA_FIRST + DATA). | BUG-022 |
| 76 | batch-k | `nla/cssp.rs` | One walk of a TSRequest's fields; the indefinite length refused where read. | REF-006 |
| 77 | batch-k | `display/monitors.rs`, `display/dpi.rs` | Geometry kept public for the desktop client is the tests' now; docs say what the browser hands core. | DEAD-003 |
| 78 | batch-k | `remo-proxy/src/tests.rs`, `CLAUDE.md` | A guard holds the wasm's copy of the note and step grammar. | REF-010 |
| 79 | batch-k | `t125/mcs.rs`, `login.rs`, `testing.rs`, four test files | A Channel Join Confirm is held to the channel its join asked for. | PROTO-008 |
| 80 | batch-k | `todo.md` | TODO's rows the audit settled. | PROTO-006, PROTO-007, PROTO-008 |
| 81 | batch-k | `cliprdr/mod.rs`, `handler.rs`, `files.rs`, `remo-wasm/src/events.rs`, `static/input.mjs`, fuzz target, files design | A list of too many files is said by its count (a fuzz crash). | BUG-049 |
| 82 | batch-k | `fuzz/src/bin/seed.rs`, `fuzz/seeds/cliprdr/`, `todo.md` | Seeds for the image clipboard. | TST-002 |
| 83 | follow-up | `todo.md`, this directory | No 32-bit test target, at the maintainer's decision. | TST-001 |
| 84 | follow-up | `remo-proxy/src/{origin,lib,main,tests}.rs`, `remo-proxy/tests/{proxy_cli.rs,common/mod.rs}`, both READMEs, `CLAUDE.md` | The HTTPS listener's default Origin rule requires https; the plain listener's is unchanged. | DEC-REQ-002, SEC-004 |
| 85 | follow-up | `remo-core/src/client/event.rs`, `todo.md` | `Resize`'s doc no longer promises a reactivation's size. | PROTO-014 |
| 86 | follow-up | `remo-wasm/src/timer.rs` | Say why a dropped sleep leaves its timer armed, and when to change that. | REF-011 |
| 87 | follow-up | `static/index.html`, `static/input.test.mjs`, `docs/design/2026-10-19-reconnect.md`, `CLAUDE.md` | A reconnect asks for the size the session was running; the card keeps its own. | DEC-REQ-001 |
| 88 | follow-up | `remo-core/src/protocol/{zgfx,drdynvc}.rs`, `rdpgfx/mod.rs`, `client/mod.rs`, `testing.rs`, core tests and benches, `fuzz/fuzz_targets/{zgfx,drdynvc}.rs`, `CLAUDE.md` | A ZGFX payload that cannot be read whole ends the session; every payload after it is refused. | BUG-007, DEC-REQ-004 |
| 89 | follow-up | `remo-core/src/protocol/zgfx.rs`, the segment fixtures, `remo-wasm/tests/session_loop.rs`, `todo.md`, `CLAUDE.md` | A segment whose compression type is not RDP8's loses the stream. | PROTO-006 |
| 90 | follow-up | `static/input.mjs`, `static/input.test.mjs`, `remo-core/src/protocol/zgfx.rs`, `docs/design/2026-10-19-connect-details.md` | The card names a lost picture stream; no automatic reconnect after it. | DEC-REQ-004 |
| 91 | follow-up | `remo-core/src/protocol/drdynvc.rs`, `client/{mod,channel}.rs`, `zgfx.rs`, `tests/core_channels_drdynvc.rs`, `CLAUDE.md` | Graphics data lost in the static channel's reassembly or over a DVC cap loses the stream too; a fragile property fixed; three branches pinned. | BUG-007 |
| 92 | follow-up | `remo-core/src/core/{lines,mod}.rs`, `protocol/rdpgfx/{mod,codec}.rs`, `CLAUDE.md`, `todo.md` | One RDPGFX message writes at most 16 lines of a kind, then one line counting the rest. | BUG-006 |
| 93 | follow-up | `static/input.mjs`, `static/index.html`, `static/input.test.mjs`, `docs/design/2026-10-19-connect-details.md` | Details keeps the first 500 of its 2,000 lines whatever comes, and marks what went. | BUG-006 |
| 94 | follow-up | `remo-core/src/core/lines.rs`, `protocol/rdpgfx/mod.rs`, `test_log.rs` | The codec warning goes through the bound too; the count keeps its lines' target. From the review. | BUG-006 |
| 95 | after deploy | `remo-core/src/protocol/cliprdr/{handler,mod}.rs`, `CLAUDE.md`, the files design | The server's file range requests are served up to 8 at a time. | BUG-050 |
| 96 | batched channel sends (2026-10-23) | `remo-core/src/{client/mod.rs,protocol/t125/mcs.rs}`, `remo-wasm/benches/transport.rs` | Bench of a 128 KiB file range answer's send path against the unchanged loop, moved into `McsClient::send_data_chunks`: 82 messages, 131.68 µs. | PERF-001 |
| 97 | same work | `CLAUDE.md`, `remo-core/src/protocol/{tpkt,x224,sec}.rs`, `t125/mcs.rs`, `testing.rs`, `client/mod.rs`, `tests/core_channels_cliprdr.rs`, `remo-wasm/tests/wasm_page_tunnel.rs` | A static channel message's chunks leave in sends of at most `MAX_SEND_LEN` (65,535) bytes: 3 messages, 93.53 µs (−29%). Rule written into CLAUDE.md first. | PERF-001 |
| 98 | same work | `remo-core/src/{client/mod.rs,protocol/autodetect.rs}`, `tests/core_channels_autodetect.rs`, `todo.md` | A continuous bandwidth measurement counts the bytes the session receives (MS-RDPBCGR 3.2.5.14); CL-9 closed. | PROTO-010 |
| 99 | same work | `remo-core/src/protocol/{tpkt,x224,sec}.rs`, `t125/mcs.rs`, `tests/cliprdr_allocs.rs` | From the review: each layer hands the next its frames one at a time, so a batched send holds at most one send buffer (2,000 chunks held 6.66 MB before); 87.69 µs. The CL-7/CL-53 comment goes back to its test. | PERF-001 |
| 100 | live rows (2026-10-23) | `CLAUDE.md` | The rules first: login refuses a changed protocol echo; only the dynamic channels this client reads are accepted. | DEC-REQ-003, BUG-024 |
| 101 | login rows track (2026-10-23) | `remo-core/src/client/login.rs`, `testing.rs` | Server Core Data echoing other requested protocols ends the login (MS-RDPBCGR 3.2.5.3.4). | DEC-REQ-003, SEC-003 |
| 102 | same track | `remo-core/src/client/{pdu,login,options}.rs`, `tests/nla_zeroize_transport.rs` | Client Info says INFO_NOAUDIOPLAYBACK without audio and drops INFO_FORCE_ENCRYPTED_CS_PDU (2.2.1.11.1.1). | PROTO-003 |
| 103 | same track | `remo-core/src/protocol/drdynvc.rs`, `tests/core_channels_drdynvc.rs` | Only the dynamic channels this client reads are accepted; every other CREATE_REQ gets E_FAIL (MS-RDPEDYC 2.2.2.2). | BUG-024 |
| 104 | legacy lines track (2026-10-23) | `remo-core/src/client/{bitmap_update,fastpath,nscodec,surface}.rs`, `core/rle.rs`, `CLAUDE.md` | The legacy bitmap path holds one PDU's lines to 16 a kind with a count; the decoders return their faults. | BUG-006 (DEC-027's leftover) |
| 105 | after merging both tracks | `CLAUDE.md`, `todo.md` | From the reviews: the DVC refusal codes worded as they are, the pointer half of the line rule written before its work, and the TODO rows closed and found. | BUG-024, BUG-052, DEC-REQ-005 |
| 106 | NTLM track (2026-10-23), merged later at row 112 | `remo-core/src/protocol/nla/ntlm.rs`, `tests/nla_ntlm_vectors.rs` | Z(24) for the LmChallengeResponse after an MsvAvTimestamp (MS-NLMP 3.1.5.1.2). | PROTO-013 |
| 107 | same track | same files | MsvAvChannelBindings of Z(16) after an MsvAvTimestamp (3.1.5.1.2, 2.2.2.1). | PROTO-013 |
| 108 | large pointer track (2026-10-23) | `remo-core/src/client/fastpath.rs`, `testing.rs`, `client/mod.rs` | The fast-path Large Pointer update (0x0C, MS-RDPBCGR 2.2.9.1.2.1.11) is read into `PointerEvent::Update`, through the fragment reassembly, with one mask tail shared with the New Pointer. | BUG-051, PROTO-012 |
| 109 | same track | `remo-core/src/protocol/pdu/caps.rs`, `tests/client_pointer_rgba.rs` | LARGE_POINTER_FLAG_384x384 advertised (2.2.7.2.7), with a build-time check that MaxRequestSize is at least 608,299. | BUG-051 |
| 110 | same track | `remo-core/src/client/{event,fastpath}.rs`, `remo-wasm/src/deliver.rs` | `PointerEvent::fault` is the one check; the fast-path parse drops an undrawable pointer under the PDU's line bound and `to_rgba` writes no line. | BUG-006 (pointer half) |
| 111 | same track | `remo-core/src/client/fastpath.rs` | A comment at the filter says why PTR_DEFAULT stays dropped, with GNOME Remote Desktop's source as evidence. | PROTO-012 |
| 112 | NTLM track (2026-10-23), merged alone | same files | NTLM deployed alone (rows 106 and 107, merged on their own). | PROTO-013 |
| 113 | echo words (2026-10-23) | `static/input.mjs`, `static/input.test.mjs`, `remo-core/tests/page_spellings.rs` | The card says "The connection was changed on its way" for a refused protocol echo, its spelling held to core's by a guard. | DEC-REQ-003 |
| 114 | same work | `docs/design/2026-10-19-connect-details.md` | The design's list of texts the card explains gains the echo. From the review. | DEC-REQ-003 |
| 115 | bitmap rows (2026-10-23) | `remo-core/src/client/{bitmap_update,fastpath}.rs`, `proptest-regressions/client/bitmap_update.txt` | An uncompressed TS_BITMAP_DATA's rows are read past their four-byte padding (2.2.9.1.1.3.1.2.2); a stream short of it is refused. | BUG-052 |
| 116 | drop pastes (2026-10-23), the base | `CLAUDE.md`, `docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md` | The design and rules first: a drop pastes; the popover says what is on the remote clipboard. | DEC-031 |
| 117 | clip reports track (2026-10-23) | `remo-core/src/protocol/cliprdr/{handler,mod,pdu}.rs`, tests | Every server Format List answered OK is reported by its kinds (`RemoteList`). | DEC-031 |
| 118 | same track | same | The server's answer to the latest offer's list is reported (`OfferAnswered`, MS-RDPECLIP 2.2.3.2). | DEC-031 |
| 119 | same track | `remo-wasm/src/{events,lib}.rs`, tests | The page gets `{ kind: 'remote-copy' }` and `{ kind: 'offer-answered' }`. | DEC-031 |
| 120 | same track | `remo-core/src/protocol/cliprdr/{handler,mod}.rs` | From the review: an OK for an offer forgotten by a direction change is reported not OK. | DEC-031 |
| 121 | same track | `remo-live/tests/live_clipboard.rs` | From the review: the live clipboard check leaves the two reports out of its queues. | DEC-031 |
| 122 | clip page track (2026-10-23) | `static/input.mjs`, `static/input.test.mjs` | The drop overlay's words (`dropHintText`) and the stage's drag count. | DEC-031 |
| 123 | same track | same | The page's record of the remote clipboard (`remoteClip`) and the popover's summary (`clipboardSummary`). | DEC-031 |
| 124 | same track | same | The drop's paste rule (`dropPaste`). | DEC-031 |
| 125 | same track | `static/index.html`, tests | The overlay over the stage while files are dragged. | DEC-031 |
| 126 | same track | same | The popover's "On the remote clipboard" box. | DEC-031 |
| 127 | same track | same | A drop pastes into the active window once GNOME Remote Desktop answers its list. | DEC-031 |
| 128 | same track | `static/input.test.mjs` | A citation of the drag data store's protected mode. | DEC-031 |
| 129 | same track | `static/input.mjs`, tests | From the review: an answer settles the latest offer sent, as core reports. | DEC-031 |
| 130 | same track | `static/input.mjs`, `static/index.html`, tests | From the review: every dropped item is taken while the drop dispatches (`dropEntries`). | DEC-031 |
| 131 | same track | same | From the review: a list core will not offer is said, and the drop's notices follow the wording rules. | DEC-031 |
| 132 | same track | `static/index.html`, tests | From the review: a file dropped off the stage is refused, never opened in the tab. | DEC-031 |
| 133 | same track | same | From the review: the paste presses the key that types v on this layout (`dropPasteKeys`). | DEC-031 |
| 134 | merged in three steps | `remo-tls/src/testing.rs` | A TLS 1.2 fixture server whose records a test seals by hand (test-only). | TST-012 |
| 135 | merged in three steps | `remo-wasm/src/tls_io.rs`, `tests/wasm_page_tls_io.rs` | `read_exact` held to sending the no_renegotiation warning a HelloRequest earns. | TST-012 |
| 136 | merged in three steps | `remo-tls/tests/` | Signature refusals held to the decrypt_error the server reads. | PROTO-015 |
| 137 | merged in three steps | `remo-tls/src/{verify,native,web}.rs`, `tests/refusals.rs` | A refused certificate sends the alert its reason names; the person's text is unchanged. | PROTO-015 |
| 138 | merged in three steps | `remo-core/benches/legacy_bitmap.rs`, `Cargo.toml` | A bench of a whole picture through the legacy bitmap path, against unchanged code. | PERF-002 |
| 139 | merged in three steps | `remo-core/src/client/bitmap_update.rs` | The flip copies a row at a time. | PERF-002 |
| 140 | merged in three steps | `remo-core/src/client/{bitmap_update,fastpath}.rs`, `bitmap.rs` | A legacy bitmap is painted inside its destination alone. | BUG-053 |
| 141 | merged in three steps | `remo-core/src/client/surface.rs`, `bitmap.rs` | A Surface Bits bitmap's destination is its extents. | BUG-053 |
| 142 | files clear (2026-10-23) | `CLAUDE.md`, `docs/design/2026-10-23-files-made-clear.md` | The design and rule first: every text for files both ways. | DEC-033 |
| 143 | files clear (2026-10-23) | `docs/design/2026-10-23-files-made-clear.md` | The spike's result and the maintainer's choice: Download, then drag. | DEC-033 |
| 144 | files clear (2026-10-23) | `static/` | The drop overlay says the paste goes where you last clicked, and what Shift does. | DEC-033 |
| 145 | files clear (2026-10-23) | `static/` | Shift as files drop on the picture clicks there first. | DEC-033 |
| 146 | files clear (2026-10-23) | `static/` | Files copied on the remote desktop say they can only be downloaded; Save is Download. | DEC-033 |
| 147 | files clear (2026-10-23) | `static/` | The clipboard marker carries a badge while remote files wait. | DEC-033 |
| 148 | files clear (2026-10-23) | `static/` | The popover says how to paste on the remote desktop, Ctrl+Shift+V in a terminal. | DEC-033 |
| 149 | files clear (2026-10-23) | `static/` | Downloaded files stay listed and held until the offer goes. | DEC-033 |
| 150 | files clear (2026-10-23) | `static/` | In Chromium a downloaded file's row drags into a folder (`DownloadURL`). | DEC-033 |
| 151 | remote files box (2026-10-24) | `CLAUDE.md`, `docs/design/2026-10-24-one-clipboard-box.md` | The design and rules first: one box, bringing on open, a zip, sending only while it moves. | DEC-034 |
| 152 | remote files box (2026-10-24) | `todo.md` | Save a big file by streaming it to disk, kept at the maintainer's ask. | DEC-034 |
| 153 | remote files box (2026-10-24) | `static/` | The drop overlay names what a drop and Shift do. | DEC-034 |
| 154 | remote files box (2026-10-24) | `static/` | `zipStored`: a stored zip with CRC-32, UTF-8 names and every folder. | DEC-034 |
| 155 | remote files box (2026-10-24) | `static/` | One box says what is on the remote clipboard in one sentence; Dismiss gone. | DEC-034 |
| 156 | remote files box (2026-10-24) | `static/` | Files copied on the remote desktop are brought here when the box opens, with a progress bar. | DEC-034 |
| 157 | remote files box (2026-10-24) | `static/` | This computer's files show sending only while the remote pulls them. | DEC-034 |
| 158 | remote files box (2026-10-24) | `static/` | Save names the file it saves, and the box redraws at every open. | DEC-034 |
| 159 | remote files box (2026-10-24) | `static/` | The waiting files' title says they wait in the clipboard popover. | DEC-034 |
| 160 | file settings (2026-10-24) | `CLAUDE.md`, `docs/design/2026-10-24-file-transfer-settings.md` | The design and rule first. | DEC-035 |
| 161 | file settings (2026-10-24) | `remo-core/src/protocol/cliprdr/`, `client/`, tests | `RdpSession::clear_clipboard` empties the remote clipboard with an empty text offer. | DEC-035 |
| 162 | file settings (2026-10-24) | `remo-wasm/src/`, tests | `RdpController.clear_remote_clipboard()`, its report `clear: true`. | DEC-035 |
| 163 | file settings (2026-10-24) | `static/` | The box's sentence without commas, and Empty after a clear. | DEC-035 |
| 164 | file settings (2026-10-24) | `static/` | The counters say the bytes; a copy too large is named. | DEC-035 |
| 165 | file settings (2026-10-24) | `static/` | `tarStored`, a pax tar of the files brought here. | DEC-035 |
| 166 | file settings (2026-10-24) | `static/store.mjs`, tests | The file transfer settings in `remo.prefs`. | DEC-035 |
| 167 | file settings (2026-10-24) | `static/` | Save is an icon button, named by the tooltip card. | DEC-035 |
| 168 | file settings (2026-10-24) | `static/` | The clear cross, and Save or a drag-out clearing what was brought. | DEC-035 |
| 169 | file settings (2026-10-24) | `static/` | A cancel cross beside each progress bar, and Bring here. | DEC-035 |
| 170 | file settings (2026-10-24) | `static/` | A copy comes bundled or a row a file, zip or tar, as this browser's settings say. | DEC-035 |
| 171 | file settings (2026-10-24) | `static/` | The file transfer settings in Preferences. | DEC-035 |
| 172 | file settings (2026-10-24) | `static/` | The once-whole line without its comma, and them for several. | DEC-035 |
| 173 | stream save (2026-10-24) | `CLAUDE.md`, `docs/design/2026-10-24-large-files-stream-to-disk.md` | The design and rule first. | DEC-036 |
| 174 | stream save (2026-10-24) | `remo-proxy/tests/build_script.rs` | A test holds the four edits a static file needs to one list. | DEC-036 |
| 175 | stream save (2026-10-24) | `static/sw.js`, `static/sw.test.mjs`, `Makefile`, `remo-proxy/{build.rs,src/lib.rs,tests/proxy_http.rs}` | The service worker a streamed Save goes through, served no-store. | DEC-036 |
| 176 | stream save (2026-10-24) | `static/input.mjs` | zipStored and tarStored write their headers through one writer each. | DEC-036 |
| 177 | stream save (2026-10-24) | `static/` | zipStream (data descriptors, ZIP64) and tarStream (pax size), the archives a streamed Save writes. | DEC-036 |
| 178 | stream save (2026-10-24) | `static/` | The rules for a Save that streams to disk. | DEC-036 |
| 179 | stream save (2026-10-24) | `static/` | A copy too large to hold streams to disk through the service worker, with the keepalive. | DEC-036 |
| 180 | bar centred (2026-10-24) | `static/`, CLAUDE.md, design | A bar laid down from a side, the window too short for the column, lies centred along the top or bottom. | the maintainer's ask of 2026-10-24 |
| 181 | bar turns centred (2026-10-24) | CLAUDE.md, design | The rule: a bar turned onto the other kind of edge goes to its middle, or to the end let go near. | the maintainer's ask of 2026-10-24 |
| 182 | bar turns centred (2026-10-24) | `static/` | `turnedAlong`, applied by the drag to where the bar really lands. | the maintainer's ask of 2026-10-24 |
| 183 | bar plain drop (2026-10-24) | CLAUDE.md, design | The drop is the plain rule again; the middle-on-turn rule withdrawn, with the measurements. | DEC-037 |
| 184 | bar plain drop (2026-10-24) | `static/` | Reverts row 182; a page run holds the ghost beside the dragged bar and the drop on the ghost. | DEC-037 |
| 185 | grip each end (2026-10-24) | CLAUDE.md, design | The rule: a grip at each end of the bar on every screen, the far one outside the Tab order; the column's honest height measured to it. | DEC-038 |
| 186 | grip each end (2026-10-24) | `static/` | The far grip on every bar, `tabindex="-1"`; the page run drags by it with a mouse. | DEC-038 |
| 187 | grip each end (2026-10-24) | `static/` | `measureBar` to the far grip: a column within one grip of the window lies down where it stood with the grip past the pill. | DEC-038 |
| 188 | bar drop model (2026-10-24) | CLAUDE.md, design | The rule: the bar's drop as one model, from the maintainer's screenshots and answers. | DEC-039 |
| 189 | bar drop model (2026-10-24) | `static/input.mjs` | `snapEdge`, `barShare`, `barFits`, `landingEdge`, `barAlong`; `barPlacement` never refuses. | DEC-039 |
| 190 | bar drop model (2026-10-24) | `static/` | The page on the model: shrinking on every screen, both axes measured, the drag's fits, every end a landing, popovers against the bar. | DEC-039 |
| 191 | bar drop model (2026-10-24) | CLAUDE.md, design | The bar keeps its margins, its controls giving way first (measured: the first cut ran a phone's row edge to edge). | DEC-039 |
| 192 | bar drop model (2026-10-24) | `static/` | The caps at the window less the margins; `barFits` counts them. | DEC-039 |
| 193 | stream liveness (2026-10-24) | CLAUDE.md, design | The rule: a streamed Save fails once the worker that served it is gone, told by the keepalives' answers. | DEC-040 |
| 194 | stream liveness (2026-10-24) | `static/sw.js` | A keepalive naming a stream is answered with whether this worker holds it (`alive`, `known`; `serving`). | DEC-040 |
| 195 | stream liveness (2026-10-24) | `static/` | `streamPulse`, `STREAM_SILENT_ASKS`; the keepalive carries the id and a port; the copy's state `lost` and its line; the guard and a page run. | DEC-040 |
| 196 | choices in place (2026-10-25) | CLAUDE.md, design | The rule: a list of choices redraws in place, keeping its radios; the arrow's loss of focus measured in Chrome. | DEC-041 |
| 197 | choices in place (2026-10-25) | `static/` | `choiceList` keeps its radios and sets what changed, building them anew only for other options; a page run. | DEC-041 |
| 198 | CRC-32 slicing (2026-10-25) | `tools/`, CLAUDE.md | The CRC-32 benchmark, committed against the unchanged code: 391 MiB/s. | DEC-043 |
| 199 | CRC-32 slicing (2026-10-25) | `static/input.mjs` | `crc32` by slicing by 8 over aligned words, 1,419 MiB/s; the reference comparison in its test. | DEC-043 |
| 200 | sessions per client (2026-10-25) | CLAUDE.md, design | The rule: one client address holds at most `--max-sessions-per-client` sessions; the design decided. | DEC-042 |
| 201 | sessions per client (2026-10-25) | `remo-proxy/` | `ClientLimit`, the flag, the 503 before the slot, the start-up line, the README; relay, unit and CLI tests. | DEC-042 |
| 202 | AGPL (2026-10-25) | LICENSE, `Cargo.toml`, manifests, README, CLAUDE.md, TODO | AGPL-3.0-or-later and `rust-version` 1.99, corrected to 1.98 in the next row. | DEC-044 |
| 203 | AGPL (2026-10-25) | `Cargo.toml`, CLAUDE.md, TODO, audit | `rust-version` 1.98: the CI image's rustc, the oldest the gate runs on. | DEC-044 |
| 205 | image formats (2026-10-25) | CLAUDE.md, design | The rule: clipboard images in more formats and transparency both ways. | DEC-046 |
| 206 | image formats (2026-10-25) | `remo-core/` | The image offer lists CF_DIBV5 with its alpha, `build_dibv5` proven against `parse_dib`. | DEC-046 |
| 207 | image formats (2026-10-25) | `remo-core/` | A JPEG or GIF the remote offers is fetched and handed on as it came; `jpeg_size`, `gif_size`. | DEC-046 |
| 208 | image formats (2026-10-25) | `remo-wasm/` | A remote JPEG or GIF reaches the page under its own key. | DEC-046 |
| 209 | image formats (2026-10-25) | `static/` | A remote JPEG or GIF is decoded and written as the PNG a clipboard takes. | DEC-046 |
| 210 | image formats (2026-10-25) | core, wasm, `static/` | A pasted JPEG or GIF is offered to the remote as itself, under its two names first. | DEC-046 |
| 211 | image formats (2026-10-25) | `static/` | The page's ClipboardItem writes carry a mark; automatic mode reads local images. | DEC-046 |
| 212 | direct | `static/` | Save keeps the clipboard popover open (its link's click stays with the link); a row dropped back on the page stays (the stage takes drops of files alone); many rows scroll; a refused clear says so. | DEC-047 |
| 213 | settings on the bar (2026-10-25) | `CLAUDE.md` | The rule first: a setting that takes effect during a session can be changed from the bar during it. | DEC-048 |
| 214 | settings on the bar (2026-10-25) | `static/` | The clipboard popover holds this browser's three file settings, Preferences' rows drawn by one `fileSettings` from the stored prefs, shown while files can come here. | DEC-048 |
| 215 | settings on the bar (2026-10-25) | `static/` tests, `Makefile` | `settingsOnTheBar`: every row the settings sweep's inventory marks mid-session has its control inside the bar; deno may read `docs/design`. | DEC-048 |
| 216 | settings on the bar (2026-10-25) | `todo.md` | The page tests fail under gjs (16 of them), recorded. | DEC-048 |
| 217 | settings on the bar (2026-10-25) | `static/` | The file settings' heading and box are the popover's own children, so the heading has its margin and the group its fade. | DEC-048 |
