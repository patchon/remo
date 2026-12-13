"""Make static/robot-error.webp, remo by a warning sign, for the box of a page that cannot start.

The maintainer's picture, error.png, came with a grey and white
checkerboard painted into it and no transparency
(docs/design/2026-11-12-remo-saved-error-head.md, The pictures).
`cut_checkerboard` takes it away, and robot-saved/make.py uses it too:

- a flood from the picture's edges over the board's neutral light greys,
  which the robot's dark outline stops;
- any pocket the outline encloses that is board: neutral, and of both its
  tones, where the robot's white highlights are of one;
- the rim the flood leaves, a pixel of outline blended with the board,
  softened: a neutral pixel beside the board takes the alpha of how dark it
  is and the outline's colour;
- specks of fewer than 400 pixels, cut off from the robot, go.

Saved at three times the 72 px it is drawn at. Run from anywhere:

    python3 -I docs/images/src/robot-error/make.py
"""

from collections import deque
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
OUT = ROOT / "static" / "robot-error.webp"
WIDTH = 216

# The board's squares: neutral (channels within 12) and light (all at 188
# or over): about 252 and 200 to 234 in these pictures.
NEUTRAL, LIGHT = 12, 188
# The outline's colour, which a softened rim pixel takes.
OUTLINE = (34, 30, 40)
SPECK = 400


def _neighbours(i, w, n):
    x = i % w
    for j in (i - w, i + w, i - 1 if x else -1, i + 1 if x < w - 1 else -1):
        if 0 <= j < n:
            yield j


def _component(start, inside, w, n, seen):
    comp, q = [start], deque([start])
    seen[start] = 1
    while q:
        for j in _neighbours(q.popleft(), w, n):
            if inside(j) and not seen[j]:
                seen[j] = 1
                q.append(j)
                comp.append(j)
    return comp


def cut_checkerboard(path):
    """The picture at `path` as RGBA, its painted checkerboard transparent."""
    im = Image.open(path).convert("RGB")
    w, h = im.size
    n = w * h
    px = list(im.get_flattened_data())
    board = bytearray(
        1 if max(p) - min(p) <= NEUTRAL and min(p) >= LIGHT else 0 for p in px
    )
    bg = bytearray(n)
    edge = (
        set(range(w))
        | set(range(n - w, n))
        | set(range(0, n, w))
        | set(range(w - 1, n, w))
    )
    for s in edge:
        if board[s] and not bg[s]:
            for i in _component(s, lambda j: board[j], w, n, bg):
                bg[i] = 1
    seen = bytearray(n)
    for s in range(n):
        if board[s] and not bg[s] and not seen[s]:
            comp = _component(s, lambda j: board[j] and not bg[j], w, n, seen)
            if len(comp) < 150:
                continue
            neutral = sum(
                1 for i in comp if max(px[i]) - min(px[i]) <= 4
            ) / len(comp)
            darker = sum(1 for i in comp if 195 <= min(px[i]) <= 228) / len(
                comp
            )
            if neutral >= 0.85 and darker >= 0.2:
                for i in comp:
                    bg[i] = 1
    alpha = bytearray(0 if b else 255 for b in bg)
    seen = bytearray(n)
    for s in range(n):
        if alpha[s] and not seen[s]:
            comp = _component(s, lambda j: alpha[j], w, n, seen)
            if len(comp) < SPECK:
                for i in comp:
                    alpha[i] = 0
    out = [(*p, a) for p, a in zip(px, alpha)]
    for i in range(n):
        if alpha[i] and any(not alpha[j] for j in _neighbours(i, w, n)):
            p = px[i]
            if max(p) - min(p) <= 20:
                lum = sum(p) / 3
                a = max(
                    0, min(255, round(255 * (235 - lum) / (235 - OUTLINE[0])))
                )
                out[i] = (*OUTLINE, a)
    cut = Image.new("RGBA", (w, h))
    cut.putdata(out)
    return cut.crop(cut.getbbox())


def save(robot, out, width):
    robot = robot.resize(
        (width, round(robot.height * width / robot.width)), Image.LANCZOS
    )
    robot.save(out, "WEBP", quality=90, method=6, exact=False)
    print(
        f"{out.relative_to(ROOT)}: {robot.width} x {robot.height}, {out.stat().st_size} bytes"
    )


if __name__ == "__main__":
    save(cut_checkerboard(HERE / "error.png"), OUT, WIDTH)
