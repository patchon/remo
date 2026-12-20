# Design: a sign-in that runs out while a reconnect waits

Date: 2026-12-17
Status: **decided** (the maintainer's ask of 2026-12-17: confirm it and build
the fix) and built.
Scope: the page (`static/index.html`, pure helpers in `static/input.mjs`, the
reading of `proxy.json` shared with `static/store.mjs`). No change to core, the
wasm or the proxy.

## 1. What happened

On 2026-12-17 the maintainer came back from lunch to a remo tab that said it
was reconnecting and never did. They opened remo in a new tab, which asked
them to sign in again, and the old tab came back by itself
moments later. Read off testhost's logs (times CET):

- The tab's session opened at 12:54:13 and was cut on the way at 15:38:19
  (the proxy: `browser side ended, no close frame`; GNOME Remote Desktop:
  the connection died).
- From 15:38 to 15:54 nothing from that tab reached the proxy. The note the
  tab sent when it was back says 6 attempts.
- 15:53:57: the new tab's page load; 15:54:16 the old tab's attempt reached
  the proxy and rejoined the session with its token, 19 s later.

Cloudflare Access's own log for testhost's application (read through the API,
times and outcomes alone) has the cause: the sign-ins before that were
at 2026-12-16 12:56:55 and then 2026-12-17 15:53:55. The application's
session lasts 24 hours (a setting of the gateway's), so the
sign-in ran out at 12:56:55, three minutes after the session's socket had
opened. An open socket is not cut when the sign-in runs out; every new one
is refused until the person signs in again, and the tabs of one browser share
the new sign-in, which is why the old tab got through 19 s after the new tab
signed in.

## 2. What the page sees, measured

Chrome (headless, on testhost) against the public edge with no sign-in and with
a cookie of the right name that is no valid token, the document made by
DevTools at the real name so that its requests are the page's own
(2026-12-17; nothing reached the proxy):

| Request | What the page gets |
|---|---|
| `new WebSocket('wss://<host>/ws?…')` | `error`, then `close` 1006, no reason, not clean |
| `fetch('proxy.json', { redirect: 'manual' })` | `type: 'opaqueredirect'`, status 0 |
| `fetch('proxy.json')` (redirects followed) | `TypeError: Failed to fetch` |

The edge answers each with a 302 to the Access sign-in on
`cloudflareaccess.com`. A socket's handshake answered with anything but 101 is
failed (RFC 6455 4.1), and the browser hides why from the page (WebSockets
standard, "fail the WebSocket connection"): the socket a sign-in refuses is a
socket a network that is down refuses, byte for byte, so the page counted
each as a connection not back yet, reconnected, and with the tab shown gave up
after its eight attempts with words that blamed the network. A fetch that
follows the redirect fails as a network fails too, the sign-in's host sending
no CORS header. A fetch that does not follow it gets the redirect itself as an
opaque-redirect filtered response (Fetch standard, 4.4 HTTP-redirect fetch,
redirect mode "manual"), which a network that is down never gives.

Not measured: what the edge answers a token that was valid and expired,
which the tab's attempts in section 1 met (they never reached the proxy,
as these did not). If it is neither a redirect nor a 401, the page
reconnects as it did before this change.

## 3. The rule

**A reconnect's attempt whose socket never opened asks the proxy's address for
`proxy.json` before anything else is decided** (`askGateway` in
`index.html`): a same-origin fetch, `redirect: 'manual'`, `cache:
'no-store'`, given `SIGN_IN_PROBE_TIMEOUT_MS` (5 s). `gatewayAnswer` in
`input.mjs` reads what came back:

- an opaque redirect, or a 401 (RFC 9110 15.5.2: authentication is asked
  for, as a gateway's basic auth asks), is **`sign-in`**: something in front
  of the proxy asks for a sign-in;
- a 200 whose body is the proxy's own `proxy.json` (`readProxyInfo`, the one
  reading of it, which `parseProxyInfo` in `store.mjs` is built on) is
  **`proxy`**: the proxy is there;
- a fetch that fails or times out is **`unreachable`**;
- anything else is **`other`**.

