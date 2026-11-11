# A new connection's colour from the theme

Decided 2026-11-11, the maintainer's idea, in the form agreed: a new
connection's colour is the theme's, as near as the 16 connection colours
allow, without two connections sharing one while another is free.

Until now a connection the person had not coloured took a colour from its
id (`connectionColour`: `(id × 7 + 3) mod 16`), spread round the wheel
whatever the theme. The colour's job stays the same: a glance at the session
bar's tint, or a dot on the card, says which computer this is.

## The rule

- **Each theme names its connection colour**, the one of the 16 hues
  nearest its accent's OKLCH hue (`THEME_HUES` in `store.mjs`): Moss 5
  (128°, its accent 128–130°), Adwaita and Silver 11 (262°, 253–257°),
  Steel 10 (240°, 236–237°), Plum 13 (308°, 303–304°). The light and the
  dark accent of each name the same one. Graphite's accent is black or
  white, with no hue (OKLCH chroma 0), so it names none.
- **A connection made under a theme that names one takes the nearest
  colour no saved connection uses**: the theme's own, then one step either
  side, the cooler first (lower hue, then higher), then two steps, and so on
  (`newConnectionColour`), every saved connection's colour counted as
  `connectionColour` gives it, picked or from its id. With all 16 in use, the
  theme's own. Under Graphite, or with no theme read, it takes none, and its
  colour comes from its id as before.
- **The colour is kept with the connection** (`colour` in its entry) when
  `recordLive` saves it, so a later change of theme recolours nothing. A
  colour the person picks replaces it, as any pick does.
- **Connections saved before keep their colours**: one never coloured by
  hand keeps the colour its id gives it, which nothing here changes.

## Checks

- `make test_js`: `THEME_HUES` held to each theme's accents, light and dark,
  read from the page's style (nearest hue, or none for no chroma);
  `newConnectionColour`'s order and its fall-backs; `recordLive` keeping the
  colour on a new entry and leaving an existing one's alone.
