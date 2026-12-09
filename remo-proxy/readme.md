# remo-proxy

This crate is remo's proxy: the program that serves remo-client to your
browser and carries its connection to the remote desktop.

- It serves the page, with remo-client and everything it needs built into
  the binary.
- It relays each session from a WebSocket to the RDP server over TCP, after
  checking the page's origin, the target and the first bytes in each
  direction.
- It tells the browser how to check the RDP server's certificate, and then
  carries the browser's encrypted session without being able to read it.

Where to read on:

- The [proxy reference](../docs/proxy.md) describes every check and every
  flag, how to run the proxy behind a gateway, and what it logs.
- The README's [Install](../readme.md#install) section and the
  [container guide](../docs/container.md) show how to set it up.
- The [development guide](../docs/development.md) covers building and
  testing it.
