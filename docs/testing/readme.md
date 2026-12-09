# Testing remo

This folder holds the guides for checking remo against real servers and real
browsers: the checks that `make check` cannot run, since it sees neither the
page nor a server.

`make check` itself, the test suite's recordings and replays, the browser
tests and fuzzing are described in the [development guide](../development.md).

| Guide | What it covers |
|---|---|
| [The test server](test-server.md) | The server remo is checked against and what it does, its credentials, a scripted sign-in, and checking a change to the page with the headless harness. Start here. |
| [Measuring performance](measuring.md) | A live session's cost in the browser, the same on a phone, what a visit to the page downloads, and why a picture looks soft on one computer. |
| [Checking Use all screens](use-all-screens.md) | The headless check, and the checks at a desk with two displays. |
| [Checking the clipboard](clipboard.md) | The page's headless check, core's `live_clipboard`, and the server's own log. |
| [Checking USB devices](usb.md) | A test device made on this computer, and what a Windows guest needs. |

> [!NOTE]
> A change to `static/` is not done until it has been checked against the
> test server, since `make check` cannot see the page.
