# remo-proxy: Web RDP Proxy Server

A WebSocket-to-TCP proxy + static web server that serves the `remo-wasm` browser client.

## Features

- **Self-contained binary**: HTML, WASM, and JS assets are embedded at build time,
  the page's and the scripts' comment lines blanked (their line numbers kept)
- **WebSocket proxy**: Bridges the browser to an RDP server over TCP, after
  checking the target and the first bytes each way
- **The browser does the server's TLS**: the relay tells it how to check the
  server's certificate and then carries its TLS records unread (see "Server
  certificate")
- **Third-party notices**: the notices of every crate the binary and the
  browser's bundle compile in, served at `/third-party-notices.txt` (written
  by `tools/third_party_notices.py` and held to `Cargo.lock` by `make check`;
  RD-1 of `docs/audit/2026-11-06-release-review/`)

## Install

The container image is the easy way ([docs/container.md](../docs/container.md)); this builds it from the source instead.

```sh
make install      # the lock checked first, then the WASM and the page, then the proxy (INSTALL_ROOT=<dir> to change)
```

Or run it in a container, which needs nothing on the host but a container
runtime: `docs/container.md` takes a new Fedora install to a working proxy in
four steps, the server's pin among them, and `make image` builds the image
(UBI 10) from a clone.

## Usage

```sh
remo-proxy --allow rdp.example:3389
```

Open http://localhost:8081 in a browser, enter the RDP server address, and connect.

The proxy listens on loopback only. It is meant to run behind a reverse proxy
or auth gateway on the same host: anything that can reach the listen port can
relay to any target the allowlist permits without authenticating, so bind another address only
on purpose. Binding `0.0.0.0` or `::` logs a warning at startup.

### Target allowlist

The relay refuses every target unless a rule allows it; with no rule the page
still serves, the proxy warns at startup and each session is closed with
reason `target not allowed`. Rules are repeatable:

```
--allow rdp.example:3389     # this name, this port only
--allow 192.0.2.10:3389      # an IP literal ([2001:db8::10]:3389 for IPv6)
--allow-cidr 10.0.0.0/8:3389 # a network, this port ([fd00::/8]:3389 for IPv6)
--allow rdp.example          # this name, every port
--allow-cidr 10.0.0.0/8      # a network, every port of every host in it
```

