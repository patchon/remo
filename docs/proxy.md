# Proxy reference

This page is the complete reference for remo-proxy, the program that serves
remo-client to your browser and carries its connection to the remote
desktop. It describes every check the proxy makes, every flag it takes, how
to run it behind a gateway, and what it logs.

If you are looking for how to install it, see the
[installation guide](install.md) or the [container guide](container.md). For a complete setup
behind a gateway, follow the
[step-by-step guide to deploying with cloudflare and nginx](example-deployment-nginx-cloudflare.md).

## How the proxy works

The proxy does two jobs:

- It serves the page. The proxy's binary has remo-client, its scripts and
  its WebAssembly built into it, and serves them to any browser that opens
  its address.
- It relays sessions. The page opens a WebSocket to `/ws` and names the
  remote desktop it wants, and the proxy connects to it and carries the
  session both ways.

The proxy does not take part in the session itself. The browser runs RDP's
opening exchange and the TLS handshake with the remote desktop on its own,
over the WebSocket, so what the proxy carries is encrypted, and it holds no
key to it. Before it relays anything, though, it makes a series of checks,
in this order:

```mermaid
%%{init: {'theme': 'base', 'themeVariables': {'fontSize': '15px', 'lineColor': '#8c959f', 'textColor': '#1f2328', 'edgeLabelBackground': '#f6f8fa', 'titleColor': '#8c959f'}}}%%
flowchart TB
    request(["The browser asks for /ws"])
    origin("Is the page's origin allowed?")
    client("Does this client have a session to spare?")
    slot("Is a session slot free?")
    upgrade("The connection becomes a WebSocket")
    build("Is the page from this build?")
    target("Is the target allowed,<br/>after looking it up?")
    dial("Connect to the target")
    policy("Tell the browser how to<br/>check the server's certificate")
    shape("Do the first bytes look<br/>like RDP, each way?")
    relay(["Relay the encrypted session, unread"])

    r403["403"]
    r503a["503"]
    r503b["503"]
    r1008a["1008: reload the page"]
    r1008b["1008: target not allowed"]
    r1011a["1011: target unavailable"]
    r1008c["1008 or 1011"]

    request --> origin
    origin -- yes --> client
    origin -- no --> r403
    client -- yes --> slot
    client -- no --> r503a
    slot -- yes --> upgrade
    slot -- no --> r503b
    upgrade --> build
    build -- yes --> target
    build -- no --> r1008a
    target -- yes --> dial
    target -- no --> r1008b
    dial -- connected --> policy
    dial -- failed --> r1011a
    policy --> shape
    shape -- yes --> relay
    shape -- no --> r1008c

    classDef client fill:#e8f1fd,stroke:#5271ff,stroke-width:2px,color:#1f2328
    classDef check fill:#fff0e6,stroke:#ff7d06,stroke-width:2px,color:#1f2328
    classDef step fill:#f6f8fa,stroke:#59636e,stroke-width:2px,color:#1f2328
    classDef ok fill:#dafbe1,stroke:#1a7f37,stroke-width:2px,color:#1f2328
    classDef refused fill:#ffebe9,stroke:#cf222e,stroke-width:1px,color:#1f2328
    class request client
    class origin,client,slot,build,target,shape check
    class upgrade,dial,policy step
    class relay ok
    class r403,r503a,r503b,r1008a,r1008b,r1011a,r1008c refused
    linkStyle default stroke-width:2px
```

Each check is described below, together with the flags that control it.

## Quick start

```bash
# Let the browser reach one RDP server
$ > remo-proxy --allow rdp.example:3389
```

Then open `http://localhost:8081` in a browser, enter the RDP server's
address, and connect.

By default the proxy listens on `127.0.0.1:8081`, so only programs on the
same computer can reach it. It is meant to run behind a reverse proxy or a
gateway on that computer.

> [!IMPORTANT]
> Anything that can reach the proxy's port can open a session to any target
> the allowlist permits, without signing in. Only listen on another address
> on purpose. Listening on `0.0.0.0` or `::` logs a warning at start-up.

## Which servers the browser may reach

### The target allowlist

The proxy refuses every target unless a rule allows it. With no rule, it
still serves the page, but it warns at start-up and closes every session
with `target not allowed`. Rules can be repeated:

```text
--allow rdp.example:3389     # this name, this port only
--allow 192.0.2.10:3389      # an IP address ([2001:db8::10]:3389 for IPv6)
--allow-cidr 10.0.0.0/8:3389 # a network, this port ([fd00::/8]:3389 for IPv6)
--allow rdp.example          # this name, every port
--allow-cidr 10.0.0.0/8      # a network, every port of every host in it
```

When you write a rule:

- Put an IPv6 address in brackets, with a port or without, such as
  `[fd00::/8]` or `[fe80::1]:3389`. The same goes for the page's Connect to.
  The proxy cannot tell `fe80::1:3389` from a bare address, so it refuses a
  bare IPv6 address at start-up rather than guess.
- Write a port as digits alone, from 1 to 65535, with no leading zero.

#### How a name is checked

- A target is checked after it has been looked up in DNS. Every address the
  name resolves to must be allowed, and the proxy connects to the address it
  checked, without looking the name up again.
- An `--allow` name only reaches public addresses. Loopback, private
  (RFC 1918), link-local, CGNAT, multicast and the IPv6 transition ranges are
  refused unless an `--allow-cidr` rule names them. That way, a trusted name
  whose DNS record is pointed at the proxy's own computer cannot reach it.
- The browser is only told `target not allowed`. The log says which address
  and which rule was missing.

#### Always give the port

Give the port in every rule, 3389 for RDP. The proxy does not read sessions,
so the only thing that keeps a rule from reaching every other service in its
range is a check of the first bytes in each direction:

- the browser's first message must start the way a TPKT header does, with
  `03 00`, and
- the target's first byte must be `0x03`.

That refuses a service that speaks first, such as an SSH server's banner,
and one that answers with anything else, such as an HTTP error, before the
browser sees a byte of either. It does not protect against:

- a service that acts on what it is sent, whatever it answers. The browser's
  first message, up to 65,715 bytes that start with `03 00`, reaches it
  before its answer is checked, and an inline Redis or memcached runs the
  lines after the `03 00` as commands;
- a service that speaks TPKT itself, such as ISO-TSAP and S7comm on port
  102, or H.323 on port 1720, whose answers start with `0x03` and pass.

A rule without a port leaves every such service in its range reachable, so
the proxy warns at start-up for each one.

## Who may open a session

### The origin check

WebSockets are not covered by the browser's same-origin policy, so any page
you visit could open `/ws`, along with whatever signs you in to the gateway
in front of the proxy. The proxy therefore checks the `Origin` header, which
the browser sets and scripts cannot forge:

- A request without an `Origin` is refused.
- By default, the only origin accepted is one whose host and port are those
  of the request's own `Host` header.

