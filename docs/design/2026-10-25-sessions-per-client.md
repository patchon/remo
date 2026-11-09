# Sessions per client: a ceiling on what one address may hold

Designed 2026-10-25 for TODO's "No per-client connection or session limit" (the
inventory's PX-50, 2026-10-17, and PRX-12's correction, which left the per-client limit
unbuilt). Nothing is built: the first decision below reverses a rule PRX-12 wrote, and
the maintainer decides it.

## What stands

- `--max-sessions` (default 64; 4 on a small deployment) bounds the relay sessions of the whole
  process, and `--max-connections` the connections either listener holds open. Both
  count the house, not the person: one authorised user, or one leaked gateway
  credential, can hold every session slot for `--idle-timeout` (14400 s where a deployment raises it), and
  one host every connection slot in 30 s cycles of stalled request heads.
- The relay knows who a request is from only as `client_addr` says (`forwarded.rs`,
  PRX-12): the socket's peer, or, when the peer is named by `--trusted-proxy`, the
  rightmost `X-Forwarded-For` entry that is not a trusted proxy. PRX-12's rule: that
  address names the client in the log and nothing else; "the target allowlist, the
  origin check and the session ceilings all work on what the socket says".
- In a deployment behind Cloudflare's tunnel the peer is nginx on loopback, named trusted, and nginx forwards the visitor's
  address as Cloudflare's edge names it (nginx's realip module: `CF-Connecting-IP` from
  Cloudflare's ranges), so the log, and a limit keyed as the log is, tells visitors apart.
  A home's phone and laptop share one address behind its NAT.

## The question the row asked

A limit keyed on `client_addr` behind a gateway not named with `--trusted-proxy` sees one
address, the gateway's, and holds everyone together to the per-client number: worse than
no per-client limit. And a per-client *connection* limit cannot be keyed on the forwarded
address at all, since a connection is counted before its request head, and so the header,
has arrived: behind a gateway it would count the gateway.

## Proposed

1. **The key is the address the log blames**, `client_addr`, the first check to read the
   forwarded header. What that trusts: a trusted proxy that writes a false
   `X-Forwarded-For` can only spread its own sessions over addresses it invents, under
   the global ceiling, which stands as it is. The operator who named it trusted has
   already trusted it with the log. A client that is not behind a trusted proxy cannot
   change its own key, since the header is read only from a trusted peer. An IPv6 client
   is counted by its /64 (since 2026-11-06, R1-70 of
   `docs/audit/2026-11-06-release-review/`; `client_key`): its host chooses the low 64
   bits of its address itself and changes them at will (RFC 4291 2.5.4, RFC 8981's
   temporary addresses), so keyed on the whole address one client spread its sessions
   past the ceiling over as many addresses of its /64. A /64 is the prefix of a link,
   shared by every interface on it (2.5.1; corrected the same day, Q2-04 of that review,
   from "one host or household"): across the Internet that is mostly one host or
   household, as one behind an IPv4 NAT is one address, but where the proxy, or the
   gateway it trusts, sees a LAN's clients without NAT, as on an intranet, every IPv6
   client of one link is one client while each IPv4 address counts alone, so there the
   number is the link's. A prefix length of the operator's, 128 for such a deployment,
   is not built (the maintainer's to take up). An IPv4 address, and an IPv4-mapped one as
   the address it maps, is counted as it is. Every log line, the refusal's included,
   still names the address itself. Since the same day (Q3-01 of that review) the /64
   applies only where RFC 4291 2.5.4 gives an address a 64-bit interface identifier, to
   one that does not start with binary 000: an IPv6 address that embeds an IPv4 one, the
   IPv4-compatible `::a.b.c.d` (2.5.5.1) and RFC 6052's Well-Known Prefix
   `64:ff9b::a.b.c.d` (2.1), under which a stateless translator hands an IPv6-only
   listener every IPv4 client it carries (SIIT-DC, RFC 7755), counts as that IPv4
   address, as an IPv4-mapped one does, and any other address under ::/3 as itself. Under
   the /64 every IPv4 client of such a translator had been one client. A translator's
   network-specific prefix puts the IPv4 address where the prefix's length says, which
   the proxy cannot know, so under one outside ::/3 its IPv4 clients still share a /64.
2. **`--max-sessions-per-client N`, 0 by default, off.** Taken in `ws_handler` after the
   origin check and before the global slot, so the refusal is an HTTP 503 before the
   upgrade, as the global refusal is (PRX-05), with its own log line: `websocket client
   <client> refused: it has <n> sessions already, the most one client may` (as built,
   `websocket client <client> refused: all <n> sessions for one client address are in
   use`, and since 2026-11-06, Q1-12 of `docs/audit/2026-11-06-release-review/`, `... all
   <n> sessions for client <key> are in use` where the count was kept under more than
   the address that asked, its /64 or the IPv4 address it carries, which may hold no
   session itself; `<client>` is still the address exactly). The count is
   a map from address to sessions, incremented with the permit and decremented when the
   session task returns, as the permit is; a session that ends frees its count the moment
   it frees its slot.
3. **No per-client connection limit** (the header is not there yet), and none is needed
   where the gateway stands in front: nginx's `limit_conn` is that limit (a site can
   hold each visitor's address to 16 connections, `limit_conn remo_tunnel 16`), and
   the proxy's own `--max-connections` bounds the house.
4. **The start-up line says what the cap is keyed on**: `and N sessions for one client
   address (the peer, or the client a trusted proxy forwards for)`, since 2026-11-06 with
   `an IPv6 one counted by its /64` after it (1), so an operator who set
   the flag behind an unnamed gateway reads that every visitor is one address. The README
   says the flag is for a listener that sees its clients, directly or through
   `--trusted-proxy`, and that a NAT's households are one address each.
5. **A small deployment**: with `--max-sessions 4`, a per-client number is the maintainer's: 3 keeps a
   home with phone and laptop and a spare tab, and leaves one slot for another address.
6. **Later, not now**: a key from the gateway's user header (`ideas.md`'s single sign-on rows
   name a trusted user header for the log lines as the proxy's next step). The counter's
   key is one function, so the user, when the proxy reads one, replaces the address
   without a second counter.

## Not chosen

- A limit on what the socket says alone (PRX-12's rule kept): behind a gateway that is one
  address, which is the deployment the proxy is meant for, so it would be a flag nobody
  could set.
- Reading `Forwarded` (RFC 7239) or `X-Real-IP` for the key: one header, the one every
  gateway writes, as `forwarded.rs` decided.
- A per-client cap on by default: a value that fits a deployment of four does not fit a relay for a
  team behind one address, and the global ceiling stands either way.

## Checks

- Tests in `remo-proxy/tests/proxy_relay.rs`: with the cap at 1 and `127.0.0.1`
  trusted, two upgrades with different `X-Forwarded-For` clients each get a session and a
  third from the first client gets 503 while the global ceiling has room; a session that
  ends frees its client's count; without `--trusted-proxy` the header changes nothing and
  both count as the peer. The start-up line names the cap and its key.
- `make check`; the README's flag table and the "Concurrent sessions" section.
- The maintainer's decisions: 1 (the key), 2's default, 5's number for a small deployment.

## Decided (2026-10-25)

The maintainer took the proposal as it stands: the key is the address the log blames, the
flag is off by default, and 3 suits a deployment of `--max-sessions 4`. The user-keyed
ceiling (6) waits for the proxy to read a user header.