An IPv6 literal goes in brackets, in a rule as in the page's Connect to, with
a port or without (`[fd00::/8]`, `[fe80::1]:3389`): the reader cannot tell
`fe80::1:3389` from a bare address and refuses it rather than guess, and a
port is digits alone, 1 to 65535, with no leading zero. A rule written bare
stops the proxy at start-up with that message (one reader since 2026-10-31,
where the allowlist's own took a bare literal as having no port).

Give the port, 3389 for RDP. The relay reads nothing of a session, so what
keeps a rule from reaching every other service in its range is a check of the
first bytes each way and nothing more ("How a session ends"): the browser's
first message must start as a TPKT header does, `03 00`, and the target's
first byte must be `0x03`. That refuses a service that speaks first, such as
an SSH banner, and one that answers with anything else, such as an HTTP
error, before the browser sees a byte of either. It does not keep the
browser's first message, up to 65,715 bytes that start `03 00`, from a
service that acts on what it is sent, whatever it answers: the message
crosses before the answer is looked at, and an inline Redis or memcached
runs the lines after the `03 00` as commands. Nor does it refuse a service
that speaks TPKT itself, such as ISO-TSAP and S7comm on port 102 or H.323 on
1720, whose answers start `0x03` and pass. A rule without a port leaves every
such service in its range reachable, and the proxy warns at startup for each
one.

A target is checked after DNS resolution against every address the name has;
all of them must be allowed, and the connection goes to the checked address,
never to the name again. A `--allow` name only reaches public addresses:
loopback, private (RFC 1918), link-local, CGNAT, multicast and the IPv6
transition ranges are refused unless an `--allow-cidr` names them, so a
trusted name whose record is pointed at the proxy host cannot reach it. The
browser is told only `target not allowed`; the log line says which address
and which rule was missing.

### Origin check

WebSockets are not covered by the same-origin policy, so any page the user
visits could open `/ws` with whatever authenticates the user to the gateway
in front of the relay. The relay therefore decides from the `Origin` header
the browser sets and script cannot forge: a request without one is refused,
and by default the only origin accepted is one whose host and port are the
request's own `Host`. Both refusals are `403` before the upgrade, and the log
line says which origin was refused.

`Host` is the client's header as well, so that default says the page was
loaded from the name the upgrade was addressed to, not that this proxy served
it: a page published under another name that resolves to the relay, or to a
gateway forwarding `Host` unchanged, is accepted. It is enough against the
cookie and HTTP-auth vector, because those credentials are scoped to the name
the browser used. A gateway that authorises by network position alone needs
to pin the `Host` it forwards and `--allowed-origin` for the page's real
origin.

Behind a gateway the scheme is outside that default too, because `Host`
carries none and, when the gateway terminates TLS, the page's scheme is the
gateway's and not the listener's. So with the gateway reached over https, a
plaintext `http://rdp.example` page sending `Origin: http://rdp.example` to
`Host: rdp.example` is accepted. `--allowed-origin` does compare the scheme,
and is how to pin it there. On the proxy's own HTTPS listener (`--tls-cert`)
the scheme is known, every page it serves is https, and the default takes only
an `https` origin.

Name the page's origin when the browser reaches the proxy under another one
than the gateway forwards as `Host`:

```
--allowed-origin https://rdp.example        # repeatable; port optional
--allowed-origin http://localhost:8081
```

The flag replaces the `Host` rule rather than adding to it: once it is given,
only the origins it names may connect.

### Client address

Behind a gateway the peer of every connection is the gateway, so the log
would name it and never the person at the browser. `--trusted-proxy` names
the addresses and networks whose `X-Forwarded-For` may be believed:

```
--trusted-proxy 10.0.0.5                    # repeatable
--trusted-proxy 2001:db8::/32
```

The client is the rightmost entry of the chain that is not itself a trusted
proxy, since every entry left of it is the client's own text; a chain that
is all trusted, or that ends in something which is not an address, leaves
the peer as the answer. The line then names both, `1.2.3.4 via
10.0.0.5:51000`, so it can be followed back into the gateway's own log.

With no `--trusted-proxy` the header is ignored: it is a request header, so
whatever can reach the listener writes what it likes in it. Even with the
flag it is believed for two things alone, the log and the count of a client's
sessions against `--max-sessions-per-client` ("Concurrent sessions" below) —
the target allowlist, the origin check and the process-wide ceilings all work
from the socket's own peer.

### Behind an auth gateway

The relay authenticates nobody: whoever reaches `/ws` gets a session to any
allowed target, with their own RDP credential typed into the page. Who may
reach it is the gateway's decision, and the gateway has to make it on every
path the relay serves, the page and its scripts as well as `/ws`; the page is harmless on its own, the
websocket is the session, so a rule that protects the page and forgets the
upgrade protects nothing. What the gateway has to pass through is what the
sections above read: `Host` pinned to the page's name and port, or else
`--allowed-origin`; the browser's own `Origin` header, unchanged and never
added by the gateway, since it is what the relay checks; `X-Forwarded-For`
as one entry, with the gateway named in `--trusted-proxy`, so the log names
the person and not the gateway; and on `/ws` an HTTP/1.1 upgrade with the
`Upgrade` and `Connection` headers, no response buffering, the query string
(`?target=host:port&policy=…`) as the page sent it, and read and send
timeouts above `--idle-timeout`, so that a quiet session is ended by the
relay's rule and named `idle` in its log rather than cut by the gateway's.
A `Content-Security-Policy: frame-ancestors 'none'` and the usual HSTS and
`nosniff` headers do not get in the way; a `Permissions-Policy` that denies
`fullscreen`, `window-management` or the clipboard features switches parts
of the page off ("Use all screens behind a gateway" and "The clipboard"
below). A Content-Security-Policy a gateway adds is enforced together with
the page's own (CSP3 8.1), so one that does not allow the page's inline
script and style hashes, `'self'` and `'wasm-unsafe-eval'`, a common
`default-src 'self'` among them, stops the whole page: the card then shows
only a line saying the page could not start. A gateway that terminates TLS
gives the page its secure origin, so `--tls-cert` is not needed behind one.

**HTTP basic authentication** works, with one browser difference. The
browser attaches the credential to the upgrade request as to any request of
that origin, so the gateway can require it on `/ws` as on the page. Measured
on 2026-10-08, in a deployment of this relay behind nginx
(`auth_basic` on the whole vhost): Chrome 154 sent the cached credential on
every `/ws` request; Safari 27.2 sent it only once the password was saved in
the Keychain, and until then every `/ws` request, the redirected login's
included, got a `401` and a login dialog. Tell Safari users to tick
"Remember password" at the first prompt. Clear the `Authorization` header
before proxying (`proxy_set_header Authorization ""` in nginx): the relay
has no use for the credential, and a component that does not need a secret
should not be handed it.

**Single sign-on** is a cookie, whatever sets it: an OpenID Connect
authenticator the gateway consults for each request (nginx's `auth_request`
against oauth2-proxy, Authelia or Authentik; Caddy's or Traefik's forward
auth), or the gateway's own session. The browser puts the origin's cookies on
the upgrade request as on any other (the WebSocket standard's connection
is a fetch with credentials included, and RFC 6455 section 4.1 allows them),
so a check that reads the cookie covers `/ws` in every browser, with none of
basic auth's Safari exception. The cookie's `SameSite` is no obstacle there
either: the upgrade is a same-site request from the page, which `Lax` and
`Strict` both send it on; what the sign-in's redirect back from the identity
provider needs is the authenticator's business. Two things follow from the
upgrade being a websocket handshake and not a page load:

- **A handshake cannot follow a login redirect.** A browser fails the
  connection on any status but `101` (the WHATWG WebSockets Standard fetches
  the handshake with redirect mode "error"), a `302` to the
  identity provider included, and the page never sees the status: it shows
  `Connection failed: websocket closed before open`, and the reason is in
  the gateway's log. So let the page's routes redirect to the sign-in, and
  answer a `/ws` request without a valid session with `401` or `403`
  instead. An expired session therefore shows up at the next Connect as
  that line, and reloading the page is what signs the user in again. A
  session already running is not cut when its cookie expires, since the
  gateway checks at the upgrade only; but a redirected login (a server
  redirection, which gnome-remote-desktop sends a few seconds after the
  first login) is a new upgrade request and needs the cookie still valid.
- **The relay reads no identity.** `X-Forwarded-User`, `Remote-User`,
  `X-Auth-Request-Email` and the like are ignored: whether the signed-in
  user may open a session, and to which target, is decided at the gateway,
  and the relay's ceilings (`--max-sessions`) are per process, not per user.
  Its log names each session by the address `--trusted-proxy` lets it
  believe; who that was is the join with the gateway's access log, by
  address and time. Nothing of the single sign-on reaches the RDP server
  either: the RDP credential is the one typed into the page, and the page
  never stores it.

In nginx the shape is one `auth_request` on every location, with the
sign-in redirect on the page's locations alone; the lines below are the
shape, not a configuration that has been run here:

```nginx
location /oauth2/ { proxy_pass http://127.0.0.1:4180; }     # the authenticator's own pages
location = /oauth2/auth { internal; proxy_pass http://127.0.0.1:4180;
                          proxy_pass_request_body off; proxy_set_header Content-Length ""; }
location / {
    auth_request /oauth2/auth;
    error_page 401 = @signin;                 # the page may be redirected to the sign-in
    proxy_pass http://127.0.0.1:8081;
    proxy_set_header Host rdp.example;        # the page's name, and its port if not 443; or give the relay --allowed-origin
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_set_header Authorization "";
}
location = /ws {
    auth_request /oauth2/auth;                # a 401 stays a 401: no redirect on a handshake
    proxy_pass http://127.0.0.1:8081;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_set_header Host rdp.example;
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_set_header Authorization "";
    proxy_buffering off;
    proxy_read_timeout 900s;                  # above --idle-timeout, so the relay's rule ends a quiet session
    proxy_send_timeout 900s;
}
location @signin { return 302 /oauth2/start?rd=$scheme://$host$request_uri; }
```

### The page over HTTPS

`--tls-cert` and `--tls-key` serve the page and `/ws` over HTTPS instead of
HTTP, which gives the browser the secure origin the page needs without an SSH
tunnel; `make cert` writes a self-signed pair. Both files are PEM. Every
`CERTIFICATE` block in the chain file is served, in the file's order, which
puts the leaf first. The key is the first private key in its file, PKCS#8
(`BEGIN PRIVATE KEY`, what `make cert` writes), PKCS#1 (`BEGIN RSA PRIVATE
KEY`) or SEC1 (`BEGIN EC PRIVATE KEY`). An encrypted key, a key in DER and a
key that does not belong to the certificate are refused at startup, naming
the file or both files, and the proxy exits with status 2 before it binds
rather than starting and failing every handshake. The listener is rustls on
the aws-lc-rs provider, the stack `remo-tls`'s `native` dials with: TLS 1.3 and
1.2, ECDHE with AEAD suites only, and no ALPN, since it speaks HTTP/1.1
alone. It is the proxy's one TLS: the browser does the RDP server's itself.

### Server certificate

The relay does not do the RDP server's TLS. The browser runs the X.224
exchange and the TLS handshake with the server itself, over the websocket,
and the relay carries its records without being able to read them
(`docs/design/2026-10-09-browser-tls.md`). What the relay still decides is
how the browser checks the server. The flags below set that policy, the
relay sends it as the first websocket message of every session, the policy
frame, and the browser enforces it inside its own handshake, before CredSSP
sends the server anything. It has to: whatever answers on the
target's address with a certificate the browser accepts reads the domain, the
user name and the NTLMv2 response the login sends into that connection. The
check is `remo-tls`'s, the one every client in this tree makes, so they
refuse the same servers; the page has no setting of its own, and works the
same in every browser.

By default the browser checks the server's certificate chain, expiry and
name against the trust anchors the frame carries, which are this host's
system roots plus every `--server-ca`; the page has no root store of its
own. The system roots are read again for every session, so a CA added to the
system bundle needs no restart. The `--server-ca` files are read once, at
startup, where a wrong path stops the proxy, so a changed one needs a
restart. The system roots are what `SSL_CERT_FILE` and `SSL_CERT_DIR` name,
or else the first of `/etc/pki/tls/certs/ca-bundle.crt`,
`/etc/ssl/certs/ca-certificates.crt`, `/etc/ssl/ca-bundle.pem` and
`/etc/ssl/cert.pem` that exists. On macOS that is `/etc/ssl/cert.pem`, the
bundle the OS ships, and the Keychain is never read, so a root installed only
there has to be named with `--server-ca`. If no root can be loaded at all,
then rather than tell the browser to check the server against nothing, the
relay closes the session with `1011 no root certificates` and logs why; it
says so at startup too, and runs on, since the system bundle may yet gain a
root. The frame carries at most 1,024 anchors and 1 MiB, and the proxy writes
one at startup, so a `--server-ca` bundle that takes it past either, with the
system roots, stops the proxy there with exit status 2. Those startup reads,
of the `--server-ca` files and the system bundle, have `--connect-timeout`: a
file that never answers, a FIFO or a hung network mount, stops the proxy with
exit status 2 and one line naming `--server-ca`, `SSL_CERT_FILE` and
`SSL_CERT_DIR` as the places to look.

```
--server-ca <PATH>       # the browser trusts this CA on top of the system roots
--server-pin <PIN>       # the browser trusts the server with this key, and no other
--insecure-server-tls    # the browser checks no chain, name or dates, only the handshake signature
```

A refusal shows in the box under the page's card, and in full in the page's
Logs, which the box's Details button opens: worded as `remo-tls`'s `native`
client words it (`TLS handshake failed: …`), and with the server's pin where
a pin is what would let it in. The proxy's log does not have it: the relay
sees no handshake, so it logs neither a refusal nor the version and suite a
session negotiated, and a refused session ends there like any other, with
its close line and its counters.

`--server-pin` is for a server with a self-signed certificate, which is what
a gnome-remote-desktop host has. PIN is `sha256//<base64>`, the SHA-256 of
the server's SubjectPublicKeyInfo (RFC 7469), or a PEM file holding the
server's certificate; it is repeatable, up to 64 pins, the most the frame
carries (more stop the proxy at startup), and the frame carries each pin as
its 32-byte digest. The key is the whole check, as in DANE-EE (RFC 7671
section 5.1): the certificate's name and dates are not looked at, the server
still has to prove it holds the key in the handshake, by a signature checked
against the certificate (which has to be one webpki reads, below), and with
a pin given no other certificate is accepted, so it cannot be combined with
the other two flags. A pinned target that presents another key is refused
inside the browser's handshake, before CredSSP sends anything, and the
page's Logs say which key it presented: `the server's key is sha256//…,
which no --server-pin names`. To compute a pin from the certificate
yourself, written as the flag takes it:

```sh
openssl x509 -in grd.pem -pubkey -noout | openssl pkey -pubin -outform der \
  | openssl dgst -sha256 -binary | base64 | sed 's|^|sha256//|'
```

Without the `sha256//` in front the digest is read as the path of a
certificate, and refused as a file that cannot be read, with how a pin is
written.

`--server-ca` is repeatable, each file may hold a chain, and a directory is
read the way `SSL_CERT_DIR` is; the certificate of a private CA goes here. A
server's own self-signed certificate works here only when it is not marked as
a CA (CA:FALSE) and names the target in a `subjectAltName`. A certificate
marked as a CA is never taken as the server's own (`CaUsedAsEndEntity`), and
gnome-remote-desktop's is marked as one and has no `subjectAltName`, so it is
refused by name and by address alike, and the refusal in the page's Logs
carries its pin: for grd use `--server-pin`. The name is still checked,
against the host part of `?target=` as the relay dialed it, which the frame
carries, and nothing else: the certificate has to carry that address or name
in a `subjectAltName`, since a name found only in the subject's CN is not
looked at, and for the bracketed `[::1]:3389` form it is the address inside
the brackets (`subjectAltName=IP:::1`). An address target is sent no SNI
(RFC 6066 section 3). A file that cannot be read or holds no certificate
stops the proxy at startup rather than at the first session.

`--insecure-server-tls` tells the browser to accept the server's certificate
whatever its chain, name and dates say, which leaves the credentials of
every session it carries readable by anything that can answer on the
target's address. The handshake's signature is still checked against the
certificate the server shows, so whatever answers has to hold that
certificate's key: without that,
a man-in-the-middle could show the real server's certificate and relay the
login under it untouched, since CredSSP binds to the key in the certificate
the client was shown (TLS-01 in `docs/audit/2026-09-30-server-tls.md`). It
cannot be combined with `--server-ca`. The proxy warns at startup and again
in its log for each session it sends the policy to, so the operator's log
says which sessions were told not to check, and the page writes the same
warning to its Logs, and to the browser's developer console too when the
page URL carries `?log=warn`, `info`, `debug` or `trace`.

The browser offers TLS 1.3 and 1.2 with ECDHE key exchange and AEAD suites
only, X25519MLKEM768 first among its groups, as `remo-tls`'s `native` does,
and ChaCha20-Poly1305 first among its suites, which under ring in a browser
decrypts five to seven times faster than AES-GCM. A server that offers
nothing but CBC, static-RSA or DHE suites is therefore refused, whatever the
flags say, and so is one that signs only with RSA and SHA-1, a signature
scheme neither of `remo-tls`'s clients offers. Whatever the flags say,
`--server-pin` and `--insecure-server-tls` included, a server is refused as
well when its certificate is not X.509 v3, as `openssl x509 -req` without
`-extfile` made one before OpenSSL 3.2, or carries a critical extension
webpki does not know: those two flags check no chain, but both check the
handshake signature against the certificate's key, through webpki's reading
of the certificate, which takes v3 alone. A server whose RSA key is over
8192 bits or under 2048 (in the browser under 2041, since ring rounds the
size up to whole octets before it compares it with 2048), or has a public
exponent other than an odd one of 3 to 2^33 - 1, is refused too, under
every policy: those are the sizes and exponents the RSA algorithms of the
clients' providers take, and only the handshake signature shows it, so a
pin that names such a key cannot take the server either. These are known
refusals of both of `remo-tls`'s clients (decision 5 and "What changes on Linux" in
`docs/design/2026-09-30-proxy-tls.md`), and no Windows server has been
tried. The browser alone also refuses a server whose key is ECDSA P-521,
ML-DSA, or ECDSA with the key in compressed form (as `openssl ec
-conv_form compressed` writes it), under every policy,
`--insecure-server-tls` included, and under the default policy one whose
chain is signed by such a key, since ring, its provider, verifies none of
them; `native`, on aws-lc-rs, accepts all three. gnome-remote-desktop
is none of these: its key is RSA, and its certificate, marked as a CA by an
extension, is v3.

