# Design: one scale for the page's style

Date: 2026-10-18
Status: **decided** and built.
Scope: `static/index.html`'s style block and the texts of its rows; no change to
`input.mjs`, `store.mjs` or the wasm.

After the preference rows were deployed (`docs/design/2026-10-17-login-settings-overhaul.md`,
"Revision at the desk") the maintainer asked for a full pass over the page's CSS:
one layout, one spacing, one set of sizes everywhere. The style block had grown by
accretion: nine font sizes (10 to 21 px, two of them fractional), nine radii, 28
distinct paddings, and headers that sat at different heights in the two panes of
Preferences, so "Preferences" and "This browser" did not line up, nor "New
connection" and its Cancel and Save.

## The scale

Every size below is a custom property on `:root`, in a block of its own after the
colours (`themeTokens` in `input.test.mjs` reads the colours from the first `:root`
rule), and the style names sizes through them alone.

| Tokens | Values | For |
|---|---|---|
| `--s-0` … `--s-6` | 2, 4, 8, 12, 16, 20, 24 px | every gap, padding and margin |
| `--t-xxs`, `--t-xs`, `--t-s`, `--t-m`, `--t-l`, `--t-xl` | 9, 11, 13, 14, 16, 21 px | a note inside a control (the autofilled field's, at the right end of its label's line); subtitles, hints, labels and the bar's small text; group heads and the bar's text; row titles, fields and buttons; dialog and page headings; the wordmark |
| `--r-s`, `--r-m`, `--r-l`, `--r-xl`, `--r-pill` | 6, 8, 12, 14, 999 px | a control in a row; a side row, icon button or segmented group; a boxed list; the card, a dialog or a menu; a pill |
| `--control` | 34 px | the height of every button, select and segmented group, and of a pane's header row |
| `--inset` | 20 px | from the card's, a dialog's, a sheet's or a menu's edge to its content, every side |
| `--row-x`, `--row-y` | 16, 10 px | a row's horizontal and vertical padding |
| `--quick`, `--open`, `--ease` | 130 ms, 180 ms, `cubic-bezier(0.2, 0, 0, 1)` | a menu's or switch's motion; a dialog's opening and closing; the one easing |

Two sizes stay literal by nature: a component's own geometry (the card's 460 px,
the switch's 46 × 26, the dot's 8 px, a ring's 2 px) and the 1 px hairline of a
border or the corner a box's border takes off its rows' radius
(`calc(var(--r-l) - 1px)`).

## The rules

1. `font-size`, `border-radius`, `padding`, `gap` and `margin` (and their
   longhands) take a token, `0`, `auto`, `50%`, or a `calc()` of a token and at
   most 1 px, everywhere but the token block. `styleScale` in `input.test.mjs`
   reads the style block and fails on any other px in those properties, so the
   next size added has to be one of the scale's or the scale has to grow.
2. **One inset.** The card, Preferences' two panes, the Options sheet and the
   session options menu keep `--inset` from their edge to their content on every
   side. Inside a pane, rows keep `--row-x`, so a row's text is `--inset + --row-x`
   from the dialog's edge wherever it is.
3. **One header row.** A pane's heading (Preferences, This browser, a
   connection's name, Options) and the buttons beside it sit in a row of
   `--control` height, centred on it, in both panes of Preferences and in the
   sheet, so headings across a divider line up.
4. **One control height.** Buttons, selects, the segmented Style group and the
   bar's controls are `--control` tall, which in the 44 px bar leaves 5 px above
   and below.
5. **Secondary text is `--t-xs`** (11 px, down from 12, the maintainer's call at
   the desk): a row's subtitle, a hint, an entry's label, the status line, a
   marker, a side heading, a note. It keeps WCAG 2.2 1.4.3's 4.5:1 in both themes
   (`--muted` on `--field`: 4.77:1 light, 6.97:1 dark; the `keep` warning's test
   measures its own). A row's subtitle says, in one line, what the setting does
   when it is on; the only block of more is the `keep` warning.
6. **One motion.** A dialog opens by fading in and rising 8 px over `--open`,
   its backdrop fading with it, through `@starting-style` and
   `transition-behavior: allow-discrete`, so the close fades too; a browser
   without those opens it at once, as before. (Preferences' pages cross-faded
   through a view transition until 2026-10-19, when the connection editor
   became a dialog of its own and Preferences one page, which left no page to
   turn: `docs/design/2026-10-17-login-settings-overhaul.md`, its revision of
   that day.) Menus and switches keep `--quick`. `prefers-reduced-motion:
   reduce` turns every transition off.

## What changes on screen

- Preferences' and the sheet's headings line up with their buttons and with each
  other across the divider; every pane's content starts 20 px from its edge.
- Subtitles, hints and labels are one size smaller; entry text matches a row's
  title at 14 px rather than 15.
- Dialogs fade and rise rather than appear.
- Nothing else is meant to look different: a before and after screenshot of each
  screen, light and dark, is taken in headless Firefox on testhost and compared.

## How it is checked

`make check` (the `styleScale` guard, the CSS tests the page already has, the
page runs), then the screenshots above, then the browser loop of
`docs/test-server.md` on the deployed page.

## Revision: the Island's shape (2026-10-26)

`docs/design/2026-10-26-island.md` (Shape and Text) changes the values, not
the rules: rule 1 holds as written, and rule 4's one control height becomes
the few the Island names. The tokens now read:

| Tokens | Values |
|---|---|
| `--t-xxs`, `--t-xs`, `--t-s`, `--t-l`, `--t-xl` | 9, 11, 13, 16, 21 px. `--t-m` (14) is gone: row titles, labels and buttons are `--t-s`, and what is typed into any field is `--t-l` |
| `--r-s`, `--r-m`, `--r-l`, `--r-xl`, `--r-pill` | 8, 10, 12, 14, 999 px |
| `--control` | 32 px, Connect `--control` and 6 px (38) |
| `--field-h` | 42 px, the card's two fields |
| `--inset` | 22 px |
| `--row-x`, `--row-y`, `--row-h` | 13, 7, 42 px |

A component's own geometry follows: the switch is 36 × 21 with a 17 px knob,
a chip 30 px tall. The session bar's sizes (32 px tall, its buttons 30 × 26)
come with the Island's step for the session.