Both refusals are a `403` before the upgrade, and the log says which origin
was refused.

#### What the default does and does not prove

`Host` also comes from the client, so the default only proves that the page
was loaded from the name the request was sent to, not that this proxy served
it. A page published under another name that points at the proxy, or at a
gateway that passes `Host` on unchanged, is accepted. That is enough against
cookies and HTTP authentication, since a browser only sends those to the
name they belong to. A gateway that lets people in by their network position
alone must pin the `Host` it passes on, and set `--allowed-origin` to the
page's real origin.

Behind a gateway, the default does not check the scheme either: `Host` has
none, and when the gateway handles TLS, the page's scheme is the gateway's.
So with the gateway reached over HTTPS, a plain `http://rdp.example` page
sending `Origin: http://rdp.example` to `Host: rdp.example` is accepted.
`--allowed-origin` does compare the scheme, and is how to require HTTPS
there. On the proxy's own HTTPS listener (`--tls-cert`), every page is served
over HTTPS, and the default only accepts an `https` origin.

#### Naming the page's origin

When the browser reaches the proxy under another origin than the one the
gateway passes on as `Host`, name it:

```text
--allowed-origin https://rdp.example        # repeatable; the port is optional
--allowed-origin http://localhost:8081
```

The flag replaces the `Host` rule rather than adding to it: once it is given,
only the origins it names may connect.

### The client's address

Behind a gateway, every connection comes from the gateway, so the log would
name the gateway and never the person at the browser. `--trusted-proxy` names
the addresses and networks whose `X-Forwarded-For` header the proxy may
believe:

```text
--trusted-proxy 10.0.0.5                    # repeatable
--trusted-proxy 2001:db8::/32
```

- The client is the rightmost entry in the chain that is not a trusted proxy
  itself, since every entry to its left was written by the client.
- If every entry is trusted, or the chain ends in something that is not an
  address, the connection's own peer is the answer.
- The log names both, as in `1.2.3.4 via 10.0.0.5:51000`, so you can follow
  a session into the gateway's own log.

Without `--trusted-proxy`, the header is ignored, since anything that can
reach the listener could write anything in it. Even with the flag, the
header is only used for two things: the log, and counting a client's
sessions against `--max-sessions-per-client`. The allowlist, the origin check
and the limits for the whole proxy all go by the connection's own peer.

### Behind an auth gateway

The proxy signs nobody in. Whoever reaches `/ws` gets a session to any
allowed target, with their own RDP credentials typed into the page. Who may
reach it is the gateway's decision, and the gateway has to make it on every
path the proxy serves, the page and its scripts as well as `/ws`. The page is
harmless on its own, but the WebSocket is the session, so a rule that
protects the page and forgets the upgrade protects nothing.

#### What the gateway must pass on

- `Host`, pinned to the page's name and port. If it cannot do that, give the
  proxy `--allowed-origin` instead.
- The browser's own `Origin` header, unchanged. The gateway must never add
  one, since it is what the proxy checks.
- `X-Forwarded-For` as one entry, with the gateway named in
  `--trusted-proxy`, so the log names the person and not the gateway.
- On `/ws`:
  - an HTTP/1.1 upgrade, with the `Upgrade` and `Connection` headers;
  - no response buffering;
  - the query string (`?target=host:port&policy=…`) exactly as the page sent
    it;
  - read and send timeouts above `--idle-timeout`, so a quiet session is
    ended by the proxy and logged as `idle`, rather than cut by the gateway.

A gateway that handles TLS gives the page its secure origin, so `--tls-cert`
is not needed behind one.

#### Headers the gateway adds

- `Content-Security-Policy: frame-ancestors 'none'`, HSTS and `nosniff` do
  not get in the way.