### Message size limit

Each websocket message the browser sends is written straight to the RDP
server: the X.224 Connection Request in clear, then the browser's TLS
records, one PDU's to a message. The largest TPKT frame measures 65,535
bytes, the most its 16-bit length carries, which TLS carries as at most four
records of 16,384 bytes with at most 29 bytes of framing each (TLS 1.2 with
GCM: a 5-byte header, an 8-byte explicit nonce and a 16-byte tag; TLS 1.3
adds 22). So the relay reads at most 65,715 bytes per message and per frame,
which keeps the 64 bytes of slack it always had: it does not parse what it
forwards, so it should not end a session over a few bytes of framing. The
bound is `remo_tls::MAX_RELAY_MESSAGE`, defined once there because the
browser's test that one PDU's records fit cannot see this crate. A client
that announces more has its session ended before any of it is buffered: the
websocket library's own defaults would otherwise let one connection hold
64 MiB. The limit is fixed, not a flag; nothing an RDP client says needs
more.

What the relay holds for a browser is bounded the same way. The websocket
layer answers every ping with a pong, and keeps it while the browser's
socket is full, so a browser that pings and never reads would otherwise grow
the relay's memory for as long as `--idle-timeout`, which pings do not reset,
gives it. The relay holds at most the policy frame's 1 MiB cap plus about
200 KB for such a browser, never reached by one that reads; past it a pong is
dropped, and the next frame from the target ends the session as `browser
side failed`.

### Concurrent sessions

