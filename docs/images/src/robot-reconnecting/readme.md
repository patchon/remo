# The robot while a reconnect is under way

`static/robot-reconnecting.webp`, remo standing by in the loading view
while a reconnect waits or tries
(`docs/design/2026-11-11-remo-flying-while-connecting.md`), is made from the
avatars' sheet, `docs/images/src/avatars/sheet.png`, the maintainer's
robots:

```sh
python3 -I docs/images/src/robot-reconnecting/make.py
```

It needs Python 3 and Pillow built with WebP. It cuts out the README's
"Automatic reconnection" robot, the cloud with its circled arrows, with
`docs/images/src/avatars/make.py`'s own `cut`, and writes it at its own
size, 354 × 309, as lossy WebP at quality 90 with its alpha kept. Look at
the result on a dark page as well as a light one before committing it with
the change to its source.
