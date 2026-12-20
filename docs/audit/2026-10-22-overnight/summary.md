# Summary — overnight engineering audit, 2026-10-22

Written 2026-10-23 at the end of the audit. `backlog.md` has every finding and its status, `changes.md` every change, and `decisions.md` the calls made on the way.

## Outcome

- **126 backlog rows**: 116 resolved, BUG-051 of them waiting for a desk check with a large cursor; 3 blocked; 5 rejected (DEC-REQ-005 the fifth, DEC-030); 2 discovered (BUG-053, PERF-002: TODO rows on the legacy bitmap path, which GNOME Remote Desktop does not use). Every P1 is resolved (10).
- **85 changes** in ten batches, built one on the next, each test-first.
- **Gate**: `make check` green on every batch and on all of them together.
- **Browser tests**, never run in the audit's first half, now run here (DEC-023): 86 pass after fixing one that was already failing (TST-013).
- **Fuzzing** in podman: a new `drdynvc` target, a working `rdpgfx_dispatch` target (it had been dead since CH-37), image seeds for `cliprdr`, and one crash found and fixed (BUG-049).

## What changed, by kind

- **Protocol correctness**: Share Control PDUs walked by totalLength in `recv_event` and at login; DYNVC_CLOSE answered; soft-sync response's Pad; surface bits' inclusive rectangle; stale DVC fragments dropped; outgoing DVC data fragmented at 1,590 bytes; Attach User Confirm's presence bit; Channel Join Confirm held to its channel; X.224 negotiation carried across the re-wrap; ResetGraphics keeps the decoded-frames count; RGB555; fast-path and static-channel compressed chunks dropped with their chain; lost Wave PDUs.
- **Resource bounds**: server file range requests capped; RDPGFX and legacy bitmap paint budgets; pointer side bound; held H.264 pictures placed by a later mapping.
- **Security and privacy**: trace dumps redact the Server Redirection body; bidi characters refused in remote file names; the login request's password wiped when it is dropped; `--server-ca` directories and empty pins refused at start-up; a detached wasm-memory view refused rather than thrown through.
- **The page**: reconnect keeps the session view, the rejoin token survives a 1006 and is forgotten at Disconnect, Cancel during the clipboard prompt, early frame reports, Use all screens' bar, popovers and resize waits at a session's end, touch state at a drop, the bar's holds and hint at a reconnect, wording for a refused NEGOTIATE and for too many files.
- **One copy of each rule**: SurfaceToSurface clipping, monitor sides, the pointer hotspot, the Desk's unserved check, the TSRequest walk, login's share-control readers, and a guard for the note/step grammar copy.
- **Tests that could not fail, made to**: TST-005 (live malformed confirm), TST-009 (AVC444 LC=3), TST-008 (paused direction), TST-010 (NTLM MIC order), TST-011 (multi-monitor size).

## Left open, and why

- **Maintainer decisions**: the producer and pointer-bound choices in DEC-012 and DEC-013. DEC-REQ-001, DEC-REQ-002, PROTO-014 (DEC-025), the ZGFX policy with BUG-007 and PROTO-006 (DEC-026) and the log bound, BUG-006 (DEC-027), were decided after the audit's report and built.
- **Through the maintainer's sign-in** (it stands in for `make live_login`, DEC-029): DEC-REQ-003/SEC-003, PROTO-003 and BUG-024 deployed together and signed in through; BUG-051 waits for a large cursor; PROTO-013 (NTLM) deployed alone and signed in through. PROTO-011 needs a Connection Broker. MsvAvTargetName (PROTO-013's third pair) is deferred.
- **Designed, not built**: PROTO-015 (a certificate alert changes the refusal text seven files hold), TST-012 (needs a hand-made TLS 1.2 server).
- **Rejected**: PROTO-007 (the spec sets no minimum), REF-013 (the two readers differ only on targets the proxy refuses), TST-001 (the maintainer needs no 32-bit test target, DEC-024), REF-011 (the timer kept as it is, the reason in its doc, DEC-025).

## Desk checks for the maintainer after a deploy

