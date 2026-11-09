# Files through the clipboard, made clear

Asked for by the maintainer 2026-10-23 (DEC-033 in `docs/audit/2026-10-22-overnight/`)
after trying both directions: the concepts made perfectly clear to users.
What confused them: where a drop pastes, that a terminal shows `^V` for it, and how to
get files copied on the remote desktop onto this computer at all.

The page's words follow `docs/design/2026-10-19-wording.md`. Each text below is the
text the page shows; the code holds it in one pure helper in `static/input.mjs`.

## 1. A drop says where it pastes, and Shift clicks there first

RDP sends no window list in a full desktop session, so the page cannot know which
remote window lies under the pointer, or draw a border around it
(`docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md`, 1). A drop pastes into
the remote window that has the keyboard focus, the one last clicked.

- The overlay (`dropHintText`) says so, with what Shift does, while a drop pastes:
  - Title: "Drop to paste into the remote window you last clicked"
  - Line: "Hold Shift as you drop to click where you drop first"
  The lines for a drop that does nothing are as before.
- **Shift as the drop lands** (the `drop` event's `shiftKey`, UI Events 5.3.1, which
  DragEvent inherits from MouseEvent) makes the page click once where the drop landed
  before it offers the files: a move to the point, the left button pressed and let go,
  through the input queue as any click, mapped through `OneCanvas.pointer` as any
  pointer. The click focuses the window there, so the paste that follows goes to it.
  Only on Shift: a click does whatever a click on that spot does, which the person asks
  for by holding it. Not in Use all screens, where a drop stays refused.
- Ctrl+V is a paste in file managers and most applications, but a terminal types `^V`
  for it and pastes with Ctrl+Shift+V. The page cannot tell which application has the
  focus, so it keeps Ctrl+V and says so where the person reads about the remote
  clipboard (section 3).

## 2. Files copied on the remote desktop say how to get them

A web page cannot put files on this computer's clipboard (the Clipboard API writes
text and images only), so a copy of files on the remote desktop can only be
downloaded.

- The clipboard popover's files box, for a remote copy of files:
  - Title: "N files copied on the remote desktop, 136.7 KiB" (1 file: "1 file ...")
  - Names, as before.
  - Line: "Download saves them to this computer. They cannot be pasted here, since a
    browser cannot put files on this computer's clipboard."
  - Buttons: "Download" (was Save) and "Dismiss".
- The bar's notice when such a copy arrives: "Files copied on the remote desktop are
  ready to download from the clipboard button" (one phrase, as the bar's lines are).
- While such files wait to be downloaded or dismissed, the bar's clipboard marker
  carries a badge (`data-files="waiting"`, a dot in the accent colour at its corner),
  and its title ends "Files copied on the remote desktop are waiting to be downloaded."
  The badge goes at Download, Dismiss, a newer copy on either side, a redirect and the
  session's end.

## 3. The popover says how pasting on the remote desktop works

Under "On the remote clipboard" (the summary), while the remote clipboard holds what
this computer offered (a paste or a drop), one line:
"Paste it on the remote desktop with Ctrl+V. In a terminal, use Ctrl+Shift+V."

**Withdrawn 2026-11-04** at the maintainer's word: the page cannot know how a
person pastes there (a Mac's Cmd, a terminal's Ctrl+Shift+V, keys of their
own), so it names no keys and leaves that to them. Without its keys the line
would only repeat the summary above it, so it went whole (`remotePasteLine`,
`#barRemoteClipPaste`), and with it the Sharing ?'s paragraph on a terminal's
paste (`clipboardHelp`, which no longer takes the platform).

## 4. Downloaded files can be dragged into a folder

Chrome lets a page offer a file for a drag out of the browser with the `DownloadURL`
drag data (`mime:name:url`, set in `dragstart`), which the operating system's file
manager then fetches. The spike (2026-10-23, the maintainer, Chrome on macOS): a chip
with a `blob:` URL and one with a `data:` URL both landed in Finder; macOS asked once
whether Chrome may write to the folder, its own privacy prompt. The maintainer chose
"Download, then drag": a drag needs the file whole in the browser when it starts, and
a remote copy is fetched only when asked for.

- Download works as before. Once a file is downloaded, its row in the files box is
  draggable (`draggable`, and `dragstart` sets `DownloadURL` to
  `application/octet-stream:<name>:<blob URL>`, the name `downloadFileName`'s with any
  `:` made `_`, since the drag data's fields are separated by colons), and the box's
  line reads "Downloaded. You can also drag them into a folder." A folder's entry is
  not draggable; its files are.
- Only in a Chromium browser (`navigator.userAgentData` present): Firefox and Safari
  take no `DownloadURL`, so there the rows are not draggable and the line says
  "Downloaded." alone.
- The downloaded files are held, their blob URLs alive, until Dismiss, a newer copy on
  either side, a redirect or the session's end, which revoke them
  (`URL.revokeObjectURL`); `MAX_DOWNLOAD_HELD_BYTES` (256 MiB) still bounds what is
  held.

## Desk checks

1. Drag files over the remote desktop: the overlay's two lines.
2. Click a Files window, then drop on another window: the files land in the one
   clicked. Drop again holding Shift on the other window's empty space: they land there.
3. Copy files on the remote desktop: the notice, the marker's badge, the popover's
   title, line and Download. Download them: the badge goes.
4. After a drop, the popover's line about Ctrl+V and Ctrl+Shift+V (withdrawn 2026-11-04, section 3).
5. In Chrome, after Download, drag a file's row into a Finder folder: it lands there.

## As built (2026-10-23)

- Section 1: `dropClicks(shiftKey, takes, onPicture)` clicks only for a drop on the
  picture itself (a point on the black around it maps to the picture's edge, where a
  click could reach GNOME's top-left hot corner) and only for a drop carrying files.
  `clickWhereDropped` sends `pointerCoords`' point as a move, then the left button's
  press and release through `pressButton`/`releaseButton`, ahead of the offer.
- Section 2: a newer copy on either side takes the whole files box away, waiting or
  downloaded, as core drops the remote's list then (the files design's decision 5); a
  save under way that it stops says "clipboard: a newer copy replaced the files; the
  save was stopped". The badge is an accent dot ringed in the card colour.
- Section 4: rows appear as files finish downloading and replace the names line; the
  blob URLs are held in the offer and revoked when it goes (Dismiss, a newer copy, a
  refused save, a redirect, the session's end), no longer a minute after the click.

