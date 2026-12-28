# Architecture

This page explains how remo is put together: what each part is, how a
session's bytes move through them, and why it is built the way it is. Read it
before you change the code.

The [readme](../readme.md) describes what remo does and how to deploy it, and
the [development guide](development.md) has the commands. The working rules
that this page explains the reasons for are in `CLAUDE.md`.

## The parts

The project is one protocol library, the browser client built on it, and the
proxy that relays the browser's connection to the server. The workspace has
seven crates:

| Crate | What it is |
|---|---|
| `remo-core` | The RDP protocol engine. It has no I/O, no codec library and no rendering, and compiles for both native targets and `wasm32-unknown-unknown`. |
| `remo-wasm` | The browser client, a `cdylib` and `rlib` loaded by `static/index.html`. |
| `remo-proxy` | The web server that serves the page, sends the browser the certificate policy its flags make, and relays the WebSocket to an RDP server over TCP after its checks, carrying the browser's encrypted records unread. |
| `remo-log` | The proxy's logger, which the live checks use too. |
| `remo-spki` | The one reader of a certificate's public key. It has no dependencies at all. |
| `remo-tls` | The one check of the RDP server's certificate, for every client. Its base builds for every target and is all the proxy takes; `native` is the live checks' handshake, and `web` is the browser's `web::Client`. |
| `remo-live` | The checks against a real server (`make live_login`, `make live_clipboard`). A test harness rather than a client: it decodes no video, and ships nowhere. |

```mermaid
%%{init: {'theme': 'base', 'themeVariables': {'fontSize': '15px', 'lineColor': '#8c959f', 'textColor': '#1f2328', 'edgeLabelBackground': '#f6f8fa', 'titleColor': '#8c959f'}}}%%
flowchart LR
    subgraph browser ["The browser"]
        page("<b>The page</b><br/>index.html, input.mjs,<br/>store.mjs, devices.mjs<br/>canvas, WebCodecs")
        wasm("<b>remo-wasm</b><br/>WsTransport,<br/>RdpController,<br/>the session loop")
        page <--> wasm
    end
    subgraph proxyhost ["remo-proxy"]
        ws("<b>/ws</b><br/>origin, allowlist,<br/>limits, certificate<br/>policy, first bytes,<br/>then a pipe")
    end
    core("<b>remo-core</b><br/>RdpSession#lt;T: Transport#gt;<br/>the whole RDP protocol")
    tlsc("<b>remo-tls</b><br/>the certificate check<br/>and its policy")
    spki("<b>remo-spki</b><br/>reads a<br/>certificate's key")
    logc("<b>remo-log</b><br/>the proxy's logger")
    server[("RDP server")]

    wasm --- core
    wasm -- "web::Client" --> tlsc
    core --> spki
    tlsc --> spki
    ws -- "policy" --> tlsc
    ws -.-> logc
    wasm -- "WebSocket /ws<br/>the browser's TLS" --> ws
    ws -- "TCP" --> server

    classDef client fill:#e8f1fd,stroke:#5271ff,stroke-width:2px,color:#1f2328
    classDef proxy fill:#fff0e6,stroke:#ff7d06,stroke-width:2px,color:#1f2328
    classDef lib fill:#f6f8fa,stroke:#59636e,stroke-width:2px,color:#1f2328
    classDef server fill:#dafbe1,stroke:#1a7f37,stroke-width:2px,color:#1f2328
    class page,wasm client
    class ws proxy
    class core,tlsc,spki,logc lib
    class server server
    style browser fill:none,stroke:#8c959f,stroke-width:1px,stroke-dasharray:6 4,color:#8c959f
    style proxyhost fill:none,stroke:#8c959f,stroke-width:1px,stroke-dasharray:6 4,color:#8c959f
    linkStyle default stroke-width:2px
```

`remo-live` is left out of the picture. It drives core straight to a server
over `remo-tls`'s `native` handshake, as the browser's session would, and
ships nowhere.

## The core

Everything runs through `RdpSession<T: Transport>`, in
`remo-core/src/client/`.

### The transport

`Transport` (`protocol/mod.rs`) has four methods, `send`, `recv_exact`,
`close` and `start_tls`, and that is the whole of the library's I/O. It has
two implementations, and everything above them is shared:

- `WsTransport`, the browser's, over a WebSocket, with the server's TLS run
  inside it by `remo-tls`'s `web::Client`.
- `NativeTransport`, the live checks', over tokio and rustls, through
  `remo-tls`'s `native` handshake.

`start_tls` returns the public key of the certificate the server presented in
that transport's own handshake. That is the key CredSSP ties the sign-in to
(MS-CSSP 3.1.5).

The trait carries a promise that is easy to break by accident. `recv_event`
sends frame acknowledgements and other replies from inside a future that the
browser races against its input queue, and drops whenever input wins. So:

- `send` must commit its bytes before its first `await`, and return without
  waiting. `WsTransport` gets this from `WebSocket.send` being synchronous,
  encryption included; `NativeTransport` keeps a write buffer for it.