`--max-sessions` (default 64) is how many relay sessions run at the same time.
Each one costs a task, a read buffer and a socket out of this host, and the
relay itself authenticates nobody, so the number is bounded: once the slots
are taken the next upgrade is answered with `503` before it becomes a session,
and the log line says how many are in use. A slot is freed the moment its
session ends. Raise it for more browsers, not to make a single one faster.

`--max-sessions-per-client` (default 0, no ceiling) is how many of those one
client address may hold at once, so that one person, or one leaked gateway
credential, cannot take every slot for `--idle-timeout`. The address is the
one the log blames: the peer, or the client a proxy named in
`--trusted-proxy` forwards for. Behind a gateway that is not named every
visitor is the gateway's address and this ceiling holds them all together,
which is why the start-up line says what it is keyed on. The refusal is a
`503` before the upgrade, with its own log line, and a session that ends
frees its count with its slot. Connections are not counted per client: a
connection is accepted before its request head, and so the header, has
arrived, and the gateway's own connection limit is that limit.

An IPv6 address is counted by its /64, the prefix of the link it is on: its
host chooses the low 64 bits itself and may change them at will (RFC 4291
2.5.4, RFC 8981), so keyed on the whole address one client could spread its
sessions past the ceiling over as many addresses. The log still names the
address itself, and a refusal names what it counted besides: `refused: all 3
sessions for client 2001:db8::/64 are in use`. A /64 is shared by every
interface on its link (2.5.1). Across the Internet that is mostly one host
or household, as an IPv4 NAT is one address. But where the proxy, or the
gateway it trusts, sees a LAN's clients without NAT, as on an intranet,
every IPv6 client on one link counts as one, while each IPv4 address counts
alone: there the number is the whole link's, so raise it or leave the
ceiling off, and `--max-sessions` still bounds the house. An IPv6 address
that embeds an IPv4 one counts as that IPv4 address: an IPv4-mapped
`::ffff:a.b.c.d` or IPv4-compatible `::a.b.c.d` (RFC 4291 2.5.5), and
`64:ff9b::a.b.c.d`, RFC 6052's Well-Known Prefix, under which a stateless
translator hands an IPv6-only listener every IPv4 client it carries
(SIIT-DC, RFC 7755). RFC 4291 gives an address that starts with binary 000
no 64-bit interface identifier, so any other such address, `::1` included,
counts as itself. A translator that writes its IPv4 clients under a prefix
of its own network instead puts the IPv4 address where the prefix's length
says, which the proxy cannot know: under RFC 8215's `64:ff9b:1::/48` each of
them counts as its whole address, and under a prefix that does not start
with binary 000 they all share its /64 and count as one.

### Concurrent connections

A connection costs a file descriptor and a task before it has asked for
anything, and the HTTPS listener adds a TLS connection's state, so the number
of them is bounded as well: `--max-connections` (default eight per session
slot, so 512) is how many either listener holds open at once. At the ceiling
the listener stops accepting and the connections beyond it wait in the
kernel's backlog, where they cost this process nothing, instead of being
accepted and then held open by a client that never speaks. A connection the
browser upgrades keeps its slot for as long as the session lasts, since the
descriptor is still there: a session is one connection out of this ceiling
and one session out of the other. It is the connection ceiling that bounds
the descriptors; the session ceiling bounds what a session costs on top of
one. Keep it above `--max-sessions`: a browser loads the page over several
connections and opens the websocket over one more.

### Request headers

A request head that has not arrived in full within 30 seconds ends the
connection. Until it arrives the client holds a descriptor, a task and a slot
of `--max-connections` without having asked for anything, which is what makes
a few hundred half-written request lines enough to fill the listener. The
deadline starts when the connection reaches the web server, which is right
after the accept on the plain listener and right after the handshake on the
HTTPS one, and it covers the first byte, where a client that opens the
connection and then says nothing sits. Each head on a kept-alive connection
gets its own, and none of them reaches past the head: a body, a response and
an upgraded websocket session are bounded by the session timeouts instead. It
is not a flag: it bounds how long a request may take to arrive, not how long
anything is served, and nothing a browser does comes near it.

A request head is bounded in size as well: one past 64 KiB, its request line
and headers together, is answered `431` and its connection closed, and so is
one of more than 100 headers, the web server's own bound. Without the bound a
client could make every connection it opened hold a read buffer of about
408 KB for those 30 seconds, some 270 MiB at the default connection ceiling;
a head held just under the bound costs about a third of that. A browser's
head is a few KB, and the cookies of a gateway's single sign-on fit in the
bound many times over. The refusal comes before the router, so it has no
access line of its own, and is logged at `info` as `http request head too
large -> 431 for <peer>`: the peer alone, since the header that would name
a forwarded client is in the head that was not read.

On the HTTPS listener the TLS handshake in front of that head has the same 30
seconds. Without it a client that opened the connection and then sent no
ClientHello never reached the web server at all, so no deadline of any kind
applied and it held its descriptor, task and connection slot until it went
away.

Both listeners speak HTTP/1.1 only. The websocket upgrade this proxy exists
for is an HTTP/1.1 mechanism, and the HTTPS listener negotiates no ALPN, so
no browser asks for anything else; a client that opens with the HTTP/2
preface by prior knowledge is closed like any other request that does not
parse.

### Idle sessions

`--idle-timeout` (default 600 seconds) is how long a session may sit with no
byte moving in either direction before the relay ends it. A live RDP session
is rarely quiet for that long, so ten minutes of nothing means the browser is
gone in a way that left no close frame behind: a lid closed, a NAT mapping
dropped without a reset. Such a session would otherwise hold its task and
both sockets until the process restarts, and it spends a slot of
`--max-sessions` while it does. Every frame in either direction pushes the
deadline out, so a session in use is never ended; the close line says `idle`
when this is what ended one. The same deadline covers the session before
anything moves: a browser that opens the websocket and sends nothing, and a
target that accepts the connection and says nothing, are idle like any other,
and the browser's login has core's own deadline of 30 seconds besides. There
is no way to switch it off, because the relay cannot tell a half-dead session
from a quiet one; raise it where a desktop is meant to sit untouched for
longer.

It also bounds the three steps between the dial and the relay, where the
relay's own timers do not reach: the build of the policy frame, its send,
and the close of a session that ends before the relay starts. The build
reads the system root bundle, and a `SSL_CERT_FILE` or `SSL_CERT_DIR` that
never answers, a FIFO or a hung network mount, would otherwise hold each
session there for ever; one not built in that time closes `1011 policy
cannot be sent`. A build given up on still holds the thread its read is on
until the read returns, so at most 128 run at once, apart from the dials',
and a session that asks while all of them are taken is refused the same way
at once. A browser that upgrades and
then never reads, with a small receive window, would otherwise hold its
session slot, its connection slot and a connection to the target for ever on
a frame of about 60 KB from a system bundle, or up to 1 MiB with
`--server-ca`. One that has not taken the frame in that time ends as
`browser side failed`, with no close frame, since its socket is in no state
to carry one.

And it bounds the close at the relay's own end. Once a session has ended,
for whatever reason, the relay lets go of the target first, so the target
sees the end of the session at once, and then gives the browser its close
frame; a browser that keeps its connection open and reads nothing, a frozen
tab, has `--idle-timeout` to take it, after which its socket is dropped
without one. The close line is written either way.

