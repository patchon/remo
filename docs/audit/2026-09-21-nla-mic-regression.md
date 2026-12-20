# Audit: the NTLM MIC regression that broke NLA against GNOME Remote Desktop

Date: 2026-09-21
Scope: `remo-core/src/protocol/nla/ntlm.rs`, the AUTHENTICATE message layout.
Found by running the desktop client against the live test server after the
2026-09 campaign merged, while probing for an unrelated channel.

One finding, **NLMP-MIC**, fixed on 2026-09-21.

## Symptom

Every login against GNOME Remote Desktop 51~rc failed:

```
[CredSSP] sending NTLM AUTHENTICATE (272 bytes), pubKeyAuth (48 bytes)
[CredSSP] server errorCode 0xc000006d
[CredSSP] the server rejected the authentication
```

`0xc000006d` is STATUS_LOGON_FAILURE, so this reads as a wrong password. It was
not one. The server's own journal named something else:

```
[com.winpr.sspi.NTLM] [ntlm_read_AuthenticateMessage]: Message Integrity Check (MIC) verification failed!
[winpr_AcceptSecurityContext]: AcceptSecurityContext status SEC_E_MESSAGE_ALTERED [0x8009030f]
```

A MIC failure is not distinguishable from a bad credential at the client, because
the MIC key is derived from the password: both arrive as the same status code.

## Root cause

`get_authenticate_message` always wrote the 8-byte Version field, but claimed
`NTLMSSP_NEGOTIATE_VERSION` only when the CHALLENGE offered it. MS-NLMP 2.2.1.3
places the payload, and so the MIC, at 64 plus that field, and a receiver locates
the MIC the same way. winpr takes `PayloadBufferOffset` as the stream position
after the header, having skipped 8 bytes only when the flag is set
(`ntlm_message.c:1066`, mirrored in its writer at `1383-1389`: `64 + 8 if version
+ 16 for MIC`).

GNOME Remote Desktop sends CHALLENGE flags `0x60888235`, which has no Version bit.
So the client sent a message that said "no Version" while carrying the field, and
the server read the MIC from offset 64: eight zero bytes followed by the first
eight bytes of the real MIC.

The message had been malformed this way for as long as it has carried a MIC.
Nothing depended on it until SEC-09's change set MsvAvFlags bit `0x2`, which is
what makes a winpr server check the MIC at all. Before that the check was skipped
and the offset never mattered.

## Evidence, in the order it was gathered

1. **Bisect against the live server**, 446 commits, oracle = "does the client get
   past CredSSP": the first bad change was SEC-09's, which announces the NTLM MIC with
   MsvAvFlags bit 0x2.
2. **The pre-campaign tree logs in** with the same credentials, which
   ruled out the password, the server and the keyring.
3. **Three hypotheses were tested and discarded** before the right one:
   - that the server derives keys from its own AV pair list rather than the
     client's temp — refuted by an experiment that computed NTProofStr over the
     unmodified list and still failed;
   - that the trailing `Z(4)` added to the temp earlier in the campaign broke it —
     refuted: with the AV list sent verbatim, a temp *with* the `Z(4)` authenticates;
   - that the AV-pair rebuild was malformed — it is well-formed, and the server
     parses the flag out of it, which is why it checks the MIC.
4. **winpr's `ntlm_compute_message_integrity_check`** turned out to match this
   client's formula exactly: `HMAC_MD5(ExportedSessionKey, NEGOTIATE ‖ CHALLENGE ‖
   AUTHENTICATE with the MIC zeroed)`. So the formula was never the problem, which
   left the offset.
5. **The flags, logged from a live session**: `challenge_flags=0x60888235`,
   `version_bit=false`.

## Fix

`authenticate_flags` is now `(challenge_flags & NTLM_SUPPORTED_FLAGS) |
NTLMSSP_NEGOTIATE_VERSION`, and the Version field is written unconditionally. The
flag is set rather than echoed because MS-NLMP 2.2.2.5 has it describe the sender's
own message layout, not a mode the server offered, so it does not undercut the
SEC-12 intersection beside it. Verified against the live server: login succeeds and
the journal reports no MIC failures.

## Why the gate did not catch it

`authenticate_with_server_timestamp_uses_it_and_sets_the_mic` verified the MIC at a
hard-coded offset 72 — the offset this client writes. Asserting our own layout
against itself cannot find a disagreement with a receiver. The new test,
`authenticate_mic_sits_where_its_own_flags_say_without_a_version_challenge`,
derives the offset from the message's own NegotiateFlags the way a receiver must,
and fails on the old code. `authenticate_version_field_follows_the_negotiate_version_flag`
actively pinned the defect — it asserted a zeroed Version field under a clear flag —
and is now `authenticate_always_carries_the_version_field_and_claims_it`.

The general lesson for this tree: a test that reconstructs a value the same way the
code does proves only that the code is self-consistent. Wire-format tests need an
independent reader, which for a MIC means locating it from the message's own
fields.

## Follow-ups, not fixed here

- [x] No automated coverage proves NLA still works against a real server; this was
  found by hand. The scripted server peer behind core's `testing` feature could
  verify the MIC the way winpr does (locate it from the flags, recompute over the
  three messages) and would have caught this in `make check`.
  Done 2026-09-23: the scripted server sends GNOME Remote Desktop's CHALLENGE flags (no Version
  bit) and checks the MIC as winpr does (`fake_server::verify_mic`) on every NLA
  login in the suite. With this regression put back, three login tests fail
  naming the MIC. The other half, a login against the real server, is `make
  live_login` (`remo-sdl2/tests/live_login.rs`, outside `make check`): it
  passes against GNOME Remote Desktop in about 4 s, and fails at the first login with this
  regression put back.
- [x] The client reports `0xc000006d` as "the server rejected the authentication".
  The server distinguishes a bad credential from an altered message; the client
  could say which status it got, so the next occurrence does not start by doubting
  the password.
  Done 2026-09-23, by the wording and not by the status: GNOME Remote Desktop sent the same
  `0xc000006d` for this MIC failure as for a bad password (the difference was only
  in its journal), so naming the status would not have told them apart, and
  `reject_error_code` keeps codes out of the text on purpose (which of wrong
  password, unknown or locked account is what a prober wants). The text now reads
  "the server refused the login: a wrong user name or password, or a message it
  could not verify; the server's own log says which", and a test holds both halves,
  the wording and the absence of the code.
- [x] SEC-09's MIC is now actually verified by servers rather than ignored. Nothing
  else in the tree depends on that, but it means a future change to the
  AUTHENTICATE layout fails the login instead of passing unnoticed.
  Covered 2026-09-23: such a change now fails `make check` (the scripted server
  verifies the MIC as GNOME Remote Desktop does) and `make live_login` (the real server).
