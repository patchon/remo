# Design: single sign-on, what is possible and what to build

Date: 2026-10-18
Status: draft, awaiting the maintainer's decisions
Scope: a feasibility study, no code. `remo-proxy` (what it would read from a
gateway, or build itself), the page (what it may pre-fill or hold), core (what an RDP
login without a typed password would need), the deployment (nginx in front of the
proxy). Nothing here is built until the decisions at the end are made.

## Why

The maintainer asked: single sign-on, through OAuth for example, if possible.

Today a browser session costs two sign-ins. nginx asks for its basic-auth credential
before it serves the page or `/ws`, and the page asks for the RDP user and password,
which it never stores (`static/index.html:622`, `placeholder="never saved"`;
`static/store.mjs`'s `serialiseConnections` builds entries from known keys alone). The
browser's password manager may fill the second (`autocomplete="current-password"`), which
is the only "single sign-on" the tree has now.

"Single sign-on" names two different things here, and they have very different answers:

1. **SSO to the page and the relay.** The user signs in once with an identity provider
   (IdP) over OAuth 2.0 / OpenID Connect and then reaches the page and `/ws`. This
   replaces nginx's basic auth. It is a solved problem with off-the-shelf parts.
2. **SSO into the RDP session.** No RDP password is typed at all. Whether this is
   possible depends on the RDP server first. The answer for GNOME Remote Desktop 51 is
   Kerberos, and only for a client that already holds a ticket, which the browser
   does not.

Between them sits a third option: an **identity-aware relay** that,
after the OIDC sign-in, hands the browser an RDP credential it holds for that identity.

### The answer in short

- SSO to the page and relay: **yes, at the gateway**, with oauth2-proxy (or Authelia,
  Pomerium, Cloudflare Access) in front of nginx's `auth_request`. The proxy needs no
  OIDC code; it can usefully learn to *read* the gateway's authenticated user from a
  trusted header for its log lines, an audit line per session and a pre-filled user name.
  Building OIDC into the proxy is possible but adds an HTTP client, a token parser, a
  cookie and a second TLS client configuration to a security-sensitive binary, for what
  a gateway already does.
- SSO into the session: **Kerberos inside CredSSP is the one path Windows, GNOME Remote Desktop and
  FreeRDP-based servers share** (xrdp has no CredSSP). GNOME Remote Desktop 51 accepts a Kerberos ticket
  for `TERMSRV/<host>` (a FreeIPA-style setup). In system mode it hands the mapped local
  user to the login as `preauthenticated-user`, which by every sign in the code is SSO
  into the desktop (GDM's side not yet read). Windows takes Kerberos
  too, and Entra ID (`PROTOCOL_RDSAAD`) besides. Core speaks NTLM only today. The ticket
  is the OS's, and the browser has no access to one, so in the browser Kerberos would
  still need the password typed.
- The identity-aware relay works, but it turns the gateway's cookie into the key to an
  RDP account. For GNOME Remote Desktop in system mode the credential it would hold is GNOME Remote Desktop's own shared
  system credential, not an OS account, which makes it a much smaller step than it looks;
  the person still types their OS password at the GDM login screen inside the session.

The recommendation (section 4) is OIDC at the gateway now, the proxy learning to name the
signed-in user next, and Kerberos in a native client as the one route to real SSO into a
GNOME Remote Desktop desktop, a phase dropped with that client on 2026-10-18. The browser gets no RDP SSO
from any of them.

## The setting today

Evidence for what the design must keep. **source** throughout, the last item also
**measured**.

- **The proxy sits behind a gateway** that terminates TLS and authenticates users
  (CLAUDE.md, "Proxy deployment model"), and binds loopback because "anything that
  reaches the listen port skips the auth gateway" (`docs/architecture.md`).
- **Forwarded headers count only from `--trusted-proxy`, and only for the log**
  (`remo-proxy/src/forwarded.rs:11-13`): "No check is skipped because of it".
- **The Origin check exists because of the gateway's credential** (`origin.rs:1-9`):
  the browser attaches "whatever authenticates the victim to the gateway in front of
  the relay (cookies unless the gateway set `SameSite` *and* the browser enforces it,
  HTTP auth, ...)" to any page's WebSocket.
- **The page sets no cookies** (`static/store.mjs:5-6`: "none of this is the server's
  business") and stores no password and no clipboard content.
- **The proxy cannot read a session** (D1 of `docs/design/2026-10-09-browser-tls.md`):
  the browser does X.224, TLS and CredSSP, and CredSSP binds the login to the key the
  browser verified. A design that has the proxy log in for the user undoes D1.
- **The RDP user name crosses before TLS**, in the Connection Request's `Cookie:
  mstshash=<user>` (MS-RDPBCGR 2.2.1.1; `x224.rs:90`).
- **The proxy builds no TLS client configuration**: `mod one_verifier`
  (`remo-proxy/src/tests.rs:1320-1333`) fails if its sources name `ClientConfig`,
  `ServerCertVerifier`, `client::danger` or `with_custom_certificate_verifier`.
- **Core speaks TLS and CredSSP with NTLM only**: `REQUESTED_PROTOCOLS` is
  `PROTOCOL_SSL | PROTOCOL_HYBRID` (`x224.rs:43`), and RDSTLS is not implemented
  (`protocol/redirection.rs:14-17`).
- **GNOME Remote Desktop in system mode** (`docs/test-server.md`, "Credentials"): the first login uses the
  system credential from `grdctl --system rdp set-credentials`, which "is GNOME Remote Desktop's own and
  not an OS account ... It only reaches the login screen". A Server Redirection then
  hands the client to the per-user daemon with a one-time user name and password.

That last point shapes section 3. On the deployment this tree serves, the RDP password
the page asks for is one shared secret in front of GDM. The person's real authentication
is GDM's, inside the session, and with NTLM no RDP mechanism reaches it. GNOME Remote Desktop 51's
Kerberos login is the exception (section 2).

## 1. SSO to the page and the relay

### 1a. At the gateway

The deployment model already assumes a gateway; this replaces its basic auth with an
OIDC sign-in. Four candidates:

- **oauth2-proxy** (CNCF sandbox project): an OIDC relying party that answers nginx's
  `auth_request` subrequest with 202 or 401 and can set `X-Auth-Request-User`,
  `X-Auth-Request-Email` and `X-Auth-Request-Preferred-Username` on the answer
  (`--set-xauthrequest`). One Go binary, one cookie.
- **Authelia**: an authentication server with its own user store or LDAP and an OIDC
  provider, also used through `auth_request`; it sets `Remote-User`, `Remote-Groups`,
  `Remote-Email`.
- **Pomerium**: an identity-aware reverse proxy in its own right (it replaces nginx's
  role); passes a signed `X-Pomerium-Jwt-Assertion`.
- **Cloudflare Access**: the same at Cloudflare's edge, with a signed
  `Cf-Access-Jwt-Assertion` header the origin should verify.

#### A configuration sketch, nginx and oauth2-proxy

oauth2-proxy runs on loopback as the IdP's relying party, with `--reverse-proxy`,
`--trusted-proxy-ip=127.0.0.1/32` (unset, it trusts every source), `--set-xauthrequest`,
`--cookie-samesite=lax` (the default is unset; `--cookie-secure` and `--cookie-httponly`
are on by default), a `--cookie-secret` of 32 random bytes, and `--email-domain` or
`--allowed-group` for who may come in. nginx asks it about every request, the WebSocket
upgrade included, and passes the user to the proxy:

```nginx
server {
    listen 443 ssl;
    server_name rdp.example.org;
    # ssl_certificate ... as today

    location /oauth2/ {
        proxy_pass       http://127.0.0.1:4180;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto $scheme;
    }
    location = /oauth2/auth {
        internal;
        proxy_pass       http://127.0.0.1:4180;
        proxy_set_header Host $host;
        proxy_set_header Content-Length "";
        proxy_pass_request_body off;
    }

    location / {
        auth_request /oauth2/auth;
        error_page 401 =302 /oauth2/start?rd=$scheme://$host$request_uri;
        auth_request_set $rdp_user $upstream_http_x_auth_request_preferred_username;

        proxy_pass http://127.0.0.1:8081;
        proxy_set_header Host            $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        # Overwrites whatever the client sent under this name: the one
        # line that makes the header worth believing.
        proxy_set_header X-Remote-User   $rdp_user;
    }

    location = /ws {
        auth_request /oauth2/auth;
        auth_request_set $rdp_user $upstream_http_x_auth_request_preferred_username;

        proxy_pass http://127.0.0.1:8081;
        proxy_http_version 1.1;
        proxy_set_header Upgrade         $http_upgrade;
        proxy_set_header Connection      "upgrade";
        proxy_set_header Host            $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Remote-User   $rdp_user;
        proxy_read_timeout 1h;
    }
}
```

and the proxy runs as today, `remo-proxy --listen 127.0.0.1:8081 --trusted-proxy
127.0.0.1 --allow rdp-host:3389 --server-pin ...`.

What this gives, with no change to the proxy: one IdP sign-in for the page and every
`/ws` upgrade, with MFA, conditional access and lockout the IdP's. `auth_request` is a
subrequest per HTTP request and a WebSocket is one request (RFC 6455 4.1), so a session
already relaying outlives its sign-in, bounded by `--max-session-duration`. **inferred**

What it changes about the threat model:

- The gateway's credential is now a cookie, not a basic-auth header. That is the case
  `origin.rs` was written for: the Origin check stays mandatory, and `SameSite=Lax` is
  the second layer, not the first. A sibling host under the same registrable domain is
  "same-site" and gets the cookie (RFC 6265bis's definition of site), so `SameSite` alone
  does not stop a page on `other.example.org`; the Origin check does. **inferred**
- The cookie is `HttpOnly`, so the page's script cannot read it, and the page still sets
  none of its own. The `store.mjs` rule stands: the gateway's cookie is the gateway's.
- A stolen gateway cookie reaches the page and the relay, as a stolen basic-auth header
  does today, but it expires and can be revoked at the IdP.

#### What the proxy should add to make it first-class

Small, testable, and each optional:

1. **`--user-header <NAME>`**: the header the gateway writes the authenticated user in.
   Read under the same rule as `X-Forwarded-For`: only from a `--trusted-proxy` peer,
   ignored (with one `debug` line) from any other. A pure function beside `client_addr`
   in `forwarded.rs`, tested the same way: absent, empty, from an untrusted peer,
   from a trusted one, repeated headers (refuse, do not pick one), non-UTF-8 and
   over-long values (refuse; it is a request header and untrusted until the peer check
   passes, and still bounded after).
2. **The session's log lines name the user.** `session opened: <client> as <user> ->
   <target>` and the matching `session closed` line, so the log answers "who" and not
   only "from where". The OIDC user is an identity, not a secret, so it may be logged;
   the RDP user name typed into the page is still never logged by the proxy, which does
   not read it (it crosses in the Connection Request's cookie only, and the proxy does
   not parse past `03 00`).
3. **An audit line per session**, at `info`: user, client, target, start, end, reason,
   bytes each way. Today's `session closed` line (`lib.rs:2001`) has everything but the
   user; this is item 2 rather than a new line.
4. **Pre-filling the user name.** A `GET /whoami` that answers `{"user": "<name>"}` from
   the trusted header (404 without one), which the page reads at load and puts in the
   User field only when the chosen connection has none. The page must treat the answer
   as a suggestion: the IdP's `preferred_username` need not be the RDP account's name,
   and for GNOME Remote Desktop in system mode the RDP user is the shared system user, not the person.
   A per-connection switch ("use my sign-in name") is cleaner than guessing. Value for
   GNOME Remote Desktop in system mode: none; for a Windows host whose accounts match the IdP's: a little.
5. **Per-user allowlists.** `--allow-for <user>=<host:port>`, or a rules file, so the
   relay dials a target only for the users named for it. This is the one item that
   changes the proxy's rule "No check is skipped because of it": the header would then
   *grant* access, so a forged header is an allowlist bypass. It is safe exactly when the
   proxy is reachable only through the gateway and the gateway overwrites the header
   (`proxy_set_header`, as above). The proxy cannot check either. A stronger form reads
   a signed assertion instead of a bare name (`Cf-Access-Jwt-Assertion`,
   `X-Pomerium-Jwt-Assertion`, or oauth2-proxy's `--pass-access-token`) and verifies it,
   which brings in the JWT parser of 1b. Open decision 3.

None of these needs a cookie, a token or an outbound connection in the proxy.

### 1b. Built into `remo-proxy`

What it would take for the proxy to be the OIDC relying party itself, with no gateway.

**The flow.** OIDC authorization code flow with PKCE (OpenID Connect Core 1.0 section 3.1;
RFC 6749 4.1; RFC 7636 with `S256`; RFC 9700 2.1.1, under which "Public clients MUST use
PKCE" and PKCE is RECOMMENDED for confidential clients such as the proxy would be):

1. A request without a session goes to `GET /login`, which creates `state`, `nonce` and a
   PKCE verifier, keeps them in a short-lived, signed, `HttpOnly`, `Secure`,
   `SameSite=Lax` cookie (Lax, since the IdP's redirect back is a cross-site top-level
   GET), and redirects to the IdP's `authorization_endpoint`.
2. `GET /callback?code&state` checks `state` against the cookie (login CSRF, RFC 9700
   4.7), then posts the code and the verifier to the `token_endpoint` from the proxy
   (a back-channel HTTPS request: new for the proxy), with the client secret or a
   `private_key_jwt` assertion.
3. The ID token is validated (OIDC Core 3.1.3.7): signature against the IdP's JWKS, an
   algorithm allowlist (RS256, ES256; never `none`, never HS256 with a public key as the
   secret), `iss` equal to the configured issuer, `aud` containing the client id,
   `azp` when there are several audiences, `exp` and `iat` with a small skew, `nonce`
   equal to the cookie's.
4. The proxy issues its own session cookie, `__Host-remo-session` (`Secure`,
   `HttpOnly`, `Path=/`, `SameSite=Lax`), and from then on checks it on every request,
   the `/ws` upgrade included. The Origin check stays.
5. `POST /logout` (Origin-checked) drops the session, then redirects to the IdP's
   `end_session_endpoint` (OpenID Connect RP-Initiated Logout 1.0) if it has one.

**Discovery and keys.** `/.well-known/openid-configuration` (OpenID Connect Discovery
1.0) read at start-up and the JWKS fetched then and again when a token names an unknown
`kid` (rate-limited, so a stream of bogus `kid`s cannot make the proxy hammer the IdP).
Both are reads of untrusted JSON from the network, so both are parsers under this tree's
rules: bounded, no panics, proptests.

**Sessions.** Either a server-side table (an opaque random id in the cookie; a restart
signs everyone out; one more bounded structure with an expiry sweep), or an encrypted
cookie (no table; needs a key on disk and a rotation story; revocation only by expiry).
The table is simpler to reason about and fits a single-instance proxy.

**Refresh.** Not needed. The proxy needs the identity once, at sign-in; it calls no API
with the access token. A fixed session lifetime (say 8 h) with re-authentication at the
IdP (silent if the IdP session lives) is simpler and keeps refresh tokens, the most
valuable token in the flow, off the proxy's host entirely.

**What changes in the rules.**

- The proxy sets cookies. The page's "no cookies" rule (`store.mjs`) is about what the
  *page* remembers and can stay, but CLAUDE.md's "No cookies." under "Browser page" has
  to say "the page sets none; the proxy's sign-in sets one `HttpOnly` session cookie and
  one short-lived login cookie".
- The proxy makes outbound HTTPS. The `one_verifier` guard forbids `ClientConfig` in the
  proxy, and "Neither binary ... builds a rustls *client* configuration" is a stated
  rule. The IdP client would have to be built by `remo-tls` (a new `native` entry
  such as an HTTPS client over the system roots, aws-lc-rs) and the rule reworded to
  say the one verifier is for RDP servers and IdP connections alike, or the rule gains
  an exception. Either is a CLAUDE.md change before code.
- New dependencies must keep the provider rules: aws-lc-rs natively, ring only in
  `remo-tls`'s `web`, no OpenSSL, and `tests/one_provider.rs` fails if another crate
  names ring. That rules out any crate that pulls ring natively (see the crates below).

**Candidate crates.** Versions and features as read from crates.io and docs.rs on
2026-10-18 (see "Sources"). **source**

- `openidconnect` 4.0.1 (23 normal dependencies): the full relying party (discovery,
  JWKS, ID token validation, nonce, PKCE). Its signature checks are RustCrypto (`rsa`
  0.9, `p256`, `p384`, `ed25519-dalek`, `hmac`, `sha2`), always on. It takes a
  user-defined HTTP client (`AsyncHttpClient`), so it can run over a client built on
  `remo-tls`.
  - Its default features (`reqwest` with `rustls-tls`) must be off: reqwest 0.12's
    `rustls-tls` resolves to `__rustls-ring`, which would put ring in the proxy and
    fail `one_provider.rs`.
  - `rsa` 0.9 is the crate with the Marvin timing advisory (RUSTSEC-2023-0071). It
    matters less for verifying signatures than for decrypting, but it would need
    stating. **inferred**
- `oauth2` 5.0.0 (14 dependencies): the OAuth 2.0 half, which `openidconnect` builds
  on. Its defaults are reqwest with rustls, with the same ring caveat. Used alone, it
  leaves ID token validation to us, the part that must not be hand-rolled.
- `jsonwebtoken` 11.1.0 (17 dependencies, most optional): JWT signature and claims
  checking only, with an `aws_lc_rs` feature and no ring. It is the fit for
  verifying a gateway's signed assertion (phase 2 below) inside this tree's provider
  rules.

Whatever is picked, the cryptography is the crate's: CLAUDE.md's "Do not hand-roll
cryptographic primitives" applies to JWT signatures as it does to NTLM.

**Attack surface added.** Three new routes (`/login`, `/callback`, `/logout`) and a
`/whoami`; a JSON and JWT parser of IdP and attacker input; an outbound HTTPS client and
its trust store; a cookie with its own crypto or table; redirect handling (an open
redirect through a `return_to` parameter is the classic mistake: allow only same-origin
paths); clock dependence for `exp`; key rotation; two new secrets on disk (client secret,
cookie key). The proxy today has none of these. Each is a finding waiting to happen in a
binary whose current audit (`docs/audit/2026-10-17-inventory-proxy-tls.md`) has no High.

**Tests it would need.** Against a fixture IdP in-process (discovery, JWKS, token
endpoint, served over `remo-tls`'s `testing` server): every ID token check refused one
at a time (wrong `iss`, `aud`, `azp`, expired, future `iat`, wrong `nonce`, `alg: none`,
HS256 with the public key, unknown `kid`, a JWKS key of the wrong type); `state`
mismatch; replayed code; PKCE verifier missing; cookie tampered, expired, from another
key; `/ws` without a session refused before the dial; logout invalidates; proptests on
every JSON and JWT parser; the provider guard extended to the new crates; a `paused
clock` test for expiry under the loopback rule in CLAUDE.md.

### 1a against 1b

| | 1a: gateway (+ trusted header) | 1b: built in |
|---|---|---|
| New code in the proxy | a header reader, a log field, maybe `/whoami` | an OIDC relying party, sessions, an HTTPS client |
| New dependencies | none | `openidconnect` or `oauth2` + a JWT crate, an HTTP client |
| Secrets on the proxy host | none new | client secret, cookie key |
| Rule changes | none for 1-4; item 5 changes "no check skipped" | cookies, the one-verifier rule, provider guard |
| MFA, groups, lockout | the IdP's, through a mature RP | the IdP's, through our RP |
| Audit burden | small | large, and permanent |
| Works without nginx | no | yes |
| Trust in a header | yes, from `--trusted-proxy` only | no |

1b's one real advantage is running with no gateway, which the deployment model says the
proxy is not meant to do anyway. 1a gets the same sign-in through software whose only job
is this, and leaves the proxy a pipe after its checks.

## 2. SSO into the RDP session

What it would take for the person not to type an RDP password at all, per server family.

### Windows with Microsoft Entra ID (`PROTOCOL_RDSAAD`)

MS-RDPBCGR 2.2.1.1.1 defines, among `requestedProtocols`, `PROTOCOL_RDSTLS` (0x4,
"RDSTLS protocol (section 5.4.5.3)") and `PROTOCOL_RDSAAD` (0x10, "RDS-AAD-Auth Security
(section 5.4.5.4)"). **source**

**RDSTLS (2.2.17) is not SSO.** It is "primarily used in the context of server
redirection scenarios" (5.4.5.3). Its Authentication Request carries the redirection
GUID, user, domain and an encrypted password, each of which "SHOULD be acquired from"
the Server Redirection PDU (2.2.17.2). It is the transport for a credential the server
already issued. GNOME Remote Desktop's handover daemon turns it on (`FreeRDP_RdstlsSecurity`,
`grd-session-rdp.c:1663`). Core would need it only if GNOME Remote Desktop ever stops sending the
password in clear inside TLS. **source**

**RDSAAD** authenticates "a user to an Azure AD-joined device or to a Hybrid Azure
AD-joined device" (5.4.5.4). The sequence is in MS-RDPBCGR's connection sequence and in
4.11.4. **source**

The client makes an RSA 2048-bit proof-of-possession key, gets an "RDP Access Token"
from Entra by an ordinary RFC 6749 4.1 authorization-code grant (scope
`ms-device-service://termsrv.wvd.microsoft.com/name/<host_name>/user_impersonation`; the
request carries `req_cnf`, the key's RFC 7638 thumbprint; the answer is
`"token_type":"pop"`), and fetches an AAD nonce (`grant_type=srv_challenge`). After TLS
the server sends a Server Nonce PDU (2.2.18.1); the client answers
`{"rdp_assertion": ...}` (2.2.18.2), an RS256 JWS over `ts`, `at` (the token), `u`,
`nonce`, `cnf` (the public key) and `client_claims` (the AAD nonce), field list from
FreeRDP's `aad.c`; the server answers an Authentication Result PDU (2.2.18.3), S_OK or
not.

A third party can: FreeRDP does. **source** Its default client id is
`a85cf173-4192-42f8-81fa-777a763e6e2c` with redirect
`https://login.microsoftonline.com/<tenant>/oauth2/nativeclient`, and the user pastes the
redirect URL into its CLI or signs in in its SDL client's webview; the spec's example
uses `81ec77fa-8ec7-4901-bf69-f1130545991d`. Who owns either id was not confirmed, and a
third-party client using a Microsoft first-party id is the thing to settle first (open
decision 8). Microsoft's conditions (Entra VM sign-in page): the client device need not
be joined; "The name must match the hostname of the remote device in Microsoft Entra
ID", so no IP address; the user needs the Virtual Machine User Login role; no guest
accounts; Conditional Access applies to "Microsoft Remote Desktop" (`a4a365df-...`); the
remote lock screen cannot be unlocked with the token. IronRDP defines the two flag
constants and implements neither protocol.

For this tree it would mean an OAuth flow in the page, a PoP key and RS256 signer (ring,
in the browser), the RDSAAD PDUs and a JSON parser in core, a third requested protocol,
and an Entra-joined Windows host to test against, which the maintainer does not run. In
the browser it is the one RDP SSO that could work, since the token comes from an HTTPS
sign-in rather than the OS; it is also large, Windows-only and hostage to a client id.
**inferred**

### Kerberos inside CredSSP (Active Directory, FreeIPA, and GNOME Remote Desktop 51)

CredSSP's inner exchange is SPNEGO (RFC 4178), which can carry Kerberos (RFC 4121)
instead of NTLM. A client with a TGT from the OS login gets a `TERMSRV/<host>` service
ticket, and no password is typed.

On a machine enrolled in the realm, a client takes the ticket through the platform's
GSS-API (SSPI on Windows, MIT or Heimdal on Linux and macOS) over FFI, or from a
pure-Rust Kerberos implementation (Devolutions' `sspi`, not evaluated here). Core's NLA
is NTLM only today (`protocol/nla/`). CredSSP would need the SPNEGO negotiation and the
Kerberos mechanism added beside NTLM. CredSSP's public-key binding then rides on the
Kerberos session key instead of NTLM's, so the TLS check is untouched. **inferred**

The browser cannot: a page has no access to the OS's Kerberos tickets. HTTP Negotiate
(RFC 4559) would give the *gateway* a ticket for `HTTP/<gateway>`, not one for
`TERMSRV/<host>`; getting the latter needs constrained delegation (S4U2Proxy) on the
gateway's account, and then the gateway holds a credential for the user's RDP session
and must hand a ticket and its session key to the browser, which is section 3's problem
in a harder form. A Kerberos client compiled to wasm32 is possible in principle and out
of proportion here. **inferred**

Remote Credential Guard (MS-RDPEAR) does not remove the password prompt; it keeps the
client's Kerberos credentials on the client and has the server call back over a virtual
channel for each use, so the credential never lands on the server. It presupposes
Kerberos already working on the client. **source** (MS-RDPEAR overview)

### GNOME Remote Desktop

This section corrects the expectation this study began with, "nothing beyond a password". GNOME Remote Desktop 51
has **Kerberos**, in system mode as well. The evidence is read from GNOME Remote Desktop master
[`19a3efc`](https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/commit/19a3efcf4557e61ba80b31d1ec05857634ec486c) (2026-10-17, past the 51.0 tag). **source**

- `GRD_RDP_AUTH_METHOD_CREDENTIALS` and `GRD_RDP_AUTH_METHOD_KERBEROS`
  (`src/grd-enums.h:52`): credentials go to FreeRDP as an NTLM SAM file, Kerberos as a
  keytab (`FreeRDP_KerberosKeytab`, `grd-session-rdp.c:1608-1623`); NLA always on
  (`:1657`).
- NEWS: 50.beta "Add Kerberos authentication support to single user runtime modes
  [!369]"; 51.rc "Add support for Kerberos multi user remote login [!411, !414, !418]".
- `docs/kerberos.md` is written for FreeIPA: a `TERMSRV/<hostname>` service principal,
  its keytab, `grdctl --system rdp set-kerberos-keytab <keytab>`.
- System mode maps the principal to a local passwd entry, refusing root
  (`populate_pre_authenticated_user`, `grd-session-rdp.c:1118-1149`), and the daemon
  passes the name on to the login side as `preauthenticated-user`
  (`grd-daemon-system.c:619-727`). Headless and screen-share modes require the principal
  to be the user running GNOME Remote Desktop (`:1210-1222`). The handover daemon also enables RDSTLS
  (`:1663`).
- The NTLM path stays as `docs/test-server.md` describes: the shared system credential,
  then the one-time credential in clear inside TLS with `LB_PASSWORD_IS_PK_ENCRYPTED` set
  but not acted on by this client. **measured**

How GDM uses `preauthenticated-user` was not read. The name and the code around it say
that GDM's greeter logs the mapped user in without a password, which would make a
Kerberos login to GNOME Remote Desktop in system mode SSO all the way into the desktop. **inferred**;
confirming it against GDM's source or on a FreeIPA-enrolled test box is step 0 of any
phase that relies on it.

The FreeRDP server library GNOME Remote Desktop builds on (master [`e837418`](https://github.com/FreeRDP/FreeRDP/commit/e837418ca15a43104d1505cd7f0470f56cb55ae8), 2026-10-17) does RDSTLS
(`connection.c:1504`, `peer.c:823`) and Kerberos (`credssp_auth_setup_server` with
`KerberosKeytab`) server side. It does not do RDSAAD, which `aad.c` implements for the
client only. A server-side RDSTLS state-machine flaw that skipped the credential check
was fixed in FreeRDP 3.30.0 (Red Hat lists it as CVE-2026-73241). Using RDSTLS against
GNOME Remote Desktop needs a FreeRDP with that fix. **source**

So for this tree's server, in the browser: the page cannot reach the OS's ticket.
Kerberos would replace NTLM but not the password, since the page would have to get a TGT
itself, through a KDC proxy (MS-KKDCP) and with the password typed. A test bed for any
Kerberos login is a FreeIPA realm, which the test setup does not have today.

### xrdp and FreeRDP-based servers

**xrdp.** It has no NLA. Issue #256, "Feature Request for NLA support", is still open,
and `xrdp.ini` offers only `tls`, `rdp` or `negotiate` as its security layer.
Authentication is PAM, at xrdp's own login dialog or from the Client Info PDU's
credentials. No Kerberos SSO was found. **source** Since there is no CredSSP, none of the
options above applies. A PAM module could accept something other than a password, but
the RDP client would still send it as the Client Info PDU's password field.

**Other FreeRDP-based servers.** They get what the FreeRDP server library offers, as
above: NTLM, Kerberos and RDSTLS, and no RDSAAD.

### RD Gateway (MS-TSGU)

An RD Gateway is "a mechanism to transport" RDP over HTTPS (MS-TSGU), as RPC over HTTP
(MS-RPCH) or as an HTTP transport. FreeRDP's `libfreerdp/core/gateway/rdg.c` shows the
HTTP transport upgrading to a WebSocket, with extended authentication types of smart
card, PAA ("pluggable authentication", a cookie), SSPI NTLM and bearer token
(`HTTP_TUNNEL_PACKET_FIELD_PAA_COOKIE`). The MS-TSGU HTTP-transport page itself was not
read. **source** It is Windows' answer to "reach the host through one authenticated
HTTPS endpoint", which is the role `remo-proxy` plus nginx plays here. Speaking
MS-TSGU would let the browser reach hosts behind a customer's existing RD Gateway, a
different product goal from SSO; the gateway's own authentication would still need a
credential the browser can present. Not proposed. **inferred**

## 3. The middle ground: an identity-aware relay

After the OIDC sign-in, the relay holds an RDP credential for that identity and hands it
to the page, which logs in without asking.

### How it would have to work, given D1

The relay cannot log in on the person's behalf: the browser does the server's TLS and
CredSSP (D1), and the relay sees only TLS records. So the credential has to reach the
browser, over the authenticated HTTPS session, and the page has to give it to `connect()`
as if typed:

1. The gateway (1a) or the proxy (1b) has authenticated the person; the proxy knows the
   OIDC subject (the `sub` claim, stable per IdP, unlike a name or email).
2. The page asks `GET /credential?target=<host:port>`; the proxy, after the same Origin
   check as `/ws` and the same allowlist, answers `{domain, user, password}` for that
   subject and target from its store.
3. The page passes them to `connect()` and drops them when it returns.

### What it costs

- **The gateway's cookie now unlocks an RDP account.** Today a stolen gateway cookie
  reaches the page; with this it reaches a desktop. The IdP's MFA and conditional access
  now protect the RDP account too, which is better than a password alone, and the
  account is exactly as strong as the cookie and the gateway.
- **A new HTTP endpoint answering with a secret.** It needs the Origin check, `no-store`,
  no CORS, and the same refusal of untrusted peers as `/ws`. An XSS on the page origin now
  reads RDP passwords, where today it reads only what the person types afterwards.
- **The store.** An encrypted file keyed by OIDC subject and target, its key outside the
  file (a systemd credential, or the OS keyring); the proxy reads it at request time so a
  rotation needs no restart. Every value is a secret under the rules the clipboard has:
  never logged, `Debug` printing lengths only, zeroized on drop (`zeroize` is already in
  core's dependency list). Who writes it is a design of its own (an admin CLI; never a
  web form on the proxy).
- **Rotation.** A changed password on the host must change the store in the same step
  (for GNOME Remote Desktop, `grdctl` and the store together), or the login fails where nobody can fix it.
- **In the page.** The credential lives in memory only, for the duration of `connect()`'s
  call, the way the typed password does now; never in `localStorage`, never in the
  connection entry, never in the debug overlay or the status line, never in a console
  line at any `?log=`. It crosses into the wasm as the `password` key (`options.rs:387`)
  and `Credentials` has no `Debug` and is wiped on drop.
- **In the logs.** That a credential was handed out (subject, target), never what.

### Against GNOME Remote Desktop's one-time credentials

GNOME Remote Desktop already does a form of this for the second half of a system-mode login: the system
daemon, after the first login, mints a one-time user and password for the per-user
daemon and hands them to the client inside TLS (MS-RDPBCGR 2.2.13.1). They are good for
one reconnect. The identity-aware relay would hold the *first* half, which in system mode
is GNOME Remote Desktop's shared system credential: one secret for everyone, not an OS account, that only
reaches the GDM greeter (`docs/test-server.md`, "Credentials").

That makes the relay much less alarming for this deployment than for a Windows host: the
relay would hold one shared gate secret, which the gateway already guards in practice,
and the person still authenticates to the OS at GDM. It removes one prompt of two. It
does not give SSO into the desktop; GDM's password is still typed, inside the session.
Only GNOME Remote Desktop's Kerberos login (section 2) removes that second prompt, and only for a client
holding a ticket.

For a Windows host or a GNOME Remote Desktop in user mode, the stored credential is the person's own
account password, and the relay becomes a password vault reachable by a browser cookie.
That is a much larger thing to run, and the IdP's sign-in protects it only as far as the
cookie and the endpoint do.

## 4. Recommendation

In phases, most value for least new attack surface first. Each phase is useful alone.

**Phase 0: OIDC at the gateway, no code.** Replace nginx's basic auth with oauth2-proxy
(or Authelia, if the maintainer wants a local user store), as in the sketch. Document it
in `remo-proxy/readme.md`'s deployment section, including that the Origin check stays
and why. One sign-in for the page and `/ws`, MFA from the IdP. Proxy unchanged.

**Phase 1: the proxy reads the gateway's user.** `--user-header`, trusted only from
`--trusted-proxy` peers, a pure function with its tests; the user on `session opened` and
`session closed`. Smallest change that makes the logs say *who*. Optionally `/whoami`
and the page's per-connection "use my sign-in name" switch.

**Phase 2, if wanted: per-user allowlists.** Only with the decision that a header may
grant access (open decision 3), preferably over a verified signed assertion rather than a
bare name.

**Phase 3, only for GNOME Remote Desktop in system mode, if wanted: the relay holds the system
credential.** Section 3's design, scoped to one shared secret per target, so the page asks
for nothing and the person meets GDM's prompt only. Before any code: the threat model
written into CLAUDE.md (a gateway cookie reaches the greeter), the store's format and who
writes it, and the page's memory rules.

**Phase 4, separate and larger: Kerberos in core's CredSSP, for a native client.**
*Dropped 2026-10-18, when that client was removed: the project is browser-only. In the
browser a Kerberos login would need the gateway to obtain a `TERMSRV/<host>` ticket and
session key on the person's behalf (constrained delegation, S4U2Proxy) and hand them to the
page, which then needs only to build the authenticator inside CredSSP, no KDC exchange of
its own. Not designed; recorded so the option is not lost.* What follows is kept as it was
written. This is the one route to SSO into a GNOME Remote Desktop 51 desktop, and it serves Windows domains
too. Step 0 is a spike: a FreeIPA realm (a container is enough), GNOME Remote Desktop with a keytab,
FreeRDP's client with `/sec:nla` and a ticket from `kinit`. Measure whether GDM logs the
`preauthenticated-user` in with no password. If it does not, the phase gives a Kerberos
login to the greeter and nothing more, and stops there. If it does, it gets a design of
its own (GSS-API over FFI or a pure-Rust `sspi`, SPNEGO's parser under this tree's parser
rules, reaching the KDC). The browser gains nothing from this phase.

**Never:**

- OIDC built into the proxy (1b) while a gateway is the deployment model. Revisit only if
  the proxy is ever meant to run without one.
- The proxy logging in on the person's behalf, by terminating TLS or by any other route.
  That undoes D1.
- An RDP password in `localStorage`, a cookie, a URL or a query string.
- Per-person OS passwords in a relay-side store reachable by a browser cookie, unless the
  maintainer decides, with the threat model written first, that a password vault is a
  product this tree should be.
- RDSAAD under a client id that is not ours to use.
- A Kerberos client in the wasm. With no OS ticket to take, it would still need the
  password typed, and it would add a KDC proxy to the deployment.

**Phase 5, for later, server side and no code here: the same identity at GDM.** An OIDC
PAM module on the RDP host, so GDM's prompt inside the session asks for the IdP account
rather than an OS password (section 5). Together with phases 0 and 3 nothing is typed
but the IdP sign-in. Picked by the maintainer on 2026-10-18 as the direction to look
into; step 0 is section 5's spike.

## 5. The same identity at GDM: an OIDC PAM module (for later)

Added 2026-10-18 at the maintainer's request, to be looked into later. Nothing here is
measured.

### Why

After phases 0 and 3 one prompt is left: GDM's, inside the session, for the person's OS
password. No RDP mechanism carries the gateway's OIDC identity to GDM. GNOME Remote Desktop tells GDM a
user is already authenticated (`preauthenticated-user`) only after a Kerberos login
(section 2). But GDM authenticates through PAM, and a PAM module that speaks OIDC lets
the person answer GDM's prompt with the same IdP account they signed in to the gateway
with.

It is not single sign-on. It is a second sign-in with the same identity: no OS password
to remember, and the IdP's MFA and lockout at the desktop too. It needs no code in this
tree. It is configuration of the RDP host, the box GNOME Remote Desktop runs on.

### How a login would look

1. The gateway's IdP sign-in (phase 0), silent if the IdP session lives.
2. Connect. The page is given GNOME Remote Desktop's system credential (phase 3), or the person types it.
3. GDM's greeter appears inside the session. The person picks "Not listed", types the
   IdP user name (`user@domain`) and picks the provider.
4. The greeter shows a QR code and a short code (OAuth 2.0 Device Authorization Grant,
   RFC 8628). The person opens the URL on a phone or in another tab, enters the code
   and approves at the IdP, with its MFA.
5. With authd (below), the first login then asks the person to set a local password,
   which the docs say serves offline logins.
6. The desktop.

Because the code is shown as pixels in the remote session, the device flow needs
nothing from the RDP client. That is why it fits this tree. **inferred**

### Candidate 1: authd (Canonical)

**source** (authd's README and documentation, the Ubuntu blog, the issues named):

- A daemon between PAM/NSS and per-provider "brokers" shipped as snaps. It covers GDM
  and SSH logins.
- Brokers: Microsoft Entra ID and Google IAM. The documentation also covers a generic
  OIDC broker (Keycloak and the like). No GitHub broker is listed.
- Google's broker supports the device flow only: an OAuth client of type "TVs and
  Limited Input devices", with public client flows enabled.
- **Ubuntu only**, from 24.04 LTS. Nothing in its documentation mentions another
  distribution.
- The first user to log in becomes the machine's owner, and further users must be
  allowed explicitly.
- Open GDM issues worth reading before relying on it:
  - #1424: after a successful device login, the local-password step sometimes never
    appears.
  - #1680: with an expired refresh token, GDM refuses the login with no new QR prompt.
  - #1901: sometimes no device code after choosing the broker.

For this deployment: testhost runs Fedora 45, which has no authd. The QR prompt's UI is
in Ubuntu's GDM and GNOME Shell; whether stock GNOME shows it was not read. Using authd
probably means an Ubuntu RDP host. **inferred**

Unread: whether a later login takes the local password alone or asks the IdP again.
If it takes the local password, authd hands the person a password to remember after
all, and the gain shrinks to its first login.

### Candidate 2: FreeIPA's external IdP (Fedora's own route)

**source** (FreeIPA's external-IdP design and workshop unit 12):

- FreeIPA 4.10 and later can mark a user as authenticated by an external IdP. The KDC
  runs the RFC 8628 device grant through SSSD's `idp` pre-authentication (SSSD 2.7.0,
  `ipa-otpd` and `oidc_child`).
- Presets exist for Google, GitHub, Microsoft, Okta and Keycloak. The IdP must support
  the device grant, which rules out GitLab, for example.
- The result is an ordinary Kerberos login, so the same realm also opens section 2's
  route: GNOME Remote Desktop's Kerberos login and `preauthenticated-user`. This candidate leads towards
  real SSO later; authd does not.

The cost is running FreeIPA (a server, or a container for the spike) and enrolling the
RDP host in it. Whether Fedora's GDM shows SSSD's device prompt for such a user was not
read. **inferred**

### What it changes

- **The desktop is guarded by the IdP account.** Whoever controls the person's Google or
  Entra account reaches the desktop. With phase 3 as well, the gateway cookie reaches
  the greeter and the IdP account the desktop: one identity end to end, as SSO is
  meant to be, and as strong as that account's MFA.
- authd's local password is a second credential for the same account, held on the RDP
  host.
- This tree is unchanged: no flag, no parser, no stored value. The page draws the greeter
  like any other screen.

### Step 0: the spike

Before choosing, in a VM (not testhost):

1. Ubuntu 24.04 or later, GNOME Remote Desktop in system mode, authd with the Google broker.
2. Log in through the browser client.
3. Measure:
   - Does the greeter show the QR code and the code in a remote (headless) GDM session?
   - Does the device flow complete?
   - What does the second login ask for: the local password, or the IdP again?
   - Does GNOME Remote Desktop's handover to the user's session still work after a PAM login that is
     not a password?
4. If authd fails any of these, or an Ubuntu host is not wanted, repeat with Fedora,
   a FreeIPA container with the Google or GitHub preset, and the host enrolled.

A negative answer for both leaves phase 3 as the end of the road for a GNOME Remote Desktop host
without Kerberos.

## Open decisions for the maintainer

1. **Gateway product.** oauth2-proxy (an RP only, IdP elsewhere), Authelia (its own users
   and MFA), or another. Which IdP (Google, GitHub, Entra, Keycloak)?
2. **Phase 1.** Add `--user-header` and the user on the session lines? Name of the flag
   and of the header in the sketch (`X-Remote-User` is a placeholder).
3. **May a trusted header grant access** (per-user allowlists), or only label the log?
   If grant: a bare name from `--trusted-proxy`, or only a signed assertion the proxy
   verifies (which brings in a JWT crate)?
4. **`/whoami` and pre-fill.** Wanted, given that for GNOME Remote Desktop in system mode the RDP user is
   not the person?
5. **Phase 3.** Should the relay hold GNOME Remote Desktop's system credential per target, accepting that
   the gateway's cookie then reaches the GDM greeter?
6. **Built-in OIDC (1b).** Rejected, or kept as a possible future for a gateway-less
   deployment?
7. **Phase 4's spike.** Set up a FreeIPA realm beside the test server to measure GNOME Remote Desktop 51's
   Kerberos login and GDM's `preauthenticated-user`? Is that SSO into the desktop worth a
   Kerberos mechanism in core for a native client alone?
8. **RDSAAD.** Out of scope while no Entra-joined host is in reach? If it is ever
   wanted, the first question is whose client id the tree would use.
9. **GDM's PAM module (section 5).** authd, which means an Ubuntu RDP host, or
   FreeIPA's external IdP, which means running FreeIPA but stays on Fedora and leads to
   Kerberos? When should the spike run?

## What this does not change

- **The browser does the server's TLS and CredSSP** (D1). No option here has the proxy
  read or complete a login.
- **The TLS policy frame** (`rrpf`), its writer and reader in `remo-tls`, and the pins
  and roots it carries. SSO decides who reaches `/ws`, not which server certificate the
  browser accepts.
- **The allowlist**, default deny, checked after DNS against every address, and the shape
  check on the first bytes each way, and the Origin check, which matters more with a
  cookie than with basic auth. Phase 2 could add a per-user condition; it removes nothing.
- **The clipboard**, its privacy rules and every rule in "Clipboard privacy". No phase
  touches the session's content.
- **The page's own storage.** No password and no clipboard content in `localStorage`;
  the page sets no cookie (a gateway's or 1b's cookie is not the page's).
- **What crosses before TLS.** The RDP user name in the Connection Request's cookie is
  still visible to the proxy and the path.

## Sources

Web pages fetched 2026-10-18. Source trees: GNOME Remote Desktop master `19a3efc` and
FreeRDP master `e837418`, both 2026-10-17. The MS-RDPBCGR pages are under
`https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/`:

2.2.1.1.1 `902b090b-9cb3-4efc-92bf-ee13373371e3`; 5.4.5.3
`83d1186d-cab6-4ad8-8c5f-203f95e192aa`; 2.2.17.2 `d0c153e4-2727-4f9f-a149-765b7dc52c31`;
5.4.5.4 `dc43f040-d75d-49a9-90c6-0c9999281136`; the RDSAAD connection sequence
`8f62058b-c7e5-4244-8f14-ed7d76618cb5`; 2.2.18.2 `411b3a90-d186-4090-890a-6b6eb29cbf4f`;
4.11.4 `e967ebeb-9e9f-443e-857a-5208802943c2`.

Other specifications:

- MS-RDPEAR: https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpear/
- MS-TSGU: https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-tsgu/
- RFC 9700 (BCP 240, January 2025): https://www.rfc-editor.org/rfc/rfc9700.html
- Cited by section and not re-read for this document: RFC 6749, 7636, 7638, 4178,
  4121, 4559 and 6455, and OpenID Connect Core 1.0, Discovery 1.0 and RP-Initiated
  Logout 1.0.

Vendor documentation: Entra VM sign-in,
https://learn.microsoft.com/en-us/entra/identity/devices/howto-vm-sign-in-azure-ad-windows ;
Windows 365's authentication flow,
https://learn.microsoft.com/en-us/windows-365/enterprise/detailed-authentication-flow ;
oauth2-proxy, https://oauth2-proxy.github.io/oauth2-proxy/configuration/integrations/nginx
and https://oauth2-proxy.github.io/oauth2-proxy/configuration/overview ; Authelia,
https://www.authelia.com/integration/proxies/nginx/ ; Pomerium,
https://www.pomerium.com/docs/capabilities/getting-users-identity ; Cloudflare Access,
https://developers.cloudflare.com/cloudflare-one/identity/authorization-cookie/validating-json/ ;
CVE-2026-73241, https://access.redhat.com/security/cve/cve-2026-73241 .

Source code: GNOME Remote Desktop (https://gitlab.gnome.org/GNOME/gnome-remote-desktop)
`NEWS`, `docs/kerberos.md`, `src/grd-enums.h:52`, `src/grd-session-rdp.c:1118-1222,
1595-1663`, `src/grd-daemon-system.c:607-727`; FreeRDP (https://github.com/FreeRDP/FreeRDP)
`libfreerdp/core/aad.c`, `client/common/client.c`, `libfreerdp/core/settings.c`,
`connection.c:1504`, `peer.c:823`, `credssp_auth.c`, `gateway/rdg.c`; IronRDP
`crates/ironrdp-pdu/src/nego.rs`; xrdp issue #256 and `xrdp/xrdp.ini.in`.

Section 5, read 2026-10-18: authd, https://github.com/ubuntu/authd ,
https://ubuntu.com/blog/authd-oidc-authentication-for-ubuntu-desktop-server ,
https://ubuntu.com/docs/authd/stable-docs/howto/login-gdm/ ,
https://documentation.ubuntu.com/authd/stable/howto/configure-authd , issues
https://github.com/canonical/authd/issues/1424 , /1680 and /1901 ; FreeIPA,
https://freeipa.readthedocs.io/en/latest/designs/external-idp/external-idp.html and
https://freeipa.readthedocs.io/en/latest/workshop/12-external-idp-support.html .

Crates: https://crates.io/api/v1/crates/openidconnect ,
https://docs.rs/openidconnect/4.0.1/openidconnect/ ,
https://crates.io/api/v1/crates/oauth2 , https://crates.io/api/v1/crates/jsonwebtoken ,
https://docs.rs/crate/reqwest/0.12.28/features .

Not confirmed: the texts of MS-RDPBCGR 2.2.17.1, 2.2.17.3, 2.2.18.1, 2.2.18.2.1 and
2.2.18.3 (the assertion's fields are FreeRDP's); who owns the two client ids; GDM's
handling of `preauthenticated-user`; any Kerberos or smart-card logon in xrdp.
