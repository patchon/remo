# The robot in the loading view

`static/robot-flying.webp`, remo flying while the page connects
(`docs/design/2026-11-11-remo-flying-while-connecting.md`), is made from
the avatars' sheet, `docs/images/src/avatars/sheet.png`, the maintainer's
robots:

```sh
python3 -I docs/images/src/robot-flying/make.py
```

It needs Python 3 and Pillow built with WebP. It cuts out the README's
"Fast performance" robot, his speed lines kept, with
`docs/images/src/avatars/make.py`'s own `cut`, and writes him at his own
size, 379 × 291, as lossy WebP at quality 90 with his alpha kept. Look at
the result on a dark page as well as a light one before committing it with
the change to its source.
