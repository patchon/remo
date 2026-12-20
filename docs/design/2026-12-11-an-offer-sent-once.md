# An offer sent once

Decided 2026-12-11, from the diagnosis of a paste that cut the sound
(`docs/design/2026-12-11-a-paste-that-cuts-the-sound.md`, 3.3): with Sync
automatically on, a text copied on this computer crossed to the remote
desktop twice, once when the page offered it by itself and once more at the
paste.

## 1. What was found

- **Measured in the maintainer's session** (testhost's journal, the page's
  own counters, 2026-12-11): two uploads of about 165 KiB, 55 s apart, at
  09:45:26 with no paste's redraw and at 09:46:21 with one. That the two
  were the automatic offer and the paste's own is inferred, from the code
  below.
- **Read in the code.** In Chrome's automatic mode the page offers a copy as
  it gets the focus (`clipboardchange`, then the automatic offer), and the
  paste chord's paste event offers the same text again; a second paste of
  one text offers it again too. Nothing on that path asked whether the text
  was already offered, and core's echo rule compares an offer only with what
  the remote desktop last delivered, never with its own offer still held.
  Every offer sent is a new Format List (MS-RDPECLIP 2.2.3.1).
- **GNOME Remote Desktop drops its copy at every client Format List**: it
  aborts its requests and forgets what it fetched of the client's clipboard
  (`grd-clipboard-rdp.c`, read in 51.0, lines 1015 to 1022), and asks
  for an offered text as the list arrives, so each list uploaded the whole
  text again, and the paste's keys waited for the second upload.

## 2. What the specification says

A Format List says that the sender's clipboard changed and which formats it
now holds (MS-RDPECLIP 1.3.2.2, 2.2.3.1, 3.1.5.2.2). An offer of the very text
the remote clipboard already holds from us is no change, so sending no list
for it keeps to the protocol: the earlier list, its answer (2.2.3.2) and the
server's requests (2.2.5.1, answered by 2.2.5.2) all stand. Nothing asks a
client to announce the same contents twice, and no answer names a request,
so the earlier offer serves any later request for its format.

## 3. The rule

**Only a paste that may find the remote clipboard holding its text from us
already can be found so.** The first version of this change held every offer
equal to the one core holds offered, and the change's review (2026-12-11,
four reviewers, each finding checked by another) found three faults in it:

- **A copy the server does not announce.** GNOME Remote Desktop sends a client
  no Format List for a copy on the remote desktop that offers none of the
  eleven types it knows (`grd-session.c`, 51.0, lines 1172 to 1215:
  text/plain, text/plain;charset=utf-8, UTF8_STRING, text/html, image/bmp,
  image/tiff, image/gif, image/jpeg, image/png, text/uri-list and
  x-special/gnome-copied-files, the last of which a copy of files alone
  strips), and takes the desktop's selection back only at a client's Format
  List (`grd_session_set_selection`, reached from `update_server_format_list`
  alone). After such a copy, a new copy here of the text core held was still
  offered, sent nothing, and the remote clipboard kept the copy it never
  announced until another text was offered. Shown by a core test.
- **An answer that went late.** The late text's workaround
  (`docs/design/2026-11-24-a-text-that-arrives-late.md`) sends a late answer's
  last chunk behind the paste's keys; with no new request of the server's in
  `END_SETTLE`, it reaches a server that stopped waiting and holds no copy,
  though the remote clipboard is still ours. Every later paste of the text was
  still offered, let its keys go at once, and the application's request had
  the whole text cross again, late again.
- **The few milliseconds after the server's answer.** GNOME Remote Desktop asks
  for an offered text 5 to 6 ms after it answers the list. A paste in that gap
  read the list answered with nothing leaving and let its keys go ahead of the
  text it had yet to ask for.

So:

**The page** marks the paste hold's offers (`again`) while automatic mode
reads this computer's clipboard (`autoReading`: its permission granted, the
login's channel there, toward the remote desktop): automatic mode offered
the copy as it was made, or as the page got the focus, so the paste event's
offer of it may be that offer again. A copy automatic mode heard is sent
unmarked, since a copy made here makes the remote clipboard ours anew, and so
is every offer in a session without automatic mode, where the page cannot
tell a copy made here from a second paste of one copy: there a second paste
sends the text again, as before this change. The mark goes only when set, so
every other offer is the call it always was.

