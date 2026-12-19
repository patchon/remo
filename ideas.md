# Ideas

This file keeps ideas that may be worth doing one day, each with what is
known about it.

- None of them is work anyone has decided to do: that is the [todo
  list](todo.md), which stays short.
- An idea moves to the TODO list when the maintainer picks it up.
- The first of them moved here from the TODO list on 2026-11-02, at the
  maintainer's ask, each with its text as it stood.

## Proxy

### Single-target mode

From the "Later" section of [the island](docs/design/2026-10-26-island.md),
to be designed on its own: a proxy whose allowlist names exactly one target
(such as `--allow 127.0.0.1:3389`) tells the page so before connecting, and
the card asks for the user and password alone, saved connections coming down
to which account. Today the proxy tells the page nothing before an attempt
and, without `--show-dial-steps`, little after (PRX-02), so the design
decides whether naming the one target up front, to a page already behind the
sign-in gateway, is acceptable, and how the page learns it (a step line, a
header on the page, an endpoint).

### Single sign-on: the maintainer's decisions

[Single sign-on, what is possible and what to
build](docs/design/2026-10-17-single-sign-on.md) answers "SSO via OAuth?".
OIDC belongs at the gateway (oauth2-proxy and nginx, no proxy code), and the
proxy's next step is a trusted user header for its log lines. For grd 51,
Kerberos is the only route into the session, and for the browser only the
gateway-delegation route remains (the design's phase 4, for a client since
removed, was dropped on 2026-10-18). Nine open decisions, none built.
### GDM sign-in with the IdP account (SSO doc, section 5)

The maintainer's chosen direction for the last prompt: an OIDC PAM module on
the RDP host (authd, Ubuntu only, or FreeIPA's external IdP on Fedora). No
code in this tree. Next: the section's step-0 spike in a VM: does a remote
GDM greeter show the device code, and what does a second login ask for.

### Revisits from the browser's cache: content-hashed asset names

The maintainer's choice of 2026-11-06: not for the first release (P-22 and
RD-3 in `docs/audit/2026-11-06-release-review/`, measured there). Every
embedded file is `no-store` (CLAUDE.md, decided 2026-10-20, after a back
navigation ran the build before a deploy under `no-cache`), so every visit
downloads everything again, the wasm (477 KB brotli) included. An ETag cannot
make that safe: under `no-cache` Chrome 158 ran the old page and its module
from its caches on a back navigation after a deploy, unvalidated, beside a
new worker. What can: each JS and wasm file named by a hash of its content
and served `private, max-age` long with `immutable`, the page itself staying
`no-store`, so it always names the current files and a deploy changes the
names. A revisit within one build then downloads about 624 KB less (−74 %),
the card ready 0.6 to 0.7 s sooner on Fast 4G and 3.4 s on Slow 4G; a first
visit, and the first after each deploy, gain nothing. The sweep's notes:
`private`, never `public` (Cloudflare caches); a hash of at least 64 bits;
one id for the wasm and its glue and another for the page's JS (with one id
for all, 69 of the 129 changes made before 2026-11-06 would have changed it,
the wasm only 6); the favicon versioned too, or given a short lifetime of its
own (`private, max-age=86400`, P-18's option a), since under `no-store`
Chrome fetches it again at every reload and session end and Firefox at every
start; the wasm's URL passed through `init({ module_or_path })` rather than
rewriting the glue. It touches `remo-proxy/build.rs` (the names),
`src/lib.rs` (routes made from them), the page's and the worker's references,
the proxy's tests, and narrows CLAUDE.md's `no-store` rule. Next: the
page-load probe in `tools/` (committed with the comment stripping) for first
visit, revisit, reload and back after a deploy, in Chrome, Firefox and
Safari.

### Fetch the server's pin from the running server

The maintainer's wish of 2026-11-07, with the container (see the [container
guide](docs/container.md)): today the pin is printed on the machine that runs
gnome-remote-desktop, from its certificate file, and given to the container
at its start. A `pin` mode of the image (or of the proxy) could do what the
[test server guide](docs/testing/test-server.md) describes in words: send an
X.224 Connection Request asking for TLS, finish the handshake, and print the
SHA-256 of the certificate's key with the certificate's subject and dates, so
a machine that cannot read grd's certificate file gets the pin too, with no
restart after a first connect. It needs a TLS client that reads a server's
key without trusting it, which CLAUDE.md's one-verifier rule forbids in the
binaries today, so an exception is written first and the code lives in
`remo-tls`, the one place a certificate is checked. Trusting on first use
(the container fetching and keeping the pin at its first start) would make
the start truly one command, at the cost of trusting whatever answers that
first time.

