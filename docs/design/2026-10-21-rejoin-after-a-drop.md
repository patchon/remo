# Back into the session after a drop, without the login screen

Status: asked for by the maintainer on 2026-10-21 (a spike of the routing token to skip the login screen), after a drop over the internet whose
automatic reconnect went through GNOME's login screen before GNOME Remote Desktop handed the
session back. Spiked the same day against GNOME Remote Desktop 51.0 on testhost with the test
account; the spike's numbers and GNOME Remote Desktop's source are below. It changes
`docs/design/2026-10-19-reconnect.md`: what a reconnect's attempt sends, not
when it is made.

## What happens today

GNOME Remote Desktop in system mode hands every connection on twice with a Server Redirection
PDU (MS-RDPBCGR 2.2.13.1): the system daemon to a greeter's handover daemon,
and the greeter, once someone signs in, to that user's session's handover
daemon. Each redirect carries a routing token (LoadBalanceInfo) and a one-time
user name and password. The page's reconnect is a fresh connect, so the
system daemon starts a new greeter for it, and the person signs in again. On
2026-10-21 that greeter came up 3 s after the drop; the session was
back, after the password was typed.

## What GNOME Remote Desktop 51.0 does with a routing token

- `on_incoming_redirected_connection` (`grd-daemon-system.c`) looks the token
  up among the remote clients it still knows and emits `TakeClientReady` to
  that client's last handover daemon, with `use_system_credentials` set to
  `is_client_mstsc && !requested_rdstls`.
- `is_client_mstsc` is read once, from the first connection's General
  Capability Set: osMajorType `OSMAJORTYPE_WINDOWS` (1) and osMinorType
  `OSMINORTYPE_WINDOWS_NT` (3) (`grd_session_rdp_is_client_mstsc`).
- `requested_rdstls` is whether that connection's X.224 Connection Request
  asked for `PROTOCOL_RDSTLS` (0x4).
- The handover daemon replaces its one-time credentials at every connection
  it takes (`grd_settings_recreate_rdp_credentials` in
  `on_incoming_new_connection`), so the ones a redirect carried work once.
  With `use_system_credentials` it takes the system credentials instead
  (`GetSystemCredentials`).
- A handover daemon in a greeter (`grd_is_remote_login`: session class
  `greeter` and remote) that takes system credentials shows "Continue With
  Insecure Connection?", with Disconnect and Continue, and asks for RDSTLS
  "by saving the connection settings in your client as an RDP file and set
  'use redirection server name:i:1'".
- A handover daemon takes RDSTLS (`FreeRDP_RdstlsSecurity`), checking the
  user name and password against its one-time credentials (FreeRDP
  `rdstls_process_authentication_request_with_password`).

## The spike (2026-10-21, test account, GNOME Remote Desktop 51.0)

Each run: log in with the system credential, through the greeter as the test
account, then drop the TCP connection and reconnect after 1 s with the last
redirect's routing token.

| Run | OS type sent | Handover hops | Reconnect | Result |
|---|---|---|---|---|
| A | 4/7 (today) | NLA, one-time credential | token + the same one-time credential | routed to the user's daemon, refused: "Could not find user in SAM database" |
| B | 4/7 | NLA, one-time credential | token + the system credential | the same refusal |
| D | 1/3 (Windows NT) | NLA, system credential | token + the system credential | in the session: no redirect, no new greeter, the same logind sessions; but the greeter showed GNOME Remote Desktop's insecure-connection dialog |
| E | 1/3 | RDSTLS, one-time credential | token + the system credential over NLA | in the session as in D, and no dialog: the greeter took "Not listed?" with no Continue first |

In E each RDSTLS hop read the server's capabilities
`01 00 01 00 01 00 03 00` and got result code 0. The browser half of D was
run too, with the spike's page in Chrome: the dialog is GNOME Remote Desktop's, at the
greeter, and Continue goes on to the greeter. The spike was
reverted afterwards.

## Decisions

- **D1. Announce a Windows NT client** (osMajorType 1, osMinorType 3), so a
  routed reconnect may sign in with the person's own credential.
  `REDIRECT_CREDENTIALS` becomes `RedirectCredentials::Original`: the advertised
  OS type and the credential a redirected NLA login uses stay one decision.
- **D2. Every redirected login that has the redirect's GUID, user name and
  password asks for RDSTLS** (MS-RDPBCGR 5.4.5.3) as well as TLS and CredSSP,
  and, when the server selects it, signs in with RDSTLS's Authentication
  Request with Password Credentials (2.2.17.2) carrying them. That is what keeps
  GNOME Remote Desktop's dialog away, and the one-time credential is used where GNOME Remote Desktop meant it.
  A server that selects CredSSP instead gets the person's own credential (D1).
- **D3. Never RDSTLS over an unverified TLS connection.** RDSTLS hands the
  one-time password over in the clear inside TLS, where CredSSP gives a
  terminating man in the middle only an NTLMv2 response. Under
  `--insecure-server-tls` (the policy frame's `insecure`) the redirected login
  asks for TLS and CredSSP only, and GNOME Remote Desktop shows its dialog.
- **D4. A reconnect rejoins.** After a live session is lost, each automatic
  attempt logs in with the routing token of the session's last login (the last
  redirect's, or the rejoin's own) and the person's credential over CredSSP,
  never RDSTLS: the one-time credential is spent. GNOME Remote Desktop routes it to the
  session's own handover daemon, and the person is back where they were.