- A `Permissions-Policy` that denies `fullscreen`, `window-management` or the
  clipboard switches parts of the page off. See
  [use all screens behind a gateway](#use-all-screens-behind-a-gateway) and
  [the clipboard](#the-clipboard).
- A `Content-Security-Policy` the gateway adds is enforced together with the
  page's own. One that does not allow the page's inline script and style
  hashes, `'self'` and `'wasm-unsafe-eval'`, such as a common
  `default-src 'self'`, stops the whole page, and the card then only shows a
  line saying the page could not start.

#### HTTP basic authentication

Basic authentication works, with one difference between browsers. The
browser sends the credential with the upgrade request as with any other
request to that origin, so the gateway can require it on `/ws` as on the
page:

- Chrome sends the remembered credential on every `/ws` request.
- Safari only sends it once the password is saved in the Keychain. Until
  then, every `/ws` request, the one after a redirected sign-in included,
  gets a `401` and a sign-in dialog. Tell Safari users to tick
  **Remember password** at the first prompt.

Remove the `Authorization` header before passing requests on, for example
with `proxy_set_header Authorization ""` in nginx. The proxy has no use for
the credential, and a part that does not need a secret should not be handed
it.

#### Single sign-on

Single sign-on works through a cookie, whatever sets it. It can be an OpenID
Connect authenticator that the gateway asks for each request, such as nginx's
`auth_request` with oauth2-proxy, Authelia or Authentik, or Caddy's or
Traefik's forward auth, or the gateway's own session.

The browser sends the origin's cookies with the upgrade request as with any
other, so a check that reads the cookie covers `/ws` in every browser, with
none of basic authentication's Safari exception. The cookie's `SameSite`
setting does not get in the way either: the upgrade is a same-site request
from the page, which `Lax` and `Strict` both send cookies on.

Several things follow from the upgrade being a WebSocket handshake rather
than a page load:

- A handshake cannot follow a sign-in redirect. The browser fails the
  connection on any status but `101`, a `302` to the identity provider
  included, and the page never sees the status. So let the page's routes
  redirect to the sign-in, and answer a `/ws` request without a valid
  session with `401` or `403`.
- When a connection fails before it opens, the page asks the proxy's address
  for `/proxy.json` without following redirects. A redirect or a `401` there
  means the sign-in has run out. A Connect from the card then says the user
  seems to be signed out and should reload the page. A session that is
  reconnecting offers **Sign in again**, which signs in in a small window and
  then reconnects by itself. A `403`, or a `/proxy.json` the gateway lets
  through unchecked, reads as an ordinary failed connection. In the example
  below, `/proxy.json` is one of the page's routes, so it redirects.
- A running session is not cut when its cookie expires, since the gateway
  only checks at the upgrade. A redirected sign-in, which
  gnome-remote-desktop makes a few seconds after the first, is a new upgrade
  and needs a valid cookie.
- The proxy reads no identity. `X-Forwarded-User`, `Remote-User`,
  `X-Auth-Request-Email` and the like are ignored. Whether the signed-in user
  may open a session, and to which target, is decided at the gateway, and the
  proxy's limits, such as `--max-sessions`, apply to the whole proxy, not to
  each user. Its log names each session by the address `--trusted-proxy` lets
  it believe, so finding out who that was means matching it with the
  gateway's access log, by address and time. Nothing of the single sign-on
  reaches the RDP server either: the RDP credentials are the ones typed into
  the page, which never stores them.

In nginx, this means one `auth_request` on every location, with the sign-in
redirect on the page's locations alone. This example shows the shape; it has
not been run as it stands:

```nginx
# The authenticator's own pages
location /oauth2/ {
    proxy_pass http://127.0.0.1:4180;
}

# The check nginx makes before every request
location = /oauth2/auth {
    internal;
    proxy_pass http://127.0.0.1:4180;
    proxy_pass_request_body off;
    proxy_set_header Content-Length "";
}

# The page, which may be redirected to the sign-in
location / {
    auth_request /oauth2/auth;
    error_page 401 = @signin;
    proxy_pass http://127.0.0.1:8081;
    # The page's name, and its port if not 443; or give the proxy --allowed-origin
    proxy_set_header Host rdp.example;
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_set_header Authorization "";
}

# The session: a 401 stays a 401, since a handshake cannot follow a redirect
location = /ws {
    auth_request /oauth2/auth;
    proxy_pass http://127.0.0.1:8081;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_set_header Host rdp.example;
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_set_header Authorization "";
    proxy_buffering off;
    # Above --idle-timeout, so the proxy's own rule ends a quiet session
    proxy_read_timeout 900s;
    proxy_send_timeout 900s;
}

location @signin {
    return 302 /oauth2/start?rd=$scheme://$host$request_uri;
}
```

## The page and its files

### The page over HTTPS

The page needs a secure origin. Behind a gateway, the gateway gives it one.
Without a gateway, `--tls-cert` and `--tls-key` make the proxy serve the page
and `/ws` over HTTPS, and `make cert` writes a self-signed pair for them.

- Both files are PEM.
- Every `CERTIFICATE` block in the chain file is served, in the file's order,
  so put the server's own certificate first.
- The key is the first private key in its file, in PKCS#8
  (`BEGIN PRIVATE KEY`, which `make cert` writes), PKCS#1
  (`BEGIN RSA PRIVATE KEY`) or SEC1 (`BEGIN EC PRIVATE KEY`) form.
- An encrypted key, a key in DER form, and a key that does not belong to the
  certificate are refused at start-up, naming the file or files. The proxy
  then exits with status 2 before it starts listening, rather than starting
  and failing every handshake.

The HTTPS listener offers TLS 1.3 and 1.2, with ECDHE key exchange and AEAD
ciphers only, and no ALPN, since it only speaks HTTP/1.1. It is the proxy's
only TLS: the browser handles the RDP server's TLS itself.

### What every file is served with

- Every file the proxy serves comes with `Content-Type`,
  `Cache-Control: no-store`, `X-Content-Type-Options: nosniff` and
  `Vary: Accept-Encoding`, compressed with brotli or gzip when the browser
  accepts it.
- The page, its scripts, its workers and its WebAssembly glue are served
  with every line that is only a comment blanked, so a line number the
  browser reports still matches the source.
- The page comes with a `Content-Security-Policy` made from the page itself
  when it is built:
  - its own origin for everything it loads;
  - its inline script and style, allowed by their SHA-256 hashes, so editing
    the page changes the policy with it;
  - `'wasm-unsafe-eval'`, for its WebAssembly;
  - `data:` images, for the mouse pointers it draws;
  - no plugins, no `<base>`, no form submission that leaves the page, and no
    framing.
- Every other file comes with `Content-Security-Policy: frame-ancestors 'none'`.
- The proxy sends no `Permissions-Policy` and no
  `Cross-Origin-Opener-Policy` header.
- The licences of the third-party code built into the proxy and the page are
  served at `/third-party-notices.txt`.

## The RDP server's certificate

The proxy does not handle the RDP server's TLS. The browser runs RDP's
opening exchange and the TLS handshake with the server itself, over the
WebSocket, and the proxy carries the encrypted records without being able to
read them. What the proxy still decides is how the browser checks the
server's certificate:

1. The proxy's flags set a policy.
2. The proxy sends the policy to the browser as the first WebSocket message
   of every session.
3. The browser enforces it inside its own handshake, before the sign-in
   sends the server anything.

It has to happen there: whatever answers on the target's address with a
certificate the browser accepts receives the domain, the user name and the
NTLMv2 response that the sign-in sends. The browser makes the same check as
remo's other clients, so they all refuse the same servers, and the page has
no setting of its own for it.

There are three ways to check, one flag each:

```text
--server-ca <PATH>       # trust this CA, on top of the system's own roots
--server-pin <PIN>       # trust the server with this key, and no other
--insecure-server-tls    # check no chain, name or dates, only the handshake signature
```

### By default: certificate authorities

By default, the browser checks the server's certificate chain, its dates and
its name against the certificate authorities the policy carries. Those are
this computer's system roots, plus every `--server-ca`; the page has no list
of its own.

- The system roots are read again for every session, so a CA added to the
  system's bundle needs no restart.
- They are what `SSL_CERT_FILE` and `SSL_CERT_DIR` name, or else the first of
  these files that exists: `/etc/pki/tls/certs/ca-bundle.crt`,
  `/etc/ssl/certs/ca-certificates.crt`, `/etc/ssl/ca-bundle.pem` and
  `/etc/ssl/cert.pem`.
- On macOS that is `/etc/ssl/cert.pem`, the bundle the system ships. The
  Keychain is never read, so name a root that is only installed there with
  `--server-ca`.
- If no root can be loaded at all, the proxy closes each session with
  `1011 no root certificates` and logs why, rather than tell the browser to
  check the server against nothing. It says so at start-up as well, and
  keeps running, since the system's bundle may gain a root later.
- The policy carries at most 1,024 certificate authorities and 1 MiB. The
  proxy builds one at start-up, so a `--server-ca` bundle that takes it past
  either, together with the system roots, stops the proxy there with exit
  status 2.
- Reading the `--server-ca` files and the system's bundle at start-up is
  limited by `--connect-timeout`. A file that never answers, such as a FIFO
  or a hung network mount, stops the proxy with exit status 2 and one line
  naming `--server-ca`, `SSL_CERT_FILE` and `SSL_CERT_DIR` as the places to
  look.

### Trusting a server by its key: `--server-pin`

`--server-pin` is for a server with a self-signed certificate, such as
gnome-remote-desktop's.

- A pin is written `sha256//<base64>`, the SHA-256 of the server's public key
  (its SubjectPublicKeyInfo, RFC 7469). You can also give a PEM file holding
  the server's certificate instead.
- It can be repeated, up to 64 pins, the most the policy carries. More stop
  the proxy at start-up.
- The key is the whole check, as in DANE-EE (RFC 7671 section 5.1): the
  certificate's name and dates are not looked at. The server still has to
  prove that it holds the key, with a signature in the handshake checked
  against its certificate, which has to be one the browser can read (see
  [servers that are always refused](#servers-that-are-always-refused)).
- With a pin given, no other certificate is accepted, so it cannot be
  combined with the other two flags.
- A pinned target that presents another key is refused inside the browser's
  handshake, before the sign-in sends anything, and the page's Logs say which
  key it presented: `the server's key is sha256//…, which no --server-pin
  names`.

To work out a pin from a server's certificate file:

```bash
$ > openssl x509 -in grd.pem -pubkey -noout |
         openssl pkey -pubin -outform der    |
         openssl dgst -sha256 -binary        |
         base64 | sed 's|^|sha256//|'
```

> [!NOTE]
> Without the `sha256//` in front, the value is read as the path of a
> certificate file, and refused as a file that cannot be read, with a
> reminder of how a pin is written.

The installation guide shows how to [get gnome-remote-desktop's pin](install.md#get-the-servers-pin)
straight from its configuration.

### Trusting your own certificate authority: `--server-ca`

- `--server-ca` can be repeated. Each file may hold a chain, and a directory
  is read the way `SSL_CERT_DIR` is. A private CA's certificate goes here.
- The files are read once, at start-up, so a changed file needs a restart. A
  file that cannot be read, or that holds no certificate, stops the proxy at
  start-up rather than at the first session.
- A server's own self-signed certificate only works here when it is not
  marked as a CA (CA:FALSE) and names the target in a `subjectAltName`. A
  certificate marked as a CA is never accepted as the server's own
  (`CaUsedAsEndEntity`).
- gnome-remote-desktop's certificate is marked as a CA and has no
  `subjectAltName`, so it is refused by name and by address alike. The
  refusal in the page's Logs includes its pin: use `--server-pin` for it.
- The name is checked against the host part of the target as the proxy
  connected to it, and nothing else. The certificate must carry that address
  or name in a `subjectAltName`; a name found only in the subject's CN is not
  looked at. For a bracketed target such as `[::1]:3389`, it is the address
  inside the brackets (`subjectAltName=IP:::1`).
- A target given as an address is sent no server name (SNI, RFC 6066
  section 3).

### Not checking the certificate: `--insecure-server-tls`

`--insecure-server-tls` tells the browser to accept the server's certificate
whatever its chain, name and dates say. That leaves the credentials of every
session readable by anything that can answer on the target's address.

- The handshake signature is still checked against the certificate the
  server shows, so whatever answers must hold that certificate's key.
  Without that, a man in the middle could show the real server's certificate
  and relay the sign-in under it untouched, since the sign-in is tied to the
  key in the certificate the client was shown.
- It cannot be combined with `--server-ca`.
- The proxy warns at start-up, and again in its log for each session it
  sends the policy to, so the log says which sessions were told not to
  check. The page writes the same warning to its Logs, and to the browser's
  developer console when the page's address carries `?log=warn`, `info`,
  `debug` or `trace`.

### Servers that are always refused

The browser offers TLS 1.3 and 1.2, with ECDHE key exchange and AEAD ciphers
only. It offers the post-quantum X25519MLKEM768 key exchange first, and
ChaCha20-Poly1305 first among its ciphers, which in a browser decrypts five
to seven times faster than AES-GCM.

Whatever the flags say, `--server-pin` and `--insecure-server-tls` included,
a server is refused when:

- it offers nothing but CBC, static-RSA or DHE ciphers;
- it only signs with RSA and SHA-1;
- its certificate is not X.509 version 3, as `openssl x509 -req` without
  `-extfile` made them before OpenSSL 3.2, or it carries a critical
  extension the browser does not know. Those two flags check no chain, but
  both check the handshake signature against the certificate's key, and the
  certificate has to be read for that;
- its RSA key is over 8,192 bits or under 2,048 (in the browser, under 2,041,
  since its cryptography library rounds the size up to whole bytes before it
  compares), or its public exponent is not an odd number from 3 to
  2^33 − 1. Only the handshake signature shows this, so a pin that names
  such a key cannot let the server in either.

The browser also refuses a server whose key is ECDSA P-521, ML-DSA, or ECDSA
with the key in compressed form (as `openssl ec -conv_form compressed` writes
it), under every policy, and under the default policy a server whose chain is
signed by such a key.

gnome-remote-desktop is none of these: its key is RSA, and its certificate
is version 3.

### Where a refusal shows

A refusal shows in the box under the page's card, and in full in the page's
Logs, which the box's Details button opens. Where a pin would let the server
in, the message includes the server's pin.

The proxy's log does not have it: the proxy sees no handshake, so it logs
neither a refusal nor what a session agreed on. A refused session ends there
like any other, with its close line and its counters.

## Limits and timeouts

### Message size limit

- Each WebSocket message the browser sends is written straight to the RDP
  server: first RDP's opening request in clear, then the browser's TLS
  records, one RDP message's records at a time.
- The largest RDP message is 65,535 bytes, which TLS carries as at most four
  records of 16,384 bytes, with at most 29 bytes of framing each. So the
  proxy reads at most 65,715 bytes per message, with 64 bytes to spare,
  since it does not parse what it forwards.
- A client that announces more has its session ended before any of it is
  buffered. Without this limit, the WebSocket library's own defaults would
  let one connection hold 64 MiB.
- The limit is fixed, not a flag: nothing an RDP client says needs more.

What the proxy holds for a browser is limited the same way. The WebSocket
layer answers every ping with a pong, and keeps the pong while the browser's
socket is full, so a browser that pings and never reads would keep growing
the proxy's memory. The proxy holds at most the policy's 1 MiB plus about
200 KB for such a browser, which a browser that reads never reaches. Past
that, a pong is dropped, and the next message from the target ends the
session as `browser side failed`.

### Concurrent sessions

`--max-sessions` (default 64) is how many sessions may run at the same time.
Each one costs a task, a read buffer and a socket, and the proxy signs nobody
in, so the number is limited:

- Once every slot is taken, the next upgrade is answered with `503` before
  it becomes a session, and the log says how many are in use.
- A slot is freed the moment its session ends.
- Raise it for more browsers, not to make one of them faster.

`--max-sessions-per-client` (default 0, no limit) is how many of those one
client address may hold at once, so that one person, or one leaked gateway
credential, cannot take every slot.

- The address is the one the log names: the peer, or the client that a proxy
  named in `--trusted-proxy` forwards for. Behind a gateway that is not named
  there, every visitor has the gateway's address and shares this one limit,
  which is why the start-up line says what it counts by.
- A refusal is a `503` before the upgrade, with its own log line. A session
  that ends frees its count with its slot.
- Connections are not counted per client: a connection is accepted before
  its request, and so its header, has arrived. The gateway's own connection
  limit covers that.

#### IPv6 clients

An IPv6 address is counted by its /64, the prefix of the link it is on. A
host chooses the low 64 bits of its address itself and may change them at
will (RFC 4291 section 2.5.4, RFC 8981), so counting whole addresses would
let one client spread its sessions over as many addresses as it liked. The
log still names the address itself, and a refusal names what it counted as
well: `refused: all 3 sessions for client 2001:db8::/64 are in use`.

- A /64 is shared by every interface on its link. Across the internet, that
  is mostly one host or household, as an IPv4 NAT is one address.
- Where the proxy, or the gateway it trusts, sees a LAN's clients without
  NAT, as on an intranet, every IPv6 client on one link counts as one, while
  each IPv4 address counts alone. There the number is the whole link's, so
  raise it or leave the limit off; `--max-sessions` still limits the whole.
- An IPv6 address that embeds an IPv4 address counts as that IPv4 address.
  That covers an IPv4-mapped `::ffff:a.b.c.d`, an IPv4-compatible `::a.b.c.d`
  (RFC 4291 section 2.5.5), and `64:ff9b::a.b.c.d`, RFC 6052's Well-Known
  Prefix, under which a stateless translator hands an IPv6-only listener its
  IPv4 clients (SIIT-DC, RFC 7755).
- Any other address that starts with binary 000, `::1` included, counts as
  itself, since RFC 4291 gives such addresses no 64-bit interface identifier.
- A translator that writes its IPv4 clients under a prefix of its own network
  puts the IPv4 address where the prefix's length says, which the proxy
  cannot know. Under RFC 8215's `64:ff9b:1::/48`, each client counts as its
  whole address; under a prefix that does not start with binary 000, they
  all share its /64 and count as one.

### Concurrent connections

`--max-connections` (default eight per session slot, so 512) is how many
connections the proxy holds open at once. A connection costs a file
descriptor and a task before it has asked for anything, and on the HTTPS
listener the state of a TLS connection too.

- At the limit, the proxy stops accepting connections, and the ones beyond
  it wait in the kernel's backlog, where they cost the proxy nothing, rather
  than being accepted and held open by a client that never speaks.
- A connection that becomes a session keeps its slot for as long as the
  session lasts: a session is one connection out of this limit and one
  session out of `--max-sessions`.
- Keep it above `--max-sessions`: a browser loads the page over several
  connections, and opens the WebSocket over one more.

### Request headers

- A request head that has not arrived in full within 30 seconds ends the
  connection. The deadline starts when the connection reaches the web
  server, right after it is accepted on the plain listener and right after
  the TLS handshake on the HTTPS one. It covers the first byte too, which is
  where a client that opens a connection and says nothing sits.
- Each request on a kept-alive connection gets its own deadline, and none of
  them reaches past the head: a body, a response and a WebSocket session are
  limited by the session timeouts instead.
- On the HTTPS listener, the TLS handshake before the head has the same 30
  seconds.
- A request head over 64 KiB, its request line and headers together, is
  answered with `431` and its connection closed, and so is one with more than
  100 headers. A browser's request head is a few KB, and a gateway's single
  sign-on cookies fit many times over.
- The `431` comes before the router, so it gets no access line of its own.
  It is logged at `info` as `http request head too large -> 431 for <peer>`,
  naming the peer alone, since the header that would name a forwarded client
  was never read.

Neither limit is a flag: they limit how long and how big a request may be on
its way in, and nothing a browser does comes near them. Without them, a few
hundred half-written requests would fill the listener, and a client could
make every connection hold a read buffer of about 408 KB, some 270 MiB at the
default connection limit.

Both listeners only speak HTTP/1.1. The WebSocket upgrade is an HTTP/1.1
feature, and the HTTPS listener negotiates no ALPN, so no browser asks for
anything else. A client that opens with HTTP/2 straight away is closed like
any other request that does not parse.

### Idle sessions

`--idle-timeout` (default 600 seconds) is how long a session may sit with no
byte moving in either direction before the proxy ends it.

- A live RDP session is rarely quiet for that long, so ten minutes of nothing
  means the browser is gone without a close frame, such as a laptop lid
  closed or a NAT mapping dropped. Such a session would otherwise hold its
  task, both sockets and a slot of `--max-sessions` until the proxy
  restarts.
- Every message in either direction pushes the deadline out, so a session in
  use is never ended. The close line says `idle` when this is what ended a
  session.
- It covers the start of a session too: a browser that opens the WebSocket
  and sends nothing, and a target that accepts the connection and says
  nothing, are idle like any other. The browser's sign-in has its own
  deadline besides.
- It cannot be switched off, since the proxy cannot tell a half-dead session
  from a quiet one. Raise it where a desktop is meant to sit untouched for
  longer.

#### Before the relay starts

The idle timeout also limits the three steps between connecting to the
target and relaying: building the certificate policy, sending it, and closing
a session that ends before the relay starts.

- Building the policy reads the system's root bundle. An `SSL_CERT_FILE` or
  `SSL_CERT_DIR` that never answers, such as a FIFO or a hung network mount,
  would otherwise hold each session there for ever. A policy not built in
  time closes the session with `1011 policy cannot be sent`.
- A build that was given up on still holds its thread until its read
  returns, so at most 128 run at once, apart from the connections to
  targets. A session that asks while all of them are taken is refused the
  same way, at once.
- A browser that upgrades and then never reads would otherwise hold its
  session slot, its connection slot and a connection to the target for ever,
  on a policy of about 60 KB from a system bundle, or up to 1 MiB with
  `--server-ca`. One that has not taken the policy in time ends as
  `browser side failed`, with no close frame, since its socket cannot carry
  one.

#### At the end of a session

- Once a session has ended, for whatever reason, the proxy lets go of the
  target first, so the target sees the end at once, and then sends the
  browser its close frame. A browser that keeps its connection open and reads
  nothing, such as a frozen tab, has `--idle-timeout` to take it, after
  which its socket is dropped without one. The close line is written either
  way.
- A browser that took the close frame has 5 seconds to answer with its own.
  Anything it sends before that is read and dropped, never relayed, counted
  or logged. Then the proxy lets the connection go, or at once after a
  message it could not read (see [how a session ends](#how-a-session-ends)).
- This is the closing handshake RFC 6455 asks for (sections 5.5.1 and 7.1.1),
  and it is what lets the close reach the page. A connection let go of with
  bytes unread ends in a reset, which can erase the close before the page
  reads it, and the page would show a network that cut the connection. A
  browser answers at once; one that is gone holds its slots for those 5
  seconds and no longer.
- On the HTTPS listener, the TLS session ends with the proxy's close_notify
  before the TCP connection does (RFC 8446 section 6.1), so the browser reads
  the end of the session rather than a cut.

### Reaching the target

`--connect-timeout` (default 10 seconds) is how long looking up the target
and connecting to it may take together.

- Neither half ends by itself in any time a person waits for. A name that
  answers nothing takes as long as the resolver decides, and an address that
  ignores the connection attempt takes the kernel's time, about two minutes
  on Linux. Until then the session holds a slot of `--max-sessions`, the
  browser's socket and a task, while the browser gave up long ago.
- A target on your own network answers in milliseconds, so the default only
  ends waits that were going nowhere. The browser is told the connection
  failed, and can retry.
- The same deadline limits the proxy's start-up reads of the RDP server's
  certificate authorities and of the HTTPS listener's certificate and key.

Raise it with the page's own deadline in mind. The WebSocket opens before
the proxy connects to the target, and from then on the page gives the
connection and the whole sign-in after it 30 seconds together. A deadline
near that leaves the sign-in no time, and one past it lets a connection
attempt run on after the page has given up and said it timed out, holding the
session's slot, the client's count under `--max-sessions-per-client` and a
connection slot for a page that is gone. The limit of 300 seconds is there
for the start-up reads, which a slow mount may need.

#### Lookups that outlive the session

The deadline ends the session's wait, and all of the work but the name
lookup. Looking up a name runs on a thread of its own, and stopping the wait
leaves that thread blocked until the resolver gives up by itself, which no
flag can shorten. So:

- The proxy counts connection attempts separately from sessions: one per
  session slot, at most 128, each held until the attempt really ends.
- The connections after the lookup keep the same deadline. Each gets what
  the lookup left of it, and one that has not answered by then ends the
  attempt without trying the next address. So an attempt outlives the
  session's wait only by what the resolver still owes.
- A browser that asks again while its old lookup is still blocked is closed
  like any other target it cannot reach, instead of taking another thread.
  So a resolver that stops answering cannot use up all 512 threads and stall
  the rest of the proxy. The log line names the exhausted pool.

### How long a session may last

`--max-session-duration` (default 0, no limit) is how long one session may
run, however busy it is.

- It is off unless you ask for it: hours at a desktop are what the proxy is
  for, and `--idle-timeout` already ends sessions nobody uses.
- What it catches is a session that is never idle and never used either,
  such as a tab left open at a login screen that the server keeps drawing,
  which holds a slot, two sockets and a task for as long as the tab is open.
  Use it where a session should not outlive the shift that opened it.
- The clock starts when the relay does, once the certificate policy is sent,
  and traffic does not push it out. The close line says `max duration` when
  this is what ended a session, and the browser can reconnect for a fresh
  one.

## What the browser is told

### What the browser is told of the dial

Before it sends the certificate policy, the proxy tells the browser what it
did to reach the target, as WebSocket text messages `STEP: <text>`, which the
page shows in its Logs. A session gets at most 16 of them, each at most 200
bytes, and they are limited by `--idle-timeout` like everything else sent
before the relay.

By default there is only one, and only when the connection succeeded:

```text
STEP: connected to 192.0.2.10:3389 in 4 ms
```

A failed connection sends none, and the browser only gets the close reason,
`target not allowed` or `target unavailable`. What the proxy met on the way,
a name that does not resolve, a port that refuses, an address that never
answers, is exactly what a port scan wants to know, so it stays in the log.

#### Showing every step: `--show-dial-steps`

`--show-dial-steps` (off by default) sends the browser every step, as the log
has it, as it happens:

```text
STEP: resolving "rdp.example"
STEP: "rdp.example" resolved to 2001:db8::10, 192.0.2.10 in 3 ms
STEP: connecting to [2001:db8::10]:3389
STEP: connect to [2001:db8::10]:3389 failed: Network is unreachable (os error 101)
STEP: connecting to 192.0.2.10:3389
STEP: connected to 192.0.2.10:3389 in 41 ms
```

Before a `target not allowed` or `target unavailable` close, it also sends
the reason the log has, such as
`STEP: tcp connect failed: Connection refused (os error 111)` or
`STEP: target not allowed: "rdp.example" resolves to 10.0.0.5, a non-public address that only --allow-cidr can allow`.
A target given as an address is not looked up, so its steps start at the
connection.

A name that no `--allow` rule names for its port is told less. A rule of
addresses for that port, an `--allow-cidr` or an `--allow` of an address such
as `--allow 127.0.0.1:3389`, lets any name on the port be looked up, since it
might resolve into the rule's network. Such a name is only said to have
resolved once every address it resolved to is allowed, and a refusal only
says that it matches no rule, in the same words whether it resolved outside
the rules or did not resolve at all:

```text
STEP: resolving "intranet.example"
STEP: target not allowed: "intranet.example:3389" matches no --allow or --allow-cidr rule
```

The log keeps the whole reason. So the flag tells whoever can open a session
neither what such a name resolves to nor whether it exists. Turn it on where
those people may learn what the allowlist's names resolve to and which of its
addresses answer; the allowlist still limits what can be asked. The start-up
line ends with `, sending the browser every dial step` when it is on.

### How a session ends

Everything the browser learns about why a session ended is in the WebSocket
close frame, since that is all a page gets: a code and a reason. There are
three codes, all of them registered ones (RFC 6455 section 7.4.1), so even a
page that knows nothing about this proxy shows the right thing:

| Code | Reason | What happened |
|---|---|---|
| 1000 | `browser side ended`, `server side ended`, `idle`, `max duration` | A session that ran and ended, with neither side failing. |
| 1008 | `page from an older build: reload`, `page from another build: reload`, `missing target`, `malformed target`, `target not allowed`, `unexpected message` | The proxy refused what the browser asked for. |
| 1011 | `target unavailable`, `target is not RDP`, `no root certificates`, `policy cannot be sent`, `server side failed` | The connection to the target failed, the target answered as something other than an RDP server, or the proxy has no policy it can send. |

#### What the codes mean

- `1000` is a session that ran and ended normally.
- `1008` is the browser's own fault: what it asked for, or what it sent,
  refused whatever the target has done by then. Most come before the proxy
  connects to the target; `unexpected message` comes after.
- `1011` means the proxy went to the target and the target is what went
  wrong, so reconnecting is worth trying. A session that was lost is never
  1000: a failed write to the target or read from it closes with
  `server side failed`, since a page told the session ended normally would
  report a clean end of a session that died. So does a target that closed
  before its first byte, such as a port forwarder whose backend is down.
- Two `1011` reasons are about the proxy's own policy, and no reconnect mends
  them:
  - `no root certificates`: the certificate check is on, no pin is given,
    and the proxy could load no certificate authority to send. Every session
    ends this way until the operator names one, which the proxy says at
    start-up, and the `error` line before the close says why.
  - `policy cannot be sent`: the policy is larger than it can carry, which
    stops the proxy at start-up. A running proxy only meets it if the
    system's bundle, read again for every session, has grown past the limits
    since, or if building the policy did not finish within `--idle-timeout`.

#### A target the browser asked for wrongly

`malformed target` is a target the certificate policy cannot carry as a
name, such as `127.1`, which the resolver would read as 127.0.0.1 and TLS
reads as no server name. It is refused before the proxy connects to
anything. So is a target longer than 259 bytes, the longest name the policy
carries with the longest port; since it is text the client wrote, the log
gives its length and never the text.

#### A page from another build

- `page from an older build: reload` is a page loaded before the proxy was
  last upgraded, such as a tab left open across an update. A page of this
  build puts a version marker on its WebSocket address, `policy=` and the
  version of the certificate policy it reads. A connection without the
  marker is closed after the upgrade and before the proxy connects to
  anything, in words the old page shows as they are. Otherwise the old page
  would read the policy as RDP and wait for bytes that never come.
- `page from another build: reload` is a page whose marker names another
  version than this proxy's, which the proxy cannot tell as older or newer.
- In both cases, reloading the page fixes it. A page newer than its proxy,
  from before the marker existed, is caught by the page itself, which names
  the policy it did not get.

#### Why the reasons say so little

The reasons are fixed strings. A refused port, a filtered one, a name that
does not resolve and a full pool of connection attempts are all one reason
with one code, and the log says which it was: a browser that could tell them
apart would have a scanner for every address the allowlist covers. Only
`--show-dial-steps` tells the browser which, in step messages before the
close. The same goes for a session that broke midway, where the direction
that noticed says what the target was doing.

#### Messages the proxy refuses, and the ones it reads

- `unexpected message` is a message the proxy cannot read, such as one over
  the size limit or one that is not a WebSocket message at all, wherever in
  the session it comes. It is also a message that is not RDP's: a first
  message that does not start the way a TPKT header does, or a second one
  sent before the target's first byte has passed.
- `target is not RDP` is a target whose first byte is not a TPKT's. Nothing
  of it reaches the page.
- Those two come from the first-bytes check in
  [always give the port](#always-give-the-port), with a `warn` line naming
  the session and the side, never the bytes.
- A text or ping message is none of these: the proxy ignores it and says so
  at `trace`. The exceptions are three texts of the page's own, each only
  once the target's first byte has passed, and none of them relayed or
  counted as activity:
  - `NOTE: `, a note on how the session before ended, logged at `info`, at
    most 4 a session and 300 bytes each;
  - `DEBUG: `, the page's debug lines, logged only with
    `--log-browser-debug`;
  - `PING: <n>`, which the proxy answers with `PONG: <n>`, in order with
    what it relays, so the page can time the path to the proxy and back.
- The only reason about TLS is `no root certificates`, and it is about the
  policy the proxy would send, not about a handshake, which the proxy does
  not see. A certificate the browser refuses ends the session from the
  browser's side, and the page says why (see
  [where a refusal shows](#where-a-refusal-shows)).

#### When the browser ends a session, or loses it

- A browser that sends a close frame itself gets the answer to its own
  closing handshake, and nothing more.
- A code only reaches the page if its socket still can. A page whose socket
  broke is left with the abnormal 1006 its browser makes up, whatever the
  proxy sent after it. The log says how it broke.
- A failed read from the browser, a reset under the read, a failed write to
  it, a message refused because what the proxy holds for the browser is at
  its limit, and a policy the browser did not take within `--idle-timeout`
  are all `browser side failed`, the one reason the proxy sends no code for.
- A browser whose stream simply ended, with no close frame, is
  `browser side ended, no close frame` in the close line, on the HTTPS
  listener too, with or without TLS's close_notify. A page that closes its
  socket sends a close frame, so this is a connection cut on the way.
- A browser that vanished without a word, such as a closed laptop lid or a
  dropped NAT mapping, sends nothing, and its session ends as `idle` once
  `--idle-timeout` has passed, unless a write to it fails first.
- A browser that sent a message the WebSocket layer could not read, one over
  the size limit, one that is not a WebSocket message, or a text that is not
  UTF-8, is sent its 1008. The proxy cannot read past that message, though,
  so it lets the connection go without waiting for the answer. Whatever is
  still unread then makes the end a reset, which can erase the close before
  the page reads it, so such a browser may see 1006 instead. The page itself
  sends no such message. One refused for its shape was read whole, and the
  closing handshake after it lets its 1008 reach the page.

## Browser features behind a gateway

### Use all screens behind a gateway

The page's **Use all screens** choice opens a second window, full screen on
the other screen, through the W3C Window Management API, and keeps the
session's tab on its own screen. On macOS the tab stays an ordinary window by
default, and elsewhere it goes full screen too. A switch in the settings
window's Display, **Full screen on both screens**, changes that for this
browser.

Chrome and Edge have the API. Firefox, Safari, phones and tablets do not, and
there Desktop size does not offer the choice at all, just as it does not with
only one screen.

Nothing in the proxy changes for it. The second window makes no request of
its own: the tab builds it from `about:blank`, draws into it, and forwards its
input over the tab's one WebSocket. The proxy checks `Origin` on `/ws` as for
any session.

#### When the page leaves the choice out

Where the page can tell beforehand that nothing the person does will make the
choice work, Desktop size leaves it out, as for a browser without the API,
and gives no reason. A saved connection that has it chosen still shows it,
switched off with the page's reason, and Connect refuses it. Where the person
can do something about it, the choice stays, switched off with its reason.

A gateway in front of the proxy can switch the choice off in the four ways
below.

#### A Permissions-Policy that disallows fullscreen or window management

Without `fullscreen`, `document.fullscreenEnabled` is false. Without
`window-management`, `screen.isExtended` is false, and so is
`document.featurePolicy.allowsFeature('window-management')`, which is what
the page reads; Chrome and Edge have it, though it is not a standard.

Either one takes the choice out of Desktop size, and a saved connection that
has it chosen shows `Use all screens (not allowed on this page)`. A gateway
that sends no Permissions-Policy leaves both at their default, `'self'`.

#### Framing the page

When the page is framed, as a portal that embeds it would, Desktop size
leaves the choice out, and a saved connection that has it chosen shows
`Use all screens (not in an embedded page)`.

When the tab goes full screen, it locks Esc with Keyboard Lock, so that a
short press of Esc reaches the remote desktop, and `keyboard.lock()` only
works in a top-level document. When the tab stays an ordinary window, the
only lock is the second window's, which is a top-level window even when the
page that opened it is framed, so there the refusal is the page's own
choice; a framed page in that mode has not been tried. Either way, the frame
would also need `allow="window-management; fullscreen"`.

#### A CSP sandbox without allow-popups

The page cannot see this before it tries: `window.open` returns nothing, and
the page shows its card again, saying it couldn't use all screens because the
browser blocked the second window.

When the tab stays an ordinary window, the default on macOS, the window is
opened in Connect's own click, so this shows before anything is full screen.
When the tab goes full screen too, the window is opened once the tab already
is, and the page leaves full screen as well.

#### Edge's enterprise policies

In Edge 123 and later, `DefaultWindowManagementSetting` at 2
(`BlockWindowManagement`) denies the permission to every site. The page
should then read the permission as `denied`, as when a user has blocked it,
and offer the choice switched off as
`Use all screens (blocked in site settings)`, though the user cannot reset
that under a policy. This has not been checked in Edge yet.

`WindowManagementAllowedForUrls` naming the page's origin grants the
permission without asking, so the first Connect goes straight to the
windows.

#### Cross-Origin-Opener-Policy does not get in the way

`Cross-Origin-Opener-Policy: same-origin` does not separate the tab from the
second window: an `about:blank` window takes its creator's origin and opener
policy, and joins its browsing context group. What it does cut off is a
second window that something has navigated to another origin, which then
gets no `window.opener`.

That helps. The tab never opens the window with `noopener`, since it builds
the window's document through the handle `window.open` returns, so the
window keeps `window.opener`, a reference to the tab. The page cancels drops
on the window, so a dropped link cannot navigate it to a page from elsewhere
that would then hold that reference, and COOP `same-origin` takes the
reference away from such a page as well.

#### A Content-Security-Policy does not get in the way

A Content-Security-Policy made for the page covers the second window too,
since an `about:blank` window takes a copy of its creator's policy. The
window adds nothing a policy has to allow: it has no script of its own, and
its elements are styled through CSSOM, which CSP does not check.

The page itself needs what the proxy's policy allows and no more, so no
`'unsafe-inline'` or `'unsafe-hashes'`. A browser enforces every policy a
response carries, so one a gateway adds can only narrow the proxy's, and one
that names the page's hashes itself has to follow every build of the page.

#### The permission belongs to an origin

The permission is granted to an origin, which is its scheme, host and port.
The same proxy reached at its HTTPS name and through an SSH tunnel at
`http://localhost` is two origins and asks twice, and a gateway that serves
the page under another name or port asks again.

### The clipboard

The page can share the clipboard with the remote desktop: text, images and
files, off by default and switched on per connection. Nothing in the proxy
changes for it:

- The clipboard travels inside the RDP session, on its clipboard channel,
  and so inside the browser's own TLS to the server, which crosses the proxy
  as records it cannot read, like the password and every keystroke.
- The only part of a session the proxy sees in clear is RDP's opening
  exchange. A server that does not choose TLS is refused, so no session
  carries its clipboard past the proxy in clear.
- The proxy does not parse what it carries, log it, or keep it longer than
  any other message. It knows nothing of channels, forwards each message as
  it arrives (at most 65,715 bytes from the browser and 32,768 from the
  server), and its log lines give sizes, never bytes. A test holds it to
  that.
- The WebSocket library under the proxy would be the exception, so the
  proxy limits what that library may log (see [logging](#logging)).

#### How the page reaches this computer's clipboard

Everything the page does with this computer's clipboard goes through
`navigator.clipboard` or the paste event, and `navigator.clipboard` only
exists in a secure context, which the page needs anyway.

- The paste keys (Cmd+V on a Mac, Ctrl+V elsewhere) carry this computer's
  text into the session through the paste event.
- A copy made in the session is written here under the key press or click
  that made it.
- Chrome can also sync the clipboard by itself while the page has the
  focus. A connection can choose this automatic mode in Chrome alone, and
  the page asks for the clipboard permission for it at Connect.

A gateway in front of the proxy can switch parts of this off in the two ways
below.

#### A Permissions-Policy

The proxy sends none, so Chrome's default for its `clipboard-read` and
`clipboard-write` features applies: allowed for the page and for frames of
its own origin, refused to frames of another. Both features are Chrome's
own, not part of the Clipboard API, and Chrome checks them at every call of
`navigator.clipboard`, rejecting a call they disallow with
`NotAllowedError`.

- `clipboard-read=()` turns automatic mode off. Chrome answers its
  permission as `denied`, so the page offers the option switched off, as
  blocked in the site's settings, though no setting of the user's can undo a
  gateway's policy.
- `clipboard-write=()` stops every write, in automatic mode and through the
  keys alike: nothing copied in the session reaches this computer, and the
  page reports each write as failed. The page cannot see this one before it
  tries.
- Neither affects pasting into the session, which goes through the paste
  event, and Chrome does not check these features for it.

#### Framing the page

Automatic mode is only offered in a top-level window; in a frame, the option
is off and says so. A frame of another origin than its parent also loses the
writes the keys make, unless the `<iframe>` passes them on with
`allow="clipboard-write"`.

## Logging

The proxy logs to standard error, at the level `RUST_LOG` sets (`info` by
default). The configuration guide's [logging](configuration.md#logging) section describes the
format and how to filter it.

```bash
# Protocol steps
$ > RUST_LOG=debug remo-proxy

# The size of every relayed message, with the libraries quiet
$ > RUST_LOG=remo_proxy=trace,warn remo-proxy
```

### What a line says about its client

- Every HTTP request and every session is logged with the client's address:
  the peer, or `client via proxy` where a `--trusted-proxy` forwarded for it.
- A request refused before the router names the peer alone, since its
  header was never read: a head too large, answered with `431`, at `info`,
  and one that does not parse, or does not arrive whole within 30 seconds,
  at `debug`.
- What the client wrote itself, a request's method and path, the Origin and
  Host a refusal names, and the target a session asks for, is quoted with
  its control characters escaped, so none of it can start a line of its own.
  At most 300 bytes of it go into a line, followed by its whole length.

```text
2026-11-06T19:31:01.117Z INFO  remo_proxy: http "GET" "/" -> 200 for 203.0.113.7 via 127.0.0.1:46476 in 1.2ms
```

### Libraries log at debug at most

Whatever `RUST_LOG` says, the libraries the proxy is built on log at `debug`
at most. A bare `RUST_LOG=trace` gives `trace` to the proxy's own modules
alone, and a setting for a library's module, such as
`tungstenite::protocol::frame=trace`, gets no further than `debug`.

That is because the proxy's own lines give sizes, never bytes, at every
level, but the WebSocket library under it does not. At `trace` it prints
every message in both directions with its whole content, and the WebSocket
mask protects nothing in a log. After RDP's opening exchange those messages
are encrypted, but the opening request itself is in clear, with
`Cookie: mstshash=<user>`: the user name the person typed, or after a
redirect the redirect's generated user, which is half of a one-time
credential.

The limit sits in front of the logger, rather than being a setting added to
`RUST_LOG`'s, because the longest matching setting wins: a
`tungstenite=debug` the proxy added would lose to a
`tungstenite::protocol::frame=trace` given by whoever runs it. And it covers
every library, not just the WebSocket one, since a library writes its
`trace` lines with no idea what passes through it.

The page writes its own lines to its Logs, and to the browser's developer
console only when the page's address carries `?log=<level>`.

## Options

This is every flag the proxy takes, as `remo-proxy --help` describes them:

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