## Devices

### USB devices a connection remembers

The camera's and the microphone's switches are each connection's since
2026-12-04 ([a camera, a microphone and usb devices from this
computer](docs/design/2026-12-03-camera-microphone-and-usb.md), 11); a USB
device is still picked each session. The browser keeps which devices the page
may open (`navigator.usb.getDevices()`), and the page lists them with Share,
so a connection could name devices (vendor, product and serial number) to be
given to a Windows server again at each sign-in. Not asked for, and it wants
its own yes: a device shared is taken from this computer, and only Windows
takes one.

### A smart card reader in the session

Asked 2026-12-04, twice. RDP carries one as MS-RDPESC, the PC/SC calls over
`rdpdr`, which Windows and gnome-remote-desktop 51 take (the same design,
10), and core already answers `rdpdr`'s initialization for sound. What is
missing is the client's end: a web page has no PC/SC, by design. The Web
Smart Card API's own explainer names remote access as a use, "letting the
remote machine access the host's card reader as if it were directly connected
to it", and recommends the API for Isolated Web Apps alone, PC/SC being "a
rather low level API, which makes it powerful while at the same time hard (or
impossible) to differentiate legitimate from malicious use": a page could
read an identity card, or disable a card for good by using up its PIN
attempts. So the ways there are, none of them a change to the page alone: the
page packaged as an Isolated Web App for a managed ChromeOS device; a helper
program on this computer that the page talks to (PC/SC on one side, a local
socket or native messaging on the other), which is a native client's worth of
installing and signing on three platforms and out of this product's scope as
it stands; or, outside remo altogether and not tried here, the reader's USB
carried to the server by the kernel's USB/IP.

## Core

### The proxy's leg to the server, timed

The page's own round trip is to the proxy and back ([a round trip of our
own](docs/design/2026-11-17-a-round-trip-of-our-own.md)), since the proxy is
a pipe toward the server and reads nothing; where the proxy does not stand
beside the server, a stall or a long way on that leg is seen only by a server
that measures itself (gnome-remote-desktop). The kernel's own estimate for
that socket (`TCP_INFO`'s `tcpi_rtt` on Linux, `TCP_CONNECTION_INFO` on
macOS) could go back with the answer to the page's ping; reading it needs
`unsafe` or a new dependency in the proxy, which is why it was left.

### AAC from a Windows server, in place of PCM

Windows sends FreeRDP its sound as AAC and sends remo PCM at 44.1 kHz, 16
bits, two channels, about 176 KB a second while anything plays, since remo
offers PCM and Opus alone and Windows has no Opus (SC-19 of [server
compatibility](docs/audit/2026-11-16-server-compatibility.md), 2026-11-17).
Offering `WAVE_FORMAT_AAC_MS` (MS-RDPEA 2.2.2.1.1's formats, the tag FreeRDP
offers) would need the browser's `AudioDecoder` to take AAC, which Chrome and
Safari do and Firefox on Linux may not, asked with `isConfigSupported` as
Opus is, and the stream's framing read from a recording first: what Windows
puts in a Wave2 PDU as AAC (raw frames, ADTS or HEAAC's own header) is not
known here. Worth it over a slow link; on a LAN the PCM costs nothing a
person hears.

### Tiles decoded on several threads

A server that sends no H.264 (xrdp, a gnome-remote-desktop with no hardware
encoder) sends a scrolled page as the whole screen in Progressive tiles 30
times a second, and core decodes them on the browser's main thread: about 30
ms a screen of 1280 x 800 after [a screen of tiles in
time](docs/design/2026-11-18-a-screen-of-tiles-in-time.md), of the 33 there
are, on the machine it was measured on, and more for a larger screen or a
slower machine. Entropy decoding is the largest part left (5.7 s of the
thread's 15 on the suite's recording) and serial within a tile, but tiles are
independent of one another: a few workers, each with its own instance of the
decoder and the tiles it has decoded, could take a screen's tiles between
them and hand what they painted to the thread that draws. It needs the
decoder's kept coefficients (difference tiles, a frame's shared tiles) to
live with the worker that owns the tile, and the order of a frame's bitmaps
kept. A leaner entropy decoder is the smaller step: one written for the
question, the window loaded afresh at each term and the run of 1s counted in
one step, measured 22 % faster natively and was not taken (the same design,
6).

