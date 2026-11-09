# AltGr on Windows reaches the remote desktop without Windows' own Ctrl

Status: found by the maintainer on 2026-10-20 (a pipe typed into a terminal on the remote desktop showed nothing), on Windows with a Swedish
layout, where `|` is AltGr+`<`.

## What happens today

Windows delivers AltGr to a browser as two keys: a `ControlLeft` it makes up,
then the `AltRight` itself. The page sends both, so the remote desktop gets
Ctrl+AltGr+`<`, which GNOME turns into Ctrl+`|`: a terminal sends that as a
control character and shows nothing. Every AltGr character of the layout is hit
(`@ £ $ { [ ] } \ ~ |` on Swedish).

## Measured (Chrome 155 on Windows, Swedish layout, 2026-10-20)

With a keyboard probe page,
`timeStamp` of each `keydown` and `keyup`:

| What was pressed | Events | Gap from `ControlLeft` to `AltRight` |
|---|---|---|
| AltGr+`<`, AltGr+2 | `ControlLeft` down, `AltRight` down, the key, then `ControlLeft` up, `AltRight` up | 0.2 to 0.4 ms down, 0.1 to 0.5 ms up |
| AltGr held two seconds | the pair again at each repeat, both `repeat` | 0.2 to 0.3 ms |
| left Ctrl held, then AltGr | `ControlLeft` down, `AltRight` down; no second `ControlLeft` down while Ctrl is held, but two `ControlLeft` up | 342.8 ms |

The two events of the pair never share a timestamp, so noVNC's test (the same
`timeStamp`) would not catch them in this Chrome.

## The rule

On Windows alone (`navigator.platform` starting `Win`), `altGrGate` in
`static/input.mjs` stands before the rest of the key handling, in one window and
in each of Use all screens' views:

- A `ControlLeft` press that is not a repeat is held back. An `AltRight` press
  whose `timeStamp` is within `ALTGR_PAIR_MS` (5 ms) of it makes it Windows'
  own: it is dropped, and so are that `ControlLeft`'s repeats and its release,
  so the remote desktop gets AltGr alone and types what the layout puts there.
- Anything else, or `ALTGR_HOLD_MS` (50 ms) with nothing, sends the held press
  first, as it came: a real left Ctrl reaches the remote desktop at most 50 ms
  late, and before any key that follows it.
- A blur, the document hidden or a redirect forgets the held press, as the other
  gates do.

5 ms is ten times the widest gap measured and far below any two presses a
person makes on purpose. A left Ctrl and AltGr pressed together within 5 ms lose
the Ctrl, which then types the AltGr character; nothing is stuck either way.

## Confirmed at the desk

Deployed on testhost; after a hard reload the maintainer typed `|` and the other
AltGr characters into the remote terminal from Windows (Chrome 155, Swedish
layout) and they arrived (2026-10-20).

## Left out

The remote desktop's layout is its own: AltGr+`<` gives `|` only where the
remote desktop's layout is Swedish too, as testhost's GNOME is. macOS and Linux
send no made-up Ctrl, so the gate is off there.