A browser that took the close has 5 seconds to answer it with its own, and
what it sends before that answer is read and dropped, never relayed, counted
or logged; then the relay lets the connection go, at once after a frame it
could not read, since it can read nothing past one ("How a session ends").
That is the closing handshake RFC 6455 asks for (sections 5.5.1 and 7.1.1),
and it is what lets the close reach the page: a connection let go of with
bytes unread ends in a reset, which can erase the close from the browser's
buffers before the page reads it, and the page sent its Connection Request
as the socket opened, so a refusal after a slow dial always found it unread.
Chrome then reported the abnormal 1006 with no reason, which the page shows
as a network that cut the connection. A browser answers at once; one that is
gone holds its slots for those 5 seconds and no longer. On the HTTPS
listener the TLS session ends with the proxy's close_notify before the TCP
connection does, as RFC 8446 section 6.1 has it and RFC 6455 section 7.1.1
asks, so the browser reads the end of the session and not a cut: the alert
goes as far as the socket takes it at once, which after the closing
handshake is all of it.

### Reaching the target

`--connect-timeout` (default 10 seconds) is how long resolving the target and
connecting to the address it resolves to may take together. Neither half ends
by itself in any time a client is waiting for: how long a name that answers
nothing takes is the resolver's business, and an address that swallows the SYN
is the kernel's, about two minutes on Linux. Until then the session holds a
slot of `--max-sessions`, the browser's socket and a task, while the browser
gave up long ago and may already be asking again. A target on the operator's
own network answers in milliseconds, so the default only ever ends the waits
that were going nowhere; the browser is told the connect failed and can retry.
The same deadline bounds the proxy's startup reads of the RDP server's roots
("Server certificate") and of the HTTPS listener's certificate and key.

Raise it with the page's own deadline in mind. The websocket opens before the
dial, and from then on the page gives the dial and the whole sign-in after it
30 seconds together. A deadline near that leaves the sign-in no time, and one
past it lets a dial run on after the page has given up and said it timed out,
rather than that the target is unavailable, holding the session's slot, the
client's count under `--max-sessions-per-client` and a dial slot for a page
that is gone. The ceiling of 300 is there for the startup reads, which a slow
mount may need it for.

The deadline ends the session's wait, and of the work all but the resolve.
Resolving a name is `getaddrinfo` on a thread of tokio's blocking pool, and
dropping the future leaves that thread parked until the resolver gives up on
its own, which no flag can shorten. So the relay counts dials separately from
sessions: one slot per session slot, at most 128, held by the dial itself
until it really ends. The connects after the resolve keep the same deadline
themselves: each gets what the resolve left of it, and one that has not
answered by then ends the dial without trying the next address, so a dial
outlives the session's wait by what the resolver still owes and by nothing
more. (Until 2026-10-30 the connects had no deadline of their own, and an
allowed address that swallows SYNs held the dial's slot for the kernel's two
minutes an address, so a few dozen such requests refused every later dial:
SEC-021 in `docs/audit/2026-10-30-full-review/`.) A browser that asks again
while its old lookup is still parked is
closed like any other target it cannot reach, instead of parking another
thread, and a resolver that stops answering cannot walk the relay into the
pool's 512 threads and stall everything else in the process with it; the log
line names the exhausted pool.

### What the browser is told of the dial

Before the policy frame the proxy tells the browser what it did, as
websocket text messages `STEP: <text>`, which the page shows in its Logs
(`docs/design/2026-10-19-connect-details.md`). A session is sent at
most 16 of them, each at most 200 bytes, under `--idle-timeout` like every
send before the relay; a page from before them ignores them.

By default there is one, and only when the dial succeeded:

```
STEP: connected to 192.0.2.10:3389 in 4 ms
```

A failed dial sends none, and the browser gets only the close reason, `target
not allowed` or `target unavailable` ("How a session ends"): what a dial met
on the way, a name that does not resolve, a port that refuses, an address
that never answers, is the answer a port scan wants (PRX-02), and stays in
the log.

`--show-dial-steps` (off by default) sends the browser the dial as the log
has it, as it happens:

```
STEP: resolving "rdp.example"
STEP: "rdp.example" resolved to 2001:db8::10, 192.0.2.10 in 3 ms
STEP: connecting to [2001:db8::10]:3389
STEP: connect to [2001:db8::10]:3389 failed: Network is unreachable (os error 101)
STEP: connecting to 192.0.2.10:3389
STEP: connected to 192.0.2.10:3389 in 41 ms
```

and before a `target not allowed` or `target unavailable` close the reason
the log gets, such as `STEP: tcp connect failed: Connection refused (os error
111)` or `STEP: target not allowed: "rdp.example" resolves to 10.0.0.5, a
non-public address that only --allow-cidr can allow`. An address is not
looked up, so its steps start at the connect.

A name no `--allow` rule names for its port is told less. A rule of
addresses for the port, an `--allow-cidr` or an `--allow` of an address
such as `--allow 127.0.0.1:3389`, lets any name on that port be looked up,
since it may resolve into the rule's network. Such a name is said resolved
only once every address it resolved to is allowed, and a refusal of it only
as matching no rule, in the same words whether it resolved outside the
rules or did not resolve at all:

```
STEP: resolving "intranet.example"
STEP: target not allowed: "intranet.example:3389" matches no --allow or --allow-cidr rule
```

The log keeps the whole reason. So the flag tells whoever can open a
session neither what such a name resolves to nor whether it exists. Give it
where they may learn what the allowlist's names resolve to and which of its
addresses answer; the allowlist still bounds what can be asked. The startup
line ends `, sending the browser every dial step` when it is on.

### How long a session may last

`--max-session-duration` (default 0, no cap) is how long one session may run
however busy it is. It is off unless asked for: hours at a desktop are what
the relay is for, and `--idle-timeout` already ends the sessions nobody is
using. What it catches is the session that is never idle and never used
either, a tab left open at a login screen where the server keeps drawing and
the browser keeps answering, which holds a slot of `--max-sessions`, two
sockets and a task for as long as the tab is open. Give it where a session is
not meant to outlive the shift that opened it. The clock runs from where the
relay starts, which is once the policy frame is sent, and traffic does not push
it out the way it pushes the idle deadline; the close line says `max duration`
when this is what ended a session, and the browser can reconnect for a fresh
one.

### How a session ends

Everything the browser learns is in the websocket close frame, because that
is all a page gets: `CloseEvent` carries a code and a reason, and a text
frame sent before the socket closes is dropped by the client. There are
three codes, all of them registered ones (RFC 6455 section 7.4.1), so a page
that knows nothing about this proxy still shows the right thing:

| code | reason | what happened |
|---|---|---|
| 1000 | `browser side ended`, `server side ended`, `idle`, `max duration` | a session that ran, ended, and neither side failed |
| 1008 | `page from an older build: reload`, `page from another build: reload`, `missing target`, `malformed target`, `target not allowed`, `unexpected message` | the relay refused what the browser asked for |
| 1011 | `target unavailable`, `target is not RDP`, `no root certificates`, `policy cannot be sent`, `server side failed` | the target leg failed, the target answered as something other than an RDP server, or the relay has no root to tell the browser to check it against, or a policy it cannot send |