### Seeds or targets for what six hours of fuzzing did not reach

After the campaign of 2026-11-21 the corpora of all 25 targets ran 80 in 100
of the lines the targets compile in ([the fuzzing
campaign](docs/audit/2026-11-21-fuzz-campaign.md), What the corpora reach).
The graphics channel is reached nearly whole; the readers of the server's
bytes with the most lines not run are the clipboard's image readers
(`parse_dib` 24 lines, `gif_size` 12, `jpeg_size` 5), a remote file's answers
(`on_file_response` 23), the legacy Surface Bits command
(`parse_surface_bits_cmd` 16), CredSSP's `authenticate` (11) and the login's
branches no script takes (`connection_sequence` 35). Not known: which of
these a seed would reach in the target that exists (the clipboard target's
image seeds are a PNG, a DIB, a DIBv5, a DIB after a failed DIBv5, a GIF and
a JPEG, each one shape of its format) and which the driver's set-up rules
out. The first step is to read `missed.txt`'s lines for each against its
target's driver; `recordings/fuzz/run/coverage.sh` makes the report again.

### A lower bound on what one graphics message's copies hand on

One message's copies may hand a frontend 1 GiB of bitmaps (`copy_budget`,
`MAX_SURFACE_BYTES`; CH-5). The fuzzing campaign of 2026-11-21 measured its
price (FZ-6 of [the fuzzing
campaign](docs/audit/2026-11-21-fuzz-campaign.md)): a message of 1.6 kB, 81
CacheToSurface of one cache entry, was 129 MiB of bitmaps and 70 to 190 ms of
core's thread natively, so one at the bound is 0.5 to 1.4 s, and a server
that sends them one after another keeps the page's main thread busy. That is
a slow or frozen tab on a server the person chose, nothing read or written
that should not be, which is why it was left. Next, if it is picked up: the
most any message hands on in the recordings at hand (a whole desktop once, by
expectation: 33 MiB at 4K), and a bound a few times that; and the browser's
own cost of a message at the bound, which is not measured.

### A malformed bitmap stream refused whole in every case

ClearCodec's and Progressive's rule is that a stream that does not decode is
refused whole and its area stays as it was, and the campaign of 2026-11-21
found streams no encoder makes that core paints all the same (FZ-3 to FZ-5 of
the same audit): in Progressive a region outside a frame, a tile with an
empty component, a band shifted by 16 bits or more, a term cut by the end of
its data, a tile twice in a region; in ClearCodec a V-Bar hit on a column of
another height and an NSCodec plane that ends early; in Planar a run past its
row's end and planes cut short, which is the legacy path's decoder's
leniency. None is unsafe and no server recorded sends one, so refusing them
would change nothing a person sees today, and could refuse a server not yet
met that is sloppy in one of these ways and works now. Left as it is for that
reason. If one is picked up, each case is a failing test first, and `make
gfx_replay` and `make suite_replay` over every recording after.

### The order of bitmaps and H.264 pictures inside one message, on a surface the page draws

