# Changes: release review 2026-11-06

Every change of the pass, in the order it landed, with the track that made it and the finding it
lands.

| # | track | finding | what |
|---|---|---|---|
| 1 | lead reviewer | R3-01 | CLAUDE.md: a remote GIF is held to the cap by its first frame too |
| 2 | lead reviewer | R1-65, R2-14 | CLAUDE.md: the surfaces a server may make, and the sound formats' lines |
| 3 | lead reviewer | R1-01, R1-59, R1-60, R1-61, R3-03 | CLAUDE.md: typed keys out of the trace dumps, a login's own end reason and size |
| 4 | lead reviewer | R1-56, R2-01 | CLAUDE.md: connect() for a session still running, and a panic's cleanup |
| 5 | lead reviewer | R1-71, R1-73, S-2 | CLAUDE.md: the pin named only where a pin helps, and the v1 refusal |
| 6 | lead reviewer | R3-04, R3-05, R3-15 | CLAUDE.md: a client's text cut in a proxy line, dial steps for a name no rule names |
| 7 | lead reviewer | R1-15, R1-70, R2-17, R4-01, R4-10 | CLAUDE.md: the proxy's IPv6 client key, head bound, long target and closing handshake |
| 8 | lead reviewer | R1-13, R1-14, R1-18, R1-77 | CLAUDE.md: the Makefile's stop, lock, version and sweep, and their test |
| 9 | clip track | R3-01 | cliprdr: a GIF's size is the union of its screen and first frame |
| 10 | clip track | R1-63 | cliprdr: admit a 1 MiB file range answer with note <1>'s trailing bytes |
| 11 | clip track | R1-66 | cliprdr: a second Monitor Ready fails the file fetch in flight |
| 12 | clip track | R1-67 | cliprdr: doc that up to 8 file ranges may wait, not one |
| 13 | clip track | P-04 | cliprdr_allocs: count per thread so the tests run in parallel |
| 14 | gfx track | P-02 | core: a continuous bandwidth result is logged at trace |
| 15 | gfx track | R1-65 | core: at most 256 graphics surfaces, so a fill or copy walks no more |
| 16 | gfx track | R1-64 | core: a surface command's bitmapDataLength counts its bitmap data alone |
| 17 | gfx track | R2-14 | core: one Server Audio Formats PDU writes at most 16 format lines |
| 18 | gfx track | R2-15 | core tests: audio_format_is_cloneable clones |
| 19 | login track | R1-59 | core: the trace dumps leave a slow-path Input PDU's events out |
| 20 | login track | R1-01 | core: each login tells the network sink its counts start at 0 |
| 21 | login track | R1-61 | core: a login the server ends after saying why ends with its reason |
| 22 | login track | R1-60 | core: the login takes the desktop its Demand Active names |
| 23 | login track | R3-03 | core: one I/O channel indication's share PDUs write a bounded number of lines |
| 24 | wasm track | R2-01 | wasm: connect() resolves only for a session that is still running |
| 25 | wasm track | R1-56 | wasm: a panic closes every socket and says where it happened |
| 26 | wasm track | R1-58 | wasm: an IPv6 target is named with its brackets, not their escapes |
| 27 | tls track | S-2 | tls tests: a server's chain through an intermediate, from both clients |
| 28 | tls track | R1-71, R1-72 | tls: the CA check names a pin only where a pin could take the server |
| 29 | tls track | R1-16 | tls: a pin's digest given without its prefix is told how a pin is written |
| 30 | proxy-b track | R3-04 | proxy: a refused Origin or Host is quoted cut, never whole |
| 31 | proxy-b track | R3-05 | proxy: a name no --allow names is said resolved only once allowed |
| 32 | proxy-b track | R3-15 | proxy tests: a deadline's reading is held from below as well |
| 33 | proxy-b track | P-12 | proxy: axum with only the query and ws features |
| 34 | proxy-a track | R1-70 | proxy: count an IPv6 client's sessions by its /64 |
| 35 | proxy-a track | R2-17 | proxy: bound a request head to 64 KiB |
| 36 | proxy-a track | R4-10 | proxy: refuse a target longer than any frame names before logging it |
| 37 | proxy-a track | R4-01 | proxy: finish the closing handshake before letting the browser go |
| 38 | proxy-a track | R2-16 | proxy: a TLS stream that ends without close_notify is a browser that left |
| 39 | proxy-a track | R2-18 | proxy: say that the page gives the dial and its sign-in 30 s together |
| 40 | proxy-a track | R1-19, R1-68 | proxy: say in --help what a trusted proxy's header is believed for |
| 41 | proxy-a track | R1-69 | proxy: say in the README that a reset browser is browser side failed |
| 42 | proxy-a track | R1-19, R1-68 | proxy: say in the README how the page offers Use all screens now |
| 43 | proxy-a track | R1-15 | proxy: say the refused server's pin is in the page's Logs |
| 44 | proxy-a track | R1-73 | proxy: name in the README the v1 certificate every policy refuses |
| 45 | proxy-a track | R1-17 | proxy: install wasm-pack 0.15 in the README, not the old installer's |
| 46 | proxy-a track | R1-79 | proxy: hold each flag to an entry of its own in --help and the README |
| 47 | proxy-a track | P-14a, R4-01 | proxy: answer the relay's close in the binary tests, as a browser does |
| 48 | proxy-a track | P-14a, P-14b | proxy: wait for the two hung bundles side by side in proxy_cli |
| 49 | make track | R1-13 | make: the serve targets stop what listens on their port, not its clients |
| 50 | make track | R1-14 | make: install builds the proxy from the committed Cargo.lock |
| 51 | make track | R1-77 | make: version.json names no commit but its own tree's |
| 52 | make track | R1-18 | make: the sweep waits for the rest of the gate and needs access times |
| 53 | make track | P-25, S-3 | make: say what make ci rebuilds |
| 54 | make track | P-10 | docs: benchmarks.md says which of its benches are gone |
| 55 | make track | S-4 | docs: benchmarks.md's baseline no longer names a commit that does not exist |
| 56 | make track | R1-17 | docs: development.md installs the wasm-pack the tree is built with |
| 57 | make track | R1-15 | docs: a refused server's pin is in the page's Logs, not its status line |
| 58 | make track | R1-13 | tools: makefile_test's listener holds the connection it accepts |
| 59 | lead reviewer | R1-08, R1-09, R1-22, R1-40, R1-47, R2-02, R2-04, R2-08, R2-09 | CLAUDE.md: the card's form never navigates, and the page's key and paste rules |
| 60 | page track, batches 1 and 2 | R1-22 | page: an early Enter on the card no longer puts the password in the address |
| 61 | page track, batches 1 and 2 | R1-09 | page: on a Mac with a U.S. layout, ` and ~ reach the remote desktop again |
| 62 | page track, batches 1 and 2 | P-05 | input.test.mjs: runPage reads the page's text once, not at every run |
| 63 | page track, batches 1 and 2 | P-05 | input.test.mjs: functions() answers each code once |
| 64 | page track, batches 1 and 2 | R3-12 | input.test.mjs: the guard against a paste line on the page can fail |
| 65 | page track, batches 1 and 2 | R1-40 | page: an automatic reconnect keeps a paused clipboard paused |
| 66 | page track, batches 1 and 2 | R1-08 | page: a key held across Automatic's switch back is let go on the remote desktop |
| 67 | page track, batches 1 and 2 | R2-02 | page: on a Mac, Cmd+V pastes once however long Command is held |
| 68 | page track, batches 1 and 2 | R2-09 | page: a paste of files the page cannot send keeps V back |
| 69 | page track, batches 1 and 2 | R2-08 | page: a paste after a copy of files on the remote desktop pastes the files |
| 70 | page track, batches 1 and 2 | R1-50 | page: F24 reaches the remote desktop |
| 71 | page track, batches 1 and 2 | R1-47 | page: a palm on a finger's drag no longer leaves the remote's button down |
| 72 | page track, batches 1 and 2 | R2-04 | page: while a reconnect waits, the browser's shortcuts stay off the session |
| 73 | page track, batches 1 and 2 | R2-08 | input.test.mjs: a copy and a paste on the remote desktop paste that copy when the clipboard goes only there |
| 74 | lead reviewer |  | docs: the release review's records after the eight tracks and the page's first batches |
| 75 | lead reviewer | R1-57, R3-04 | CLAUDE.md: a picture with no NAL unit, and the access line's quoted path |
| 76 | fu-wasm track | R2-09 | wasm: share_clipboard_files answers whether its list built an offer |
| 77 | fu-wasm track | R1-01 | session_loop: a redirected login tells the page its server has measured nothing yet |
| 78 | fu-core track | R1-57 | core: a picture whose bytes hold no NAL unit is not handed on either |
| 79 | fu-core track | R1-01 | autodetect: NetworkSeen says the sink hears each login's start |
| 80 | fu-core track | R3-01 | docs: a GIF's size is the union of its screen and first frame |
| 81 | fu-core track | R2-02 | docs: on a Mac a letter under Command goes whole, in the clipboard design |
| 82 | fu-core track | R2-08 | docs: a paste chord yields to a newer remote copy, in the clipboard design |
| 83 | fu-core track | R2-09 | docs: a refused paste of files keeps V back, in the files design |
| 84 | fu-proxy track | R3-04, R4-10 | proxy: the access line and the target's lines quote the client's text cut |
| 85 | fu-proxy track | R3-05 | proxy: a name no --allow names is told refused alone, never what it resolved to |
| 86 | fu-proxy track | R1-16 | proxy README: the pin recipe prints the pin as --server-pin takes it |
| 87 | fu-proxy track | R1-70 | docs: the per-client session ceiling counts an IPv6 client by its /64 |
| 88 | fu-proxy track | R3-15 | proxy tests: the idle default and the listener's handshake deadline pinned by value |
| 89 | fu-proxy track | R3-05 | proxy tests: the dial-steps refusal test waits past the dial's own deadline |
| 90 | fu-docs track | R1-18 | audit: the target-growth decision says what cargo-sweep really reads |
| 91 | fu-docs track | R1-50 | todo.md: F24 is scancode 0x76, not the end of a run from F20 |
| 92 | lead reviewer | R2-09 | docs: share_clipboard_files answers whether its list built an offer |
| 93 | lead reviewer | R3-04 | proxy: say that a long request path is cut in the access line too |
| 94 | lead reviewer |  | docs: the release review's records after the follow-ups |
| 95 | lead reviewer |  | docs: the release review's second pass |
| 96 | lead reviewer | R1-31, R1-49, R2-06, R2-19, R3-02, R3-07 | CLAUDE.md: the page's session lifecycle rules of its third batch |
| 97 | page track, batch 3 | R3-02 | page: a burst of server stages no longer freezes the loading view |
| 98 | page track, batch 3 | R3-07 | page: a session after Use all screens has Full screen, the leave prompt, Pop out and the loading view again |
| 99 | page track, batch 3 | R3-06 | page: Use all screens gives Connect back when its login is refused or it is stopped while connecting |
| 100 | page track, batch 3 | R2-06 | page: Use all screens draws a server without RDPGFX and sends it the pointer |
| 101 | page track, batch 3 | R2-19 | page: a connection gone silent is taken for lost after 20 s and rejoined |
| 102 | page track, batch 3 | R1-31 | page: the dot stays amber through a redirect's whole sign-in |
| 103 | page track, batch 3 | R1-49 | page: a reconnect waits out a server not back yet, keeping the rejoin token |
| 104 | page track, batch 3 | R1-48 | page: a session the remote desktop closed in order says so plainly |
| 105 | lead reviewer |  | docs: the release review's records after the page's batch 3 |
| 106 | lead reviewer | R1-74 | docs: keep R1-74 deferred in the backlog |
| 107 | lead reviewer | Q1-03 | CLAUDE.md: a session keeps one graphics channel, so the surface bounds are its own |
| 108 | lead reviewer | Q2-08, Q2-10 | CLAUDE.md: one update budget an indication, and a second Monitor Ready's report |
| 109 | lead reviewer | Q1-11, Q1-12, Q2-03, Q2-04, Q3-01, Q3-03, Q3-04 | CLAUDE.md: the per-client key's IPv4-embedded addresses, close_notify, the 431 line |
| 110 | lead reviewer | Q1-08 | CLAUDE.md: an RSA key outside 2048 to 8192 bits is refused under every policy |
| 111 | lead reviewer | Q1-13, Q1-17, Q1-18 | CLAUDE.md: the lock checked before wasm-pack, lsof in the CI image, the sweep's directory |
| 112 | p2-core-a track (second pass) | Q1-03 | rdpgfx: the handler's doc back on the handler |
| 113 | p2-core-a track (second pass) | Q1-03 | core: one graphics channel a session, so the surface bounds are its own |
| 114 | p2-core-a track (second pass) | Q1-04, R1-65 | core: a test that the surface refusals keep to the message's line bound |
| 115 | p2-core-a track (second pass) | Q3-05, R3-01 | core: cite the GIF89a Trailer as section 27, the extensions as 23 to 26 |
| 116 | p2-core-b track (second pass) | Q2-08, R3-03 | core: one I/O channel indication's Update PDUs share one decoded-bytes budget |
| 117 | p2-core-b track (second pass) | Q1-05, R3-03 | core: the Suppress Output a reactivation sends is one of its indication's lines |
| 118 | p2-core-b track (second pass) | Q2-10, R1-66 | cliprdr: a second Monitor Ready says what it dropped of this computer's offer and the copy in flight |
| 119 | p2-core-b track (second pass) | Q1-02, R1-63 | core: the cliprdr reassembly cap's two comments point at the one rule |
| 120 | p2-proxy track (second pass) | Q3-01 | proxy: count an IPv6 address that embeds an IPv4 one as that address |
| 121 | p2-proxy track (second pass) | Q2-04 | proxy: say what an IPv6 client's /64 holds where a LAN is seen without NAT |
| 122 | p2-proxy track (second pass) | Q1-12 | proxy: a per-client refusal names the /64 or IPv4 address it counted |
| 123 | p2-proxy track (second pass) | Q2-03, R2-17 | proxy: log a request head refused 431 at info, naming the peer |
| 124 | p2-proxy track (second pass) | Q3-03, R2-16, R4-01 | proxy: end an HTTPS session's TLS with close_notify |
| 125 | p2-proxy track (second pass) | Q1-11, R3-15 | proxy tests: a paused-clock bound that holds nothing is refused |
| 126 | p2-proxy track (second pass) | Q3-04, R4-01 | proxy: say a frame the websocket layer refuses may end in a reset |
| 127 | p2-tls track (second pass) | Q1-08, Q1-20, R1-15, R1-71, S-2 | docs: architecture.md lists chain and names the pin only where it helps |
| 128 | p2-make track (second pass) | Q1-13 | make: install checks the lock before anything can write it |
| 129 | p2-make track (second pass) | Q1-13 | make: make ci and the workflow refuse a commit whose lock is stale |
| 130 | p2-make track (second pass) | Q1-17 | make: the sweep's probe asks the directory cargo-sweep sweeps |
| 131 | p2-make track (second pass) | Q1-14 | tools: makefile_test's scratch makes take only what finds the programs |
| 132 | p2-make track (second pass) | Q1-16, R1-18 | tools: a test of the sweep's probe that can fail on a probe saying yes |
| 133 | p2-make track (second pass) | Q1-18 | ci: the image and the workflow install lsof, and the stop tests need it |
| 134 | p2-make track (second pass) | Q2-06 | make, tools: makefile_test waits only as long as each test needs |
| 135 | p2-make track (second pass) | Q1-17 | make: the sweep's comment says when its probe falls back |
| 136 | p2-make track (second pass) | Q1-16 | tools: the probe test says what it found when the probe skips cat |
| 137 | p2-wasm track (second pass) | Q2-09, R1-56 | wasm: a test runs the panic hook's socket close |
| 138 | lead reviewer |  | docs: the release review's records after the second pass's fixes |
| 139 | lead reviewer | R1-03, R1-07, R1-42, R1-43, R2-12, R2-13, R4-04, R4-05, R4-06 | CLAUDE.md: the page's stored data across tabs, saved targets, and sound's rules |
| 140 | page track, batches 4 to 6 | R4-04 | page: a change in one tab keeps what another tab of the page saved |
| 141 | page track, batches 4 to 6 | R4-04 | page: the card and Saved follow what another tab of the page saves |
| 142 | page track, batches 4 to 6 | R4-06 | page: a saved target typed as user@host:3389, in another case or with DOMAIN\ chooses its connection |
| 143 | page track, batches 4 to 6 | R4-05 | page: a new target typed over a shown connection takes no Domain from it |
| 144 | page track, batches 4 to 6 | R1-43 | page: a new target typed over a chosen connection draws the settings it takes |
| 145 | page track, batches 4 to 6 | R1-42 | page: automatic mode is asked once per connection, a typed target's too, and never by a reconnect |
| 146 | page track, batches 4 to 6 | R4-07 | page: a host typed in Unicode connects, sent as its A-label |
| 147 | page track, batches 4 to 6 | R1-76 | page: the socket opens beside the page, so remo served under a path connects |
| 148 | page track, batches 4 to 6 | R1-72 | page: a refused certificate offers its pin only when there is one, and never to an impostor |
| 149 | page track, batches 4 to 6 | R1-15 | page: a refused server's hint says its pin is under Details |
| 150 | page track, batches 4 to 6 | R1-38 | page: a colour picker open when the session ends goes with it |
| 151 | page track, batches 4 to 6 | R1-05 | page: a colour picked for the session's connection recolours the tab's icon too |
| 152 | page track, batches 4 to 6 | P-06, R2-12 | page: sound a reconnect brought back plays again at the next press, and a held context keeps nothing |
| 153 | page track, batches 4 to 6 | R2-13, S-5 | page: sound comes back in step after a stall, and never plays over itself |
| 154 | page track, batches 4 to 6 | R1-04 | page: the volume moved while Mute fades keeps the sound it turned back on |
| 155 | page track, batches 4 to 6 | R1-03 | page: an automatic reconnect brings the session back muted or not as the person left it |
| 156 | page track, batches 4 to 6 | R1-07 | page: the Opus path is tested, and an empty block no longer costs the session its sound |
| 157 | page track, batches 4 to 6 | R1-06 | page: the speaker tells a session without sound where Play remote audio is |
| 158 | lead reviewer |  | docs: the release review's records after the page's batches 4 to 6 |
| 159 | lead reviewer | Q1-08, Q1-13, Q2-10 | CLAUDE.md: the RSA modulus in the pin hint, its reading in remo-spki, the fuzz lock |
| 160 | lo-tls track (second pass leftovers) | Q1-08, R1-71 | spki: the size of an RSA key's modulus, read by the one walker |
| 161 | lo-tls track (second pass leftovers) | Q1-08, R1-71 | tls: the CA check names no pin for an RSA key no pin can take |
| 162 | lo-tls track (second pass leftovers) | Q1-08, R1-71 | docs: the TLS designs name the RSA sizes whose refusal names no pin |
| 163 | lo-wasm track (second pass leftovers) | Q2-10 | wasm: a server clipboard that starts over tells the page its offer is gone |
| 164 | lo-wasm track (second pass leftovers) | Q2-10 | live: an offer a restarted server clipboard dropped is not taken for a text |
| 165 | lo-wasm track (second pass leftovers) | R1-48 | wasm: hold the card's words for a session the server closed to the wasm's and core's |
| 166 | lo-misc track (second pass leftovers) | Q1-08 | proxy README: an RSA key outside 2048 to 8192 bits is a known refusal |
| 167 | lo-misc track (second pass leftovers) | Q1-13 | proxy README: make install checks the lock before it builds anything |
| 168 | lo-misc track (second pass leftovers) |  | docs: the X.509 walker's guard is remo-spki's, not the proxy's |
| 169 | lo-misc track (second pass leftovers) | Q2-08 | docs: DEC-011's budget is one an indication since Q2-08 |
| 170 | lo-misc track (second pass leftovers) | Q1-13 | make: make ci checks the fuzz crate's lock too |
| 171 | lead reviewer | Q1-13 | ci: the workflow's Fedora job checks the fuzz crate's lock, as make ci does |
| 172 | lead reviewer | Q1-08 | fuzz: the spki target reaches the RSA modulus reading too |
| 173 | lead reviewer |  | docs: the release review's records after the second pass's leftovers |
| 174 | lead reviewer |  | docs: RD-13's tag never existed |
| 175 | lead reviewer | R1-75 | CLAUDE.md: no desktop client left in the rulebook |
| 176 | lead reviewer |  | docs: RD-13 decided: no tag, every desktop-client remnant goes |
| 177 | lead reviewer |  | docs: the maintainer's answers to the release review's decisions |
| 178 | lead reviewer | P-17 | CLAUDE.md: the release decisions' rules: stripped comments, form-action, notices, paths, icon, log filter |
| 179 | lead reviewer |  | docs: RD-3 decided: caching goes to ideas.md, not the release |
| 180 | desktop-client cleanup |  | docs: no desktop client left in inventory.md |
| 181 | desktop-client cleanup |  | docs: no desktop client left in benchmarks.md |
| 182 | desktop-client cleanup | R1-75 | docs: no desktop client left in architecture.md |
| 183 | desktop-client cleanup | R1-75 | TODO: no desktop client left in the done items |
| 184 | desktop-client cleanup |  | docs: the desktop client's two audit files go |
| 185 | lead reviewer | R1-35, R1-39, R1-52, R1-55, R2-10, R2-11, R4-02, R4-08 | CLAUDE.md: the page's clipboard, files and Keys rules of its batches 7 and 8 |
| 186 | page track, batches 7 and 8 | R1-52 | page: a streamed Save fails with the page that goes away, never a cut file that looks whole |
| 187 | page track, batches 7 and 8 | R2-10 | page: pausing the clipboard while files are sending says Stopped, not Sending for ever |
| 188 | page track, batches 7 and 8 | R1-55 | page: a worker that refuses a streamed Save leaves the copy too large, not stuck at 0% |
| 189 | page track, batches 7 and 8 | R1-46, R2-09 | page: a drop of more files than a copy may hold names no count it never made |
| 190 | page track, batches 7 and 8 | R4-02 | page: a refused offer of files leaves the files the remote desktop is pulling |
| 191 | page track, batches 7 and 8 | R2-11 | page: a remote image is said copied here once it is, and waiting while it waits |
| 192 | page track, batches 7 and 8 | R4-08 | page: a remote file's name in the clipboard box always shows its end and extension |
| 193 | page track, batches 7 and 8 | R1-39 | page: words typed into Keys and not sent are forgotten when the session ends |
| 194 | page track, batches 7 and 8 | R1-35 | page: Keys keeps the text and says it was not sent while a reconnect waits |
| 195 | page track, batches 7 and 8 | R2-05 | page: the Enter that confirms an input method's word stays in Keys' Type text |
| 196 | page track, batches 7 and 8 | R1-44 | page: Use all screens says a standing line once, not again at every move |
| 197 | page track, batches 7 and 8 | R2-23 | page: the Clipboard button's ? names the drag into a folder only where a row drags |
| 198 | lead reviewer |  | CLAUDE.md: the log cap's guard names the proxy and the live checks |
| 199 | cl-code track |  | core: no desktop client left in core's comments |
| 200 | cl-code track |  | wasm: no desktop client left in the wasm's comments |
| 201 | cl-code track |  | tls, spki: no desktop client left in the certificate crates |
| 202 | cl-code track |  | live, log: no desktop client left in the harness and the logger |
| 203 | cl-code track |  | build, proxy tests: no desktop client left in the manifest, Makefile and verifier guard |
| 204 | cl-code track |  | core, log, build: the cleanup's comments say only what is so |
| 205 | cl-design track |  | docs: no desktop client left in the frame acknowledgement design |
| 206 | cl-design track |  | docs: no desktop client left in the display control design |
| 207 | cl-design track |  | docs: no desktop client left in the multi-monitor design |
| 208 | cl-design track |  | docs: no desktop client left in the server pinning design |
| 209 | cl-design track |  | docs: no desktop client left in the browser TLS design |
| 210 | cl-design track |  | docs: no desktop client left in the proxy TLS design |
| 211 | cl-design track |  | docs: no desktop client left in the single sign-on study |
| 212 | cl-design track |  | docs: no desktop client left in the clipboard images design |
| 213 | cl-design track |  | docs: no desktop client left in the clipboard design and its questions |
| 214 | cl-design track |  | docs: the proxy TLS design's wave 1 says it moved a client since removed |
| 215 | cl-design track |  | docs: the single sign-on study keeps phase 4 dropped on 2026-10-18 |
| 216 | cl-design track |  | docs: the multi-monitor design says which client ran its spike and desk check |
| 217 | cl-design track |  | docs: the server pinning design's status keeps where its verifier was built |
| 218 | cl-design track |  | docs: clipboard question 5 and decision 11 no longer apply, not withdrawn |
| 219 | cl-design track |  | docs: the dated designs mark remo-live's names as today's |
| 220 | d-relay track | P-14b | proxy: the relay's idle-timeout test sends fourteen gaps, not twenty |
| 221 | d-icon track | P-18 | page: the favicon keeps its 16 to 64 px frames |
| 222 | lead reviewer |  | comments: drop the finding labels of the deleted desktop-client audit |
| 223 | lead reviewer |  | docs: the release review's records after the cleanup and the page's batches 7 and 8 |
| 224 | lead reviewer | R1-02, R1-23, R1-24, R1-25, R1-27, R1-29, R1-34, R1-41, R1-45, R2-21, R3-08, R3-09, R3-14, R4-09 | CLAUDE.md: the page's rules of its batches 9 to 13 |
| 225 | lead reviewer |  | CLAUDE.md: the release decisions' rules name what was built |
| 226 | lead reviewer |  | CLAUDE.md: sound is what the server agreed, not what Connect asked for |
| 227 | d-build track | Q3-02, R1-22 | proxy: the page's policy refuses a form's navigation (form-action 'none') |
| 228 | d-build track | P-19 | make: the wasm bundle names no build machine's path |
| 229 | d-build track | R1-78 | tools: the third-party notices, held to Cargo.lock by make check |
| 230 | d-build track |  | proxy: serve the third-party notices at /third-party-notices.txt |
| 231 | d-build track | P-17 | tools: a page-load probe, what a visit downloads and when the card takes input |
| 232 | d-build track | P-17 | proxy: serve the page's and the scripts' text with their comment lines blanked |
| 233 | d-log track | P-13 | log: env_logger without its regex feature |
| 234 | lead reviewer |  | notices: the four regex crates leave with env_logger's regex feature |
| 235 | d-audio track | R3-11 | core: say when an audio format is agreed with the server |
| 236 | d-audio track | R3-11 | wasm: tell the page when an audio format is agreed with the server |
| 237 | page track, batches 9 to 13 | R2-07 | page: a decoder fallback stays with its own attempt, and Use all screens keeps its views' video |
| 238 | page track, batches 9 to 13 | R1-41 | page: a decoder dropped before its first picture no longer gives Hardware up |
| 239 | page track, batches 9 to 13 | R3-08 | page: the loading view says why when no picture can come, and stops turning |
| 240 | page track, batches 9 to 13 | R3-09 | page: Use all screens' session window names the connection being made, and keeps its changes there |
| 241 | page track, batches 9 to 13 | R1-45 | page: a Use all screens window out of fullscreen shows its way back where it can be read |
| 242 | page track, batches 9 to 13 | R2-21 | page: Firefox's full screen takes its own keyboard lock, and the button promises only what each browser's gives |
| 243 | page track, batches 9 to 13 | R1-23 | page: the loading view's words and spinner read on the black stage in every theme |
| 244 | page track, batches 9 to 13 | R1-02 | page: on a phone on its side or a tablet the session window's topics are a row over a pane of its whole width |
| 245 | page track, batches 9 to 13 | R1-29 | page: the loading view's stage line takes two lines on a phone, so a reconnect's countdown and a refusal's reason show whole |
| 246 | page track, batches 9 to 13 | R1-25 | page: warning words in the session window read at 4.5:1 in every light theme |
| 247 | page track, batches 9 to 13 | R1-24 | page: a side bar's popovers and session window stay on a phone's screen with the address bar showing |
| 248 | page track, batches 9 to 13 | R1-27 | page: on a touch screen the log's icons and the card's All N are 44 px targets |
| 249 | page track, batches 9 to 13 | R1-26 | page: under Reduce motion the settings rows appear and go at once |
| 250 | page track, batches 9 to 13 | R1-28 | page: a screen reader names the session's Direction choices Direction |
| 251 | page track, batches 9 to 13 | R1-30 | page: a focused field on the card is edged in the accent alone |
| 252 | page track, batches 9 to 13 | P-03 | page: a screen reader calls the settings window's sidebar Settings |
| 253 | page track, batches 9 to 13 | R1-33 | page: Escape in the session window gives the focus back to the button that opened it |
| 254 | page track, batches 9 to 13 | R1-34 | page: Pop out's window draws its focus rings after a key pressed there |
| 255 | page track, batches 9 to 13 | R4-09 | page: the bar's status lines and the session's activity say the program's texts in the page's words |
| 256 | page track, batches 9 to 13 | R1-11 | page: Automatic's switch to whole key presses says it lasts while the network is unsteady |
| 257 | page track, batches 9 to 13 | R1-36 | page: Statistics' Send shows its Sent tick only when something went to the server's log |
| 258 | page track, batches 9 to 13 | R1-10 | page: Logs' filter matches a line the way it reads |
| 259 | page track, batches 9 to 13 | P-16, R1-37 | page: Details keeps its activity list in place on the half-second tick, so a line can be selected |
| 260 | page track, batches 9 to 13 | R3-14 | page: the clipboard guard finds a Logs line in a clipboard function, not only a console one |
| 261 | page track, batches 9 to 13 | R3-13 | page: Keys' run sees Type text's words if they reach storage or Logs |
| 262 | page track, batches 9 to 13 | R3-16 | page: the page runs fail when the script asks for an id the markup lacks |
| 263 | lead reviewer | R1-54 | CLAUDE.md: the Save's service worker stays out of a page load's path |
| 264 | page track, batch 14 | P-07 | page: the module script drops seven names nothing reads and three comments that misled |
| 265 | page track, batch 14 | P-08 | page: the style drops the rules nothing on the page can match |
| 266 | page track, batch 14 | P-09 | page: snapBar goes, its tests' assertions kept on snapEdge and barShare |
| 267 | page track, batch 14 | P-15 | page: the stray copy of Bring here's tooltip goes from input.mjs |
| 268 | page track, batch 14 | R1-54 | page: a page load goes to the network without starting the Save's service worker, where the browser takes static routes |
| 269 | page track, batch 14 | P-07, P-11 | page: the saved chips stop filling a map nothing reads |
| 270 | page track, batch 14 | P-11 | page: comments and test titles name the page as it is, not the features it withdrew |
| 271 | lead reviewer | R1-12 | proxy: serve_version_json's doc comment back above it |
| 272 | lead reviewer | Q1-06, Q1-07, Q1-08, Q1-21, Q1-22, Q1-23, Q2-01, Q2-02, Q2-10 | CLAUDE.md: the page's Phase B rules: remoteAhead, a panic, the surface bound, Command, a clipboard restart |
| 273 | Phase B docs | R1-15, R1-16, R3-04 | docs: test-server.md says where the page shows a refused server's pin |
| 274 | Phase B docs | Q1-20 | docs: architecture.md's read loop shows AudioAgreed and the audio DVC |
| 275 | Phase B docs | R1-42, R4-09 | docs: the clipboard design keys "asked once" by targetKey and quotes the bar as it is |
| 276 | Phase B docs | R2-11 | docs: the clipboard images design says a remote image is named by what became of it |
| 277 | Phase B docs | R4-09 | docs: the files design says what the page says about files today |
| 278 | Phase B docs |  | docs: no desktop client left in the Use all screens window design |
| 279 | Phase B docs |  | docs: no desktop client left in the Use all screens follow design |
| 280 | Phase B docs |  | docs: no desktop client left in the browser multi-monitor design |
| 281 | Phase B docs |  | docs: no desktop client left in the page geometry design |
| 282 | Phase B page leftovers | Q1-21, Q1-22, Q2-01, R2-08 | page: Ctrl+V pastes the remote desktop's newer copy after a copy with the mouse, a text only held, and automatic mode left |
| 283 | Phase B page leftovers | Q1-23, R2-02 | page: on a Mac, a key pressed just before Command is let go as Command comes down |
| 284 | Phase B page leftovers | Q1-24, R2-04 | page: while a reconnect waits, a press on the desktop takes the focus as a live one does |
| 285 | Phase B page leftovers | Q2-02, R1-65 | page: the page decodes no more surfaces than core holds |
| 286 | Phase B page leftovers | Q1-06, R1-61 | page: a login the server refuses with its reason shows red, the remote desktop having turned the connection away |
| 287 | Phase B page leftovers | Q1-07, R1-56 | page: after the wasm panics, the card says to reload and Connect does nothing more |
| 288 | Phase B page leftovers | Q2-10 | page: a restart of the remote clipboard stops a send of files and ends a waiting drop at once |
| 289 | Phase B page leftovers | Q2-07, R1-12 | docs: macPlatform's doc comment back above it |
| 290 | Phase B page leftovers | Q1-08, R1-72 | page: a refusal for a signature that cannot be checked says so, an impostor or a key of a size no client takes |
| 291 | Phase B page leftovers |  | page: About links the third-party notices |
| 292 | Phase B page leftovers |  | page: the speaker says sound plays only once the server agreed a format |
| 293 | Phase B page leftovers | R2-09 | page: the files paste run's wasm answers an offer it built as the wasm does |
| 294 | Phase B page leftovers |  | docs: the page's comments no longer lean on the removed desktop client |
| 295 | Phase B page leftovers | P-03, P-11 | docs: the last comment naming More options says what it is now |
| 296 | lead reviewer |  | docs: the release review's records after the decisions, the page's batches 9 to 14 and Phase B |
| 297 | lead reviewer |  | docs: what was built of each decision the maintainer took for the release |
| 298 | lead reviewer |  | docs: the release review's third pass |
| 299 | lead reviewer | T1-06, T1-07 | CLAUDE.md: the favicon's source where it is, and the round trip as core hears it |
| 300 | lead reviewer | Q1-21, T1-02, T1-03, T1-04, T1-09, T1-10, T1-13, T1-14, T1-15, T2-02 | CLAUDE.md: the third pass's rules: the copy intent, the TLS refusals, the remap, the notices and the stripper |
| 301 | lead reviewer | T1-17, T1-22, T2-01, T2-05, T3-04, T3-05 | CLAUDE.md: the third pass's page rules: a reclaimed decoder, a page that cannot start, ids never reused, Keys during a redirect |
| 302 | p3-core track (third pass) | Q1-03, T1-01 | core: a test holds the closed graphics channel's reassembly forgotten |
| 303 | p3-core track (third pass) | Q1-21 | core, wasm: a server list says whether it is the person's copy, whatever the direction |
| 304 | p3-core track (third pass) | T2-04 | live: a test's comment names the callers that drop a read today |
| 305 | p3-tls track (third pass) | Q1-08, T1-04 | tls: hold RSA_MODULUS_BITS to its two bounds with a key one bit past each |
| 306 | p3-tls track (third pass) | R1-71, T1-03 | tls, spki: no pin named for an RSA key whose exponent neither provider takes |
| 307 | p3-tls track (third pass) | R1-71, T1-02 | tls: no pin named for an EC key in compressed form, which ring cannot read |
| 308 | p3-tls track (third pass) | Q1-08, T1-05 | proxy README: an RSA key of 2041 to 2047 bits is refused natively alone |
| 309 | p3-tls track (third pass) | T2-06 | proxy README: the insecure-TLS warning goes to the page's Logs |
| 310 | p3-build track (third pass) | T1-09 | make: the wasm bundle's remap reaches rustc whole from a path with a space |
| 311 | p3-build track (third pass) | T1-15 | make: a CARGO_BUILD_RUSTFLAGS reaches the wasm bundle again |
| 312 | p3-build track (third pass) | T1-12 | proxy: a comment with an empty line in it is blanked like any other |
| 313 | p3-build track (third pass) | T1-10 | proxy: the script lexer reads a `/` as ECMA-262's goal symbols do, or refuses |
| 314 | p3-build track (third pass) | T1-11 | proxy: the page lexer reads tags as HTML's tokenizer does, or refuses |
| 315 | p3-build track (third pass) | T1-13 | proxy: the page's policy hashes its blocks with the parser's line ends |
| 316 | p3-build track (third pass) | T2-02 | proxy: every gate strips wasm-bindgen's glue, and a refusal there says what to do |
| 317 | p3-build track (third pass) | T1-09 | tools: makefile_test reads the wasm target's --config without tomllib |
| 318 | p3-build track (third pass) | T1-14 | notices: the Rust standard library and the crates it vendors are listed |
| 319 | p3-build track (third pass) | T1-08 | docs: development.md points at build.rs's ASSETS rather than a copy of it |
| 320 | p3-docs track (third pass) | T1-26 | docs: the multi-monitor design's scope and desk fixes as they were made |
| 321 | p3-docs track (third pass) | T1-28 | docs: the browser multi-monitor design cites nothing the multi-monitor design dropped |
| 322 | p3-docs track (third pass) | R4-09, T2-03 | docs: the clipboard design quotes the marker's and Direction's words as the page has them |
| 323 | p3-docs track (third pass) | Q1-21, Q1-22, Q2-01 | docs: the clipboard design says what ends and what keeps the remote's newer copy |
| 324 | p3-page track (third pass) | T1-23 | page: a run of dots at a remote file name's end keeps its extension in sight |
| 325 | p3-page track (third pass) | R4-08, T1-24 | page: a remote file name is parted between whole characters and outside right-to-left text |
| 326 | p3-page track (third pass) | R4-04, T1-16 | page: another tab's changes to a session's connection wait for the session's end |
| 327 | p3-page track (third pass) | T1-17 | page: a connection id is never given again, and a deleted connection stops being the session's |
| 328 | p3-page track (third pass) | R1-35, T1-22 | page: Keys sends nothing while a redirect signs in again, and keeps Type text's words |
| 329 | p3-page track (third pass) | R2-19, T1-18 | page: the silence watch starts afresh at a redirected login's sign-in |
| 330 | p3-page track (third pass) | T1-21 | page: a video given up for software no longer speaks for the software decoder |
| 331 | p3-page track (third pass) | T2-01 | page: a decoder the browser reclaims keeps its hint, and the surface asks for a keyframe when it moves |
| 332 | p3-page track (third pass) | R2-12, T1-20 | test: the Opus path drops sound a held context cannot play (R2-12) |
| 333 | p3-page track (third pass) | R2-13, T1-19 | test: the page schedules each block of sound after the last and sheds a grown lead (R2-13) |
| 334 | p3-page track (third pass) | T2-05 | page: a page whose module cannot start says so on the card |
| 335 | p3-page track (third pass) | T3-01 | page: a wasm panic in Use all screens' windows phase says to reload |
| 336 | p3-page track (third pass) | Q2-02, T3-02 | test: the decoder fallback feeds again no more keyframes than core keeps surfaces |
| 337 | p3-page track (third pass) | T3-03 | page: disconnect's doc comment above disconnect again |
| 338 | p3-page track (third pass) | Q2-02, T3-04 | page: surfaceDecoders' comments name the bound's drop and the row it takes |
| 339 | p3-page track (third pass) | T3-05 | page: the Saved connections comment names the volume and Start muted |
| 340 | lead reviewer | Q1-21 | docs: the remote-copy object names its intent |
| 341 | lead reviewer | T1-03 | fuzz: the spki target reads an RSA key's public exponent too |
| 342 | lead reviewer | T2-05 | proxy README: a gateway's CSP stops the whole page, and the card says so |