Only `sign-in` changes anything. A 403 is not taken for one: a gateway that
refuses a person who is signed in asks for nothing a new sign-in gives.

**While the answer is `sign-in`, the reconnect waits for the person and
spends nothing** (`waitForSignIn`):

- the attempt that found it is not counted, nor is any made while it lasts,
  so the eight attempts are left for a network that is down, and the wait
  never gives up by itself: only the person can sign in;
- the loading view says `You seem to be signed out of your sign-in
  provider` over `Sign in again, and this page reconnects by itself`
  (`signInLines`), the robot standing by as for any reconnect, and under
  them `Sign in again`, which opens the page's own address with `?signed-in`
  in a popup window that closes itself once signed in (section 6), and where
  the browser opens no popup in a new tab (the link's own `target="_blank"`,
  `rel="noopener"`); the gateway takes either through its sign-in and back.
  The words name no gateway: Cloudflare Access, a gateway's basic auth and
  any other sign-in in front of the proxy are the person's sign-in provider,
  and `seem` since the page reads a redirect, not the gateway's reason;
- the bar says it once as a notice, and Logs once at `warn` what answered;
- it asks again every `SIGN_IN_PROBE_MS` (3 s) while the page shows, every
  `RECONNECT_HIDDEN_MS` while it is hidden on a computer, not at all while
  it is hidden on a touch screen or the browser says it is offline
  (`signInProbeDelay`), and at once when the page shows or gets the focus,
  when the browser is online again, and when a page that signed in says so;
- an answer other than `sign-in` ends the wait, and the attempt goes at
  once, with the lost session's token, so that it rejoins the session as on
  2026-12-17; what becomes of it follows the reconnect's rules as before.
  Disconnect ends the wait as it ends any reconnect.

**A page opened with `?signed-in` tells the others and closes itself**
(`signedInHere`): it posts `{ kind: 'signed-in' }` on the BroadcastChannel
`remo-sign-in` (HTML 9.5), which a waiting page hears as its cue to ask at
once, and calls `window.close()`, which closes the popup Sign in again opened.
Where the browser does not close it (a tab the link opened, which has been
through the sign-in's pages, is not script-closable, HTML 7.2.2.1), it says,
plain, `You're signed in again` and `The remo tab you came from reconnects by
itself. This window can be closed.`, and takes `signed-in` out of its own
address. It connects nothing: a Connect there would take the session from the
tab that waits.

**A Connect from the card whose socket never opened asks the same way**, and
for `sign-in` the card's box says `You seem to be signed out of your sign-in
provider` and `Reload the page to sign in again, then connect.`: there is no session to keep, and a
reload goes through the sign-in and back. The card says the failure at once as
before, and the answer replaces it only while the card still shows it.

**The next session's note to the proxy says the wait** (`endNote`'s
`signIn`): `back after N attempts and a sign-in`, so the proxy's log tells a
sign-in from a network.

The page does not name Cloudflare, Access or Google: it says what it measured,
that the proxy's address asked for a sign-in, and the same holds behind any
gateway that redirects to a sign-in page or asks for HTTP authentication.

## 4. Checks

- `make test_js`: `gatewayAnswer` on every kind of answer, `readProxyInfo`,
  `signInProbeDelay`, `signedInHere`, the words (`signInLines`, the card's
  rows), `endNote`'s `signIn`, and the wiring guard (`SIGN_IN_GUARD`: the
  probe's options, the link's address, its new tab and `noopener`, the
  channel on both sides, each held by a change it has to catch). Page runs:
  a reconnect that finds a sign-in waits three minutes asking every 3 s,
  makes no attempt and gives up nothing, hears a page that signed in, and
  rejoins with the lost session's token, its note saying the sign-in; one
  shown again asks at once, and a lost attempt after the wait counts as the
  first; an address that answers as the proxy, not at all, or 403 leaves the
  reconnect as it was; the card's Connect; the `?signed-in` page.
- In the browser, run 2026-12-17 in headless Chrome 158 on testhost: this
  tree's proxy, and in front of it a gateway of a check script's own (in the
  scratchpad, never in the tree) that signs a browser in by a cookie, as
  Cloudflare Access does, and on a signal forgets every sign-in and cuts every
  connection. A session at the lab's xrdp sign-in window (no account signed
  in), the gateway's sign-in expired: 1.0 s later the view said the two lines
  with Sign in again, the bar its notice; 12 s later still the same, the
  probe asked every 3 s and answered by the gateway's 302 each time, no
  socket tried. A press on Sign in again opened a new tab, which went through
  the gateway's sign-in to the card's `You're signed in again`, its address
  without the word; the tab that waited, hidden behind it, was back in the
  session 0.4 s after the press, by the channel, and the proxy's log had the
  note `back after 1 attempt and a sign-in, 14.6 s later`. Then, back at
  the card with the gateway's sign-in expired again, Connect: 0.7 s later the
  card's box said `Your sign-in has run out` and `Reload the page to sign in
  again, then connect.`
- Against the real edge, by the maintainer: a tab whose sign-in has run out.

## 5. Not covered

- A gateway that answers a sign-in some other way (a 200 with its sign-in
  page at every address) is `other`, and the page reconnects as before.
- A tab the link opens where the browser opened no popup does not close
  itself: a page may close only a window a script opened, or one with a
  single history entry (HTML 7.2.2.1, script-closable), and the tab has
  been through the sign-in's pages, so it says it can be closed.

## 6. A popup, and words for any sign-in (revised 2026-12-18)

The maintainer tried it on 2026-12-18, with the remo application's tokens
revoked at Cloudflare and the network cut for a moment, and it worked as
written. They asked for two changes: words that name no particular sign-in,
`something like "you seem to have been logged out from your external
authentication provider - press the button to sign in again"`, and a popup in
place of a new tab, which closes once signed in.

**The words** are theirs in the page's vocabulary (`docs/design/2026-10-19-wording.md`:
sign-in is the one word, so signed out and sign-in provider, not logged out
and authentication provider), held within the stage line's two lines of 12 px
at a phone's 92 % of its width (about 55 characters a line, so each of the
two lines is one): `You seem to be signed out of your sign-in provider` and
`Sign in again, and this page reconnects by itself`.

