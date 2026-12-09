# Checking USB devices

This page shows you how to check USB redirection with no USB hardware: a test
device made on this computer, granted to Chrome without the chooser, and the
settings a Windows guest needs before it takes a redirected device.

The check itself is `tools/suite/live_usb.py`, run as `live.py usb`. The
other testing guides are listed in the [testing index](readme.md).

## The test device

The `usb` check needs a USB device that does something known.
`tools/usb_gadget.py` makes one with the kernel's dummy controller
(`dummy_hcd`, a USB host and a USB device joined inside the computer), a
configfs gadget, and one FunctionFS function it answers for itself.

The device:

- is vendor class 0xFF, with VID 0x1209 and PID 0x0001 (pid.codes' test PID);
- echoes each byte sent to it in bulk, XOR 0x5A;
- counts on an interrupt endpoint;
- answers three vendor requests;
- carries Microsoft OS descriptors naming WinUSB.

It needs only Python's standard library. The kernel needs `dummy_hcd`,
`libcomposite` and `usb_f_fs`, which Fedora's has as modules. The script's
docstring describes the device in full.

```bash
# Build the device, and give its node to you (through a udev rule in /run)
$ > sudo python3 tools/usb_gadget.py up

# Connect it and answer for it, until Ctrl+C or SIGTERM
$ > sudo python3 tools/usb_gadget.py serve

# As yourself: hold every answer to its rules
$ > python3 tools/usb_gadget.py probe

# Take it all away again, including the modules up loaded
$ > sudo python3 tools/usb_gadget.py down
```

- `serve --alter echo|counter|control` answers that part wrongly, and
  `probe` then fails by it, each part by its own fault.
- The `usb` check starts `serve` itself (`--gadget`, with `sudo -n` by
  default), and passes its `--alter-usb` on as `--alter`, so `up` is the one
  step you run by hand.
- The device node belongs to the user who ran `up`, through a rule in
  `/run/udev/rules.d/70-remo-usb-gadget.rules` that names this device on the
  dummy controller alone. The kernel makes the node anew at every connection,
  and the rule follows it.
- `lsusb` shows `1209:0001 Generic pid.codes Test PID` at high speed. The
  controller gives the endpoints their own addresses (bulk OUT 0x02, bulk IN
  0x81, interrupt IN 0x85), which a program reads from the descriptors and
  never assumes.

## Chrome's WebUSB without the chooser

The check gives Chrome the device without its chooser: it starts Chrome with
a new profile whose `Default/Preferences` already holds the permission Chrome
writes itself once a device is chosen (`live_usb.webusb_grant`):

- under `profile.content_settings.exceptions.usb_chooser_data`;
- for the page's origin exactly, since a pattern of any port, such as
  `http://localhost:*`, is not honoured;
- as `"chosen-objects"` with the device's name, vendor ID, product ID and
  serial number.

`navigator.usb.getDevices()` then lists the device, and opening it, a vendor
request, the echo and the counter all work in headless Chrome.

## On a Windows guest

### Turn USB redirection on

Windows only takes redirected USB devices once the policy
**Do not allow supported Plug and Play device redirection** is Disabled:

1. Open the policy under Computer Configuration → Administrative Templates →
   Windows Components → Remote Desktop Services → Remote Desktop Session Host
   → Device and Resource Redirection, and set it to Disabled. Or set the
   value `fDisablePNPRedir` to 0 under
   `HKLM\SOFTWARE\Policies\Microsoft\Windows NT\Terminal Services`.
2. Restart Remote Desktop Services, which only read it when they start, or
   restart the guest:

   ```powershell
   # Restart Remote Desktop Services; this drops every RDP connection to the guest
   PS > Restart-Service TermService -Force
   ```

Measured with FreeRDP 3.33.1's own client: Windows 11 and Windows 10 open no
`URBDRC` channel without the policy, and both do with it. Windows Server 2025
and 2019 without the Remote Desktop Session Host role open none, even with
it.

### What the guest sees

- The redirected device has the client's IDs and no others. It hangs off the
  Remote Desktop USB Hub (`TS_USB_HUB_Enumerator`), its instance ID names the
  session (`USB\VID_1209&PID_0001&REV_0100\3&...&0&TSUSB-SESSION2-...`), and
  a new one is made at each redirection.
- Its hardware and compatible IDs are exactly those of the client's
  ADD_DEVICE message (MS-RDPEUSB 2.2.4.2). The hub reads no Microsoft OS
  descriptor, so no `USB\MS_COMP_WINUSB` appears unless the client sends it,
  and without it a vendor-specific device stays without a driver (problem
  code 28). A Windows client's own Plug and Play has that compatible ID for
  such a device, which is why a client should send it.

### WinUSB by hand

To measure the rest where a client does not send that ID,
`tools/suite/usb_guest.ps1 -InstallWinUsb` installs winusb.inf's "WinUsb
Device" on the device, as Device Manager's "Let me pick from a list" does, and
says so. The check counts that as a fault unless told `--winusb-by-hand`.

### The guest's program

`tools/suite/usb_guest.ps1` opens the device through WinUSB, by the device's
own interface GUID or else through the interface every USB device has
(`GUID_DEVINTERFACE_USB_DEVICE`, which the hub registers), and runs the echo,
the counter and the vendor requests, reporting lengths and SHA-256 alone.

- It runs as SYSTEM and as the session's own user alike.
- The guest agent's command line holds 32,767 characters, less than the
  program encoded in base64 twice, so it goes into the guest gzipped, and
  runs from a file.
