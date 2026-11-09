# One look for the bar on every edge, and plainer clipboard words (2026-10-22)

## The asks (the maintainer, 2026-10-22, with the popovers deployed)

1. The session settings stay, since there will be more settings later. Kept: the session options button stays, with Appearance.
2. The bar looks exactly the same on a side as on the top or bottom, only turned.
3. No 'synced automatically' in the clipboard settings and the popover, since they sync no other way; no comma after the arrows; 'Only to the remote desktop' and 'Only from the remote desktop'; and clearer words than 'In text copied from the remote desktop, so escape sequences can't reach a terminal'.

## What the page did

- The lying bar showed words the standing bar hid: who you are connected as beside the
  dot, and `Disconnect` beside its icon; it had a wider gap and wrapped its hint onto a
  second row; its controls explained themselves in browser titles, the standing bar's in
  the page's own tooltip card beside the column (`data-icons`, from
  `docs/design/2026-10-20-bar-at-any-edge.md`).
- Auto mode was named everywhere the clipboard was described: `Clipboard ⇄, auto` on the
  marker's name, `synced automatically` in the state line, the popover heading and the
  card's options summary. The direction `to-local` read `Only to this computer`, and the
  Remove control characters subtitle read as a clause with no sentence.

## Decisions

1. **The bar is one row of round icons on the top and bottom edges and the same column on
   the sides**: the dot in a round button (who you are connected as is in its panel and
   its tooltip), Disconnect as its icon, one gap, no words. `data-icons` goes: every rule
   it keyed on holds always, and a touch screen's row keeps its own sizes.
