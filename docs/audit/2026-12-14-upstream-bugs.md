# Upstream bugs found by remo

These are faults and gaps in other projects that remo's work turned up. Each
entry holds what is needed to report it by hand: where to report, whether it is
already reported, and a report ready to paste.

- Nothing here has been filed, posted or sent by this document's author.
- Tracker searches were made on 2026-12-14:
  - GitLab API v4 (gitlab.gnome.org, gitlab.freedesktop.org)
  - GitHub search (FreeRDP, xrdp, xorgxrdp, librfxcodec, SolidCraft)
  - Bugzilla REST (bugzilla.mozilla.org, bugs.webkit.org, bugzilla.redhat.com)
  - Launchpad API
  - web search for Chromium
- Chromium's tracker (issues.chromium.org) has no public search API. The
  Chromium entries say what the web search found, and need a search by hand
  before filing.
- GNOME's GitLab hides issue comments from unauthenticated API reads (401), so
  for GNOME issues only the title, description and state were read.
- "Read from code" means the cause comes from reading source, not from a
  measurement. Each entry says which parts were measured.
- The machine the measurements ran on is testhost throughout.
  The lab guests (XRDP, GRD-SW, W10, W11, WS2016, WS2019, WS2025, lab-w11) are
  virtual machines.

remo's references point into the remo repository:

- `SC-nn` is an entry in `docs/audit/2026-11-16-server-compatibility.md`.
- `RC-8` is in `docs/audit/2026-11-21-release-check.md`.
- Other references are design documents under `docs/design/`.

## Where each project takes reports

| Project | Tracker | What its guide or template asks for |
|---|---|---|
| GNOME (GNOME Remote Desktop, Mutter, GNOME Shell, GDM, gnome-session) | gitlab.gnome.org/GNOME/<module>/-/issues | https://handbook.gnome.org/issues/reporting.html. Before filing: check it happens on one of the two newest stable releases or main, and search open and closed issues. In the report: a specific title, one problem per report, steps, expected and actual, how often, the version and distribution, and a stack trace for a crash. Feature requests: say why the feature matters. |
| FreeRDP | github.com/FreeRDP/FreeRDP/issues | Templates `bug_report.md`, `feature_request.md` and `backport.md`. A bug report has: Describe the bug, To Reproduce, Expected behavior, Screenshots, and Application details (version, command line, `/buildconfig`, the OS on each side, a `/log-level:TRACE` log if available). |
| PipeWire | gitlab.freedesktop.org/pipewire/pipewire/-/issues | Its template was not read. Give the PipeWire and WirePlumber versions, the distribution and logs. Backport requests are filed as issues: #5460 is a closed 1.6 backport request. |
| xrdp | github.com/neutrinolabs/xrdp/issues | Form `bug_report.yml`: xrdp version, `xrdp -v` output, OS and version, installation method, backend, desktop environment, environment, client, area(s), steps to reproduce, expected, actual, anything else. |
| xorgxrdp, librfxcodec | github.com/neutrinolabs/xorgxrdp/issues, github.com/neutrinolabs/librfxcodec/issues | No template: free form. |
| Chromium, Chrome, Edge's engine | https://issues.chromium.org/issues/new (crbug.com/new) | Chrome version, OS, steps, expected, actual, and a minimal test page. |
| Microsoft Edge only | Edge's own feedback: Settings, Help and feedback, Send feedback (Alt+Shift+I) | Free form, with a screenshot. |
| WebKit | bugs.webkit.org (component UI Events) | Steps, expected, actual, and the WebKit or Safari version. |
| Firefox | bugzilla.mozilla.org (Core :: DOM: Service Workers) | Steps, actual, expected, Firefox version, and a test case. |
| Microsoft Open Specifications (MS-* documents) | dochelp@microsoft.com, or Microsoft Q&A tag "Windows Open Specifications" (learn.microsoft.com/en-us/answers/tags/319/windows-open-specs) | Name the document, its version or date, the section, the text, and what the wire shows. |
| Windows behaviour | Feedback Hub on Windows 10 and 11. For a server, ask through the Open Specifications channel when the behaviour is a protocol question. | Free form. |
| Ubuntu | https://bugs.launchpad.net/ubuntu/+source/<package>/+filebug, or `ubuntu-bug <package>` on the machine | For a stable-release update (SRU), the SRU template: Impact, Test Plan, Where problems could occur. |
| Fedora | https://bugzilla.redhat.com, product Fedora, component = package | Version, steps, actual, expected. |
| SolidCraft | github.com/tangency-labs/solidcraft/issues | Form: What happened, Steps to reproduce, SolidCraft version and OS, Screenshots or recording. |

The guides of GNOME, FreeRDP, xrdp and SolidCraft were read. The other rows
are ordinary practice for those trackers, not read from a guide.

## All entries

Status words:

- **To file:** nothing found upstream.
- **Filed:** a report exists (link given). The entry has a comment to add, if
  any.
- **Fixed upstream:** the fix exists upstream, but not where it is needed.
- **Feature request:** by design upstream, worth asking for.
- **Needs investigation:** not ready to file. The entry says what is missing.