Core hands a graphics message's bitmaps and its pictures on as two lists, so
a frontend cannot tell which of the two the server drew last where they
overlap inside one message. Since 2026-11-17 this is a surface of H.264 alone
only (gnome-remote-desktop's), where a server sends no bitmap: on a surface
core paints, as a Windows server's is, every picture is kept by the page and
drawn at its step, in its place among the bitmaps (SC-34, after SC-20's
read-back of every picture). If a server is seen to put both on a surface it
never painted otherwise: one list of the message's output in the server's
order, bitmaps and pictures both.

### A redirect password that is a cookie breaks the redirect

`ServerRedirection` reads Password as UTF-16 text, as grd sends it, but
MS-RDPBCGR 2.2.13.1 allows an opaque cookie or encrypted blob to pass back
unchanged: a Connection Broker's fails to parse or is cut at a NUL. Keeping
it as bytes means `Credentials` (`client/options.rs`) carrying bytes into
Client Info. (inventory 2026-10-17, CL-27)

### Kerberos sign-in, in place of NTLMv2

The maintainer's ask of 2026-11-06, after reading up on NLA. Core's CredSSP
carries NTLMv2 only (`protocol/nla/`): that is what a password sign-in to
gnome-remote-desktop and to Windows outside a domain is, and Microsoft
deprecated NTLM in 2024, announcing IAKerb with a local KDC to replace it on
machines outside a domain. Under this tree's protections (the exchange inside
the browser's verified TLS, CredSSP's nonce-hashed key binding, the MIC) the
one weakness left is offline guessing of the password from a captured
exchange, open only to an impostor under `--insecure-server-tls` (the
readme's "Choose how the browser checks the RDP server"). What is known:

- grd accepts Kerberos since 50.beta (single user) and 51.rc (system mode): a
  keytab for a `TERMSRV/<hostname>` principal, beside or instead of the NTLM
  SAM file (`src/grd-session-rdp.c:1592-1663` on `main` and in 51.0; its
  [Kerberos
  guide](https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/blob/main/docs/kerberos.md),
  written for FreeIPA), system mode mapping the principal to a local user
  ([single sign-on, what is possible and what to
  build](docs/design/2026-10-17-single-sign-on.md), its grd section). Windows
  in a domain prefers Kerberos.
- In the browser Kerberos replaces NTLMv2 but not the password: a page has no
  access to the OS's tickets, so the wasm gets a TGT itself, with the
  password typed (the same design, "Kerberos inside CredSSP"). The gain is no
  NTLM exchange to guess and servers that turn NTLM off.
- The page cannot reach a KDC (TCP and UDP 88). Two routes. **MS-KKDCP**,
  Kerberos over HTTPS, as RD Gateway offers it: the proxy, or what terminates
  the page's HTTPS in front of it, would see the AS exchange, whose
  pre-authentication can be guessed offline as NTLMv2's can, which would undo
  "the proxy cannot read your session" unless the KDC exchange runs inside a
  TLS connection of the browser's own to a KDC proxy beyond remo-proxy, or is
  armored (FAST, RFC 6113). **IAKerb** (draft-ietf-kitten-iakerb): Kerberos
  carried through the target server inside SPNEGO, so inside the RDP server's
  TLS, with no KDC to reach; this tree's threat model is kept, once servers
  speak it.
- Core would need SPNEGO (RFC 4178) in CredSSP beside NTLM, a Kerberos client
  (RFC 4120, RFC 4121, AES enctypes per RFC 3962 and RFC 8009), and a realm
  on the card. CredSSP's public-key binding rides on the Kerberos session key
  instead of NTLM's, so the TLS check is untouched. Core's crypto list grows
  (AES, SHA-1, PBKDF2, a CTS mode) from RustCrypto, per the rule against
  hand-rolled primitives. Devolutions' `sspi` (pure Rust: NTLM, Kerberos,
  Negotiate, CredSSP; IronRDP's) is worth reading before writing one, not
  evaluated.
- Next: a FreeIPA realm in a VM with grd 51 set up per its [Kerberos
  guide](https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/blob/main/docs/kerberos.md),
  and an existing client (xfreerdp, mstsc) signing in to it with Kerberos, to
  see the whole path before any code here; then the choice between a KDC
  proxy kept out of remo-proxy's sight and waiting for IAKerb.

## Browser page


### A wake check when the page is shown again

Opening a laptop's lid finds the session's connection in one of three
states: dead (a reset comes at the first send, the reconnect follows at
once), alive, or half dead, alive on the server's side but in TCP
retransmission backoff after the sleep, so that the page's own bytes go up
and nothing comes down for up to two minutes ([the reconnect
design](docs/design/2026-10-19-reconnect.md), What a closed lid showed).
Since 2026-12-19 the silence watch finds the third case 20 s after the page
is shown. A wake check would find it in a few seconds: when the page is shown
again, or a tick comes much later than the one before it (the page was
suspended), send a ping and take no pong and no byte within 3 s as lost,
rejoining at once. A new rule with a threshold: it goes into CLAUDE.md and a
design note first and is measured in the lab (a hidden reconnect, then a
one-way stall of the downlink through `tools/netem_relay.py`). Beside it, a
decision: whether a hidden page should reconnect again once a connection it
made hidden has died hidden, which is what a sleeping computer's brief wakes
do, nine sign-ins an afternoon, each re-creating GNOME's virtual monitor; the
2026-11-25 ask (a tab in the background on a desktop, the network back) is
served by the first.
### The session in a worker, so that nothing the page does is heard

The maintainer's choice of 2026-11-23, as the proper fix where the paste work
of that day is the near one ([a paste in
slices](docs/design/2026-11-23-a-paste-in-slices.md), 11). The problem: the
session's socket, its TLS, core and the sound's scheduling all run on the
page's main thread, and the page schedules sound 150 ms ahead (`audioSlot`),
a block counted as run dry once under 50 ms is left, so any one task of about
100 ms or more is a gap in the sound, whoever's task it is. A paste was one
(173 ms at 8 MiB before that work); what is left after it is the browser's
own hand-over of a pasted text in the paste event (`getData`: 58 ms at 8 MiB,
167 ms at 32 MiB, which no page can cut into pieces), opening About before
its text was laid out lazily (about 100 ms), a collection of garbage, and
core's own long tasks, a screen of Progressive tiles from a server with no
H.264 above all ([a screen of tiles in
time](docs/design/2026-11-18-a-screen-of-tiles-in-time.md)). The idea: the
socket, TLS, core and the wasm's session loop in a worker, and the sound
played from an AudioWorklet that worker feeds through a port, the page left
with input, the DOM and the canvases. Its one premise was measured that day,
in a page of its own: a worker feeding an AudioWorklet 20 ms blocks plays on
with no silence while the page's thread is held for 1.7 s, where the same
blocks scheduled from the page's thread are silent for as long as it is held.
What it does not take away: a task of core's own that holds the worker is
heard the same way, so the offer in pieces stays needed, and a screen of
tiles decoded in one task would move the fault, not end it (Tiles decoded on
several threads, under Core). What it costs: everything the wasm hands the
page becomes a message (bitmaps, which the video worker could take from the
session's worker directly; pictures; cursors; the clipboard; status), what
the page reads off the controller on its tick becomes a snapshot sent over
(Statistics, Monitor, the round trips, the watch for a silent connection),
the page's synchronous calls into the wasm that are geometry stay on the page
(`Desk`, `OneCanvas`), Use all screens has its own rules about clocks and
hidden tabs, and every check of the suite has to pass again. Not known, each
a spike before a design: what the thread hop adds to a key's time to its
picture (`make suite_lag`, the `latency` check); how a worker's socket and
timers run in a hidden tab, where the page's own are slowed to one a second;
whether a browser lets the worker's `AudioDecoder` (Opus) and the worklet's
port carry the sound without the page's thread anywhere on the way, in Chrome
on Windows, a Mac and Android as on Linux; and whether the page's first
interaction can still resume an AudioContext the worker feeds.

### A large text read from the clipboard without the paste event's hand-over

From the same work (the same design, 11): where the page may read the
clipboard, which is where Sync automatically was allowed,
`navigator.clipboard.read()` gives a text as a Blob, read off the main
thread, where the paste event's `getData` hands it over in one task. Measured
in a page of its own, headless Chrome 159: 32 MiB held the main thread 121 to
153 ms through `getData` and 31 ms through the asynchronous read with its
Blob read in a worker (216 to 258 ms and 109 ms on a computer a quarter as
fast). It would bring a 32 MiB paste under what the sound has buffered on an
ordinary computer. Not known: the same on a real desktop's clipboard, which
fetches the text from another application as it is read, and on Windows and a
Mac. It needs the encoding of the text moved to where the Blob is read, a
worker with the wasm's text codec in it, since core's rule for the text
exists once.

### Slices paced by what the socket still holds

Found 2026-11-24 (SC-36 of [server
compatibility](docs/audit/2026-11-16-server-compatibility.md), [a text that
arrives late](docs/design/2026-11-24-a-text-that-arrives-late.md), 8): the
session loop hands a pasted text's slices to `WebSocket.send` a task apart,
so over a slow uplink the whole text is in the browser's socket within a
fraction of a second, and everything sent after it waits behind it for as
long as the upload takes: keys, pointer moves, frame acknowledgements, a
sound block's confirmation. On Windows 11 with the upload at 10 Mbit/s a tone
lost 3.5 of its 10 seconds while 5.2 MB crossed. The loop could send the next
slice only while `bufferedAmount` (WebSocket, the HTML standard) is under a
slice or two, so that what else is sent crosses within a slice's time. Not
tried: what a browser's own network stack and the kernel hold beyond
`bufferedAmount`, which decides how much it helps; and a hidden tab, where
the loop's tasks still run. It would also serve the gnome-remote-desktop
workaround's reading of when a text has arrived, which today costs a ping.

### A slow paste on xrdp

SC-37 of the same audit: a text that takes over about a second to upload is
pasted as nothing on xrdp 0.10.1. Whose wait gives up, xrdp's or the
application's, is not known; reading `sesman/chansrv/clipboard.c` is the
first step. If it is the application's, the gnome-remote-desktop workaround's
way (every chunk but the last sent before the keys, the last one behind them)
would mend it only if xrdp asks for the text before the paste, which was not
looked at.

### A large text from the remote desktop, taken in pieces too

Largest text is each way (the same design, 14), and what comes here was not
measured past a megabyte: core decodes a remote text, cleans it under the
connection's mode and takes its digest in one task, the wasm hands it to the
page as one string, and the page counts its characters and writes it to this
computer's clipboard. An 8 MiB copy made on the remote desktop is likely to
be heard here as an 8 MiB paste was. Next: the live sound check with a copy
made in the guest, the way `--paste-bytes` pastes one, before anything is
built.

### A suite check of the phone's keyboard

The picture's moves as a phone's keyboard comes and goes were measured on
2026-12-07 by a script of that evening ([on a phone, step 3: the on-screen
keyboard](docs/design/2026-10-20-phone-step-3.md), The keyboard moves the
picture once): Chrome told it is a phone, the recording's steps said to the
page (the row's tap, the window 28 px taller, the visual viewport cut, and
back), the picture's place read at every animation frame. As a check of
`tools/suite/live.py` it would hold that the desktop is asked for nothing,
that the picture ends over the keyboard and stays there, and that no frame
moves it more than a glide does, with a flag that puts it there at once shown
to fail; and, since 2026-12-08 (the same design, The bar keeps over the row
of keys, measured by the same script with the bar's, its tab's and the row's
places read too), that a bar on the bottom edge ends 8 px over the row of
keys and gets there in one glide. What a real phone's Chrome does is still
the phone's to show.

### A suite check of a touch screen's density

The desktop asked with the phone's own pixels and with a zoom's ([a zoom of
the desktop's own
pixels](docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md)) was
measured on 2026-12-08 by a script of that evening, outside the tree: Chrome
told it is a phone of 448 x 857 CSS px at a ratio of 2.625 with touch input
(`Emulation.setDeviceMetricsOverride`, `setTouchEmulationEnabled`,
`setEmulatedMedia`), the stage's `input` scene, a pinch and taps made with
`Input.dispatchTouchEvent`, and read: the desktop's size and Statistics'
Scale at sign-in and after each pinch, the canvas's box before and after, the
time from the fingers' lift to the resize, and where the guest says each tap
landed, a tap made as the request goes and one made just after the resize
among them (the ones Windows lost, SC-40). As a check of the suite it would
be `live.py density`, shown to see a fault by a flag that sends a held tap at
once. It needs a guest that takes a scale (Fedora's GNOME, Windows), and
Ubuntu's GNOME fails it by its own doing (SC-41).

### The sound back in step sooner after a burst

With Keep sound whole on, sound that came late behind a burst of pictures
stays late for the target's window of 20 s and then comes back 10 ms a second,
up to 105 s from the ceiling of 1000 ms ([a paste that cuts the
sound](docs/design/2026-12-11-a-paste-that-cuts-the-sound.md), 7.5; left as it
is at the maintainer's word of 2026-12-12). It is the page's own choice and no
server's: what follows was read or computed on 2026-12-11, none of it built,
run in a browser or listened to.

1. Let the target fall 20 ms a second, which today's catch-up of 2 % can
   follow: about 62 s from the ceiling by arithmetic, the sound 2 % fast (34
   cents sharp) for the whole of it.
2. Faster still, replayed that morning over modelled arrival times by a script
   outside the tree, against 59.6 s for today's rule on the same times: 30 ms
   a second with a catch-up of 4 %, 34 to 36 s; a window of 10 s, 21 to 24 s;
   5 % and 50 ms a second, 15.3 s; each 68 to 84 cents sharp where today's is
   34; one splice back, 6.5 s with a jump that is heard.
3. A catch-up that keeps the pitch, one pitch period taken out of each 30 ms
   or so with a cross-fade, as WebRTC's NetEQ does (BSD; about 100 ms a second
   by its own comment): 850 ms in under 10 s with no pitch step, for new
   signal code, a pitch search and a cross-fade, that gains less on music with
   no clear period.
4. A target that forgets a lone burst, NetEQ's way: the 95th percentile of the
   lateness with a half-life of about 20 s, in place of the worst of the last
   20 s.

What every one of them costs: a second burst within the minute cuts from its
start again, which the held target spares today, and a paste is often followed
by another.

Smaller things from the same reading, for the gaps and not the lag: a restart
lead that backs off while the queue runs dry again and again (150, 300, 600
ms), so that a burst is three or four gaps and not 7 to 16, the same silence
in all, to be judged by ear on the lab's burst check; a restart that counts
the blocks already received and not yet decoded, about 80 ms less silence a
clean stall; and a tail of 60 to 100 ms that repeats the block's last pitch
period at a falling level, in place of the 10 ms fade out.

Looked at and not worth it: Opus's own concealment (WebCodecs has no call for
it, and an empty packet fails `AudioDecoder`, so it needs libopus in wasm), a
ready-made stretcher (230 to 650 kB more on every visit, about 100 ms of delay
and an AudioWorklet), and a media element (each underflow a dead stop and a
longer queue).

A change is held by `live.py sound --burst --down-kbit` and `--stall-ms` (The
test suite), each shown to see a fault first.

## Test server

### gnome-remote-desktop's system mode leaves greeter sessions behind on the test server

Every connection to the system daemon has gdm start a greeter session (a
logind session of class greeter under a `gdm-greeter-N` user, with its own
gnome-shell, Xwayland, pipewire and a handover daemon), which the handover's
redirect leaves behind it; some stay. On 2026-10-30 testhost held 20 of them,
the oldest from 2026-10-26, 879 processes and 28.7 GB, far fewer than the
connections made, so the condition is unknown. Not this client's code. Next:
the journal of one leaked session, a connection with another client
(xfreerdp) to rule this client's disconnect in or out, and a cleanup of
greeter sessions older than some minutes with no connection. The greeter is
also where a connection spends most of its 4.5 s to the first picture
(measured 2026-10-30 off the journal: about 3.5 s from the connection to the
handover's redirect). Moved here 2026-11-02: since testhost's restart that
day, one greeter session was left behind after dozens of connections, beside
the login screen of testhost's own display.

### Tell gnome-remote-desktop and PipeWire of the microphone that goes silent

SC-39 of [server
compatibility](docs/audit/2026-11-16-server-compatibility.md) (2026-12-04) is
theirs between them: gnome-remote-desktop sets `node.suspend-on-idle` on its
microphone source, and PipeWire leaves a node so set running with no format
when its recorder pauses and resumes within milliseconds of starting. Two
reports are drafted, with a reproduction that needs PipeWire's own tools
alone: to gnome-remote-desktop, not to set the property on that stream, since
a pause already closes its channel and it loses nothing by it; and to
PipeWire, to bring its commit 52b23384 to the 1.6 releases, with the second
order of events that commit does not close. Not sent: the maintainer's "not
now" of 2026-12-04. The PipeWire rule in the [compatibility
documentation](docs/compatibility.md#a-shared-microphone-can-stay-silent)
stands in on a server meanwhile.

### Tell gnome-remote-desktop of the sound that waits behind its pictures

Read in 51.0 on 2026-12-11 ([a paste that cuts the
sound](docs/design/2026-12-11-a-paste-that-cuts-the-sound.md), 6 and 7): its
encoders have no bound on a picture's bytes (NVIDIA's at VBR with bit rates of
0 and target quality 22, VA-API at a constant QP), its window of
unacknowledged pictures grows with a round trip that holds its own backlog,
from 4 at a round trip of 40 ms toward 60, and sound shares one
first-in-first-out queue with the pictures, so a redraw of a large desktop
through a path of 20 Mbit/s puts the sound a second or two late (measured on
the lab's guest, which encodes in software; section 4 of that design).
FreeRDP's own server shows three remedies, each small: at most 8 frames
unacknowledged, an H.264 bit rate, and from 3.34.2 no new frame while the
socket has not taken the last. A report would carry the lab's numbers and
those lines. Whether to send one is the maintainer's; nothing is filed.
