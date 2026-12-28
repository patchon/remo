# Remote Desktop licensing

Written 2026-12-28, after the lab's tests. Core's half is built; what this browser keeps, and under
which name it asks, are the maintainer's to decide (section 4) and nothing of the page is built.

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

- **The hardware ID is what counts.** An ID made anew for each connection would use up one of the
  company's licences every time. One that stays uses one, whether or not the licence is kept.
- **Every licence in the list was for a computer named `remo`**, the name remo sends today.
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

## 4. To decide

1. **Whether the licence is kept, or the hardware ID alone.** The lab saw no difference in what a
   server hands out. A licence kept is what Windows' own client does, and what the specification's
   server looks at when it cannot reach its licence server and the grace period is over. Proposed:
   keep both, in this browser (`localStorage`), one ID for the browser and one licence for each
   product and issuer. The ID is made the first time a server asks, so nobody else gets one.
2. **The name in the company's list.** `remo` for everybody, or `remo-` and six characters of the
   ID, such as `remo-3f9a21`, so that an administrator can tell two apart and take back the one that
   is gone. Proposed: the second.

No setting is proposed. About would say that this browser keeps them, and clearing the site's data
removes them, after which the next sign-in uses one more of the company's licences.

## 5. Left once that is decided

The browser's half (`connect()`'s options, the store, About), the words on the start page for a
server that refuses, a check in the lab from the page itself, and
[compatibility](../compatibility.md#remote-desktop-licensing-is-refused).
