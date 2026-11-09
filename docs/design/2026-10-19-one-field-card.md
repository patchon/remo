# The card with one field (direction B)

Status: chosen 2026-10-19 by the maintainer from the design canvas
board "B · One field",
with options design 2 (tabs). Supersedes the card of
`docs/design/2026-10-17-login-settings-overhaul.md` (variation 5); its
connection editor and Preferences stay, restyled.

## What changes on the card

- **No box around the card.** The card's content sits on the page's
  background, 560 px wide at most: the wordmark and a `Preferences` text
  button on the top row, then the fields, the Connect row, Details, the saved
  connections and the note about passwords.
- **One field, `Connect to`**, replaces Host, Port and User: it takes
  `user@host:port`. Its placeholder says so and nothing else does: no hint
  under it. When the text has a host and no port, a faint `:3389` follows
  the text inside the field (an overlay that measures nothing: a hidden copy
  of the text pushes it along), and the field's title says
  `Port 3389 if not given`.
- **Parsing is one pure function**, `parseTarget(text)` in
  `static/store.mjs`, beside the entry it fills: the user is everything
  before the last `@` (a UPN such as `alice@corp.example@host` keeps its own
  `@`); the host is a name, an IPv4 address or a bracketed IPv6 one
  (`[::1]:3389`); the port is 1 to 65535, `3389` when absent. It answers
  `{ user, host, port }` or `{ error }` worded for the status line. An
  unbracketed IPv6 literal is an error that says to bracket it, since its
  last group would read as a port. `connectionAddress(entry)`, already the
  page's `user@host`, writes an entry back, leaving out `:3389` and
  bracketing an IPv6 host; `parseTarget(connectionAddress(e))` gives `e`
  back, a property in `store.test.mjs`.
- The stored entry does not change shape: `host`, `port` and `user` stay
  separate keys in `remo.connections`, so nothing stored is migrated.
- **The password manager** sees `Connect to` as the user name
  (`name="username"`, `autocomplete="username"`): what it saves is
  `user@host`, so a password is kept per host and user, which is what a
  person means. `offerCredential` stores the same string as the id.
- **The Connect row**: `Connect`, a `More options` button that opens the
  Options dialog, and the options' summary (`optionsSummary`) in muted text.
  While connecting, Connect is a spinner and a `Cancel` button appears
  (`docs/design/2026-10-19-connect-details.md`).
- **Saved connections are chips** under a `Saved connections` heading, every
  entry one chip with its name and its `connectionLabel` as the title, the
  chosen one marked with a dot and followed by an edit button (the pencil)
  that opens the connection editor on it, and an `Add` chip last. A chip fills the card with its entry;
  editing the field to text that is no longer the chosen entry's target
  deselects it (the card's options stay as they are). The field also offers
  the saved targets as suggestions (`<datalist>`), and picking one that is a
  saved entry's target chooses that entry. The shortlist of four, "Show all
  saved connections" and "Other host" go.
- **Sizes**: fields and Connect are `--field-h` (48 px) tall with 16 px text
  (`--t-l`) and the `--r-l` radius; labels are `--t-m`; the page's own font
  everywhere, no monospace in a field. The colours are the page's tokens.

## Options, as tabs (design 2)

`More options` opens `#optionsSheet`, a modal dialog 460 px wide: the title
`Options` with `For this connection` beside it and a close button, then
three tabs, `Display`, `Clipboard` and `Sign-in` (WAI-ARIA tabs: arrow keys
move between them, the panel follows), and a footer with a `Save as a
connection` button, which opens the connection editor filled from the card
(`Edit this saved connection`, opening it on the entry, when the card shows a
saved one, so a second copy of an entry is never made by accident), and
`Done`.

- **Display**: Desktop size as a list of choices (radio buttons), then Use
  full resolution and Play remote audio as switches.
- **Clipboard**: Share clipboard, Direction as a list of choices, Control
  characters (its select and hint, `keep`'s warning block as today), and
  Sync automatically (Chrome).
- **Sign-in**: Domain (optional).

The lists of choices are drawn from the `<select>` they stand for, which
stays in the document hidden and stays the one place its value, its options,
their disabled state and titles live: the page's code reads and writes the
select as before, and the list follows it (`choiceList`), so no second copy
of a choice exists.

What the dialog holds is the card's, for this Connect, as the sheet's was:
nothing in it is saved unless `Save as a connection` is used.

## What stays

The connection editor (one `Connect to` field in place of Host, Port and
User, the rest as it is), Preferences, the status line (`#status`, which
`tools/browser_repro.py` reads), the rules of
`docs/design/2026-10-19-wording.md` and the style scale.

## Later

The session bar of direction B (a floating bar that tucks away, its handle
keeping the keyboard marker in sight) is a step of its own, after this one
has been used.
