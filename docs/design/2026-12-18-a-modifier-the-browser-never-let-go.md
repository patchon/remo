# A modifier the browser never let go

Decided 2026-12-18, from the maintainer's report. The rule is CLAUDE.md's, under Browser page.

## 1. What was seen

The maintainer works from a MacBook in Chrome. Twice, a click on Ghostty's entry in Dash to
Panel did nothing, and some clicks and presses later it worked again: on 2026-12-16 at about
21:50 and on 2026-12-18 at about 16:07. On 2026-12-18 they noticed it follows a screenshot
taken with Cmd+Shift+4. After one, they could not click anything inside Ghostty. Escape,
pressed with the terminal focused, printed this each time:

```
2;27~;2;27~;2;27~
```

That is the tail of `CSI 27 ; 2 ; 27 ~`: xterm's modifyOtherKeys form, key 27 (Escape) with
modifier 2, which is Shift. So the remote desktop held Shift down when Escape came.

The rest follows from Shift held:

- Dash to Panel's `shift-click-action` is `MINIMIZE` by default, read on testhost. For an app
  that is not focused, a Shift+click minimises it anyway (`appIcons.js`, "allow minimization
  even if the app is not focused"). A click meant to raise Ghostty minimised it, which looks
  like nothing.
- A click inside a terminal with Shift held is the terminal's own Shift+click, which selects
  rather than presses.

The press left the page each time. On 2026-12-18 Statistics' Input, sent at 16:08:06, said
`Presses sent 24, the last 16.9 s ago`, and its `Held keys 0` came before the screenshot the
maintainer described.

## 2. Why the remote desktop held Shift

The page sends a key's press at its keydown and its release at its keyup, and keeps what it
pressed in `heldKeys`. It lets go of everything at the window's blur, the document hidden,
and the canvas's blur. Nothing else lets go of a modifier.

Cmd+Shift+4 is a macOS system shortcut. Chrome hears Command and Shift go down, as for any
chord, and macOS keeps the 4. macOS then takes the keyboard for its crosshair. When the
person lets go of Command and Shift, the release goes to the screenshot, and Chrome is not
told. Chrome's window keeps the focus, so no blur lets go either. The page then believes
Shift is down, and so does the remote desktop, until Shift is next pressed and released.

This is read from the code and the report. It was not measured on a Mac before the change;
the Logs line below is the measurement, and the maintainer's Mac gave it the same evening
(section 4).

## 3. The rule

Every keyboard, mouse, pointer and wheel event says which modifiers are active as it fires:
`shiftKey`, `ctrlKey`, `altKey` and `metaKey` (UI Events, the MouseEvent and KeyboardEvent
interfaces), and `getModifierState('AltGraph')`. A browser fills them from the system's own
state for that event. So an event that says Shift is not active, while the page holds Shift
down, is a release the browser owed.

- The page keeps the modifier keys it heard pressed, by the browser's code and by the view
  they were pressed in (`modifierRecord` in `input.mjs`): ShiftLeft, ShiftRight,
  ControlLeft, ControlRight, AltLeft, AltRight, MetaLeft and MetaRight.
- Before it handles a key event, a pointer down, move or up, or a wheel event, in one window
  and in each of C's views, it sends the release of each modifier the event says is up. The
  release goes through the same gates as a keyup the browser sent (Windows' AltGr, a Mac's
  Command, the paste hold, Typing), so Swap Alt and Meta, a Command that stood for Control
  and every other rule treat it as they treat a real one.
- The event's own key is the event's to settle: a keyup of ShiftLeft says Shift is up and is
  the release itself.
- Only a flag that is `false` says a key is up. A flag that is missing says nothing.
- An Alt or Control key stays held while the event says AltGraph is active. On Windows AltGr
  sets Control and Alt with it, and on Linux AltGraph alone, so a key typed with AltGr must
  not let AltGr go.
- A Command the Mac's gate held back and never sent, whose release is owed, sends nothing.
  It must not become the bare Command tap that opens GNOME's Activities.
- The page only lets go. A flag that says a key is active presses nothing: a Mac's trackpad
  pinch arrives as a wheel event with `ctrlKey` set and no Control key down.
- Each time, the page writes one `info` line in Logs naming the keys it let go
  (`owedReleaseLine`).

It acts on a press the page itself sent and the event's own word, both of which the page has
at that moment. Nothing waits, and no timer is involved.

## 4. Checks

- `make test_js`: `modifierRecord` and `owedReleaseLine` alone. Then a page run in one window:
  Shift pressed, then a click whose event says Shift is up, the release going before the
  button. The same in C's tab view. And: AltGr on Windows kept, the event's own key left to
  it, no tap from an owed Command, and nothing let go by an event whose flags are missing.
- The browser loop: Chrome against the lab's xrdp sign-in window through a proxy of the
  check's own. Shift is pressed in the user name field with no keyup, then a click whose
  event says Shift is up, then `a` is typed. The field's picture has to match the one where
  `a` was typed without Shift, and differ from the one where it was typed with Shift held,
  which shows the check can see the fault.
  Run on 2026-12-18 in headless Chrome against lab-xrdp: with this change the field showed
  `a` and Logs said `let go of ShiftLeft: the browser sent no release, and the next event said
  it was up`; with the build before it (642f349) the field showed `A` and Logs said nothing,
  which is the maintainer's fault seen in the lab. The crops of the field's first character were
  compared byte for byte, `a` and `A` differing.
- On the maintainer's Mac, after the deploy: a screenshot with Cmd+Shift+4, then a click on
  the desktop. Logs should have a `let go of ShiftLeft` line, naming MetaLeft too if Command's
  release was lost as well (Ghostty's modifier 2 says the remote desktop held Shift alone),
  and Escape in Ghostty should be plain Escape.
  Seen by the maintainer on testhost's deployment the same evening: Logs said `let go of
  ShiftLeft and MetaLeft: the browser sent no release, and the next event said they were up`,
  twice. So Chrome on the Mac lost both releases, and its next event said both keys were up.