**The popup** is opened by Sign in again's click, in its activation
(`openSignIn`): `window.open('', SIGN_IN_WINDOW, signInFeatures(...))`, a
window of 480 by 640 CSS px centred on the page's own (`signInFeatures`, held
inside the screen it is on), its opener taken away before it is sent to
`?signed-in` (`opener = null` on the still same-origin blank window, so
nothing the sign-in's pages run can reach back to the page that waits, as
`noopener` would give, while the page still learns whether the browser opened
a window at all). Where it did, the link's own navigation is cancelled; where
the browser opened none (a popup blocker), the link opens its new tab as
before. Not in Use all screens, where no reconnect runs and an open() would be
a second popup of the click (the C guard).

**Measured in Chrome 161, 2026-12-18**, before it was built: a page on one
origin opened a popup by a click, the popup went through a 302 to another
origin's page sent with `Cross-Origin-Opener-Policy: same-origin`, as Google's
sign-in pages are, and from there back to the first origin, which posted on a
BroadcastChannel and called `window.close()`. Opened with its opener, with
`opener = null` set at once and with `noopener`, the popup came back with no
opener and a history of two, and each time `window.close()` closed it: a
window opened by `window.open` stays script-closable (HTML 7.2.2.1) through
the browsing context group switch COOP makes. Not measured: Cloudflare's and
Google's own pages, which the maintainer's next sign-in will be.

**Checked in the browser, 2026-12-18**, as on 2026-12-17 (headless Chrome 161,
the check's own gateway in front of this tree's proxy, the lab's xrdp sign-in
window): the view said the new two lines with Sign in again; the press opened
one popup, which went through the gateway's sign-in, was back on the page and
had closed itself 0.2 s after the press, and the tab that waited was back in
the session 0.4 s after it, its note to the proxy `back after 1 attempt and a
sign-in`; the card's Connect said `You seem to be signed out of your sign-in
provider`. The longer line is about 285 px wide there, inside a phone's
331.
