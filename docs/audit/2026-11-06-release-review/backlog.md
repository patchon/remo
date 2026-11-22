# Backlog: release review 2026-11-06

Every finding of the pass and where it goes. Status: `open` until its track lands it; then `fixed` (its change listed in changes.md), or `not reproduced`, `decision` (decisions.md), `maintainer` (the README, which the maintainer rewrote), `deferred` (after the release, with its reason).

Tracks share no file (CLAUDE.md, Parallel agents): `clip` (core clipboard), `gfx` (core graphics, surfaces, sound formats, auto-detect), `login` (core login, session walk, TPKT, the network sink), `wasm`, `proxy-a` (the proxy's runtime, help and README), `proxy-b` (origin, policy, the test clock, dependencies), `tls`, `make` (Makefile, benchmarks.md since removed, development.md, architecture.md, the live harness), `page` (static/, one serial chain in this order), `readme` (readme.md), `decision`.

## Bug hunt

| id | sev | lens | where | finding | track | status |
|---|---|---|---|---|---|---|
| R1-22 | high | SEC | `static/index.html:2095` | Connect before the module is ready submits the login form natively, putting the password in the URL | page | fixed |
| R1-02 | medium | WEB | `static/index.html:1684` | On a touch screen wider than 760 px, the session window shrinks to the bar's width but keeps its 220 px sidebar column, leaving a pane about 128 px wide | page | fixed |
| R1-08 | medium | COR | `static/input.mjs:5235` | keyTapGate leaves a key pressed on the remote desktop when Automatic switches from whole key presses back to as you type while the key is auto-repeating | page | fixed |
| R1-09 | medium | COR | `static/input.mjs:175` | In Chrome on a Mac with the U.S. (or UK) layout, the layout map reads as swapped, so ` and ~ reach the remote desktop as the key left of Z | page | fixed |
| R1-13 | medium | ROBUST | `Makefile:199` | make serve, serve_debug and serve_tls SIGKILL any process with a connection on port 8081 or 9000, not just the listener | make | fixed |
| R1-14 | medium | REL | `Makefile:267` | `make install` builds the proxy with `cargo install --path` and no `--locked`, so it ignores the committed Cargo.lock | make | fixed |
| R1-23 | medium | A11Y | `static/index.html:237` | The loading view's words and spinner are drawn in theme colours on the always-black stage: unreadable in every light scheme | page | fixed |
| R1-40 | medium | PRIV | `static/index.html:9586` | An automatic reconnect silently turns a Paused clipboard back on: the attempt connects with the card's direction | page | fixed |
| R1-52 | medium | COR | `static/index.html:14076` | A streamed Save is never failed when the page goes away: Firefox finalizes a truncated file that looks whole, Chrome leaves the download stuck in progress | page | fixed |
| R1-63 | medium | COR | `remo-core/src/protocol/cliprdr/mod.rs:79` | A 1 MiB file range answer from Windows 7/8/8.1/Server 2008-2012 R2 is dropped as too large, so any remote file over about 1 MiB cannot be saved or dragged out | clip | fixed |
| R1-65 | medium | ROBUST | `remo-core/src/protocol/rdpgfx/mod.rs:840` | RDPGFX: every fill or copy command scans all surfaces, and nothing bounds how many surfaces a server may create | gfx | fixed |
| R2-02 | medium | COR | `static/input.mjs:5919` | On a Mac, a key pressed under Command stays pressed on the remote until Command comes up, so GNOME repeats it: one Cmd+V pastes many times | page | fixed |
| R2-06 | medium | COR | `static/index.html:13546` | Use all screens shows no picture and takes no pointer from a server without RDPGFX, because the views and the Desk get their parts only from onResize | page | fixed |
| R2-08 | medium | COR | `static/index.html:10262` | A paste chord offers this computer's older clipboard over a newer remote copy that never came here, which replaces the remote copy and is what the remote pastes | page | fixed |
| R2-09 | medium | COR | `static/input.mjs:4598` | A refused paste of files still lets the paste chord's V through, so the remote pastes its own clipboard; a file of 4 GiB or more is refused with no word at all | page | fixed |
| R2-12 | medium | COR | `static/index.html:8131` | The page never resumes an AudioContext. In Safari, a session brought back by an automatic reconnect has no sound, and every audio block piles up on the context's stopped clock | page | fixed |
| R2-13 | medium | COR | `static/input.mjs:2863` | Audio latency ratchets up to the worst stall of the session and stays there. At the 2 s cap the queued audio is played over, not dropped | page | fixed |
| R2-19 | medium | ROBUST | `static/index.html:9185` | A dead connection that never closes leaves the session frozen and 'Connected' for minutes, for example a laptop woken on another network: nothing notices that the server's steady RTT requests stopped | page | fixed |
| R2-21 | medium | COR | `static/index.html:4858` | In Firefox, full screen hands over no browser key, although the README and the Full screen button promise Ctrl+W. Firefox has no navigator.keyboard; its lock is requestFullscreen's keyboardLock option, which the page never passes | page | fixed |
| R3-01 | medium | SEC | `remo-core/src/protocol/cliprdr/gif.rs:18` | A remote GIF whose first frame is larger than its logical screen gets past the 32 MiB pixel cap, and the page decodes it at the frame's size (1 GiB measured from a 347 KB file) | clip | fixed |
| R3-02 | medium | ROBUST | `static/index.html:3322` | swapWords re-arms a listener and a 600 ms timer on every span still leaving, so a burst of alternating Status Info PDUs freezes the page for minutes | page | fixed |
| R3-06 | medium | COR | `static/index.html:12347` | Use all screens: a login refused after the socket opened (or Esc, a closed companion, a window leaving fullscreen) while connecting leaves Connect spinning and disabled | page | fixed |
| R3-07 | medium | COR | `static/index.html:5031` | After any Use all screens Connect, `flow` is never null again, so every later one-window session in the page has no Full screen button, no leave prompt, no Pop out and no loading view | page | fixed |
| R4-04 | medium | COR | `static/index.html:6912` | Saved connections and prefs are read once and written whole, so two tabs of the page undo each other's new entries, renames and colours | page | fixed |
| R4-05 | medium | COR | `static/index.html:7262` | Typing a new target over a shown connection keeps that connection's Domain, which Connect sends and the new entry stores | page | fixed |
| R4-06 | medium | COR | `static/index.html:7254` | A saved target typed as user@host:3389, in another case or as DOMAIN\user runs with the last-used connection's settings, is recorded as the saved one, and a later card change overwrites it | page | fixed |
| R1-01 | low | COR | `remo-wasm/src/session.rs:671` | After a redirect the controller keeps answering the previous login's round trip and counts; nothing resets the Link when a new login starts | login | fixed |
| R1-03 | low | COR | `static/index.html:9781` | An automatic reconnect unmutes a session the person muted, or re-mutes one they unmuted under Start muted | page | fixed |
| R1-04 | low | COR | `static/index.html:8278` | Mute's delayed AudioContext close is not cancelled by a slider unmute, so sound stops while the speaker says it plays | page | fixed |
| R1-05 | low | COR | `static/index.html:7807` | Recolouring the session's connection from the session window retints the bar but leaves the tab's icon in the old colour | page | fixed |
| R1-06 | low | DOC | `static/input.mjs:2514` | The speaker's explanation tells a first-time user to look in 'Options', which the page no longer has | page | fixed |
| R1-07 | low | TEST | `static/index.html:8697` | The page's Opus path (probe, audioOpus, AudioDecoder, give-up) has no test, though the design says it is injected for the node tests | page | fixed |
| R1-10 | low | COR | `static/index.html:5162` | The Logs filter matches across the line's columns, and misses a query typed the way the line reads | page | fixed |
| R1-11 | low | DOC | `static/index.html:3601` | Automatic's switch to whole key presses is announced as 'from now on', though it now switches back | page | fixed |
| R1-15 | low | DOC | `static/input.mjs:1298` | When a certificate is refused, the page's hint points to "the lines below" and the docs point to "the page's status line". Neither shows the pin. | page | fixed |
| R1-16 | low | DOC | `readme.md:503` | The docs' openssl pin recipe prints bare base64, which --server-pin reads as a file path and refuses with an unhelpful error | proxy-b | fixed |
| R1-17 | low | DOC | `readme.md:365` | The README's wasm-pack install command installs 0.13.1, not the 0.15 its prerequisites require | make | fixed |
| R1-18 | low | REL | `Makefile:570` | make sweep can delete artifacts that are in use: cargo-sweep dates them by atime, not invoked.timestamp, and `make -j check` runs it alongside the builds | make | fixed |
| R1-19 | low | DOC | `remo-proxy/readme.md:697` | The operator docs and --help describe page behaviour that has since changed (Use all screens hidden, the CSP, 'the page's Debug') | proxy-a | fixed |
| R1-20 | low | DOC | `readme.md:150` | The README advertises 'Steady typing', a setting that no longer exists under that name, and omits the Automatic default | readme | maintainer |
| R1-24 | low | WEB | `static/index.html:1199` | A standing bar's popovers and session window are sized from 100vh, so on a phone the window runs below the screen with the address bar showing | page | fixed |
| R1-25 | low | A11Y | `static/index.html:984` | Warning text uses --warn (held only to 3:1) instead of --warn-text: under 4.5:1 in every light theme | page | fixed |
| R1-26 | low | A11Y | `static/index.html:1971` | Reduced motion does not still the settings rows' slide | page | fixed |
| R1-27 | low | A11Y | `static/index.html:1863` | On a touch screen the Logs, Details, Statistics and Monitor icon buttons (28 px) and the card's All N link (18 px) stay under the 44 px target | page | fixed |
| R1-28 | low | A11Y | `static/index.html:2714` | The session's Direction radio group is named by the Share clipboard row | page | fixed |
| R1-29 | low | WEB | `static/index.html:243` | The loading view's stage line is cut to one line on a phone, losing the reconnect countdown and the reason a sign-in was refused | page | fixed |
| R1-31 | low | COR | `static/index.html:9305` | The redirected login's first stage clears connRedirecting, so the dot reads green 'Connected' through grd's whole handover | page | fixed |
| R1-32 | low | ROBUST | `static/index.html:4376` | menuTipEls is a strong Set that keeps every rebuilt file row's Save button, and so the whole detached row, for the page's life | page | not reproduced |
| R1-33 | low | A11Y | `static/index.html:5757` | Escape inside the session window opened from the dot gives the focus to Settings, not to the button that opened it | page | fixed |
| R1-34 | low | A11Y | `static/index.html:5920` | Pop out's window copies data-input once and never updates it, so after a mouse-opened Pop out no focus ring ever draws there | page | fixed |
| R1-35 | low | COR | `static/index.html:6116` | Keys' Type text empties the field and says 'Sent N characters' when no session is connected, having sent nothing | page | fixed |
| R1-36 | low | COR | `static/index.html:4111` | Statistics' Send shows its Sent tick when the journal's room is used and nothing went | page | fixed |
| R1-37 | low | WEB | `static/index.html:3474` | Details' activity list is emptied and rebuilt twice a second while Details shows | page | fixed |
| R1-38 | low | ROBUST | `static/index.html:5057` | showLogin closes the menus but not the colour picker, which stays floating over the card after the session ends | page | fixed |
| R1-39 | low | PRIV | `static/index.html:6098` | Text typed in Keys' Type text and not sent survives the session's end and shows in the next session's Keys | page | fixed |
| R1-41 | low | COR | `static/index.html:9044` | decoderWatch.gone() is never called, so a decoder dropped or closed before its first picture is later taken as 'showed nothing' | page | fixed |
| R1-42 | low | COR | `static/index.html:9658` | Automatic mode's permission is asked again for the same connection, from a reconnect's timer, because the 'asked' key changes once a typed target is saved | page | fixed |
| R1-43 | low | COR | `static/index.html:7262` | A target typed over the chosen entry takes the last-used entry's settings without redrawing them, so the Clipboard pane can show a control-character mode other than the one Connect sends | page | fixed |
| R1-44 | low | COR | `static/store.mjs:715` | Use all screens re-says a standing line that is already on the bar as a new notice, flooding Activity and ringing the dot each time | page | fixed |
| R1-45 | low | COR | `static/input.mjs:6086` | When a Use all screens window leaves fullscreen, its 'click to return to fullscreen' note is centred in the box measured at fullscreen size, so on a companion back at its half-screen popup size the words are out of view | page | fixed |
| R1-46 | low | DOC | `static/index.html:11029` | Dropping more files than the cap reports a false count: always 'MAX+1 files', whatever was dropped | page | fixed |
| R1-47 | low | COR | `static/input.mjs:2150` | touchGestures.cancel of a finger the gesture ignores ends the gesture without letting go of a drag's left button, so the next tap drags | page | fixed |
| R1-48 | low | COR | `static/input.mjs:1359` | An end the server stated in order (MCS Disconnect Provider Ultimatum, TLS close_notify) is shown as a red "Couldn't connect" with the raw "RDP event error: Connection closed" | page | fixed |
| R1-49 | low | ROBUST | `static/input.mjs:2447` | A reconnect after the target's leg broke gives up at the first attempt that finds the server not yet back ('target unavailable'), and drops the rejoin token for it | page | fixed |
| R1-50 | low | COR | `static/input.mjs:41` | F24 is sent as scancode 0x6F; its set-1 code is 0x76, so F24 does nothing on the remote | page | fixed |
| R1-53 | low | PERF | `static/video-worker.mjs:17` | The video worker downloads input.mjs again on every page load (+88 KB brotli): every asset is no-store and a worker has its own module map | decision | after the release (RD-2: the worker's own module, P-20, waits) |
| R1-54 | low | PERF | `static/sw.js:108` | sw.js's fetch listener, registered with scope './' in every secure browser, makes every page load and subresource go through a service-worker start, though it answers only __stream/ | page | fixed |
| R1-55 | low | ROBUST | `static/index.html:10872` | streamRow marks the copy streaming before an unguarded postMessage to the controller: a throw leaves the box at 0% with no start timer and no keepalive | page | fixed |
| R1-56 | low | ROBUST | `remo-wasm/src/lib.rs:198` | A panic in the browser leaves the session frozen with its socket open and no message: there is no panic hook and no cleanup | wasm | fixed: the hook closes every socket; the page ends the session and says to reload (Q1-07) |
| R1-57 | low | ROBUST | `remo-wasm/src/deliver.rs:248` | A picture whose bytes hold no NAL unit reaches the page's VideoDecoder as a zero-length chunk | wasm | fixed |
| R1-59 | low | PRIV | `remo-core/src/protocol/tpkt.rs:415` | Slow-path Input PDUs are hex-dumped whole at trace, so typed keystrokes and Unicode characters (a password typed on a remote logon screen, Keys' Type text, the phone keyboard) reach the log | login | fixed |
| R1-60 | low | COR | `remo-core/src/client/login.rs:454` | The login's own Demand Active desktop size is never adopted: the Confirm Active at login echoes the requested size, contrary to D-12's 'at the login and at every reactivation' | login | fixed |
| R1-61 | low | COR | `remo-core/src/client/login.rs:845` | A Set Error Info that arrives during the login is logged and dropped, so a server that refuses the connection with a stated reason ends the login as plain Closed | login | fixed |
| R1-62 | low | DOC | `readme.md:291` | The README presents Windows Remote Desktop Services and MS-RDPELE licensing as implemented, but any server that asks for a client licence, which every licensed RD Session Host does, is refused at login | readme | maintainer |
| R1-64 | low | COR | `remo-core/src/client/surface.rs:120` | Surface bits: the 24-byte exBitmapDataHeader is taken out of bitmapDataLength, which MS-RDPBCGR says counts bitmapData alone | gfx | fixed |
| R1-66 | low | COR | `remo-core/src/protocol/cliprdr/handler.rs:1212` | A second Monitor Ready drops the file fetch in flight without a FileFailed, leaving the page's download stuck | clip | fixed |
| R1-68 | low | DOC | `remo-proxy/src/lib.rs:228` | `--trusted-proxy` help says the forwarded address is believed "for the log and nothing else", but it also keys `--max-sessions-per-client` | proxy-a | part |
| R1-69 | low | DOC | `remo-proxy/readme.md:680` | README says a browser whose connection resets is logged `unexpected message`; since PX-8 the relay logs `browser side failed` | proxy-a | fixed |
| R1-70 | low | SEC | `remo-proxy/src/lib.rs:744` | Per-client session ceiling is keyed on the exact IPv6 address, so one client spreads past it across its /64 | proxy-a | fixed |
| R1-71 | low | COR | `remo-tls/src/verify.rs:279` | The CA check's refusal says `--server-pin <pin> trusts it` even for certificates no pin can make acceptable (X.509 v1, an unknown critical extension) | tls | fixed |
| R1-72 | low | WEB | `static/input.mjs:1295` | The card tells the operator to trust the server by "the pin in the lines below" for any certificate refusal, including BadSignature (a server without its certificate's key) and refusals that carry no pin | page | fixed |
| R1-73 | low | DOC | `readme.md:275` | `--server-pin` and `--insecure-server-tls` refuse an X.509 v1 server certificate, but the READMEs' known refusals and their promises ("a matching key is trusted", "check no certificate") leave this out | readme | fixed |
| R1-75 | low | DOC | `readme.md:867` | The README and ARCHITECTURE point to the git tag desktop-client-final, which exists neither in the repository nor on its remote | readme | fixed: no tag; every reference to it went with the rest of the desktop client (RD-13, the maintainer's word of 2026-11-06) |
| R1-76 | low | WEB | `static/input.mjs:6516` | The page opens the WebSocket at the root (/ws) while every other request is relative, so a deployment under a path loads but cannot connect | page | fixed |
| R1-77 | low | REL | `Makefile:166` | version.json takes the commit and dirty state of any git repository that happens to enclose the build directory | make | fixed |
| R1-78 | low | REL | `readme.md:870` | No third-party licence notices ship with the proxy binary or with the wasm bundle it serves to every browser | decision | fixed (RD-1: the notices, their tool and gate step, About's link; the README's line is the maintainer's) |
| R2-01 | low | COR | `static/index.html:9374` | A session that ends in the same poll as its login is dropped by onStatus('closed') (no controller yet), and live() then shows a dead session as connected, with no reconnect | wasm | fixed |
| R2-04 | low | WEB | `static/index.html:10184` | While an automatic reconnect waits, the session canvas keeps the focus but stops cancelling keys, wheel and presses, so the browser's own shortcuts run | page | fixed |
| R2-05 | low | COR | `static/index.html:6128` | Keys' Type text sends and empties its field at the Enter that confirms an IME composition | page | fixed |
| R2-07 | low | COR | `static/index.html:9027` | A decoder fallback left pending when a session ends runs at the next session's live() and replaces Use all screens' video with the one-window video | page | fixed |
| R2-10 | low | ROBUST | `static/index.html:8606` | Pausing the clipboard, or turning it away from the remote, while files are sending leaves the box at 'Sending ... N%' with its cancel cross for the rest of the session | page | part |
| R2-11 | low | COR | `static/input.mjs:4426` | A remote image is announced as 'copied here' when it arrives, before any write, though it may be held for a key press or dropped | page | fixed |
| R2-14 | low | ROBUST | `remo-core/src/protocol/rdpsnd.rs:308` | A Server Audio Formats PDU writes one debug line per format with no PerMessage cap: up to 3,639 lines a message, and Windows' own list already passes the 16 | gfx | fixed |
| R2-16 | low | COR | `remo-proxy/src/lib.rs:887` | On the HTTPS listener, a browser that leaves without a close frame is logged `browser side failed`. The `browser side ended, no close frame` line never appears there. | proxy-a | fixed |
| R2-17 | low | ROBUST | `remo-proxy/src/lib.rs:1918` | hyper's request-head buffer is left at its ~408 KB default. Each connection can make the proxy hold about 0.5 MiB for 30 s, about 240 MiB at the default 512 connections. | proxy-a | fixed |
| R2-18 | low | DOC | `remo-proxy/src/lib.rs:311` | --connect-timeout accepts up to 300 s, but the page's login deadline (CONNECT_TIMEOUT, 30 s from the upgrade) also covers the dial. Values above about 25 s only hold slots after the page has given up. | proxy-a | fixed |
| R2-20 | low | PERF | `static/index.html:10225` | A session in a hidden tab keeps receiving, decoding and acknowledging every picture at full rate: the page never sends Suppress Output | decision | after the release, a spike first (RD-12) |
| R2-23 | low | DOC | `static/store.mjs:930` | The Clipboard button's ? tells Firefox and Safari users that the box has 'a row you can drag into a folder', but there the rows cannot be dragged out | page | fixed |
| R3-03 | low | ROBUST | `remo-core/src/client/mod.rs:696` | The I/O channel's Share Control walk writes a line per PDU with no per-message bound: Status Info, logon errors, Set Error Info, Deactivate All, Demand Active, unhandled types | login | fixed |
| R3-04 | low | SEC | `remo-proxy/src/origin.rs:263` | An Origin that does not parse goes into the refusal's warn line whole, Debug-escaped and twice: a 400 KB request head writes a 1.6 MB line, before any check | proxy-b | fixed |
| R3-05 | low | SEC | `remo-proxy/src/policy.rs:365` | --show-dial-steps resolves any name for the browser and sends its addresses whenever an address or network rule covers the port, although the help, README and design say the allowlist still bounds what can be asked | proxy-b | fixed |
| R3-08 | low | WEB | `static/index.html:9087` | With no usable H.264 decoder, the loading view spins 'Waiting for the first picture' for the whole session and nothing on screen says why | page | fixed |
| R3-09 | low | COR | `static/index.html:7378` | In Use all screens' windows phase the session window names the previous session's connection and stores changes into it | page | fixed |
| R3-11 | low | COR | `static/index.html:8409` | The speaker is drawn 'on' with 'Sound from the remote desktop plays here' whenever audio was asked for at Connect, even when the server never opened an audio channel | decision | fixed (RD-14: core and the wasm report the agreement, the page waits for it) |
| R3-12 | low | TEST | `static/input.test.mjs:4229` | The 'no paste line' guard runs its regex on sibling()'s { text } object, so it can never fail | page | fixed |
| R3-13 | low | TEST | `static/input.test.mjs:21192` | Keys' 'logs and stores nothing of the words' checks cannot see the page's storage format or either of its log functions | page | fixed |
| R3-14 | low | TEST | `static/input.test.mjs:12274` | clipboardGuard's logging check names console and pageLog but not step(), the page's direct way into Logs | page | fixed |
| R3-15 | low | TEST | `remo-proxy/tests/common/mod.rs:724` | The proxy's deadline tests bound the idle, request-head and handshake deadlines from above only, so a deadline cut tenfold passes the gate | proxy-b | fixed |
| R3-16 | low | TEST | `static/input.test.mjs:12666` | The page runs' fake getElementById creates any id it is asked for, so a mismatch between the script's ids and the markup passes every run | page | fixed |
| R4-01 | low | COR | `remo-proxy/src/lib.rs:2989` | The proxy drops the browser's socket right after its Close frame with the page's Connection Request still unread, so Chrome mostly reports 1006 with no reason instead of the proxy's reason (e.g. 'target unavailable') | proxy-a | fixed |
| R4-02 | low | COR | `static/index.html:11036` | A file offer the wasm refuses throws away the page's record of the file offer core still holds: the remote's later ranges of those files get FAIL, and a range that arrives during the refusal is answered from the refused file | page | fixed |
| R4-07 | low | COR | `static/input.mjs:6493` | A host name typed in Unicode (IDN) is refused as 'The host can't be read. Write it as user@host:port.' | page | fixed |
| R4-08 | low | SEC | `static/index.html:1266` | The clipboard box cuts a remote file's name at its end, so its extension is hidden: SEC-002's disguise comes back through long names and no-break spaces | page | fixed |
| R4-09 | low | WEB | `static/index.html:3425` | The bar's status lines and Details' Activity show the program's texts as they are ('clipboard: this session has no clipboard channel', '…; not copied here', 'no H.264 decoder: …'), against the wording rules | page | fixed |
| R4-10 | low | ROBUST | `remo-proxy/src/lib.rs:2283` | The proxy writes the browser's whole ?target= into its log before checking it: a ~400 KB target makes an info and a warn line of that size per request | proxy-a | fixed |
| R1-12 | nit | DOC | `static/input.mjs:1703` | Two doc comments were split by an insertion: barTipLines' comment now heads logMatches, and serve_version_json's heads serve_proxy_json | page | fixed: the page half with R1-10, the proxy half on its own |
| R1-30 | nit | WEB | `static/index.html:197` | The card's focused fields keep their grey border under the accent ring: the double edge the page's own focus rule forbids | page | fixed |
| R1-58 | nit | COR | `remo-wasm/src/query.rs:36` | An IPv6 target is shown percent-encoded on the bar at every redirect and in the rejoin and redirect log lines | wasm | fixed |
| R1-67 | nit | DOC | `remo-core/src/protocol/cliprdr/mod.rs:758` | ClipboardEvent::FileRangeRequested's public doc still says one range at a time, where up to MAX_PENDING_RANGES (8) wait | clip | fixed |
| R1-74 | nit | PERF | `remo-live/src/transport.rs:204` | The live harness wipes write_buf's whole capacity, byte by byte, on every drained send and every recv_exact poll | make | deferred: a test harness's cost, and its fix needs a criterion bench in remo-live first (a new dev-dependency); after the release |
| R1-79 | nit | TEST | `remo-proxy/tests/proxy_cli.rs:66` | help_and_the_readme_list_every_flag still passes with --allow or --max-sessions missing, because each is a prefix of another flag | proxy-a | fixed |
| R2-15 | nit | TEST | `remo-core/src/protocol/rdpsnd.rs:1185` | audio_format_is_cloneable never clones, so it still passes if AudioFormat loses Clone | gfx | fixed |
| R2-22 | nit | DOC | `readme.md:305` | The README says Firefox's Pop out is an ordinary window, but Firefox 159 has Document Picture-in-Picture and the page takes that path | readme | maintainer |
| R1-21 | low (known) | DOC | `static/index.html:2485` | Every deployment's About pane says the source code is 'Not published yet' | decision | known: docs/audit/2026-10-30-full-review/backlog.md DC-24 (deferred to the release); CLAUDE.md Releases |
| R1-51 | low (known) | COR | `static/input.mjs:346` | WHEEL_STEP_PX = 50 sends Chromium's 100 px pixel-mode notch as two notches at grd (known lead, still unmeasured) | decision | known: a lead of the 2026-10-30 review, not measured since |

## Performance and optimisation (its own numbering)

| id | item | track | plan status |
|---|---|---|---|
| P-01 | The card's form submits natively before the module wires it, so the password lands in the URL | dup R1-22 | fixed: R1-22, method=dialog, and its second layer RD-17, form-action |
| P-02 | grd's per-frame bandwidth result is logged at debug | gfx | fixed |
| P-03 | The settings window's sidebar is named "More options", while the gear that opens it says Settings | page | fixed |
| P-04 | cliprdr_allocs: count allocations per thread and drop the SERIAL lock | clip | fixed |
| P-05 | input.test.mjs: scan the page text once and memoise functions() | page | fixed |
| P-06 | A suspended AudioContext keeps every packet, and Safari may stay silent after a reconnect | dup R2-12 | NEEDS DECISION, settled by one Safari desk check; BEFORE RELEASE if the check shows a suspended context · marginal on Chrome and Firefox, unknown on Safari. Closed 2026-11-22 with the check not run: R2-12 is fixed, and no release waits for a check in Safari (the maintainer's word; CLAUDE.md, Browser page) |
| P-07 | Dead code in index.html's module script | page | fixed |
| P-08 | CSS rules nothing can match | page | fixed |
| P-09 | snapBar is used only by tests | page | fixed |
| P-10 | benchmarks.md's reproduce block still runs the removed remo-sdl2 | make | fixed |
| P-11 | Comments still name withdrawn features (the overlay, Debug, Preferences, More options) | page | fixed |
| P-12 | axum with only the query and ws features | proxy-b | fixed |
| P-13 | env_logger without its regex feature | decision | fixed (RD-5) |
| P-14a | Shorter waits in two real-time proxy tests (proxy_cli half) | proxy-a | fixed |
| P-14b | Shorter waits in two real-time proxy tests (proxy_relay half: the 1.4x question) | decision | fixed (RD-6) |
| P-15 | BRING_AGAIN_WHY is a tested copy that ships nowhere | page | fixed |
| P-16 | showConnState rewrites unchanged text twice a second | page | fixed with R1-37; its idle A/B against grd not run |
| P-17 | Serve the page's text files with their comment lines blanked, line numbers kept | decision | fixed (RD-2: comment lines blanked at build time, the page-load probe first) |
| P-18 | favicon.ico: the 128/256 px frames, and refetches under no-store | decision | fixed, option b (RD-4: the 128 and 256 px frames dropped, 63,879 to 9,961 bytes); option a to ideas.md with RD-3 |
| P-19 | Release bundles without the builder's home path | decision | fixed (RD-7) |
| P-20 | The video worker downloads all of input.mjs a second time | dup R1-53 | after the release (RD-2) |
| P-21 | One codegen unit for every crate except remo-core, in a wasm-only profile | decision | after the release, with a perf_session A/B (RD-8) |
| P-22 | Build-versioned URLs with immutable caching, the page itself staying no-store | decision | not for the release; the scheme in ideas.md (RD-3) |
| P-23 | Run the Rust test binaries in a pool | decision | after the release (RD-9) |
| P-24 | Shard input.test.mjs, or run the three test groups at once | decision | after the release (RD-9) |
| P-25 | make ci reuses a persistent clone | decision | after the release (RD-9) |
| P-26 | build.rs compresses the embedded files in parallel | decision | AFTER RELEASE · marginal (development loop only) |
| P-27 | The proxy build script re-runs on every cargo step when remo-proxy/assets is missing | decision | AFTER RELEASE · marginal |
| P-28 | ring's default KeyProvider links 34 KB of client-signing code | decision | after the release; upstream first (RD-10) |
| P-29 | Check the CA policy through rustls's public verify functions, so the CRL code leaves the bundle | decision | after the release; upstream first (RD-10) |
| P-30 | Create Monitor's Intl.DateTimeFormat lazily | decision | AFTER RELEASE; a cheap first use of the page-load probe · marginal |
| P-31 | Monitor's key events are copied, sorted and filtered for every key a picture answers | decision | AFTER RELEASE · marginal |
| P-32 | The wasm's float formatter, kept alive only by invalid-input messages | decision | no (RD-11) |
| P-33 | Decode a 32-bpp remote CF_DIB inside its reassembly buffer | decision | AFTER RELEASE (ideas.md) · marginal: it helps only Windows servers, which the README lists as untested |
| P-34 | Stop the picture stream while the tab is hidden (Suppress Output) | dup R2-20 | AFTER RELEASE (an ideas.md entry with the corrections below; spike first) · marginal, and as designed a net loss |

## Side findings of the performance sweep

| id | item | track |
|---|---|---|
| S-1 | A test that cannot fail. | dup R3-12 |
| S-2 | The CA intermediate path is untested. | fixed |
| S-3 | A misleading Makefile comment. | fixed |
| S-4 | A dead commit hash. | fixed |
| S-5 | nextStart's comment is wrong. | fixed |
| S-6 | PERF-003 understates the copies. | decision |

## The page track's order

R1-22, R1-09, P-05, R3-12, R1-40, R1-08, R2-02, R2-09, R2-08, R1-50, R1-47, R2-04, R3-02, R3-07, R3-06, R2-06, R2-19, R1-31, R1-49, R1-48, R4-04, R4-06, R4-05, R1-43, R1-42, R4-07, R1-76, R1-72, R1-15, R1-38, R1-05, R2-12, R2-13, S-5, R1-04, R1-03, R1-07, R1-06, R1-52, R2-10, R1-55, R1-46, R4-02, R2-11, R4-08, R1-39, R1-35, R2-05, R1-44, R2-23, R2-07, R1-41, R3-08, R3-09, R1-45, R2-21, R1-23, R1-02, R1-29, R1-25, R1-24, R1-27, R1-26, R1-28, R1-30, P-03, R1-33, R1-34, R4-09, R1-11, R1-36, R1-10, R1-37, P-16, R1-32, R3-14, R3-16, R3-13, P-07, P-08, P-09, P-15, R1-12, R1-54, P-11

## Second pass

| id | sev | lens | where | finding | about | track | status |
|---|---|---|---|---|---|---|---|
| Q1-03 | medium | ROBUST | `remo-core/src/protocol/drdynvc.rs:420` | The surface caps (MAX_SURFACES, MAX_SURFACE_BYTES) apply per graphics channel, and up to 64 graphics channels can be open at once, so one session can hold 64x the stated bounds | R1-65 | p2-core-a | fixed |
| Q1-21 | medium | COR | `static/input.mjs:4357` | remoteAhead misses a remote copy made without the copy chord when the clipboard goes only to the remote desktop, so Ctrl+V still pastes this computer's older clipboard over it | R2-08 | page | fixed |
| Q1-23 | medium | COR | `static/index.html:10182` | A key pressed just before Command and let go under it gets no keyup either: R2-02's whole press does not cover it, and with the clipboard shared it stays down on the remote after Command comes up | R2-02 | page | fixed |
| Q1-25 | medium | COR | `static/index.html:11115` | R2-09's 4 GiB case cannot work: share_clipboard_files returns nothing, so the page takes every list as accepted and lets V go | R2-09 | follow-up | fixed (a follow-up) |
| Q2-08 | medium | ROBUST | `remo-core/src/client/mod.rs:833` | Every slow-path Update PDU in one MCS indication still gets its own UpdateBudget, so R3-03's line bound and DEC-011's decoded-bytes bound both grow with the number of PDUs |  | p2-core-b | fixed |
| Q1-05 | low | ROBUST | `remo-core/src/client/mod.rs:346` | R3-03's bound misses one line: every reactivation an indication completes still writes its 'sending SuppressOutput' debug line |  | p2-core-b | fixed |
| Q1-06 | low | COR | `static/input.mjs:1337` | A login the server refuses with a stated reason now shows on the card as a plain 'The remote desktop ended the session', not a red failure |  | page | fixed |
| Q1-07 | low | ROBUST | `remo-wasm/src/panic_hook.rs:19` | After a panic the page still shows the session as live, or Connecting, and is never told: R1-56's fix hands the page's half to the page, but no backlog, TODO or page-track item has it | R1-56 | page | fixed |
| Q1-08 | low | COR | `remo-tls/src/verify.rs:349` | The CA check's refusal still names a pin for an RSA key under 2048 or over 8192 bits, which no pin can take, although CLAUDE.md now says the pin is named only where a pin could take the server | R1-71 | p2-tls | fixed |
| Q1-09 | low | SEC | `remo-proxy/src/lib.rs:3412` | R3-05's browser half was never wired: lib.rs does not call shown_refusal, so --show-dial-steps still sends a name's resolved addresses, and whether the name exists, in the refusal step | R3-05 | follow-up | fixed (a follow-up) |
| Q1-11 | low | TEST | `remo-proxy/tests/proxy_relay.rs:1800` | R3-15's lower bound does nothing for the 2 s frame-send test: the send's deadline cut tenfold still passes (and the 5 s close-answer test passes at 3 s) | R3-15 | p2-proxy | fixed |
| Q1-13 | low | REL | `Makefile:295` | make install's --locked does not stop a stale lock, because the wasm-pack build rewrites Cargo.lock before cargo install runs | R1-14 | p2-make | fixed |
| Q1-14 | low | ROBUST | `tools/makefile_test.py:28` | makefile_test passes SWEEP_DAYS from the environment to its scratch make, so `make check SWEEP_DAYS=7` (or an exported SWEEP_DAYS) fails the gate | R1-18 | p2-make | fixed |
| Q1-16 | low | TEST | `tools/makefile_test.py:340` | No test in the gate can fail on a sweep probe that always answers yes: the noatime case is tested only where TMPDIR itself is noatime | R1-18 | p2-make | fixed |
| Q1-17 | low | COR | `Makefile:614` | The sweep's probe tests ./target, but cargo-sweep sweeps whatever target directory cargo's configuration names | R1-18 | p2-make | fixed |
| Q1-18 | low | TEST | `tools/ci/Containerfile:9` | make ci and the workflow's Fedora job skip both behavioural serve-stop tests because lsof is not in the image | R1-13 | p2-make | fixed |
| Q1-22 | low | COR | `static/input.mjs:4364` | remoteAhead ends on a remote text or image that was only held for a gesture, so the paste chord offers the older local clipboard and the person's copy is lost from both clipboards | R2-08 | page | fixed |
| Q1-24 | low | WEB | `static/index.html:11891` | While a reconnect waits, the canvas cancels a primary press but does not take the focus as a live press does, so a click on the desktop leaves the keys with a bar button and the browser's shortcuts run | R2-04 | page | fixed |
| Q2-01 | low | COR | `static/input.mjs:4371` | In automatic mode, leaving the page and coming back with nothing copied still clears remoteAhead, so Ctrl+V pastes this computer's older clipboard over the remote's file copy |  | page | fixed |
| Q2-02 | low | ROBUST | `static/input.mjs:859` | R1-65's surface cap does not reach the page: a deleted surface's decoder and its keyframe copy stay until the next resize, so a server that recreates surfaces under new ids grows them without bound |  | page | part |
| Q2-03 | low | ROBUST | `remo-proxy/src/lib.rs:1999` | A request head refused 431 leaves no line at the default log level, though the proxy README says every HTTP request is logged | R2-17 | p2-proxy | fixed |
| Q2-04 | low | DOC | `remo-proxy/src/lib.rs:276` | The reason given for the /64 key, that a /64 is one host's or one household's, is false where the proxy sees a LAN's clients without NAT: there every IPv6 client of one segment shares one count, while each IPv4 address counts alone | R1-70 | p2-proxy | fixed |
| Q2-05 | low | DOC | `remo-proxy/readme.md:623` | The proxy README's example of what --show-dial-steps sends is the refusal R3-05 decided the browser never gets | R3-05 | p2-proxy | not reproduced |
| Q2-06 | low | PERF | `tools/makefile_test.py:321` | tools/makefile_test.py adds about 6.5 s to every make check; about 4.4 s of that is fixed waits and repeated lsof scans |  | p2-make | fixed |
| Q2-09 | low | TEST | `remo-wasm/src/panic_hook.rs:29` | No test runs R1-56's socket close: on_panic can stop closing sockets and every test still passes |  | p2-wasm | fixed |
| Q2-10 | low | COR | `remo-core/src/protocol/cliprdr/handler.rs:1226` | R1-66 is half fixed: a second Monitor Ready still drops this computer's file offer and the server's pending range requests without telling the page, so its box stays at 'Sending … N%' | R1-66 | p2-core-b | fixed |
| Q3-01 | low | COR | `remo-proxy/src/lib.rs:755` | client_key counts IPv4-embedded IPv6 addresses by their /64, against RFC 4291 2.5.4's exception for addresses starting with binary 000, so every IPv4 client behind a NAT64/SIIT translator shares one per-client count |  | p2-proxy | fixed |
| Q3-02 | low | PRIV | `static/index.html:2103` | In a browser that does not know method="dialog" (Safari before 15.4, Firefox before 98), the card's form still submits as a GET with the password in the URL; CLAUDE.md's new "does nothing" claim fails exactly where the module cannot run |  | decision | fixed (RD-17) |
| Q3-03 | low | COR | `remo-proxy/src/lib.rs:3121` | On the HTTPS listener the closing handshake R4-01 completes ends without TLS close_notify: RFC 6455 7.1.1, which the fix cites, asks for the TLS session to be closed cleanly too, and RFC 8446 6.1 makes the alert a MUST |  | p2-proxy | fixed |
| Q1-01 | nit | DOC | `docs/design/2026-10-25-clipboard-image-formats.md:76` | The image-formats design still says gif.rs reads only the logical screen descriptor, after R3-01 made it read the union with the first frame | R3-01 | follow-up | fixed (a follow-up) |
| Q1-02 | nit | DOC | `remo-core/src/client/mod.rs:1313` | The cliprdr reassembly-cap comments still say text or image only; since R1-63 a file fetch lifts the cap to MAX_CLIPRDR_FILE_MESSAGE_LEN | R1-63 | p2-core-b | fixed |
| Q1-04 | nit | TEST | `remo-core/src/protocol/rdpgfx/mod.rs:3692` | No test checks that R1-65's new surface-count refusal goes through the per-message line bound | R1-65 | p2-core-a | fixed |
| Q1-12 | nit | DOC | `remo-proxy/src/lib.rs:2336` | The per-client refusal line still says 'sessions for one client address' and names an IPv6 address that holds none, now that the count is per /64 | R1-70 | p2-proxy | fixed |
| Q1-19 | nit | DOC | `docs/audit/2026-11-02-target-growth.md:97` | The sweep's decision record still states the false invoked.timestamp premise, with no dated note | R1-18 | follow-up | fixed (a follow-up) |
| Q1-20 | nit | DOC | `docs/architecture.md:377` | architecture.md, rewritten for R1-15, still says every refusal names the pin and lists the TLS behaviour tests without `chain` | R1-15 | p2-tls | fixed |
| Q2-07 | nit | DOC | `static/input.mjs:5206` | macPlatform's doc comment sits above windowsPlatform, about 200 lines from the function it describes |  | page | fixed |
| Q3-04 | nit | DOC | `CLAUDE.md:295` | CLAUDE.md's "every close of the relay's ... let go of with nothing unread" and the README's "still reads its 1008" do not hold for a frame the websocket layer refuses: the read is fused, the close is not waited for, and the socket ends in the reset a test asserts |  | p2-proxy | fixed |
| Q3-05 | nit | DOC | `remo-core/src/protocol/cliprdr/gif.rs:85` | gif.rs, written by the R3-01 fix, cites the GIF89a trailer as section 3, which is Licensing; the Trailer is section 27 |  | p2-core-a | fixed |
| Q1-10 | low (known) | ROBUST | `remo-proxy/src/lib.rs:2287` | R3-04's fix left out the access log: a client's path and method still go into the `http` line whole (60 KB lines), which contradicts the new CLAUDE.md rule | R3-04 | follow-up | fixed |

## Third pass

| id | sev | lens | where | finding | about | track | status |
|---|---|---|---|---|---|---|---|
| T1-09 | medium | ROBUST | `Makefile:135` | make wasm and make install fail when the checkout's path has a space: cargo splits WASM_REMAP's flags at the space | RD-7 | p3-build | fixed |
| T1-02 | low | COR | `remo-tls/src/verify.rs:375` | In the browser the CA check names a pin for an ECDSA key in compressed form, but ring cannot verify that key, and this browser-only refusal is not listed anywhere |  | p3-tls | fixed |
| T1-03 | low | COR | `remo-tls/src/verify.rs:376` | The CA check still names a pin for an RSA key whose public exponent neither provider accepts, so the pin cannot work (Q1-08's fix covers the modulus size only) |  | p3-tls | fixed |
| T1-10 | low | COR | `remo-proxy/build.rs:605` | The script lexer treats a regex after export default, extends, for await's ), or a statement ended by ASI as a division, then blanks a line of a template literal | RD-2 | p3-build | fixed |
| T1-11 | low | COR | `remo-proxy/build.rs:1086` | The page lexer blanks text or markup that the HTML parser does not read as a comment: `</` plus a non-letter, `type = "…"`, `language`, `<script.x>`; and a comment line in <pre> loses its indentation | RD-2 | p3-build | fixed |
| T1-12 | low | COR | `remo-proxy/build.rs:403` | A comment that holds an empty line is never blanked, and make check then fails on it with 'a line that is only a comment is left' | RD-2 | p3-build | fixed |
| T1-13 | low | WEB | `remo-proxy/build.rs:185` | A page with CR LF line ends builds and passes the gate, but its policy blocks its own inline scripts: the build hashes raw bytes, the browser hashes the parsed text | RD-2 | p3-build | fixed |
| T1-14 | low | REL | `tools/third_party_notices.py:260` | The third-party notices leave out the Rust standard library and the crates it vendors, which both the proxy and the bundle compile in | RD-1 | p3-build | fixed |
| T1-15 | low | ROBUST | `Makefile:149` | The bundle's build silently drops a person's [build] rustflags (or CARGO_BUILD_RUSTFLAGS) once the Makefile sets the wasm target's rustflags | RD-7 | p3-build | fixed |
| T1-16 | low | PRIV | `static/index.html:8151` | A live session's automatic reconnect takes another tab's card edits: the storage listener rewrites the card under the session, and every reconnect attempt reads the card |  | p3-page | fixed |
| T1-17 | low | COR | `static/index.html:7664` | Connection ids are reused after the highest is deleted, so another tab's live session writes its session-window changes into an unrelated new connection |  | p3-page | fixed |
| T1-18 | low | ROBUST | `static/index.html:9767` | The silence watch counts a redirected login's connect-time RTT requests, so a server that asks only while connecting arms it after a redirect, and its still desktop is ended as lost at 20 s |  | p3-page | fixed |
| T1-19 | low | TEST | `static/index.html:9084` | R2-13's page half is untested: playBuffer can drop the shed state, or stop advancing the queue end and play every block over the last, with the whole gate green |  | p3-page | fixed |
| T1-20 | low | TEST | `static/index.html:9101` | R2-12's Opus half is untested: the page run feeds only PCM, and reverting playAudioData's held-context drop passes every test, though Opus is what Safari plays |  | p3-page | fixed |
| T1-21 | low | COR | `static/index.html:9506` | After a Hardware fallback, a second surface's refusal of the hardware attempt is handled as a software refusal: false 'This browser refused to decode the picture' notice, a stopped loading view and a false Logs error |  | p3-page | fixed |
| T1-22 | low | COR | `static/index.html:5085` | R1-35's fix misses a redirect's sign-in: Keys' Type text still empties its field and says 'Sent N characters' while the wasm drops the characters |  | p3-page | fixed |
| T1-23 | low | SEC | `static/input.mjs:3482` | R4-08's tail is taken from the last dot, so a name ending in dots hides '.exe' in the cut head while '.pdf' shows, and Firefox saves it as the .exe |  | p3-page | fixed |
| T1-24 | low | WEB | `static/index.html:1288` | R4-08 splits every name into two flex items by code point: Hebrew, Arabic or Persian names are drawn with their parts out of order, and emoji or flags at the boundary break, even when the whole name fits |  | p3-page | fixed |
| T1-25 | low | REL | `CLAUDE.md:438` | CLAUDE.md says the third-party notices are linked from the page's About, but the page has no such link |  | Phase B | fixed (Phase B) |
| T1-26 | low | DOC | `docs/design/2026-09-23-multi-monitor.md:6` | The cleanup gives the dated multi-monitor design a scope and desk-check fixes in core code that did not exist yet |  | p3-docs | fixed |
| T1-28 | low | DOC | `docs/design/2026-09-25-browser-multi-monitor.md:25` | RD-13's design cleanup left four browser designs untouched; one still calls remo-sdl2 --multimon the better way and cites a design that no longer says so |  | p3-docs | fixed |
| T2-01 | low | WEB | `static/index.html:9506` | When the browser reclaims a Hardware decoder (QuotaExceededError), the page treats it as Hardware failing: it decodes in software for the rest of the page's life and says Hardware showed nothing |  | p3-page | fixed |
| T2-02 | low | REL | `remo-proxy/build.rs:1188` | RD-2 strips wasm-bindgen's glue in every build, but no gate run ever strips it, and a refusal tells the person to rewrite a generated line | RD-2 | p3-build | fixed |
| T2-05 | low | WEB | `static/index.html:3322` | When the page's module cannot start, Connect does nothing and nothing says why. The page's own CSP causes this in every Safari 15, and a common gateway CSP causes it in every browser | R1-22, Q3-02, RD-17 | p3-page | fixed |
| T1-01 | nit | TEST | `remo-core/src/protocol/drdynvc.rs:486` | No test covers Q1-03's removal of the closed graphics channel's reassembly; without that line a stale fragment holds one of the 8 reassembly slots for the rest of the session |  | p3-core | fixed |
| T1-04 | nit | TEST | `remo-tls/src/verify.rs:353` | No test checks RSA_MODULUS_BITS's lower and upper bounds: 2041..=8192 (ring's range) or 1025..=8199 passes every test |  | p3-tls | fixed |
| T1-05 | nit | DOC | `remo-proxy/readme.md:390` | The proxy README says an RSA key under 2048 bits is refused under every policy, but the browser accepts keys of 2041 to 2047 bits |  | p3-tls | fixed |
| T1-06 | nit | DOC | `CLAUDE.md:329` | CLAUDE.md's typing-modes rule still says the wasm's loop updates the Link after each event; core's network sink does that now |  | lead reviewer | fixed (CLAUDE.md, the lead reviewer) |
| T1-07 | nit | DOC | `CLAUDE.md:17` | CLAUDE.md names the favicon's six-size source at assets/remo-favicon-transparent.ico, a path that has not existed since 2026-11-04 |  | lead reviewer | fixed (CLAUDE.md, the lead reviewer) |
| T1-08 | nit | DOC | `docs/development.md:98` | development.md's list of the files build.rs needs leaves out favicon.ico and the third-party-notices.txt that RD-1 just added |  | p3-build | fixed |
| T2-03 | nit | DOC | `docs/design/2026-09-28-clipboard.md:2151` | The clipboard design still quotes the two status lines R4-09 replaced, and says the status line shows clipboardEventText's text as written |  | p3-docs | fixed: the status lines with R4-09 (Phase B), the marker titles on their own |
| T2-04 | nit | DOC | `remo-live/src/transport.rs:752` | A remo-live test comment still names the removed desktop client's main.rs input tick |  | p3-core | fixed |
| T2-06 | nit | DOC | `remo-proxy/readme.md:376` | The proxy README says the page logs the insecure-TLS warning to the browser's console, but by default it goes to the page's Logs only | R1-19 | p3-tls | fixed |
| T1-29 | low (known) | DOC | `readme.md:868` | R1-75 is marked fixed, but the README still names the nonexistent tag desktop-client-final | R1-75 | maintainer | known: RD-15, the README's rewrite |
| T3-01 | low | COR | `static/index.html:9921` | A wasm panic in Use all screens' windows phase ends as a Cancel: the card says Couldn't use all screens / Cancelled., not the reload words | | p3-page2 | fixed |
| T3-02 | low | TEST | `static/index.html:9563` | The page's half of Q2-02 is untested: onH264 can go back to the unbounded lastKeyframes.set and every test passes | | p3-page2 | fixed |
| T3-03 | nit | DOC | `static/index.html:9890` | disconnect's doc comment now heads wasmPanic and sinkLine, and disconnect has none | | p3-page2 | fixed |
| T3-04 | nit | DOC | `static/input.mjs:961` | surfaceDecoders' comments made false by the bound: dropAll says only a decoder error drops one surface, counts() says rows last until dropAll and add up to the sums | | p3-page2 | fixed |
| T3-05 | nit | DOC | `static/store.mjs:794` | store.mjs's rewritten Saved connections comment still leaves out two of a connection's settings, its volume and Start muted | | p3-page2 | fixed: store.mjs's comment and CLAUDE.md's shape |