**The wasm** compares a marked text with the text core holds offered, as the
session loop last said it (`Link::text_offered`, told after every turn and
forgotten at a redirect and at the session's end): a text within a slice in
the call (`share_clipboard_text_again`), a large one as each piece is read
(`paste::prepare`'s `offered`, asked once after the first breath). A marked
image is offered as `ClipboardImageOffer::offered_again`. It reports
`{ kind: 'offer', outcome: 'still-offered', …, leaving, answered, asked }`:
`leaving` by the loop's one rule for an answer still leaving
(`clipboard_leaving`: slices waiting, or a held last chunk the late-text watch
has not yet sent or found late), `answered` once the latest list is no longer
waiting for the server's answer (`RdpSession::clipboard_offer_awaits_answer`),
`asked` once the server has asked for the held offer's data since its list
went (`RdpSession::clipboard_offer_asked`). When the late text's watch sends a
chunk late behind the keys with no new request (`late.rs`'s `SendEndLate`),
the loop tells core (`RdpSession::clipboard_answer_late`).

**Core.** An offer is `ClipboardOffer::StillOffered` only when it is marked
and holds what core holds offered: pieces compared with the text held as they
came (`ClipboardTextPieces::compare_with`), against that very handle
(`ClipboardTextOffered`, an `Rc` of the one copy core keeps to answer
requests, its `Debug` printing its size alone, compared by `Rc::ptr_eq`) and
equal on the wire unit for unit by CF_UNICODETEXT's rule (LF made CR-LF, a
U+0000 ending it); or an image marked `offered_again`, equal by its sizes,
PNG, pixels and original file. A text handed over whole is never compared.
Still offered: no Format List, nothing flushed of what waits in slices, no
event; the held offer, its answer under way and a held last chunk stay as they
are, and the server's requests are answered from it as before.

- Checked after the cap, the empty text and the echo rule, so `TooLarge`,
  `Empty` and `AlreadyThere` win. Files and a clear are always sent.
- Whatever took the held offer away before makes the same text a new offer:
  a server Format List that does not cross ours (one that crosses ours
  leaves the offer: Lists that cross, in CLAUDE.md's clipboard), a direction
  that sends nothing (Paused, Only from the remote desktop), a list the
  server answered FAIL, a second Monitor Ready, a clear, an offer of anything
  else, a new session, and an answer the frontend says went late
  (`clipboard_answer_late`), until a new offer is held.
- What it costs: a marked text in pieces is compared as each piece is
  written, so the offer's own turn makes no pass over it; a small one in its
  call. An image is compared whole in its turn, its sizes first, as its echo
  digest is made.

**The paste's hold** lets a still-offered paste's keys go at `left` while
something leaves; at once with the list answered and the data asked for;
`PASTE_ASKED_MS` (150 ms) after a list answered and not yet asked for, as
after an offer sent's answer, so that GNOME Remote Desktop's request, a few
milliseconds behind its answer, holds them until its text has left; and
otherwise as after an offer sent. It matches an offer's outcome to its own
offer by the offer's place in the page's record of the remote clipboard
(`remoteClip`'s sequence): until then any offer's outcome was taken for the
paste's, so a `given-up` of the automatic offer could let the keys go before
the paste's own text was offered. Its own offer given up for a newer one, as
automatic mode's offer of the same copy gives up a paste whose pieces were
still being read when automatic mode's read came in, hands the keys to the
newer offer, whose outcome comes next (found by the same review, and older
than this change: the keys went ahead of any list of the text). The bar says
nothing of a still-offered paste; the record keeps the earlier offer as known;
Statistics' Clipboard counts it apart: `Offers: N sent, N already there, N
already offered, N refused`, and `already offered` in Images.

## 4. On real servers

- **GNOME Remote Desktop**: the copy it fetched at the automatic offer stays
  valid, so the paste is served from it; a text whose fetch took longer than
  its 4 s keeps its held last chunk, which the application's own request
  then sends at once.
- **Windows**: asks for the text only at the paste, so the text crosses
  then, once; the held offer answers it.

Measured 2026-12-11 with `live.py sound --paste-bytes 2000000 --paste-ascii
--paste-auto` (The test suite in CLAUDE.md: Sync automatically on, the copy
offered as it is made, then the paste chord), this build being the one after
the review (section 3), one run each:

| Server, build | Offers | Up from the copy to the paste's end | Of it while the paste crossed | Paste | Verdict |
|---|---|---|---|---|---|
| lab-grd-fedora, this | 1 sent, 1 already offered | 2.07 MB | 0 | whole, 0.09 s | pass |
| lab-grd-fedora, master | 2 sent | 4.06 MB | 1.99 MB | whole, 0.12 s | fails: the text crossed twice |
| lab-grd-fedora, this, 5.2 MB through 10 Mbit/s up | 1 sent, 1 already offered | 5.32 MB | 0 | whole, 0.21 s; the automatic offer's text late, its last part kept for the paste | pass |
| lab-w11, this | 1 sent, 1 already offered | 2.08 MB | 2.07 MB, at the paste | whole, 0.35 s | pass |

On the lab's LAN a second crossing of 2 MB costs little time (master's paste
crossed in 0.12 s, this build's in 0.09 s); on an upload as slow as the
maintainer's it is the whole text again before the paste's keys go, and a
text past GNOME Remote Desktop's 4 s then meets the late text's workaround a
second time.

The clipboard checks the change could touch pass on lab-grd-fedora with it,
one run each: `live.py sound --paste-bytes 5200000 --paste-ascii --up-kbit
10000` (the paste whole in 4.48 s, its last part kept), `live.py images
--big-picture --up-kbit 1000` and `live.py clipboard --away --delay-ms 40`
(back 4.6 s after the cut, the copy made meanwhile offered).

The cases the review found are held by tests and not by the lab, which
cannot time a paste into the few milliseconds after the server's answer or
make a server drop an answer: each rule was undone in turn and its tests
failed (the wasm's comparison of a text read in pieces, and of one within a
slice; the call to `clipboard_answer_late`; core's late answer, its mark on
an image and its handle identity).

## 5. Not covered

- The mark relies on the browser saying `clipboardchange` for each copy made
  here: a new copy of the very text core holds that Chrome did not report
  would be pasted as still offered, and after a copy on the remote desktop
  that GNOME Remote Desktop did not announce the remote desktop would paste
  its own. Chrome reports a copy whenever the system clipboard changes; this
  was read, not measured.
- Without automatic mode a second paste of one text sends it again.
- A request that comes more than `PASTE_ASKED_MS` after the server's answer
  lets the keys go first, as after an offer sent.
- A server that never answers the list keeps the keys `PASTE_LEFT_MS`
  (10 s), as after an offer sent.
- `leaving` is true for slices of any message, a file range's answer
  included, which only delays the keys to that message's `left`.
- A Largest text lowered after an offer makes the same text `TooLarge`, not
  still offered, since the cap is checked first, and V is kept back.

## 6. How it is checked

- Core: `remo-core/tests/cliprdr_slices.rs`
  (`the_text_held_offered_again_sends_nothing_and_leaves_its_answer_leaving`,
  `the_text_held_offered_again_keeps_its_held_end_for_the_paste`,
  `two_pastes_of_one_text_offer_it_once`,
  `an_answer_found_late_makes_the_same_text_a_new_offer`,
  `the_offer_held_says_whether_the_server_has_asked_for_it`,
  `a_text_in_pieces_compared_with_the_offer_held_is_still_offered`), and the
  handler's and the text's tests
  (`what_takes_the_offer_away_makes_the_same_text_a_new_offer`,
  `pieces_are_the_offer_held_only_when_the_wire_is` among them).
- The wasm: `remo-wasm/tests/session_loop.rs` (a pasted text and image found
  still offered and a copy made here sent, pieces compared with an offer no
  longer held sent, and a paste after a late answer sent anew, which fails
  without the call to `clipboard_answer_late`), `late.rs`, `paste.rs`,
  `events.rs`, `tests/text_browser.rs`, and `page_spellings.rs`
  (`the_page_reads_an_offer_still_offered_by_its_words`).
- The page: `pasteHold`'s and `remoteClip`'s tests and `offerWiring` (the
  page's wiring, each line it holds undone and caught) in
  `static/input.test.mjs`, the Statistics rows in `static/store.test.mjs`.
- The lab: `live.py sound --paste-bytes N --paste-auto`, which master's build
  fails, and the clipboard checks it could touch: `live.py sound
  --paste-bytes 5200000 --up-kbit 10000`, `live.py images --big-picture
  --up-kbit 1000`, `live.py clipboard --away --delay-ms 40`.
