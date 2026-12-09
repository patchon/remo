# Checking Use all screens

This page shows you how to check **Use all screens**, which shows one remote
monitor on each of two screens: the headless check that runs on the server,
and the checks at a desk with two displays that only a person, or a harness
driving a real Mac, can run.

What each check looks for comes from its design, under "Checked at the desk":
[multiple monitors in the browser client](../design/2026-09-25-browser-multi-monitor.md),
[the tab's screen as an ordinary window in "use all screens"](../design/2026-09-28-use-all-screens-window.md)
and [the tab's monitor follows its window in "use all screens"](../design/2026-09-29-use-all-screens-follow.md).
The other testing guides are listed in the [testing index](readme.md).

## How it works

Use all screens works in Chrome and Edge. It opens a second window, full
screen on the other screen, and keeps the session's tab on its own screen.
How the tab shows is this browser's choice, the switch
**Full screen on both screens** under Use all screens in the settings
window's Display:

- Off, the tab is an ordinary window. This is the default on macOS. You maximize the
  window (Option-click the green button; its plain click is macOS's own full
  screen, a Space of its own, which brings back the Cmd+Tab problem this mode
  avoids), and the session bar suggests it until the window fills its screen.
  A window not wholly on one screen is refused at Connect.
- On, the tab goes full screen too. This is the default everywhere else.

The switch's hint names the platform's default, and the choice is only
stored, as `allScreensTab` in `remo.prefs`, when it differs from that
default. "macOS" is what the browser says it runs on (`navigator.platform`).
The choice is read at Connect and kept for the session, and the switch is
hidden where there is no `getScreenDetails`, as in Firefox and Safari.

Headless Chrome has one screen, and the harness presses Connect with no click
behind it, so a headless run can only check that the page refuses Use all
screens. The windows themselves are checked at a desk with two displays.

## The headless check, on the server

On the build and proxy of [checking a browser change](test-server.md#checking-a-browser-change):

```bash
# Ask for Use all screens, and expect the page to refuse it
$ > python3 tools/browser_repro.py --url "http://localhost:9000/?log=debug"       \
                                   --host 127.0.0.1 --port 3389 --user "$RDP_USER" \
                                   --out /tmp/shots-c                                 \
                                   --display "Use all screens" --expect-refusal; echo "exit $?"
```

- With one screen, `screen.isExtended` is false, so the card offers the
  choice switched off, as `Use all screens (needs a second screen)`, and
  Connect refuses it with `Use all screens: needs a second screen`.
- The harness holds the page to that pair: it needs the choice switched off,
  takes the reason from the choice's parentheses, and exits with 0 once
  `#status` reads the prefix and that reason.
- It exits with an error on `Connected`, on any other ending, on a timeout,
  and, without pressing Connect at all, where the page offers the choice.
  There a press would end at a step that needs a person, which says nothing
  about telling one screen apart.
- Another reason that the choice and `#status` agree on also passes, so read
  the reason it logged: on a server with one screen, anything but
  `needs a second screen` is a finding.
- Nothing reaches the proxy: its log has the page's own `http "GET"` lines,
  and no `http "GET" "/ws"`, no `websocket client … connected` and no
  `session opened`.
- Without `--expect-refusal`, the same `--display` stops before Connect (`not
  connecting: the page has Use all screens switched off`) and exits with 1.
  That keeps the harness's other runs from starting a session of another
  kind; it is not a check of the page.

## At the desk

### What every check needs

#### Chrome on a Mac with two displays

You need Chrome on a Mac with two displays, and Edge as well for the full
check, against the test server through a proxy built from the change. The
numbers below are for a laptop's built-in display at 2x and an external
display at 1x to its right.

#### A secure origin that keeps the permission

The `window-management` permission is granted to an origin, its scheme, host
and port, so an HTTPS page and a tunnelled `http://localhost` are two
permissions, each asked for once. Prefer HTTPS, on the server:

```bash
# Serve HTTPS on port 9000, allowing the server on this computer, trusted by its pin
$ > make serve_tls LISTEN=<the server's address> RDP_ALLOW_CIDR=127.0.0.1/32:3389 \
                   PROXY_FLAGS="--server-pin sha256//AbC...="
```

It makes a self-signed certificate the first time, and first stops whatever
listens on its port, 9000. Open `https://<address>:9000/?log=debug`, and
accept the certificate warning once.

If a reload asks for the permission again, tunnel instead: run the proxy on
the server on `127.0.0.1:9000` without `--tls-cert`, then on the Mac:

```bash
# Tunnel the server's port 9000 to this Mac's, and open http://localhost:9000/?log=debug
$ > ssh -N -L 9000:127.0.0.1:9000 <server>
```

Use 9000 rather than 8081, which SELinux on Fedora keeps sshd from reaching.

#### A Chrome profile with no permission for the origin

Use a Chrome profile with no permission for the page's origin, so the
first-use prompt shows: a fresh one (`--user-data-dir`), or the permission
reset under the site information icon left of the address bar.

#### A test account signed in to GNOME

Sign in to GNOME with the test account. The system credential only reaches
the login screen, where only the primary monitor's picture changes. When you
sign in there, the server hands the session over with a second redirect,
which the layout has to survive too. With a desktop on both monitors, both
streams change, which is the only way to see each one's acknowledgements
live.

#### A test account with no session already running

Sign in with a test account that has no session running already. Otherwise
GDM asks to log that session out, which loses whatever was open in it, and
can also close the new remote session two seconds after it opens. Before
signing in, check over SSH that it has none (`loginctl list-users`). If it
has, stop and find out why, rather than log it out. At the end, log it out
through the session itself, with GNOME's log-out dialog (Ctrl+Alt+Delete), so
the next run finds none.

#### A clock on the second display

Run a clock on the second display: a terminal in the remote session, on the
monitor the second window shows, running `watch -n1 date`. It shows the
second window's stream moving while the tab is hidden.

#### No DevTools in a check by hand

Keep DevTools closed in a check by hand. With DevTools attached, a first
click on a window that is not in front goes through, which hides the
three-click flow the full-screen mode is built around.
`tools/browser_repro.py` is DevTools too.

A check reads the two displays and the Screens section of the session
window's Statistics:

- `companion`: open or closed;
- `tab window` and `companion window`: full screen, visible, keys held;
- `tab hidden`;
- `layout sent`: the whole desktop and how many monitors, with a
  `monitor N` row for each;
- a `part N` row for each of `onResize`'s parts;
- `view N`: the pictures and bitmaps each view drew, the tab's being view 0.

### Full-screen mode: the windows and the pictures

Turn on **Full screen on both screens** first, since on a Mac it is not the
default.

#### The permission

1. The first Connect shows Chrome's prompt, and `#status` reads
   `Use all screens: allow window management in the browser's prompt`.
2. After Allow, it reads
   `Use all screens: found <one> and <other>; press Connect again`.
3. Connect again: the tab goes full screen, the second window appears on the
   other display without taking the focus, and the bar's status line reads
   `click the window on <label>: once to bring it forward, then again to make it fullscreen`.
4. The first click on the second window only brings it forward, and its
   button then reads `click again to make this window fullscreen`. The
   second click makes it full screen. Both read `connecting…` until the
   session is up.
5. Esc is then locked in both: Chrome's notice about holding Esc may show, a
   permission prompt may not, and neither window leaves full screen.
6. After a reload, Connect gives no prompt.

#### The layout

On the desk above, with the bar:

- `layout sent` reads `7440 × 2338, 2 monitors`, `monitor 0` reads
  `0, 0, 3600 × 2172, primary, 200%`, and `monitor 1` reads
  `3600, -166, 3840 × 1600`.
- `part 0` reads `0, 166, 3600 × 2172`, and `part 1` reads
  `3600, 0, 3840 × 1600`.
- The same after each of the server's redirects (`redirects` in the session
  group), with the bar's status line empty.
- With **Use full resolution** off, the whole is `5640 × 1600`, from monitors
  `0, 0, 1800 × 1086` and `1800, -83, 3840 × 1600`, so parts at `0, 83` and
  `1800, 0`, measured from the whole desktop's corner.

#### The pictures

- Each monitor shows on its own display at one desktop pixel per device
  pixel, text is sharp on the laptop at 200%, GNOME's top bar is on the
  laptop, and there are no padding rows below the laptop's monitor.
- `view 1`'s bitmaps rise. If they stay at 0 all session, the server sent
  that monitor no bitmap; record it as not exercised.
- The video group's `surface N` and `surface N last picture` rows only count
  pictures a view painted, and its drops only pictures replaced before they
  were shown. So a surface at `0` frames and `none yet` has painted nothing,
  and the rows cannot say why: no keyframe yet, a failed decoder, its view's
  window closed, or pictures that land in no view.
- Only the console tells those last two apart, once at `debug` until that
  surface paints: `Use all screens: surface N's picture at X,Y is in no
  view's part, …`, or `… has nothing to paint, …`. Either line is a finding.
- Which view draws a picture, and what of it, comes from the wasm: each
  `onH264` object carries `part`, the index of the view whose monitor holds
  the picture's corner, or `null`, and `clip`, what to paint of it, or
  `null` for nothing, from core's `picture_clip` against the last
  `onResize`'s parts. A picture with a `null` part goes on the tab's window.
  A bitmap is drawn into every view whose part it falls on.

#### Placement

- With the tab on the second display, its monitor is the primary and the
  laptop's lands at a negative left, which works as it does with the tab on
  the laptop.
- With Chrome's default page zoom at 110%, Connect refuses with
  `Use all screens: set the page zoom to 100% …`, which also names the
  setting, since Cmd+0 resets to the default.

#### Six minutes with the tab out of sight

1. Cmd+Tab from the tab to another application. It can take a second try
   before the laptop's Space stays on it.
2. The second window shows `the session's window on <label> is hidden: to
   bring it back, right-click Chrome in the Dock and choose "<tab title>"`
   without taking the focus, and the clock keeps ticking: the second
   window's stream is acknowledged from a hidden tab.
3. After six minutes, go back through the Dock (the tab's title is
   `<who> — remo`): `queued` reads 0 B, the laptop's monitor is current at
   once, and both surfaces' rows in the video group rise.

#### Endings

- Cmd+W on the second window: the bar's status line reads `the window on
  <label> was closed; its monitor stays in this session until you
  disconnect`, `companion` reads `closed`, the tab's monitor stays live, and
  `queued` stays at 0 B.
- Disconnect: the second window closes, the tab leaves full screen, and the
  card shows.
- The proxy stopped on the server (`pgrep -x remo-proxy | xargs -r kill`):
  the same.
- The proxy stopped with the tab out of sight: the second window stays, shows
  the reason and the hint, and closes when the tab comes back.
- The tab reloaded: record whether the second window closes. The tab closes
  it from its `pagehide`; if `close()` does not work there, the second
  window keeps its last picture until it is closed by hand.
- A file dragged onto the second window does nothing.
- Full screen again, from each window:
  1. Holding Esc for about 2 s ends that window's full screen, and covers its
     view with `click to return to fullscreen`. Record whether the other
     window stays full screen.
  2. Click (on macOS the first click may only bring the window forward): the
     window is full screen again. One that comes back at another size makes
     the status line read `the window on <label> came back at another size;
     reconnect to use it`.
  3. Back at its own size, the view has the keys: a key typed next, with no
     click on the picture, reaches the remote desktop.
  4. A short press of Esc leaves both windows full screen.

### Full-screen mode: the input

#### The pointer

- Over each view, the remote pointer sits under the real one.
- A remote window dragged from the laptop onto the other display and back
  crosses with no vertical jump, and so does a drag that starts in the
  second window and crosses onto the laptop. No drag across the border ends
  early.
- After Cmd+W on the second window, a drag in the tab stops at its edge.
- The first click on the window that is not in front is swallowed, as
  expected, and scrolling over it scrolls what is under the pointer.
- The right and middle buttons work.
- A chord in each view, left held, right pressed and let go, then left let
  go, leaves nothing held.
- The pointer has the right size on both displays, and goes from both when
  the server hides it. Record whether it shows over the window that is not
  in front.

#### The keys

- Typing works in each window after a click on it, and in the tab after
  Cmd+W on the second window and after using the bar. That may need a click
  on the tab's view first, since its keys come from the view's canvas and
  nothing focuses it.
- Cmd+W on the second window closes it (the status line says so), and
  Command's release after it opens no Activities.
- Cmd+T in either view keeps both windows full screen, and reaches the
  remote desktop as Super+T.
- A Cmd+Tab away from either window sends no Super, so Activities does not
  open, while a single tap of Super does.
- Super-drag moves a GNOME window from either view.
- Cmd+C and Cmd+V leave nothing held: a terminal shows no repeated letter.
- Esc behaves as the Keyboard Lock check in the multi-monitor design found.
- Last, since it ends the session, Cmd+W in the tab closes the tab.

### Window mode

The window mode is mostly checked by a harness, with nobody at the keyboard,
then briefly by hand. What it expects, and what each answer changes, is in
[the tab's screen as an ordinary window in "use all screens"](../design/2026-09-28-use-all-screens-window.md),
under "Checked at the desk".

#### The window

- The tab is maximized on its screen, which the layout's numbers assume: on
  the laptop its view is `(0, 170, 1800, 999)` CSS pixels, below Chrome's
  87 pixels and the bar's 44, and `layout sent` reads `7440 × 2338, 2
  monitors`, with `monitor 1` at `3600, -340`.
- Chrome must have exactly those 87 pixels: an infobar or a bookmarks bar
  moves `monitor 1` up and `part 0` down, by two device pixels per CSS
  pixel. So a harness records `outerHeight - innerHeight` and
  `outerWidth - innerWidth` before every Connect, and treats anything but 87
  and 0 as its own fault.
- Connect with the mouse: the page places the tab's viewport by the click's
  `screenX - clientX` and `screenY - clientY`, and logs at `debug`
  `Use all screens: the tab's corner is 0,126, from a pointer sample`.
- A Connect by Enter, with no click since, gives the same corner
  `from the window's chrome`, and is refused in a window with something at
  its sides, such as a side panel.
- The second window takes the focus when it opens, so one click on it makes
  it full screen. Esc is locked in the second window alone; in the tab it is
  an ordinary key, since Keyboard Lock needs full screen.

#### The switch and the platform's default

On a Mac the switch is off, with nothing stored, and its hint says
`off by default on macOS`. Turned on, the next Connect is full-screen mode,
and it stays on across a reload, a theme change and a change of Swap Alt and
Meta. Elsewhere it is on by default.

#### The stretch

- A window resized, moved or changed inside during a session shows its
  monitor scaled into the new room, its proportions kept and black around it,
  until the monitor follows the window (below). The page logs
  `Use all screens: the tab's view is now 22,336, 1200 × 666, from the
  window's chrome` once the window settles, or at the next input after a
  move, which no event reports.
- A press on the black is cancelled, so the keys stay on the view: a key
  after one has to reach the remote desktop.
- A window moved off its screen, zoomed, too small, or refused by the page's
  layout has its view taken away, under a note that says what to do.
- A window whose frame has sides, with no click since, is placed again by a
  click on its note, which gives the view's canvas the focus, so a key after
  it has to reach the remote desktop.

#### The monitor follows the window

What to look for is in
[the tab's monitor follows its window in "use all screens"](../design/2026-09-29-use-all-screens-follow.md),
under "Checked at the desk".

- A change of the window's size asks the server for the layout the new room
  needs, once the window has stopped changing. The console logs at `debug`,
  for example, `Use all screens: asking for 2400 × 1910 at 0,0 and 3840 ×
  1600 at 2400,-384`, once per change however long the drag, and the bar
  says `resizing the monitor in this window to 2400 × 1910…` until the
  answer.
- Statistics' `Layout sent` and `Monitor N` rows show the layout asked for
  from that moment.
- The answer is the next resize: its `part N` rows, two new surfaces in the
  video group and no old one, the view's box filling its room with no black,
  and the bar's line cleared. The pictures after it are the new surfaces'
  first frames.
- A window moved without a change of size asks for nothing, and neither does
  anything while a button is held in either view.
- With no answer in five seconds, the bar says `no answer for the monitor in
  this window; it stays 3600 × 1998`, and the view stays stretched.
- A view shown at another size than its part once nothing is pending, as
  after an answer of another size, has the bar say `the monitor in this
  window is scaled to fit it: the server did not give it the window's size`.
- The second window's monitor follows nothing: with the screens changed
  during the session, the bar says `the screens changed; the monitor on
  <label> stays as it was measured until you reconnect`.
- Full-screen mode asks for nothing.

#### Hidden windows

Cmd+Tab can leave a screen on another application's own Space. A hidden
second window is named in the bar, with the Dock's window list as the way
back, in both modes. A hidden tab is one line at the top of the second
window's view in window mode, ending
`, or its tab, if another tab is in front`.

#### The harness

The harness for the window mode is kept outside the repository: a script
with a small Swift tool for clicks and keys through macOS's event tap. It
runs against a proxy on the server serving HTTPS on 9000 from a checkout of
the change. It:

- starts its own Chrome with remote debugging on a loopback port, a fresh
  `--user-data-dir`, `--no-first-run` and `--no-default-browser-check`, and
  no certificate flag, since `--ignore-certificate-errors-spki-list` shows an
  infobar that would move every number above. It accepts the certificate over
  DevTools (`Security.setIgnoreCertificateErrors`) instead, or runs over the
  SSH tunnel;
- grants `windowManagement` for the page's origin
  (`Browser.grantPermissions`), opens `?log=debug`, and checks first that the
  page is a secure context, that the permission is granted, and that
  `navigator.platform` says macOS;
- reads both credentials from the server's `.env` over SSH into its
  environment, never into its output or report, and signs in at the login
  screen as the test account;
- reads "Displays have separate Spaces" from
  `defaults read com.apple.spaces spans-displays`;
- records the clicks it takes rather than judging them, since with DevTools
  attached the first click on a window that is not in front goes through.

#### By hand, with no DevTools

Signed in as the test account, with `watch -n1 date` on the second window's
monitor:

- the clock ticking for six minutes with the session's tab in the background
  after a Cmd+T;
- the remote pointer under the real one in a view stretched smaller and
  larger;
- a drag across the border with no vertical jump;
- Option-click and Window > Zoom each maximizing without a Space;
- a bookmarks bar shown, and a page zoom, during a session;
- the hidden-window checks with a physical Cmd+Tab;
- Cmd+Q in the tab, with Chrome's quit warning on.

## Before a release

On the build with the change in it:

1. Both full-screen checks again: the windows and the pictures, and the
   input.
2. The permission, the layout and the pictures once in Edge.
3. On the server, the headless checks: the plain harness run of
   [checking a browser change](test-server.md#checking-a-browser-change)
   exiting with 0, its "Two monitors in this window" check, and the refusal
   check above.