2. **One tooltip for both shapes**: the page's card (`#barTip`), on hover and on a focus a
   ring would show, named by `barTipLines` (the control's name, then its explanation).
   Beside the column, as before; under a row on the top edge and over one on the bottom
   edge, centred on the control and held inside the window (`menuAcross`, as the popovers
   are). No bar control carries a browser title any more.
3. **The hint is a card** on every edge, under, over or beside the bar, where the lying
   bar used to grow a second row for it.
4. **Auto mode is not named on the bar or in the popover**: the marker's name is
   `Clipboard ⇄`, `→`, `←` or `No clipboard` and nothing more (the colour and the
   explanation say when control characters are kept); the state line, the heading and the
   card's summary drop `synced automatically`. The card's Sync automatically switch is
   still where it is chosen.
5. **The direction's words are `Only to the remote desktop` and `Only from the remote
   desktop`**, in the choices, the state line (`Shared to the remote desktop only`,
   `Shared from the remote desktop only`), the overlay and the summary.
6. **Remove control characters' subtitle**: "Text copied from the remote desktop can't
   carry escape sequences that run commands in a terminal." The off state's warning stays.

## Checks

- `make check`: the words in `store.test.mjs` and `input.test.mjs`; the page runs: no
  `data-icons`, no titles on the bar, the tooltip under a lying bar's control and beside
  a standing one, the hint a card.
- The maintainer from Chrome on Windows on testhost's deployment: the row and the column,
  the tooltips, the words.

## Revision (2026-10-22, later): the column's corners, and clipboard rows while sharing is off

The maintainer: no large corner radius on a side, the column being the row turned; and the clipboard settings hidden or disabled while the clipboard is off

7. **The column has the row's corners** (`--r-xl`): the pill shape goes.
8. **Clipboard settings hide while sharing is off.** On the card's Options and in the
   connection editor, the Direction heading and choices and the box of Remove control
   characters, Also remove direction overrides and Sync automatically are hidden while
   Share clipboard is off, keeping their values, as the control-character switches
   already were (`clipboardControlsShown`). In the bar's popover, a session without the
   clipboard hides the box and shows the marker's explanation under the heading instead
   of disabled choices.

## Revision (2026-10-22, later): one motion for settings, no second ring, no selected text, room between icons

The maintainer: the same smooth transition wherever settings show or hide, one behaviour across the page; no green square border (the Domain
field); no text selected by the click that toggles the settings; more room between the icons.

9. **A row, a group heading, a box or a note that appears or goes fades and slides a
   step into place over `--quick`**, the way a dialog opens and closes (`@starting-style`
   and `display … allow-discrete`, CSS Transitions 2), one rule for `.prow`, `.ghead`,
   `.boxed`, `.choices` and `.menuNote` wherever they are: the card's Options, the
   connection editor, the popovers. A browser without the two shows and hides at once.
10. **No second ring on a text field in a box.** The ungated text-field ring is written
    with `:where`, so the entry row's own rule (`.entry input:focus`, no shadow: the row
    draws the ring) outranks it again; the one-grammar revision's `:not()` chain had
    outranked it and drew a square ring inside the rounded row.
11. **Rows, headings and choices select no text** (`user-select: none`): a double click
    on a switch's row toggles it twice and selects nothing. Fields keep their selection.
12. **The bar's gap is `--s-2`** on every edge.

13. **On a touch screen the row's controls stay circles.** A phone narrower than the row
    makes each control give up width (never under 32 px); its height now follows its width
    (`aspect-ratio: 1`), where a kept height drew ellipses (the maintainer, from a phone,
    2026-10-22), a pseudo-element keeps the touch area the control's full height, and every
    control shares the row's width equally (`flex: 1 1 0`, at most `--control`), the
    popover wraps stepping aside (`display: contents`, since a touch screen's popovers
    are placed by the window), where a wrapped button and a plain one shrank apart
    (33 and 35 px, measured).

14. **On a touch screen the column shrinks as the row does** (the maintainer, from a phone
    turned to landscape, 2026-10-22: the bar, too tall for the side, should shrink rather than be refused). A standing bar on a touch screen
    is held to the window's height less the bar's margins (`100dvh`, the viewport the
    address bar leaves), and each control gives up height, never under 32 px, keeping its
    circle (`aspect-ratio: 1`), with a pseudo-element keeping the touch area the control's
    full width; every control shares the column equally (`flex: 1 1 var(--control)`, since a
    zero basis gave the column its floor as its natural height), the popover wraps stepping
    aside here too (`display: contents`), and a sideways popover's top is measured against
    the menu's positioned ancestor, the bar, where it was the wrap's. A window too short even
    for the floor still lays the bar down: the page measures the column by its last control's
    bottom, not by the capped box (`measureBar`), so `barPlacement` keeps its rule. Measured
    in Chromium 156 under phone emulation, then on testhost's deployment: 844 × 390 stands the column at 34.5 px a control,
    640 × 360 cannot and lays it down, 1024 × 768 stands it at the 44 px a touch screen's
    control is. A desktop column was not shrunk until 2026-10-24; since then every
    screen's bar shrinks to its window less its margins, the column held to `100dvh`
    and the row to the window's width, each less 2 × `--s-2` (the bar-at-any-edge
    design, "The drop as one model").

15. **The column's floor is 28 px, its gap 4 px, on a touch screen** (the maintainer, from
    the phone in landscape with the address bar showing, 2026-10-22: the bar would not go on a side). That window is about 311 px tall (393 less Chrome's address bar
    and the gesture strip), and the column at a 32 px floor with 8 px gaps needs 368, so the
    page laid the bar down by its rule. At 28 px and 4 px the column needs 290 and stands
    there; the touch area keeps the bar's full width, the icons their size. Chosen over two
    columns, which would keep 44 px circles at 262 px tall but no longer look like the row
    turned upright. A still shorter window lays the bar down as before, and Full screen gives
    the column the phone's whole height. The row takes the same gap and floor once it
    has two grips (the bar-at-any-edge design, "A grip at each end"): eight controls and
    two grips at the old numbers were 386 px, past a 390 px phone's 366; at these the
    controls are 34 px each, as they were with one grip (measured on testhost's deployment
    under phone emulation, 2026-10-22).

Asked too: turning the clipboard off for a session from its popover, designed separately
(the channel cannot close mid-session; what can stop is fetching and offering).

## Revision: a column on a touch screen fits a phone on its side again (2026-10-28)

The maintainer, from the phone in landscape: the bar would not turn into a
column at a side but after several drags, and then readily. Measured in
headless Chrome at 844 × 311, touch emulated: the Island's bar as a column
needed a window of 312 px with the clipboard button hidden and 344 px with it
shown, against the phone's 311 with the address bar showing (15, above), so the
drop went by the rule to the top or bottom. The session's page was `100vh`
tall, a phone's height with the address bar hidden, so a swipe could scroll the
page and hide the address bar, and then the window was tall enough. On a touch
screen a column now leaves its dividers out and its grips are 18 px tall, and
every bar's controls, row and column on every screen, give way to 26 px where
they gave way to 28 (one floor, as since 2026-10-24): measured the same way the
column needs 276 px, or 306 px with the clipboard button, and the session's page is the height that shows,
`100dvh`, so the window no longer changes under the bar. Each drop writes a
line of Debug's log with the numbers that decided it (`dropLine`).

## Revision: a column within a pixel of the window fits (2026-10-28)

The maintainer, from the phone on its side, after the revision above: the bar
would not stand at a side at all. Debug's lines, sent to the proxy's journal
(`docs/design/2026-10-28-debug-lines-to-the-proxy.md`), gave the phone's
numbers: a window of 1040 x 398 at a pixel ratio of 2.55, and at every drop
"a column needs 398 px of the window's 398", landing on the top. The column
there is not at its floor: the style holds it to `100dvh` less its margins,
382 px, and the page measures the window off the visual viewport. Both
numbers round to 398, so the column was over by less than a pixel, and
`barFits` compared them exactly. Headless Chrome at 1040 x 398 and 2.55x
gives the two the same value and stands the column; with the column made
0.4 px taller than the style's hold, it lays the bar on the top as the phone
did. `barFits` now takes a bar within a CSS pixel of fitting as fitting,
which leaves a margin of more than 7 px, and the drop line gives tenths of
a pixel, so a near miss shows as one.