What separates the classes is where the fault was, because that is what a
page acts on: 1008 is the browser's own fault, what it asked for or what it
sent, refused whatever the target has done by then (most before the dial,
`unexpected message` after it), and 1011 means the relay went to the
target and the target is what went wrong, so a reconnect is worth trying. The
two 1011s that are the relay's own are about its policy, and no reconnect
mends them. `no root certificates` means just that: verification is on, no
pin is given and the relay could load no root to send, so every session ends
this way until the operator names one, which the proxy says at startup, and
the `error` line before the close carries the writer's message. `policy
cannot be sent` is a policy more than the frame carries, which stops the
proxy at startup, and a running proxy meets it only if the system bundle,
read again for every session, has grown past the frame's caps since; or a
frame whose build, reading that bundle, did not return within
`--idle-timeout` ("Idle sessions"). A target
that is no name the frame can carry, such as `127.1`, which the resolver
would take for 127.0.0.1 and TLS takes for no server name, is the browser's
request at fault: `malformed target`, before any dial. So is a target longer
than the longest name the frame carries with the longest port, 259 bytes,
and since it is text the client wrote, the log gives its length and never
its text. A session that was lost is never
1000: a write to the target that failed and a read from it that did carry
`server side failed` with 1011, because a page told the session ended
normally would report a clean end of a session that died under it. So does a
target that closed before its first byte, such as a port forwarder whose
backend is down: that session never began.

`page from an older build: reload` is a page loaded before the proxy was
last upgraded, a tab left open across a deploy. A page of this build puts a
version marker on its websocket URL, `policy=` and the version of the policy
frame it reads, and a socket without it is closed after the upgrade and
before any dial, in words the old page shows as they are: it would otherwise
read the policy frame as RDP and wait 30 seconds for bytes that never come.
Reloading the page is the remedy. `page from another build: reload` is a
page whose marker names another version than this proxy's, which the proxy
cannot place as older or newer; reloading is the remedy for it too. A page
newer than its proxy from before the marker existed is caught by the page
itself, which names the policy frame it did not get.

The reasons are fixed strings. A refused port, a filtered one, a name that
does not resolve and a dial pool that is full are one reason with one code,
and which of them it was is in the log: a browser that could tell them apart
would have a scanner for every address the allowlist covers. Only
`--show-dial-steps` tells the browser which, in step lines before the close
("What the browser is told of the dial"). The same holds
for a session that broke mid-way, where the direction that noticed says what
the target was doing. `unexpected message` is a frame the relay cannot read
-- one over the size limit, or one that does not parse as a websocket frame
-- whether it is the first of the session or one in the middle of it; or a
frame that is not RDP's: a first message that does not start as a TPKT
header does, or a second sent before the target's first byte has passed. A
text or a ping frame is none of these: the relay ignores it and says so at
`trace`, but for three texts of the page's own, each only once the target's
first byte has passed, none of them relayed to the target or counted as
activity: a note on how the session before ended (`NOTE: `, written to the
log at `info`, at most 4 a session and 300 bytes of each), the page's debug
lines under `--log-browser-debug` (`DEBUG: `), and a ping (`PING: <n>`),
which the relay answers with `PONG: <n>` in order with what it relays, so
the page can time the path to the proxy and back. `target is not RDP` is a target whose first byte is not a TPKT's,
of which nothing reaches the page. The shape check of "Target allowlist"
ends a session with one of these two, with a `warn` line naming the session
and the side, never the bytes. The one reason about TLS is `no root
certificates`, and it is about the policy the relay would send, not about a
handshake, which the relay does not see: a certificate the browser refuses
ends the session from the browser's side, and the page says why, in full in
its Logs ("Server certificate").

One end carries no code of the relay's: a browser that sends a close frame
itself gets the answer to its own closing handshake and nothing over it. And
a code reaches the page only if its socket still can: a page whose socket
broke is left with the abnormal 1006 its runtime makes up, however honest the
frame the relay sent after it. The log says how it broke. A read from the
browser that failed, its connection reset under the read, a write to it that
failed, a frame refused because what the relay holds for the browser is at
its bound ("Message size limit"), and a policy frame the browser did not
take within `--idle-timeout`, are `browser side failed`, the one reason the
relay sends no code for. A browser whose stream simply ended, with no close
frame, is `browser side ended, no close frame` in the close line, on the
HTTPS listener too, with or without TLS's close_notify before the end: a
page that closes its socket sends a close frame, so this is a connection cut
on the way. One that vanished without a word, a lid closed or a NAT mapping
dropped, sends nothing that says so, and its session ends as `idle` once
`--idle-timeout` passes, unless a write to it fails first. A browser that
sent a frame the websocket layer could not read, one over the size limit,
one that does not parse as a websocket frame, or a text that is not UTF-8,
is sent its 1008, but the relay cannot read past that frame, so it lets the
connection go without waiting for the answer: whatever is unread then, most
of an oversized frame above all, makes the end a reset, which can erase the
close before the page reads it, and such a browser may see 1006 instead.
The page sends no such frame. One refused for its shape, a first message
that is not a TPKT's or a second before the target's first byte, was read
whole, and the closing handshake after it lets its 1008 reach the page.

### Use all screens behind a gateway

The page's `Use all screens` choice opens a second window, fullscreen on the
other screen, through the W3C Window Management API, and keeps the session's
tab on its own screen: an ordinary window by default on macOS, fullscreen as
well by default elsewhere. A switch in the settings window's Display, `Full
screen on both screens` under Use all screens (this browser's), gives a
browser the other. Chrome and Edge have the API. Firefox and Safari do not,
nor do phones and tablets, and there Desktop size does not offer the choice
at all, as it does not with one screen
(`docs/design/2026-10-29-screens-choices.md`). Nothing in the relay changes
for it. Every embedded file goes out with
`Content-Type`, `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`
and `Vary: Accept-Encoding`, the page, its modules, the workers and the
wasm's glue with every line that is only a comment blanked at build time
(`build.rs`'s `strip_comment_lines`, RD-2 of
`docs/audit/2026-11-06-release-review/`), so a line number the browser
reports is the source's; the page with the Content-Security-Policy its
build makes from it (`build.rs`'s `page_policy`: its own origin for what it
loads, its inline script and style by their SHA-256 hashes, so an edit of the
page changes the policy with it, `'wasm-unsafe-eval'` for its WebAssembly,
`data:` images for the cursors it draws, no plugins, no base, no form
submission that navigates and no framing; D-2 of
`docs/audit/2026-10-30-full-review/`, and RD-17 of
`docs/audit/2026-11-06-release-review/` for the forms: the card's form says
`method="dialog"`, and `form-action 'none'` refuses the GET a browser that
does not know the method would make of a press before the page's script
takes the form), every other file with
`Content-Security-Policy: frame-ancestors 'none'`, and no Permissions-Policy
or COOP header; the relay checks `Origin` on
`/ws` as for any session. The second window makes no request of its
own: the tab builds it from `about:blank`, draws into it and forwards its
input over the tab's one websocket.

Where the page can tell beforehand that nothing the person does will make
the choice run, Desktop size leaves it out, as for a browser without the
API, and the page gives no reason; a saved connection that has it chosen
still shows it, switched off with the page's reason in its own text, and
Connect refuses it. Where the person can act, the choice stays, switched off
with its reason. What a gateway in front of the relay adds can switch it
off:

- **A Permissions-Policy that disallows `fullscreen` or
  `window-management`** for the page. Each has its own effect. Without
  `fullscreen`, `document.fullscreenEnabled` is false (Fullscreen API,
  section 3). Without `window-management`, `screen.isExtended` is false
  (Window Management 3.1.1), and so is
  `document.featurePolicy.allowsFeature('window-management')`, which is
  what the page reads; Chrome and Edge have it, though it is not a
  standard (MDN). Either one takes the choice out of Desktop size, and a
  saved connection that has it chosen shows `Use all screens (not allowed
  on this page)`. A gateway that sends no Permissions-Policy leaves both to
  their default allowlist, `'self'` (Window Management 3.8, Fullscreen API
  7).
- **Framing the page**, as a portal that embeds it would. Desktop size
  leaves the choice out in either mode, and a saved connection that has it
  chosen shows `Use all screens (not in an embedded page)`. The limit
  behind it is the fullscreen choice's: there the tab locks Esc with
  Keyboard Lock too, so that a short Esc reaches the remote desktop, and
  `keyboard.lock()` works only in a top-level document (WICG Keyboard
  Lock). Where the tab stays an
  ordinary window, its only lock is the second window's, which is a
  top-level window of its own even when the page that opened it is framed
  (HTML 7.3.1.7), so there the refusal is the page's policy rather than a
  limit it has run into; a framed page in that mode has not been tried. In
  either mode a frame would also need
  `allow="window-management; fullscreen"`, since the page reads both
  policies in its own document before it offers the choice.
- **A CSP `sandbox` without `allow-popups`.** The page cannot see this
  before it tries: `window.open` returns `null` (HTML 7.3.1.7, "the rules
  for choosing a navigable"), and the page shows its card again, saying it
  couldn't use all screens because the browser blocked the second window.
  Where the tab stays an ordinary window, the default on macOS, the window
  is opened in Connect's own click, so this shows before anything is
  fullscreen. Where the tab goes fullscreen too, the default elsewhere, the
  window is opened once the tab already is, and the page leaves fullscreen
  as well.
- **Edge's enterprise policies** (Edge 123 and later).
  `DefaultWindowManagementSetting` at 2 (`BlockWindowManagement`) denies the
  permission to every site. The page should then read the permission as
  `denied`, as when a user has blocked it, and offer the choice switched off
  as `Use all screens (blocked in site settings)`, though the reset its title
  suggests is not the user's to make under a policy (not yet checked in
  Edge). `WindowManagementAllowedForUrls` naming the page's origin grants
  it without a prompt, so the first Connect goes straight to the windows
  instead of stopping at the question.

Two headers a gateway may send do not get in the way:

- **`Cross-Origin-Opener-Policy: same-origin`** does not separate the tab
  from the second window: an `about:blank` window takes its creator's
  origin and opener policy and joins its browsing context group (HTML
  7.3.2.1). What it does cut off is a second window that something has
  navigated to another origin: the new document gets a browsing context
  group of its own (HTML 7.1.3.2), and with it no `window.opener`. That
  helps. The tab never opens the window with `noopener`, because it builds
  the window's document through the handle `window.open` returns, which
  `noopener` makes `null` (HTML 7.2.2.1); so the window keeps
  `window.opener`, a reference to the tab. The page cancels drops on the
  window so that a dropped link cannot navigate it to a page from
  elsewhere that would then hold that reference, and COOP `same-origin`
  takes the reference from such a page as well.
- **A Content-Security-Policy** made for the page covers the second window
  as well, since an `about:blank` window takes a clone of its creator's
  policy container (HTML 7.3.2.1), and the window adds nothing a policy has
  to allow: it has no script of its own, and its elements are styled
  through CSSOM property setters (`element.style.x = …`). Those change the
  declarations directly and never have a `style` attribute parsed (CSSOM,
  "update style attribute for"), which is where CSP's check on inline style
  applies (HTML 3.2.6.5). The page itself needs what the policy the proxy
  sends with it allows (above), and no more: it carries no `style` attribute
  and no inline event handler, so no `'unsafe-inline'` or `'unsafe-hashes'`,
  and its two inline scripts and its style block are allowed by their
  hashes. A browser enforces every policy a response carries, so one a
  gateway adds can only narrow the proxy's (CSP3 8.1, "The effect of
  multiple policies"), and one that names the page's hashes itself has to
  follow every build of the page, whose hashes change with it.

The permission is granted to an origin, its scheme, host and port. The same
relay reached at its HTTPS name and through an SSH tunnel at
`http://localhost` is two origins and asks twice, and a gateway that serves
the page under another name or port asks again.

