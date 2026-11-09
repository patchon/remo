# No native dropdowns, and Control characters as two switches (2026-10-21)

## The ask

The maintainer, with two screenshots from Chrome on Windows (2026-10-21): a part they disliked, the Control characters row of the Options sheet's Clipboard tab,
and how it looked, its list opened.

- The row is a title and subtitle with a `<select>` that wraps onto a line of its own,
  right-aligned, and a note under it (`showControlsHint`). A note under a field is what
  the page's style keeps out ("no hint text under a field", 2026-10-19).
- An open `<select>` is drawn by the system: on Windows a white list with a blue
  highlight, whatever the page's theme. `color-scheme` would darken it but not make it
  the page's: its font, rows, radius and spacing stay the system's.

## Decisions (the maintainer's choices of 2026-10-21)

1. **Control characters is two switches**, in the style of every other setting:

   | Remove control characters | Also remove direction overrides | Mode |
   |---|---|---|
   | on (default) | off (default) | `strip` |
   | on | on | `strip-bidi` |
   | off | hidden, keeps its state | `keep` |

   - Remove control characters: "In text copied from the remote desktop, so escape
     sequences can't reach a terminal". Off, its subtitle is the warning, in the warning
     colour: "Unsafe: an escape sequence in copied text, pasted into a terminal, can run
     commands". That replaces `keep`'s warning block; the bar's marker still says so for
     the whole session.
   - Also remove direction overrides: "Text can't show in a different order than it was
     written. Some right-to-left text may change." Shown only while the first is on.
     Turning the first back on gives `strip` or `strip-bidi` by the second's state.
   - Nothing about the modes changes: the same three spellings, stored and sent as
     before, `keep` never a default, an unreadable value `strip`. A hidden `<select>`
     stays the value's one home, as `choiceList`'s do (`controlsSwitches`), so every
     listener of it runs as before.
   - In all three places: the card's Options, the connection editor, the session options.
     Both rows follow `clipboardControlsShown` as the select did, hidden rather than
     disabled.

2. **No native dropdown anywhere on the page.** Every `<select>` is hidden, the home of
   its value, and drawn as a list of choices by `choiceList`, or as switches:
   - the connection editor's Desktop size and Direction;
   - the session options' Direction;
   - the bar's Desktop size: one button on every edge (`#sizeBtn`), the monitor icon
     while the bar shows icons and `Desktop size` with the running size and a chevron
     while it lies with words, opening the list of choices (`#sizeMenu`) as the icon
     already did. The control still names the size the session is running.

## Checks

- `make check`: the pure mapping (`controlsFromSwitches`, `switchesFromControls`) and the
  subtitle texts in `store.test.mjs`; a guard in `input.test.mjs` that every `<select>` in
  the page is `hidden`.
- The page in Chrome, light and dark, at desktop size and 390 px: the Options sheet, the
  connection editor, the session options and the bar on the top and left edges.
- The maintainer from Windows on testhost's deployment.

## As measured (2026-10-25, DEC-041)

TODO's BR-23 row, "The Size select cannot be stepped with arrow keys", stood for the
native select; measured against the list of radios in headless Chrome 157 (the bar
harness of the audit's DEC-037, a 1280 × 800 window with a mouse, the Display popover
open, the checked radio focused): one ArrowDown sent `request_desktop_size(1440, 900,
100)` and "Resizing to 1440 × 900…", the list was put back to 1280 × 800 at once, as the
handler asks (`showSizeChoice`), and the focus fell to the body, since the redraw built
every radio anew and the one that had the focus went with it; a second ArrowDown did
nothing. So `choiceList` redraws in place: it keeps the radios and sets what changed
(checked, disabled, the text, the row's title), and builds them anew only when the
options differ in number or value. The arrow still asks, as a radio group's arrow checks
the next radio (HTML, the radio button state); whether it should move the choice without
asking until Enter or Space is the maintainer's call, left in the row.

Measured again after the change, the same way: the first ArrowDown asks for 1440 × 900
and leaves the focus on that radio, the second asks for 1920 × 1080 from there, and the
list is put back to the size running each time.