- `recv_exact` must keep bytes it has partly read when its future is dropped.
  `WsTransport`'s one `await` is for the next encrypted chunk, which it feeds
  whole to the TLS client before anything else can run (`tls_io.rs`).

If a future dropped halfway through a send could lose bytes, the session
would fall out of step at the next message.

### The connection sequence

`RdpSession::login(transport, &LoginOptions)` (`client/login.rs`) runs the
whole sign-in and returns a session that `recv_event` can read from:

1. X.224, which agrees on the security protocol.
2. TLS.
3. Network Level Authentication: CredSSP with NTLMv2, or RDSTLS on a
   redirected sign-in whose server chooses it.
4. MCS and GCC, which set up the channels.
5. Licensing: most servers say at once that none is needed, and a Remote
   Desktop Session Host asks for a licence ([below](#licences)).
6. The capability exchange.
7. Activation, ending with the server's Font Map PDU (MS-RDPBCGR 2.2.1.22)
   and a request for display updates (Suppress Output, 2.2.11.3.1).

Core sets no timer of its own, so `login_with_deadline` is the same sign-in
raced against a future the caller supplies: a `setTimeout` wrapped in a
future in the browser, and tokio's timer in the live checks.

#### Licences

A company's licence server counts its licences by an ID each client makes
up, so the ID has to last where a login does not. The three layers share the
work:

- **Core** (`protocol/lic/`) speaks the protocol and keeps nothing. A login
  is given the ID and a name (`LoginOptions::license_device`) and the
  licences held (`licenses`), and says what happens through `license_sink`:
  `Asked`, before anything of the ID is sent, and `Issued`, with the licence.
  Without an ID it refuses a server that asks. `License::kept_with` is the one
  rule for which licences to keep: one for each product and issuer, 16 at
  most.
- **remo-wasm** (`license.rs`) carries both ways, as `connect()`'s `license`
  and `onLicense`. A redirected login gets what the login before it was
  issued.
- **The page** (`licenseKeeper` in `static/store.mjs`) has the browser's one
  ID and its licences. The ID is random and stays in memory until a server
  asks. Only then is it stored, so a server that never asks leaves nothing
  behind. If a server ends the sign-in saying the stored licence is no good,
  the licences go and the ID stays.

The ID, the user name and the licence are in no log line, the transport's
trace included. The [design](design/2026-12-28-remote-desktop-licensing.md)
has what a real server did, run by run.

### The read loop

`recv_event()` returns one `RdpEvent` a call, and sorts everything that
arrives by where it came from:

```mermaid
%%{init: {'theme': 'base', 'themeVariables': {'fontSize': '15px', 'lineColor': '#8c959f', 'textColor': '#1f2328', 'edgeLabelBackground': '#f6f8fa', 'titleColor': '#8c959f'}}}%%
flowchart LR
    rx(["Transport::recv_exact<br/>TPKT or fast-path<br/>framing"])
    fp{"Fast-path<br/>update?"}
    fpu("Fast-path updates<br/>bitmaps, pointers")
    mcs("MCS Send Data<br/>Indication, by channel")
    io("<b>I/O channel</b><br/>Deactivate All,<br/>Server Redirection,<br/>Set Error Info,<br/>Status Info")
    msg("<b>Message channel</b><br/>auto-detect, heartbeats")
    snd("<b>rdpsnd</b><br/>RdpsndHandler")
    dr("<b>rdpdr</b><br/>RdpdrHandler:<br/>a printer, a folder")
    rail("<b>rail</b>, and the<br/>window orders<br/>RailHandler:<br/>one program")
    clip("<b>cliprdr</b><br/>CliprdrHandler:<br/>copy intent, clean-up,<br/>echo rule, size limit")
    dvc("<b>drdynvc</b><br/>DrdynvcHandler")
    gfx("<b>Graphics</b><br/>ZGFX, surfaces, cache,<br/>ClearCodec, Planar,<br/>Progressive, H.264")
    devs("<b>Camera, microphone<br/>and USB</b><br/>CameraHub, AudioInput,<br/>UsbHub")

    evB["Bitmap · Painted ·<br/>Pointer"]
    evR["Deactivated · Ready<br/>· Redirect"]
    evA["Audio · AudioAgreed"]
    evC["Clipboard"]
    evG["Bitmap · Painted ·<br/>H264Nal · Pictures ·<br/>PictureRead · Resize"]
    evD["Camera · Microphone<br/>· Usb"]
    evP["Printer · Drive"]
    evO["Program"]

    rx --> fp
    fp -- yes --> fpu --> evB
    fp -- no --> mcs
    mcs --> io --> evR
    mcs --> msg
    mcs --> snd --> evA
    mcs --> dr --> evP
    mcs --> rail --> evO
    fpu -- "orders" --> rail
    mcs --> clip --> evC
    mcs --> dvc
    dvc -- "graphics" --> gfx --> evG
    dvc -- "audio" --> snd
    dvc -- "devices" --> devs --> evD

    classDef io fill:#e8f1fd,stroke:#5271ff,stroke-width:2px,color:#1f2328
    classDef check fill:#fff0e6,stroke:#ff7d06,stroke-width:2px,color:#1f2328
    classDef handler fill:#f6f8fa,stroke:#59636e,stroke-width:2px,color:#1f2328
    classDef event fill:#dafbe1,stroke:#1a7f37,stroke-width:1px,color:#1f2328
    class rx io
    class fp check
    class fpu,mcs,io,msg,snd,dr,rail,clip,dvc,gfx,devs handler
    class evB,evR,evA,evC,evG,evD,evP,evO event
    linkStyle default stroke-width:2px
```

A few things to know before you change it:

- Frame acknowledgements waiting to go out are queued in `pending_acks` and
  sent on the next call. Otherwise a frontend that cancels `recv_event()`
  would swallow an acknowledgement, and the server would stop sending frames.
- A deactivation and reactivation (MS-RDPBCGR 1.3.1.3) runs activation again
  inside `recv_event`, on a session that was already up. That is why
  `login.rs` owns the activation steps, and the read loop calls back into
  them.
- The clipboard's handler (`protocol/cliprdr`, MS-RDPECLIP) is ticked at the
  start of every call, before a message is read, by the clock the frontend
  lends (`LoginOptions::clock`). Core sets no timer, so that is where a
  request the server never answered is given up. Its rules are in
  [sharing the clipboard](design/2026-09-28-clipboard.md).

Input goes the other way, through `send_key_down` and `send_key_up`,
`send_key_tap` (a key's press and release in one message),
`send_unicode_tap` (a character's, the same way), `send_mouse_move`,
`send_mouse_button`, `send_mouse_wheel`, `send_mouse_hwheel` and
`send_sync`.

- A key's release takes the same flags as its press: `KBDFLAGS_EXTENDED` for
  the arrows, right Ctrl and Alt, Insert to Page Down, keypad Enter and the
  Windows key. Without them, the server reads the release as a different
  key.
- A key or button event that goes out is also what the clipboard counts as
  the person's intent to copy.
- The clipboard's text goes out through `share_clipboard_text`, and
  `set_clipboard_direction`, `set_clipboard_controls` and
  `set_clipboard_text_limit` change its rules during a session.
- What the person shares goes through `add_camera`, `microphone_data`,
  `usb_add`, `share_printer` and `share_drive`, and the methods beside them:
  [sharing this computer's devices](#sharing-this-computers-devices).

## One program

A login with a `LoginOptions::program` opens one Windows program in place of
the desktop (MS-RDPERP). The server still sends one picture, the size of the
desktop, with the program's windows drawn on black, so nothing about graphics
or input is different. What is new is knowing what the windows do:

- **Core** (`protocol/rail/`, driven by `client/program.rs`) reads the `rail`
  channel and the window orders, which come outside the channel, as drawing
  orders of an Orders update. `RailHandler` is a state machine with no I/O:
  each message or order goes in, and the messages to send come back.
  - It asks for the program once the server has listed the windows already
    there. If one of them is the program's, a sign-in has come back to a
    program left running, and it is not started a second time.
  - It maximises each window once, gives the first the keyboard, and restores
    the program when its last window is minimised.
  - It says what happened as `RdpEvent::Program`: `Started`, `Refused`,
    `Shown` and `Closed`.
- **remo-wasm** hands those on as `onStatus('program', word)` and has
  `start_program`, for Start again.
- **The page** (`programWatch` in `static/input.mjs`) covers the empty desktop
  with the loading view until the program's window is there, and with Start
  again and Disconnect once it is gone. It waits a second before it says a
  program is closed, since a splash window goes before the program's own
  comes. After 15 seconds with no window it shows the picture as it is, which
  may hold a question from Windows.

The page keeps no copy of the window list, and nothing of a window's title
leaves core. The [design](design/2026-12-28-one-program-in-the-tab.md) has the
choices and what the lab said.

## Sharing this computer's devices

A camera, a microphone, USB devices, a printer and a folder of the computer
in front of the person can be in the session. They are built alike, in three
layers:

- **Core speaks the protocol and touches no device.** It answers by itself
  what needs none, and hands the rest on as an `RdpEvent`.
- **remo-wasm carries each question and answer** between core and the page
  (`devices.rs`, and the methods of `RdpController`).
- **The page has the device.** `static/devices.mjs` has an engine for each
  but the printer, over the browser's own API, which is injected so that
  node can test it. A print needs no engine: `printTray` in
  `static/input.mjs` keeps what comes until the person answers the card.

| What | Channel | In core | Event | In the page |
|---|---|---|---|---|
| Camera | `RDCamera_Device_…`, dynamic (MS-RDPECAM) | `rdpecam`, `CameraHub` | `Camera` | `cameraSharer`: `getUserMedia`, `VideoEncoder` |
| Microphone | `AUDIO_INPUT`, dynamic (MS-RDPEAI) | `rdpeai`, `AudioInput` | `Microphone` | `micSharer`: `getUserMedia`, an AudioWorklet |
| USB devices | `URBDRC`, dynamic (MS-RDPEUSB) | `rdpeusb`, `UsbHub` | `Usb` | `usbRunner`: WebUSB |
| Printer | `rdpdr`, static (MS-RDPEPC over MS-RDPEFS) | `rdpdr`, `rdpepc` | `Printer` | `printTray` and the card |
| Folder | `rdpdr`, static (MS-RDPEFS) | `rdpdr`, `drive` | `Drive` | `folderServer`: File System Access |

What holds for all of them:

- **Asking for the channel shares nothing.** A login says what this browser
  could serve (`LoginOptions::camera`, `microphone`, `usb`, `printer` and
  `drive`), since which channels a session has is settled there. Nothing is
  in the session until the page shares it, which it can do, and undo, at any
  time. Use all screens asks for none.
- **A redirect or a reconnect is a new login**, so the page shares each thing
  again there.
- **What a device carries is the person's**, under the clipboard's privacy
  rules. The types that hold it print their length and nothing more, a
  folder's names and paths included.

### Device redirection: `rdpdr`

`protocol/rdpdr.rs` runs the channel's start and shares it out between its two
devices. The start runs in a session with sound alone too, announcing no
device, since a Windows server sets sound up only for a client that takes
part in it. It goes the other way too: Windows starts no device redirection
for a client without `rdpsnd`, so a login that may print or share a folder
names that channel even with the sound off.

A server waits for the answer to each request it makes of a device, so each
one is answered, a refusal included. A message may be 1 MiB while something
is shared, and 4,096 bytes otherwise.

**Printing** is the simple one. The printer's driver is named
`Microsoft Print To PDF`, which Windows already has, so Windows writes the
PDF. A job is a Create, its Writes and a Close, which core answers at once
and hands on as `Started`, `Data` and `Ended`. It keeps no document. The page
collects the parts, and offers the whole on its card.

**A folder** is a file system of which core knows nothing but what it has been
told. When it needs the folder it asks (`DriveAsk`), and it has three
questions: what a path names (`Find`), what is in a folder (`List`), and a
part of a file (`Read`). Each has a number, and its answer comes back through
`drive_found`, `drive_listed`, `drive_read` or `drive_failed`, naming that
number and the folder's, so a late answer for a folder taken back is
nobody's:

```mermaid
%%{init: {'theme': 'base', 'themeVariables': {'fontSize': '15px', 'lineColor': '#8c959f', 'signalColor': '#8c959f', 'signalTextColor': '#8c959f', 'actorBkg': '#f6f8fa', 'actorBorder': '#59636e', 'actorTextColor': '#1f2328', 'labelBoxBkgColor': '#fff0e6', 'labelBoxBorderColor': '#ff7d06', 'labelTextColor': '#1f2328', 'loopTextColor': '#8c959f', 'noteBkgColor': '#fff0e6', 'noteBorderColor': '#ff7d06', 'noteTextColor': '#1f2328'}}}%%
sequenceDiagram
    participant S as RDP server
    participant C as remo-core<br/>drive.rs
    participant P as The page<br/>folderServer
    S->>C: Create "report.pdf"
    C->>P: Ask 1: Find
    P->>C: drive_found(1): a file, its size
    C->>S: opened, as file 7
    S->>C: Read file 7, 1 MiB from 0
    C->>P: Ask 2: Read
    P->>C: drive_read(2): 1 MiB
    loop a slice of 16,000 bytes, as the line takes them
        C->>S: the answer's next slice
    end
    S->>C: Close file 7
    C->>S: closed
    C->>P: Closed: let go of the file
```

The rules that are easy to break:

- **A read is answered whole or refused, never short** but at the file's end.
  Windows' `copy` takes a short answer for the rest of the file, and reports
  success over other contents.
- **No question changes the folder.** A request that would is refused with
  STATUS_ACCESS_DENIED, and one for a file that is not there says so.
- **Every `Find` is followed by one `Closed`**, whether or not it found
  anything, so the page lets go of every file it holds.
- **The channel's chunks never carry `CHANNEL_FLAG_SHOW_PROTOCOL`**, a stated
  departure from MS-RDPBCGR 3.1.5.2.1: Windows drops the folder at the first
  answer that has it. `ShowProtocol::Never` in `client/channel.rs` has the
  reason beside it, and every other channel keeps the flag.

The designs are [a camera, a microphone and USB devices](design/2026-12-03-camera-microphone-and-usb.md),
[printing to this computer](design/2026-12-27-printing-to-this-computer.md) and
[a folder of this computer's](design/2026-12-28-a-folder-of-this-computers.md).

### Large messages leave in slices

A browser's session has one connection and one thread, which the keys, the
sound and the picture share with whatever large thing is on its way. So a
large message waits in its channel's `Outbox` (`client/channel.rs`) and
leaves a slice at a time, when the frontend says so:

- **A clipboard message** goes 64,000 bytes a slice
  (`send_clipboard_slice`), a slice a task of the event loop, so the page's
  thread is never held for long.
- **A folder's answers** go 16,000 bytes a slice (`send_device_slice`), and
  only as fast as the line takes them. A file is larger than a paste and read
  again and again, so on a home connection it would otherwise fill the line's
  queue, with every key and click waiting behind it. The session loop sends a
  ping to the proxy behind each slice, and `pace.rs` keeps as much on its way
  as holds the wait that adds near 40 ms (after LEDBAT, RFC 6817). A line with
  room is used whole.

While a message waits, those after it on the same channel wait behind it,
since a static channel's message is its chunks with nothing of another's
among them. Input and the other channels go between the slices.

## Design decisions

### The core has no I/O and no codec library

`remo-core` names no socket, thread, runtime, codec library or window system.
Its 13 dependencies are `async-trait`, `thiserror`, `log`, `getrandom`,
`web-time`, `zeroize`, `remo-spki`, and the six RustCrypto crates the sign-in
uses (`md4`, `md-5`, `sha2`, `hmac`, `rc4`, `subtle`). `js-sys` is added on
wasm32 alone, where `getrandom` and `web-time` already bring it in. The list
stays exact: `remo-core/tests/nla_dependencies.rs` fails the build if a
dependency is never named by the sources.

What that buys:

- The protocol code can be tested natively, against core's scripted peer and
  against a real server through `remo-live`, and still be exactly the code
  the browser runs. There is one X.224 parser, one NTLM implementation, one
  ZGFX decompressor and one graphics cache.
- The 32-bit target is real. `make check_wasm` builds core and the browser
  crate for `wasm32-unknown-unknown`, where `usize` is 32 bits, so a length
  from the network added to an offset can wrap where it would not on a
  64-bit host. Anything that adds a `usize` to a length from the network has
  to be reasoned about at 32 bits.

What it costs is that core decodes no video. The graphics pipeline hands each
H.264 picture on as `RdpEvent::H264Nal`, naming its surface, since with
several monitors each surface has a stream of its own, and the browser feeds
each surface's stream to a `VideoDecoder` of its own. The bitmap formats,
ClearCodec, Planar and Progressive, are core's own code and need no library.
The alternative would be a video codec in the dependencies of a crate that
has to compile to wasm32.

### Everything runs on one thread

Every async trait in core is `#[async_trait(?Send)]`. There is no work queue,
no `Arc<Mutex<…>>` around session state, and no way to move a session between
threads.

The reason is wasm32, which has no threads in the build that ships: the
browser drives the session from `wasm_bindgen_futures::spawn_local` on the
page's event loop. Requiring `Send` would make core impossible to build
there, and core existing once is the point of the section above. Do not add
`Send` bounds.

The cost is that a session cannot be handed to a thread pool; a native caller
drives it on one thread, as the live checks do. For testing, the browser's
session loop (`remo-wasm::session::run`) is written against a `SessionHost`
trait rather than against `WsTransport` and the page's callbacks.
`BrowserHost` is what `connect` supplies, and the tests supply a recording
host over core's scripted peer, which is the only way to run a loop that
starts with a sign-in.

### Why the browser needs a proxy, and what it trusts it with

A browser cannot open a TCP connection. The only byte stream to any host it
gives a page is a WebSocket, which needs a server on the other end that
speaks it, so `remo-proxy` exists to be that server.

The proxy is not a party to the session. RDP agrees on its security in the
X.224 exchange, and the browser runs that exchange and the TLS handshake with
the RDP server itself, over the WebSocket: `WsTransport` drives `remo-tls`'s
`web::Client`, and hands CredSSP the key of the certificate its own handshake
was shown. So neither the proxy nor anything between the browser and the
proxy, such as a firewall that inspects TLS, can read a session. None of them
can complete a sign-in by ending the inner TLS either, since CredSSP ties the
sign-in to the key the browser's own handshake saw. The design is
[the browser does the RDP server's TLS](design/2026-10-09-browser-tls.md).

#### What the proxy is trusted with

- It decides the certificate policy. `--server-pin`, `--server-ca` and
  `--insecure-server-tls` are the proxy's flags. Its first WebSocket message
  is the policy they make, and the browser enforces it inside its own
  handshake, with `remo-tls`'s one check. This adds no trust, since the proxy
  already serves the code that does the checking, but it does mean the proxy
  can no longer enforce the check itself; the browser does.
- It checks the first bytes. Past the policy, the proxy relays bytes it cannot
  read, which would make an allowlist rule a tunnel to every service it
  reaches. So it only opens the pipe for RDP's shape: the browser's first
  message must start `03 00`, a TPKT header (RFC 1006 section 6), and the
  target's first byte must be `0x03`. The [proxy reference](proxy.md#always-give-the-port)
  describes what that leaves open.
- It serves the page, which is the code that does the checking. An
  active attacker on the path who can change what the browser downloads can
  serve code that hands them everything. This design protects against
  reading and logging, not against that.

#### What the proxy, and the path to it, can still see

- The X.224 exchange, which comes before TLS. It carries the Connection
  Request's `Cookie: mstshash=<user>` (MS-RDPBCGR 2.2.1.1): the name the
  person typed, or after a redirect the routing token, or with none the
  redirect's generated user, which is half of a one-time credential.
- The target, in `?target=`.
- The size and timing of every message.

Core refuses a server that chooses no TLS, so nothing after the X.224 exchange
crosses in clear.

#### What the proxy enforces by itself

It is still the operator's own component, and it must enforce:

- a target allowlist, refusing by default, checked after DNS against every
  address a name resolves to, with the connection made to the checked address
  rather than to the name again;
- RDP's shape on the first bytes in each direction, before it relays
  anything;
- listening on loopback by default, since anything that reaches the port
  skips the gateway the proxy is meant to sit behind;
- an `Origin` check, since WebSockets are not covered by the same-origin
  policy, and any page the user visits could otherwise open `/ws` with
  whatever signs them in to that gateway;
- connection, session, size and idle limits, the idle one on every step from
  the dial on. A browser message is one RDP message's TLS records, at most
  `remo_tls::MAX_RELAY_MESSAGE`, 65,715 bytes;
- `X-Forwarded-*` trusted only from a configured source, and only for the log
  and the per-client count. The allowlist, the origin check and the limits
  for the whole proxy all go by the connection's own peer.

The [proxy reference](proxy.md) documents each of these with its flags.

#### The proxy's HTTPS listener

The HTTPS listener (`--tls-cert`, `--tls-key`) is the proxy's only TLS, and a
separate thing from the browser's TLS to the server. `axum::serve` cannot
drive a TLS stream, so the proxy has its own `accept_loop`:

1. It takes a connection permit before accepting, so connections past the
   limit wait in the kernel's backlog and cost the proxy neither a descriptor
   nor a task.
2. It sets `TCP_NODELAY`.
3. It turns the connection into whatever hyper speaks over: the socket
   itself for HTTP, the finished handshake for HTTPS.
4. It serves it with the router through
   `into_make_service_with_connect_info`, so `ConnectInfo` and WebSocket
   upgrades keep working.

It serves HTTP/1.1 with hyper's own HTTP/1 builder, not `hyper-util`'s
automatic one, on purpose. The WebSocket upgrade is an HTTP/1.1 feature
(RFC 6455 4.1), and the HTTPS listener negotiates no ALPN, so HTTP/2 was only
ever reachable by a client that started with it. The automatic builder reads
up to the 24 bytes of the HTTP/2 preface itself before it hands the socket
on, while hyper only starts its request deadline once the HTTP/1 side has the
socket, so a client that wrote one byte of the preface and stopped was under
no deadline at all.

#### Only from a secure origin

The page refuses to connect from anything but a secure origin. `wsUrlFor` in
`static/input.mjs` returns `wss://` for an `https:` page, `ws://` for a
loopback `http:` page, and `null` for anything else. The password and every
keystroke are inside the browser's own TLS to the server, but plain `http://`
on a routable address would bring the page and its WebAssembly, the code that
does the checking, over a hop anyone on the path can change. `VideoDecoder`
is not available there either.

### The certificate's key is read by a crate of its own

`remo-spki` is about sixty lines that read a certificate's public key, and it
is a crate.

It exists because two copies of that code once disagreed about the same
certificate, and for code that reads bytes a hostile server chose, that
disagreement is the defect. The natural home was `remo-core`, but the proxy
then needed it too, and making the proxy depend on core would have pulled the
whole cryptography graph into it. So the reader went into a crate with no
dependencies at all: nothing that ships links anything through it.

- `remo-core` re-exports it as `protocol::spki`.
- `remo-tls` depends on it directly, for the pin rule and for the key
  `web::Client::peer_spki` hands the browser.
- `remo-live`'s transport reaches it through core.
- The proxy no longer reads keys, but still builds it through `remo-tls`'s
  base, which is why it having no dependencies still matters.

A guard test, `remo-spki/tests/one_walker.rs`, reads the sources of every
other crate and fails the build if the reader is ever written again outside
`remo-spki`.

### The server check is a crate of its own too

`remo-tls` holds the one check of the RDP server's certificate, for every
client:

- `ServerTls` and its three policies: the system roots plus `--server-ca`,
  `--server-pin`, and `--insecure-server-tls`;
- the rustls verifiers behind them, and the system roots;
- the policy message's one writer and one reader;
- the two clients that apply them.

Its base builds for every target, wasm32 included, and is all the proxy
takes: the policy and its message, with no verifier and no handshake. The
`native` feature is the tokio handshake on aws-lc-rs that `remo-live`'s
`NativeTransport` uses. The `web` feature is `web::Client`, rustls on ring
with no I/O of its own, which the browser runs by the proxy's policy.

It exists for the same reason as `remo-spki`: separate copies of the check
had drifted apart, and one of them let a man in the middle relay a sign-in
under the insecure policy. Now the crate's behaviour tests (`chain`,
`impostors`, `refusals`, `server_name`, `insecure`, `signature_schemes`) run
against both of its clients over the same test servers, and a refusal reads
the same in both. A pin's refusal names the key it refused, and the check
against certificate authorities names the server's pin
(`the server's key is sha256//…`) wherever a pin could let the server in.

The crate never depends on core, which stays free of I/O and builds for
wasm32, and its public API names no rustls type, so a later change of TLS
library is this crate's alone.

#### Two TLS providers, and ring in one place

- aws-lc-rs is every native TLS: `native`, so the live checks, the proxy's
  HTTPS listener, and the test clients. It is used rather than ring because
  GNOME Remote Desktop prefers the post-quantum X25519MLKEM768, which ring
  cannot offer by itself.
- ring is `web`'s alone, because aws-lc-rs cannot build for
  `wasm32-unknown-unknown`. `web` carries its own X25519MLKEM768
  (`web/hybrid.rs`: ML-KEM-768 from `ml-kem`, X25519 from rustls's ring
  group), the one piece of cryptographic code this tree owns.
- So the browser offers the same key exchanges as `native`: the hybrid
  first with a key share, X25519 with a key share, then secp256r1 and
  secp384r1.
- The browser puts ChaCha20-Poly1305 first among its ciphers, where `native`
  puts AES-256-GCM first, because ring's AES on wasm32 has no hardware path,
  and ChaCha20-Poly1305 decrypts five to seven times faster there.
  GNOME Remote Desktop follows the client's order. A Windows server picks
  AES-GCM whatever the order, so the browser decrypts such a server's records
  with its own Web Cryptography API wherever it has opened them ahead, and
  ring takes the rest; the design is
  [records decrypted by the browser](design/2026-11-20-records-decrypted-by-the-browser.md).
- Every manifest that names rustls or tokio-rustls turns their default
  features off, since rustls's defaults turn aws-lc-rs on, and each client
  names its provider rather than using rustls's process-wide default, since
  `cargo test --workspace` builds both.

### The redirect budget, and when it resets

`RdpEvent::Redirect` is a Server Redirection PDU (MS-RDPBCGR 2.2.13.1), which
GNOME Remote Desktop sends to hand the client over from its system session
to the user's. The session is then finished: the frontend drops it, opens a
new transport to `redirect.target_host()`, or to the same host when that is
`None`, and calls `login` again with `options.follow(&redirect)`.

A server can redirect for ever, so there is a limit: `RedirectBudget`, three
redirections in a row by default. The subtle part is what "in a row" means.

- `login` queues `RdpEvent::Ready` at the end of every successful sign-in,
  each redirected one included, so `Ready` cannot mark the end of a run of
  redirections: a budget cleared on `Ready` is never spent, and a server that
  redirects straight back keeps the client reconnecting for ever.
- The rule is that **a signal that fires on every attempt cannot mark a
  successful attempt.** A run of redirections ends where a session was
  actually used, which the read loop sees as the server sending some of the
  desktop.
- `RdpEvent::is_session_output` says what counts: a bitmap, frame, H.264
  picture or sound that is not empty, a resize or a pointer shape. Not
  `Ready`, `Deactivated` or `Redirect`, not the clipboard's news or a
  device's, not an agreed sound format, and not an empty update, which a
  server can send without running a session at all.
- `RedirectBudget::observe` is the only thing that clears the count, and
  there is no `reset`, so no caller can drift from that rule.

The tests that hold it drive real sign-ins rather than setting the counter.
`a_server_that_redirects_straight_back_runs_out_of_budget`, in
`remo-core/tests/core_client_login.rs`, answers repeated sign-ins against
the scripted peer with redirections and requires the limit to be reached.
The test of the same name in `remo-wasm/tests/session_loop.rs` does the same
through the browser's session loop. A test that sets the state it checks
does not test the feature.

### Performance changes are measured

No performance change lands without a benchmark run before and after, with
the benchmark committed first, against the unchanged code, in a commit of its
own. `criterion` is a dev-dependency of every crate with benchmarks, and a
change's numbers go in its commit message.

Measuring also says what is not worth changing. `Tpkt::recv` still copies
every byte it receives three times: it takes 3.9 µs for the largest message
the protocol allows, so a 100 Mbit/s display stream spends under a tenth of a
percent of one core there, and restructuring the path every message takes is
not worth that. The measurements so far are in the [performance worklog](audit/2026-10-29-performance-worklog.md).

## Guards that live as tests

Several rules in `CLAUDE.md` are enforced by tests rather than by review,
which is why they keep holding. Know them before a change trips one.
`CLAUDE.md`'s table of the one copy of each rule says which rule each test
guards; this table says what each one refuses:

| Test | What it refuses |
|---|---|
| `remo-core/tests/no_direct_output.rs` | `println!`/`eprintln!`/`dbg!` anywhere in core; libraries log through the facade |
| `remo-core/tests/nla_dependencies.rs` | a declared dependency of core that no source names |
| `remo-proxy/tests/no_unused_deps.rs` | the same for the proxy |
| `remo-spki/tests/one_walker.rs` | a second copy of the SPKI walk, or of the pin rule's time helpers, in the `src/` of any other crate of the workspace: core, `remo-tls`, the wasm, the proxy, `remo-log` and `remo-live` |
| `remo-proxy/src/tests.rs`, `mod one_verifier` | rustls's verifier trait, its `danger` module, a verifier installed or a rustls client configuration named anywhere in the proxy's `src/` but `tests.rs` (the relay dials no TLS, and its HTTPS listener's configuration is a server's); and a `src/` that names no `remo_tls::`, since the policy the relay sends has to be `remo-tls`'s |
| `remo-live/tests/live_one_verifier.rs` | a verifier implemented or installed, or a rustls client configuration built, in the live harness's `src/`; a `start_tls` in `transport.rs` that does not call `self.server_tls.connect(`, read outside its test module; and `rustls` or `tokio-rustls` anywhere in its manifest but the dev-dependencies, as `cargo metadata` reads it |
| `remo-wasm/tests/wasm_one_verifier.rs` | the proxy's stricter list in the wasm's `src/`; `ServerTls` or `policy_frame` there, or the frame's magic outside the router in `policy.rs`, a frame of the wasm's own; a `tunnel.rs` that does not call `web::Client::new`, and an `impl Transport for WsTransport` that does not call `tls_io::start_tls`, `tunnel.write` and `tls_io::read_exact`, each read outside test modules, comments and literals; a call of `Outbound::send_message` outside `send_raw`, or of the browser's `send_with_*` outside `WebSocket`'s `send_message`, a send past the open check and the meter; and `rustls` or `tokio-rustls` in any table of its manifest, dev-dependencies included, as `cargo metadata` reads it, so in every spelling cargo accepts |
| `remo-tls/tests/one_provider.rs` | a provider outside its one place, read from `cargo metadata` with each feature followed through the features it names: `native` turning on anything but aws-lc-rs, `web` anything but ring, the base's `rustls` entry any provider, `logging` or its default features, a `default` feature, rustls's `logging` turned on without `native`; another workspace member naming ring, any entry turning on a feature named `ring`, a `rustls` or `tokio-rustls` entry of any member with its defaults on, remo-wasm naming either crate; ring named in the sources outside `web.rs` and `web/`, aws-lc-rs outside `native.rs` and `testing.rs`, `ml-kem` outside `web/`; and the `testing` feature asked for from anything but a dev-dependency table |
| `remo-tls/tests/key_exchange.rs` | a ClientHello, from either client under any policy, whose groups are not X25519MLKEM768, X25519, secp256r1 and secp384r1 in that order with key shares for the first two, or that a server taking the hybrid alone, or X25519 alone, answers with a HelloRetryRequest |
| `remo-wasm/tests/wasm_one_annexb.rs` | a second H.264 Annex B NAL splitter in the browser crate; `remo_core::avc::annexb` is the one |
| `remo-wasm/tests/wasm_one_geometry.rs` | display geometry computed in the browser crate rather than through `remo_core::display` |
| `static/input.test.mjs`: `geometryCopies` and `RETIRED_GEOMETRY`, `connectGuard`, `wiringGuard`, `allScreensGuard`, `clipboardGuard` | in the page: a retired geometry helper back or a copy of core's rules; `connect` called other than through `connectAttempts`; a listed piece of the page's wiring (Two monitors, Use all screens) gone; a call that ends Use all screens' fullscreen; a `console.*` in the clipboard functions |
| `remo-log/tests/log_cap.rs`, `remo-proxy/tests/proxy_logging.rs` | a third-party library's record above `debug` reaching the proxy's log, whatever `RUST_LOG` says |
| `remo-wasm/tests/no_forgotten_closures.rs` | a JS handler not owned by the guard that detaches it |
| `remo-wasm/tests/web_sys_features.rs` | a `web-sys` feature the crate does not use |

## The gate

`make check` is the gate before any change is done. It runs:

- shellcheck and ruff over the scripts;
- `cargo fmt`, and clippy over all targets with `-D warnings`;
- `cargo doc` with `RUSTDOCFLAGS=-D warnings`, since neither clippy nor rustc
  checks the links in doc comments;
- `cargo test --workspace`, the JavaScript tests and the tools' tests;
- the two wasm32 builds, and the rest the
  [development guide](development.md) lists.

The wasm32 build of the browser crate compiles ring's C code, since
`remo-tls`'s `web` feature is among its dependencies, so it needs a clang
that targets wasm32. Fedora's does without any setting. Apple's cannot, so on
a Mac the Makefile uses Homebrew's llvm when it is installed, and
`make preflight` says when it is missing.

## Where to read next

- The [readme](../readme.md) describes what remo supports, and how to
  install, configure and deploy it.
- The [development guide](development.md) covers building, testing,
  benchmarking and the prerequisites.
- The [proxy reference](proxy.md) describes every flag of the proxy and the
  rules behind it.
- [Protocols and formats](protocols-and-formats.md) lists every specification,
  codec and format, and how far each is supported.
- `docs/design/` and `docs/audit/` hold the dated record of each design and
  each audit, which this page's reasons come from.