### The clipboard

The page can share the clipboard with the remote desktop: text and images,
off by default, and switched on per connection. Nothing in the relay changes
for it. Both travel inside the RDP stream, on the `cliprdr` static
virtual channel (MS-RDPECLIP), and so inside the browser's own TLS to the
server, which crosses the relay as records it cannot read, as the password
and every keystroke do ("Server certificate" above). What the relay sees in
clear of any session is the X.224 exchange and nothing after it: core
refuses a server that selects no TLS (SEC-01), so no session carries its
clipboard past the relay in clear. Nor does the relay parse what it carries,
log it or keep it any longer than any other frame: it knows no channel, it
forwards each websocket message and each read from the server as it arrives
(at most 65,715 and 32,768 bytes), and the lines it writes give sizes, never
bytes. A test holds it to that whatever the bytes are: a session carrying a
marker text both ways in clear, inside the cliprdr frames a copy makes,
under a logger that keeps every record at `trace` (`clipboard_log` in
`src/tests.rs`). The websocket library under the relay would be the
exception, and so the proxy caps it; see "Logging" below.

Images go under the same switch and direction as text. To send one to the
remote, paste it into the session with the paste chord (Cmd+V on a Mac,
Ctrl+V elsewhere), as a screenshot or a browser's "Copy image" puts it on
the clipboard: the page offers it as PNG (re-encoding any other type) and the
server also gets a bitmap of it. A paste that holds text as well as a
picture, as office suites make, sends the text. To bring one here, copy an
image in the session: it is written to this computer's clipboard as PNG
under the copy's key or click, or at the next key or click in the session.
Each way is held to 32 MiB, and the page's Logs and Statistics name the
image's size, never its content. Chrome's automatic mode writes remote images with no key,
but does not read local ones: paste them. A browser without `ClipboardItem`
cannot put an image on its clipboard, and says so. The design is
`docs/design/2026-10-17-clipboard-images.md`.