1. A reconnect after a drop whose attempt fails after opening keeps the session view and rejoins (BUG-011, the rejoin token).
2. Cancel while Connect waits for Chrome's clipboard prompt.
3. A paste of files from Explorer reaches the remote desktop (WASM-001: every file paste failed before).
4. Pictures on GNOME Remote Desktop unchanged: the legacy path, RDPGFX, the Share Control walk at login and in session (BUG-003/004/010, PROTO-004, REF-008).
5. Login still completes against GNOME Remote Desktop with each Channel Join Confirm checked (PROTO-008) and the Attach User Confirm's bit read (BUG-031).
6. Audio plays (BUG-023, BUG-022's fragmentation is inert for GNOME Remote Desktop's short replies).
7. Pick another size on the bar, then cut the connection (turn the network off for a few seconds): the reconnect lands at the picked size with no resize, and the card still shows its own (DEC-REQ-001).
8. A session on GNOME Remote Desktop shows its picture as before and never ends with "The picture from the remote desktop couldn't be read" (DEC-026; FreeRDP's compressor writes nothing the new checks refuse).

## Desk checks for the deploy of the live-server rows (DEC-029)

1. Sign in as usual: the login completes, through both of GNOME Remote Desktop's redirections (DEC-REQ-003: GNOME Remote Desktop echoes the requested protocols; no "Server Core Data echoes" failure).
2. Audio plays with audio on; with audio off, nothing changes for the person (PROTO-003: GNOME Remote Desktop no longer sets up audio playback then).
3. The picture, display resizing and the clipboard work as before (BUG-024: only Telemetry, Input and the camera enumerator are now refused; GNOME Remote Desktop's journal at debug says so).
4. A larger cursor (Settings, Accessibility, Cursor Size, at 200%) shows its own shape, not a hidden or stale one (BUG-051).

## Desk checks for the drop and the clipboard summary (DEC-031)

1. Drag a file over a Files window on the remote desktop: the overlay says a drop pastes into the active window. Drop it: it lands in that window's folder, whatever this computer's clipboard held.
2. Drop a folder and two files at once: all three arrive, the folder with its contents.
3. Set the clipboard to from the remote desktop only and drag again: the overlay says a drop does nothing, and nothing is sent.
4. Drop a file on the session bar: nothing opens in the tab.
5. The clipboard popover after a drop (files from this computer, names, progress), after copying text on the remote desktop with the mouse alone (text copied there, no size) and with Ctrl+C (with its size), and after pasting an image from this computer (its size).

## Desk checks for files made clear (DEC-033)

1. Drag files over the remote desktop: the overlay's two lines.
2. Click a Files window, drop on another window: the files land in the one clicked. Drop again holding Shift on the other window's empty space: they land there.
3. Copy files on the remote desktop: the bar's notice, the dot on the clipboard button, the popover's title, line and Download. Download them: the dot goes, the rows show, and in Chrome a row drags into a Finder folder.
4. After a drop, the popover's line about Ctrl+V and Ctrl+Shift+V.
5. On Windows, Shift held while dragging from Explorer: the source file stays (a copy, not a move).

## Desk checks for the one clipboard box (DEC-034)

1. Drag files over the desktop: "Drop to paste into the window you last clicked" and the Shift line.
2. Copy a file on the remote desktop: the bar's news (no orange, no ring) and the dot. Open the popover: the bar runs, the row arrives; drag it into a Finder folder, or Save.
3. Copy a folder of many files: the bar counts files, one zip row named after the folder, its folders inside when unpacked.
4. Copy a file over 256 MiB: the too-large line, nothing brought.
5. Drop files on the remote desktop and paste them there: the sending bar while the remote pulls them, "Sent" after; copy text: the sending line is gone.
6. The box's one sentence for text, an image and files, each way.

## Desk checks for the file transfer settings (DEC-035)

1. The box's sentences, comma-free, each way; no "cannot be pasted" line.
2. A folder of many files: the counter with sizes; cancel it, then Bring here.
3. Save with the icon: it saves, the box says Empty, and Ctrl+V on the remote desktop pastes nothing. Note how long that paste takes to give up (GNOME Remote Desktop and Mutter's source suggest up to 15 s). The cross does the same.
4. Drag a row into a Finder folder: it clears; drop a drag back on the page: it stays.
5. Preferences, Files: bundling off gives a row a file; Tar gives one `.tar` that unpacks with its folders.
6. Send files and cancel while the remote desktop pulls them: "Stopped", the remote paste fails with its message, and a later paste pastes nothing.
7. A file over 256 MiB: "<name> is too large (... is bigger than the 256.0 MiB limit)".
8. Several rows (bundling off): each row's Save icon draws (copied from the markup, which the tests' fake page does not run).

Run by the maintainer 2026-10-25: 1, 2, 3, 6 and 7 pass; for 3 a paste after a clear pastes nothing at once, with no visible wait. 4, 5 and 8 failed, and the harness reproduced two defects behind them, fixed as DEC-047: Save closed the popover (its download link's click reached the document), and a row dropped back on the page was taken for one that landed in a folder and cleared the copy. A copy of 50 files also grew the popover to the window (its rows now scroll). Not reproduced: a zip row that stayed after Save and the cross, and text copied on the remote desktop no longer reaching the box until a reload; the design's amendment says what to copy from the connection panel if it happens again. Checks 4, 5 and 8 are to run again on the deploy (the DEC-047 section).

## Desk checks for streaming big files (DEC-036)

1. In Chrome, copy a file over 256 MiB on the remote desktop and open the popover: "<name> is too big to drag (...). Save streams it to your Downloads folder." Save: the counter runs and the file arrives whole (compare `shasum -a 256` with the remote's `sha256sum`). Over the internet too, to see the speed.
2. Cancel one midway with the cross: Chrome's downloads show it cancelled and nothing is left.
3. A folder over 256 MiB: one zip (or tar, as Preferences say) that unpacks whole.
4. The same in Firefox: a cancel leaves Firefox's failed download.
5. Hard-reload the page and copy a big file: the too-large line (a hard-reloaded page has no service worker until the next load).
6. Safari: the too-large line as before.

Driven 2026-10-25 end to end in headless Chrome 157 and Firefox 158: checks 1 to 5 pass. Left for the maintainer: the real server's copy and its speed, and Safari (check 6).

The maintainer 2026-10-25: 1 (a 300 MiB file from the real server, whole; the page had to be reloaded first, the box being stuck: the DEC-035 note), 3 (a folder over 256 MiB as one archive) and 6 (Safari's too-large line) pass. The maintainer asks whether only Chrome saves large copies: Chrome, Edge and Firefox stream them; Safari keeps the in-memory path, so there the 256 MiB limit stands.

## Desk checks for the bar's plain drop (2026-10-24, DEC-037)

1. On the phone upright, drag the bar from the top to a side with either grip: the dotted outline stays beside the bar as it moves, and the bar lands where the outline was.
2. The same along an edge, and from a side back to the top or bottom.
3. Turned sideways, a drop on a side: the bar lies on the top or bottom, centred, as before.

## Desk checks for the grip at each end (2026-10-24, DEC-038)

1. On the desktop: the dots at both ends of the bar; a drag by either to any edge, the outline beside the bar and the bar landing on it; Tab through the bar meets one "Move the session bar".
2. On the phone upright: as before, both grips were there. Turned sideways with the bar on a side and the window just too short for the column (the address bar showing), the bar lies down rather than standing with the far grip past the pill's bottom.

## Desk checks for the drop as one model (2026-10-24, DEC-039)

1. In Chrome's device mode at Pixel 9 (reload once it is on, so the page reads it as a touch screen; and once without, for desktop sizing): the far grip inside the pill at 412 px wide; sideways, the bar stands on a side and a drag down the side keeps it there, then along the bottom lands it where it is.
2. On the phone upright: dragged from the top to a side with either grip, the outline stays in the middle of the side and the bar lands there. Along the top, where you drop it.
3. On the phone sideways with the address bar showing: a stored side lies along the top or bottom, centred; a drag to a side lands on the top or bottom by where the finger is, where the bar is along it, never jumping.
4. On the desktop: a drag to a side lands where dropped; the popovers open under or beside their buttons as before (now placed against the bar).
5. A drag the browser cuts short (a system gesture on the phone) lands where the outline was rather than snapping back.

Reported by the maintainer from the phone on the deployed build (2026-10-24): it works on the phone, and works well. Checks 1 and 4 (Chrome's device mode, the desktop) are not reported.

Driven 2026-10-25 in headless Chrome 157 over the served page files: checks 1 and 4 pass, device mode at Pixel 9 both as a touch screen and with a mouse, and the desktop drags landing on the ghost. All five reported or driven.

## Desk checks for a streamed Save whose worker is gone (2026-10-25, DEC-040)

1. In Chrome, Save a copy over 256 MiB with ranges slow enough to watch (over the internet), open DevTools, Application, Service Workers, and press Stop: within 10 s the box says "The download stopped before the end. A file it left in your Downloads folder is incomplete." and the download shows failed.
2. In Firefox, the same from about:debugging#/runtime/this-firefox (Unregister stops the worker): the box's line, and the truncated file in Downloads.
3. A Save with Chrome's Ask where to save each file on: the dialog left open a minute, then answered, and the file arrives whole (the dialog is not a stall the page gives up on).

Driven 2026-10-25 end to end: checks 1 and 2 pass. Left for the maintainer: check 3, the open Save As dialog.

The maintainer 2026-10-25: check 3 (Save As) passes.

## Desk checks for the lists of choices redrawn in place (2026-10-25, DEC-041)

1. In the Display popover, Tab to the checked Desktop size and press the down arrow a few times: each step asks for its size (the dot amber, the list back at the size running until the resize lands) and the focus stays in the list, the next arrow going on from the radio reached.
2. The other lists (Direction in the clipboard popover and the connection editor, Desktop size and Direction in the card's Options, Archive format in Preferences) draw as before, their disabled rows and titles included.

Driven 2026-10-25 in headless Chrome 157: both pass.

## Desk checks for the CRC-32 (2026-10-25, DEC-043)

1. Nothing visible changes. A folder copied on the remote desktop and saved still unpacks whole (`unzip -t` passes), which is each entry's CRC right.

Driven 2026-10-25 end to end: an in-memory zip of three files in two folders passes `unzip -t`.

## Desk checks for sessions per client (2026-10-25, DEC-042)

1. From the LAN, three tabs signed in at once work; a fourth is refused before it connects, and testhost's journal names the address with "all 3 sessions for one client address are in use". Closing one tab frees the fourth within a moment.
2. The proxy's start-up line in the journal ends "64 sessions, 3 of them for one client address (the peer, or the client a trusted proxy forwards for)" with its own numbers.

Driven 2026-10-25 on the deployed proxy itself: both pass, the fourth upgrade refused with the journal line and let in once a session closed.

## Risks

- Every change was verified by tests, the browser suite and fuzzing, not against a live server. The login-path changes (PROTO-008, BUG-031, REF-008, DEAD-004) are the ones a server could disagree with; FreeRDP's server, which GNOME Remote Desktop uses, writes what the checks expect.
- The batches were built one on the next; `changes.md` lists every change batch by batch.

## Desk checks for clipboard images in more formats (2026-10-25, DEC-046)

1. Paste a transparent PNG here into GIMP on the remote desktop: transparent, as before.
2. Copy a JPEG in the remote's image viewer and paste here: the picture arrives (as PNG). The same with a GIF.
3. Paste a JPEG here into GIMP on the remote desktop: the file's own bytes arrive (its size in GIMP's image properties matches the file's).
4. With Sync automatically on, copy a screenshot here: it is on the remote clipboard without a paste; copy text on the remote desktop and back: no loop. The connection panel's Details should show the image offered once.
5. A Windows server, when one is at hand: a transparent image pasted into Paint keeps its transparency (the CF_DIBV5 path), which GNOME Remote Desktop cannot show.

Run by the maintainer 2026-10-25 (Chrome on a Mac): 1 and 2 pass (a JPEG and a GIF copied on the remote desktop arrive, as PNG, which is what Preview is handed). 4 passes: a screenshot copied here is on the remote clipboard without a paste, text copied on either side arrives, and nothing loops. 3 failed as written: after a JPEG's picture was copied in Preview and pasted on the remote desktop, `wl-paste --list-types` named `image/png` and `image/bmp` alone. The check's premise was wrong, not the remote: The maintainer chose 2026-10-25 to keep the outbound JPEG and GIF names; no code change. Chrome hands a copied picture to the page as `image/png`, whatever it was on a Mac's clipboard, and a JPEG *file* copied in Finder comes with a file-system entry and goes as a file (A1 of the files design), so no path measured hands the page a JPEG to pass through. The outbound names stay in the code (tested, and offered only when the page has a JPEG or GIF); whether to keep them for a browser that hands the original, or take them out, is the maintainer's call (TODO). 5 needs a Windows server.

## Desk checks for the clipboard box after the maintainer's run (2026-10-25, DEC-047)

1. Bundling off, several files copied on the remote desktop: Save on one row keeps the popover open, and the other rows keep their Save icons.
2. Drag the row and drop it back on the page: it stays, nothing is cleared, and a paste on the remote desktop still pastes the files.
3. A copy of about 50 files with bundling off: the rows scroll inside the box; the popover stays its size.
4. Direction "only from the remote desktop": the cross on a brought copy says "clipboard: the remote clipboard was not cleared; this direction sends nothing to it" and the row shows Bring here.
5. If a row ever stays after Save or the cross again: open the connection panel and Copy details at that moment; the activity lists each offer, its outcome and each list from the remote desktop.

Driven 2026-10-25 in a harness (headless Chrome 157, the real page over the proxy with a fake wasm): 1, 3 and 4 pass, and for 2 a real drag of the row, intercepted and dropped on the stage, leaves the row and makes no clear. Left for the maintainer: the same from a Mac, and 5 should it recur.

The maintainer 2026-10-25 (evening, from a Mac, on the deployed fix: confirmed by check 4 quoting the new refused-clear line, which only this build writes): 4 and 3 pass. Check 3 notes the bringing shows one cancel cross for the whole copy, not one a file, so cancelling it stops the whole bringing; that is its design, the cross being the copy's (`showFilesBox`, `cancelBringing`). 5 did not recur. Check 1 (Save keeps the popover open) is marked failed with no note: the harness, re-run at the real default with Clear files once saved on (scenarios `three-clear` and `fifty-clear`), shows Save keeping the popover open, each remaining row keeping its Save icon and each file downloading, only the last row's Save clearing the copy, so the failure is not reproduced. The maintainer did not recall what it looked like and chose 2026-10-25 to close it and reopen if it recurs; a likely cause, were it to return, is Chrome's Ask where to save each file being on, which `filesClearAfter` does not wait for, so the row leaves before the save is confirmed. Check 2 (a row dropped back) is marked failed from Firefox, where a row is not draggable (`DownloadURL` is Chromium's alone, `dragsFilesOut`), so the drop-back could not be performed there; the note also shows the paste confusion that files copied on the remote desktop cannot be pasted onto this computer, only saved or dragged into a folder in Chromium. The drop-back fix stands in Chrome (the driven row and the morning harness).

## Desk checks for the file settings on the bar (2026-10-25, DEC-048)

Hard-reload the page first, then a session with the clipboard shared both ways.

1. The clipboard popover ends with a Files group: the three rows of Preferences › Files, with the same values.
2. Turn Bundle several files into one off in the popover: Archive format goes, and Preferences › Files shows it off as well. Copy three files on the remote desktop and open the popover: a row a file.
3. Bundling on, pick Tar in the popover, copy a folder on the remote desktop and Save: one `.tar` with its folders.
4. Turn Clear files once saved or dragged out off in the popover, copy a file on the remote desktop, Save it: the row stays.
5. Set Direction to only to the remote desktop: the Files group goes. Both ways: it comes back.
6. On the phone: the popover scrolls down to the Files group.
7. Your call: Reconnect automatically stays in Preferences, and the file settings are a group inside the clipboard popover rather than a popover of their own (both as the design proposed).

Driven 2026-10-25 against GNOME Remote Desktop at the greeter through a proxy built from the change: 1, 2's switch and its mirror, Tar's mirror and 5 pass. Left for the maintainer: all seven on the deployed page, the copies of 2 to 4 with files.
