# Security policy

## Reporting a vulnerability

Please report a vulnerability privately, not in a public issue:

- through GitHub's private vulnerability reporting, the **Report a
  vulnerability** button under the repository's **Security** tab, or
- by email to patrik@redlin.se.

Say what you found, how to reproduce it, and what it lets an attacker do. You
will get an answer within a week. Once a fix is released, the report can be
made public, with credit to you if you want it.

## Supported versions

Only the latest release, and master, get security fixes.

## What is in scope

- **remo-proxy**: its checks before it relays anything (the target
  allowlist, the Origin check, RDP's first bytes, the limits and timeouts),
  and anything that lets a client reach what the allowlist does not allow.
- **remo-client**: its parsers of what the RDP server sends, and its check
  of the server's certificate (the pin, the CA policy, the handshake
  signature).
- Anything that lets a password, the clipboard or a session's content reach
  a log, a stored value or a party other than the browser and the RDP
  server.

remo-proxy signs in nobody by design: whoever reaches `/ws` can try a sign-in
to an allowed server. Running it on the internet without a gateway that signs
users in is not a vulnerability in remo; see the README's Security model.
