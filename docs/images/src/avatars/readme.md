# The section icons

The icons beside the README's sections, `docs/images/avatars/`, each robot
on a round disc, are built from the files here:

```sh
python3 -I docs/images/src/avatars/make.py
```

It needs Python 3 and Pillow, and writes the set in place. Commit it with
the change to its sources.

- `sheet.png`: the maintainer's sheet of the twelve robots, transparent,
  four to a row in three rows. `make.py`'s `GRID` names them in that order.
- `avatars.json`: the avatars' look, chosen by the maintainer on
  2026-11-05: the disc's gradient from `top` to `bottom`, the `ring` at its
  edge `ringw` % of the circle wide, the icon filling `fill` % of the
  circle, and the file's `size` in pixels.
- `make.py`: cuts the sheet into its robots by shape rather than by grid,
  since a bottom-row robot's antenna reaches above its row's line (cut on
  the grid, those robots lost the top of their ball, and the robots above
  them gained a sliver of it), centres each so the robots show at about the
  same size on a square, and draws it on its disc.

The ring is the avatar's edge on the page, so it keeps WCAG 2.2's 3:1
non-text contrast against both GitHub's light page (`#ffffff`) and its dark
one (`#0d1117`): a colour whose relative luminance lies between about 0.12
and 0.30. `#8b5cf6` has 4.2:1 and 4.5:1.

