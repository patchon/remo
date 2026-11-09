# When the clipboard button shows

Decided 2026-10-29, the maintainer's ask, of Appearance's Clipboard settings
on the bar: the setting renamed Always show clipboard on the bar, the button otherwise showing only pasted items as it does, and no shortcut to the clipboard settings on the bar, then a setting to choose between files and control characters only, and text, images and the rest too.

## What was there

The clipboard button (`#clipboardMarker`) showed only while it had something
for the person to act on: the remote's files on their way here or held here,
this computer's on their way there, or control characters kept with text
coming here. Clipboard settings on the bar (`barClipboard`, a switch, off by
default) kept it on the bar always and put the clipboard's settings in its
box; without it the box ended in a Clipboard settings button opening the
session window there.

## The rule

- **Show the clipboard button**, a choice of three in Appearance in both
  windows, this browser's (`barClipboard`):
  - **For files** (the default, nothing stored): as before, files on their
    way or held, this computer's on their way, and control characters kept.
  - **For every copy** (`copies`): also when anything is copied on the
    remote desktop, a text, an image or files, with its dot, until its box is
    opened; then it goes when the box closes, unless the reasons above keep
    it. A copy is the remote clipboard's known content changing to the
    remote's (`remoteClip`): a server's list, a text, an image or files
    brought here. A redirect or the session's end forgets it.
  - **Always** (`always`): on the bar all the time.
  `clipboardButtonShown({ show, files, sending, kept, unseen, open })` is the
  one rule, and its box keeps it while open.
- **The box is the same in all three**: what is on the remote clipboard, with
  Save and the row to drag for files, and the warning while control
  characters are kept. The clipboard's settings never move into it, and its
  Clipboard settings button goes: the bar's Settings opens them, one click
  away. The settings live in the session window's Clipboard alone
  (`homeClipboard`).
- **What is stored**: nothing for For files, `copies` or `always` when chosen.
  An older build's `true`, settings on the bar, reads as Always, so a button
  that was always there stays.
- The dot of a copy not yet seen is the files' dot (`data-copy="unseen"`
  beside `data-files="waiting"`), and the button's explanation names it.

## Revised the same day

The maintainer, once it was built: the button went when its box closed,
though the remote clipboard still held the copy. Kept until the clipboard is
emptied, it would differ from Always only before the first copy, which the
maintainer saw too (both choices together made no sense).
What sets it apart is that it shows only while something is new, so:

- **For new copies** is the middle choice's name (`copies` still), saying
  that it comes for a new copy and goes once seen.
- **Always** carries the dot as well: a copy not yet seen marks it, as files
  waiting do in every choice. Only For files has no dot for a copy, its
  button not being there for one.
- **A ?** on a heading of its own, **Clipboard button**, under Session bar in
  both windows' Appearance, says what the box shows and what each choice
  does, in one rule's words (`clipShowHelp` in `store.mjs`). It names the
  row's drag into a folder only where a row drags (`dragsFilesOut`:
  Chromium), and Save alone elsewhere (R2-23 of
  `docs/audit/2026-11-06-release-review/`).
- **The button's tooltip** said a click changes the direction or turns
  sharing back on, which its box no longer does: it says a click shows what
  is on the remote clipboard and that Settings, under Clipboard, changes how
  it is shared; Paused, that it is turned back on there. The connection
  without a clipboard is told to turn Share clipboard on in its settings,
  where it said Options, and files waiting are waiting here to be saved,
  where they were in the clipboard popover. The box's opening no longer
  reaches for the direction's choices, which are not in it.

## Confirmed

By the maintainer in a live session on testhost's deployment (2026-10-29):
the clipboard box, and the dot under For new copies.

## Not chosen

- **A switch for Always and a second choice under it.** Always makes the
  second meaningless; one choice of three says the same with nothing to
  hide.
- **A copy keeping the button for good.** With every copy showing it, it
  would be on the bar from the first copy on, Always under another name.
- **Two choices, For files and Always.** For new copies is the one that is
  there only while something is new, which neither of the others is.
