# The robot on the login card

`static/robot-at-laptop.webp`, remo peeking over the login card
(`docs/design/2026-11-11-robot-on-the-card.md`), is made from the avatars'
sheet, `docs/images/src/avatars/sheet.png`, the maintainer's robots:

```sh
python3 -I docs/images/src/robot-at-laptop/make.py
```

It needs Python 3 and Pillow built with WebP. It cuts out the robot at his
laptop with `docs/images/src/avatars/make.py`'s own `cut`, the README's
"Debugging and hacking" robot, clears the three purple splashes over the
laptop and their soft edges (every shape in that corner but the robot's own,
and his 2 px edge), and writes him at his own size, 330 × 298, as lossy
WebP at quality 90 with his alpha kept, about 24 KB. Look at the result on
a dark page as well as a light one before committing it with the change to
its source.
