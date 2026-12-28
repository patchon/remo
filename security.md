# Security policy

This page explains how to report a security problem in remo, which versions
receive security fixes, and what counts as a vulnerability.

## Reporting a vulnerability

Please don't report a vulnerability in a public issue. Report it privately
instead, in either of these ways:

- on GitHub, by opening the repository's **Security** tab and pressing
  **Report a vulnerability**, or
- by email, to patrik@redlin.se.

In your report, describe what you found, how to reproduce it, and what it
would let an attacker do. Every report is read and taken seriously. Once a
fix has been released, the report can be made public, with credit to you if
you want it.

## Supported versions

Security fixes go into the latest release and into `master`. Older releases
do not receive them.

## What counts as a vulnerability

### Getting past the proxy's checks

The proxy checks every connection before it relays anything:

- the list of servers it may reach,
- the page's origin,
- the first bytes of RDP in each direction, and
- its limits and timeouts.

Anything that gets past one of these checks, or that reaches a server the
list does not allow, is in scope.

### Fooling remo-client

Anything the RDP server sends that remo-client reads wrongly is in scope, and
so is any way around its check of the server's certificate, whether that
check uses a pin, a certificate authority or the handshake signature.

### Leaking what is private

Anything that lets a password, the clipboard, what is on the remote screen, a
print, or what you share from your computer end up in a log, in stored data,
or with anyone other than your browser and the RDP server is in scope. So is
any way for the RDP server to change a folder you share, to read outside it,
or to reach a device you have not shared.

## What is not a vulnerability

The proxy does not sign anyone in, by design: whoever can reach it can try to
sign in to a server it allows. Running it on the internet without a gateway
in front of it that signs users in is therefore not a vulnerability in remo.
The [security model](docs/security-model.md) explains why the
proxy is built this way.