Everything the page does with this computer's clipboard goes through
`navigator.clipboard` or the paste event, and `navigator.clipboard` exists
only in a secure context (`[SecureContext]` in the Clipboard API's IDL),
which is what the page already needs before it will connect at all. The keys
share it: the paste chord (Cmd+V on a Mac, Ctrl+V elsewhere) carries this
computer's text into the session through the paste event, and a copy made in
the session is written here under the key press or click that made it. Both
were measured in Chrome and Safari on macOS; Firefox by its record, and Edge
as a Chromium, should do the same, and neither was measured. Chrome can also
sync on its own while the page has focus, an automatic mode that a connection
can choose in Chrome alone, for which the page asks for the clipboard
permission at Connect. What a gateway in front of the relay adds can switch
parts of this off:

- **A Permissions-Policy.** The relay sends none, so Chrome's default for its
  `clipboard-read` and `clipboard-write` features applies: allowed for the
  page and for frames of its own origin, refused to frames of another
  (`'self'`, Permissions Policy, "Default Allowlists"). Both features are
  Chrome's own: they are not in the Clipboard API, the W3C registry lists
  them as proposed, and Chromium gives them no default of their own
  (`permissions_policy_features.json5`). Chrome checks them at every call of
  `navigator.clipboard` and rejects a call they disallow with
  `NotAllowedError` (`ClipboardPromise::ValidatePreconditions`).
  - `clipboard-read=()` turns the automatic mode off. Chrome answers its
    permission as `denied` (`PermissionContextBase::GetPermissionStatus`), so
    the page offers the option switched off as blocked in the site's
    settings, though no setting of the user's can undo a gateway's policy.
  - `clipboard-write=()` stops every write, in the automatic mode and through
    the keys alike: nothing copied in the session reaches this computer, and
    the page reports each write as failed. The page does not see this one
    before it tries.
  - The paste route, which carries this computer's text to the remote, is
    left alone by both: Chromium checks the features only at the calls of
    `navigator.clipboard`, and not when it fires a paste event
    (`clipboard_commands.cc`).
- **Framing the page.** The automatic mode is offered only in a top-level
  window, and in a frame the option is off and says so. A frame of
  another origin than its parent also loses the writes the keys make, unless
  the `<iframe>` delegates them with `allow="clipboard-write"`.

The Chromium sources named here were read on main on 2026-09-29. What the
page does is as the clipboard design specifies it
(`docs/design/2026-09-28-clipboard.md`, whose spike B made the measurements).

### Options

```
-V, --version            Print the version and the commit it was built from
--listen <ADDR>          Listen address (default: 127.0.0.1:8081)
--static <DIR>           Serve the page and its assets from this directory
                         instead of the embedded copies (for development)
--tls-cert/--tls-key     Serve HTTPS with this PEM certificate chain and key
                         (PKCS#8, PKCS#1 or SEC1, unencrypted)
--allow <HOST[:PORT]>    Host the browser may connect to (repeatable)
--allow-cidr <CIDR[:PORT]>  Network the browser may connect to (repeatable)
--allowed-origin <URL>   Browser origin allowed to open /ws (repeatable;
                         default: the request's own Host)
--trusted-proxy <IP|CIDR>  Proxy whose X-Forwarded-For names the client
                         (repeatable; default: none, the header is ignored)
--show-dial-steps        Send the browser every step of the dial, failures
                         included: what the allowlist's names resolve to
                         and which addresses answer (default: off, only
                         where the proxy connected)
--log-browser-debug      Log the page's debug lines (its `DEBUG: ` text
                         messages, at most 200 a session) at info
                         (default: off)
--server-ca <PATH>       PEM file or directory of CAs the browser is told
                         the RDP server may chain to, on top of the system
                         roots (repeatable)
--server-pin <PIN>       The RDP server's key, sha256//<base64> or a PEM
                         certificate; with one given, the only key the
                         browser accepts (repeatable)
--insecure-server-tls    Tell the browser not to check the RDP server's
                         certificate, only that the server holds its key
--max-sessions <N>       Concurrent relay sessions (default: 64)
--max-sessions-per-client <N>  Sessions one client address may hold at once
                         (default: 0, no ceiling)
--max-connections <N>    Connections a listener accepts at once (default:
                         eight per session slot)
--idle-timeout <SECONDS> End a session after this long with no data in
                         either direction (default: 600; at most 604800,
                         7 days)
--connect-timeout <SECONDS>  Give up on resolving and connecting to the
                         target after this long (default: 10; at most 300,
                         5 minutes)
--max-session-duration <SECONDS>  End a session after this long however
                         busy it is (default: 0, no cap; at most 2592000,
                         30 days)
--keepalive-interval <SECONDS>  Ping the browser this often, so a quiet
                         desktop's connection is not dropped as idle on
                         the way; pings do not count as activity
                         (default: 0, off; at most 3600)
```

## Logging

The proxy logs to stderr with the level taken from `RUST_LOG` (default `info`):

```sh
RUST_LOG=debug remo-proxy                     # protocol steps
RUST_LOG=remo_proxy=trace,warn remo-proxy # the size of every relayed frame, libraries quiet
```

Whatever `RUST_LOG` says, the libraries under the proxy log at `debug` at
most: its logger drops every record above `debug` from outside the remo
crates (`LibraryCap` in `remo-log`, which the proxy installs),
so a bare `RUST_LOG=trace` gives `trace` to the proxy's own module alone,
and a directive for a library's module, such as
`tungstenite::protocol::frame=trace`, gets no further than `debug`.

That is because the relay's own lines give sizes, never bytes, at every
level, but the websocket library under it, tungstenite, does not, and in
both directions. At `trace` it prints every frame the relay sends the
browser with its whole payload, and every frame the browser sends as well,
before it takes the websocket mask off; in a log that mask protects nothing,
since it is four bytes repeated (RFC 6455 section 5.3) and a TPKT's first
four bytes are known (`03 00` and the frame's length), so a reader of the
log can take it off. Since the browser does the RDP server's TLS, the
frames after the X.224 exchange are TLS records, and the password, the
keystrokes and the clipboard are no longer readable in them. The X.224
Connection Request still is, in clear, with its `Cookie: mstshash=<user>`
(MS-RDPBCGR 2.2.1.1): the user name the person typed, or after a redirect
with no routing token the redirect's generated user, which is half of grd's
one-time credential and which no log line of this tree's may carry.
Until the browser took the TLS over (2026-10-10) the same lines put the
password in the Client Info PDU and the text of every copy in the log
(PRX-TRACE-1). The cap is in front of the logger, and not a directive added
to `RUST_LOG`'s, because the longest directive that matches a module wins: a
`tungstenite=debug` the proxy added would lose to a
`tungstenite::protocol::frame=trace` given by whoever runs it. And it covers
every library, not tungstenite alone, since a library writes its `trace`
lines for its own debugging, with no idea what passes through it.

The relay's test (`clipboard_log` in `src/tests.rs`) finds no form of its
marker in any line, at any level, and no `trace` line of tungstenite's, and
`tests/proxy_logging.rs` finds neither in the log of the binary itself, run
under `RUST_LOG=trace` and under a `tungstenite::protocol::frame=trace`
directive.

Every HTTP request and every proxied session is logged with the client's
address: the peer, or `client via proxy` where a `--trusted-proxy` forwarded
for it. A request the web server refuses before the router sees it names the
peer alone, since the header was not read: a head too large, answered `431`,
at `info` ("Request headers"), and one that does not parse or does not
arrive whole within 30 seconds, whose connection is closed, at `debug`, as
what a client that does not speak HTTP sends. What the client wrote itself,
a request's method and path, the Origin and Host a refusal names and the
target a session asks for, is quoted with its control characters escaped, so
none of it can begin a line of its own, and at most 300 bytes of it go into
a line, its whole length said after the cut:

```
2026-11-06T19:31:01.117Z INFO  remo_proxy: http "GET" "/" -> 200 for 203.0.113.7 via 127.0.0.1:46476 in 1.2ms
```

The browser client writes its lines to the page's Logs, and to the
developer console only when the page URL carries `?log=<level>` (`debug`,
`trace`).

## Development

Install [wasm-pack](https://rustwasm.github.io/wasm-pack/) 0.15, the version
the tree is built with; cargo puts it in `~/.cargo/bin`, where the Makefile
finds it on its own:

```sh
cargo install wasm-pack --locked --version 0.15.0
```

The wasm32 build compiles ring's C, so it needs a clang that targets wasm32.
Fedora's `clang` does; on a Mac, `brew install llvm`, which the Makefile finds
on its own (the root README's Prerequisites).

Build and run (WASM is rebuilt automatically when sources change):

```sh
make serve RDP_ALLOW=rdp.example:3389
```

## Architecture

```
Browser (WASM) ══TLS inside WebSocket /ws══► remo-proxy ──TCP──► RDP Server
                            HTTP /           (embedded assets)
```

The proxy does neither the X.224 exchange nor the TLS handshake: the browser
does both, over the websocket, the X.224 exchange in `remo-core`'s login
over the wasm's `WsTransport` and the TLS handshake with `remo-tls`'s
`web::Client`, by the policy the proxy's first message gives it. That
message, the policy frame, has one writer and one reader, both in
`remo-tls`'s base, which is all of that crate the proxy builds. After it
the proxy checks the first bytes each way for RDP's shape and relays the
rest unread (`docs/design/2026-10-09-browser-tls.md`).

The key CredSSP binds the login to is read out of the certificate the
browser's own handshake was shown, by `remo-spki`, a crate with no
dependencies of its own that holds the one checked DER walk in this
workspace, through `remo-tls`. `remo-core` and the live checks'
transport take it from there as well, so no two of them can answer differently about a
certificate a target presented -- which two separate copies of that walk,
one of them in this relay, once did. The relay reads no key any more and no
longer depends on it.