| # | Project | Summary | Status | remo reference |
|---|---|---|---|---|
| UP-01 | FreeRDP | 3.34.2's channel PDU tracker discards every fragmented static channel message (server side), killing cliprdr | Filed #14538; fixed on master by revert ad1dbac0, not yet released | none in the repository (testhost has held FreeRDP at 3.34.1 since 2026-12-09) |
| UP-02 | FreeRDP | Client Core Data without the optional tail logs a warning and a 14-line backtrace every connection | To file (low) | `docs/design/2026-10-30-client-core-data-tail.md` |
| UP-03 | FreeRDP | `WTSVirtualChannelOpen` compares channel names case-sensitively, by prefix | To file (low, read from code) | `docs/design/2026-09-28-clipboard.md` |
| UP-04 | FreeRDP | Progressive Reduce-Extrapolate: the first-level corner is clamped to 16 bits, so a whole corner is lost | To file (low) | SC-31 |
| UP-05 | GNOME Remote Desktop | Microphone source gives silence for a whole recording (suspend-on-idle race) | To file (draft ready) | SC-39 |
| UP-06 | GNOME Remote Desktop | Unicode keyboard events: `<` and `>` typed as `z` and `x`; surrogate pairs dropped | To file (#381 related) | `docs/design/2026-10-20-phone-step-3.md` |
| UP-07 | GNOME Remote Desktop | NVENC stream declares a non-square sample aspect ratio | To file | `docs/testing/test-server.md` |
| UP-08 | GNOME Remote Desktop | Large Pointer updates sent whatever the client advertised | To file (low) | BUG-051 |
| UP-09 | GNOME Remote Desktop | Clipboard text beyond ASCII arrives as `\uXXXX` with WinPR 3.32.2 or later | Filed #389, #395; MR !455 open | SC-24 |
| UP-10 | GNOME Remote Desktop | 4 s deadline for a Format Data Response drops large or slow pastes | Feature request | SC-35 |
| UP-11 | GNOME Remote Desktop | Uncapped H.264 and a frame window that grows with its own backlog crowd out sound | Feature request | `docs/design/2026-12-11-a-paste-that-cuts-the-sound.md` |
| UP-12 | GNOME Remote Desktop | Forced 256-sample quantum plus no real-time priority in remote sessions gives holes in sound | Filed #373; MR !437 open | RC-8 |
| UP-13 | GNOME Remote Desktop | `disable-animations` reaches applications as prefers-reduced-motion | Feature request (#124 closed as expected) | SC-38 |
| UP-14 | GNOME Remote Desktop | Documented `openssl` command makes a CA certificate with no subjectAltName | Feature request (docs, low) | `docs/design/2026-09-23-server-pinning.md` |
| UP-15 | PipeWire | Backport 52b23384 (suspend state sync) to 1.6 | To file (draft ready) | SC-39 |
| UP-16 | Mutter | X11 cursors not reloaded when the Xwayland scale changes | Filed #5239, MR !5498 open | SC-42 |
| UP-17 | Mutter | X11 cursor stops updating while screencasting | Filed #5188 | SC-43 |
| UP-18 | Mutter | X11 window X holds off screen takes no clicks after a stored negative position | Needs investigation | SC-44 |
| UP-19 | GNOME Shell | Screenshot D-Bus call segfaults GNOME Shell when the session has no monitor | To file | none in the repository (a crash on testhost, 2026-12-14) |
| UP-20 | GDM / gnome-session | Remote sign-in over a local session fails after Force Stop | Filed gdm#1103 (closed), gnome-session !186 open, LP #2169088 | none in the repository |
| UP-21 | xrdp | A dead `thinclient_drives` FUSE mount outlives its session; every later chansrv drops pasted files | To file | SC-17 |
| UP-22 | xrdp | chansrv ends and the session lives on without clipboard or sound | Needs investigation | SC-11 |
| UP-23 | xrdp | CF_DIBV5 announced but failed; images only as image/bmp | Filed #3937 (PR #3864 for part) | SC-28, SC-29 |
| UP-24 | xrdp | Sign-in window DPI ignores desktopScaleFactor | Feature request | SC-12 |
| UP-25 | xrdp | Display control resize dropped at the sign-in window | Feature request (low) | SC-13 |
| UP-26 | xrdp | Waves sent after a Close PDU with no new Server Audio Formats | To file (low, details thin) | `CLAUDE.md` (rdpsnd) |
| UP-27 | xorgxrdp | Pointer bounded to width - 2: the last column and row cannot be clicked | To file (low) | SC-21 |
| UP-28 | xorgxrdp | No pointer shape sent to a new connection | To file (read from code) | SC-16 |
| UP-29 | librfxcodec | Reduce-Extrapolate encoder wraps the corner coefficient at 16 bits | To file | SC-31 |
| UP-30 | Chromium | `VideoFrame.copyTo` with an odd rect offset on a 4:2:0 frame copies from the even corner, no TypeError | To file (search by hand first) | SC-20 |
| UP-31 | Chromium | `VideoDecoder` ignores a configured `colorSpace` for a full-range H.264 stream with no colour description | To file (search by hand first) | SC-19 |
| UP-32 | Chromium | Windows: a VideoFrame with a non-square display size is resampled twice when drawn | Needs investigation | `docs/testing/test-server.md` |
| UP-33 | Chromium | Windows: in a Document Picture-in-Picture window, the viewport scrollbar's hit area is offset | Needs investigation | `docs/design/2026-10-29-one-log.md` |
| UP-34 | Chromium | macOS: H.264 under prefer-hardware gives no output and no error | Needs investigation | `docs/design/2026-10-30-decoder-setting.md` |
| UP-35 | Edge (or Chromium) | A full-screen window at 150 % is sized in whole CSS pixels, one row past the screen | Needs investigation | SC-26 |
| UP-36 | WebKit, Chromium | macOS ISO keyboards: `Backquote` and `IntlBackslash` swapped | Filed: WebKit 244202 (NEW); crbug 600607, 1296783 (states not checked) | `docs/design/2026-11-05-mac-iso-keys.md` |
| UP-37 | Firefox | Service worker stopped mid-download; the truncated download is finished as complete | Possibly filed as bug 2033956 (UNCONFIRMED) | `docs/design/2026-10-24-large-files-stream-to-disk.md` |
| UP-38 | Microsoft (MS-RDPBCGR) | fpInputHeader and eventHeader diagrams drawn least significant bit first | To file (spec feedback) | `remo-core/src/protocol/pdu/fastpath_input.rs` |
| UP-39 | Microsoft (MS-RDPBCGR, Windows) | Round trip measured only for clients that send Client Multitransport Channel Data; first result and averageRTT misleading | To file (spec feedback) | SC-18 |
| UP-40 | Microsoft (MS-RDPEA, Windows) | Windows sets up sound only for a client that also opens rdpdr | To file (spec feedback) | SC-19 |
| UP-41 | Microsoft (Windows) | Input sent within about 170 ms of a Display Control resize is dropped | To file (low) | SC-40 |
| UP-42 | Microsoft (Windows) | Format List answered before the session clipboard has taken the offer | To file (low) | SC-23 |
| UP-43 | Ubuntu | GNOME Remote Desktop 46.3 starts before GDM and never hands over; fixed upstream in 50.0 | To file (SRU request) | SC-2 |
| UP-44 | Ubuntu | GNOME Remote Desktop 46.3 ignores a requested scale, then reads presses at twice their place | Needs investigation | SC-41 |
| UP-45 | Fedora | `freerdp` 3.34.2-1.fc45 carries UP-01; ask for the revert | To file | testhost's FreeRDP hold |
| UP-46 | Fedora | nodejs segfaults at `Intl.Segmenter` without nodejs-full-i18n | Filed RHBZ 2548696 (and older ones) | `tools/ci/Containerfile` |
| UP-47 | SolidCraft | On X11, a stored window position is restored unchecked, off screen | Needs investigation | SC-44 |
| UP-48 | GNOME Remote Desktop | The system daemon aborts in `on_connection_timed_out` when a routed connection (a rejoin) is not taken over within 30 s | To file (draft ready) | SC-45 |

The appendix lists what was looked at and not proposed.

---

## FreeRDP

### UP-01. 3.34.2 server: every fragmented static channel message is discarded

- **Where:** github.com/FreeRDP/FreeRDP/issues
- **Already reported:** yes.
  - https://github.com/FreeRDP/FreeRDP/issues/14538, "3.34.2: fragmented PDU
    checks reject every multi-chunk server channel PDU and stop cliprdr". It
    was filed by a KRdp user and closed on 2026-12-10 (milestone 3.35.0).
  - Fixed on master by [ad1dbac0](https://github.com/FreeRDP/FreeRDP/commit/ad1dbac0a175c85d9158c8322167ce84369500e2), "Revert
    "[utils,pdu-tracker] add fragmented PDU checks"" (2026-12-10). It changes
    `libfreerdp/utils/channel_pdu_tracker.c` only.
  - The newest release is still 3.34.2 (2026-12-07), so no release has the fix.
- **Status:** fixed upstream, not released. Nothing to file at FreeRDP. The
  distribution side is UP-45.
- **Optional comment** on #14538, if wanted. The issue is closed, so this is only
  a data point:

> Same with GNOME Remote Desktop 51.0 on Fedora 45 (freerdp-libs 3.34.2-1.fc45):
> the first client cliprdr message over 1600 bytes logs `totalLength 1600 changed
> to 974 midway, discarding`, then `cliprdr_server_thread: CheckEventHandle
> failed with error 13`, and the clipboard is dead for the rest of the
> connection. GNOME Remote Desktop then logs "Client did not send format data
> response (Timeout reached)". Holding freerdp-libs and libwinpr at 3.34.1
> mends it. Fedora's 3.34.2 package has no patch, so a 3.34.3 with ad1dbac0
> would help distributions.

- **What remo's analysis adds** (from the draft the maintainer saved):
  - The tracker's only producer is `WTSProcessChannelData`
    (`libfreerdp/core/server.c`, the CHANNEL_OPTION_SHOW_PROTOCOL branch). It
    makes a header for each piece with the piece's own size:
    `const CHANNEL_PDU_HEADER header = { .length = payloadLen, .flags = newFlags };`
  - On the wire, `length` is the whole message's length in every chunk
    (MS-RDPBCGR 2.2.6.1.1). So the check compared made-up per-piece lengths.
  - The rail and rdpdr servers read through the same tracker.
- **Workaround in use:** on testhost, freerdp-libs and libwinpr are held at
  `2:3.34.1-1.fc45` by a dnf versionlock since 2026-12-09.

### UP-02. Client Core Data without the optional tail: a warning and a 14-line backtrace each connection

- **Where:** github.com/FreeRDP/FreeRDP/issues (template `bug_report.md`).
- **Already reported:** not found. Searched "desktopPhysicalWidth" and "physical
  width invalid". The code is unchanged in 3.34.2 (`gcc.c` lines 1300 to 1342).
- **Status:** to file. Low priority: cosmetic, but it floods server journals.
- **Report:**

> **Title:** Server logs a warning with a backtrace for every client whose Client Core Data omits the optional fields
>
> **Versions:** FreeRDP 3.32.2 (Fedora 45, freerdp-libs-3.32.2-1.fc45) with
> GNOME Remote Desktop 51.0. The same code is in 3.34.2.
>
> **Describe the bug:** `gcc_read_client_core_data` reads the optional fields of
> TS_UD_CS_CORE (MS-RDPBCGR 2.2.1.3.2) in a `do { } while (0)`. Each field is
> behind `Stream_CheckAndLogRequiredLengthWLog`. A client that ends the block
> after `serverSelectedProtocol`, which the specification allows, gets this at
> every connection:
>
> ```
> [WARN][com.freerdp.core] - [Stream_CheckAndLogRequiredLengthWLogExVa]:
>   [gcc_read_client_core_data(./libfreerdp/core/gcc.c:1308)]
>   invalid length, got 0, require at least 4 [element size=1]
> ```
>
> It is followed by 14 `winpr_log_backtrace_ex` lines. The connection is not
> affected: the function breaks out of the block and returns TRUE.
>
> On one GNOME Remote Desktop host this was the most frequent FreeRDP warning:
> 291 times in a day, once per connection, about 4400 journal lines a day with
> the backtraces.
>
> **To Reproduce:** connect to any FreeRDP-based server with a client whose
> Client Core Data stops after `serverSelectedProtocol`. FreeRDP's own client
> and mstsc always write all five optional fields, which is why it is not seen
> with them.
>
> **Expected behavior:** the optional fields that are absent are read as absent,
> with no warning. At most there is a debug line.
>
> **Suggested fix:** check `Stream_GetRemainingLength(s)` before each optional
> field and break without logging. Keep the logging checks for the mandatory
> fields.

- **Workaround in remo:** core always sends the five optional fields (zeros when
  there is no scale). See `docs/design/2026-10-30-client-core-data-tail.md`.

### UP-03. `WTSVirtualChannelOpen` matches a static channel name case-sensitively, by prefix

- **Where:** github.com/FreeRDP/FreeRDP/issues
- **Already reported:** not found. Searched "channel name case sensitive" and
  "CLIPRDR uppercase channel".
- **Status:** to file (low). Read from code. remo never sent an upper-case name,
  so nothing was measured.
- **Report:**

> **Title:** Server: WTSVirtualChannelOpen compares static channel names case-sensitively, unlike wts_get_joined_channel_by_name
>
> **Version:** 3.34.2, `libfreerdp/core/server.c`.
>
> **Describe the bug:** `wts_get_joined_channel_by_name` (line 805) finds a
> joined channel with `_strnicmp(mchannel->Name, channel_name, CHANNEL_NAME_LEN + 1)`.
> `WTSVirtualChannelOpen` (line 1571) uses
> `strncmp(mchannel->Name, pVirtualName, length)`, where `length` is
> `strnlen(pVirtualName)`. That compare is case-sensitive, and it also matches a
> client channel whose name merely starts with the requested one.
>
> MS-RDPECLIP 2.1 names the channel `CLIPRDR`, and Windows clients send names in
> various cases. A client that sends `CLIPRDR` would not get GNOME Remote Desktop's
> or KRdp's clipboard. A server opening `rdpsnd` would also open a client channel
> named, for example, `rdpsnd2`.
>
> **Expected behavior:** both lookups compare the same way: case-insensitively,
> and the whole name.
>
> **Suggested fix:** use `_strnicmp(mchannel->Name, pVirtualName, CHANNEL_NAME_LEN + 1)`
> in `WTSVirtualChannelOpen`, as `wts_get_joined_channel_by_name` does.

- **Workaround in remo:** it names `cliprdr`, `rdpsnd`, `rdpdr` and `drdynvc`
  in lower case (`remo-core/src/client/login.rs`).

### UP-04. Progressive Reduce-Extrapolate: the first-level corner coefficient is clamped to 16 bits

- **Where:** github.com/FreeRDP/FreeRDP/issues (feature request or bug).
- **Already reported:** not found. Searched "clampi16 progressive" and "reduce
  extrapolate".
- **Status:** to file (low).
  - It matters only for an encoder that computes the corner whole.
  - xrdp's encoder wraps it (UP-29).
  - Whether Microsoft's encoder keeps it whole is not known.
- **Report:**

> **Title:** Progressive codec: with RFX_DWT_REDUCE_EXTRAPOLATE, the first level's corner low-band coefficient can exceed 16 bits and is clamped
>
> **Version:** 3.33.1 (`libfreerdp/codec/progressive.c`). Unchanged since.
>
> **Describe the bug:** under the Reduce-Extrapolate transform (MS-RDPEGFX
> 2.2.4.2.1.5 and 3.2.8.1.2.2), each line's 65th sample is extrapolated from the
> last two samples. The specification says: "It is possible for the extrapolated
> 65th coefficient to lie outside of the normal pixel range".
>
> Where both dimensions' extrapolated samples meet, the first level's low band
> holds:
>
> `4 x(63,63) - 2 x(62,63) - 2 x(63,62) + x(62,62)`
>
> That value is up to nine times the largest sample. Every other value of the
> transform stays within 6.6 times it.
>
> Samples are held at 32 times a pixel's level (-4096 to 4064). So a dark corner
> pixel among light neighbours gives about -36736, which does not fit an INT16.
> The decoder keeps the level in INT16 and clamps the sum (`clampi16`). The
> reconstructed corner pixel then comes out light where it should be dark.
>
> **To Reproduce:** encode a 64 x 64 tile with the specification's forward
> transform at full range, with black at (63,63), white at (62,63) and (63,62),
> and black at (62,62). Decode it with progressive.c. The last pixel of the last
> row is wrong.
>
> **Expected behavior:** the tile decodes as encoded. Only the last three samples
> of the last column depend on this value.
>
> **Suggested fix:** carry each level's last low-band coefficient to the next
> level in 32 bits, and halve it there. Every other value can stay in 16 bits.
> remo's implementation of this, and a patch to progressive.c that does the
> same, are available on request. The patch is about 40 lines and adds
> `remo_corner_whole`, called after each `progressive_rfx_dwt_2d_decode_block`
> in `rfx_dwt_2d_extrapolate_decode`.

- **remo uses:** its own decoder (`inverse_extrapolated`,
  `remo-core/src/protocol/rdpgfx/progressive/dwt.rs`). Its FreeRDP oracle is
  Fedora's FreeRDP rebuilt with `tools/freerdp/remo-sc31.patch`.
- **Before filing:** the patch is remo's code, under remo's licence. The
  maintainer decides whether to offer it.

---

## GNOME Remote Desktop

### UP-05. Microphone: "Remoteaudio Source" gives silence for a whole recording

- **Where:** gitlab.gnome.org/GNOME/gnome-remote-desktop/-/issues
- **Already reported:** not found.
  - Searched: audio_input, AUDIO_INPUT, "error get output format",
    microphone, Remoteaudio Source, suspend-on-idle, "audio input silence".
  - #327, "RDP microphone source created but never receives audio frames on
    Ubuntu 26 Wayland session", is closed and is a different symptom.
    https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/work_items/327
  - The property is still on main: `PW_KEY_NODE_SUSPEND_ON_IDLE, "true"` in
    `src/grd-rdp-dvc-audio-input.c`, line 917.
- **Status:** to file. The PipeWire half is UP-15.
- **Report** (the maintainer's draft of 2026-12-04, unchanged; fill in the
  versions current at filing):

> **Title:** RDP microphone: "Remoteaudio Source" gives silence for a whole recording when the recording application pauses and resumes its stream within milliseconds of starting it
>
> **Versions**
>
> - GNOME Remote Desktop 51.0 (Fedora 45, 51.0-2.fc45); `src/grd-rdp-dvc-audio-input.c` is byte for byte the same on master today
> - PipeWire 1.6.11 (Fedora 45, 1.6.11-1.fc45; the code in question is the same in 1.6.12 and at the head of the 1.6 branch), WirePlumber 0.5.19
> - Firefox 160.0 as the recording application, through pipewire-pulse
> - remote login (system daemon, GDM, handover daemon), an RDP client that redirects a microphone
>
> **What happens**
>
> An application records from "Remoteaudio Source" and gets nothing but zeros for as long as it records, while the RDP client is sending sound: AUDIO_INPUT is opened, the Open Reply is S_OK, and Data PDUs keep arriving (about 100 a second). Nothing in GNOME Remote Desktop's log tells such a recording from one that works.
>
> While the source is in that state, a second recorder that connects to it makes PipeWire fail the new link with `error get output format: No such file or directory`; the stream goes to the error state and GNOME Remote Desktop tears the audio input down, so the microphone is gone for the rest of the connection:
>
> ```
> [RDP.AUDIO_INPUT] PipeWire stream state changed from streaming to error
> [RDP.AUDIO_INPUT] PipeWire stream error: error get output format: No such file or directory
> [RDP.AUDIO_INPUT] PipeWire core error: id: 2, seq: 73, res: -32, error get output format: No such file or directory
> [RDP.AUDIO_INPUT] Tearing down channel
> ```
>
> **How often**
>
> On a virtual machine with 4 processors and nothing else running: 4 of 33 recordings silent when Firefox starts one every few seconds, and in 1 of 3 such sessions the microphone was then lost for the connection. The first recording after sign-in, with Firefox just started: 7 of 15. With `PIPEWIRE_DEBUG` at level 4 for pw.node, pw.port, pw.link and mod.client-node in the daemon and in GNOME Remote Desktop, which slows both: 7 of 7, and the microphone lost at the eighth.
>
> **Steps**
>
> 1. Connect with an RDP client that redirects a microphone and sends a tone.
> 2. In Firefox on the remote desktop run, in a page that may use the microphone:
>
> ```js
> const quiet = { echoCancellation: false, noiseSuppression: false, autoGainControl: false };
> const first = await navigator.mediaDevices.getUserMedia({ audio: quiet });           // whatever the default is
> const remote = (await navigator.mediaDevices.enumerateDevices()).find((d) => d.kind === 'audioinput' && /remoteaudio/i.test(d.label));
> first.getTracks().forEach((t) => t.stop());
> const stream = await navigator.mediaDevices.getUserMedia({ audio: { ...quiet, deviceId: { exact: remote.deviceId } } });
> const ctx = new AudioContext();
> const analyser = ctx.createAnalyser();
> const mute = ctx.createGain(); mute.gain.value = 0;
> ctx.createMediaStreamSource(stream).connect(analyser).connect(mute).connect(ctx.destination);
> // read analyser.getFloatTimeDomainData() for two seconds, then stop the tracks and close the context
> ```
>
> (What was run; whether the first open is needed was not measured. In the traced start Firefox made one capture stream on the source, deactivated it 6 ms after its links went active and activated it again 7 ms later.)
>
> 3. Repeat every few seconds. Some recordings are all zeros.
>
> **Cause, traced with PIPEWIRE_DEBUG on both the daemon and GNOME Remote Desktop**
>
> Firefox deactivates and activates its capture stream again a few milliseconds after it starts it. Times below are from one silent start; P is the PipeWire daemon, G GNOME Remote Desktop's handover daemon.
>
> ```
> 54.8156 P  pw_impl_node_set_state: set state (suspended) suspended -> running      # links 53 -> 70 negotiated, ports paused
> 54.8157 P  impl_node_send_command: send command Start                             # asynchronous; info.state stays suspended
> 54.8214 P  pw_impl_node_set_active: (Firefox's capture node) deactivate
> 54.8230 P  pw_impl_node_set_state: set state (suspended) running -> suspended     # context.c ensure_state(), from the stale info.state
>            suspend_node() returns at once (info.state <= SUSPENDED): no Suspend, the ports keep their format
> 54.8232 P  cancel state from suspended to running to suspended; idle_node()
> 54.8238 P  impl_node_send_command: send command Pause
> 54.8284 P  pw_impl_node_set_active: (Firefox's capture node) activate
> 54.8287 P  pw_impl_node_set_state: set state (suspended) idle -> running
> 54.8288 P  link (53.0.0 -> 70.0.0) paused -> active (paused-paused)               # no negotiation: the ports never left paused
> 54.8289 P  impl_node_send_command: send command Start
> 54.8418 G  client_node_command: got command Pause
> 54.8423 G  node_update_state: (grd_remote_audio_source) running -> idle
> 54.8425 G  pw_impl_node_set_state: set state (idle) idle -> suspended             # node.suspend-on-idle, on the client's own node
> 54.8449 G  pw_impl_port_set_param: set param Format (nil)   [port 1.0]            # the client clears its ports' formats
> 54.8457 G  pw_impl_port_set_param: set param Format (nil)   [port 1.1]
> 54.8467 G  node_update_state: (grd_remote_audio_source) idle -> suspended
> 54.8493 G  client_node_command: got command Start
> 54.8528 G  [RDP.AUDIO_INPUT] PipeWire stream state changed from paused to streaming
> 54.8532 P  update_info: param Format 00000006:00000004  [both ports]              # the server hears the formats are gone; its ports stay paused
> 54.8539 P  node_update_state: (grd_remote_audio_source) idle -> running
> 55.1295 G  [RDP.AUDIO_INPUT] Trying to open DVC
> ```
>
> With 52b23384 in the daemon the first way in is closed, and a second one is left: a Pause that is followed by a Start before the server has completed the idle state. The server cancels its pending idle, so its own suspend-on-idle never runs and its ports stay `paused`; the client takes the Pause, goes idle and suspends itself as above; the Start finds it with no format on its ports:
>
> ```
> 45.9295 P  pw_impl_node_set_state: set state (running) running -> idle
> 45.9296 P  impl_node_send_command: send command Pause
> 45.9355 P  pw_impl_node_set_state: set state (running) idle -> running
> 45.9356 P  impl_node_send_command: send command Start
> 46.0239 G  client_node_command: got command Pause
> 46.0288 G  pw_impl_node_set_state: set state (idle) idle -> suspended
> 46.0548 G  pw_impl_port_update_state: state paused -> configure   [port 1.0, then 1.1]
> 46.0568 G  client_node_command: got command Start
> 46.0663 G  [RDP.AUDIO_INPUT] PipeWire stream state changed from paused to streaming
> ```
>
> So the source runs with no format on its two output ports and its converter emits nothing.
>
> - The server's half is PipeWire's, and fixed on its master: commit 52b23384, "impl-node: correctly synchronize suspend state with remote node" (2026-03-23, fixes pipewire#5026). It is not in any 1.6.x release up to 1.6.12.
> - The client's half is the property this stream is created with, `PW_KEY_NODE_SUSPEND_ON_IDLE, "true"` (`set_up_audio_source`): it is what makes the client's own node suspend itself at a Pause.
>
> **What makes it go away here**
>
> - A stream rule in `client.conf.d` that sets `node.suspend-on-idle = false` for `node.name = "grd_remote_audio_source"`: 0 of 48 without the logging, 0 of 12 with it.
> - The daemon on a libpipewire 1.6.11 built with 52b23384 (the same build without it behaved as Fedora's): 2 of 20 with the logging, the microphone never lost. The two left are the second order of events above.
>
> **Suggestion**
>
> Not setting `node.suspend-on-idle` on this stream. The DVC is closed on `PW_STREAM_STATE_PAUSED` as before, which a Pause alone gives, and the session manager still suspends an idle node after its timeout. Or requiring a PipeWire that has 52b23384.

- **Optional attachment:** the pw-cat reproduction, section 3 of the maintainer's draft of 2026-12-04,
  kept outside the repository. It uses PipeWire's own tools, with
  no GNOME Remote Desktop, RDP or browser. Results: 8 of 81 silent with the
  property, 0 of 45 without it. It needs `tone.py` and `corkflap.py` attached.
- **Workaround in use:** on testhost and the lab's GNOME guest,
  `/etc/pipewire/client.conf.d/50-remo-grd-microphone.conf` contains:
  `stream.rules = [ { matches = [ { node.name = "grd_remote_audio_source" } ] actions = { update-props = { node.suspend-on-idle = false } } } ]`

### UP-06. Unicode keyboard events: `<` and `>` typed as `z` and `x`; surrogate pairs dropped

- **Where:** gitlab.gnome.org/GNOME/gnome-remote-desktop/-/issues
- **Already reported:** partly.
  - #381, "RDP: Unicode keyboard events for characters absent from the keymap
    (CJK, emoji) are dropped", is open. It covers characters that are not on
    the layout.
    https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/work_items/381
  - Neither the wrong-key bug nor the surrogate cause was found. Searched:
    unicode, keysym, emoji, dead key.
- **Status:** to file as a new issue that references #381. Alternatively, the
  surrogate part could be a comment on #381.
- **Report:**

> **Title:** RDP Unicode keyboard events: a keysym found only at level 4 is typed without its modifiers (`<` and `>` give `z` and `x` on Swedish and other `latin`-based layouts)
>
> **Affected version:** GNOME Remote Desktop 51.0 (Fedora 45). `pick_keycode_for_keysym_in_current_group` and `apply_level_modifiers` in `src/grd-session.c` are identical on main (checked 2026-12-14).
>
> **Bug summary:** with the Swedish layout (`se`), a TS_FP_UNICODE_KEYBOARD_EVENT for U+003C `<` types `z`, and U+003E `>` types `x`. Measured at the GDM greeter's "Not listed?" field through a remote-login connection, reading the text back over the clipboard. `abcXYZ019`, `åäöÅÄÖ`, `€ß`, `ł` and most ASCII punctuation are typed correctly.
>
> **Cause (read from code):**
> 1. `pick_keycode_for_keysym_in_current_group` returns the first keycode, in keycode order, that has the keysym at any level.
> 2. The `se` layout includes `latin(type2)`, which inherits `latin`. There, `<AB01>` is `[ z, Z, guillemotleft, less ]` and `<AB02>` is `[ x, X, guillemotright, greater ]`. AB01 and AB02 (keycodes 52 and 53) come before `<LSGT>` (94), where `less` and `greater` are at levels 1 and 2.
> 3. So the key found is `z` at level index 3. `apply_level_modifiers` handles only levels 0 to 2: it logs "Unhandled level: 3" and presses the key bare.
>
> **Expected:** `<` and `>`.
>
> **Suggested fix:**
> - Prefer the match with the lowest level over all keycodes. A level that `apply_level_modifiers` cannot produce should not be chosen when another key has the keysym at a lower level.
> - When the only match is at a level it cannot produce, fail as for a missing keysym, rather than typing another character.
>
> **Second problem, same entry point:** a character outside the Basic Multilingual Plane, sent as two Unicode keyboard events (a UTF-16 surrogate pair, MS-RDPBCGR 2.2.8.1.2.2.2), is dropped. `rdp_input_unicode_keyboard_event` in `src/grd-session-rdp.c` converts each 16-bit unit on its own with `g_utf16_to_ucs4 (&code_utf16, 1, ...)`, which fails for a lone surrogate, and returns. Measured: 😀 (U+1F600) gives nothing. Pairing a high surrogate with the following low surrogate would make the code point reach the keysym path. That path then hits #381 for emoji, but it would work for any supplementary character the layout has.
>
> **Also seen, for completeness:** characters behind a dead key on the layout (`~`, `` ` ``, `^`, `é` on `se`) are not typed. This is presumably the same limitation as #381.

- **Workaround in remo:** it sends `<` and `>` as scancode 0x56 (the key left of
  Z), with Shift for `>`, rather than as Unicode events
  (`docs/design/2026-10-20-phone-step-3.md`).

### UP-07. NVENC H.264 stream declares a non-square sample aspect ratio

- **Where:** gitlab.gnome.org/GNOME/gnome-remote-desktop/-/issues
- **Already reported:** not found.
  - Searched "aspect" and "aspect ratio". #106 (an iOS client stretching the
    picture) is a different problem.
  - #336 (VUI range signalling) is closed. 51.0 now sets
    `videoFullRangeFlag` and a colour description.
- **Status:** to file.
- **Report:**

> **Title:** NVENC AVC420: SPS declares a non-square sample aspect ratio (darWidth/darHeight set to the surface size while encoding the aligned size)
>
> **Affected version:** GNOME Remote Desktop 51.0 (Fedora 45), NVIDIA path (`src/grd-hwaccel-nvidia.c`).
>
> **Bug summary:**
> - `grd_hwaccel_nvidia_create_nvenc_session` encodes the surface aligned to 16 x 64 (`encodeWidth` and `encodeHeight` = `aligned_width` and `aligned_height`). It sets `darWidth = surface_width` and `darHeight = surface_height` (lines 431 to 434).
> - NVENC then writes a VUI sample aspect ratio that makes the aligned picture display at the surface's aspect: (visible width x aligned height) / (visible height x aligned width).
> - Examples: 1.04 at 1280 x 800 (a 1280-wide surface gives a VideoFrame `displayWidth` of 1331), and 1.0031 at 2486 x 1398.
>
> **What happens:** a client that honours the SAR draws every picture stretched. RDPGFX places the visible part by the surface size, not by the SAR (MS-RDPEGFX 2.2.4.4). Chrome on Windows draws a WebCodecs VideoFrame through its display size, stretching and then shrinking each picture: a one-pixel vertical line kept 8 % of its contrast (measured on a test pattern). Clients that ignore the SAR are unaffected.
>
> **Expected:** a sample aspect ratio of 1:1 (or none), since the pixels are square. The client crops to the surface by RDPGFX, and could also crop by SPS frame cropping.
>
> **Suggested fix:** set `darWidth = aligned_width` and `darHeight = aligned_height`. Optionally also signal the crop with `frame_cropping` (NVENC crops when the input size is not aligned).

- **Workaround in remo:** each frame is re-wrapped with
  `new VideoFrame(frame, { displayWidth, displayHeight })` at the visible size
  (CLAUDE.md, Browser page, "Every decoded picture is drawn with square pixels").

### UP-08. Large Pointer updates sent whatever the client advertised

- **Where:** gitlab.gnome.org/GNOME/gnome-remote-desktop/-/issues
- **Already reported:** not found. Searched "large pointer" and "pointer 96".
  - Related: #388, "RDP: Windows App on macOS only shows the default cursor",
    open. It is about the missing AND mask in the same function.
    https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/work_items/388
- **Status:** to file (low). Read from code (`src/grd-rdp-cursor-renderer.c`,
  51.0, lines 266 to 298). remo then advertised large pointers, so the impact
  on a client without them was not measured.
- **Report:**

> **Title:** RDP: cursors larger than 96 x 96 are sent as Large Pointer Updates even when the client did not advertise the Large Pointer Capability Set
>
> **Affected version:** GNOME Remote Desktop 51.0 (`submit_cursor_fastpath`, `src/grd-rdp-cursor-renderer.c`).
>
> **Bug summary:** a cursor over 96 x 96 goes out as `PointerLarge` (MS-RDPBCGR 2.2.9.1.2.1.11). Nothing checks the client's `TS_LARGE_POINTER_CAPABILITYSET` (2.2.7.2.7, `LARGE_POINTER_FLAG_96x96` and `LARGE_POINTER_FLAG_384x384`). The large pointer update exists for clients that advertised it. A client without it cannot parse the fast-path update type 0x0C, and may drop the cursor or the connection. Cursors over 384 pixels already fall back to the default system pointer (line 369), so the same fallback, or a scaled-down `PointerNew`, could serve clients without the capability.
>
> **Expected:** without the capability, cursors over 96 x 96 are scaled down to 96 or replaced by a system pointer. Never send a 0x0C update.

### UP-09. Clipboard text beyond ASCII arrives as `\uXXXX` with WinPR 3.32.2 or later (SC-24)

- **Where:** gitlab.gnome.org/GNOME/gnome-remote-desktop/-/issues
- **Already reported:** yes, three times.
  - #389, "clipboard string conversion problems" (open), by a FreeRDP
    maintainer.
    https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/work_items/389
  - #395, "RDP clipboard: non-ASCII text is converted to \uXXXX escapes with
    FreeRDP/WinPR >= 3.32.2" (open).
    https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/work_items/395
  - MR !455, "clipboard-rdp: Use UTF-8 text format when converting with WinPR"
    (open, updated 2026-12-07).
    https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/merge_requests/455
  - FreeRDP #14112 was closed as GNOME Remote Desktop's bug.
    https://github.com/FreeRDP/FreeRDP/issues/14112
- **Status:** filed. An optional comment on #395 or !455 adds remo's versions:

> Also seen with GNOME Remote Desktop 46.3 (Ubuntu 24.04) and 51.0 (Fedora 45),
> with FreeRDP/WinPR 3.32.2 and later, from a browser-based client.
> `åäö ÅÄÖ ü ß € 漢字 🦀 éè ñ` offered as CF_UNICODETEXT arrived in the
> session's browser as `åäö …`, the emoji as its two UTF-16
> halves (`🦀`). GNOME's clipboard itself held the escaped text
> under `text/plain;charset=utf-8` and `UTF8_STRING`. Windows 10, 11, Server
> 2016, 2019 and 2025 and xrdp took the same offer whole. The other direction
> is unaffected.

- **Workaround in remo:** none possible on the client. The test suite's
  clipboard check fails on the GNOME guests for these texts until this is
  fixed, and its paste-while-sound check pastes ASCII there (`--paste-ascii`).

### UP-10. A Format Data Response that takes more than 4 s is dropped (SC-35)

- **Where:** gitlab.gnome.org/GNOME/gnome-remote-desktop/-/issues (feature
  request).
- **Already reported:** not found. Searched "format data response", "clipboard
  timeout", "clipboard large". Related but different:
  - #344, "Unresponsive RDP client blocks local clipboard" (open).
  - #341, "Clipboard file-contents transfer ... stalls forever at 0 bytes (no
    timeout)" (closed).
- **Status:** feature request.
  - MS-RDPECLIP sets no deadline for a Format Data Response, and gives a client
    no way to ask for more time.
  - `MAX_WAIT_TIME_MS` is 4000 on main (`src/grd-clipboard-rdp.c`, line 31).
- **Report:**

> **Title:** RDP clipboard: a text whose upload takes over 4 s is pasted as nothing (MAX_WAIT_TIME_MS counts from the request, not from the last data received)
>
> **Affected version:** GNOME Remote Desktop 51.0 (Fedora 45), FreeRDP 3.33/3.34. The same constant is on main.
>
> **Bug summary:** the server starts a 4000 ms timer at its CB_FORMAT_DATA_REQUEST (`MAX_WAIT_TIME_MS`, `src/grd-clipboard-rdp.c`). FreeRDP hands the response to GNOME Remote Desktop only once the last chunk has arrived. So a response that takes longer than 4 s to upload is dropped, although its data has been arriving the whole time. The server logs:
>
> `Possible protocol violation: Client did not send format data response (Timeout reached)`
>
> It asks once as the text is offered and again when the application pastes. Both requests die, and the client uploads the text twice.
>
> **Steps:**
> 1. Hold the client's upload to 10 Mbit/s.
> 2. Copy 2.5 MB of text on the client (5.2 MB as CF_UNICODETEXT, 4.2 s on the wire).
> 3. Paste it in the session.
>
> **Actual:** nothing is pasted, and the text crosses twice. At 20 Mbit/s (2.1 s) it is pasted whole.
>
> **Expected:** a paste that is still arriving completes. MS-RDPECLIP 2.2.5.2 sets no deadline.
>
> **Suggestion, any of:**
> - Restart the timer whenever channel data for cliprdr arrives (this would need FreeRDP to report partial progress).
> - Scale the deadline with the announced size.
> - Make the deadline much longer for a request an application is waiting on.

- **Workaround in remo:** documented as a GNOME Remote Desktop workaround
  (`docs/design/2026-11-24-a-text-that-arrives-late.md`). The last chunk of a
  late answer is kept back until the application's own request comes, then sent
  at once.

### UP-11. Uncapped H.264 and a frame window that grows with its own backlog crowd out sound

- **Where:** gitlab.gnome.org/GNOME/gnome-remote-desktop/-/issues (feature
  request).
- **Already reported:** not found.
  - Searched: bitrate, latency, frame controller, acknowledge, audio delay,
    audio lag.
  - Related only: #385 (AVC444 artifacts on high latency), #398 (VAAPI AVC444v2
    bandwidth), #399 (audio drops with high client playback latency, closed
    2026-12-14).
  - MR !396, "rdp: Add configurable max-framerate setting", was closed.
- **Status:** feature request.
- **Report:**

> **Title:** RDP: a burst of large H.264 pictures delays audio by up to a second; the frame window grows with the round trip its own pictures lengthen
>
> **Affected version:** GNOME Remote Desktop 51.0 (Fedora 45), NVIDIA encoder. The same code is on main.
>
> **Bug summary:**
> - A paste that makes a terminal scroll changes most of the window. Each picture is 100 to 300 KiB.
> - NVENC runs VBR with no bitrate bound: `averageBitRate = 0`, `maxBitRate = 0`, `targetQuality = 22` (`src/grd-hwaccel-nvidia.c`, lines 412 to 416). Nothing configures it.
> - The frame controller lets `MAX (2, MIN (rtt * refresh_rate + 2, refresh_rate))` frames go unacknowledged (`src/grd-rdp-gfx-frame-controller.c`, lines 110 to 128). `rtt` is a 500 ms mean of the server's own RTT measurements, which travel in the same stream behind the pictures (`grd-rdp-network-autodetection.c`, lines 536 to 565). So the window opens wider as its own pictures queue: 4 frames at 44 ms, 7 at 86 ms, and so on.
> - All channels share one ordered TCP stream (multitransport is off, `grd-session-rdp.c:1693`), so the sound waits behind the pictures.
>
> **Measured, through a tunnel over the internet, desktop 2996 x 1350, Opus sound, about 30 minutes of sessions:**
> - Of the 9 gaps in the sound, 8 fell in three 5 s windows that carried a burst of large pictures: 6 MiB in 35 pictures (3 gaps), 1.6 MiB in 15 (1), and 6 MiB in 20 (4).
> - In those bursts, audio blocks arrived up to 401 ms and at least 930 ms late.
> - The stream itself delivered 49.99 blocks of 20 ms per second over 11 minutes: late, never lost.
> - The text pasted (about 165 KiB) cut nothing by itself; the cut came with the terminal's redraw.
>
> **Compare:**
> - FreeRDP's own server (shadow) keeps 8 frames in flight and encodes H.264 at 10 Mbit/s. A comment there names this very fault: "on a slow link the frames queued up in TCP for seconds: the client showed old pictures, the sound and the pointer came late" (`server/shadow/shadow_client.c`, lines 3271 to 3275, in 3.34.1). From 3.34.2 it also sends no new frame while its socket has not taken the last.
> - xrdp keeps 2 frames in flight (`DEFAULT_XRDP_GFX_FRAMES_IN_FLIGHT`).
>
> **Suggestion, any of:**
> - A bitrate bound for NVENC (and VA-API).
> - A frame window that does not grow from RTT samples taken through its own backlog.
> - No new frame while the socket has not taken the last one.
>
> **A related hazard, read from code and not reproduced:** with two or more monitors, `maybe_reset_graphics` (`grd-rdp-renderer.c`, lines 404 to 449) can leave the gate shut (`grd-rdp-dvc-graphics-pipeline.c`, lines 1912 to 1922). The frame controller has no timeout for an acknowledgement that never comes, so pictures stop until one does.

- **Not proposed, and why:** remo tried holding back frame acknowledgements while
  sound was late. With the hold, the picture stood 181 to 205 ms, against 152 ms
  at most without it, and caught up later. The spike was rejected, so nothing
  client-side is asked for.
- **Workaround in remo:** each audio block fades out over its last 10 ms, so a
  late block leaves a soft gap rather than a click
  (`docs/design/2026-12-11-a-paste-that-cuts-the-sound.md`).

### UP-12. Forced 256-sample quantum, with no real-time priority in remote sessions (RC-8)

- **Where:** gitlab.gnome.org/GNOME/gnome-remote-desktop
- **Already reported:** yes.
  - #373, "RDP audio clicks/stutters when the PipeWire graph quantum is not 960
    frames" (open).
    https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/work_items/373
  - MR !437, "rdp: Fix audio clicks caused by the forced PipeWire quantum"
    (open). It removes `node.force-quantum` and notes that PipeWire raises the
    minimum quantum to 1024 in a VM.
    https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/merge_requests/437
  - `PW_KEY_NODE_FORCE_QUANTUM, "256"` is still at line 274 of
    `src/grd-rdp-audio-output-stream.c` on main.
- **Status:** filed. Comment to add on !437 (data supporting it):

> Another data point for this MR. Fedora 45 VM, GNOME Remote Desktop 51.0, 4
> vCPUs, remote login; the guest was busy while the tone played (42 to 97 %
> processor, 75 % at the median: Firefox starting, GNOME's file indexer and the
> desktop's own start). A 3 s 440/880 Hz tone played in Firefox had holes of
> exactly 256 samples (5.3 ms), and the holes were already in the guest's own
> recording of its sink:
>
> - 11 of 12 runs with monitoring tools in the guest; 3 of 8 by day and 7 of 13
>   at night without them.
> - `pw-top` counted 1 to 17 errors on Firefox's stream per run.
> - With the graph forced to 1024 (`clock.force-quantum`): 0 errors and no holes
>   in 6 runs.
>
> In a remote session the audio threads get no real-time priority. Every audio
> thread was `TS`. rtkit's polkit actions default to `allow_any` no, and a
> remote-login session is `Remote=yes` (that polkit is the reason is read from
> its defaults, not a refusal seen). So the 256-sample cycle is much less likely
> to be met there than on a local desktop. Giving PipeWire's data loops RT
> priority by hand (`chrt`, round robin 20) cut the runs with a broken tone
> from 5 of 8 to 1 of 8.
>
> Ubuntu 24.04's GNOME Remote Desktop 46.3, under the same 256-sample cycles on a less loaded
> guest, had no holes in 4 runs.

- **Workaround in use:** the lab guest's account is in the `pipewire` group
  (`25-pw-rlimits.conf`, rtprio 70).

### UP-13. `disable-animations` reaches applications as prefers-reduced-motion (SC-38)

- **Where:** gitlab.gnome.org/GNOME/gnome-remote-desktop/-/issues (feature
  request). It may belong with GNOME Shell instead.
- **Already reported:** #124, "Animation missing when screen is shareing with
  FreeRDP backend", was closed with the label "3. Expected Behavior" (2022).
  https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/work_items/124
  No request for a setting, or for keeping it away from applications, was found.
- **Status:** feature request. Before filing, read #124's comments while signed
  in; they were not readable here.
- **Report:**

> **Title:** Remote sessions: make disable-animations configurable, or keep it from reaching applications as prefers-reduced-motion
>
> **Versions:** GNOME Remote Desktop 51.0, GNOME Shell 51.1, xdg-desktop-portal-gnome 51.0, Chrome 159 (Fedora 45).
>
> **What happens:**
> - GNOME Remote Desktop starts every session with `disable-animations` true (`src/grd-session.c`, `grd_session_start` area; line 1703 on main).
> - GNOME Shell turns animations off while that remote-access handle exists (`_shouldEnableAnimations` in `js/ui/main.js`).
> - The settings portal then reports `org.gnome.desktop.interface enable-animations` as false, while the user's own setting reads true.
> - Browsers turn that into `prefers-reduced-motion: reduce`, so web applications in the session (for example a web dashboard) drop their own animations.
> - The RDP client has no say.
>
> **Why it matters:** saving bandwidth on the shell's own effects is reasonable. Telling applications that the user prefers reduced motion is an accessibility statement the user did not make.
>
> **Suggestion:** a setting (gsettings or grdctl) to keep animations, or keep the shell's own animations off without changing what the portal reports to applications.
>
> **Workarounds known:** Chrome's `--force-prefers-no-reduced-motion`; GNOME Shell's `--force-animations` (which also brings back the shell's animations).

### UP-14. The documented `openssl` command makes a CA:TRUE certificate with no subjectAltName

- **Where:** gitlab.gnome.org/GNOME/gnome-remote-desktop/-/issues (docs).
- **Already reported:** not found. Searched certificate, self-signed,
  subjectAltName, basic constraints.
- **Status:** feature request (docs, low).
- **What was measured:** testhost's GNOME Remote Desktop certificate is `CN=<host>`, Basic
  Constraints `critical, CA:TRUE`, no subjectAltName. How it was made is not
  recorded. It matches what the documented command makes:
  - The `openssl req -x509` example in `docs/configuration.md` (51.0) makes
    this shape by OpenSSL's default `v3_ca` extensions.
  - The lab's guests made theirs the same way and got the same shape.
  - gnome-control-center's generator (`cc-tls-certificate.c`) makes `C=US,
    CN=GNOME` with no extensions, which is a different shape.
- **Report:**

> **Title:** docs: the OpenSSL example makes a CA certificate without subjectAltName, which strict TLS clients refuse as an RDP server certificate
>
> `docs/configuration.md` suggests `openssl req -new -newkey rsa:4096 -days 720
> -nodes -x509 -subj /C=SE/ST=NONE/L=NONE/O=GNOME/CN=gnome.org ...`. OpenSSL's
> defaults give that certificate `basicConstraints = critical, CA:TRUE` and no
> subjectAltName.
>
> A client that verifies the certificate with webpki or rustls refuses it even
> when told to trust it (`CaUsedAsEndEntity`), and cannot match its name
> (RFC 6125 6.4.4: no CN fallback). Nor can OpenSSL clients match an IP address
> without an iPAddress SAN.
>
> Suggest adding
> `-addext "basicConstraints=critical,CA:FALSE" -addext "subjectAltName=DNS:<host>,IP:<address>" -addext "extendedKeyUsage=serverAuth"`
> to the example, or recommending `winpr-makecert` and saying what it produces.

- **Workaround in remo:** trust by public-key pin (`--server-pin`), which ignores
  the CA flag and the name (`docs/design/2026-09-23-server-pinning.md`).

### UP-48. The system daemon aborts when a routed connection is not taken over within 30 s (SC-45)

- **Where:** gitlab.gnome.org/GNOME/gnome-remote-desktop/-/issues
- **Already reported:** not found (2026-12-20). Searched the tracker for
  `on_connection_timed_out`, "assertion failed: (removed)" and
  `connection_timed_out`. Related and closed: #332, the throttler's tracking
  leak for a connection that timed out while its routing token was peeked,
  whose fix is the timeout this entry is about, and #354, an assertion in
  the system daemon after an aborted handover.
- **Status:** to file. Read in 51.1's source and seen once; `main` has the
  same code (`src/grd-rdp-server.c`, line 592). The reproduction below is
  read from the code and not yet run.
- **Report** (fill in the versions current at filing):

> **Title:** System daemon aborts in on_connection_timed_out ("assertion failed: (removed)") when a connection with a routing token is not taken over within 30 s
>
> **Versions**
>
> - GNOME Remote Desktop 51.1 (Fedora 45, 51.1-1.fc45); `src/grd-rdp-server.c` and `src/grd-throttler.c` are the same on main
> - Remote login: system daemon, GDM, handover daemons
>
> **What happens**
>
> A client reconnected to a session it had lost, with the routing token of that session's earlier login (the same as mstsc's reconnect after a network drop). The handover daemon of that session did not take the client: the host's GPU driver had stopped answering, and the handover daemon was blocked in a GPU call. 30 s after the connection, the system daemon aborted:
>
> ```
> gnome-remote-desktop-daemon[1994]: ERROR:../src/grd-rdp-server.c:592:on_connection_timed_out: assertion failed: (removed)
> gnome-remote-desktop-daemon[1994]: Bail out! ERROR:../src/grd-rdp-server.c:592:on_connection_timed_out: assertion failed: (removed)
> systemd-coredump[920603]: Process 1994 (gnome-remote-de) of user 969 terminated abnormally with signal 6/ABRT, processing...
>   #5  on_connection_timed_out (gnome-remote-desktop-daemon + 0xb56a8)
>   #10 dispatch_auth_timeout (gnome-remote-desktop-daemon + 0x7b4ea)
>   #15 main (gnome-remote-desktop-daemon + 0x584cc)
> ```
>
> Every handover daemon then logged `[DaemonHandover] org.gnome.RemoteDesktop name vanished`. systemd restarted the system daemon, which no longer knew the running session's handover daemon, so the client's next connection was given a new GDM greeter instead of its session.
>
> **Why, as I read the code**
>
> The throttler tracks a connection until the GSocketConnection is finalized, and 30 s after it was accepted (`AUTHENTICATE_TIMEOUT_US`) `dispatch_auth_timeout` emits `connection-timed-out` for any connection not marked authenticated. Only sessions the RDP server creates itself are marked (`on_session_post_connect` calls `grd_throttler_notify_authenticated`). `on_connection_timed_out` removes the connection from `rdp_server->sessions` and asserts that it was there.
>
> A connection with a routing token never is: `on_routing_token_peeked` emits `incoming-redirected-connection` without inserting it, and the system daemon's `on_incoming_redirected_connection` keeps a reference (`remote_client->socket_connection`) until the handover daemon calls `TakeClient`. That path arms no timer of its own (the handover abort timer is armed when the remote client is created and at `StartHandover`, and is cleared by `TakeClient`). So whenever the handover daemon does not call `TakeClient` within 30 s, for any reason, the throttler's timeout fires for a connection that is not in `sessions`, and the assertion aborts the system daemon. The client closing its end does not prevent it, since the daemon still holds the connection.
>
> **Steps to reproduce (from the code, not yet run)**
>
> 1. Sign in through remote login, so that a handover daemon runs in the user's session.
> 2. Stop that handover daemon (`kill -STOP`).
> 3. Reconnect with the routing token of the session's earlier login, as a client does after a network drop.
> 4. 30 s after the connection, the system daemon aborts.
>
> **What I expected**
>
> The connection times out without the daemon aborting: the timeout handler leaves alone a connection it did not create, or the system daemon removes a routed connection from the throttler or gives it a timeout of its own, so a handover daemon that never takes the client costs that client alone.

- **Workaround in remo:** none possible. The client's close does not free the
  connection the daemon holds, so no deadline of remo's avoids it; remo's
  30 s sign-in deadline stays (SC-45).

---

## PipeWire

### UP-15. Backport 52b23384 to 1.6

- **Where:** gitlab.freedesktop.org/pipewire/pipewire/-/issues. A precedent is
  #5460, "1.6 backport request: pipewiresrc pause/resume hang fixed on master"
  (closed).
- **Already reported:** not found. Searched "suspend-on-idle", "suspend state",
  "52b23384", "backport".
  - [52b23384](https://gitlab.freedesktop.org/pipewire/pipewire/-/commit/52b23384e06b3c95613431b02c208e73664a1efe) (MR !2758, merged 2026-03-23, fixes #5026) is on master only.
  - It is in no tag. The newest tag is 1.6.12 (2026-11-26), and it is not on the
    1.6 branch (checked through the API on 2026-12-14).
- **Status:** to file. The draft is ready; it is the second part of the
  maintainer's draft of 2026-12-04.
- **Report:**

> **Title:** 1.6: backport 52b23384 (impl-node: correctly synchronize suspend state with remote node)
>
> A stream with `node.suspend-on-idle = true` that is paused before its pending Start has completed ends up running with no format on its ports: `suspend_node()` returns early because `info.state` is still `suspended`, only a Pause is sent, the client's node suspends itself on that Pause and clears its ports' formats, and the next Start skips the negotiation because the server's ports are still `paused`. Seen with GNOME Remote Desktop 51's microphone source and Firefox (GNOME Remote Desktop report: link). With 52b23384 applied to 1.6.11 it no longer happens (2 silent starts of 20 where 1.6.11 as released gave 7 of 7 under the same logging; the two left are a Pause followed by a Start before the idle state completed, which this commit does not address). Could it go into the 1.6 branch?
>
> A reproduction with PipeWire's own tools, no GNOME Remote Desktop:
>
> ```sh
> python3 tone.py | pw-cat -p --raw --rate 44100 --channels 2 --format s16 \
>   -P '{ media.class = "Audio/Source" node.name = "test_source" node.suspend-on-idle = true node.force-quantum = 256 priority.driver = 24009 priority.session = 24009 }' - &
> python3 corkflap.py test_source 30 7 1.2   # libpulse recorder that pauses N ms after starting and resumes 7 ms later; prints the peak read
> ```
>
> With `PIPEWIRE_DEBUG` at level 4 in the daemon and in pw-cat: 8 of 81 recordings all zeros with N from 10 to 80. With `node.suspend-on-idle = false` on the source: 0 of 45. Without the logging: 0 of 56 in one sweep, so on an idle machine it needs the slowing, or a busier client than pw-cat.

- **Note:** the remaining order of events (a Pause then a Start before idle
  completes) is not fixed by 52b23384. It could be a separate issue once the
  GNOME Remote Desktop side is settled.

---

## Mutter

### UP-16. X11 cursors are not reloaded when the Xwayland scale changes (SC-42)

- **Where:** gitlab.gnome.org/GNOME/mutter
- **Already reported:** yes.
  - #5239, "X11 cursors are not reloaded when the Xwayland UI scaling factor
    changes (2x cursor over X11 window decorations)" (open, 2026-11-24).
    https://gitlab.gnome.org/GNOME/mutter/-/work_items/5239
  - MR !5498, "x11: Reload X11 cursors when the Xwayland UI scaling factor
    changes" (open, not merged as of 2026-12-14).
    https://gitlab.gnome.org/GNOME/mutter/-/merge_requests/5498
- **Status:** filed. Comment to add on #5239:

> Also seen in GNOME remote-login sessions (GNOME Remote Desktop 51.0, Mutter
> 51.1/51.2, Fedora 45). The remote client sets the monitor scale at connection
> time and may change it mid-session (from 200 % to 100 % and back, for example
> a phone and then a desktop). X11 applications then keep the pointer size of the
> scale the session started at.
>
> Changing `org.gnome.desktop.interface cursor-size` and back mends it until the
> next scale change. A user service that does that on each scale change works
> around it here.

- **Workaround in use:** a small reload program on testhost bumps
  `cursor-size` and back when the scale changes.

### UP-17. X11 cursor stops updating while screencasting (SC-43)

- **Where:** gitlab.gnome.org/GNOME/mutter
- **Already reported:** yes. #5188, "X11 cursor stops updating while
  screencasting" (open, updated 2026-11-13). It was filed for remote-login
  sessions with GNOME Remote Desktop, Mutter 50.5, NixOS.
  https://gitlab.gnome.org/GNOME/mutter/-/work_items/5188
- **Status:** filed. remo's audit attributes it to a regression from Mutter MR
  !5207 ("backends/cursor: Make software cursor overlay visibility per-view",
  merged 2026-09-02), present from Mutter 50.5 on. Optional comment:

> Seen on Mutter 51.1 and 51.2 (Fedora 45) with GNOME Remote Desktop 51.0 remote
> login. Over an X11 window, the pointer the RDP client receives stops following
> shape changes; a resize arrow stays after leaving the border.

- **Before commenting:** check #5188 for whether !5207 has already been
  identified there. remo's attribution comes from reading the code
  (`meta-wayland-cursor-surface.c`, `meta-cursor-renderer.c`,
  `meta-stream-source-virtual.c`, Xwayland `xwayland-cursor.c`), not from a
  bisect.

### UP-18. An X11 window that X holds off screen takes no clicks (SC-44, Mutter part)

- **Where:** gitlab.gnome.org/GNOME/mutter (and the application, UP-47).
- **Already reported:** not found by title, in Mutter or in the application.
  Searched "Xwayland negative", "USPosition", "window off screen xwayland",
  "X11 window position".
- **Status:** needs investigation. It was not reproduced:
  - On the lab's Fedora guest (Mutter 51.1), a window asked for at -4052,0 was
    placed at 0,64 by X's word too, and took clicks.
- **What was seen on testhost** (Mutter 51.2, Xwayland 24.1.15, one
  monitor at scale 2, X screen 3600 x 2018):
  - An undecorated 3600 x 1922 X11 window with `USPosition` -4052,0 was shown
    over the work area. X said it was at root -4052,0.
  - X's pointer stayed at x 0 over no window, so no click reached it.
  - Read from code:
    - Mutter sends X a position only when its placement differs from its own
      record, and for a new window that record starts empty
      (`meta_window_x11_move_resize_internal`, `need_move_client`).
    - If Mutter places the window at 0,0, X is never told and keeps -4052.
- **What was seen in the lab:**
  - A window that X holds left of 0 takes every press at one column.
  - A window that carries a stored negative position is sent off screen after a
    phone-sized connection changes the scale.
  - A scale change sends no ConfigureNotify, so X's numbers go stale.
- **Before filing:** reproduce the first step: a new window with USPosition at a
  negative x, on a monitor whose work area starts at 0,0. A draft title, once
  reproduced: "X11: a window mapped with USPosition outside the screen and
  placed at 0,0 is never told its new position (X keeps the requested one)".

---

## GNOME Shell

### UP-19. Screenshot D-Bus call segfaults GNOME Shell when the session has no monitor

- **Where:** gitlab.gnome.org/GNOME/gnome-shell/-/issues
- **Already reported:** not found.
  - Searched: write_screenshot_thread, screenshot crash, "0x0 texture",
    "Failed to create 0x0", screenshot headless.
  - #5702 (SEGV in cogl_texture_get_height after a screenshot, closed 2024) is
    a different path.
  - The code is unchanged on main: `src/shell-screenshot.c`, newest change
    [8c100ef8](https://gitlab.gnome.org/GNOME/gnome-shell/-/commit/8c100ef8fba043f7122b8bc21551d5a5a036046e) on 2026-09-29.
- **Status:** to file.
- **Report:**

> **Title:** Screenshot: GNOME Shell crashes in write_screenshot_thread when the stage has no monitor (NULL image after "Failed to create 0x0 texture")
>
> **Affected version:** GNOME Shell 51.2-1.fc45, Mutter 51.2-1.fc45, cairo 1.18.6-1.fc45, Fedora 45. `src/shell-screenshot.c` is the same on main.
>
> **Environment:** a GNOME session started by GNOME Remote Desktop's remote login (51.0-2.fc45), after the RDP client had disconnected. The session keeps running with no monitor.
>
> **Steps:**
> 1. In such a session, call `org.gnome.Shell.Screenshot.Screenshot (false, false, "/tmp/shot.png")` from a process the sender check accepts. Here it was a test tool that had asked for the name `org.gnome.SettingsDaemon.MediaKeys` on the session bus, one of the two callers the method allows.
> 2. A probably simpler reproduction, derived from the code and not run: start `gnome-shell --headless --unsafe-mode` with no `--virtual-monitor`, then call the same method with `gdbus call --session --dest org.gnome.Shell.Screenshot --object-path /org/gnome/Shell/Screenshot --method org.gnome.Shell.Screenshot.Screenshot false false /tmp/shot.png`.
>
> **Actual:** the shell logs
>
> ```
> cogl_texture_2d_new_with_size: assertion 'width >= 1' failed
> Failed to take screenshot: Failed to create 0x0 texture
> ```
>
> and then segfaults (SIGSEGV, SEGV_MAPERR), ending the session. Crashing thread:
>
> ```
> #0  cairo_image_surface_get_height (libcairo.so.2 + 0x6f1a4)
> #1  write_screenshot_thread (libshell-51.so + 0x2dc566)
> #2  g_task_thread_pool_thread (libgio-2.0.so.0 + 0x13291e)
> #3  g_thread_pool_thread_proxy (libglib-2.0.so.0 + 0x131a3a)
> #4  g_thread_proxy (libglib-2.0.so.0 + 0x130762)
> #5  start_thread (libc.so.6 + 0xedc42)
> #6  __clone3 (libc.so.6 + 0x17319c)
> ```
>
> **Expected:** the D-Bus call returns an error ("no monitor" or similar), and the shell keeps running.
>
> **Cause (read from code):**
> 1. `grab_screenshot` takes the size from `meta_display_get_size`, which is 0 x 0 with no monitor.
> 2. It calls `do_grab_screenshot`. There, `clutter_stage_paint_to_buffer` fails, the function logs the warning and returns without setting `screenshot->image`.
> 3. `grab_screenshot` then queues `write_screenshot_thread` unconditionally.
> 4. That thread calls `cairo_image_surface_get_width/height (screenshot->image)` on NULL.
>
> `shell_screenshot_screenshot_area` (around line 902) has the same pattern after its `do_grab_screenshot`.
>
> **Suggested fix:** make `do_grab_screenshot` return a gboolean (or a GError), and when it fails, return the error through the task (`g_task_return_error`) instead of running `write_screenshot_thread`. Alternatively, refuse a 0 x 0 area before painting. A NULL check in `write_screenshot_thread` would also stop the crash.

- **Note for the reporter:** the method's sender allowlist also includes the
  GNOME portal backend (`org.freedesktop.impl.portal.desktop.gnome`). A
  screenshot through xdg-desktop-portal in a session with no monitor may take
  the same path. That was not tried.
- **Rule adopted on the remo side:** never call a shell or screenshot method on a
  real session bus.

---

## GDM and gnome-session

### UP-20. A remote sign-in over a local session fails after Force Stop

- **Where:** gnome-session merge request !186 (the proposed fix).
- **Already reported:** yes.
  - GDM #1103, "gdm-wayland-session reuses dying session bus after Force Stop,
    remote login left on black screen" (closed 2026-10-05; it points to
    gnome-session). https://gitlab.gnome.org/GNOME/gdm/-/work_items/1103
  - gnome-session !186, "systemd: Make session leader wait for shutdown
    target" (open, updated 2026-12-07).
    https://gitlab.gnome.org/GNOME/gnome-session/-/merge_requests/186
  - Ubuntu LP #2169088. The gnome-session (Ubuntu) task is "In Progress, High";
    the GNOME Remote Desktop task is "Fix Released"; the GNOME Remote Desktop
    (Ubuntu) task is "Invalid". https://bugs.launchpad.net/bugs/2169088
- **Status:** filed. Optional comment on !186 (remo's reading, not upstream's):

> Seen on Fedora 45 too (GDM 51.1.1, gnome-session 51.0, GNOME Shell 51.1,
> GNOME Remote Desktop 51.0). Only the remote-over-local direction fails here.
>
> A possible reason it is deterministic for a remote sign-in: the login screen
> fades out for 250 ms before it starts a session. GNOME Shell turns animations
> off while a remote-access session is active (`_shouldEnableAnimations`), so the
> remote greeter skips that fade and starts the new session inside the D-Bus
> restart.
>
> In the journal:
> - Remote over local: the new sign-in was closed 24 ms after the old session
>   was removed, 2 ms after the bus began to stop.
> - Local over remote: the bus stopped 29 ms after the old session was removed,
>   and the local session started fine.

- **Workaround in use:** sign out at testhost's own screen before
  connecting remotely. If Force Stop was used, connect a second time.

---

## xrdp

### UP-21. A dead `thinclient_drives` FUSE mount outlives its session; every later chansrv drops pasted files (SC-17)

- **Where:** github.com/neutrinolabs/xrdp/issues (form `bug_report.yml`).
- **Already reported:** not found. Searched "xfuse_init File exists",
  "thinclient_drives Transport endpoint", "stale fuse mount".
  - Related: #3814, "xrdp-chansrv cannot reattach to an existing XRDP session
    after the original chansrv process disappears" (closed).
  - GNOME Remote Desktop's analogous fix is MR !439, "Clean up stale clipboard
    FUSE mounts on startup" (open).
- **Status:** to file.
- **Report:**

> **Title:** After xrdp-chansrv ends uncleanly, its dead thinclient_drives FUSE mount makes every later chansrv of that user fail xfuse_init, and pasted files are silently dropped
>
> **xrdp version:** 0.10.1 on Debian 13 (a lab VM); backend xorgxrdp; desktop Xfce.
>
> **Steps to reproduce:**
> 1. Connect with clipboard redirection, then kill `xrdp-chansrv` while the client is connected. A crash does the same; see the related report on chansrv ending.
> 2. Disconnect, log out, and start a new session for the same user.
> 3. From the client, copy a file and paste it on the remote desktop.
>
> **Expected:** the file is pasted.
>
> **Actual:**
> - Nothing is pasted, and nothing tells the user why.
> - The old mount is left as `Transport endpoint is not connected` and survives the session.
> - Every later chansrv logs `mkdir .../thinclient_drives failed (File exists)` twice as a client connects, runs with no file system (`xfuse_init` fails), and drops every item of a file list: `clipboard_c2s_in_files: failed to add clip dir item` (`xfuse_add_clip_dir_item` with no `g_xfs`).
> - On the wire, the client's Format List is answered OK and the file list is requested and sent. No File Contents Request ever comes.
> - Text still crosses.
>
> **Measured:**
>
> | The account's mount | The file on the remote desktop | chansrv's log |
> |---|---|---|
> | New session, no dead mount | whole, same SHA-256 | nothing |
> | New session after a chansrv killed mid-connection | none | `mkdir ... failed (File exists)`, `failed to add clip dir item` |
> | Same session after `fusermount3 -u` of the dead mount, client reconnected | whole, same SHA-256 | nothing new |
>
> **Suggested fix:** at chansrv start, if the mount point fails `stat()` with ENOTCONN, unmount it lazily (`fusermount3 -u -z`) before `xfuse_init`, as GNOME Remote Desktop's MR !439 does. If file transfer is unavailable, announce no file formats, so the client does not offer files that will be dropped.
>
> **Workaround:** `fusermount3 -u ~/thinclient_drives` on the server, then reconnect.

### UP-22. chansrv ends and the session lives on without clipboard or sound (SC-11)

- **Where:** github.com/neutrinolabs/xrdp/issues
- **Already reported:** not as such. Related: #3863 (a CB_FORMAT_DATA_REQUEST
  left unanswered) and #3937 (a clipboard series that fixes hangs).
- **Status:** needs investigation. The cause was not found, and it has not been
  reproduced with FreeRDP's client. That should be done first, to rule out
  something remo sent.
- **What is known** (xrdp 0.10.1, Xfce, 2026-11-16, seen twice):
  - sesman logs `xrdp channel server pid N on display :10 finished`. The desktop
    session goes on without chansrv, and every later sign-in joins it with no
    clipboard and, presumably, no sound.
  - Once, it ended at the end of a connection, with nothing in its log.
  - Once, it ended 0.5 s after the copy chord was pressed on the Xfce desktop,
    which copies the desktop's icons as files. Its last lines were
    `clipboard_get_file: Can't add client-side file <home>/thinclient_drives to clipboard`
    and `file [trash:///] does not exist`.
- **Draft title for later:** "xrdp-chansrv exits after copying desktop icons
  (trash:///) on Xfce; the session keeps running with no channel server".

### UP-23. CF_DIBV5 announced and then failed; images only as image/bmp (SC-28, SC-29)

- **Where:** github.com/neutrinolabs/xrdp
- **Already reported:** yes. #3937, "Clipboard: hangs, wrong BMP offsets, and
  images as PNG, RTF and HTML in both directions" (open). It drops "the canned
  Native/CF_METAFILEPICT/CF_DIBV5 announcement, which chansrv could not serve"
  and adds `image/png` both ways. PR #3864, "chansrv: Always answer a client
  clipboard data request", is open.
  https://github.com/neutrinolabs/xrdp/issues/3937
- **Status:** filed. Optional comment on #3937:

> A data point for items 3 and 4. With xrdp 0.10.1 and xorgxrdp:
> - A picture copied in the session is announced with CF_DIBV5, but a request
>   for CF_DIBV5 fails; only CF_DIB is served.
> - A picture copied on the client reaches X as `image/bmp` only, which Firefox
>   153 ESR in the session does not paste.
>
> Both are what this series addresses.

- **Workaround in remo:** after a failed request for an image format, it asks for
  the list's next image format.

### UP-24. The sign-in window's DPI ignores desktopScaleFactor (SC-12)

- **Where:** github.com/neutrinolabs/xrdp/issues (feature request).
- **Already reported:** not found. #3473, "X server is not starting with correct
  DPI" (open), is about the session's X server, not the sign-in window.
- **Status:** feature request.
- **Report:**

> **Title:** Login window: derive the DPI from desktopScaleFactor when no physical size is sent
>
> **xrdp version:** 0.10.1.
>
> **What happens:** a client asked for 3600 x 2018 at desktopScaleFactor 200 %
> and sent physical sizes of 0 (allowed by MS-RDPBCGR 2.2.1.3.2). The login
> window was drawn at 96 DPI (350 x 360 device pixels) and was tiny on the
> high-DPI screen. The log said: `No information is available to determine login
> screen DPI`, then `Using the default_dpi of 96`
> (`xrdp_login_wnd_get_monitor_dpi`, which reads only `physicalHeight` or
> `desktopPhysicalHeight`).
>
> With a physical size sent it logs `1600 pixels over 211 mm (192 DPI)` and draws
> 614 x 630.
>
> **Suggestion:** when no physical size is given, fall back to
> `desktopScaleFactor` (or the monitor's `desktopScaleFactor` in Client Monitor
> Extended Data) x 96 / 100.

- **Workaround in remo:** it sends a physical size derived from CSS's inch
  whenever a scale is asked.

### UP-25. Display control resize requests are dropped at the sign-in window (SC-13)

- **Where:** github.com/neutrinolabs/xrdp/issues (feature request, low).
- **Already reported:** not found ("Login in progress resize").
- **Status:** feature request (low).
- **What happens:** xrdp opens the display control channel and sends its
  capabilities, then drops every DISPLAYCONTROL_MONITOR_LAYOUT_PDU while the
  login window shows. It logs `Not allowing resize. Login in progress.`
  (`xrdp_wm_can_resize`). MS-RDPEDISP has no acknowledgement, so the client
  cannot tell.
- **Report:**

> **Title:** Apply (or queue) DISPLAYCONTROL layouts received while the login window is shown
>
> **Suggestion, either of:**
> - Apply the layout to the login window.
> - Remember the last layout and apply it right after login.
>
> Alternatively, do not open the display control channel until after login.

### UP-26. Waves sent after a Close PDU with no new Server Audio Formats

- **Where:** github.com/neutrinolabs/xrdp/issues
- **Already reported:** not searched in detail ("rdpsnd close wave formats" found
  nothing).
- **Status:** to file (low). remo's record is thin: one line in its
  architecture notes, with no version or log. Re-measure before filing.
- **What is known:** MS-RDPEA 3.2.5.2.1.7 says a Close PDU ends the stream, and
  the protocol restarts with a new Server Audio Formats PDU. xrdp sends further
  Wave PDUs after a Close without one. remo plays them anyway (a stated
  departure from the specification).
- **Draft title:** "rdpsnd: Wave PDUs sent after SNDC_CLOSE without a new
  SNDC_FORMATS (MS-RDPEA 3.2.5.2.1.7)".

---

## xorgxrdp

### UP-27. The pointer is bounded to width - 2: the last column and row cannot be clicked (SC-21)

- **Where:** github.com/neutrinolabs/xorgxrdp/issues
- **Already reported:** not found ("rdpInputMouse", "mouse right edge", "pointer
  last column").
- **Status:** to file (low). The code comment says the bound is deliberate.
- **Report:**

> **Title:** rdpInputMouse clamps x and y to width - 2 / height - 2, so the desktop's last column and row are unreachable
>
> **Version:** xorgxrdp as shipped with xrdp 0.10.1 (lab VM, Xfce).
>
> **What happens:** on a 1280 x 800 desktop, presses at x = 1276, 1277 and 1278 land on their own pixel, while one at 1279 lands on 1278. Likewise 799 lands on 798. This happens with any client. The same check is exact at every edge on Windows and GNOME servers.
>
> **Cause:** `rdpInputMouse` in `xrdpmouse/rdpMouse.c` calls `l_bound_by(param1, 0, dev->width - 2)` (and the same for the height), with the comment "without the minus 2, strange things happen when dragging past the width or height".
>
> **Expected:** the full range 0 to width - 1, as the RDP pointer position covers the whole desktop.
>
> **Suggestion:** bound to `width - 1` and `height - 1`, and fix whatever made dragging past the edge misbehave at that point. A screen-edge application (a panel at the right or bottom, a hot corner) needs the last pixel.

### UP-28. No pointer shape is sent to a new connection (SC-16)

- **Where:** github.com/neutrinolabs/xorgxrdp/issues
- **Already reported:** not found. Related: #435, "Cursor becomes invisible on
  clients that advertise LARGE_POINTER_FLAG_96x96 but not new(color) cursors"
  (open).
- **Status:** to file. Read from xorgxrdp 0.10.2's source; seen on the page.
  Not measured on the wire: remo then logged no pointer updates.
- **Report:**

> **Title:** Reconnecting to a running session shows xrdp's login arrow until the cursor next changes (rdpClientConGotConnection sends no pointer)
>
> **Version:** xorgxrdp 0.10.2.
>
> **What happens:** after joining a running session again, the client shows the
> 32 x 32 arrow of the login window. 14 s later, with the pointer moved over the
> desktop, it still did, while X's own cursor there was the session's 48 x 48
> one. It mends at the first widget whose cursor differs.
>
> **Cause (read from code):** a pointer is sent where X sets one
> (`rdpSpriteSetCursor`, to every connection that exists then).
> `rdpClientConGotConnection` sends none to a new connection.
>
> **Suggestion:** on a new connection, send the current cursor (as
> `rdpSpriteSetCursor` would).

---

## librfxcodec

### UP-29. The Reduce-Extrapolate encoder wraps the corner coefficient at 16 bits (SC-31)

- **Where:** github.com/neutrinolabs/librfxcodec/issues
- **Already reported:** not found ("overflow", "reduce extrapolate").
- **Status:** to file.
- **Report:**

> **Title:** rfxencode_dwt_rem: the first level's corner low-band coefficient overflows sint16 and wraps (dark pixel at a tile's bottom-right drawn light)
>
> **Version:** as used by xrdp 0.10.1 (lab VM). File `rfxencode_dwt_rem.c`.
>
> **What happens:** under RFX_DWT_REDUCE_EXTRAPOLATE (MS-RDPEGFX 2.2.4.2.1.5,
> 3.2.8.1.2.2), each line's 65th sample is extrapolated as
> `x2n2 = 2 * x2n1 - x2n`. Where both dimensions' extrapolated samples meet, the
> first level's low band holds
> `4 x(63,63) - 2 x(62,63) - 2 x(63,62) + x(62,62)`, up to nine times the largest
> sample. With samples at 32 times a pixel level (-4096 to 4064), black at the
> corner with white beside it gives -36736.
>
> The encoder keeps it in `sint16`. In one recorded stream the corner came coded
> as +28832, which is -36704 wrapped by 65536. Every decoder then draws that
> pixel white.
>
> **Steps:**
> 1. Show a pattern with one-pixel dark diagonal lines on a light ground, so that a line passes through tiles' bottom-right pixels (for example at (127, 319), (319, 319), (511, 319) on a 64-pixel tile grid).
> 2. Compare the client's picture with the server's own screen (XGetImage of the root).
>
> The tile corners differ by 255 levels, while everything else is within 8 levels.
>
> **Expected:** the corner encodes within range, or at least does not wrap.
>
> **Suggested fix:** compute the extrapolated sample and the first level's low band in 32 bits, and saturate the stored coefficient. Or clamp the extrapolated 65th sample to the range of the samples it comes from.

- **Workaround in remo:** its decoder recovers a wrapped corner. The last low
  row's last sample is taken as the value, of those 32768 apart, that lies
  within 16384 of zero (`inverse_extrapolated`,
  `remo-core/src/protocol/rdpgfx/progressive/dwt.rs`).

---

## Chromium (Chrome)

None of these was found by web search. Search issues.chromium.org by hand before
filing. Each needs a minimal test page that shows the fault without remo.

### UP-30. `VideoFrame.copyTo` with an odd rect offset on a 4:2:0 frame copies from the even corner (SC-20)

- **Where:** https://issues.chromium.org/issues/new (Blink>Media>WebCodecs).
- **Already reported:** not found (web search). The WPT `videoFrame-copyTo`
  tests cover invalid rects but do not obviously cover odd offsets.
- **Status:** to file.
- **Report:**

> **Title:** WebCodecs: VideoFrame.copyTo({rect}) with an odd x or y on an I420/NV12 frame silently copies from the even position instead of throwing
>
> **Chrome version:** 158 (Linux; measured 2026-11-17).
>
> **Steps:**
> 1. Decode an H.264 4:2:0 frame (format I420 or NV12).
> 2. Call `frame.copyTo(buf, { rect: { x: 3, y: 5, width: 64, height: 64 } })`.
> 3. Compare with `rect` at (2, 4).
>
> **Expected:** a TypeError. WebCodecs "Verify Rect Offset Alignment" requires the rect's x and y to be multiples of the format's sample size for every plane. For 4:2:0 that is 2.
>
> **Actual:** the promise resolves, and the data is exactly that of (2, 4): a picture one pixel out of place, with no error.

- **Workaround in remo:** the page refuses an odd corner itself (`framePixels`).

### UP-31. `VideoDecoder` ignores a configured `colorSpace` for a full-range H.264 stream with no colour description (SC-19)

- **Where:** https://issues.chromium.org/issues/new (Blink>Media>WebCodecs).
- **Already reported:** not found (web search).
- **Status:** to file. Measured with Chrome's software decoder; a hardware
  decoder was not measured.
- **Report:**

> **Title:** WebCodecs VideoDecoder: config.colorSpace is ignored when the H.264 SPS says full range but has no colour description; output uses BT.601
>
> **Chrome version:** 158 (Linux), software decoder.
>
> **Steps:**
> 1. Decode an H.264 stream whose SPS VUI has `video_full_range_flag = 1` and `colour_description_present_flag = 0`. A Windows Server RDP AVC420 stream is one; any encoder set to full range without a matrix also makes one.
> 2. Configure with `colorSpace: { primaries: 'bt709', transfer: 'iec61966-2-1', matrix: 'bt709', fullRange: true }`.
> 3. Draw the frames, and compare a known colour.
>
> **Expected:** BT.709 conversion. WebCodecs 7.6 says the configured colorSpace overrides what the bitstream says.
>
> **Actual:** BT.601 (JPEG) conversion. FreeRDP's BT.709 (252, 125, 238) is drawn as (243, 105, 235). A green the server drew as (12, 182, 1) in a bitmap shows as (26, 214, 9) in the video beside it. Writing the colour description into the SPS gives BT.709 to within one level.

- **Workaround in remo:** core rewrites the SPS's colour description to BT.709
  full range (`remo-core/src/avc/sps.rs`).

### UP-32. Windows: a VideoFrame whose display size differs from its visible size is resampled twice when drawn

- **Where:** https://issues.chromium.org/issues/new
- **Status:** needs investigation. The Chrome version was not recorded, and the
  cause in Chrome is inferred from the result.
- **What was seen:** GNOME Remote Desktop's NVENC stream declares a non-square SAR (UP-07), so a
  1280-wide frame has `displayWidth` 1331. Drawn at the visible size with
  `drawImage(frame, 0, 0, 1280, 800)`:
  - Chrome on Windows smeared every vertical edge over two pixels. A one-pixel
    line kept 8 % of its contrast.
  - Chrome on Linux drew it sharp.
  - Re-wrapping the frame with `displayWidth` = visible width made it sharp on
    Windows.
- **To do before filing:** a test page with a synthetic VideoFrame (an
  `OffscreenCanvas` source) given `displayWidth` = visible width x 1.04, drawn
  at the visible size, compared on Windows and Linux, with the Chrome version
  recorded.

### UP-33. Windows: in a Document Picture-in-Picture window, the viewport scrollbar's hit area is offset

- **Where:** https://issues.chromium.org/issues/new
- **Status:** needs investigation. The Chrome version was not recorded; seen at
  100 % scale; not reproduced in headless Chrome 157 on Linux.
- **What was seen** (Chrome on Windows at 100 %): in a popped-out (Document PiP)
  window, the viewport's scrollbar lit on hover where it was drawn, but a press
  there did nothing, with an ordinary cursor. A press about 10 px to its left
  grabbed it. In headless Chrome 157 on Linux, the same window's bar is grabbed
  where it is drawn.
- **To do:** a minimal page that opens `documentPictureInPicture.requestWindow()`
  with overflowing content. Record the Chrome version, Windows version and
  display scale.

### UP-34. macOS: H.264 with `hardwareAcceleration: 'prefer-hardware'` gives no output and no error

- **Where:** https://issues.chromium.org/issues/new
- **Status:** needs investigation. The versions were not recorded.
- **What was seen:** on a Mac in Chrome under prefer-hardware, VideoToolbox
  produced no frames and no error for two minutes, while the same stream decoded
  in software. On Linux without a hardware decoder, each attempt gave an
  OperationError, which is the expected behaviour.
- **To do:** reproduce with a fixed stream (GNOME Remote Desktop's AVC420), and record the macOS,
  Chrome and Mac model. Also record whether `isConfigSupported` said yes.

### UP-35. A full-screen window at 150 % is sized in whole CSS pixels, one row past the screen (SC-26)

- **Where:** Edge's feedback, or crbug if Chrome on Windows does the same.
- **Status:** needs investigation. Seen in Edge only (Windows 10, 11, Server
  2016, 2019, 2025). Chrome on Windows was not tried.
- **What was seen:**
  - A 1980 x 1250 screen at a ratio of 1.5 gave a full-screen window that
    measured itself (ResizeObserver `devicePixelContentBoxSize`) as
    1980 x 1251, with `innerHeight` 834, where 1250 / 1.5 is 833.33.
  - At 1.25: 1800 x 1124 gave 1125.
  - The window reaches one device row past the screen.
- **To do:** the same page in Chrome on Windows. If Chrome matches Edge, file at
  crbug; otherwise, use Edge feedback.

---

## WebKit and Chromium

### UP-36. macOS ISO keyboards: `Backquote` and `IntlBackslash` swapped

- **Where:**
  - WebKit: https://bugs.webkit.org/show_bug.cgi?id=244202
  - Chromium: crbug.com/600607 and crbug.com/1296783
- **Already reported:** yes, in both.
  - WebKit bug 244202, "Incorrect IntlBackslash/Backquote for ISO keyboards
    on macOS", status NEW, last changed 2024-08-14. It names remote desktop
    clients.
  - Chromium had a swap behind a feature, `kSwapBackquoteKeysInISOKeyboard`
    (crbug.com/600607), with a TODO to remove it (crbug.com/1296783). Its
    current source defines the function but no longer calls it. The states
    of the two crbugs were not checked.
- **What was measured:** Chrome 156 only, on an ISO Mac keyboard with the
  Swedish layout:
  - The key left of Z (`<`, `>`) gives `Backquote`.
  - The key left of 1 (`§`, `°`) gives `IntlBackslash`.
  - The layout map (`navigator.keyboard.getLayoutMap()`) says the same.
  - Safari and Firefox were not measured. Safari's behaviour here comes from
    the WebKit bug, and Firefox's correction from Mozilla bug 1755096.
- **Status:** filed. The useful comment is on Chromium's side, since Chrome is
  what was measured:

> Chrome 156 on macOS, Swedish layout, ISO keyboard: `KeyboardEvent.code` is
> `Backquote` for the key left of Z (`<`) and `IntlBackslash` for the key left
> of 1 (`§`), and `navigator.keyboard.getLayoutMap()` agrees. The UI Events
> code spec has them the other way round. A web RDP client that sends
> scancodes by `code` then types `§` for `<` on the remote desktop. The swap
> Chromium had behind `kSwapBackquoteKeysInISOKeyboard` is no longer called.

- **Before commenting on WebKit:** check Safari on the same keyboard.
- **Workaround in remo:** `isoKeys` swaps the two codes back once the page knows
  the keyboard is swapped (`docs/design/2026-11-05-mac-iso-keys.md`).

---

## Firefox

### UP-37. A service worker stopped mid-download; the truncated download is finished as complete

- **Where:** https://bugzilla.mozilla.org, Core :: DOM: Service Workers.
- **Already reported:** possibly.
  - Bug 2033956, "Firefox may prematurely complete Service Worker transformed
    downloads while the underlying payload is still incomplete" (UNCONFIRMED,
    Firefox 149).
    https://bugzilla.mozilla.org/show_bug.cgi?id=2033956
  - Bug 1942573 (downloads interrupted in 134.0.1) is RESOLVED FIXED and
    different.
- **Status:** comment on 2033956 if remo's case matches, otherwise file new.
- **Comment or report:**

> **Title (if new):** Service worker serving a streamed download is terminated by the idle timeout; the partial file is finalized as complete
>
> **Firefox version:** 158 (measured 2026-10-24).
>
> **Steps:**
> 1. A page's service worker answers a fetch for a download (`Content-Disposition: attachment`) with a `ReadableStream`. The page pushes data to the worker over a MessagePort as it gets it from the network.
> 2. Start a download of about 300 MiB.
> 3. To make it quick, set `dom.serviceWorkers.idle_timeout` to 5000.
>
> **Actual:** about 30 s (5 s with the pref) after the worker's last *event*, Firefox stops it. The response stream being read and the port messages do not count as events. The download is then finalized as complete, at 20 MiB of 300, with no `.part` and no error. The user gets a corrupt file that looks finished.
>
> **Expected:** either the worker is kept alive while one of its responses is still being read by a download, or the download is marked failed when its source goes away.
>
> **Workaround used:** the page messages the worker every 10 s for as long as the download runs.

---

## Microsoft (Windows and the Open Specifications)

For these, use dochelp@microsoft.com or the "Windows Open Specifications" tag on
Microsoft Q&A. UP-41 and UP-42 are product behaviour, so the Feedback Hub (or
the same channel, framed as a question) applies.

### UP-38. MS-RDPBCGR 2.2.8.1.2: the fpInputHeader and eventHeader bit diagrams are drawn least significant bit first

- **Status:** to file (spec feedback). No erratum was found on the MS-RDPBCGR
  errata page by web search. The page for 2.2.8.1.2 was updated 2026-11-24 and
  still draws `action | numEvents | flags` left to right.
- **Report:**

> **Subject:** [MS-RDPBCGR] 2.2.8.1.2 and 2.2.8.1.2.2: bit-field diagrams of fpInputHeader and eventHeader read as most-significant-bit first give the wrong layout
>
> **Document:** MS-RDPBCGR, the current version on learn.microsoft.com.
>
> **Sections:** 2.2.8.1.2 (TS_FP_INPUT_PDU, fpInputHeader) and 2.2.8.1.2.2 (TS_FP_INPUT_EVENT, eventHeader).
>
> **The text:**
> - The fpInputHeader diagram shows `action (2 bits) | numEvents (4 bits) | flags (2 bits)` from left to right.
> - The eventHeader diagram shows `eventFlags (5 bits) | eventCode (3 bits)`.
>
> **The problem:** elsewhere in the Open Specifications, bit diagrams put the most significant bit at position 0 on the left (for example ACCESS_MASK in MS-DTYP). Read that way, these diagrams put `action` in the two high bits and `eventCode` in the three low bits. The wire is the other way round:
> - The text of 2.2.8.1.2 itself requires a slow-path first byte of 0x03 to mean FASTPATH_INPUT_ACTION_X224 (3), so `action` is the low two bits.
> - The annotated example's first byte 0xc4 decodes as flags 3, numEvents 1, action 0.
> - The event header 0x20 is a mouse event: eventCode 1 in the high three bits.
>
> **Request:** redraw both diagrams most significant bit first (`flags | numEvents | action`, `eventCode | eventFlags`), or state the bit positions or masks in the field descriptions.

### UP-39. MS-RDPBCGR 2.2.14: Windows measures the round trip only for a client that sends Client Multitransport Channel Data; its first result and averageRTT mislead

- **Status:** to file (spec feedback, or a question). This was measured, and
  is reproducible with FreeRDP.
- **Report:**

> **Subject:** [MS-RDPBCGR] Auto-detect: RTT Measure Requests are sent only to clients that send TS_UD_CS_MULTITRANSPORT; undocumented
>
> **Servers:** Windows 10, Windows 11, Windows Server 2019 and Windows Server 2025, as installed (2026-11-17).
>
> **Observation 1:**
> - A client whose GCC client data does not include Client Multitransport Channel Data (2.2.1.3.8) gets bandwidth measurements only. In a 50 s session: 7 to 30 bandwidth measurements, 0 RTT Measure Requests, 0 Network Characteristics Results. This is the same with connectionType LAN or AUTODETECT.
> - With that block added, with flags 0 (no multitransport), the server sends RTT Measure Requests and Network Characteristics Results at once: for example 4 and 4 in 20 s. No Initiate Multitransport Request follows.
> - FreeRDP always sends the block, which is why FreeRDP sees round trips.
> - Sections 2.2.14 and 3.x describe connect-time and continuous auto-detection without this condition. Please document it, or say whether it is intended.
>
> **Observation 2:** the server's first Network Characteristics Result arrives before its first RTT Measure Request. It reports 5 ms and 10000 kbit/s whatever the link: with 120 ms added, it stood for 16 s.
>
> **Observation 3:** after that, `averageRTT` starts from the initial 5 ms and moves by a fraction per measurement. It read 11, then 21 ms where `baseRTT` said 133, then 122 ms, so it is not the "current average" that 2.2.14.1.5 describes.
>
> **Observation 4:** an idle Windows session sends RTT requests only inside bandwidth measurements, ahead of its pictures: 5 requests in 127 s, with silences of 60, 33 and 22 s. Its Heartbeat PDUs (2.2.16.1) do come every 1 to 2 s.
>
> **Request:** document the precondition for RTT measurement, the meaning of the first result, and how `averageRTT` is computed.

### UP-40. MS-RDPEA: Windows sets up sound only for a client that also takes part in device redirection

- **Status:** to file (spec feedback).
- **Report:**

> **Subject:** [MS-RDPEA] Windows sends no Server Audio Formats unless the client also joins rdpdr (MS-RDPEFS); undocumented dependency
>
> **Servers:** Windows 10, Windows 11, Windows Server 2019 and Windows Server 2025.
>
> **Observation:** a client that names `rdpsnd` (and opens AUDIO_PLAYBACK_DVC and AUDIO_PLAYBACK_LOSSY_DVC), but not `rdpdr`, never receives a Server Audio Formats and Version PDU (2.2.2.1), whatever plays.
>
> When the client also names `rdpdr` and completes MS-RDPEFS initialization (Client Announce Reply, Client Name, a General Capability Set, and a Device List Announce of no devices), the formats come once something plays.
>
> FreeRDP's client enforces "rdpsnd requires rdpdr to be registered" (`client/common/cmdline.c`). MS-RDPEA 1.5 and 3.x say nothing of this.
>
> **Request:** document the dependency, or say whether it is intended.
>
> Also seen: on a silent desktop, the formats come only once something plays.

### UP-41. Input sent within about 170 ms of a Display Control resize is dropped

- **Where:** Feedback Hub, or the Open Specifications channel as a question
  about MS-RDPEDISP and MS-RDPEGFX.
- **Status:** to file (low).
- **Report:**

> **Title:** After a DISPLAYCONTROL layout change, mouse input sent in the first ~170 ms after RDPGFX ResetGraphics is lost
>
> **Server:** Windows 11 (lab VM, 2026-12-08).
>
> **Observation:**
> - The server sends ResetGraphics 30 to 60 ms after the layout PDU, then keeps changing to the new desktop. Its first picture of the new desktop comes 48 to 230 ms after the reset.
> - Of 37 taps sent while a desktop went from 1120 x 1498 at 175 % to 2240 x 2996 at 350 %, 11 were never seen by the application, all sent within 169 ms of the reset.
> - None of the 18 taps sent later was lost, and none of 5 on the way back.
> - GNOME Remote Desktop sends ResetGraphics only once the change is done, and loses none.
>
> **Expected:** input after ResetGraphics applies to the new desktop, or is applied once the change completes. Alternatively, document when a client may send input again.

- **Workaround in remo:** on a touch screen, presses wait 400 ms after a resize
  (`TOUCH_SETTLE_MS`).

### UP-42. Format List answered before the session clipboard has taken the offer

- **Where:** Feedback Hub, or the Open Specifications channel about MS-RDPECLIP
  2.2.3.2.
- **Status:** to file (low). It matters only at machine speed.
- **Report:**

> **Title:** RDP clipboard: pastes of new copies 15 ms apart paste the previous copy; the Format List Response comes before the clipboard holds the new offer
>
> **Server:** Windows Server 2025.
>
> **Observation:**
> - Six texts were offered and pasted within 100 ms, waiting for each Format List Response (2.2.3.2) before the paste chord.
> - The application got the first text every time. The server requested only the first offer's data.
> - With 1.5 s between pastes, every paste is right.
>
> **Expected:** once the Format List Response is sent, a paste gets the newly offered data.

---

## Ubuntu

### UP-43. GNOME Remote Desktop 46.3 starts before GDM and never hands over (SC-2)

- **Where:** https://bugs.launchpad.net/ubuntu/+source/gnome-remote-desktop/+filebug
  (an SRU request for noble).
- **Already reported:** fixed upstream.
  - Upstream issue #272, "Sometimes Remote Login cannot make handover to GDM
    login screen" (closed), was fixed by MR !387, "daemon-system: Watch for gdm
    bus name before acquiring proxies" (merged 2026-03-14, commit [55f97649](https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/commit/55f976492a7f2e6fb9b7ef011df46888d5f6b9ce)).
    The fix is in 50.0 and later and on the gnome-50 branch.
    https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/work_items/272
    https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/merge_requests/387
  - Launchpad: no bug found for noble. Searched `gnome-remote-desktop` (Ubuntu)
    for "GetManagedObjects" and "handover"; the hits are other problems on
    50.2.
- **Status:** to file (SRU request).
- **Report:**

> **Title:** [noble] Remote Login takes no sign-in after boot: GNOME Remote Desktop starts before GDM (fixed upstream by MR !387)
>
> **Release:** Ubuntu 24.04, GNOME Remote Desktop 46.3 (lab VM, 2026-11-16).
>
> **Impact:** after a boot, no RDP client can sign in through Remote Login. The client is accepted by the system daemon and waits for a redirect that never comes. FreeRDP 3.33.1 is ended by the server with ERRINFO_LOGOFF_BY_USER. The same client works against Fedora's GNOME Remote Desktop 51.
>
> GNOME Remote Desktop starts about a second before GDM. Its query of GDM's displays is refused (`Error calling GetManagedObjects() when name owner ... came back`), it reads them only when GDM's name appears, and it then tells every greeter `No connection waiting for handover`.
>
> **Test plan:** boot, then connect with any RDP client to Remote Login. It should reach the GDM greeter. Restarting `gnome-remote-desktop.service` after GDM is up mends it, which shows the cause.
>
> **Fix:** upstream commit 55f976492a7f2e6fb9b7ef011df46888d5f6b9ce (MR !387), in 50.0 and later.
>
> **Where problems could occur:** the system daemon's start-up and GDM proxy acquisition.
>
> **Workaround:** order the service after GDM (`After=gdm.service`), or restart it once GDM is up.

### UP-44. GNOME Remote Desktop 46.3 ignores a requested scale, then reads presses at twice their place (SC-41)

- **Where:** Launchpad, `gnome-remote-desktop` (Ubuntu).
- **Status:** needs investigation. It is not known whether a size change alone
  causes it, and the 46.3 code was not read.
- **What was seen** (Ubuntu 24.04, GNOME Remote Desktop 46.3, through
  MS-RDPEDISP):
  - A desktop asked for at 175 % is given the pixels at a scale of 1, so
    everything is smaller.
  - After 2240 x 2996 at 350 %, then back to 1120 x 1498 at 175 %, which the
    server confirmed: a tap sent at (560, 426) was read by the guest's browser at
    (1119, 852), twice its coordinates and clamped to the desktop. 2 runs of 2.
  - Taps before the change back landed right.
- **Before filing:** check whether 50.x upstream behaves the same. Fedora's
  51.0 takes the scale. If upstream is fine, an SRU is unlikely; report it only
  if it reproduces with a plain resize too.

---

## Fedora

### UP-45. `freerdp` 3.34.2-1.fc45 carries UP-01: ask for the revert

- **Where:** https://bugzilla.redhat.com, product Fedora, component `freerdp`
  (versions 45 and 44).
- **Already reported:** not found. The 15 newest `freerdp` bugs were checked; there
  are only release notices and CVEs. Bodhi:
  - freerdp-3.34.2-1.fc45 is stable (2026-12-08).
  - freerdp-3.34.2-1.fc44 is in testing.
  - The spec file has no patches.
- **Status:** to file.
- **Report:**

> **Summary:** freerdp-3.34.2: server-side clipboard (and other static channels) dies at the first client message over 1600 bytes; please backport upstream's revert ad1dbac0
>
> **Version:** freerdp-libs-3.34.2-1.fc45 (and fc44 in testing).
>
> **Steps:**
> 1. Run GNOME Remote Desktop (or KRdp) with any RDP client and clipboard sharing on.
> 2. Copy a text of about 1000 characters on the client and paste it in the session.
>
> **Actual:** the server logs
> ```
> [ERROR][com.freerdp.utils.ChannelPduTracker] - [ChannelPduTracker_poll]: totalLength 1600 changed to 974 midway, discarding
> [ERROR][com.freerdp.channels.cliprdr.server] - [cliprdr_server_thread]: CheckEventHandle failed with error 13!
> ```
> and the clipboard is dead for the rest of the connection.
>
> **Expected:** as with 3.34.1.
>
> **Upstream:** https://github.com/FreeRDP/FreeRDP/issues/14538, fixed on master by ad1dbac0a175c85d9158c8322167ce84369500e2 (reverts [bea74d6847](https://github.com/FreeRDP/FreeRDP/commit/bea74d6847ce868d3b9bb0de421e78beea8c0a84); touches only `libfreerdp/utils/channel_pdu_tracker.c`), milestone 3.35.0, not yet released.
>
> **Workaround:** `dnf versionlock` freerdp-libs and libwinpr at 3.34.1.

### UP-46. nodejs segfaults at the first `Intl.Segmenter` without nodejs-full-i18n

- **Where:** bugzilla.redhat.com.
- **Already reported:** yes.
  - RHBZ 2548696, "NodeJS 24 segmentation fault when Intl.Segmenter is invoked
    without Full I18n present" (NEW, Fedora 44).
  - Earlier: 2463464 (nodejs22, F43, CLOSED) and 2418608 (nodejs22, rawhide,
    CLOSED).
- **Status:** filed. remo's record (found by `make ci` on 2026-11-07 in a Fedora
  45 container) does not name the nodejs version. Optional comment on 2548696,
  once the version is known: "also on Fedora 45 with nodejs<N>".
- **Workaround in remo:** `tools/ci/Containerfile` and the workflow install
  `nodejs-full-i18n`.

---

## SolidCraft

### UP-47. On X11, a stored window position is restored unchecked, off screen (SC-44)

- **Where:** https://github.com/tangency-labs/solidcraft/issues
- **Already reported:** not found.
  - Searched "window position", "off screen", "app.ron window", "restored window
    position X11", "window outside screen", "negative window position".
  - #19251, "Weird behavior, wrong monitor", is about Windows.
  - PR #23477 (the opt-in own window runner) says it clamps the restored place
    to the monitors, as eframe does. remo read that the fit is compiled for
    Windows only on the default path. Check that again before filing.
- **Status:** needs investigation, together with UP-18.
- **What was seen** (SolidCraft 0.61.0, winit 0.30.13, as an X11 client under
  Xwayland, GNOME 51 remote session):
  - The settings file held the main window's position as -4052,0, X's own word
    for where the window was.
  - The window was created there with `USPosition` and never moved by X, so it
    took no clicks.
  - Removing the stored position mended it.
  - The program's Wayland backend (`SOLIDCRAFT_WAYLAND=1`) stores no position
    and was not affected.
- **Draft report:**

> **Title:** Linux/X11: the main window's stored position is restored without checking it against the monitors (window off screen, takes no input)
>
> **Version:** 0.61.0, Linux, GNOME on Wayland, the app running under Xwayland.
>
> **What happened:** after a session in which the monitor scale changed, the stored position was -4052,0. Every start then made the window at that position. The window manager drew it on screen, but X kept it off screen and the window took no clicks. Removing the position from the settings mended it.
>
> **Expected:** a restored position outside every monitor's work area is moved inside it, as on Windows, or not restored.

---

## Appendix: looked at and not proposed

These were attributed to other projects in remo's records, but are by design,
already known, too thin to file, or of unclear ownership.

| Project | What | Why not proposed |
|---|---|---|
| Chromium | Chrome on Android fires `resize` on the window when only the visual viewport changes (the keyboard) | Known: crbug.com/1353728 is the tracking bug for the on-screen keyboard viewport change. Its companion intent proposed to stop firing `resize`. Not a new report. |
| Chromium | Reserved shortcuts (Ctrl+W and others) are not delivered to pages outside full screen | By design (crbug 41081444, 40501396; deliberate since Chrome 4). remo uses full screen with Keyboard Lock. |
| Firefox | macOS ISO key swap | remo's design cites Mozilla bug 1755096 as where Firefox swaps the keys back. That was not measured, and the bug reads UNCONFIRMED (last changed 2022-03-19). Nothing to report unless Firefox is checked on an ISO Mac keyboard. |
| Firefox | `KeyboardEvent.code` for the arrow keys is `Convert`, `NonConvert`, empty and `NumpadEnter` in a browser inside an xrdp session (SC-21) | Owner unclear. xrdp's X server uses XFree86 keycodes (rules base, model pc104), and Firefox maps hardware keycodes as evdev. `key` is right. Needs a look at Chrome in the same session before deciding between xrdp and Firefox. |
| GNOME (Mutter or Firefox) | At 150 %, presses read 1 to 2 px up and left (SC-27) | No single rounding rule fits the ten samples; owner unclear. |
| GNOME Remote Desktop | System mode leaves greeter sessions behind (20 sessions, 879 processes, 28.7 GB on 2026-10-30) | Condition unknown. Possibly related to #318, "Failed NLA reconnect leaves orphaned GDM greeter holding screen lock" (open). Needs a reproduction. |
| GNOME Remote Desktop | An empty client Format List leaves the server's selection as it was | Consistent with the code (`grd_clipboard_update_server_mime_type_list`). Arguable, not a bug. |
| GNOME Remote Desktop | No Format List for a copy offering none of its 11 types; it drops what it fetched at every client Format List | A Format List means the clipboard changed, so this is reasonable. remo adapted. |
| GNOME Remote Desktop | Sends no Set Error Info; re-creates every surface for any layout, unchanged ones included; ignores RDPGFX queueDepth | Allowed by the specifications. Maybe worth a feature request one day. |
| GNOME Remote Desktop | Sends PTR_DEFAULT only for cursors over 384 px | By design (RDP's maximum). |
| FreeRDP | SIMD and portable colour conversion round differently | Known trade-off; remo forces the portable path in its oracle. |
| Microsoft (MS-RDPEGFX, MS-RDPRFX) | The Progressive worked example differs from the equations by one in places | No section or values recorded. Too thin to file. |
| Microsoft (Windows) | H.264 SPS says full range with no colour description | Legal: MS-RDPEGFX fixes BT.709. The client-side problem is Chrome's (UP-31). A colour description would be kind, but nothing is wrong. |
| Microsoft (Windows) | Files a client copies show as FileGroupDescriptorW with no FileContents in the session (SC-30) | Possibly how RDP's virtual files work over OLE (delayed rendering). Needs a Windows-side check with a native client first. |
| Microsoft (Windows) | 30 fps cap (DWMFRAMEINTERVAL); AES-GCM chosen whatever the client prefers (SC-34) | By design and configurable; Schannel's suite order is its own choice. |
| Microsoft (Windows) | Sound breaks for seconds during a large upload (SC-36) | Open in remo; not attributed. |
| xrdp | A text that takes over about 1 s to upload is pasted as nothing (SC-37) | Whose wait it is is unknown; next step is to read `sesman/chansrv/clipboard.c`. |
| xorgxrdp | A 32 bpp cursor with alpha is sent with an all-zero AND mask (SC-14) | MS-RDPBCGR says nothing about alpha; Windows and GNOME Remote Desktop differ. remo reads alpha first. Not a clear bug. |
| Xfce, libXcursor | The pointer keeps the size the session was born with (SC-15) | `CursorThemeSize` 0 lets libXcursor size from the screen; by design. Set a size in Xfce. |
| ring (Rust crate) | Accepts RSA moduli from 2041 bits (rounds to octets) | A stated property, documented in remo; not a bug report. |
| NVIDIA | NVENC encodes H.264 only up to 4096 pixels a side on testhost's GPU; kernel module mismatch after a driver update | Hardware limit and host administration; not bugs. |
| GNOME Remote Desktop | `CAP_VERSION_106_ERR` (0x000A0601) advertised | An earlier MS-RDPEGFX revision's value, handled by everyone; not a bug. |
