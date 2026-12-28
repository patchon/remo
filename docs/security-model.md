# Security model

This page explains how remo keeps your session private: what happens when
you connect, what is protected and what is not, and what the proxy is
trusted with.

To report a security problem, see the [security policy](../security.md).
The [architecture page](architecture.md) explains the reasons behind the
design.

## What happens when you connect

1. You open the proxy's address in your browser. The proxy sends back
   remo-client, which starts running in your tab.
2. You enter the remote computer details, such as `user@host`, and your
   password, and press Connect.
3. A web page may only talk to web servers, not straight to a remote
   desktop. So remo-client opens a lasting two-way connection, a
   WebSocket, to the proxy it came from, and asks it to reach that computer.
4. The proxy checks that the computer is on its list of ones it may reach,
   and connects to it. Since it is the proxy that connects, the address you
   typed counts from the proxy's side: if the proxy runs on the same
   computer as the remote desktop you want, you would type `127.0.0.1`.
5. Through that connection, remo-client and the remote computer set up
   their encryption and sign you in. The proxy passes everything along but
   has no key to it, so it cannot see your password, your screen or your
   typing.
6. From then on, everything you do on the remote computer goes through that
   WebSocket.

## Why the proxy cannot read your session

The encryption runs from remo-client in your tab all the way to the remote
computer. Everything in between, the proxy and anything in front of it, such
as [Cloudflare](https://cloudflare.com), a web server like [nginx](https://nginx.org/),
or a firewall that opens up web traffic to inspect it, such as a web application
firewall (WAF), passes your session along as scrambled data it has no key for.
Before remo-client trusts the remote computer, it checks the computer's
certificate, its proof of who it is, so it cannot be fooled into talking to
an impostor. How it checks is set on the proxy: against a certificate
authority, against a pinned key, or, for a test box, not at all (see
[choose how the browser checks the RDP server](install.md#choose-how-the-browser-checks-the-rdp-server)).
As a second safeguard, remo-client sends your password only
through a sign-in that is tied to that certificate. If someone in the middle
posed as the remote computer, your sign-in would name their certificate
instead of the real one, and the real computer would refuse it.

> [!IMPORTANT]
>
> - The proxy hands you remo-client, so whoever runs the proxy, or can change
>   what your browser downloads on its way to you, could hand you a different
>   one. This protects you from anyone reading along, **not from** someone
>   who can change what your browser is given.
>
> - Your user name is not hidden. RDP sends it before the encryption starts,
>   so the proxy, and anything in front of it that opens up web traffic, can
>   see it, along with which computer you connect to.

## What is protected

Everything after the RDP server's TLS handshake is protected: the password,
every key, the picture, the sound, the clipboard, and what you share from
this computer or print to it.

- In the browser, remo-client does the RDP server's X.224 negotiation and
  TLS handshake itself, over the WebSocket, so the TLS runs from the browser
  to the server, and no hop between them can read it: not the proxy, a
  reverse proxy, Cloudflare, or a TLS-inspecting middlebox.
- The password is only sent once CredSSP has succeeded, and CredSSP is bound
  to the server's key, so a hop that ends the TLS itself can neither complete
  a sign-in nor receive the password.
- A server that does not ask for CredSSP gets no password, and you sign in
  in its own sign-in window.

## How the server is checked

The certificate check in remo-client follows a policy the proxy sends it,
made from the proxy's flags: the system's trust store plus your own
certificate authorities, a pinned key, or, with `--insecure-server-tls`, only
that the server holds the key of the certificate it shows (see
[choose how the browser checks the RDP server](install.md#choose-how-the-browser-checks-the-rdp-server)).

- Letting the proxy choose adds no trust in it, since it serves the checking
  code anyway.
- Under the insecure policy, a hop that ends the TLS still cannot complete a
  sign-in, but it gets the NTLMv2 response, which it can try to crack
  offline. The proxy's log and remo-client's Logs say so for every such
  session.

## What is not protected

- Whoever can change what the browser receives can serve it different code,
  so the path remo-client takes to the browser must be trusted not to
  rewrite it. This protects against reading, not against an active attacker
  on that path.
- Before TLS starts, the X.224 Connection Request carries the user name in
  the clear, in the `mstshash` cookie RDP allows there
  ([MS-RDPBCGR 2.2.1.1](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/18a27ef9-6f9a-4501-b000-94b1fe3c2c10)),
  so every hop sees it.
- Traffic analysis is not covered either: the target in `/ws?target=`, and
  the timing and sizes of messages, stay visible.

## What the remote computer can reach on yours

The remote computer gets nothing of the computer in front of you unless you
share it, and any program there can use what you do share.

| What | Until you turn it on | What it then gives the remote computer |
|---|---|---|
| The clipboard | Nothing crosses | What you copy or paste, in the direction you chose |
| Camera and microphone | It gets no picture, and at most silence | Picture and sound while an application there uses them |
| Print to this computer | It has no printer | It can send you a PDF, which waits on a card |
| A folder | It sees no file of yours | It can read everything in that folder and the folders inside it |
| A USB device | It sees no device | That device, until you remove it |

- **A folder is read-only.** remo-client refuses every request to create,
  change, rename or delete, and has no code that writes to the folder: it
  asks the browser for reading alone. A path that points outside the folder,
  with `..` for example, is refused too.
- **A print opens or is saved only when you press a button**, since any
  program on the remote computer can print. remo-client drops one that does
  not begin and end as a PDF, and hands the rest to the browser as a PDF and
  nothing else. It does not check what is inside, so treat it as you would
  any file from that computer.
- **A folder and USB devices are for one session.** You pick them again each
  time. The camera, microphone and printer switches are remembered for each
  connection, and are off for a new one. A new connection takes the
  clipboard's settings from the one you used last.
- **Nothing that crosses is logged or stored.** Logs and Statistics have
  counts and sizes, never a picture, a sound, a document, or the name of a
  shared folder or a file in it.

- **One program is not a smaller sign-in.** A connection that opens one
  program signs in with the whole account, and the program can do what that
  account can. Which programs may be opened is for the remote computer's own
  list to say, and remo-client only asks. What the program is started with is
  stored in this browser in plain text and sent inside TLS, so it is no place
  for a password.
- **A server that asks for a Remote Desktop licence gets an ID of this
  browser's.** It is random, says nothing of you or the computer, and is the
  same for every server that asks, so two that compare lists can see that one
  browser visits both. A server that does not ask gets neither the ID nor the
  licences. The certificate check is what keeps an impostor from asking:
  under `--insecure-server-tls` one can, and gets the ID, your user name, and
  a stored licence if it asks for the product that licence is for.

## The proxy signs nobody in

Whoever reaches `/ws` gets a session to any allowed target, with the
credentials they type. Put the proxy behind a gateway that signs users in on
every path it serves, `/ws` included.

## Data from the server is untrusted

Every parser of network bytes returns errors on malformed input and carries
property tests, and the important ones are fuzzed. The workspace forbids
`unsafe` code outside a few argued blocks in test code and the native test
harness.

## What the proxy does

Besides relaying, the proxy is where the checks a browser cannot make itself
live.

### One program

The proxy has remo-client, its page, scripts and WebAssembly built into it,
and serves them compressed with brotli or gzip.

### It refuses by default

- It reaches only the servers you allow, checked after the name is resolved.
- It passes on neither side's first bytes unless they start like RDP.
- It checks which site remo-client came from (the Origin).
- It listens only on this computer unless told otherwise.

### Limits and timeouts

It has limits on sessions and connections, and timeouts for idle sessions
and for reaching the server. If you want them, it also has a limit for each
client, a cap on a session's whole length, and a WebSocket keepalive for
networks that drop quiet connections.

### It logs who and where, never what

It logs `client -> target` with byte counts, never what the session carries,
and only believes `X-Forwarded-For` from proxies you name.

### HTTPS of its own

It serves HTTPS itself when nothing in front of it handles TLS.

The [architecture page](architecture.md) explains why the browser needs
a proxy at all, and what it is therefore trusted with.
