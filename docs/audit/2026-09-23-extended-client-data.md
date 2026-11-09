# Audit: Extended Client Data Blocks sent without asking

Date: 2026-09-23
Scope: the GCC user data `remo-core/src/protocol/t125/gcc.rs` builds. Found while
adding Client Monitor Data for multiple monitors, whose spec section carries the rule
below; nothing else was reviewed.

Fix it in its own commit and tick it here when it lands.

## Findings

### ECD-01. The message channel block goes to every server

- [x] `build_user_data` writes Client Message Channel Data (TS_UD_CS_MCS_MSGCHANNEL,
  type 0xC006) on every connection. It is an Extended Client Data
  Block, and those "MUST NOT be sent to a server which does not advertise support
  for Extended Client Data Blocks by using the EXTENDED_CLIENT_DATA_SUPPORTED flag
  (0x00000001)" in its RDP_NEG_RSP (2.2.1.2.1); 2.2.1.3.6 says the same of Client
  Monitor Data in those words. The flag is now known
  (`X224::extended_client_data`), and the monitor blocks are gated on it;
  this one is not.

  Impact is low. gnome-remote-desktop advertises the flag (it sends 0x0b), so the only
  server this client is tested against is unaffected; a server that does not advertise
  it is one that may not parse the block, and would fail the Connect Initial instead of
  ignoring it.

  Fix: pass the flag into `ClientData` the way `monitors` is, leave the block out
  without it, and pin both cases with a test like
  `a_monitor_layout_goes_out_at_login_to_a_server_that_takes_it` in
  `client/login.rs`. `msg_channel` is already optional downstream, so a session
  without it only loses what `answer_message_channel` answers there, the
  auto-detect requests; the Initiate Multitransport Request, which the spec says
  the channel exists for, this client does not implement.

  Fixed 2026-09-23: `ClientData::extended_client_data`, set by login from the X.224
  response, gates every Extended Client Data Block in `build_user_data`, the monitor
  blocks included. Pinned by
  `the_message_channel_block_goes_only_to_a_server_that_takes_it` (`client/login.rs`)
  and `extended_blocks_go_only_to_a_server_that_takes_them` (`t125/gcc.rs`). Against
  gnome-remote-desktop nothing changes: it advertises the flag and still assigns the
  message channel (1006) in both sessions.