- **D5. A rejoin that fails other than by a lost connection is followed at
  once by a fresh connect**, through the greeter, as today. That covers a
  token GNOME Remote Desktop no longer knows (the session logged out; the system daemon closes
  the connection before the X.224 Connection Confirm) and a refusal at sign-in.
  A rejoin lost on the way keeps the token for the next attempt, and so
  does one whose server is not back yet, the proxy closing 1011 `target
  unavailable` because its dial failed: GNOME Remote Desktop never saw the token, and the
  reconnect waits for its next delay (R1-49 of
  `docs/audit/2026-11-06-release-review/`; until then a broken target leg,
  GNOME Remote Desktop restarting, cost the token and gave up at the first attempt).
- **D6. Only the page holds the token, and only in memory**, from the session
  that ended to the next attempt. It is not stored and never logged. Core's
  lines keep naming its length alone.

## What it leaves

- A drop while the session is still at the greeter rejoins the greeter with
  the system credential, and GNOME Remote Desktop shows its dialog there. That window is the
  seconds between the first redirect and the sign-in.
- With a routed reconnect GNOME Remote Desktop hands the system credential to the user's
  handover daemon, which is what GNOME Remote Desktop's dialog calls insecure. On testhost the
  system credential is the one the maintainer types, so that daemon learns
  nothing new.
- A second drop rejoins with the same token, since the system daemon keeps
  the remote client until it goes. The end-to-end check below runs two drops.

## The rules, in one place

In core:
- `protocol::rdstls`: the three PDUs (the Capabilities PDU, 2.2.17.2's
  Authentication Request with Password Credentials, the Authentication
  Response PDU; each cited by the section the spec gives it), parser and
  builder, examples and proptests, never logging a field but its length.
  2.2.17.2's Password is "an encrypted password blob" acquired from the Server
  Redirection Packet, so it goes back as the redirect's Password field's bytes,
  exactly as received, never re-encoded from the parsed text; RedirectionGuid
  likewise. UserName and Domain are UTF-16LE with a terminating NUL.
- FreeRDP servers before 3.30.0 let a client skip RDSTLS's checks
  (CVE-2026-73241); testhost runs 3.32.2.
- `LoginOptions::rdstls` (`Option<RdstlsCredentials>`, no `Debug` of the
  secrets, wiped on drop), set by `follow` from a redirect with a GUID, a user
  name and a password; `LoginOptions::without_rdstls` for D3.
- `LoginOptions::rejoin(token)`: the person's options with the routing token
  and no RDSTLS.
- X.224 asks for `PROTOCOL_RDSTLS` only when the options carry RDSTLS
  credentials, and a confirm may select only what was asked.
- The login runs RDSTLS after TLS when the server selected it, and CredSSP
  otherwise.

In the wasm:
- `connect()` takes an optional `rejoin` (a `Uint8Array`), the first login's
  routing token.
- `RdpController.rejoin_token()`: the routing token of the session's last
  login, or `undefined`.
- A redirected login drops RDSTLS when the connection before it ran under the
  insecure policy (D3).

In the page: the session's token is read when a live session ends and handed
to each automatic attempt; D5's fallback is `rejoinPlan` in `input.mjs`.

## As built (2026-10-21)

- The RDSTLS request carries the login's domain: the redirect's when it has
  one, the person's otherwise, as FreeRDP's client does; GNOME Remote Desktop checks none.
- A capabilities PDU is taken when its SupportedVersions has bit 0x0001; GNOME Remote Desktop
  sends 0x0003.
- A redirect after a connection whose TLS policy is unknown is treated as one
  under the insecure policy: no RDSTLS.
- Not done: MS-RDPBCGR 5.4.5.3.1's comparison of the server's certificate
  with the redirect's TargetCertificate (the client SHOULD NOT continue when
  they differ). The browser's TLS policy, the proxy's pin on testhost, is what
  checks the RDSTLS hop's server.

## What the checks found (2026-10-21)

- `make live_login` and `make live_clipboard` pass against GNOME Remote Desktop 51.0, every
  redirect over RDSTLS.
- In Chrome (phone emulation) with the test account: the greeter showed no
  dialog; after signing in, the proxy was killed and restarted twice, and
  each time the page said "Reconnected" with no new greeter, no redirect and
  the same logind sessions; the proxy's journal had each attempt's note.
  D5's fallback (a token GNOME Remote Desktop no longer knows) is covered by the page's tests
  only.
- **Greeters left behind.** Every remote sign-in leaves its greeter session
  running after the handover (`loginctl list-users`: `gdm-greeter-N`), one
  that ends at the greeter does not. Each holds an X display lock, and with
  about fifty of them GNOME Shell can no longer start a greeter ("Failed to
  create an X lock file: Gave up after trying to lock different X11 display
  lock file 50 times"), so a fresh connect fails. On 2026-10-21 there were 24,
  most from the day's spikes; 22 were ended with `loginctl terminate-user`.
  Rejoining makes fewer of them; why GDM keeps them is not known.

## Checks

- `make check`: the PDUs, the X.224 request and confirm, the login over
  core's scripted server through RDSTLS and through a rejoin, `follow` and
  `rejoin`, the wasm's option and D3.
- `make live_login` and `make live_clipboard` against GNOME Remote Desktop: both follow two
  redirects, now over RDSTLS.
- In Chrome against GNOME Remote Desktop with the test account: connect, sign in at the
  greeter, kill the proxy twice; each time the page comes back into the
  session with no new greeter (`loginctl`, the journal), and GNOME Remote Desktop shows no
  dialog at any step.
