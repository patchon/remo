# Testing remo

This folder holds the guides for checking remo against real servers and real
browsers: the checks that `make check` cannot run, since it sees neither the
page nor a server.

`make check` itself, the test suite's recordings and replays, the browser
tests and fuzzing are described in the [development guide](../development.md).

| Guide | What it covers |
|---|---|
| [the test server](test-server.md) | The server remo is checked against and what it does, its credentials, a scripted sign-in, and checking a change to the page with the headless harness. Start here. |
| [measuring performance](measuring.md) | A live session's cost in the browser, the same on a phone, what a visit to the page downloads, and why a picture looks soft on one computer. |
| [checking use all screens](use-all-screens.md) | The headless check, and the checks at a desk with two displays. |
| [checking the clipboard](clipboard.md) | The page's headless check, core's `live_clipboard`, and the server's own log. |
| [checking printing and shared folders](printing-and-folders.md) | The two live checks, what the guest needs for them, and what is left to try by hand. |
| [checking one program](one-program.md) | The live check of a single Windows program in the tab, and what the guest needs for it. |
| [checking Remote Desktop licences](licences.md) | The live check against a session host, and a licence server for it. |
| [checking USB devices](usb.md) | A test device made on this computer, and what a Windows guest needs. |

> [!NOTE]
> A change to `static/` is not done until it has been checked against the
> test server, since `make check` cannot see the page.
