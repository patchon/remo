# Remote Desktop licensing

Written 2026-12-28, after the lab's tests. Decided and built the same day (sections 4 and 5), but
for the name in a licence server's list, which is not the one the design took it for (section 4).

What a person would get: signing in to a company's Windows terminal server, a Remote Desktop Session
Host. Such a server asks every client for a licence as it signs in (MS-RDPELE), and until now remo
ended the login there. A Windows computer or server without that role never asks, and neither does
GNOME Remote Desktop or xrdp.

## 1. What crosses

After the sign-in and before the desktop, inside TLS:

1. The server says which product it wants a licence for, and gives a certificate with an RSA key.
2. The client gives back a licence it holds for that product, or asks for one, with a hardware ID of
   20 bytes, the user name and a name for the computer.
3. The server may send a challenge, which the client answers with the same hardware ID.
4. The server sends a licence, or says that none is needed.

The company's licence server keeps a list of the licences it has issued, by hardware ID. The rest is
the server's to enforce: a client can only ask.

## 2. What the lab said

A Windows Server 2025 (evaluation) with the session host role and a licence server of its own, never
activated, so that it issues temporary licences alone. One run of each unless said.

| The server | What it did |
|---|---|
| Fresh, no licensing mode chosen | Asked. Once asked for a licence, said none is needed |
| Per device, licence server there | Challenge, then a licence of 1965 bytes, valid 90 days |
| The same hardware ID again, without the licence | A licence again. Still one in the list |
| A new hardware ID | One more in the list, each time (4 of 4) |
| Given back the licence it issued | Challenge, then the same licence, byte for byte (2 of 2) |
| Given a damaged licence | Challenge, then a new one for the same hardware ID. Still one in the list |
| Given a licence 125 days old, so expired | Challenge, then a new one, valid 90 days more |
| Per user | Challenge, then none needed. Nothing in the list (2 of 2) |
| Per device, no licence server, within the 120 days of grace | Challenge, then none needed |
| The same, given back a licence that is still valid | Challenge, then the same licence (2 of 2), which is case 1 of 3.2.5.5 |
| A computer name of another length at the start of the connection | Listed under that name, and the licence longer by it |
| The same ID again under the first name, without its licence and with it | Still listed under the other name (1 of each) |
| The page itself, two sign-ins in a new browser | One licence, given back at the second (`live.py license`) |

- **The hardware ID is what counts.** An ID made anew for each connection would use up one of the
  company's licences every time. One that stays uses one, whether or not the licence is kept.
- **Every licence in the list was for a computer named `remo`**, which is the name the connection
  starts with (Client Core Data's clientName, MS-RDPBCGR 2.2.1.3.2), and not the one in the licence
  request, though 2.2.2.2 gives that one for keeping track of licences. The first name an ID comes
  under is the one that stays.
- **The list writes the ID as numbers**: `0800`, then each four bytes in the opposite order.
- **The certificate is of two kinds.** Before the server had been in touch with a licence server it
  was the old proprietary form with a 2048-bit key; afterwards an X.509 chain whose key has 512 bits.
  Both have to be read, and neither protects anything TLS has not protected already.
- **A refusal was not seen.** With the clock 125 days ahead the server counted 0 days left of its
  grace period and logged that it had no licence server, and still let in an administrator and an
  ordinary user, each held for 12 s, and once more 3 minutes after a restart. What core does with a
  refusal therefore rests on the specification alone.

Not tested: an activated licence server and the permanent licences it issues, and a server older than
2025.

## 3. What core does

`protocol/lic/`, driven by the login (`client/login.rs`):

- `LoginOptions::license_device` is the hardware ID and the name. Without one, a server that asks is
  refused as before. `LoginOptions::licenses` are the ones kept, `license_sink` hears of a new one.
- A licence is given back when it is for the product and one of the issuers the server names
  (3.3.1.8, 3.3.5.1), else a new one is asked for.
- The proprietary certificate's signature is checked and an X.509 chain is read for its last
  certificate's key. No root is checked: neither specification names one, and TLS has verified the
  server by then.
- **A licensing message that is malformed, out of order or has a wrong checksum ends the login**
  (3.3.5.8, 3.3.5.9, both a MUST). Until now core read past such a message (SEC-14).
- The hardware ID, the user name and the licence are in no log line, the transport's trace included:
  it shows a licensing message by its header.
- New dependencies: RustCrypto's `sha1` and `rsa`. `rsa` only encrypts with the server's public key.

## 4. Decided

By the maintainer, 2026-12-28 ("ok with both suggestions, as long as we document everything and we
can back it up"):

1. **This browser keeps both the ID and the licences**, in `localStorage`: one ID for the browser, one
   licence for each product and issuer, 16 at most. The ID is stored the first time a server asks,
   so a server that never asks leaves nothing behind. Windows' own client keeps its licence too, in
   the registry, and asks for another where it is removed
   ([Microsoft](https://learn.microsoft.com/en-us/troubleshoot/windows-server/remote/remove-terminal-server-licenses-from-rdp)).
   A licence kept is worth something the ID alone is not: with its licence server out of reach, the
   server gave a valid one back, as 3.2.5.5 has it, where a client with none has only the grace
   period.
2. **The name in the licence request is `remo-` and the ID's first six digits**, so that an
   administrator can tell two browsers apart.

**The second does not do what it was chosen for on Windows Server 2025**, found when the page's own
check first ran: the list has the name the connection starts with. The request carries the chosen
name, as the specification has it, and the list still says `remo` for every browser. Putting the
name at the connection's start would mend it, at a cost the maintainer had not been told of: that
name goes to every server, before any has asked for a licence, and once the ID is stored it is the
same six digits everywhere. So it is left as it was, for the maintainer to decide.

No setting. About says what the browser keeps, and clearing the site's data removes it, after which
the next sign-in uses one more of the company's licences. A permanent licence goes back to the
company's pool by itself after 52 to 89 days
([Microsoft](https://learn.microsoft.com/en-us/windows-server/remote/remote-desktop-services/rds-client-access-license)).

## 5. The page

- `licenseKeeper` in `static/store.mjs` has the ID and the licences, under `remo.licenses`. A value
  of the wrong shape is replaced; where nothing can be stored they are the page's for its life, so a
  reconnect does not use up another licence. Several tabs share them, read again before each change.
- `connect()` takes `license` (the ID's 16 bytes, the name and the licences held) and `onLicense`,
  which hears `asked` and `issued`. Which licences to keep is core's one rule
  (`License::kept_with`), reached through the wasm's `licenses_kept`.
- **A licence the server says is no good is dropped, the ID kept**: three of the ends a Set Error Info
  PDU can name say the client's licence was modified, malformed or could not be renewed (0x104, 0x105
  and 0x109, MS-RDPBCGR 2.2.5.1.1). Offered again it would be refused again, for ever. No server was
  seen to send one: a damaged licence got a new one in the lab. So this rests on the specification's
  meanings alone.
- **A refusal has words of its own** on the start page: no licence server reached
  (ERR_NO_LICENSE_SERVER, 3.2.5.5 case 2), no licence given (ERR_INVALID_CLIENT, case 3), and an
  exchange that broke off. These rest on the specification too (section 2).

It is checked by `live.py license` ([how](../testing/licences.md)), and `--forget` shows that the
check sees a second licence used up. What a person needs to know is in
[compatibility](../compatibility.md#remote-desktop-licences),
[the client guide](../client.md#remote-desktop-licences) and
[the security model](../security-model.md#what-the-remote-computer-can-reach-on-yours).
