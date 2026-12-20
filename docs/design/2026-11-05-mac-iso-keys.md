# On a Mac, § and < reach the remote desktop as the keys pressed

Status: found by the maintainer on 2026-11-05 ("connecting from my mac now
and i type on the < key gives me §"), Chrome 156 on a Mac with a Swedish
keyboard, against testhost's GNOME Remote Desktop under a Swedish layout. Built the same day.

## What happens today

The page sends each key as the physical key its `KeyboardEvent.code` names
(the scancode table in `input.mjs`), and the remote desktop's own layout
decides what it types: that is what the README promises. On a keyboard with a
key left of Z (an ISO keyboard), macOS names that key and the key left of 1
the other way round, and Chrome passes the names on. So the page sends the
key left of 1 (scancode 0x29) when `<` is pressed and the key left of Z (0x56)
when `§` is, and GNOME's Swedish layout types `§` and `<`.

## Measured (an ISO Mac keyboard, Chrome 156, Swedish layout, 2026-11-05)

In the console of an https page, `navigator.keyboard.getLayoutMap()` and a
`keydown` listener:

| What | Result |
|---|---|
| The layout map's `Backquote`, `IntlBackslash` | `<`, `§` |
| `<`, then Shift+`<` | `Backquote "<"`, `Backquote ">"` |
| `§`, then Shift+`§` | `IntlBackslash "§"`, `IntlBackslash "°"` |
| Alt+`<` | `Backquote "\|"` |
| In a session, `§` | the remote desktop types `<` |

The UI Events code spec puts `Backquote` left of 1 and `IntlBackslash`
between left Shift and Z, so both names are wrong here, consistently, and the
layout map shares the events' mistake. What the browsers do, from their bug
trackers and source, not measured here: Safari passes the swap on (WebKit bug
244202, open since 2022, which names remote desktop clients); Firefox swaps the
two back itself (Mozilla bug 1755096); Chromium had a swap behind a feature,
`kSwapBackquoteKeysInISOKeyboard` (crbug.com/600607, with a TODO to remove it,
crbug.com/1296783), and its current source still defines the function but no
longer calls it, which Chrome 156 agrees with.

Not measured: a U.S. or British layout's map. Chromium's source
(`dom_keyboard_layout_map_mac.mm`) fills the map by asking the current layout
what each writing-system key code types, `IntlBackslash` among them, with no
check that the keyboard has that key, and Apple's U.S., ABC and British
layouts type `§` there and `` ` `` on `Backquote` for every keyboard but JIS
(the release review's verifiers, R1-09). So such a map is
`` { Backquote: '`', IntlBackslash: '§' } `` on any keyboard, and its
`IntlBackslash` says nothing of the keyboard. Its `Backquote` still speaks: a
layout that types `<` on that key code puts `<` on the key left of Z, which
the swap names `Backquote`; the one keyboard that reads wrong is the
switch's (below).

## The rule

On macOS alone, the page swaps the two codes back once it knows the keyboard
is swapped. Nothing else changes: every other key, every gate after this one
and the remote desktop's layout stay as they are, so the README's promise
becomes true on these two keys too rather than changing.

How it knows:

1. **Chrome's layout map at load** (Keyboard Map, `getLayoutMap()`), so the
   first press is already right, whatever modifier it is pressed with. Only
   its `Backquote` speaks, read as a press of that key is: `<` or `>` there
   say swapped, `§`, `°` or `±` say not. Its `IntlBackslash` says nothing
   (corrected 2026-11-06, R1-09 in `docs/audit/2026-11-06-release-review/`):
   the map describes the layout, not the keyboard, and the U.S., ABC and
   British layouts type `§` on the key code Chrome calls `IntlBackslash`
   whether the keyboard has that key or not. Read, it took a keyboard with
   no key left of Z under those layouts, whose `` ` `` is named right, for
   swapped, and `` ` `` and `~` reached the remote desktop as the key left
   of Z. A press of that key still teaches (2), since only a keyboard that
   has it makes one.
2. **Each press of either key without Ctrl, Alt or Cmd**, for a browser with
   no layout map (Safari) and for a keyboard plugged in later: `<` or `>`
   from `Backquote`, or `§`, `°` or `±` from `IntlBackslash`, say swapped; `<`
   or `>` from `IntlBackslash`, or `§`, `°` or `±` from `Backquote`, say not.
   Any other character says nothing (Alt+`<` is `|`; a UK layout's `` ` ``
   sits on either key depending on the keyboard). The latest evidence wins.
   Shift may be held: it only moves to the key's other character.

Until one of them has spoken, the codes go as the browser names them. So a
keyboard with a key left of Z under a U.S. or British layout, whose map says
nothing, is read at its first plain press of `§`, and until then its two keys
go as named, as they did before this design.

A key's release goes as its press went, whatever was learnt or switched in
between, since a release naming another key leaves the pressed one down on the
server.

It applies to the physical keys only, where the page reads a keyboard event,
in one window and in each of Use all screens' views. Keys and the phone's
keyboard send `<` and `>` as the key left of Z by name and are not touched.

## The switch

Keyboard's **Correct the § and < keys**, under its own heading, Mac keyboard,
this browser's (`fixIsoKeys` in `remo.prefs`, on by default, stored only when
off), in the card's window and the session window, shown on macOS alone, with
a ? saying what it does and when to turn it off.

It is there for a keyboard the rule reads wrong. The one known: a Mac
keyboard with no key left of Z (ANSI) under a Nordic layout, where macOS puts
`<` and `>` on the key left of 1 for real, so the rule reads the keyboard as
swapped and sends `<` where the remote layout would type `§`. Such a person
gets the character the keycap shows, which may well be what they want; the
switch is for one who wants the physical key.

## What was not done

- A layout map read again at a layout change: Chrome fires no `layoutchange`
  (Keyboard Map's event is not implemented), and a press of either key
  corrects the state anyway.
- Remembering the state across loads: the layout map gives it at load in
  Chrome, a press gives it in Safari, and a stored answer would outlive a
  keyboard change.
- Firefox needs nothing: it names the keys right, and the rule reads that as
  not swapped.
